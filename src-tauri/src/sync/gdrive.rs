//! Google 雲端硬碟的應用程式資料夾（`drive.appdata`）後端（docs/CLOUD_SYNC.md「雲端上的結構」）。
//!
//! - 應用程式資料夾不分子資料夾：檔名是路徑（`/` 換成 `__`），真正的路徑另存在 `appProperties.path`。
//! - 雲端允許同名檔案：同一個路徑有好幾份時讀最新的那份。
//! - 建立檔案前先用 `files.generateIds` 拿 id，網路逾時重試時不會多出一份（重送時回 409 就改成更新）。
//! - 變更位置是 Drive 的 page token，前面加 `gdrive:`；換雲端時前端會整個重來。

use super::oauth::{self, Session};
use super::{endpoint, SyncError};
use serde::Deserialize;
use std::collections::HashMap;

const API: &str = "https://www.googleapis.com/drive/v3";
const UPLOAD: &str = "https://www.googleapis.com/upload/drive/v3";
const CURSOR_PREFIX: &str = "gdrive:";
const FILE_FIELDS: &str = "id,name,appProperties,modifiedTime,trashed";
/// 單一同步檔的上限（一般幾 KB 到幾百 KB）。
const FILE_LIMIT: usize = 32 * 1024 * 1024;
const JSON_LIMIT: usize = 8 * 1024 * 1024;

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct DriveFile {
    id: String,
    app_properties: HashMap<String, String>,
    modified_time: String,
    trashed: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileList {
    #[serde(default)]
    files: Vec<DriveFile>,
    next_page_token: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChangeList {
    #[serde(default)]
    changes: Vec<Change>,
    next_page_token: Option<String>,
    new_start_page_token: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Change {
    #[serde(default)]
    file_id: String,
    #[serde(default)]
    removed: bool,
    file: Option<DriveFile>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StartToken {
    start_page_token: String,
}

#[derive(Deserialize)]
struct GeneratedIds {
    #[serde(default)]
    ids: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct About {
    pub user: AboutUser,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AboutUser {
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub email_address: Option<String>,
    pub permission_id: String,
}

#[derive(Deserialize, Default)]
struct ApiErrorBody {
    #[serde(default)]
    error: ApiError,
}

#[derive(Deserialize, Default)]
struct ApiError {
    #[serde(default)]
    message: String,
    #[serde(default)]
    errors: Vec<ApiErrorItem>,
}

#[derive(Deserialize, Default)]
struct ApiErrorItem {
    #[serde(default)]
    reason: String,
}

#[derive(Clone, Debug, PartialEq)]
struct FileRef {
    id: String,
    modified: String,
}

/// 雲端上每個路徑對應的檔案（同名時可能不只一份）。
#[derive(Default)]
struct Index {
    by_path: HashMap<String, Vec<FileRef>>,
    by_id: HashMap<String, String>,
}

impl Index {
    /// 收進一個檔案；沒有路徑、或丟進垃圾桶的檔案當成不存在。回傳它的路徑。
    fn upsert(&mut self, file: &DriveFile) -> Option<String> {
        self.remove(&file.id);
        if file.trashed {
            return None;
        }
        let path = file.app_properties.get("path")?.clone();
        self.by_id.insert(file.id.clone(), path.clone());
        self.by_path.entry(path.clone()).or_default().push(FileRef {
            id: file.id.clone(),
            modified: file.modified_time.clone(),
        });
        Some(path)
    }

    fn remove(&mut self, id: &str) {
        let Some(path) = self.by_id.remove(id) else {
            return;
        };
        if let Some(files) = self.by_path.get_mut(&path) {
            files.retain(|file| file.id != id);
            if files.is_empty() {
                self.by_path.remove(&path);
            }
        }
    }

    /// 這個路徑最新的那份（modifiedTime 是同一種格式的 UTC 時間，字串比大小即可）。
    fn newest(&self, path: &str) -> Option<&FileRef> {
        self.by_path
            .get(path)?
            .iter()
            .max_by(|a, b| a.modified.cmp(&b.modified))
    }
}

pub struct Drive {
    pub session: Session,
    index: Option<Index>,
    ids: Vec<String>,
}

impl Drive {
    pub fn new(session: Session) -> Self {
        Self {
            session,
            index: None,
            ids: Vec::new(),
        }
    }

    async fn send(
        &mut self,
        build: impl Fn(&reqwest::Client, &str) -> reqwest::RequestBuilder,
    ) -> Result<reqwest::Response, SyncError> {
        self.session.send(build).await
    }

    async fn json<T: for<'de> Deserialize<'de>>(
        &mut self,
        build: impl Fn(&reqwest::Client, &str) -> reqwest::RequestBuilder,
    ) -> Result<T, SyncError> {
        let response = self.send(build).await?;
        let response = check(response).await?;
        let bytes = oauth::read_limited(response, JSON_LIMIT).await?;
        serde_json::from_slice(&bytes)
            .map_err(|error| SyncError::other(format!("Google 雲端硬碟的回應無法解析：{error}")))
    }

    pub async fn about(&mut self) -> Result<About, SyncError> {
        self.json(|http, token| {
            http.get(endpoint(
                &format!("{API}/about"),
                &[("fields", "user(displayName,emailAddress,permissionId)")],
            ))
            .bearer_auth(token)
        })
        .await
    }

    /// 列出應用程式資料夾的全部檔案，重建索引。
    async fn list_all(&mut self) -> Result<(), SyncError> {
        let mut index = Index::default();
        let mut page: Option<String> = None;
        loop {
            let current = page.clone();
            let list: FileList = self
                .json(|http, token| {
                    let mut params = vec![
                        ("spaces", "appDataFolder"),
                        ("pageSize", "1000"),
                        ("q", "trashed = false"),
                        (
                            "fields",
                            "nextPageToken,files(id,name,appProperties,modifiedTime,trashed)",
                        ),
                    ];
                    if let Some(page) = &current {
                        params.push(("pageToken", page.as_str()));
                    }
                    http.get(endpoint(&format!("{API}/files"), &params))
                        .bearer_auth(token)
                })
                .await?;
            for file in &list.files {
                index.upsert(file);
            }
            match list.next_page_token {
                Some(next) => page = Some(next),
                None => break,
            }
        }
        self.index = Some(index);
        Ok(())
    }

    async fn ensure_index(&mut self) -> Result<(), SyncError> {
        if self.index.is_none() {
            self.list_all().await?;
        }
        Ok(())
    }

    fn index(&mut self) -> &mut Index {
        self.index.get_or_insert_with(Index::default)
    }

    /// cursor 之後有變的檔案路徑與新的 cursor；沒有 cursor 時列出全部。
    pub async fn changes(
        &mut self,
        cursor: Option<String>,
    ) -> Result<(Vec<String>, String), SyncError> {
        let token = cursor
            .as_deref()
            .and_then(|cursor| cursor.strip_prefix(CURSOR_PREFIX))
            .map(str::to_string);
        let Some(mut token) = token else {
            // 先拿起點再列：列的期間有變動也會在下一輪被列出來（重複無害）。
            let start: StartToken = self
                .json(|http, token| {
                    http.get(format!("{API}/changes/startPageToken"))
                        .bearer_auth(token)
                })
                .await?;
            self.list_all().await?;
            let paths = self.index().by_path.keys().cloned().collect();
            return Ok((paths, format!("{CURSOR_PREFIX}{}", start.start_page_token)));
        };
        self.ensure_index().await?;
        let mut paths = Vec::new();
        loop {
            let current = token.clone();
            let list: ChangeList = self
                .json(|http, access| {
                    let params = [
                        ("pageToken", current.as_str()),
                        ("spaces", "appDataFolder"),
                        ("pageSize", "1000"),
                        ("includeRemoved", "true"),
                        (
                            "fields",
                            "nextPageToken,newStartPageToken,changes(fileId,removed,file(id,name,appProperties,modifiedTime,trashed))",
                        ),
                    ];
                    http.get(endpoint(&format!("{API}/changes"), &params)).bearer_auth(access)
                })
                .await?;
            for change in &list.changes {
                match &change.file {
                    Some(file) if !change.removed => {
                        if let Some(path) = self.index().upsert(file) {
                            paths.push(path);
                        }
                    }
                    _ => self.index().remove(&change.file_id),
                }
            }
            if let Some(next) = list.next_page_token {
                token = next;
                continue;
            }
            let Some(start) = list.new_start_page_token else {
                return Err(SyncError::other(
                    "Google 雲端硬碟沒有回傳新的變更位置".into(),
                ));
            };
            paths.sort();
            paths.dedup();
            return Ok((paths, format!("{CURSOR_PREFIX}{start}")));
        }
    }

    /// 檔案內容；不存在時回傳 None。
    pub async fn read(&mut self, path: &str) -> Result<Option<String>, SyncError> {
        self.ensure_index().await?;
        while let Some(file) = self.index().newest(path).cloned() {
            let response = self
                .send(|http, token| {
                    http.get(endpoint(
                        &format!("{API}/files/{}", file.id),
                        &[("alt", "media")],
                    ))
                    .bearer_auth(token)
                })
                .await?;
            if response.status() == reqwest::StatusCode::NOT_FOUND {
                // 別台刪掉了，或索引過時：拿掉再看有沒有別份。
                self.index().remove(&file.id);
                continue;
            }
            let response = check(response).await?;
            let bytes = oauth::read_limited(response, FILE_LIMIT).await?;
            return String::from_utf8(bytes)
                .map(Some)
                .map_err(|_| SyncError::other(format!("雲端上的 {path} 不是文字檔")));
        }
        Ok(None)
    }

    pub async fn write(&mut self, path: &str, text: String) -> Result<(), SyncError> {
        self.ensure_index().await?;
        let mime = if path.ends_with(".json") {
            "application/json"
        } else {
            "text/plain"
        };
        if let Some(file) = self.index().newest(path).cloned() {
            if let Some(updated) = self.update(&file.id, mime, &text).await? {
                self.index().upsert(&updated);
                return Ok(());
            }
            self.index().remove(&file.id);
        }
        let id = self.next_id().await?;
        let boundary = format!("mmd{}", oauth::random_token(18)?);
        let metadata = serde_json::json!({
            "id": id,
            "name": path.replace('/', "__"),
            "parents": ["appDataFolder"],
            "appProperties": { "path": path },
        });
        let body = multipart(&boundary, &metadata.to_string(), mime, &text);
        let response = self
            .send(|http, token| {
                http.post(endpoint(
                    &format!("{UPLOAD}/files"),
                    &[("uploadType", "multipart"), ("fields", FILE_FIELDS)],
                ))
                .bearer_auth(token)
                .header(
                    reqwest::header::CONTENT_TYPE,
                    format!("multipart/related; boundary={boundary}"),
                )
                .body(body.clone())
            })
            .await?;
        let created = if response.status() == reqwest::StatusCode::CONFLICT {
            // 同一個 id 已經建過（上次請求其實成功了，只是回應沒收到）：改成更新內容。
            self.update(&id, mime, &text)
                .await?
                .ok_or_else(|| SyncError::other(format!("無法寫入雲端上的 {path}")))?
        } else {
            let response = check(response).await?;
            let bytes = oauth::read_limited(response, JSON_LIMIT).await?;
            serde_json::from_slice::<DriveFile>(&bytes).map_err(|error| {
                SyncError::other(format!("Google 雲端硬碟的回應無法解析：{error}"))
            })?
        };
        self.index().upsert(&created);
        Ok(())
    }

    /// 只換內容；檔案不存在時回傳 None。
    async fn update(
        &mut self,
        id: &str,
        mime: &str,
        text: &str,
    ) -> Result<Option<DriveFile>, SyncError> {
        let response = self
            .send(|http, token| {
                http.patch(endpoint(
                    &format!("{UPLOAD}/files/{id}"),
                    &[("uploadType", "media"), ("fields", FILE_FIELDS)],
                ))
                .bearer_auth(token)
                .header(
                    reqwest::header::CONTENT_TYPE,
                    format!("{mime}; charset=UTF-8"),
                )
                .body(text.to_string())
            })
            .await?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let response = check(response).await?;
        let bytes = oauth::read_limited(response, JSON_LIMIT).await?;
        serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|error| SyncError::other(format!("Google 雲端硬碟的回應無法解析：{error}")))
    }

    async fn next_id(&mut self) -> Result<String, SyncError> {
        if self.ids.is_empty() {
            let generated: GeneratedIds = self
                .json(|http, token| {
                    let params = [
                        ("count", "20"),
                        ("space", "appDataFolder"),
                        ("type", "files"),
                    ];
                    http.get(endpoint(&format!("{API}/files/generateIds"), &params))
                        .bearer_auth(token)
                })
                .await?;
            self.ids = generated.ids;
        }
        self.ids
            .pop()
            .ok_or_else(|| SyncError::other("Google 雲端硬碟沒有給新的檔案 id".into()))
    }
}

/// 2xx 以外轉成錯誤：限流與伺服器忙碌是 busy（退避後重試），403 權限不足是 auth（要重新連結）。
async fn check(response: reqwest::Response) -> Result<reqwest::Response, SyncError> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let bytes = oauth::read_limited(response, JSON_LIMIT)
        .await
        .unwrap_or_default();
    let body: ApiErrorBody = serde_json::from_slice(&bytes).unwrap_or_default();
    let reasons: Vec<&str> = body
        .error
        .errors
        .iter()
        .map(|item| item.reason.as_str())
        .collect();
    let message = if body.error.message.is_empty() {
        status.to_string()
    } else {
        body.error.message
    };
    let limited = reasons.iter().any(|reason| {
        matches!(
            *reason,
            "rateLimitExceeded" | "userRateLimitExceeded" | "quotaExceeded"
        )
    });
    if status.as_u16() == 429 || status.is_server_error() || limited {
        return Err(SyncError::busy(format!(
            "Google 雲端硬碟暫時忙碌：{message}"
        )));
    }
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Err(SyncError::auth(
            "Google 雲端硬碟的授權已失效，請重新連結".into(),
        ));
    }
    if reasons
        .iter()
        .any(|reason| *reason == "storageQuotaExceeded")
    {
        return Err(SyncError::other("Google 雲端硬碟的空間已滿".into()));
    }
    if status == reqwest::StatusCode::FORBIDDEN
        && reasons.iter().any(|reason| {
            matches!(
                *reason,
                "insufficientPermissions" | "appNotAuthorizedToFile"
            )
        })
    {
        return Err(SyncError::auth(
            "沒有存取 App 資料夾的權限，請重新連結並允許".into(),
        ));
    }
    Err(SyncError::other(format!(
        "Google 雲端硬碟回報錯誤（{status}）：{message}"
    )))
}

fn multipart(boundary: &str, metadata: &str, mime: &str, text: &str) -> String {
    format!(
        "--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{metadata}\r\n\
--{boundary}\r\nContent-Type: {mime}; charset=UTF-8\r\n\r\n{text}\r\n--{boundary}--\r\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(id: &str, path: Option<&str>, modified: &str) -> DriveFile {
        DriveFile {
            id: id.into(),
            app_properties: path
                .map(|path| HashMap::from([("path".to_string(), path.to_string())]))
                .unwrap_or_default(),
            modified_time: modified.into(),
            trashed: false,
        }
    }

    #[test]
    fn index_keeps_newest_copy_of_a_path() {
        let mut index = Index::default();
        assert_eq!(
            index
                .upsert(&file("a", Some("charts/x.txt"), "2026-12-09T10:00:00.000Z"))
                .as_deref(),
            Some("charts/x.txt")
        );
        index.upsert(&file("b", Some("charts/x.txt"), "2026-12-09T11:00:00.000Z"));
        assert_eq!(index.newest("charts/x.txt").unwrap().id, "b");
        index.remove("b");
        assert_eq!(index.newest("charts/x.txt").unwrap().id, "a");
        index.remove("a");
        assert!(index.newest("charts/x.txt").is_none());
        assert!(index.by_path.is_empty());
    }

    #[test]
    fn index_ignores_files_without_path_and_trashed_files() {
        let mut index = Index::default();
        assert!(index.upsert(&file("a", None, "")).is_none());
        let mut trashed = file("b", Some("meta.json"), "");
        index.upsert(&file("b", Some("meta.json"), ""));
        trashed.trashed = true;
        assert!(index.upsert(&trashed).is_none());
        assert!(index.newest("meta.json").is_none());
    }

    #[test]
    fn upsert_moves_a_renamed_file() {
        let mut index = Index::default();
        index.upsert(&file("a", Some("old.json"), "1"));
        index.upsert(&file("a", Some("new.json"), "2"));
        assert!(index.newest("old.json").is_none());
        assert_eq!(index.newest("new.json").unwrap().id, "a");
    }

    #[test]
    fn multipart_body_has_both_parts() {
        let body = multipart("B", "{\"id\":\"1\"}", "application/json", "{}");
        assert!(body.starts_with(
            "--B\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{\"id\":\"1\"}\r\n--B\r\n"
        ));
        assert!(body.ends_with("\r\n\r\n{}\r\n--B--\r\n"));
    }
}
