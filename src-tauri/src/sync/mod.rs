//! 雲端同步的雲端那一端（docs/CLOUD_SYNC.md）：登入、權杖、各家 API。
//!
//! 合併邏輯在前端 `frontend/src/lib/sync/`；這裡只提供「列出變更、讀、寫」三個動作，
//! 權杖從頭到尾只在 Rust 裡，WebView 拿不到。

mod dropbox;
mod gdrive;
mod oauth;
mod onedrive;
mod secret;

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::{mpsc, watch, Mutex};

const GOOGLE: &str = "google";
const DROPBOX: &str = "dropbox";
const ONEDRIVE: &str = "onedrive";
/// 支援的雲端，依設定頁的排列順序。
const PROVIDERS: [&str; 3] = [GOOGLE, DROPBOX, ONEDRIVE];
const MAIN_WINDOW: &str = "main";
/// 關閉 App 前等最後一輪同步的上限。
const CLOSE_FLUSH_LIMIT: Duration = Duration::from_secs(5);
/// 單一同步檔的上限。
const WRITE_LIMIT: usize = 16 * 1024 * 1024;

/// 前端看到的錯誤。kind：auth＝授權失效要重新連結；offline＝連不上；busy＝雲端忙碌或限流（退避後重試）；
/// cancelled＝使用者取消登入；other＝其他。
#[derive(Serialize, Debug)]
pub struct SyncError {
    kind: &'static str,
    message: String,
}

impl SyncError {
    fn new(kind: &'static str, message: String) -> Self {
        Self { kind, message }
    }
    pub fn auth(message: String) -> Self {
        Self::new("auth", message)
    }
    pub fn busy(message: String) -> Self {
        Self::new("busy", message)
    }
    pub fn other(message: String) -> Self {
        Self::new("other", message)
    }
    pub fn cancelled() -> Self {
        Self::new("cancelled", "已取消連結".into())
    }
    pub fn network(error: reqwest::Error) -> Self {
        let message = if error.is_timeout() {
            "連線逾時".to_string()
        } else if error.is_connect() {
            "連不上雲端，請確認網路".to_string()
        } else {
            format!("網路錯誤：{error}")
        };
        Self::new("offline", message)
    }
}

/// 建置時注入的用戶端（build.rs）。自行編譯、沒有設定的雲端不會出現在設定頁。
fn client(provider: &str) -> Option<oauth::Client> {
    let present = |value: Option<&'static str>| value.filter(|value| !value.is_empty());
    match provider {
        GOOGLE => Some(oauth::Client {
            id: present(option_env!("MAIMOTION_GOOGLE_CLIENT_ID"))?,
            secret: Some(present(option_env!("MAIMOTION_GOOGLE_CLIENT_SECRET"))?),
        }),
        DROPBOX => Some(oauth::Client {
            id: present(option_env!("MAIMOTION_DROPBOX_APP_KEY"))?,
            secret: None,
        }),
        ONEDRIVE => Some(oauth::Client {
            id: present(option_env!("MAIMOTION_MICROSOFT_CLIENT_ID"))?,
            secret: None,
        }),
        _ => None,
    }
}

fn provider_info(provider: &str) -> Result<(&'static oauth::Provider, oauth::Client), SyncError> {
    let info = match provider {
        GOOGLE => &oauth::GOOGLE,
        DROPBOX => &oauth::DROPBOX,
        ONEDRIVE => &oauth::ONEDRIVE,
        _ => return Err(SyncError::other(format!("不支援的雲端：{provider}"))),
    };
    let client = client(provider)
        .ok_or_else(|| SyncError::other(format!("這份建置沒有 {} 的雲端同步", info.label)))?;
    Ok((info, client))
}

/// 目前連著的雲端後端。
enum Backend {
    Google(gdrive::Drive),
    Dropbox(dropbox::Dropbox),
    OneDrive(onedrive::OneDrive),
}

impl Backend {
    fn new(provider: &str, session: oauth::Session) -> Self {
        match provider {
            DROPBOX => Backend::Dropbox(dropbox::Dropbox::new(session)),
            ONEDRIVE => Backend::OneDrive(onedrive::OneDrive::new(session)),
            _ => Backend::Google(gdrive::Drive::new(session)),
        }
    }

    fn session(&mut self) -> &mut oauth::Session {
        match self {
            Backend::Google(drive) => &mut drive.session,
            Backend::Dropbox(dropbox) => &mut dropbox.session,
            Backend::OneDrive(onedrive) => &mut onedrive.session,
        }
    }

    async fn changes(
        &mut self,
        cursor: Option<String>,
    ) -> Result<(Vec<String>, String), SyncError> {
        match self {
            Backend::Google(drive) => drive.changes(cursor).await,
            Backend::Dropbox(dropbox) => dropbox.changes(cursor).await,
            Backend::OneDrive(onedrive) => onedrive.changes(cursor).await,
        }
    }

    async fn read(&mut self, path: &str) -> Result<Option<String>, SyncError> {
        match self {
            Backend::Google(drive) => drive.read(path).await,
            Backend::Dropbox(dropbox) => dropbox.read(path).await,
            Backend::OneDrive(onedrive) => onedrive.read(path).await,
        }
    }

    async fn write(&mut self, path: &str, text: String) -> Result<(), SyncError> {
        match self {
            Backend::Google(drive) => drive.write(path, text).await,
            Backend::Dropbox(dropbox) => dropbox.write(path, text).await,
            Backend::OneDrive(onedrive) => onedrive.write(path, text).await,
        }
    }
}

/// 進行中的登入：送 true 取消；Dropbox 要使用者貼授權碼時從 paste 送進去。
struct Login {
    cancel: watch::Sender<bool>,
    paste: mpsc::Sender<String>,
}

/// 目前連結的雲端（存在 App 資料夾的 sync/connection.json；權杖另存，見 secret.rs）。
#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Connection {
    provider: String,
    /// 雲端位置的代號（google:<帳號的 permissionId>、dropbox:<帳號 id>、onedrive:<App 資料夾的 id>）：
    /// 換帳號時前端據此把同步狀態整個重來。
    location: String,
    name: Option<String>,
    email: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatus {
    /// 這份建置能用的雲端（沒有注入用戶端設定的不列）。
    providers: Vec<&'static str>,
    connection: Option<Connection>,
}

#[derive(Serialize)]
pub struct Changes {
    paths: Vec<String>,
    cursor: String,
}

pub struct SyncState {
    http: reqwest::Client,
    backend: Mutex<Option<Backend>>,
    login: std::sync::Mutex<Option<Login>>,
    /// 前端開著同步：關閉主視窗前先等它送完。
    active: AtomicBool,
    /// 已經在等最後一輪同步，再按一次關閉就直接關。
    closing: AtomicBool,
}

impl SyncState {
    pub fn new(http: reqwest::Client) -> Self {
        Self {
            http,
            backend: Mutex::new(None),
            login: std::sync::Mutex::new(None),
            active: AtomicBool::new(false),
            closing: AtomicBool::new(false),
        }
    }
}

pub fn build_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(60))
        .https_only(true)
        .user_agent(concat!("MaiMotionDemo/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|error| format!("無法建立雲端同步的網路連線：{error}"))
}

fn sync_dir(app: &AppHandle) -> Result<PathBuf, SyncError> {
    let dir = app
        .path()
        .app_local_data_dir()
        .map_err(|error| SyncError::other(format!("找不到 App 資料夾：{error}")))?
        .join("sync");
    std::fs::create_dir_all(&dir)
        .map_err(|error| SyncError::other(format!("無法建立同步資料夾：{error}")))?;
    Ok(dir)
}

fn connection_path(app: &AppHandle) -> Result<PathBuf, SyncError> {
    Ok(sync_dir(app)?.join("connection.json"))
}

fn load_connection(app: &AppHandle) -> Option<Connection> {
    let bytes = std::fs::read(connection_path(app).ok()?).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn save_connection(app: &AppHandle, connection: &Connection) -> Result<(), SyncError> {
    let text = serde_json::to_vec_pretty(connection)
        .map_err(|error| SyncError::other(error.to_string()))?;
    std::fs::write(connection_path(app)?, text)
        .map_err(|error| SyncError::other(format!("無法保存連結資訊：{error}")))
}

fn remove_connection(app: &AppHandle) -> Result<(), SyncError> {
    match std::fs::remove_file(connection_path(app)?) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(SyncError::other(format!("無法刪除連結資訊：{error}"))),
    }
}

/// 只接受同步格式用到的路徑（docs/CLOUD_SYNC.md「雲端上的結構」）。Drive 的 appProperties 鍵加值不能超過 124 位元組。
fn check_path(path: &str) -> Result<(), SyncError> {
    let rooted = path == "meta.json" || path.starts_with("charts/") || path.starts_with("devices/");
    let clean = path
        .split('/')
        .all(|part| !part.is_empty() && part != "." && part != "..")
        && !path.chars().any(|c| c.is_control() || c == '\\');
    if rooted && clean && path.len() <= 118 {
        Ok(())
    } else {
        Err(SyncError::other(format!("同步路徑不正確：{path}")))
    }
}

/// 拿到可以用的雲端連線；還沒建立就從保存的連結資訊與鑰匙圈裡的權杖建立。
async fn backend<'a>(
    app: &AppHandle,
    state: &'a SyncState,
) -> Result<tokio::sync::MappedMutexGuard<'a, Backend>, SyncError> {
    let mut guard = state.backend.lock().await;
    if guard.is_none() {
        let connection =
            load_connection(app).ok_or_else(|| SyncError::auth("還沒有連結雲端".into()))?;
        let (info, client) = provider_info(&connection.provider)?;
        let refresh = secret::load(app, &connection.provider)?
            .ok_or_else(|| SyncError::auth(format!("找不到 {} 的授權，請重新連結", info.label)))?;
        let session = oauth::Session::new(state.http.clone(), info, client, refresh);
        *guard = Some(Backend::new(&connection.provider, session));
    }
    Ok(tokio::sync::MutexGuard::map(guard, |backend| {
        backend.as_mut().expect("剛建立")
    }))
}

/// 微軟每次換 access token 都給新的 refresh token：換了就存回鑰匙圈（失敗不影響這次的結果，下次再存）。
fn keep_rotated(app: &AppHandle, backend: &mut Backend) {
    let session = backend.session();
    if session.rotated && secret::save(app, session.provider_id(), session.refresh_token()).is_ok()
    {
        session.rotated = false;
    }
}

#[tauri::command]
pub fn sync_status(app: AppHandle) -> SyncStatus {
    let providers: Vec<&'static str> = PROVIDERS
        .into_iter()
        .filter(|provider| client(provider).is_some())
        .collect();
    let connection = load_connection(&app)
        .filter(|connection| providers.contains(&connection.provider.as_str()));
    SyncStatus {
        providers,
        connection,
    }
}

/// 連結雲端：開瀏覽器登入、等使用者按允許、保存權杖。進行中的登入會被取消。
#[tauri::command]
pub async fn sync_login(
    app: AppHandle,
    state: State<'_, SyncState>,
    provider: String,
) -> Result<Connection, SyncError> {
    let (info, client) = provider_info(&provider)?;
    let (cancel, cancelled) = watch::channel(false);
    let (paste, pasted) = mpsc::channel(1);
    if let Some(previous) = state
        .login
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .replace(Login { cancel, paste })
    {
        let _ = previous.cancel.send(true);
    }
    let tokens = oauth::authorize(&app, &state.http, info, client, cancelled, pasted).await?;
    if provider == GOOGLE
        && !tokens
            .scope
            .as_deref()
            .unwrap_or("")
            .split(' ')
            .any(|scope| scope == info.scope)
    {
        return Err(SyncError::other(
            "沒有勾選允許存取 App 的資料夾，請再連結一次，並在 Google 的頁面勾選它".into(),
        ));
    }
    let refresh = tokens
        .refresh_token
        .clone()
        .ok_or_else(|| SyncError::other(format!("{} 沒有給長期授權，請再試一次", info.label)))?;
    let mut session = oauth::Session::new(state.http.clone(), info, client, refresh);
    session.set_tokens(&tokens);
    let mut backend = Backend::new(&provider, session);
    let (location, name, email) = match &mut backend {
        Backend::Google(drive) => {
            let about = drive.about().await?;
            (
                about.user.permission_id,
                about.user.display_name,
                about.user.email_address,
            )
        }
        Backend::Dropbox(dropbox) => {
            let account = dropbox.account().await?;
            (account.account_id, account.name.display_name, account.email)
        }
        Backend::OneDrive(onedrive) => {
            let profile = onedrive::profile(&tokens);
            (onedrive.root_id().await?, profile.name, profile.email)
        }
    };
    let connection = Connection {
        provider: provider.clone(),
        location: format!("{provider}:{location}"),
        name: name.filter(|name| !name.is_empty()),
        email: email.filter(|email| !email.is_empty()),
    };
    let session = backend.session();
    secret::save(&app, &provider, session.refresh_token())?;
    session.rotated = false;
    save_connection(&app, &connection)?;
    // 一次只連一個雲端：其他雲端留下的授權一併刪掉。
    for other in PROVIDERS.into_iter().filter(|other| *other != provider) {
        let _ = secret::delete(&app, other);
    }
    *state.backend.lock().await = Some(backend);
    Ok(connection)
}

#[tauri::command]
pub fn sync_login_cancel(state: State<'_, SyncState>) {
    if let Some(login) = state.login.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = login.cancel.send(true);
    }
}

/// Dropbox 的回呼埠都被佔用時，使用者把 Dropbox 頁面上顯示的授權碼貼回來。
#[tauri::command]
pub fn sync_login_paste(state: State<'_, SyncState>, code: String) -> Result<(), SyncError> {
    let paste = state
        .login
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|login| login.paste.clone())
        .ok_or_else(|| SyncError::other("目前沒有進行中的連結".into()))?;
    paste
        .try_send(code)
        .map_err(|_| SyncError::other("目前沒有在等授權碼".into()))
}

/// 中斷連結：刪掉這台電腦上的權杖與連結資訊，本機資料保留。
/// 不向雲端撤銷：Google 的撤銷是整個授權一起失效，會讓同一個帳號的其他裝置也斷線；三家做法一致
/// （要全部停用，到各家帳戶的「已連結的應用程式」頁面移除）。
#[tauri::command]
pub async fn sync_logout(app: AppHandle, state: State<'_, SyncState>) -> Result<(), SyncError> {
    *state.backend.lock().await = None;
    for provider in PROVIDERS {
        secret::delete(&app, provider)?;
    }
    remove_connection(&app)
}

#[tauri::command]
pub async fn sync_changes(
    app: AppHandle,
    state: State<'_, SyncState>,
    cursor: Option<String>,
) -> Result<Changes, SyncError> {
    let mut backend = backend(&app, &state).await?;
    let result = backend.changes(cursor).await;
    keep_rotated(&app, &mut backend);
    let (paths, cursor) = result?;
    // Dropbox、OneDrive 的資料夾使用者看得到，可能放了別的檔案：只回報同步格式用得到的路徑。
    let paths = paths
        .into_iter()
        .filter(|path| check_path(path).is_ok())
        .collect();
    Ok(Changes { paths, cursor })
}

#[tauri::command]
pub async fn sync_read(
    app: AppHandle,
    state: State<'_, SyncState>,
    path: String,
) -> Result<Option<String>, SyncError> {
    check_path(&path)?;
    let mut backend = backend(&app, &state).await?;
    let result = backend.read(&path).await;
    keep_rotated(&app, &mut backend);
    result
}

#[tauri::command]
pub async fn sync_write(
    app: AppHandle,
    state: State<'_, SyncState>,
    path: String,
    text: String,
) -> Result<(), SyncError> {
    check_path(&path)?;
    if text.len() > WRITE_LIMIT {
        return Err(SyncError::other(format!("{path} 太大，無法同步")));
    }
    let mut backend = backend(&app, &state).await?;
    let result = backend.write(&path, text).await;
    keep_rotated(&app, &mut backend);
    result
}

/// 前端開始或停止即時同步時通知：開著的話，關閉主視窗前先等最後一輪送完。
#[tauri::command]
pub fn sync_set_active(state: State<'_, SyncState>, active: bool) {
    state.active.store(active, Ordering::Relaxed);
}

/// 前端送完最後一輪（或放棄）了：真的關閉主視窗。
#[tauri::command]
pub fn sync_close_ready(app: AppHandle) {
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        let _ = window.destroy();
    }
}

/// 主視窗要關閉時呼叫：開著同步就先攔下來，請前端送完最後一輪，最多等 CLOSE_FLUSH_LIMIT。
/// 回傳 true＝攔下來了（呼叫端要 prevent_close）。再按一次關閉就直接關。
pub fn hold_close(app: &AppHandle) -> bool {
    let state = app.state::<SyncState>();
    if !state.active.load(Ordering::Relaxed) || state.closing.swap(true, Ordering::Relaxed) {
        return false;
    }
    if app.emit_to(MAIN_WINDOW, "sync-flush", ()).is_err() {
        return false;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(CLOSE_FLUSH_LIMIT).await;
        sync_close_ready(app);
    });
    true
}

/// 網址加上查詢字串（reqwest 的 query() 要另開功能，這裡自己組）。
pub fn endpoint(base: &str, params: &[(&str, &str)]) -> String {
    if params.is_empty() {
        return base.to_string();
    }
    let query = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(params)
        .finish();
    format!("{base}?{query}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_sync_paths() {
        for path in [
            "meta.json",
            "charts/0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef.txt",
            "devices/0123456789abcdef/records/rec-mabc123-x1y2z.json",
            "devices/0123456789abcdef/settings.json",
        ] {
            assert!(check_path(path).is_ok(), "{path}");
        }
    }

    #[test]
    fn rejects_other_paths() {
        for path in [
            "",
            "other.json",
            "devices/../x.json",
            "devices//x.json",
            "devices/a\\b.json",
            "charts/a\nb.txt",
            &format!("devices/{}.json", "x".repeat(120)),
        ] {
            assert!(check_path(path).is_err(), "{path:?}");
        }
    }
}
