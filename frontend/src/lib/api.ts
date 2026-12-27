import type {
  AdxChartPayload,
  AdxIndexPayload,
  AnalyzeRequest,
  AnalyzeResponse,
  EvaluateRequest,
  EvaluateResponse,
  AppDistribution,
  AppPackage,
  ChartSearchPayload,
  DoubtRequest,
  DownloadedUpdate,
  FollowRequest,
  PreviousVersion,
  ReleaseNote,
  MajdataChartSummary,
  PluginInfo,
  PluginPanel,
  PluginRunResult,
  SolverConfig,
  UpdateAsset,
  UpdateInfo,
  WikiChartPayload,
  WikiChartType,
  WikiIndexPayload,
  WikiSong,
} from './types';

/**
 * 真正的 Tauri adapter：只有桌面殼層可用。
 * 瀏覽器預覽不會走到這裡，也不會把使用者輸入偽裝成已解析結果。
 */
export function isDesktop(): boolean {
  if (typeof window === 'undefined') return false;
  const w = window as unknown as Record<string, unknown>;
  return '__TAURI_INTERNALS__' in w || '__TAURI__' in w;
}

export async function analyzeChart(request: AnalyzeRequest): Promise<AnalyzeResponse> {
  const { invoke } = await import('@tauri-apps/api/core');
  return await invoke<AnalyzeResponse>('analyze_chart', { request });
}

/** 被後來的分析或比對取代時，核心回傳的錯誤字串。 */
export const CANCELLED = 'cancelled';

/** 取消進行中的分析或比對（換譜改從快取載入時用）；沒有工作時什麼都不做。 */
export async function cancelAnalysis(): Promise<void> {
  const { invoke } = await import('@tauri-apps/api/core');
  await invoke('cancel_analysis');
}

/** 比對真人標註與模型（Rust 求模型最佳解與照標註的最佳解）。與分析共用取消旗標，新的工作取代舊的。 */
export async function evaluateAnnotation(request: EvaluateRequest): Promise<EvaluateResponse> {
  const { invoke } = await import('@tauri-apps/api/core');
  return await invoke<EvaluateResponse>('evaluate_annotation', { request });
}

/** 只解析譜面，回傳依判定時間排列的音符穩定鍵（與標註分頁同序；批量匯出標註檔用，不求解）。 */
export async function chartNoteKeys(source: string): Promise<string[]> {
  const { invoke } = await import('@tauri-apps/api/core');
  return await invoke<string[]>('chart_note_keys', { source });
}

/**
 * 標記指示檔的曲目：只讀譜、不求解，回應裡沒有任何方案，標記者看不到模型的手。
 * 很快就好，不會取消進行中的分析。
 */
export async function readChart(requestId: string, source: string): Promise<AnalyzeResponse> {
  const { invoke } = await import('@tauri-apps/api/core');
  return await invoke<AnalyzeResponse>('read_chart', { requestId, source });
}

/** 譜面內容的代號，用來在匯入的手順檔裡找這張譜；譜面讀不過時是 null。 */
export async function chartKey(source: string): Promise<string | null> {
  const { invoke } = await import('@tauri-apps/api/core');
  return await invoke<string | null>('chart_key', { source });
}

/** 載入手順檔裡存好的分析，不用重算。result 是檔案裡的原樣，由核心還原；回應和 analyzeChart 一樣。 */
export async function openResult(
  requestId: string,
  source: string,
  result: unknown,
  config: SolverConfig,
): Promise<AnalyzeResponse> {
  const { invoke } = await import('@tauri-apps/api/core');
  return await invoke<AnalyzeResponse>('open_result', { requestId, source, result, config });
}

/** 標註預填分組：Rust 以擬人切法切出的自動分組，每組是音符穩定鍵（依時間排序）。只解析譜面，不求解。 */
export async function chartAutoGroups(source: string, firstSeconds: number): Promise<string[][]> {
  const { invoke } = await import('@tauri-apps/api/core');
  return await invoke<string[][]>('chart_auto_groups', { source, firstSeconds });
}

/**
 * 標注時改了一顆的手：回傳後面該跟著換手的步驟（outlook.steps 裡的名稱）。
 * 只重算機率、不求解，幾毫秒就好，也不會取消進行中的分析。
 */
export async function followEdit(request: FollowRequest): Promise<string[]> {
  const { invoke } = await import('@tauri-apps/api/core');
  return await invoke<string[]>('follow_edit', { request });
}

/**
 * 目前的手有哪些地方模型沒把握：每一處列出沒把握的步驟（outlook.steps 裡的名稱），依時間排。
 * 和 followEdit 一樣只重算機率、不求解。
 */
export async function doubtfulSpots(request: DoubtRequest): Promise<string[][]> {
  const { invoke } = await import('@tauri-apps/api/core');
  return await invoke<string[][]>('doubtful_spots', { request });
}

/** 經由 Rust 搜尋 Majdata；前端不直接連線外部網站。失敗時 reject 可讀的字串。 */
export async function searchMajdataCharts(query: string): Promise<MajdataChartSummary[]> {
  const { invoke } = await import('@tauri-apps/api/core');
  return await invoke<MajdataChartSummary[]>('search_majdata_charts', { query });
}

/** 經由 Rust 下載 Majdata 譜面，回傳 maidata.txt 原文。 */
export async function fetchMajdataChart(songId: string): Promise<string> {
  const { invoke } = await import('@tauri-apps/api/core');
  return await invoke<string>('fetch_majdata_chart', { songId });
}

/** 經由 Rust 載入 simai Wiki 索引；force=false 時優先用記憶體或 24 小時快取。 */
export async function refreshWikiIndex(force: boolean): Promise<WikiIndexPayload> {
  const { invoke } = await import('@tauri-apps/api/core');
  return await invoke<WikiIndexPayload>('wiki_refresh_index', { force });
}

/** 在 Rust 已載入的 Wiki 索引中搜尋（本機，不連 Wiki）；索引未載入時 reject。 */
export async function searchWikiSongs(
  query: string,
  chartType: 'all' | WikiChartType = 'all',
): Promise<WikiSong[]> {
  const { invoke } = await import('@tauri-apps/api/core');
  return await invoke<WikiSong[]>('wiki_search_songs', { query, chartType });
}

/** 經由 Rust 取得 Wiki 某首歌某個難度的 simai 文字譜。 */
export async function fetchWikiChart(
  pageId: number,
  chartType: WikiChartType,
  difficulty: string,
): Promise<WikiChartPayload> {
  const { invoke } = await import('@tauri-apps/api/core');
  return await invoke<WikiChartPayload>('wiki_fetch_chart', { pageId, chartType, difficulty });
}

/** 經由 Rust 載入 adxdls 目錄；force=false 時優先用記憶體或 24 小時快取。 */
export async function refreshAdxIndex(force: boolean): Promise<AdxIndexPayload> {
  const { invoke } = await import('@tauri-apps/api/core');
  return await invoke<AdxIndexPayload>('adx_refresh_index', { force });
}

/** 經由 Rust 取得 adxdls 某首歌某個難度的譜面（只含該難度的 maidata）。 */
export async function fetchAdxChart(slug: string, difficulty: string): Promise<AdxChartPayload> {
  const { invoke } = await import('@tauri-apps/api/core');
  return await invoke<AdxChartPayload>('adx_fetch_chart', { slug, difficulty });
}

/** simai Wiki＋adxdls 合併搜尋（本機索引，不連網）；兩邊索引都沒有時 reject。 */
export async function searchCharts(
  query: string,
  chartType: 'all' | WikiChartType = 'all',
): Promise<ChartSearchPayload> {
  const { invoke } = await import('@tauri-apps/api/core');
  return await invoke<ChartSearchPayload>('chart_search', { query, chartType });
}

export interface WikiCacheInfo {
  files: number;
  bytes: number;
}

/** 譜面網站（simai Wiki＋adxdls）磁碟快取的用量。只有桌面版可用。 */
export async function wikiCacheInfo(): Promise<WikiCacheInfo> {
  const { invoke } = await import('@tauri-apps/api/core');
  return await invoke<WikiCacheInfo>('wiki_cache_info');
}

/** 清除譜面網站（simai Wiki＋adxdls）磁碟快取與 Rust 記憶體中的索引；回傳清除前的用量。 */
export async function clearWikiCache(): Promise<WikiCacheInfo> {
  const { invoke } = await import('@tauri-apps/api/core');
  return await invoke<WikiCacheInfo>('wiki_clear_cache');
}

/** 使用指南（文件站）。側欄展開時底部「設定」右邊的「使用指南」開這裡。 */
export const GUIDE_URL = 'https://maimotiondemo.bapu.dev';

/**
 * 用系統預設瀏覽器開啟外部連結（只接受 http、https）。
 * 桌面版交給 Rust 開啟（不會讓 WebView 跳頁；Linux 的 AppImage 要換回系統的環境變數，見 platform.rs）；
 * 瀏覽器預覽用 window.open。
 */
export async function openExternalUrl(url: string): Promise<void> {
  if (isDesktop()) {
    const { invoke } = await import('@tauri-apps/api/core');
    await invoke('open_external', { url });
    return;
  }
  window.open(url, '_blank', 'noopener,noreferrer');
}

let versionPromise: Promise<string> | null = null;

/** 桌面版回傳 Tauri 設定的版本；分析快取以此區分核心版本。瀏覽器預覽固定為 preview。 */
export function appVersion(): Promise<string> {
  if (!versionPromise) {
    versionPromise = isDesktop()
      ? import('@tauri-apps/api/app').then(({ getVersion }) => getVersion()).catch(() => 'unknown')
      : Promise.resolve('preview');
  }
  return versionPromise;
}

let distributionPromise: Promise<AppDistribution> | null = null;

/**
 * 目前這份建置的發佈通路。桌面版問 Rust（編譯期旗標）；瀏覽器預覽固定為 preview。
 * dev 建置回 dev，不做更新提示。
 */
export function appDistribution(): Promise<AppDistribution> {
  if (!distributionPromise) {
    distributionPromise = (async () => {
      if (!isDesktop()) return 'preview';
      try {
        const { invoke } = await import('@tauri-apps/api/core');
        const value = await invoke<string>('app_distribution');
        if (value === 'installed' || value === 'portable' || value === 'dev') return value;
        return 'portable';
      } catch {
        return 'portable';
      }
    })();
  }
  return distributionPromise;
}

let packagePromise: Promise<AppPackage> | null = null;

/** 這份程式的包裝方式。桌面版問 Rust；瀏覽器預覽固定為 preview。問不到時當成直接執行的執行檔。 */
export function appPackage(): Promise<AppPackage> {
  if (!packagePromise) {
    packagePromise = (async () => {
      if (!isDesktop()) return 'preview';
      try {
        const { invoke } = await import('@tauri-apps/api/core');
        const value = await invoke<string>('app_package');
        if (value === 'exe' || value === 'appimage' || value === 'deb' || value === 'app') return value;
        return 'binary';
      } catch {
        return 'binary';
      }
    })();
  }
  return packagePromise;
}

/**
 * 經由 Rust 檢查 GitHub Releases 是否有新版。只有桌面版可用。
 * 離線、限流或還沒有正式版時 reject 可讀字串，呼叫端自行決定是否靜默忽略。
 */
export async function checkForUpdate(): Promise<UpdateInfo> {
  const { invoke } = await import('@tauri-apps/api/core');
  return await invoke<UpdateInfo>('check_update');
}

/** 下載新版：Windows 的 exe、Linux 的 AppImage 放到目前程式所在的資料夾，Linux 的 .deb 放到 App 的快取資料夾。進度見事件 update-download-progress。 */
export async function downloadUpdate(asset: UpdateAsset): Promise<DownloadedUpdate> {
  const { invoke } = await import('@tauri-apps/api/core');
  return await invoke<DownloadedUpdate>('update_download', { asset });
}

/** 開啟下載好的新版並結束目前的程式。Linux 的 .deb 會先安裝（等使用者輸入管理員密碼），取消時 reject「已取消安裝」。 */
export async function restartToUpdate(): Promise<void> {
  const { invoke } = await import('@tauri-apps/api/core');
  await invoke('update_restart');
}

/** 這次是從哪個舊版更新過來的（連同舊版的版本號）；沒有或已不存在時回傳 null。 */
export async function previousVersion(): Promise<PreviousVersion | null> {
  const { invoke } = await import('@tauri-apps/api/core');
  return await invoke<PreviousVersion | null>('update_previous');
}

/**
 * 從 from（不含）到目前這一版（含）的 GitHub 發布說明，新版在前；from 為 null 時只有目前這一版。
 * 只有桌面版可用；離線或限流時 reject 可讀字串。
 */
export async function fetchReleaseNotes(from: string | null): Promise<ReleaseNote[]> {
  if (!isDesktop()) throw '瀏覽器預覽讀不到更新內容，請用桌面版查看。';
  const { invoke } = await import('@tauri-apps/api/core');
  return await invoke<ReleaseNote[]>('release_notes', { from });
}

/** 刪除（remove=true）或保留舊版；之後不再詢問。 */
export async function settlePreviousVersion(remove: boolean): Promise<void> {
  const { invoke } = await import('@tauri-apps/api/core');
  await invoke('update_remove_previous', { remove });
}

/** 選用外掛（只有桌面版）。失敗時 reject 可讀字串；plugin_run 被取消時 reject CANCELLED。 */
export const pluginApi = {
  async list(): Promise<PluginInfo[]> {
    const { invoke } = await import('@tauri-apps/api/core');
    return await invoke<PluginInfo[]>('plugin_list');
  },
  /** 安裝使用者選的 .mmplugin；同代號的舊版會被換掉。 */
  async install(path: string): Promise<PluginInfo> {
    const { invoke } = await import('@tauri-apps/api/core');
    return await invoke<PluginInfo>('plugin_install', { path });
  },
  /** deleteData 為 true 時連外掛自己的資料一起刪。 */
  async remove(id: string, deleteData: boolean): Promise<void> {
    const { invoke } = await import('@tauri-apps/api/core');
    await invoke('plugin_remove', { id, deleteData });
  },
  async panel(id: string): Promise<PluginPanel> {
    const { invoke } = await import('@tauri-apps/api/core');
    return await invoke<PluginPanel>('plugin_panel', { id });
  },
  /** 執行一個動作直到結束（可能跑很久）；進度看事件 plugin-progress。 */
  async run(
    id: string,
    action: string,
    options: { savePath?: string; openPath?: string; selection?: string[] } = {},
  ): Promise<PluginRunResult> {
    const { invoke } = await import('@tauri-apps/api/core');
    return await invoke<PluginRunResult>('plugin_run', {
      id,
      action,
      savePath: options.savePath ?? null,
      openPath: options.openPath ?? null,
      selection: options.selection ?? null,
    });
  },
  /** 請正在執行的外掛停下來；沒有在執行時回傳 false。 */
  async cancel(id: string): Promise<boolean> {
    const { invoke } = await import('@tauri-apps/api/core');
    return await invoke<boolean>('plugin_cancel', { id });
  },
};

let counter = 0;

export function nextRequestId(): string {
  counter += 1;
  return `ui-${Date.now().toString(36)}-${counter}`;
}
