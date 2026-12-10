//! Portable 版（Windows 的單一 exe、Linux 的 AppImage）的程式內更新：
//! 1. 把新版下載到目前程式所在的資料夾（沒有寫入權限就改放「下載」資料夾），
//!    驗證大小與 SHA-256 後才放到正式檔名。
//! 2. 重新啟動：開啟新版並帶上 `--updated-from <舊版路徑>`，舊版自己結束。
//! 3. 新版啟動後自動刪除舊版。啟動參數誰都能帶，所以只刪同一個資料夾裡、
//!    確定是本程式（見 `is_this_app`）、而且不是自己的那個檔案。
//!
//! 「目前的程式」在 AppImage 是 .AppImage 檔本身（`platform::package_file`），不是掛載點裡的執行檔。
//!
//! Linux 的 .deb 是裝進系統的套件，做法不同（見「.deb 的更新」）：
//! 1. 把新版的 .deb 下載到 App 的快取資料夾，一樣驗證大小與 SHA-256。
//! 2. 用 pkexec 跳出系統的密碼視窗，以管理員身分交給 apt 安裝（連同新版多出來的相依套件）。
//! 3. 裝好後開啟新版並帶上 `--updated-from-version <舊版版本號>`，舊版自己結束；沒有舊檔要刪。

use crate::update::{UpdateAsset, ASSET_URL_PREFIX};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

pub const UPDATED_FROM_ARG: &str = "--updated-from";
/// .deb 更新後帶給新版的舊版版本號（沒有舊檔可以讀版本）。
pub const UPDATED_FROM_VERSION_ARG: &str = "--updated-from-version";
/// AppImage 內附 WebKitGTK 與 GStreamer，約 160 MiB。
const DOWNLOAD_LIMIT_BYTES: u64 = 512 * 1024 * 1024;
/// 為了辨識舊版而整個讀進記憶體的 exe 上限。
const SCAN_LIMIT_BYTES: u64 = 200 * 1024 * 1024;
/// 本程式的識別碼（tauri.conf.json 的 identifier），每一版執行檔裡都有這串。
const APP_MARKER: &[u8] = b"dev.silver0416.maimotiondemo";
/// 可以在程式內更新的檔案類型。
const EXE: &str = "exe";
const APPIMAGE: &str = "AppImage";
const DEB: &str = "deb";

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Downloaded {
    pub path: String,
    pub name: String,
    /// true：程式所在資料夾不能寫入，改放到「下載」資料夾。
    pub fallback: bool,
    /// 下載時算出來的 SHA-256（十六進位）；安裝 .deb 前再核對一次。
    #[serde(skip)]
    pub sha256: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadProgress {
    pub downloaded: u64,
    pub total: u64,
}

/// 這次是從哪個舊版更新過來的。
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PreviousVersion {
    /// 舊版的檔案；.deb 更新沒有舊檔，是空字串。
    pub path: String,
    /// 舊版的版本號（`1.1.0`）；讀不到時是 null，更新內容就只列目前這一版。
    pub version: Option<String>,
}

pub struct SelfUpdateState {
    client: reqwest::Client,
    busy: AtomicBool,
    /// 這次下載好的新版；重新啟動只會開（或安裝）這個檔案。
    downloaded: Mutex<Option<Downloaded>>,
    /// 正在安裝 .deb（等使用者輸入密碼、apt 執行中）。
    installing: AtomicBool,
    /// 這次啟動是從哪個舊版更新過來的。
    previous: Mutex<Option<PathBuf>>,
    /// .deb 更新：舊版的版本號。
    previous_version: Mutex<Option<String>>,
}

impl SelfUpdateState {
    pub fn new(
        client: reqwest::Client,
        previous: Option<PathBuf>,
        previous_version: Option<String>,
    ) -> Self {
        Self {
            client,
            busy: AtomicBool::new(false),
            downloaded: Mutex::new(None),
            installing: AtomicBool::new(false),
            previous: Mutex::new(previous),
            previous_version: Mutex::new(previous_version),
        }
    }
}

pub fn build_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(60))
        .https_only(true)
        .user_agent(concat!("MaiMotionDemo/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|error| format!("無法建立更新下載的網路連線：{error}"))
}

/// 啟動參數 `name <值>` 或 `name=<值>` 的值。
fn argument(args: impl IntoIterator<Item = String>, name: &str) -> Option<String> {
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if arg == name {
            return args.next();
        }
        if let Some(value) = arg.strip_prefix(&format!("{name}=")) {
            return Some(value.to_string());
        }
    }
    None
}

/// 啟動參數裡的 `--updated-from <路徑>`。
pub fn previous_from_args(args: impl IntoIterator<Item = String>) -> Option<PathBuf> {
    argument(args, UPDATED_FROM_ARG).map(PathBuf::from)
}

/// 啟動參數裡的 `--updated-from-version <版本號>`；只接受 `1.4.0` 這種數字與點。
pub fn previous_version_from_args(args: impl IntoIterator<Item = String>) -> Option<String> {
    argument(args, UPDATED_FROM_VERSION_ARG).filter(|version| {
        version.len() <= 32
            && version
                .split('.')
                .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
    })
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// 可以寫入就回傳 true（實際建立再刪除一個暫存檔）。
fn writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".maimotion-write-test-{}", std::process::id()));
    match std::fs::File::create(&probe) {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
}

/// 這個平台在程式內更新的檔案類型；不支援的平台是 None。
pub fn update_extension() -> Option<&'static str> {
    match crate::platform::package() {
        crate::platform::Package::WindowsExe => Some(EXE),
        crate::platform::Package::AppImage => Some(APPIMAGE),
        // 要有 pkexec 與 apt-get 才裝得了（platform::Package::asset_suffix 一併判斷）。
        package @ crate::platform::Package::Deb => package.asset_suffix().map(|_| DEB),
        _ => None,
    }
}

#[cfg(unix)]
fn make_executable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
        .map_err(|error| format!("無法設定更新檔的執行權限：{error}"))
}

#[cfg(not(unix))]
fn make_executable(_: &Path) -> Result<(), String> {
    Ok(())
}

/// 只收本專案 Release 的附件，而且檔案類型要符合。
fn check_asset(asset: &UpdateAsset, extension: &str) -> Result<(), String> {
    if !asset.url.starts_with(ASSET_URL_PREFIX)
        || asset.name.contains(['/', '\\'])
        || !has_extension(Path::new(&asset.name), extension)
    {
        return Err("更新檔的來源或檔名不正確，已停止下載".into());
    }
    if asset.size == 0 || asset.size > DOWNLOAD_LIMIT_BYTES {
        return Err("更新檔大小不正確".into());
    }
    Ok(())
}

/// 下載新版到 `current_exe` 所在的資料夾（不能寫入就用 `fallback_dir`），驗證後放到正式檔名。
/// `extension`：這個平台的更新檔類型（`update_extension`）。
pub async fn download(
    client: &reqwest::Client,
    asset: &UpdateAsset,
    extension: &str,
    current_exe: &Path,
    fallback_dir: Option<&Path>,
    on_progress: impl FnMut(DownloadProgress),
) -> Result<Downloaded, String> {
    check_asset(asset, extension)?;
    let home = current_exe
        .parent()
        .ok_or_else(|| "找不到目前程式所在的資料夾".to_string())?;
    let (dir, fallback) = if writable(home) {
        (home.to_path_buf(), false)
    } else {
        let dir = fallback_dir
            .filter(|dir| writable(dir))
            .ok_or_else(|| "目前程式所在的資料夾不能寫入，也找不到可用的下載資料夾".to_string())?;
        (dir.to_path_buf(), true)
    };
    if same_file(&dir.join(&asset.name), current_exe) {
        return Err("目前執行的就是這一版，不需要更新".into());
    }
    // AppImage 要有執行權限才開得起來。
    fetch(client, asset, &dir, fallback, true, on_progress).await
}

/// 下載新版的 .deb 到 `dir`（App 自己的快取資料夾），驗證後放到正式檔名。
pub async fn download_package(
    client: &reqwest::Client,
    asset: &UpdateAsset,
    dir: &Path,
    on_progress: impl FnMut(DownloadProgress),
) -> Result<Downloaded, String> {
    check_asset(asset, DEB)?;
    fetch(client, asset, dir, false, false, on_progress).await
}

/// 下載到 `dir`：先寫暫存檔，大小與 SHA-256 都對了才放到正式檔名。
async fn fetch(
    client: &reqwest::Client,
    asset: &UpdateAsset,
    dir: &Path,
    fallback: bool,
    executable: bool,
    mut on_progress: impl FnMut(DownloadProgress),
) -> Result<Downloaded, String> {
    let target = dir.join(&asset.name);
    let temp = dir.join(format!(".{}.download", asset.name));

    let response = client.get(&asset.url).send().await.map_err(|error| {
        if error.is_timeout() {
            "下載更新逾時，請稍後再試".to_string()
        } else if error.is_connect() {
            "無法連線 GitHub，請檢查網路後再試".to_string()
        } else {
            format!("下載更新失敗：{error}")
        }
    })?;
    if !response.status().is_success() {
        return Err(format!(
            "下載更新失敗（HTTP {}）",
            response.status().as_u16()
        ));
    }
    let mut file =
        std::fs::File::create(&temp).map_err(|error| format!("無法寫入更新檔：{error}"))?;
    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;
    let mut reported: u64 = 0;
    let mut response = response;
    on_progress(DownloadProgress {
        downloaded: 0,
        total: asset.size,
    });
    let result: Result<String, String> = async {
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|error| format!("下載中斷：{error}"))?
        {
            downloaded += chunk.len() as u64;
            if downloaded > asset.size {
                return Err("下載的檔案比預期大，已停止".into());
            }
            hasher.update(&chunk);
            file.write_all(&chunk)
                .map_err(|error| format!("無法寫入更新檔：{error}"))?;
            if downloaded - reported >= 256 * 1024 {
                reported = downloaded;
                on_progress(DownloadProgress {
                    downloaded,
                    total: asset.size,
                });
            }
        }
        file.flush()
            .map_err(|error| format!("無法寫入更新檔：{error}"))?;
        if downloaded != asset.size {
            return Err("下載的檔案不完整，請再試一次".into());
        }
        let digest = hex(&hasher.finalize_reset());
        if asset
            .sha256
            .as_ref()
            .is_some_and(|expected| *expected != digest)
        {
            return Err("下載的檔案驗證失敗（SHA-256 不符），已刪除".into());
        }
        Ok(digest)
    }
    .await;
    drop(file);
    let sha256 = match result {
        Ok(digest) => digest,
        Err(error) => {
            let _ = std::fs::remove_file(&temp);
            return Err(error);
        }
    };
    on_progress(DownloadProgress {
        downloaded,
        total: asset.size,
    });
    if target.exists() {
        std::fs::remove_file(&target).map_err(|error| {
            let _ = std::fs::remove_file(&temp);
            format!("資料夾裡已有同名檔案而且無法取代（可能正在執行）：{error}")
        })?;
    }
    // 執行權限先設好再放到正式檔名。
    if executable {
        if let Err(error) = make_executable(&temp) {
            let _ = std::fs::remove_file(&temp);
            return Err(error);
        }
    }
    std::fs::rename(&temp, &target).map_err(|error| {
        let _ = std::fs::remove_file(&temp);
        format!("無法放置更新檔：{error}")
    })?;
    Ok(Downloaded {
        path: target.to_string_lossy().into_owned(),
        name: asset.name.clone(),
        fallback,
        sha256,
    })
}

/// 開啟新版，並告訴它舊版在哪裡。
pub fn launch(new_exe: &Path, current_exe: &Path) -> Result<(), String> {
    if !new_exe.is_file() {
        return Err("找不到下載好的新版，請重新下載".into());
    }
    let mut command = Command::new(new_exe);
    // 舊版 AppImage 的環境變數指向它自己的掛載點，新版要從系統原本的環境啟動。
    crate::platform::host_env(&mut command);
    command
        .arg(UPDATED_FROM_ARG)
        .arg(current_exe)
        .current_dir(new_exe.parent().unwrap_or(Path::new(".")))
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("無法開啟新版：{error}"))
}

// ---------------------------------------------------------------------------
// .deb 的更新

/// 以管理員身分執行的安裝步驟（pkexec 交給 /bin/sh）。`$1` 是下載好的 .deb，`$2` 是它的 SHA-256。
/// 先複製到只有 root 能動的暫存資料夾，核對過雜湊才交給 apt：從下載完成到輸入密碼之間，
/// 使用者資料夾裡的檔案即使被換掉，也不會以管理員身分裝進系統。
/// apt 會連同新版多出來的相依套件一起裝；套件系統正被別的程式占用（例如系統更新）時最多等兩分鐘。
const INSTALL_SCRIPT: &str = r#"set -e
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
cp -- "$1" "$dir/MaiMotionDemo.deb"
echo "$2  $dir/MaiMotionDemo.deb" | sha256sum -c - > /dev/null
DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=120 install -y "$dir/MaiMotionDemo.deb"
"#;

/// 使用者在密碼視窗按了取消。
pub const INSTALL_CANCELLED: &str = "已取消安裝";

/// 安裝下載好的 .deb：跳出系統的密碼視窗，等 apt 裝完。
pub fn install_package(deb: &Path, sha256: &str) -> Result<(), String> {
    if !deb.is_file() {
        return Err("找不到下載好的新版，請重新下載".into());
    }
    if sha256.len() != 64 || !sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("更新檔沒有驗證資料，請重新下載".into());
    }
    let manual = || format!("可以自己安裝：sudo apt install \"{}\"", deb.display());
    let output = Command::new("pkexec")
        .args(["/bin/sh", "-c", INSTALL_SCRIPT, "maimotion-update"])
        .arg(deb)
        .arg(sha256)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|error| format!("無法開啟系統的密碼視窗（pkexec）：{error}。{}", manual()))?;
    install_result(
        output.status.code(),
        &String::from_utf8_lossy(&output.stderr),
    )
    .map_err(|error| {
        if error == INSTALL_CANCELLED {
            error
        } else {
            format!("{error}。{}", manual())
        }
    })
}

/// pkexec 的結束碼：126 是使用者取消，127 是沒有通過驗證（或沒有可以跳出密碼視窗的程式）；
/// 其他是安裝步驟自己的結束碼。
fn install_result(code: Option<i32>, stderr: &str) -> Result<(), String> {
    match code {
        Some(0) => Ok(()),
        Some(126) => Err(INSTALL_CANCELLED.into()),
        Some(127) => Err("沒有通過管理員驗證，新版沒有安裝".into()),
        _ => {
            // apt 的錯誤在最後幾行（E: 開頭）。
            let lines: Vec<&str> = stderr
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .collect();
            let tail = lines[lines.len().saturating_sub(3)..].join("；");
            Err(if tail.is_empty() {
                "安裝新版失敗".to_string()
            } else {
                format!("安裝新版失敗：{tail}")
            })
        }
    }
}

/// 裝好之後要開的執行檔。目前的執行檔在 /usr/bin 就是它（套件把它換成新版了）；
/// 不在的話（例如直接執行解開的套件）改開 /usr/bin 裡同名的那一個。
fn installed_exe(current_exe: &Path) -> PathBuf {
    current_exe
        .file_name()
        .map(|name| Path::new("/usr/bin").join(name))
        .filter(|system| system.is_file())
        .unwrap_or_else(|| current_exe.to_path_buf())
}

/// 開啟剛裝好的新版，並告訴它是從哪一版更新的。
pub fn launch_installed(current_exe: &Path, from_version: &str) -> Result<(), String> {
    Command::new(installed_exe(current_exe))
        .arg(UPDATED_FROM_VERSION_ARG)
        .arg(from_version)
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("新版已安裝，但無法自動開啟：{error}。請自己重新開啟程式"))
}

/// 可以刪除的舊版：存在、和目前的程式在同一個資料夾、確定是本程式，而且不是目前執行的那一個。
pub fn removable_previous(previous: &Path, current_exe: &Path) -> bool {
    previous.is_file()
        && !same_file(previous, current_exe)
        && same_dir(previous, current_exe)
        && is_this_app(previous)
}

fn same_dir(a: &Path, b: &Path) -> bool {
    match (a.parent(), b.parent()) {
        (Some(a), Some(b)) => same_file(a, b),
        _ => false,
    }
}

/// 確定是舊版的 MaiMotionDemo 才刪：
/// - exe：執行檔裡找得到本程式的識別碼。
/// - AppImage：內容是壓縮過的，找不到識別碼，改看檔頭是 AppImage、而且檔名裡有本程式的名字
///   （改過檔名的舊版不會自動刪除）。
fn is_this_app(path: &Path) -> bool {
    if has_extension(path, EXE) {
        let size_ok = std::fs::metadata(path).is_ok_and(|meta| meta.len() <= SCAN_LIMIT_BYTES);
        return size_ok
            && std::fs::read(path).is_ok_and(|bytes| {
                bytes
                    .windows(APP_MARKER.len())
                    .any(|window| window == APP_MARKER)
            });
    }
    if has_extension(path, APPIMAGE) {
        let named = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.to_ascii_lowercase().contains("maimotion"));
        return named && is_appimage(path);
    }
    false
}

/// AppImage 的檔頭：ELF，第 8 個位元組起是「AI」與格式版本（1 或 2）。
fn is_appimage(path: &Path) -> bool {
    use std::io::Read;
    let mut header = [0u8; 11];
    std::fs::File::open(path).is_ok_and(|mut file| file.read_exact(&mut header).is_ok())
        && header[..4] == *b"\x7fELF"
        && header[8..10] == *b"AI"
        && matches!(header[10], 1 | 2)
}

/// 舊版的版本號：exe 先看執行檔的版本資源，讀不到（或是 AppImage）再看檔名
/// （`MaiMotionDemo-v1.1.0-windows-x64.exe`、`MaiMotionDemo-v1.4.0-linux-x64.AppImage`）。
/// 舊版會在新版啟動後刪掉，所以要在刪除前讀。
pub fn previous_version(path: &Path) -> Option<String> {
    let from_resource = (has_extension(path, EXE)
        && std::fs::metadata(path).is_ok_and(|meta| meta.len() <= SCAN_LIMIT_BYTES))
    .then(|| std::fs::read(path).ok())
    .flatten()
    .and_then(|bytes| version_resource(&bytes));
    from_resource.or_else(|| version_in_name(path))
}

/// Windows 執行檔的版本資源：鍵名「VS_VERSION_INFO」（UTF-16）後面補零對齊，
/// 接著是 VS_FIXEDFILEINFO（簽章 0xFEEF04BD、結構版本 0x00010000）。
/// 每一版建置時都用 Cargo 的版本號填這裡，取產品版本的前三段。
fn version_resource(bytes: &[u8]) -> Option<String> {
    const KEY: &[u8] = b"V\0S\0_\0V\0E\0R\0S\0I\0O\0N\0_\0I\0N\0F\0O\0\0\0";
    let dword = |at: usize| -> Option<u32> {
        let slice = bytes.get(at..at.checked_add(4)?)?;
        Some(u32::from_le_bytes(slice.try_into().ok()?))
    };
    let mut from = 0;
    while let Some(found) = bytes
        .get(from..)?
        .windows(KEY.len())
        .position(|window| window == KEY)
    {
        let end = from + found + KEY.len();
        for start in end..end + 4 {
            if dword(start) == Some(0xFEEF_04BD) && dword(start + 4) == Some(0x0001_0000) {
                let major_minor = dword(start + 16)?;
                let patch_build = dword(start + 20)?;
                return Some(format!(
                    "{}.{}.{}",
                    major_minor >> 16,
                    major_minor & 0xFFFF,
                    patch_build >> 16
                ));
            }
        }
        from = end;
    }
    None
}

/// 檔名裡的 `v1.2.3`。
fn version_in_name(path: &Path) -> Option<String> {
    let name = path.file_stem()?.to_str()?;
    name.match_indices(['v', 'V']).find_map(|(at, _)| {
        let digits: String = name[at + 1..]
            .chars()
            .take_while(|char| char.is_ascii_digit() || *char == '.')
            .collect();
        let parts: Vec<&str> = digits.split('.').take(3).collect();
        (parts.len() == 3 && parts.iter().all(|part| !part.is_empty())).then(|| parts.join("."))
    })
}

/// 刪除舊版；舊程式可能還在結束中，最多等幾秒。
pub fn remove_previous(previous: &Path) -> Result<(), String> {
    let mut last = String::new();
    for _ in 0..40 {
        match std::fs::remove_file(previous) {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => last = error.to_string(),
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    Err(format!("無法刪除舊版（可能還在執行）：{last}"))
}

// ---------------------------------------------------------------------------
// 與 Tauri 的接點

pub mod commands {
    use super::*;
    use tauri::{AppHandle, Emitter, Manager};

    /// 目前的程式：更新時要換掉、新版啟動後要刪掉的那個檔案。
    fn current_exe() -> Result<PathBuf, String> {
        crate::platform::package_file()
    }

    /// 下載新版。只有 Portable 版可用；安裝版與開發版回錯誤。
    #[tauri::command]
    pub async fn update_download(
        app: AppHandle,
        state: tauri::State<'_, SelfUpdateState>,
        asset: UpdateAsset,
    ) -> Result<Downloaded, String> {
        let package = crate::platform::package();
        let deb = package == crate::platform::Package::Deb;
        // Portable 版，以及 Linux 的 .deb（發佈通路是 installed）。
        match crate::update::distribution() {
            "portable" => {}
            "installed" if deb => {}
            _ => return Err("這種版本不能在程式內更新".into()),
        }
        let extension = update_extension().ok_or_else(|| "這種版本不能在程式內更新".to_string())?;
        if state
            .busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err("正在下載更新".into());
        }
        let emitter = app.clone();
        let on_progress = move |progress| {
            let _ = emitter.emit("update-download-progress", progress);
        };
        let result = if deb {
            // .deb 不放在程式旁邊（/usr/bin 不能寫），放 App 的快取資料夾；先清掉上次留下的。
            match package_dir(&app) {
                Ok(dir) => download_package(&state.client, &asset, &dir, on_progress).await,
                Err(error) => Err(error),
            }
        } else {
            let fallback = app.path().download_dir().ok();
            match current_exe() {
                Ok(exe) => {
                    download(
                        &state.client,
                        &asset,
                        extension,
                        &exe,
                        fallback.as_deref(),
                        on_progress,
                    )
                    .await
                }
                Err(error) => Err(error),
            }
        };
        state.busy.store(false, Ordering::Release);
        let downloaded = result?;
        if let Ok(mut slot) = state.downloaded.lock() {
            *slot = Some(downloaded.clone());
        }
        Ok(downloaded)
    }

    /// 放 .deb 更新檔的資料夾（每次下載前清空）。
    fn package_dir(app: &AppHandle) -> Result<PathBuf, String> {
        let dir = app
            .path()
            .app_cache_dir()
            .map_err(|error| format!("找不到 App 的快取資料夾：{error}"))?
            .join("update");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|error| format!("無法建立更新資料夾：{error}"))?;
        Ok(dir)
    }

    /// 開啟下載好的新版並結束目前的程式。
    /// .deb 版先安裝（跳出系統的密碼視窗，等 apt 裝完）再開啟；使用者取消時回 `INSTALL_CANCELLED`。
    #[tauri::command]
    pub async fn update_restart(
        app: AppHandle,
        state: tauri::State<'_, SelfUpdateState>,
    ) -> Result<(), String> {
        let downloaded = state
            .downloaded
            .lock()
            .ok()
            .and_then(|slot| slot.clone())
            .ok_or_else(|| "還沒有下載好的新版".to_string())?;
        let target = PathBuf::from(&downloaded.path);
        if crate::platform::package() != crate::platform::Package::Deb {
            launch(&target, &current_exe()?)?;
            app.exit(0);
            return Ok(());
        }
        if state
            .installing
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err("正在安裝新版".into());
        }
        // 裝完之後目前的執行檔已經被換掉，路徑要先記下來。
        let exe = std::env::current_exe();
        let deb = target.clone();
        let installed =
            tauri::async_runtime::spawn_blocking(move || install_package(&deb, &downloaded.sha256))
                .await
                .map_err(|error| format!("安裝工作失敗：{error}"))
                .and_then(|result| result);
        state.installing.store(false, Ordering::Release);
        installed?;
        let _ = std::fs::remove_file(&target);
        if let Ok(mut slot) = state.downloaded.lock() {
            *slot = None;
        }
        let exe = exe.map_err(|error| format!("新版已安裝，請自己重新開啟程式（{error}）"))?;
        launch_installed(&exe, env!("CARGO_PKG_VERSION"))?;
        app.exit(0);
        Ok(())
    }

    /// 這次是從哪個舊版更新過來的（還在、可以刪的才回傳），連同舊版的版本號。
    /// 要讀整個舊版執行檔，放到背景執行緒，不卡住畫面。
    #[tauri::command]
    pub async fn update_previous(
        state: tauri::State<'_, SelfUpdateState>,
    ) -> Result<Option<PreviousVersion>, String> {
        let Some(previous) = state.previous.lock().ok().and_then(|slot| slot.clone()) else {
            // .deb 更新：沒有舊檔，只有舊版的版本號。
            let version = state
                .previous_version
                .lock()
                .ok()
                .and_then(|slot| slot.clone());
            return Ok(version.map(|version| PreviousVersion {
                path: String::new(),
                version: Some(version),
            }));
        };
        let exe = current_exe()?;
        tauri::async_runtime::spawn_blocking(move || {
            removable_previous(&previous, &exe).then(|| PreviousVersion {
                version: previous_version(&previous),
                path: previous.to_string_lossy().into_owned(),
            })
        })
        .await
        .map_err(|error| format!("讀取舊版資訊失敗：{error}"))
    }

    /// 刪除舊版（新版啟動後自動呼叫）；remove 為 false 時只放棄這次的舊版記錄。
    #[tauri::command]
    pub async fn update_remove_previous(
        state: tauri::State<'_, SelfUpdateState>,
        remove: bool,
    ) -> Result<(), String> {
        if let Ok(mut slot) = state.previous_version.lock() {
            *slot = None;
        }
        let previous = state.previous.lock().ok().and_then(|mut slot| slot.take());
        let Some(previous) = previous else {
            return Ok(());
        };
        if !remove {
            return Ok(());
        }
        let exe = current_exe()?;
        if !removable_previous(&previous, &exe) {
            return Ok(());
        }
        tauri::async_runtime::spawn_blocking(move || remove_previous(&previous))
            .await
            .map_err(|error| format!("刪除舊版失敗：{error}"))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "maimotion-self-update-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn reads_updated_from_argument() {
        let args = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            previous_from_args(args(&["app.exe", "--updated-from", "C:/old.exe"])),
            Some(PathBuf::from("C:/old.exe"))
        );
        assert_eq!(
            previous_from_args(args(&["app.exe", "--updated-from=C:/old.exe"])),
            Some(PathBuf::from("C:/old.exe"))
        );
        assert_eq!(previous_from_args(args(&["app.exe"])), None);
        let version = |list: &[&str]| previous_version_from_args(args(list));
        assert_eq!(
            version(&["app", "--updated-from-version", "1.4.0"]).as_deref(),
            Some("1.4.0")
        );
        assert_eq!(
            version(&["app", "--updated-from-version=1.4"]).as_deref(),
            Some("1.4")
        );
        // 版本號會顯示在畫面上，只收數字與點。
        assert_eq!(
            version(&["app", "--updated-from-version", "1.4.0; rm"]),
            None
        );
        assert_eq!(version(&["app", "--updated-from-version", "1..0"]), None);
        assert_eq!(version(&["app", "--updated-from-version"]), None);
        assert_eq!(version(&["app", "--updated-from", "/old"]), None);
        assert_eq!(
            previous_from_args(args(&["app.exe", "--updated-from"])),
            None
        );
    }

    fn app_bytes() -> Vec<u8> {
        [b"MZ...".as_slice(), APP_MARKER, b"...".as_slice()].concat()
    }

    #[test]
    fn only_this_apps_exe_beside_us_is_removable() {
        let dir = temp_dir("removable");
        let old = dir.join("old.exe");
        let current = dir.join("new.exe");
        let text = dir.join("notes.txt");
        let foreign = dir.join("other-program.exe");
        std::fs::write(&old, app_bytes()).unwrap();
        std::fs::write(&current, app_bytes()).unwrap();
        std::fs::write(&text, app_bytes()).unwrap();
        std::fs::write(&foreign, b"MZ other program").unwrap();
        assert!(removable_previous(&old, &current));
        assert!(!removable_previous(&current, &current));
        assert!(!removable_previous(&text, &current));
        assert!(!removable_previous(&foreign, &current));
        assert!(!removable_previous(&dir.join("missing.exe"), &current));
        // 別的資料夾裡的舊版不刪，即使內容是本程式。
        let elsewhere = temp_dir("removable-elsewhere");
        let away = elsewhere.join("old.exe");
        std::fs::write(&away, app_bytes()).unwrap();
        assert!(!removable_previous(&away, &current));
        remove_previous(&old).unwrap();
        assert!(!old.exists());
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&elsewhere);
    }

    fn appimage_bytes() -> Vec<u8> {
        [
            b"\x7fELF\x02\x01\x01\0AI\x02\0\0\0\0\0".as_slice(),
            &[0u8; 64],
        ]
        .concat()
    }

    #[test]
    fn only_this_apps_appimage_beside_us_is_removable() {
        let dir = temp_dir("removable-appimage");
        let old = dir.join("MaiMotionDemo-v1.4.0-linux-x64.AppImage");
        let current = dir.join("MaiMotionDemo-v1.5.0-linux-x64.AppImage");
        let other_app = dir.join("Krita-5.2.AppImage");
        let not_appimage = dir.join("MaiMotionDemo-notes.AppImage");
        std::fs::write(&old, appimage_bytes()).unwrap();
        std::fs::write(&current, appimage_bytes()).unwrap();
        std::fs::write(&other_app, appimage_bytes()).unwrap();
        std::fs::write(&not_appimage, b"just text, long enough to read").unwrap();
        assert!(removable_previous(&old, &current));
        assert!(!removable_previous(&current, &current));
        assert!(!removable_previous(&other_app, &current));
        assert!(!removable_previous(&not_appimage, &current));
        assert_eq!(previous_version(&old).as_deref(), Some("1.4.0"));
        // 改過檔名（沒有版本號）的舊版讀不到版本，但仍是本程式。
        let renamed = dir.join("maimotion.appimage");
        std::fs::write(&renamed, appimage_bytes()).unwrap();
        assert!(removable_previous(&renamed, &current));
        assert_eq!(previous_version(&renamed), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn install_result_reads_the_pkexec_exit_code() {
        assert_eq!(install_result(Some(0), ""), Ok(()));
        assert_eq!(
            install_result(
                Some(126),
                "Error executing command as another user: Request dismissed"
            ),
            Err(INSTALL_CANCELLED.to_string())
        );
        assert!(install_result(Some(127), "")
            .unwrap_err()
            .contains("管理員驗證"));
        let apt = "Reading package lists...\n\nE: Could not get lock /var/lib/dpkg/lock-frontend.\nE: Unable to acquire the dpkg frontend lock\n";
        let error = install_result(Some(100), apt).unwrap_err();
        assert!(error.starts_with("安裝新版失敗："), "{error}");
        assert!(
            error.contains("Unable to acquire the dpkg frontend lock"),
            "{error}"
        );
        assert_eq!(install_result(None, "").unwrap_err(), "安裝新版失敗");
    }

    #[test]
    fn install_refuses_a_missing_file_or_hash() {
        let dir = temp_dir("install");
        let deb = dir.join("MaiMotionDemo-v1.5.0-linux-x64.deb");
        let hash = "a".repeat(64);
        assert!(install_package(&deb, &hash).is_err());
        std::fs::write(&deb, b"not a real package").unwrap();
        assert!(install_package(&deb, "").unwrap_err().contains("驗證資料"));
        assert!(install_package(&deb, "zz")
            .unwrap_err()
            .contains("驗證資料"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 安裝步驟本身（不經 pkexec、不用管理員）：用假的 apt-get 確認它只安裝核對過雜湊的那一份複本，
    /// 雜湊不符就不會呼叫 apt-get。
    #[cfg(target_os = "linux")]
    #[test]
    fn install_script_checks_the_hash_before_apt() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("install-script");
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let log = dir.join("apt.log");
        let apt = bin.join("apt-get");
        std::fs::write(
            &apt,
            format!(
                "#!/bin/sh\nfor last; do :; done\necho \"$@\" > '{log}'\nsha256sum \"$last\" | cut -d' ' -f1 >> '{log}'\n",
                log = log.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&apt, std::fs::Permissions::from_mode(0o755)).unwrap();
        let deb = dir.join("new.deb");
        std::fs::write(&deb, b"package contents").unwrap();
        let hash = hex(&Sha256::digest(b"package contents"));
        let path = format!(
            "{}:{}",
            bin.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let run = |hash: &str| {
            Command::new("/bin/sh")
                .args(["-c", INSTALL_SCRIPT, "maimotion-update"])
                .arg(&deb)
                .arg(hash)
                .env("PATH", &path)
                .output()
                .unwrap()
        };
        let ok = run(&hash);
        assert!(
            ok.status.success(),
            "{}",
            String::from_utf8_lossy(&ok.stderr)
        );
        let logged = std::fs::read_to_string(&log).unwrap();
        let mut lines = logged.lines();
        let args = lines.next().unwrap();
        assert!(args.contains(" install -y /"), "{args}");
        assert!(args.ends_with("/MaiMotionDemo.deb"), "{args}");
        // apt 拿到的是複本，不是使用者資料夾裡的那個檔案；內容相同。
        assert!(!args.contains(deb.to_str().unwrap()), "{args}");
        assert_eq!(lines.next().unwrap(), hash);
        // 複本用完就刪。
        let copy = args.rsplit(' ').next().unwrap();
        assert!(copy.starts_with('/') && !Path::new(copy).exists(), "{copy}");
        std::fs::remove_file(&log).unwrap();
        let bad = run(&"0".repeat(64));
        assert!(!bad.status.success());
        assert!(!log.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 下載好的更新檔要能執行（AppImage 沒有執行權限就開不起來）。
    #[cfg(unix)]
    #[test]
    fn update_file_is_made_executable() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("executable");
        let file = dir.join("new.AppImage");
        std::fs::write(&file, appimage_bytes()).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        make_executable(&file).unwrap();
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o111, 0o111);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 模擬版本資源：VS_VERSIONINFO 開頭（長度、值長度、型別）、鍵名、對齊補零、VS_FIXEDFILEINFO。
    fn version_info(major: u16, minor: u16, patch: u16, padding: usize) -> Vec<u8> {
        let mut bytes = b"MZ\x90\0garbage \xBD\x04\xEF\xFE not the resource".to_vec();
        bytes.extend_from_slice(&[0x5C, 0x03, 0x34, 0x00, 0x00, 0x00]);
        bytes.extend_from_slice(
            &"VS_VERSION_INFO\0"
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<u8>>(),
        );
        bytes.extend(std::iter::repeat_n(0u8, padding));
        let ms = (u32::from(major) << 16) | u32::from(minor);
        let ls = u32::from(patch) << 16;
        for dword in [0xFEEF_04BDu32, 0x0001_0000, ms, ls, ms, ls] {
            bytes.extend_from_slice(&dword.to_le_bytes());
        }
        bytes.extend_from_slice(&[0; 28]);
        bytes
    }

    #[test]
    fn reads_the_version_resource() {
        assert_eq!(
            version_resource(&version_info(1, 1, 0, 0)).as_deref(),
            Some("1.1.0")
        );
        assert_eq!(
            version_resource(&version_info(0, 12, 3, 2)).as_deref(),
            Some("0.12.3")
        );
        // 只有簽章、沒有鍵名的位元組不算。
        assert_eq!(version_resource(b"\xBD\x04\xEF\xFE\0\0\x01\0"), None);
        let mut cut = version_info(1, 1, 0, 0);
        cut.truncate(cut.len() - 40);
        assert_eq!(version_resource(&cut), None);
    }

    #[test]
    fn reads_the_version_in_the_file_name() {
        let name = |name: &str| version_in_name(Path::new(name));
        assert_eq!(
            name("C:/apps/MaiMotionDemo-v1.1.0-windows-x64.exe").as_deref(),
            Some("1.1.0")
        );
        assert_eq!(name("MaiMotionDemo-V0.4.12.exe").as_deref(), Some("0.4.12"));
        assert_eq!(name("mai-motion-demo.exe"), None);
        assert_eq!(name("MaiMotionDemo-v1.1.exe"), None);
    }

    #[test]
    fn previous_version_prefers_the_resource() {
        let dir = temp_dir("previous-version");
        let named = dir.join("MaiMotionDemo-v1.0.9-windows-x64.exe");
        std::fs::write(&named, version_info(1, 1, 0, 0)).unwrap();
        assert_eq!(previous_version(&named).as_deref(), Some("1.1.0"));
        std::fs::write(&named, app_bytes()).unwrap();
        assert_eq!(previous_version(&named).as_deref(), Some("1.0.9"));
        let plain = dir.join("old.exe");
        std::fs::write(&plain, app_bytes()).unwrap();
        assert_eq!(previous_version(&plain), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 讀實際建置的執行檔：`cargo build --release` 之後
    /// `cargo test -- --ignored reads_the_built_exe_version`。
    #[test]
    #[ignore]
    fn reads_the_built_exe_version() {
        let exe = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/release/mai-motion-demo.exe");
        assert_eq!(
            previous_version(&exe).as_deref(),
            Some(env!("CARGO_PKG_VERSION"))
        );
    }

    #[test]
    fn marker_matches_the_app_identifier() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(
            config["identifier"].as_str().unwrap().as_bytes(),
            APP_MARKER
        );
    }

    #[test]
    fn rejects_foreign_or_odd_assets() {
        let dir = temp_dir("reject");
        let exe = dir.join("app.exe");
        let client = build_client().unwrap();
        let asset = |url: &str, name: &str, size: u64| UpdateAsset {
            name: name.into(),
            url: url.into(),
            size,
            sha256: None,
        };
        let run = |asset: UpdateAsset| {
            tauri::async_runtime::block_on(download(&client, &asset, EXE, &exe, None, |_| {}))
        };
        assert!(run(asset("https://example.com/x.exe", "x.exe", 10)).is_err());
        assert!(run(asset(&format!("{ASSET_URL_PREFIX}v1/x.zip"), "x.zip", 10)).is_err());
        assert!(run(asset(
            &format!("{ASSET_URL_PREFIX}v1/x.exe"),
            "../x.exe",
            10
        ))
        .is_err());
        assert!(run(asset(&format!("{ASSET_URL_PREFIX}v1/x.exe"), "x.exe", 0)).is_err());
        // 檔案類型要符合這個平台的更新檔：AppImage 版不收 exe，反過來也一樣。
        let appimage = |asset: UpdateAsset| {
            tauri::async_runtime::block_on(download(&client, &asset, APPIMAGE, &exe, None, |_| {}))
        };
        assert!(appimage(asset(&format!("{ASSET_URL_PREFIX}v1/x.exe"), "x.exe", 10)).is_err());
        assert!(run(asset(
            &format!("{ASSET_URL_PREFIX}v1/x.AppImage"),
            "x.AppImage",
            10
        ))
        .is_err());
        // .deb 也只收 .deb，而且只收本專案的網址。
        let package = |asset: UpdateAsset| {
            tauri::async_runtime::block_on(download_package(&client, &asset, &dir, |_| {}))
        };
        assert!(package(asset(&format!("{ASSET_URL_PREFIX}v1/x.exe"), "x.exe", 10)).is_err());
        assert!(package(asset("https://example.com/x.deb", "x.deb", 10)).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 實際連網：下載 v0.4.0 的執行檔並驗證 SHA-256，也測雜湊不符會被拒絕。
    /// `cargo test -- --ignored live_download_release`。
    #[test]
    #[ignore]
    fn live_download_release() {
        let dir = temp_dir("live");
        let exe = dir.join("old.exe");
        std::fs::write(&exe, b"old").unwrap();
        let client = build_client().unwrap();
        let good = UpdateAsset {
            name: "MaiMotionDemo-v0.4.0-windows-x64.exe".into(),
            url: format!("{ASSET_URL_PREFIX}v0.4.0/MaiMotionDemo-v0.4.0-windows-x64.exe"),
            size: 13_737_472,
            sha256: Some("8ac1afe1a1f0a593be08e2e2fa310f0b7b8238edaf0ea5ee5445ffed5663ed8c".into()),
        };
        let mut last = 0;
        let done = tauri::async_runtime::block_on(download(&client, &good, EXE, &exe, None, |p| {
            last = p.downloaded
        }))
        .unwrap();
        assert_eq!(last, good.size);
        assert!(!done.fallback);
        assert_eq!(std::fs::metadata(&done.path).unwrap().len(), good.size);
        let _ = std::fs::remove_file(&done.path);
        let bad = UpdateAsset {
            sha256: Some("0".repeat(64)),
            ..good
        };
        let error =
            tauri::async_runtime::block_on(download(&client, &bad, EXE, &exe, None, |_| {}))
                .unwrap_err();
        assert!(error.contains("SHA-256"), "{error}");
        assert!(!dir.join(&bad.name).exists());
        assert!(!dir.join(format!(".{}.download", bad.name)).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
