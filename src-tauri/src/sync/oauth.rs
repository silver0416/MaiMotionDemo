//! OAuth 授權碼流程＋PKCE＋本機回呼（docs/CLOUD_SYNC.md「登入與權杖」），三家共用。
//!
//! 1. 在本機開一個埠等雲端把使用者導回來（Google、微軟用隨機埠；Dropbox 要求埠號跟登記的一樣，依序試固定的三個）。
//! 2. 用系統瀏覽器開登入頁。
//! 3. 收到授權碼後換成權杖。Dropbox 的三個埠都被佔用時，改成讓使用者把 Dropbox 顯示的授權碼貼回 App。
//!
//! 權杖只留在 Rust，WebView 拿不到。

use super::SyncError;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use tauri_plugin_opener::OpenerExt;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};
use url::Url;

/// 等使用者在瀏覽器按允許的上限。
const LOGIN_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// 讀回呼請求的上限（只需要第一行）。
const REQUEST_LIMIT: usize = 16 * 1024;
const RESPONSE_LIMIT: usize = 64 * 1024;
/// 要使用者貼授權碼時送給前端的事件。
pub const PASTE_EVENT: &str = "sync-login-paste";

/// 建置時注入的用戶端（見 build.rs）。
#[derive(Clone, Copy)]
pub struct Client {
    pub id: &'static str,
    /// Google 的電腦版用戶端要帶 secret（Google 也說它在電腦版不算機密）；Dropbox、微軟用 PKCE 不需要。
    pub secret: Option<&'static str>,
}

/// 回呼網址怎麼開。
pub enum Redirect {
    /// 隨機埠、網址不帶路徑。host 是回呼網址裡寫的主機名：Google 用 127.0.0.1；
    /// 微軟登記的是 http://localhost（不比對埠號），瀏覽器可能先連 IPv6，所以兩種迴路位址都開。
    AnyPort { host: &'static str },
    /// 埠號要跟登記的一樣（Dropbox）：依序試這幾個；都被佔用時改成使用者貼授權碼。
    Fixed {
        ports: &'static [u16],
        path: &'static str,
    },
}

pub struct Provider {
    /// 前端用的代號（事件裡帶這個）
    pub id: &'static str,
    pub label: &'static str,
    pub auth_url: &'static str,
    pub token_url: &'static str,
    pub scope: &'static str,
    /// 換新 access token 時要不要帶 scope（微軟建議帶）。
    pub refresh_scope: bool,
    /// 加在登入網址上的其他參數。
    pub extra: &'static [(&'static str, &'static str)],
    pub redirect: Redirect,
}

pub const GOOGLE: Provider = Provider {
    id: "google",
    label: "Google",
    auth_url: "https://accounts.google.com/o/oauth2/v2/auth",
    token_url: "https://oauth2.googleapis.com/token",
    scope: "https://www.googleapis.com/auth/drive.appdata",
    refresh_scope: false,
    // offline＝要 refresh token；consent＝每次都重新給 refresh token（換電腦或重新連結時才拿得到）。
    extra: &[("access_type", "offline"), ("prompt", "consent")],
    redirect: Redirect::AnyPort { host: "127.0.0.1" },
};

pub const DROPBOX: Provider = Provider {
    id: "dropbox",
    label: "Dropbox",
    auth_url: "https://www.dropbox.com/oauth2/authorize",
    token_url: "https://api.dropboxapi.com/oauth2/token",
    // account_info.read 是 Dropbox 強制勾的，用來在設定頁顯示帳號名稱。
    scope: "files.metadata.read files.content.read files.content.write account_info.read",
    refresh_scope: false,
    extra: &[("token_access_type", "offline")],
    redirect: Redirect::Fixed {
        ports: &[41821, 41822, 41823],
        path: "/oauth/dropbox",
    },
};

/// 只接受個人微軟帳戶（consumers）；公司或學校帳戶不支援（docs/CLOUD_SYNC.md 的 Microsoft 一節）。
pub const ONEDRIVE: Provider = Provider {
    id: "onedrive",
    label: "OneDrive",
    auth_url: "https://login.microsoftonline.com/consumers/oauth2/v2.0/authorize",
    token_url: "https://login.microsoftonline.com/consumers/oauth2/v2.0/token",
    // openid、profile、email 只為了在設定頁顯示帳號名稱與信箱（從 id_token 讀，不另外呼叫 API）。
    scope: "Files.ReadWrite.AppFolder offline_access openid profile email",
    refresh_scope: true,
    extra: &[],
    redirect: Redirect::AnyPort { host: "localhost" },
};

#[derive(Deserialize)]
pub struct Tokens {
    pub access_token: String,
    #[serde(default)]
    pub expires_in: Option<u64>,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub scope: Option<String>,
    /// 微軟要了 openid 時附上，裡面有帳號名稱與信箱。
    #[serde(default)]
    pub id_token: Option<String>,
}

#[derive(Deserialize, Default)]
struct TokenError {
    #[serde(default)]
    error: String,
    #[serde(default)]
    error_description: String,
}

/// 隨機字串（base64url，不含 =）。
pub fn random_token(bytes: usize) -> Result<String, SyncError> {
    let mut buffer = vec![0u8; bytes];
    getrandom::fill(&mut buffer)
        .map_err(|error| SyncError::other(format!("無法產生亂數：{error}")))?;
    Ok(URL_SAFE_NO_PAD.encode(buffer))
}

/// PKCE 的 code_challenge（S256）。
pub fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// 開好的回呼埠：回呼網址與要監聽的位址；沒有＝改成使用者貼授權碼。
struct Callback {
    redirect: Option<String>,
    path: &'static str,
    listeners: Vec<TcpListener>,
}

async fn open_callback(redirect: &Redirect) -> Result<Callback, SyncError> {
    let failed =
        |error: std::io::Error| SyncError::other(format!("無法在本機等待登入結果：{error}"));
    match redirect {
        Redirect::AnyPort { host } => {
            let v4 = TcpListener::bind(("127.0.0.1", 0)).await.map_err(failed)?;
            let port = v4.local_addr().map_err(failed)?.port();
            let mut listeners = vec![v4];
            if *host == "localhost" {
                // 同一個埠號也開 IPv6，瀏覽器把 localhost 解析成 ::1 時才連得上。開不了就算了。
                if let Ok(v6) = TcpListener::bind(("::1", port)).await {
                    listeners.push(v6);
                }
            }
            Ok(Callback {
                redirect: Some(format!("http://{host}:{port}")),
                path: "/",
                listeners,
            })
        }
        Redirect::Fixed { ports, path } => {
            for port in *ports {
                if let Ok(listener) = TcpListener::bind(("127.0.0.1", *port)).await {
                    return Ok(Callback {
                        redirect: Some(format!("http://127.0.0.1:{port}{path}")),
                        path,
                        listeners: vec![listener],
                    });
                }
            }
            Ok(Callback {
                redirect: None,
                path,
                listeners: Vec::new(),
            })
        }
    }
}

/// 走一次登入：開瀏覽器、等回呼（或使用者貼上的授權碼）、換權杖。cancel 收到 true 就放棄。
pub async fn authorize(
    app: &AppHandle,
    http: &reqwest::Client,
    provider: &Provider,
    client: Client,
    mut cancel: watch::Receiver<bool>,
    mut pasted: mpsc::Receiver<String>,
) -> Result<Tokens, SyncError> {
    let callback = open_callback(&provider.redirect).await?;
    let verifier = random_token(48)?;
    let state = random_token(24)?;

    let mut url =
        Url::parse(provider.auth_url).map_err(|error| SyncError::other(error.to_string()))?;
    {
        let mut query = url.query_pairs_mut();
        query
            .append_pair("client_id", client.id)
            .append_pair("response_type", "code")
            .append_pair("scope", provider.scope)
            .append_pair("code_challenge", &challenge(&verifier))
            .append_pair("code_challenge_method", "S256")
            .append_pair("state", &state);
        if let Some(redirect) = &callback.redirect {
            query.append_pair("redirect_uri", redirect);
        }
        for (key, value) in provider.extra {
            query.append_pair(key, value);
        }
    }
    app.opener()
        .open_url(url.as_str(), None::<&str>)
        .map_err(|error| SyncError::other(format!("無法開啟瀏覽器：{error}")))?;

    let code = if callback.redirect.is_some() {
        tokio::select! {
            code = wait_for_code(callback.listeners, callback.path, &state, provider.label) => code?,
            _ = cancel.wait_for(|cancelled| *cancelled) => return Err(SyncError::cancelled()),
            _ = tokio::time::sleep(LOGIN_TIMEOUT) => return Err(timeout()),
        }
    } else {
        // 回呼埠都被佔用：請使用者把網頁上的授權碼貼回來。
        let _ = app.emit_to("main", PASTE_EVENT, provider.id);
        tokio::select! {
            code = pasted.recv() => code.map(|code| code.trim().to_string()).filter(|code| !code.is_empty())
                .ok_or_else(SyncError::cancelled)?,
            _ = cancel.wait_for(|cancelled| *cancelled) => return Err(SyncError::cancelled()),
            _ = tokio::time::sleep(LOGIN_TIMEOUT) => return Err(timeout()),
        }
    };

    let mut form = vec![
        ("grant_type", "authorization_code"),
        ("code", code.as_str()),
        ("client_id", client.id),
        ("code_verifier", verifier.as_str()),
    ];
    if let Some(redirect) = &callback.redirect {
        form.push(("redirect_uri", redirect.as_str()));
    }
    if let Some(secret) = client.secret {
        form.push(("client_secret", secret));
    }
    token_request(http, provider, &form).await
}

fn timeout() -> SyncError {
    SyncError::other("等太久沒有完成登入，請再試一次".into())
}

/// 用 refresh token 換新的 access token。授權被撤銷或失效時回傳 kind=auth。
pub async fn refresh(
    http: &reqwest::Client,
    provider: &Provider,
    client: Client,
    refresh_token: &str,
) -> Result<Tokens, SyncError> {
    let mut form = vec![
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh_token),
        ("client_id", client.id),
    ];
    if provider.refresh_scope {
        form.push(("scope", provider.scope));
    }
    if let Some(secret) = client.secret {
        form.push(("client_secret", secret));
    }
    token_request(http, provider, &form).await
}

async fn token_request(
    http: &reqwest::Client,
    provider: &Provider,
    form: &[(&str, &str)],
) -> Result<Tokens, SyncError> {
    let body = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(form)
        .finish();
    let response = http
        .post(provider.token_url)
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .body(body)
        .send()
        .await
        .map_err(SyncError::network)?;
    let status = response.status();
    let bytes = read_limited(response, RESPONSE_LIMIT).await?;
    if status.is_success() {
        return serde_json::from_slice(&bytes).map_err(|error| {
            SyncError::other(format!("{} 回傳的權杖無法解析：{error}", provider.label))
        });
    }
    let error: TokenError = serde_json::from_slice(&bytes).unwrap_or_default();
    // invalid_grant：refresh token 被撤銷、過期，或授權碼已經用過／貼錯；interaction_required：微軟要使用者重新登入。
    if matches!(
        error.error.as_str(),
        "invalid_grant" | "interaction_required"
    ) {
        return Err(SyncError::auth(format!(
            "{} 的授權已失效，請重新連結",
            provider.label
        )));
    }
    if status.is_server_error() || status.as_u16() == 429 {
        return Err(SyncError::busy(format!(
            "{} 暫時無法回應（{status}）",
            provider.label
        )));
    }
    let detail = if error.error_description.is_empty() {
        error.error
    } else {
        error.error_description
    };
    Err(SyncError::other(format!(
        "{} 拒絕了授權（{status}）：{detail}",
        provider.label
    )))
}

pub async fn read_limited(response: reqwest::Response, limit: usize) -> Result<Vec<u8>, SyncError> {
    let mut response = response;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(SyncError::network)? {
        if bytes.len() + chunk.len() > limit {
            return Err(SyncError::other("雲端回傳的資料太大".into()));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// 一個雲端的登入狀態：refresh token 與快取的 access token。各家後端靠它送出帶權杖的請求。
pub struct Session {
    http: reqwest::Client,
    provider: &'static Provider,
    client: Client,
    refresh_token: String,
    access: Option<(String, Instant)>,
    /// refresh token 換新了（微軟每次換 access token 都給一個新的）：呼叫端要存回鑰匙圈。
    pub rotated: bool,
}

impl Session {
    pub fn new(
        http: reqwest::Client,
        provider: &'static Provider,
        client: Client,
        refresh_token: String,
    ) -> Self {
        Self {
            http,
            provider,
            client,
            refresh_token,
            access: None,
            rotated: false,
        }
    }

    /// 鑰匙圈裡存權杖用的代號（google／dropbox／onedrive）。
    pub fn provider_id(&self) -> &'static str {
        self.provider.id
    }

    pub fn refresh_token(&self) -> &str {
        &self.refresh_token
    }

    /// 登入時拿到的 access token 直接用，不用馬上再換一次。
    pub fn set_tokens(&mut self, tokens: &Tokens) {
        let lifetime = Duration::from_secs(tokens.expires_in.unwrap_or(3600));
        self.access = Some((tokens.access_token.clone(), Instant::now() + lifetime));
        if let Some(refresh) = tokens
            .refresh_token
            .as_ref()
            .filter(|refresh| **refresh != self.refresh_token)
        {
            self.refresh_token = refresh.clone();
            self.rotated = true;
        }
    }

    pub async fn token(&mut self) -> Result<String, SyncError> {
        if let Some((token, expires)) = &self.access {
            if Instant::now() + Duration::from_secs(60) < *expires {
                return Ok(token.clone());
            }
        }
        let tokens = refresh(&self.http, self.provider, self.client, &self.refresh_token).await?;
        self.set_tokens(&tokens);
        Ok(tokens.access_token)
    }

    /// 送出帶權杖的請求；401 時換一次 access token 再試，換了還是 401 就是授權失效（要重新連結）。
    /// 其他回應原樣回傳（成功與否由呼叫端判斷）。
    pub async fn send(
        &mut self,
        build: impl Fn(&reqwest::Client, &str) -> reqwest::RequestBuilder,
    ) -> Result<reqwest::Response, SyncError> {
        for attempt in 0..2 {
            let token = self.token().await?;
            let response = build(&self.http, &token)
                .send()
                .await
                .map_err(SyncError::network)?;
            if response.status() == reqwest::StatusCode::UNAUTHORIZED {
                if attempt == 0 {
                    self.access = None;
                    continue;
                }
                break;
            }
            return Ok(response);
        }
        Err(SyncError::auth(format!(
            "{} 的授權已失效，請重新連結",
            self.provider.label
        )))
    }
}

/// 收到授權碼前不放手：每個監聽的位址各開一個工作接連線，統一在這裡處理。結束時把它們都停掉。
struct AbortOnDrop(Vec<tokio::task::JoinHandle<()>>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        for task in &self.0 {
            task.abort();
        }
    }
}

/// 等瀏覽器帶著授權碼回來。其他請求（例如 favicon）回 404 後繼續等。
async fn wait_for_code(
    listeners: Vec<TcpListener>,
    path: &str,
    state: &str,
    label: &str,
) -> Result<String, SyncError> {
    let (sender, mut streams) = mpsc::channel::<TcpStream>(8);
    let tasks = listeners
        .into_iter()
        .map(|listener| {
            let sender = sender.clone();
            tokio::spawn(async move {
                loop {
                    if let Ok((stream, _)) = listener.accept().await {
                        if sender.send(stream).await.is_err() {
                            break;
                        }
                    }
                }
            })
        })
        .collect();
    let _tasks = AbortOnDrop(tasks);
    drop(sender);
    while let Some(mut stream) = streams.recv().await {
        let target =
            match tokio::time::timeout(Duration::from_secs(5), read_target(&mut stream)).await {
                Ok(Some(target)) => target,
                _ => continue,
            };
        let (target_path, _) = target.split_once('?').unwrap_or((target.as_str(), ""));
        let params = query_params(&target);
        if target_path != path || params.get("state").map(String::as_str) != Some(state) {
            respond(&mut stream, "404 Not Found", "").await;
            continue;
        }
        if let Some(error) = params.get("error") {
            respond(
                &mut stream,
                "200 OK",
                &page("沒有完成連結，可以關閉這個分頁，回到 MaiMotionDemo。"),
            )
            .await;
            return Err(if error == "access_denied" {
                SyncError::other(format!("在 {label} 的頁面取消了授權"))
            } else {
                SyncError::other(format!("{label} 回報錯誤：{error}"))
            });
        }
        if let Some(code) = params.get("code").filter(|code| !code.is_empty()) {
            respond(
                &mut stream,
                "200 OK",
                &page("已完成連結，可以關閉這個分頁，回到 MaiMotionDemo。"),
            )
            .await;
            return Ok(code.clone());
        }
        respond(&mut stream, "400 Bad Request", "").await;
    }
    Err(SyncError::other("無法在本機等待登入結果".into()))
}

/// 讀 HTTP 請求的第一行，回傳路徑與查詢字串（只接受 GET）。
async fn read_target(stream: &mut TcpStream) -> Option<String> {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 2048];
    while !buffer.windows(2).any(|pair| pair == b"\r\n") {
        let read = stream.read(&mut chunk).await.ok()?;
        if read == 0 || buffer.len() + read > REQUEST_LIMIT {
            return None;
        }
        buffer.extend_from_slice(&chunk[..read]);
    }
    request_target(&buffer)
}

fn request_target(request: &[u8]) -> Option<String> {
    let line = request.split(|byte| *byte == b'\n').next()?;
    let line = std::str::from_utf8(line).ok()?.trim_end_matches('\r');
    let mut parts = line.split(' ');
    (parts.next()? == "GET").then_some(())?;
    let target = parts.next()?;
    target.starts_with('/').then(|| target.to_string())
}

fn query_params(target: &str) -> HashMap<String, String> {
    let query = target.split_once('?').map(|(_, query)| query).unwrap_or("");
    url::form_urlencoded::parse(query.as_bytes())
        .into_owned()
        .collect()
}

async fn respond(stream: &mut TcpStream, status: &str, body: &str) {
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes()).await;
    let _ = stream.shutdown().await;
}

fn page(message: &str) -> String {
    format!(
        "<!doctype html><html lang=\"zh-Hant\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\">\
<title>MaiMotionDemo</title><body style=\"margin:0;min-height:100vh;display:grid;place-items:center;\
background:#16171b;color:#e8e8ec;font:16px/1.6 system-ui,sans-serif\"><p style=\"padding:24px;max-width:28em\">{message}</p></body></html>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenge_matches_rfc7636_example() {
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn random_tokens_are_url_safe_and_distinct() {
        let a = random_token(48).unwrap();
        let b = random_token(48).unwrap();
        assert_ne!(a, b);
        assert_eq!(a.len(), 64);
        assert!(a
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
    }

    #[test]
    fn parses_callback_request() {
        let request = b"GET /oauth/dropbox?state=abc&code=4%2F0Ab&scope=x HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n";
        let target = request_target(request).unwrap();
        assert!(target.starts_with("/oauth/dropbox?"));
        let params = query_params(&target);
        assert_eq!(params["state"], "abc");
        assert_eq!(params["code"], "4/0Ab");
        assert!(request_target(b"POST / HTTP/1.1\r\n").is_none());
        assert!(request_target(b"GET http://evil/ HTTP/1.1\r\n").is_none());
    }

    #[tokio::test]
    async fn fixed_ports_fall_back_to_pasting_when_all_taken() {
        // 先佔住一個埠，再要求只能用那個埠：應該改成貼授權碼。
        let taken = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = taken.local_addr().unwrap().port();
        let ports: &'static [u16] = Box::leak(vec![port].into_boxed_slice());
        let callback = open_callback(&Redirect::Fixed {
            ports,
            path: "/oauth/x",
        })
        .await
        .unwrap();
        assert!(callback.redirect.is_none());
        assert!(callback.listeners.is_empty());
    }

    #[tokio::test]
    async fn localhost_redirect_listens_on_both_loopbacks_when_possible() {
        let callback = open_callback(&Redirect::AnyPort { host: "localhost" })
            .await
            .unwrap();
        let redirect = callback.redirect.unwrap();
        assert!(redirect.starts_with("http://localhost:"));
        assert!(!callback.listeners.is_empty());
    }
}
