import { hadPriorData } from './priorData';
import { toasts } from './toasts.svelte';

/**
 * 手部樣式的通知（2026-12-12 使用者指定）：盤面上的手可以換成手掌樣式（設定 → 外觀 → 手部樣式），
 * 預設仍是圓圈，只是圓圈外側多了一段指向手指方向的弧線。
 * 更新後第一次開啟時，右下角跳一則通知：上方是一雙白手套的示意圖、右手會揮一揮（components/HandGloveArt.svelte），
 * 下面一顆「開啟設定」，直接帶到設定頁的「手部樣式」讓使用者自己選（通知上不放開關）。
 *
 * 第一次安裝的人不跳。不論有沒有跳，第一次啟動就記下已處理，之後都不再跳。
 */
const SEEN_KEY = 'maimotion.hand-style-intro.v1';
const TOAST_ID = 'hand-style-intro';

export async function showHandStyleIntroOnce(openSettings: () => void): Promise<void> {
  try {
    if (localStorage.getItem(SEEN_KEY) !== null) return;
    localStorage.setItem(SEEN_KEY, JSON.stringify({ at: Date.now() }));
  } catch {
    // 記不住已處理就不跳，免得每次開啟都跳一次。
    return;
  }
  if (!(await hadPriorData())) return;
  toasts.show({
    id: TOAST_ID,
    tone: 'info',
    title: '現在可以更換手部樣式',
    body: '在「設定 → 外觀 → 手部樣式」選擇。圓圈外側也多了一段弧線，表示手指朝的方向。',
    sticky: true,
    art: 'hand-glove',
    action: {
      label: '開啟設定',
      icon: 'settings',
      run: () => {
        openSettings();
        toasts.dismiss(TOAST_ID);
      },
    },
  });
}
