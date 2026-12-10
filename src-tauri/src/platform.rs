//! 各平台包裝方式的差異，主要是 Linux：
//! - 這份程式是哪一種包裝（Windows 單一 exe、AppImage、.deb…），更新流程據此決定。
//! - AppImage 的 AppRun 為了讓內附的 GTK、GStreamer 找到自己的檔案，設了一批環境變數；
//!   由程式開啟的外部程式（瀏覽器、yt-dlp、外掛、更新後的新版）不該繼承這些變數。
//! - Linux 的視窗大小：螢幕放不下預設大小時縮小，X11 上照文字縮放倍率放大。

use std::path::{Path, PathBuf};
use std::process::Command;

/// 這份程式的包裝方式。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Package {
    /// Windows 的單一 exe。
    WindowsExe,
    /// Linux 的 AppImage（單一檔案，可以在程式內換成新版）。
    AppImage,
    /// Linux 裝在系統路徑的套件（.deb）；更新要用系統的套件管理員。
    Deb,
    /// macOS 的 .app。
    MacApp,
    /// 其他：直接執行的執行檔（例如自己編譯的）。
    Binary,
}

impl Package {
    /// 前端用的名稱（見 frontend/src/lib/types.ts 的 AppPackage）。
    pub fn as_str(self) -> &'static str {
        match self {
            Package::WindowsExe => "exe",
            Package::AppImage => "appimage",
            Package::Deb => "deb",
            Package::MacApp => "app",
            Package::Binary => "binary",
        }
    }

    /// 可以在程式內更新的附件檔名結尾；這種包裝不能在程式內更新時是 None。
    pub fn asset_suffix(self) -> Option<&'static str> {
        match self {
            Package::WindowsExe => Some("-windows-x64.exe"),
            Package::AppImage if cfg!(target_arch = "x86_64") => Some("-linux-x64.AppImage"),
            // .deb 要靠 pkexec（跳出密碼視窗）與 apt-get 安裝，系統上沒有就只能手動更新。
            Package::Deb
                if cfg!(target_arch = "x86_64") && on_path("pkexec") && on_path("apt-get") =>
            {
                Some("-linux-x64.deb")
            }
            _ => None,
        }
    }

    /// Release 發布後才由 GitHub Actions 建置、晚一點才附上的檔案（檔名結尾）。
    /// Windows 版在發布時就附上，自己編譯的沒有對應的檔案，都是 None。
    pub fn late_asset_suffix(self) -> Option<&'static str> {
        match self {
            Package::AppImage => Some("-linux-x64.AppImage"),
            Package::Deb => Some("-linux-x64.deb"),
            Package::MacApp => Some("-macos-universal.zip"),
            Package::WindowsExe | Package::Binary => None,
        }
    }
}

/// PATH 裡找得到這個程式。
fn on_path(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join(program).is_file()))
}

pub fn package() -> Package {
    if cfg!(windows) {
        Package::WindowsExe
    } else if cfg!(target_os = "macos") {
        Package::MacApp
    } else if appimage().is_some() {
        Package::AppImage
    } else if installed_package() {
        Package::Deb
    } else {
        Package::Binary
    }
}

/// 是不是套件管理員裝的：Tauri 打包 .deb 時會在執行檔裡記下包裝種類；
/// 記號讀不到時（例如別人重新打包）看執行檔是不是在系統路徑。
fn installed_package() -> bool {
    use tauri::utils::{config::BundleType, platform::bundle_type};
    cfg!(target_os = "linux")
        && (matches!(bundle_type(), Some(BundleType::Deb | BundleType::Rpm))
            || std::env::current_exe()
                .is_ok_and(|exe| exe.starts_with("/usr") || exe.starts_with("/opt")))
}

/// 目前執行的 AppImage 檔案；不是從 AppImage 執行時是 None。
pub fn appimage() -> Option<PathBuf> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let appdir = appdir()?;
    let file = PathBuf::from(std::env::var_os("APPIMAGE")?);
    // 由別的 AppImage 程式開啟時也會繼承到 APPIMAGE 與 APPDIR，要確認執行檔真的在 APPDIR 裡。
    let inside = std::env::current_exe().is_ok_and(|exe| in_dir(&exe, &appdir));
    (inside && file.is_file()).then_some(file)
}

fn appdir() -> Option<PathBuf> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    std::env::var_os("APPDIR")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
}

fn in_dir(path: &Path, dir: &Path) -> bool {
    match (path.canonicalize(), dir.canonicalize()) {
        (Ok(path), Ok(dir)) => path.starts_with(dir),
        _ => path.starts_with(dir),
    }
}

/// 更新時要換掉的檔案：AppImage 是 .AppImage 檔本身（執行檔在唯讀的掛載點裡），其他是執行檔。
pub fn package_file() -> Result<PathBuf, String> {
    if let Some(file) = appimage() {
        return Ok(file);
    }
    std::env::current_exe().map_err(|error| format!("找不到目前的程式：{error}"))
}

/// AppRun 固定寫入（值裡不含 AppImage 路徑）的變數。
#[cfg(target_os = "linux")]
const APPIMAGE_ONLY: &[&str] = &[
    "APPIMAGE",
    "APPDIR",
    "ARGV0",
    "OWD",
    "GDK_BACKEND",
    "GTK_THEME",
    "GST_REGISTRY_REUSE_PLUGIN_SCANNER",
];

/// 外部程式要用的環境變數：拿掉 AppImage 的 AppRun 設的那些，回傳要改的項目（None 是移除）。
/// 值裡有指到 AppImage 內部的路徑就去掉那一段，整個值都是就移除變數。
#[cfg(target_os = "linux")]
fn host_env_changes(
    appdir: &Path,
    vars: impl IntoIterator<Item = (std::ffi::OsString, std::ffi::OsString)>,
) -> Vec<(std::ffi::OsString, Option<std::ffi::OsString>)> {
    use std::ffi::{OsStr, OsString};
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    let appdir = appdir.as_os_str().as_bytes();
    let inside = |entry: &[u8]| {
        !appdir.is_empty() && entry.windows(appdir.len()).any(|window| window == appdir)
    };
    let mut changes = Vec::new();
    for (key, value) in vars {
        if APPIMAGE_ONLY.iter().any(|name| key == OsStr::new(name)) {
            changes.push((key, None));
            continue;
        }
        let bytes = value.as_bytes();
        if !inside(bytes) {
            continue;
        }
        let kept: Vec<&[u8]> = bytes
            .split(|byte| *byte == b':')
            .filter(|entry| !entry.is_empty() && !inside(entry))
            .collect();
        let value = (!kept.is_empty()).then(|| OsString::from_vec(kept.join(&b':')));
        changes.push((key, value));
    }
    changes
}

/// 讓由程式開啟的外部程式用使用者系統原本的環境，而不是 AppImage 的。
/// 不是從 AppImage 執行時什麼都不做。
///
/// 工作目錄也一併換掉：AppImage 的 AppRun 會把工作目錄切到掛載點裡（WebKit 靠它找自己的程序，
/// 所以 App 本身不能改），外部程式繼承的話，App 關掉後掛載點會因為還有人用而卸不掉。
/// 要指定別的工作目錄，在呼叫這個函式之後再設。
pub fn host_env(command: &mut Command) {
    #[cfg(target_os = "linux")]
    if let Some(appdir) = appdir() {
        for (key, value) in host_env_changes(&appdir, std::env::vars_os()) {
            match value {
                Some(value) => command.env(key, value),
                None => command.env_remove(key),
            };
        }
        // OWD 是 AppImage 啟動時原本的工作目錄。
        let original = std::env::var_os("OWD")
            .map(PathBuf::from)
            .filter(|dir| dir.is_dir() && !in_dir(dir, &appdir));
        command.current_dir(original.unwrap_or_else(|| PathBuf::from("/")));
    }
    #[cfg(not(target_os = "linux"))]
    let _ = command;
}

/// 只開 http(s) 網址。
fn web_url(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
}

/// 用系統預設瀏覽器開啟網址。
/// AppImage 裡自己執行 xdg-open 並換回系統的環境：照原樣繼承的話，瀏覽器還沒開著時會帶著
/// AppImage 的 GTK 設定啟動（強制 X11、固定的佈景主題、指到 AppImage 內部的輸入法與圖示模組），
/// App 關掉後那些路徑就不存在了。
pub fn open_url(app: &tauri::AppHandle, url: &str) -> Result<(), String> {
    if !web_url(url) {
        return Err("只能開啟 http 或 https 網址".into());
    }
    #[cfg(target_os = "linux")]
    if appdir().is_some() {
        let mut command = Command::new("xdg-open");
        command
            .arg(url)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        host_env(&mut command);
        let mut child = command
            .spawn()
            .map_err(|error| format!("無法開啟瀏覽器：{error}"))?;
        // xdg-open 交給瀏覽器後就結束；等它結束才不會留下殭屍程序。
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        return Ok(());
    }
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|error| format!("無法開啟瀏覽器：{error}"))
}

/// 讓外部程式自成一個程序群組，結束時才能連同它開的子程序一起結束（見 `kill_group`）。
pub fn own_process_group(command: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(not(unix))]
    let _ = command;
}

/// 結束 `own_process_group` 開的程序與它的子程序（yt-dlp 是 PyInstaller 單檔，真正工作的是子程序，
/// 還會再開 Deno）。
#[cfg(unix)]
pub fn kill_group(pid: u32) {
    let _ = Command::new("kill")
        .args(["-TERM", "--", &format!("-{pid}")])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

// ---------------------------------------------------------------------------
// Linux 的視窗大小

/// 網頁內容相對於視窗座標的放大倍率（只有 Linux 不是 1）。
/// WebKitGTK 會照 GTK 的文字 DPI（gtk-xft-dpi，X11 上就是 Xft.dpi）放大整個網頁，但視窗大小不會跟著變：
/// KDE Wayland 150% 縮放下經 XWayland 執行（AppImage 固定用 X11）時，1440×960 的視窗裡只剩 960×640 的版面。
#[cfg(target_os = "linux")]
static CONTENT_SCALE: std::sync::OnceLock<f64> = std::sync::OnceLock::new();

/// 讀取文字 DPI；GTK 只能在主執行緒用，所以啟動時（setup）先讀好。
#[cfg(target_os = "linux")]
pub fn init_content_scale() {
    use gtk::prelude::*;
    let dpi = gtk::Settings::default().map_or(0, |settings| settings.gtk_xft_dpi());
    let scale = if dpi > 0 {
        f64::from(dpi) / 1024.0 / 96.0
    } else {
        1.0
    };
    let _ = CONTENT_SCALE.set(scale.clamp(1.0, 4.0));
}

/// 視窗的預設大小與最小大小（CSS 像素）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowSize {
    pub width: f64,
    pub height: f64,
    pub min_width: f64,
    pub min_height: f64,
}

/// 預留給標題列的高度（CSS 像素）。
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const TITLE_BAR: f64 = 40.0;

/// 螢幕放得下的視窗大小（視窗座標）。`work` 是螢幕可用範圍，`panels_known` 為 false 表示
/// 可用範圍沒有扣掉工作列（Wayland 上問不到），要自己留。回傳 None 表示預設大小不用改。
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn fitted(
    wanted: WindowSize,
    content_scale: f64,
    work: (f64, f64),
    panels_known: bool,
) -> Option<WindowSize> {
    // 問不到工作列時預留的高度（和標題列一樣，跟著內容倍率放大）。
    const PANEL: f64 = 48.0;
    const MARGIN: f64 = 8.0;
    let reserved = TITLE_BAR + MARGIN + if panels_known { 0.0 } else { PANEL };
    let max_width = (work.0 - 2.0 * MARGIN * content_scale).max(320.0);
    let max_height = (work.1 - reserved * content_scale).max(240.0);
    let width = (wanted.width * content_scale).min(max_width).round();
    let height = (wanted.height * content_scale).min(max_height).round();
    let fitted = WindowSize {
        width,
        height,
        min_width: (wanted.min_width * content_scale).min(width).round(),
        min_height: (wanted.min_height * content_scale).min(height).round(),
    };
    (fitted != wanted).then_some(fitted)
}

/// 視窗建立後呼叫：預設大小超出螢幕就縮到放得下，內容有放大倍率就把視窗跟著放大。
/// 其他平台由系統處理，不用做。
#[cfg(target_os = "linux")]
pub fn fit_window(window: &tauri::WebviewWindow, wanted: WindowSize) {
    use tauri::{LogicalSize, Size};
    let content_scale = CONTENT_SCALE.get().copied().unwrap_or(1.0);
    let monitor = window
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| window.primary_monitor().ok().flatten())
        .or_else(|| {
            window
                .available_monitors()
                .ok()
                .and_then(|list| list.into_iter().next())
        });
    let Some(monitor) = monitor else {
        return;
    };
    let scale = monitor.scale_factor().max(0.1);
    let area = *monitor.work_area();
    let full = monitor.size();
    let panels_known = area.size.width != full.width || area.size.height != full.height;
    let work = (
        f64::from(area.size.width) / scale,
        f64::from(area.size.height) / scale,
    );
    let Some(size) = fitted(wanted, content_scale, work, panels_known) else {
        return;
    };
    let _ = window.set_min_size(Some(Size::Logical(LogicalSize::new(
        size.min_width,
        size.min_height,
    ))));
    let _ = window.set_size(Size::Logical(LogicalSize::new(size.width, size.height)));
    // 放在可用範圍的正中間（連標題列一起算）。Wayland 的視窗位置由桌面決定，這一步沒有作用。
    let title_bar = TITLE_BAR * content_scale;
    let left = (work.0 - size.width).max(0.0) / 2.0;
    let top = (work.1 - size.height - title_bar).max(0.0) / 2.0;
    let _ = window.set_position(tauri::PhysicalPosition::new(
        area.position.x + (left * scale).round() as i32,
        area.position.y + (top * scale).round() as i32,
    ));
}

#[cfg(not(target_os = "linux"))]
pub fn fit_window(_: &tauri::WebviewWindow, _: WindowSize) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn host_env_drops_what_apprun_set() {
        use std::ffi::{OsStr, OsString};
        let appdir = Path::new("/tmp/.mount_MaiMotABC");
        let vars = [
            ("HOME", "/home/me"),
            ("PATH", "/usr/local/bin:/usr/bin"),
            ("APPDIR", "/tmp/.mount_MaiMotABC"),
            ("APPIMAGE", "/home/me/Apps/MaiMotionDemo.AppImage"),
            ("GDK_BACKEND", "x11"),
            ("GTK_THEME", "Adwaita:dark"),
            ("GTK_PATH", "/tmp/.mount_MaiMotABC//usr/lib/gtk-3.0"),
            (
                "GST_PLUGIN_SYSTEM_PATH_1_0",
                "/tmp/.mount_MaiMotABC/usr/lib/gstreamer-1.0",
            ),
            (
                "XDG_DATA_DIRS",
                "/tmp/.mount_MaiMotABC/usr/share:/usr/share:/usr/local/share:/var/lib/snapd/desktop",
            ),
            ("GIO_EXTRA_MODULES", "/tmp/.mount_MaiMotABC/usr/lib/x86_64-linux-gnu/gio/modules"),
        ]
        .map(|(key, value)| (OsString::from(key), OsString::from(value)));
        let changes = host_env_changes(appdir, vars);
        let change = |name: &str| {
            changes
                .iter()
                .find(|(key, _)| key == OsStr::new(name))
                .map(|(_, value)| value.as_ref().map(|value| value.to_str().unwrap()))
        };
        assert_eq!(change("HOME"), None);
        assert_eq!(change("PATH"), None);
        for removed in [
            "APPDIR",
            "APPIMAGE",
            "GDK_BACKEND",
            "GTK_THEME",
            "GTK_PATH",
            "GST_PLUGIN_SYSTEM_PATH_1_0",
            "GIO_EXTRA_MODULES",
        ] {
            assert_eq!(change(removed), Some(None), "{removed}");
        }
        assert_eq!(
            change("XDG_DATA_DIRS"),
            Some(Some("/usr/share:/usr/local/share:/var/lib/snapd/desktop"))
        );
    }

    #[test]
    fn only_web_urls_open() {
        assert!(web_url(
            "https://github.com/silver0416/MaiMotionDemo/releases"
        ));
        assert!(web_url("http://127.0.0.1:53682/"));
        assert!(!web_url("file:///etc/passwd"));
        assert!(!web_url("javascript:alert(1)"));
        assert!(!web_url("--version"));
        assert!(!web_url(""));
    }

    const MAIN: WindowSize = WindowSize {
        width: 1440.0,
        height: 960.0,
        min_width: 960.0,
        min_height: 700.0,
    };

    #[test]
    fn window_keeps_the_default_size_when_it_fits() {
        assert_eq!(fitted(MAIN, 1.0, (1920.0, 1032.0), true), None);
        assert_eq!(fitted(MAIN, 1.0, (2560.0, 1440.0), false), None);
    }

    #[test]
    fn window_shrinks_to_a_small_screen() {
        // 1920×1200、145% 的 Wayland：邏輯大小 1325×828，問不到工作列。
        let size = fitted(MAIN, 1.0, (1325.0, 828.0), false).unwrap();
        assert_eq!((size.width, size.height), (1309.0, 732.0));
        assert_eq!((size.min_width, size.min_height), (960.0, 700.0));
        // 1920×1080、200%：960×540，比最小大小還小，最小大小跟著降。
        let size = fitted(MAIN, 1.0, (960.0, 540.0), false).unwrap();
        assert_eq!((size.width, size.height), (944.0, 444.0));
        assert_eq!((size.min_width, size.min_height), (944.0, 444.0));
    }

    #[test]
    fn window_grows_with_the_content_scale() {
        // 4K、X11 文字 DPI 144（150%）：視窗座標是實體像素。
        let size = fitted(MAIN, 1.5, (3840.0, 2100.0), true).unwrap();
        assert_eq!((size.width, size.height), (2160.0, 1440.0));
        assert_eq!((size.min_width, size.min_height), (1440.0, 1050.0));
        // 1920×1200、145%、X11：放大後超出螢幕，縮到放得下。
        let size = fitted(MAIN, 1.45, (1920.0, 1137.0), true).unwrap();
        assert_eq!((size.width, size.height), (1897.0, 1067.0));
        assert_eq!((size.min_width, size.min_height), (1392.0, 1015.0));
    }
}
