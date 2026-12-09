//! 雲端的 refresh token 存放處。
//!
//! - Windows：認證管理員；macOS：鑰匙圈（keyring crate）。
//! - Linux：App 資料夾裡只有自己能讀的檔案（權限 600）。Secret Service 不是每台都有，
//!   AppImage 也不好測；這個權杖只能讀寫 App 自己的雲端資料夾。

use super::SyncError;
use tauri::AppHandle;

#[cfg(any(windows, target_os = "macos"))]
mod store {
    use super::SyncError;
    use keyring::{Entry, Error};
    use tauri::AppHandle;

    const SERVICE: &str = "MaiMotionDemo";

    fn entry(provider: &str) -> Result<Entry, SyncError> {
        Entry::new(SERVICE, &format!("sync-{provider}")).map_err(failure)
    }

    fn failure(error: Error) -> SyncError {
        SyncError::other(format!("無法存取系統的認證儲存區：{error}"))
    }

    pub fn save(_app: &AppHandle, provider: &str, secret: &str) -> Result<(), SyncError> {
        entry(provider)?.set_password(secret).map_err(failure)
    }

    pub fn load(_app: &AppHandle, provider: &str) -> Result<Option<String>, SyncError> {
        match entry(provider)?.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(Error::NoEntry) => Ok(None),
            Err(error) => Err(failure(error)),
        }
    }

    pub fn delete(_app: &AppHandle, provider: &str) -> Result<(), SyncError> {
        match entry(provider)?.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(error) => Err(failure(error)),
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod store {
    use super::SyncError;
    use std::path::PathBuf;
    use tauri::AppHandle;

    fn path(app: &AppHandle, provider: &str) -> Result<PathBuf, SyncError> {
        Ok(super::super::sync_dir(app)?.join(format!("{provider}.token")))
    }

    pub fn save(app: &AppHandle, provider: &str, secret: &str) -> Result<(), SyncError> {
        use std::io::Write;
        let target = path(app, provider)?;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(&target)
            .map_err(|error| SyncError::other(format!("無法保存授權：{error}")))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o600));
        }
        file.write_all(secret.as_bytes())
            .map_err(|error| SyncError::other(format!("無法保存授權：{error}")))
    }

    pub fn load(app: &AppHandle, provider: &str) -> Result<Option<String>, SyncError> {
        match std::fs::read_to_string(path(app, provider)?) {
            Ok(secret) => Ok(Some(secret.trim().to_string()).filter(|secret| !secret.is_empty())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(SyncError::other(format!("無法讀取授權：{error}"))),
        }
    }

    pub fn delete(app: &AppHandle, provider: &str) -> Result<(), SyncError> {
        match std::fs::remove_file(path(app, provider)?) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(SyncError::other(format!("無法刪除授權：{error}"))),
        }
    }
}

pub fn save(app: &AppHandle, provider: &str, secret: &str) -> Result<(), SyncError> {
    store::save(app, provider, secret)
}

pub fn load(app: &AppHandle, provider: &str) -> Result<Option<String>, SyncError> {
    store::load(app, provider)
}

pub fn delete(app: &AppHandle, provider: &str) -> Result<(), SyncError> {
    store::delete(app, provider)
}
