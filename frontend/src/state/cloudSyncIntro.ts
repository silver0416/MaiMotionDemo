import { cloudSync } from './cloudSync.svelte';
import { toasts } from './toasts.svelte';

/**
 * 雲端同步的介紹通知（2026-12-10 使用者要求）：上方是 Slide 滑進雲裡的示意圖（components/SlideToCloudArt.svelte），
 * 下面的文字與按鈕和一般通知一樣。
 *
 * 什麼時候跳：每台裝置只跳一次，**第一次安裝與從舊版更新上來都跳**（和其他「預設改了」的通知不同，
 * 那些只給更新上來的人）。只有桌面版（雲端同步只在桌面版），App 讀完連結狀態（cloudSync.init()）才判斷：
 * - 已經連結雲端：不用介紹，直接記下已處理。
 * - 這份建置沒有雲端同步，或讀不到連結狀態：先不記，下次開啟再看。
 * - 沒連結：等畫面穩定一下再跳，跳的時候才記下已處理（還沒跳就關掉 App，下次還會跳）。
 * 日後要再介紹一次時，換一個新的 SEEN_KEY（v2…）。
 */
const SEEN_KEY = 'maimotion.cloud-sync-intro.v1';
const TOAST_ID = 'cloud-sync-intro';
/** 開啟後等一下再跳：主視窗剛畫好，示意圖的動畫才看得到。 */
const SHOW_DELAY_MS = 1200;

function seen(): boolean {
  try {
    return localStorage.getItem(SEEN_KEY) !== null;
  } catch {
    // 讀不到就當成看過，免得每次開啟都跳。
    return true;
  }
}

function markSeen(): boolean {
  try {
    localStorage.setItem(SEEN_KEY, JSON.stringify({ at: Date.now() }));
    return true;
  } catch {
    return false;
  }
}

/** App 啟動、cloudSync.init() 結束後呼叫一次（只有桌面版）。 */
export function showCloudSyncIntroOnce(): void {
  if (seen()) return;
  const phase = cloudSync.phase;
  if (phase === 'connected') {
    markSeen();
    return;
  }
  if (phase !== 'disconnected' || cloudSync.report.status === 'error') return;
  setTimeout(() => {
    // 這段時間裡使用者可能已經自己去連結了。
    if (cloudSync.phase !== 'disconnected' || seen()) return;
    if (!markSeen()) return;
    showCloudSyncIntro();
  }, SHOW_DELAY_MS);
}

export function showCloudSyncIntro(): void {
  toasts.show({
    id: TOAST_ID,
    tone: 'info',
    title: '試試雲端同步',
    body: '跨裝置同步譜面紀錄、標注和設定。資料只會在你的裝置和你自己的雲端之間傳送。',
    keepBody: true,
    sticky: true,
    art: 'slide-to-cloud',
    action: {
      label: '連結雲端',
      icon: 'cloud',
      run: () => {
        cloudSync.requestSettings();
        toasts.dismiss(TOAST_ID);
      },
    },
  });
}
