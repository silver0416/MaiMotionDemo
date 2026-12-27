#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod adx;
mod chart_search;
mod handcam;
mod majdata;
mod platform;
mod plugins;
mod self_update;
mod sync;
mod update;
mod video;
mod wiki;

use mai_motion_core::{
    AnalyzeRequest, AnalyzeResponse, DoubtRequest, EvaluateRequest, EvaluateResponse,
    FollowRequest, SolverConfig, StoredResult,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// 目前正在跑的分析／比對的取消旗標。新的工作一進來就取消舊的，不必等它跑完。
#[derive(Default)]
struct AnalysisGate(Mutex<Option<Arc<AtomicBool>>>);
struct MajdataClient(reqwest::Client);
struct UpdateClient(reqwest::Client);

/// 被後來的工作取代時回傳的錯誤字串；前端據此靜默丟棄。
const CANCELLED: &str = "cancelled";

impl AnalysisGate {
    /// 取消進行中的工作，換上這次的旗標。
    fn begin(&self) -> Arc<AtomicBool> {
        let flag = Arc::new(AtomicBool::new(false));
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(previous) = slot.replace(flag.clone()) {
            previous.store(true, Ordering::Relaxed);
        }
        flag
    }
}

async fn run_cancellable<T: Send + 'static>(
    gate: &AnalysisGate,
    work: impl FnOnce() -> T + Send + 'static,
    label: &str,
) -> Result<T, String> {
    let flag = gate.begin();
    let inner = flag.clone();
    let result =
        tauri::async_runtime::spawn_blocking(move || mai_motion_core::with_cancel(inner, work))
            .await
            .map_err(|e| format!("{label}工作失敗：{e}"))?;
    if flag.load(Ordering::Relaxed) {
        return Err(CANCELLED.into());
    }
    let mut slot = gate.0.lock().unwrap_or_else(|e| e.into_inner());
    if slot
        .as_ref()
        .is_some_and(|current| Arc::ptr_eq(current, &flag))
    {
        *slot = None;
    }
    Ok(result)
}

#[tauri::command]
async fn analyze_chart(
    request: AnalyzeRequest,
    gate: tauri::State<'_, AnalysisGate>,
) -> Result<AnalyzeResponse, String> {
    run_cancellable(
        &gate,
        move || mai_motion_core::analyze_chart_partial(request),
        "分析",
    )
    .await
}

/// 比對真人標註與模型：求模型最佳解與照標註的最佳解。與分析共用取消旗標，新的工作取代舊的。
#[tauri::command]
async fn evaluate_annotation(
    request: EvaluateRequest,
    gate: tauri::State<'_, AnalysisGate>,
) -> Result<EvaluateResponse, String> {
    run_cancellable(
        &gate,
        move || mai_motion_core::evaluate_annotation(request),
        "比對",
    )
    .await
}

/// 前端換譜時取消進行中的分析（例如改從快取載入，不再需要結果）。
#[tauri::command]
fn cancel_analysis(gate: tauri::State<'_, AnalysisGate>) {
    let slot = gate.0.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(flag) = slot.as_ref() {
        flag.store(true, Ordering::Relaxed);
    }
}

/// 批量匯出標註檔用：只解析譜面（不求解），回傳音符穩定鍵。順序與標註分頁相同：
/// 依判定時間，同時的依音符編號；這樣開著與沒開著的譜面匯出的順序一致。
#[tauri::command]
async fn chart_note_keys(source: String) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        mai_motion_core::parse_chart(&source, 0.0)
            .map(|parsed| {
                let number = |id: &str| id[1..].parse::<usize>().unwrap_or(usize::MAX);
                let mut notes = parsed.chart.notes;
                notes.sort_by(|a, b| {
                    a.time_seconds
                        .total_cmp(&b.time_seconds)
                        .then_with(|| number(&a.id).cmp(&number(&b.id)))
                });
                notes.into_iter().map(|n| n.key).collect()
            })
            .map_err(|d| d.message)
    })
    .await
    .map_err(|e| format!("解析工作失敗：{e}"))?
}

/// 標記指示檔的曲目：只讀譜、不求解，盤面上不會有模型的手。很快就好，不佔用也不取消進行中的分析。
#[tauri::command]
async fn read_chart(request_id: String, source: String) -> Result<AnalyzeResponse, String> {
    tauri::async_runtime::spawn_blocking(move || mai_motion_core::read_chart(request_id, &source))
        .await
        .map_err(|e| format!("解析工作失敗：{e}"))
}

/// 譜面內容的代號：在匯入的手順檔裡找這張譜用的。讀不過的譜沒有代號。
#[tauri::command]
async fn chart_key(source: String) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let chart = mai_motion_core::read_chart(String::new(), &source).chart;
        chart.map(|chart| mai_motion_core::chart_key(&chart))
    })
    .await
    .map_err(|error| format!("認不出這張譜：{error}"))
}

/// 載入手順檔裡存好的分析，不用重算。
#[tauri::command]
async fn open_result(
    request_id: String,
    source: String,
    result: StoredResult,
    config: SolverConfig,
) -> Result<AnalyzeResponse, String> {
    tauri::async_runtime::spawn_blocking(move || {
        mai_motion_core::open_result(request_id, &source, &result, &config)
    })
    .await
    .map_err(|error| format!("打不開這份結果：{error}"))
}

/// 標註預填分組：只解析譜面（不求解），回傳擬人切法的自動分組，每組是音符穩定鍵，依時間排序。
#[tauri::command]
async fn chart_auto_groups(source: String, first_seconds: f64) -> Result<Vec<Vec<String>>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        mai_motion_core::parse_chart(&source, first_seconds)
            .map(|parsed| mai_motion_core::motion_group_keys(&parsed.chart))
            .map_err(|d| d.message)
    })
    .await
    .map_err(|e| format!("解析工作失敗：{e}"))?
}

/// 標註時改了一顆的手：後面還沒確認的步驟哪些該跟著換。只重算機率、不求解，也不動分析的取消旗標。
#[tauri::command]
async fn follow_edit(request: FollowRequest) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || mai_motion_core::follow_edit(&request))
        .await
        .map_err(|e| format!("計算失敗：{e}"))?
}

/// 目前的手有哪些地方模型沒把握，提醒人先檢查。和 follow_edit 一樣只重算機率。
#[tauri::command]
async fn doubtful_spots(request: DoubtRequest) -> Result<Vec<Vec<String>>, String> {
    tauri::async_runtime::spawn_blocking(move || mai_motion_core::doubtful_spots(&request))
        .await
        .map_err(|e| format!("計算失敗：{e}"))?
}

/// 匯出的文字檔只允許 .json，避免前端誤寫其他類型的檔案。
fn export_path_ok(path: &std::path::Path) -> Result<(), String> {
    let json = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("json"));
    if json {
        Ok(())
    } else {
        Err("只能存成 .json 檔".into())
    }
}

/// 存到使用者在另存新檔對話框選的位置（對話框已確認覆寫）。
#[tauri::command]
async fn save_text_file(path: String, contents: String) -> Result<String, String> {
    let target = std::path::PathBuf::from(&path);
    export_path_ok(&target)?;
    tauri::async_runtime::spawn_blocking(move || {
        std::fs::write(&target, contents).map_err(|e| format!("無法寫入 {path}：{e}"))?;
        Ok(path)
    })
    .await
    .map_err(|e| format!("存檔工作失敗：{e}"))?
}

/// 存到預設資料夾：同名檔已存在時加上「 (2)」「 (3)」…，不覆寫。回傳實際路徑。
#[tauri::command]
async fn save_text_in_dir(dir: String, name: String, contents: String) -> Result<String, String> {
    let folder = std::path::PathBuf::from(&dir);
    if !folder.is_dir() {
        return Err(format!("預設匯出資料夾不存在：{dir}"));
    }
    if name.contains(['/', '\\']) || name.is_empty() {
        return Err("檔名不正確".into());
    }
    let first = folder.join(&name);
    export_path_ok(&first)?;
    tauri::async_runtime::spawn_blocking(move || {
        let stem = name.strip_suffix(".json").unwrap_or(&name).to_string();
        let mut target = first;
        let mut n = 2;
        while target.exists() {
            target = folder.join(format!("{stem} ({n}).json"));
            n += 1;
        }
        std::fs::write(&target, contents)
            .map_err(|e| format!("無法寫入 {}：{e}", target.display()))?;
        Ok(target.to_string_lossy().into_owned())
    })
    .await
    .map_err(|e| format!("存檔工作失敗：{e}"))?
}

#[tauri::command]
async fn search_majdata_charts(
    query: String,
    client: tauri::State<'_, MajdataClient>,
) -> Result<Vec<majdata::MajdataChartSummary>, String> {
    majdata::search(&client.0, query).await
}

#[tauri::command]
async fn fetch_majdata_chart(
    song_id: String,
    client: tauri::State<'_, MajdataClient>,
) -> Result<String, String> {
    majdata::fetch_chart(&client.0, song_id).await
}

/// 下載／更新 simai Wiki 的 Standard＋DX 索引。
/// `force` 為 true 時跳過記憶體與新鮮快取，直接抓 Wiki。
/// Wiki 失敗但有舊快取時回傳 stale 資料（`stale: true`），不直接報錯。
#[tauri::command]
async fn wiki_refresh_index(
    app: tauri::AppHandle,
    state: tauri::State<'_, wiki::WikiState>,
    force: bool,
) -> Result<wiki::WikiIndexPayload, String> {
    wiki::refresh_index(&app, &state, force).await
}

/// 本機搜尋 Wiki 索引（不打 Wiki）。`chart_type` 為 `all`／`standard`／`deluxe`。
#[tauri::command]
async fn wiki_search_songs(
    app: tauri::AppHandle,
    state: tauri::State<'_, wiki::WikiState>,
    query: String,
    chart_type: Option<String>,
) -> Result<Vec<wiki::WikiSong>, String> {
    // 搜尋本身是純本機計算；包成 async command 只是配合 invoke 簽名。
    wiki::search_cached(&app, &state, &query, chart_type.as_deref())
}

/// 下載歌曲頁並抽取指定難度的 raw simai 文字（已用既有 parser 驗證）。
/// `difficulty` 接受 `easy`/`basic`/`advanced`/`expert`/`master`/`remaster`
/// 或 `ESY`/`BSC`/`ADV`/`EXP`/`MAS`/`Re:MAS`。
#[tauri::command]
async fn wiki_fetch_chart(
    app: tauri::AppHandle,
    state: tauri::State<'_, wiki::WikiState>,
    page_id: u32,
    chart_type: String,
    difficulty: String,
) -> Result<wiki::WikiChartPayload, String> {
    let chart_type =
        wiki::ChartType::from_param(&chart_type).ok_or_else(|| "譜面種類無效".to_string())?;
    let difficulty =
        wiki::Difficulty::from_param(&difficulty).ok_or_else(|| "難度無效".to_string())?;
    wiki::fetch_chart(&app, &state, page_id, chart_type, difficulty).await
}

/// 下載／更新 adxdls 目錄。行為與 wiki_refresh_index 相同（記憶體 → 新鮮快取 → 網站 → 過期快取）。
#[tauri::command]
async fn adx_refresh_index(
    app: tauri::AppHandle,
    state: tauri::State<'_, adx::AdxState>,
    force: bool,
) -> Result<adx::AdxIndexPayload, String> {
    adx::refresh_index(&app, &state, force).await
}

/// 下載 adxdls 的 maidata.txt，只留指定難度（已用既有 parser 驗證）。
/// `difficulty` 與 wiki_fetch_chart 相同。
#[tauri::command]
async fn adx_fetch_chart(
    app: tauri::AppHandle,
    state: tauri::State<'_, adx::AdxState>,
    slug: String,
    difficulty: String,
) -> Result<adx::AdxChartPayload, String> {
    let difficulty =
        wiki::Difficulty::from_param(&difficulty).ok_or_else(|| "難度無效".to_string())?;
    adx::fetch_chart(&app, &state, &slug, difficulty).await
}

/// simai Wiki＋adxdls 合併搜尋（只查本機索引）。`chart_type` 為 `all`／`standard`／`deluxe`。
#[tauri::command]
async fn chart_search(
    app: tauri::AppHandle,
    wiki_state: tauri::State<'_, wiki::WikiState>,
    adx_state: tauri::State<'_, adx::AdxState>,
    query: String,
    chart_type: Option<String>,
) -> Result<chart_search::ChartSearchPayload, String> {
    chart_search::search(&app, &wiki_state, &adx_state, &query, chart_type.as_deref())
}

/// 目前這份建置的發佈通路：portable／installed；debug 建置回 dev。
#[tauri::command]
fn app_distribution() -> String {
    update::distribution().to_string()
}

/// 這份程式的包裝方式：exe／appimage／deb／app／binary。更新的說明文字依此而定。
#[tauri::command]
fn app_package() -> String {
    platform::package().as_str().to_string()
}

/// 用系統預設瀏覽器開啟 http(s) 網址。
#[tauri::command]
fn open_external(app: tauri::AppHandle, url: String) -> Result<(), String> {
    platform::open_url(&app, &url)
}

/// 檢查 GitHub Releases 是否有新版。離線或限流時回 Err，前端靜默處理。
#[tauri::command]
async fn check_update(
    client: tauri::State<'_, UpdateClient>,
) -> Result<update::UpdateInfo, String> {
    update::check(&client.0).await
}

/// 「查看更新內容」：從舊版（不含）到目前這一版（含）的 GitHub 發布說明，新版在前。
/// 不知道舊版時只回傳目前這一版。
#[tauri::command]
async fn release_notes(
    client: tauri::State<'_, UpdateClient>,
    from: Option<String>,
) -> Result<Vec<update::ReleaseNote>, String> {
    update::release_notes(&client.0, from.as_deref(), env!("CARGO_PKG_VERSION")).await
}

/// 譜面網站（simai Wiki＋adxdls）磁碟快取的用量。
#[tauri::command]
fn wiki_cache_info(app: tauri::AppHandle) -> wiki::WikiCacheInfo {
    let wiki = wiki::cache_info(&app);
    let adx = adx_cache_usage(&app);
    wiki::WikiCacheInfo {
        files: wiki.files + adx.files,
        bytes: wiki.bytes + adx.bytes,
    }
}

/// 清除譜面網站（simai Wiki＋adxdls）的磁碟快取與記憶體索引；回傳清除前的用量。
#[tauri::command]
fn wiki_clear_cache(
    app: tauri::AppHandle,
    state: tauri::State<'_, wiki::WikiState>,
    adx_state: tauri::State<'_, adx::AdxState>,
) -> Result<wiki::WikiCacheInfo, String> {
    let adx = adx_cache_usage(&app);
    adx::clear_memory(&adx_state);
    match std::fs::remove_dir_all(adx::cache_dir(&wiki::cache_base(&app))) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("無法清除 adxdls 快取：{error}")),
    }
    let wiki = wiki::clear_cache(&app, &state)?;
    Ok(wiki::WikiCacheInfo {
        files: wiki.files + adx.files,
        bytes: wiki.bytes + adx.bytes,
    })
}

fn adx_cache_usage(app: &tauri::AppHandle) -> wiki::WikiCacheInfo {
    fn walk(dir: &std::path::Path, usage: &mut wiki::WikiCacheInfo) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => walk(&entry.path(), usage),
                Ok(kind) if kind.is_file() => {
                    usage.files += 1;
                    usage.bytes += entry.metadata().map(|m| m.len()).unwrap_or(0);
                }
                _ => {}
            }
        }
    }
    let mut usage = wiki::WikiCacheInfo { files: 0, bytes: 0 };
    walk(&adx::cache_dir(&wiki::cache_base(app)), &mut usage);
    usage
}

/// 主視窗的大小，與 tauri.conf.json 的視窗設定相同（有測試比對）。
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const MAIN_WINDOW: platform::WindowSize = platform::WindowSize {
    width: 1440.0,
    height: 960.0,
    min_width: 960.0,
    min_height: 700.0,
};

fn main() {
    let majdata_client = majdata::build_client().expect("Failed to initialize Majdata HTTP client");
    let update_client = update::build_client().expect("Failed to initialize update HTTP client");
    let wiki_client = wiki::build_client().expect("Failed to initialize simai Wiki HTTP client");
    let adx_client = adx::build_client().expect("Failed to initialize adxdls HTTP client");
    let video_client = video::build_client().expect("Failed to initialize video tool HTTP client");
    let handcam_client = handcam::build_client().expect("Failed to initialize model HTTP client");
    let self_update_client =
        self_update::build_client().expect("Failed to initialize update download HTTP client");
    let sync_client = sync::build_client().expect("Failed to initialize cloud sync HTTP client");
    let previous = self_update::previous_from_args(std::env::args());
    let previous_version = self_update::previous_version_from_args(std::env::args());
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            video::commands::allow_videos(app.handle());
            // Linux：主視窗照螢幕大小與文字縮放調整（數字與 tauri.conf.json 的視窗設定相同）。
            #[cfg(target_os = "linux")]
            {
                use tauri::Manager;
                platform::init_content_scale();
                if let Some(window) = app.get_webview_window("main") {
                    platform::fit_window(&window, MAIN_WINDOW);
                }
            }
            Ok(())
        })
        // 主視窗關閉時一併關掉影片視窗，程式才會結束。開著雲端同步時先等最後一輪送完（最多 5 秒）。
        .on_window_event(|window, event| {
            if window.label() == "main" {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    use tauri::Manager;
                    if sync::hold_close(window.app_handle()) {
                        api.prevent_close();
                    }
                }
            }
            if window.label() == "main" && matches!(event, tauri::WindowEvent::Destroyed) {
                use tauri::Manager;
                if let Some(video) = window
                    .app_handle()
                    .get_webview_window(video::commands::WINDOW_LABEL)
                {
                    let _ = video.close();
                }
            }
        })
        .manage(AnalysisGate::default())
        .manage(MajdataClient(majdata_client))
        .manage(UpdateClient(update_client))
        .manage(wiki::WikiState::new(wiki_client))
        .manage(adx::AdxState::new(adx_client))
        .manage(plugins::PluginState::default())
        .manage(video::VideoState::new(video_client))
        .manage(handcam::HandcamState::new(handcam_client))
        .manage(self_update::SelfUpdateState::new(
            self_update_client,
            previous,
            previous_version,
        ))
        .manage(sync::SyncState::new(sync_client))
        .invoke_handler(tauri::generate_handler![
            analyze_chart,
            evaluate_annotation,
            cancel_analysis,
            chart_note_keys,
            read_chart,
            chart_key,
            open_result,
            chart_auto_groups,
            follow_edit,
            doubtful_spots,
            save_text_file,
            save_text_in_dir,
            app_distribution,
            app_package,
            open_external,
            check_update,
            release_notes,
            search_majdata_charts,
            fetch_majdata_chart,
            wiki_refresh_index,
            wiki_search_songs,
            wiki_fetch_chart,
            wiki_cache_info,
            wiki_clear_cache,
            adx_refresh_index,
            adx_fetch_chart,
            chart_search,
            video::commands::video_open_window,
            video::commands::video_tools_status,
            video::commands::video_install_tool,
            video::commands::video_remove_tool,
            video::commands::video_search,
            video::commands::video_download,
            video::commands::video_cancel_download,
            video::commands::video_get,
            video::commands::video_list,
            video::commands::video_delete,
            video::commands::video_cache_info,
            video::commands::video_clear_cache,
            video::commands::video_open_local,
            handcam::commands::handcam_model_status,
            handcam::commands::handcam_model_install,
            handcam::commands::handcam_model_cancel,
            handcam::commands::handcam_model_remove,
            self_update::commands::update_download,
            self_update::commands::update_restart,
            self_update::commands::update_previous,
            self_update::commands::update_remove_previous,
            plugins::commands::plugin_list,
            plugins::commands::plugin_install,
            plugins::commands::plugin_remove,
            plugins::commands::plugin_panel,
            plugins::commands::plugin_run,
            plugins::commands::plugin_cancel,
            sync::sync_status,
            sync::sync_login,
            sync::sync_login_cancel,
            sync::sync_login_paste,
            sync::sync_logout,
            sync::sync_changes,
            sync::sync_read,
            sync::sync_write,
            sync::sync_set_active,
            sync::sync_close_ready
        ])
        .run(tauri::generate_context!())
        .expect("Failed to run MaiMotionDemo");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_window_size_matches_the_config() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let window = &config["app"]["windows"][0];
        let number = |key: &str| window[key].as_f64().unwrap();
        assert_eq!(
            MAIN_WINDOW,
            platform::WindowSize {
                width: number("width"),
                height: number("height"),
                min_width: number("minWidth"),
                min_height: number("minHeight"),
            }
        );
    }
}
