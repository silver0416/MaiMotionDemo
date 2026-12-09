//! Dropbox 的 App 資料夾（`Apps/MaiMotionDemo/`）後端（docs/CLOUD_SYNC.md「API 直連」）。
//!
//! - 路徑就是 App 資料夾裡的路徑（前面加 `/`），唯一、不分大小寫；上傳用 overwrite，父資料夾 Dropbox 會自動建。
//! - 變更位置是 `list_folder` 的 cursor，前面加 `dropbox:`；cursor 失效（reset）時從頭列一次。
//! - 使用者看得到這個資料夾，可能自己放了別的檔案：列出來的路徑由 mod.rs 再篩一次。

use super::oauth::{self, Session};
use super::SyncError;
use serde::Deserialize;

const API: &str = "https://api.dropboxapi.com/2";
const CONTENT: &str = "https://content.dropboxapi.com/2";
const CURSOR_PREFIX: &str = "dropbox:";
const FILE_LIMIT: usize = 32 * 1024 * 1024;
const JSON_LIMIT: usize = 8 * 1024 * 1024;

#[derive(Deserialize)]
pub struct Account {
    pub account_id: String,
    pub name: AccountName,
    #[serde(default)]
    pub email: Option<String>,
}

#[derive(Deserialize)]
pub struct AccountName {
    #[serde(default)]
    pub display_name: Option<String>,
}

#[derive(Deserialize)]
struct ListResult {
    #[serde(default)]
    entries: Vec<Entry>,
    cursor: String,
    has_more: bool,
}

#[derive(Deserialize)]
struct Entry {
    #[serde(rename = ".tag")]
    tag: String,
    #[serde(default)]
    path_display: Option<String>,
}

#[derive(Deserialize, Default)]
struct ApiError {
    #[serde(default)]
    error_summary: String,
}

pub struct Dropbox {
    pub session: Session,
}

impl Dropbox {
    pub fn new(session: Session) -> Self {
        Self { session }
    }

    /// 呼叫 RPC 端點（參數是 JSON 本文、回應是 JSON）。
    async fn rpc<T: for<'de> Deserialize<'de>>(
        &mut self,
        route: &str,
        args: &serde_json::Value,
    ) -> Result<T, SyncError> {
        let url = format!("{API}/{route}");
        let body = args.to_string();
        let response = self
            .session
            .send(|http, token| {
                http.post(&url)
                    .bearer_auth(token)
                    .header(reqwest::header::CONTENT_TYPE, "application/json")
                    .body(body.clone())
            })
            .await?;
        let response = check(response).await?;
        let bytes = oauth::read_limited(response, JSON_LIMIT).await?;
        serde_json::from_slice(&bytes)
            .map_err(|error| SyncError::other(format!("Dropbox 的回應無法解析：{error}")))
    }

    pub async fn account(&mut self) -> Result<Account, SyncError> {
        self.rpc("users/get_current_account", &serde_json::Value::Null)
            .await
    }

    /// cursor 之後有變的檔案路徑與新的 cursor；沒有 cursor（或 cursor 失效）時列出全部。
    pub async fn changes(
        &mut self,
        cursor: Option<String>,
    ) -> Result<(Vec<String>, String), SyncError> {
        let mut paths = Vec::new();
        let mut list = match cursor
            .as_deref()
            .and_then(|cursor| cursor.strip_prefix(CURSOR_PREFIX))
        {
            Some(cursor) => match self
                .rpc(
                    "files/list_folder/continue",
                    &serde_json::json!({ "cursor": cursor }),
                )
                .await
            {
                Err(error) if error.message.starts_with(RESET) => self.list_all().await?,
                result => result?,
            },
            None => self.list_all().await?,
        };
        loop {
            for entry in &list.entries {
                // 刪掉的檔案不用回報（讀不到就當沒有），資料夾也不用。
                if entry.tag == "file" {
                    if let Some(path) = entry
                        .path_display
                        .as_deref()
                        .and_then(|path| path.strip_prefix('/'))
                    {
                        paths.push(path.to_string());
                    }
                }
            }
            if !list.has_more {
                break;
            }
            list = self
                .rpc(
                    "files/list_folder/continue",
                    &serde_json::json!({ "cursor": list.cursor }),
                )
                .await?;
        }
        paths.sort();
        paths.dedup();
        Ok((paths, format!("{CURSOR_PREFIX}{}", list.cursor)))
    }

    async fn list_all(&mut self) -> Result<ListResult, SyncError> {
        self.rpc(
            "files/list_folder",
            &serde_json::json!({ "path": "", "recursive": true, "include_deleted": false, "limit": 2000 }),
        )
        .await
    }

    /// 檔案內容；不存在時回傳 None。
    pub async fn read(&mut self, path: &str) -> Result<Option<String>, SyncError> {
        let arg = header_json(&serde_json::json!({ "path": format!("/{path}") }));
        let response = self
            .session
            .send(|http, token| {
                http.post(format!("{CONTENT}/files/download"))
                    .bearer_auth(token)
                    .header("Dropbox-API-Arg", arg.clone())
            })
            .await?;
        match check(response).await {
            Ok(response) => {
                let bytes = oauth::read_limited(response, FILE_LIMIT).await?;
                String::from_utf8(bytes)
                    .map(Some)
                    .map_err(|_| SyncError::other(format!("雲端上的 {path} 不是文字檔")))
            }
            Err(error) if error.message.starts_with(NOT_FOUND) => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub async fn write(&mut self, path: &str, text: String) -> Result<(), SyncError> {
        let arg = header_json(&serde_json::json!({
            "path": format!("/{path}"),
            "mode": "overwrite",
            "autorename": false,
            "mute": true,
        }));
        let response = self
            .session
            .send(|http, token| {
                http.post(format!("{CONTENT}/files/upload"))
                    .bearer_auth(token)
                    .header("Dropbox-API-Arg", arg.clone())
                    .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
                    .body(text.clone())
            })
            .await?;
        check(response).await.map(|_| ())
    }
}

/// check() 回傳的訊息開頭，給呼叫端分辨特定錯誤。
const NOT_FOUND: &str = "Dropbox 上找不到";
const RESET: &str = "Dropbox 的變更位置已失效";

/// 2xx 以外轉成錯誤（https://www.dropbox.com/developers/documentation/http/documentation#error-handling）。
async fn check(response: reqwest::Response) -> Result<reqwest::Response, SyncError> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let bytes = oauth::read_limited(response, JSON_LIMIT)
        .await
        .unwrap_or_default();
    let summary = serde_json::from_slice::<ApiError>(&bytes)
        .map(|error| error.error_summary)
        .unwrap_or_else(|_| String::from_utf8_lossy(&bytes).chars().take(200).collect());
    match status.as_u16() {
        401 => Err(SyncError::auth("Dropbox 的授權已失效，請重新連結".into())),
        409 if summary.starts_with("path/not_found") => {
            Err(SyncError::other(format!("{NOT_FOUND}檔案")))
        }
        409 if summary.starts_with("reset") => Err(SyncError::other(RESET.into())),
        409 if summary.contains("insufficient_space") => {
            Err(SyncError::other("Dropbox 的空間已滿".into()))
        }
        429 => Err(SyncError::busy("Dropbox 暫時限制了存取次數".into())),
        code if code >= 500 => Err(SyncError::busy(format!("Dropbox 暫時無法回應（{status}）"))),
        _ => Err(SyncError::other(format!(
            "Dropbox 回報錯誤（{status}）：{summary}"
        ))),
    }
}

/// Dropbox-API-Arg 標頭只能放 ASCII：非 ASCII 字元換成 \uXXXX。
fn header_json(value: &serde_json::Value) -> String {
    let mut out = String::new();
    for c in value.to_string().chars() {
        if c.is_ascii() && !c.is_ascii_control() {
            out.push(c);
        } else {
            let mut units = [0u16; 2];
            for unit in c.encode_utf16(&mut units) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_json_escapes_non_ascii() {
        let arg = header_json(&serde_json::json!({ "path": "/devices/a/練習.json" }));
        assert_eq!(arg, "{\"path\":\"/devices/a/\\u7df4\\u7fd2.json\"}");
        assert!(arg.is_ascii());
        // 補充平面的字元拆成兩個 UTF-16 單位。
        assert_eq!(header_json(&serde_json::json!("😀")), "\"\\ud83d\\ude00\"");
    }

    #[test]
    fn list_result_parses_files_folders_and_deletions() {
        let list: ListResult = serde_json::from_str(
            r#"{"entries":[
                {".tag":"folder","name":"charts","path_lower":"/charts","path_display":"/charts","id":"id:1"},
                {".tag":"file","name":"a.txt","path_lower":"/charts/a.txt","path_display":"/charts/a.txt","id":"id:2","rev":"1","size":3},
                {".tag":"deleted","name":"b.json","path_lower":"/b.json","path_display":"/b.json"}
            ],"cursor":"C1","has_more":false}"#,
        )
        .unwrap();
        let files: Vec<_> = list
            .entries
            .iter()
            .filter(|entry| entry.tag == "file")
            .collect();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path_display.as_deref(), Some("/charts/a.txt"));
        assert_eq!(list.cursor, "C1");
    }
}
