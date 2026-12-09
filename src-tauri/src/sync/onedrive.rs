//! OneDrive（個人帳戶）的 App 資料夾（`Apps/MaiMotionDemo/`）後端，Microsoft Graph（docs/CLOUD_SYNC.md「API 直連」）。
//!
//! - 讀寫用路徑：`/me/drive/special/approot:/<路徑>:/content`。上傳時父資料夾不存在（404）就自己建好再送一次。
//! - 變更用 approot 的 `delta`，變更位置是 Graph 給的 deltaLink（完整網址），前面加 `onedrive:`；
//!   失效（410）時從頭列一次。delta 不給路徑，只給 id、名稱與上一層的 id：記住資料夾的 id 與名稱，不認得的再查。
//! - 使用者看得到這個資料夾，可能自己放了別的檔案：列出來的路徑由 mod.rs 再篩一次。

use super::oauth::{self, Session, Tokens};
use super::{endpoint, SyncError};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};

const GRAPH: &str = "https://graph.microsoft.com/";
const ME: &str = "https://graph.microsoft.com/v1.0/me/drive";
const CURSOR_PREFIX: &str = "onedrive:";
const ITEM_FIELDS: &str = "id,name,parentReference,file,folder,deleted";
const FILE_LIMIT: usize = 32 * 1024 * 1024;
const JSON_LIMIT: usize = 16 * 1024 * 1024;
/// App 資料夾裡最深的層數（devices/<id>/records/<檔案>），查上層時的保險。
const MAX_DEPTH: usize = 16;

#[derive(Deserialize, Clone, Default)]
#[serde(default)]
struct Item {
    id: String,
    name: Option<String>,
    #[serde(rename = "parentReference")]
    parent: Option<ParentReference>,
    file: Option<serde_json::Value>,
    folder: Option<serde_json::Value>,
    deleted: Option<serde_json::Value>,
}

#[derive(Deserialize, Clone, Default)]
#[serde(default)]
struct ParentReference {
    id: Option<String>,
}

#[derive(Deserialize)]
struct DeltaPage {
    #[serde(default)]
    value: Vec<Item>,
    #[serde(rename = "@odata.nextLink")]
    next_link: Option<String>,
    #[serde(rename = "@odata.deltaLink")]
    delta_link: Option<String>,
}

#[derive(Deserialize, Default)]
struct ErrorBody {
    #[serde(default)]
    error: GraphError,
}

#[derive(Deserialize, Default)]
struct GraphError {
    #[serde(default)]
    code: String,
    #[serde(default)]
    message: String,
}

/// 登入時從 id_token 讀到的帳號名稱與信箱（只顯示在設定頁）。
#[derive(Default)]
pub struct Profile {
    pub name: Option<String>,
    pub email: Option<String>,
}

/// id_token 直接從權杖端點以 HTTPS 拿到，不用驗簽，只讀顯示用的欄位。
pub fn profile(tokens: &Tokens) -> Profile {
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct Claims {
        name: Option<String>,
        email: Option<String>,
        preferred_username: Option<String>,
    }
    let claims = tokens
        .id_token
        .as_deref()
        .and_then(|token| token.split('.').nth(1))
        .and_then(|payload| URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok())
        .and_then(|bytes| serde_json::from_slice::<Claims>(&bytes).ok())
        .unwrap_or_default();
    let email = claims
        .email
        .or(claims.preferred_username)
        .filter(|email| email.contains('@'));
    Profile {
        name: claims.name.filter(|name| !name.is_empty()),
        email,
    }
}

/// 父資料夾的 id → （名稱, 上一層的 id）。App 資料夾本身不在裡面。
#[derive(Default)]
struct Folders {
    nodes: HashMap<String, (String, String)>,
}

pub struct OneDrive {
    pub session: Session,
    root: Option<String>,
    folders: Folders,
}

/// 請求失敗的原因：找不到、變更位置失效，或其他錯誤。
enum Failure {
    NotFound,
    Gone,
    Error(SyncError),
}

impl From<SyncError> for Failure {
    fn from(error: SyncError) -> Self {
        Failure::Error(error)
    }
}

impl From<Failure> for SyncError {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::NotFound => SyncError::other("OneDrive 上找不到這個項目".into()),
            Failure::Gone => SyncError::other("OneDrive 的變更位置已失效".into()),
            Failure::Error(error) => error,
        }
    }
}

impl OneDrive {
    pub fn new(session: Session) -> Self {
        Self {
            session,
            root: None,
            folders: Folders::default(),
        }
    }

    async fn get_json<T: for<'de> Deserialize<'de>>(&mut self, url: &str) -> Result<T, Failure> {
        let response = self
            .session
            .send(|http, token| http.get(url).bearer_auth(token))
            .await?;
        let response = check(response).await?;
        let bytes = oauth::read_limited(response, JSON_LIMIT).await?;
        serde_json::from_slice(&bytes).map_err(|error| {
            Failure::Error(SyncError::other(format!(
                "OneDrive 的回應無法解析：{error}"
            )))
        })
    }

    /// App 資料夾的 id（第一次用到時查；資料夾不存在時 OneDrive 會建立）。也當作雲端位置的代號。
    pub async fn root_id(&mut self) -> Result<String, SyncError> {
        if let Some(root) = &self.root {
            return Ok(root.clone());
        }
        let item: Item = self
            .get_json(&endpoint(
                &format!("{ME}/special/approot"),
                &[("$select", "id")],
            ))
            .await?;
        if item.id.is_empty() {
            return Err(SyncError::other("OneDrive 沒有回傳 App 資料夾".into()));
        }
        self.root = Some(item.id.clone());
        Ok(item.id)
    }

    /// cursor 之後有變的檔案路徑與新的 cursor；沒有 cursor（或 cursor 失效）時列出全部。
    pub async fn changes(
        &mut self,
        cursor: Option<String>,
    ) -> Result<(Vec<String>, String), SyncError> {
        let root = self.root_id().await?;
        let start = cursor
            .as_deref()
            .and_then(|cursor| cursor.strip_prefix(CURSOR_PREFIX))
            .filter(|link| link.starts_with(GRAPH))
            .map(str::to_string);
        let (items, delta_link) = match start {
            Some(link) => match self.delta(link).await {
                Err(Failure::Gone) => self.delta(full_delta()).await?,
                result => result?,
            },
            None => self.delta(full_delta()).await?,
        };
        // 先記住這一批裡的資料夾（子項目可能比上層先出現），再算檔案的路徑。
        for item in &items {
            if item.id == root {
                continue;
            }
            if item.deleted.is_some() {
                self.folders.nodes.remove(&item.id);
            } else if item.folder.is_some() {
                if let (Some(name), Some(parent)) = (
                    &item.name,
                    item.parent.as_ref().and_then(|parent| parent.id.clone()),
                ) {
                    self.folders
                        .nodes
                        .insert(item.id.clone(), (name.clone(), parent));
                }
            }
        }
        let mut paths = HashSet::new();
        for item in &items {
            if item.deleted.is_some() || item.file.is_none() {
                continue;
            }
            let (Some(name), Some(parent)) = (
                &item.name,
                item.parent.as_ref().and_then(|parent| parent.id.clone()),
            ) else {
                continue;
            };
            if let Some(folder) = self.folder_path(&root, &parent).await? {
                paths.insert(if folder.is_empty() {
                    name.clone()
                } else {
                    format!("{folder}/{name}")
                });
            }
        }
        let mut paths: Vec<String> = paths.into_iter().collect();
        paths.sort();
        Ok((paths, format!("{CURSOR_PREFIX}{delta_link}")))
    }

    /// 從 link 一路翻頁到 deltaLink。回傳所有項目（同一個項目出現多次時以後面的為準，交給呼叫端照順序處理）。
    async fn delta(&mut self, link: String) -> Result<(Vec<Item>, String), Failure> {
        let mut items = Vec::new();
        let mut link = link;
        loop {
            if !link.starts_with(GRAPH) {
                return Err(Failure::Error(SyncError::other(
                    "OneDrive 回傳的變更網址不正確".into(),
                )));
            }
            let page: DeltaPage = self.get_json(&link).await?;
            items.extend(page.value);
            match (page.next_link, page.delta_link) {
                (Some(next), _) => link = next,
                (None, Some(delta)) => return Ok((items, delta)),
                (None, None) => {
                    return Err(Failure::Error(SyncError::other(
                        "OneDrive 沒有回傳新的變更位置".into(),
                    )));
                }
            }
        }
    }

    /// 資料夾在 App 資料夾裡的路徑（App 資料夾本身是空字串）；不在 App 資料夾裡（或已刪除）時回傳 None。
    async fn folder_path(&mut self, root: &str, id: &str) -> Result<Option<String>, SyncError> {
        let mut parts = Vec::new();
        let mut current = id.to_string();
        for _ in 0..MAX_DEPTH {
            if current == root {
                parts.reverse();
                return Ok(Some(parts.join("/")));
            }
            let (name, parent) = match self.folders.nodes.get(&current) {
                Some(node) => node.clone(),
                None => match self.lookup(&current).await? {
                    Some(node) => node,
                    None => return Ok(None),
                },
            };
            parts.push(name);
            current = parent;
        }
        Ok(None)
    }

    /// 查一個不認得的資料夾，記下來。已經刪掉（404）或在 App 資料夾外面（403，只有 App 資料夾的權限）都當作不在同步範圍。
    async fn lookup(&mut self, id: &str) -> Result<Option<(String, String)>, SyncError> {
        let url = endpoint(
            &format!("{ME}/items/{}", encode_segment(id)),
            &[("$select", ITEM_FIELDS)],
        );
        let response = self
            .session
            .send(|http, token| http.get(&url).bearer_auth(token))
            .await?;
        if matches!(response.status().as_u16(), 403 | 404) {
            return Ok(None);
        }
        let response = check(response).await.map_err(SyncError::from)?;
        let bytes = oauth::read_limited(response, JSON_LIMIT).await?;
        let item: Item = serde_json::from_slice(&bytes)
            .map_err(|error| SyncError::other(format!("OneDrive 的回應無法解析：{error}")))?;
        let (Some(name), Some(parent)) = (item.name, item.parent.and_then(|parent| parent.id))
        else {
            return Ok(None);
        };
        self.folders
            .nodes
            .insert(id.to_string(), (name.clone(), parent.clone()));
        Ok(Some((name, parent)))
    }

    /// 檔案內容；不存在時回傳 None。
    pub async fn read(&mut self, path: &str) -> Result<Option<String>, SyncError> {
        let url = format!("{ME}/special/approot:/{}:/content", encode_path(path));
        let response = self
            .session
            .send(|http, token| http.get(&url).bearer_auth(token))
            .await?;
        match check(response).await {
            Ok(response) => {
                let bytes = oauth::read_limited(response, FILE_LIMIT).await?;
                String::from_utf8(bytes)
                    .map(Some)
                    .map_err(|_| SyncError::other(format!("雲端上的 {path} 不是文字檔")))
            }
            Err(Failure::NotFound) => Ok(None),
            Err(failure) => Err(failure.into()),
        }
    }

    pub async fn write(&mut self, path: &str, text: String) -> Result<(), SyncError> {
        match self.upload(path, &text).await {
            Err(Failure::NotFound) => {
                // 父資料夾還不存在：一層一層建好再送一次。
                self.make_folders(path).await?;
                self.upload(path, &text).await.map_err(SyncError::from)
            }
            result => result.map_err(SyncError::from),
        }
    }

    async fn upload(&mut self, path: &str, text: &str) -> Result<(), Failure> {
        let url = format!("{ME}/special/approot:/{}:/content", encode_path(path));
        let response = self
            .session
            .send(|http, token| {
                http.put(&url)
                    .bearer_auth(token)
                    .header(reqwest::header::CONTENT_TYPE, "text/plain")
                    .body(text.to_string())
            })
            .await?;
        check(response).await.map(|_| ())
    }

    /// 建立 path 的每一層父資料夾；已經有了（409）就跳過。
    async fn make_folders(&mut self, path: &str) -> Result<(), SyncError> {
        let parts: Vec<&str> = path.split('/').collect();
        for depth in 1..parts.len() {
            let parent = parts[..depth - 1].join("/");
            let url = if parent.is_empty() {
                format!("{ME}/special/approot/children")
            } else {
                format!("{ME}/special/approot:/{}:/children", encode_path(&parent))
            };
            let body = serde_json::json!({
                "name": parts[depth - 1],
                "folder": {},
                "@microsoft.graph.conflictBehavior": "fail",
            })
            .to_string();
            let response = self
                .session
                .send(|http, token| {
                    http.post(&url)
                        .bearer_auth(token)
                        .header(reqwest::header::CONTENT_TYPE, "application/json")
                        .body(body.clone())
                })
                .await?;
            if response.status() == reqwest::StatusCode::CONFLICT {
                continue;
            }
            check(response).await.map_err(SyncError::from)?;
        }
        Ok(())
    }
}

fn full_delta() -> String {
    endpoint(
        &format!("{ME}/special/approot/delta"),
        &[("$select", ITEM_FIELDS)],
    )
}

/// 2xx 以外轉成錯誤（https://learn.microsoft.com/graph/errors）。
async fn check(response: reqwest::Response) -> Result<reqwest::Response, Failure> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let bytes = oauth::read_limited(response, JSON_LIMIT)
        .await
        .unwrap_or_default();
    let error = serde_json::from_slice::<ErrorBody>(&bytes)
        .unwrap_or_default()
        .error;
    let message = if error.message.is_empty() {
        status.to_string()
    } else {
        error.message
    };
    Err(match status.as_u16() {
        404 => Failure::NotFound,
        410 => Failure::Gone,
        401 => Failure::Error(SyncError::auth("OneDrive 的授權已失效，請重新連結".into())),
        403 if error.code == "accessDenied" => Failure::Error(SyncError::auth(
            "沒有存取 App 資料夾的權限，請重新連結並允許".into(),
        )),
        507 => Failure::Error(SyncError::other("OneDrive 的空間已滿".into())),
        _ if error.code == "quotaLimitReached" => {
            Failure::Error(SyncError::other("OneDrive 的空間已滿".into()))
        }
        429 | 509 => Failure::Error(SyncError::busy("OneDrive 暫時限制了存取次數".into())),
        code if code >= 500 => Failure::Error(SyncError::busy(format!(
            "OneDrive 暫時無法回應（{status}）"
        ))),
        _ => Failure::Error(SyncError::other(format!(
            "OneDrive 回報錯誤（{status}）：{message}"
        ))),
    })
}

/// 路徑的每一段各自編碼（`/` 保留）。
fn encode_path(path: &str) -> String {
    path.split('/')
        .map(encode_segment)
        .collect::<Vec<_>>()
        .join("/")
}

/// 只留英數與 `-._~`，其他位元組都編成 %XX（包含 `:`、`#`、`%`、空白）。
fn encode_segment(segment: &str) -> String {
    let mut out = String::new();
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_each_segment() {
        assert_eq!(
            encode_path("devices/ab12/records/rec-x_1.json"),
            "devices/ab12/records/rec-x_1.json"
        );
        assert_eq!(
            encode_path("charts/a b#c:%.txt"),
            "charts/a%20b%23c%3A%25.txt"
        );
        assert_eq!(encode_segment("練"), "%E7%B7%B4");
        assert_eq!(encode_segment("ABC!101"), "ABC%21101");
    }

    #[test]
    fn reads_profile_from_id_token() {
        let payload = URL_SAFE_NO_PAD
            .encode(r#"{"name":"小明","preferred_username":"ming@example.com","oid":"x"}"#);
        let tokens: Tokens = serde_json::from_value(serde_json::json!({
            "access_token": "a",
            "id_token": format!("e30.{payload}.sig"),
        }))
        .unwrap();
        let profile = profile(&tokens);
        assert_eq!(profile.name.as_deref(), Some("小明"));
        assert_eq!(profile.email.as_deref(), Some("ming@example.com"));
        // 沒有 id_token、或登入名稱不是信箱（例如手機號碼）時不顯示信箱。
        let tokens: Tokens =
            serde_json::from_value(serde_json::json!({ "access_token": "a" })).unwrap();
        assert!(profile_is_empty(&super::profile(&tokens)));
        let payload = URL_SAFE_NO_PAD.encode(r#"{"preferred_username":"+886900000000"}"#);
        let tokens: Tokens = serde_json::from_value(
            serde_json::json!({ "access_token": "a", "id_token": format!("e30.{payload}.s") }),
        )
        .unwrap();
        assert!(profile_is_empty(&super::profile(&tokens)));
    }

    fn profile_is_empty(profile: &Profile) -> bool {
        profile.name.is_none() && profile.email.is_none()
    }

    #[test]
    fn delta_page_parses_items_and_links() {
        let page: DeltaPage = serde_json::from_str(
            r#"{"value":[
                {"id":"R","name":"MaiMotionDemo","folder":{"childCount":2}},
                {"id":"F","name":"charts","folder":{"childCount":1},"parentReference":{"id":"R","driveId":"d"}},
                {"id":"A","name":"a.txt","file":{"mimeType":"text/plain"},"parentReference":{"id":"F"}},
                {"id":"B","name":"b.txt","deleted":{},"parentReference":{"id":"F"}}
            ],"@odata.deltaLink":"https://graph.microsoft.com/v1.0/me/drive/special/approot/delta?token=T"}"#,
        )
        .unwrap();
        assert_eq!(page.value.len(), 4);
        assert!(page.value[1].folder.is_some());
        assert!(page.value[2].file.is_some());
        assert!(page.value[3].deleted.is_some());
        assert_eq!(
            page.value[2]
                .parent
                .as_ref()
                .and_then(|parent| parent.id.as_deref()),
            Some("F")
        );
        assert!(page.next_link.is_none());
        assert!(page.delta_link.unwrap().starts_with(GRAPH));
    }
}
