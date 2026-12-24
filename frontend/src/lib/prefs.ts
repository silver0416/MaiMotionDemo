/**
 * 存在 localStorage、要跨裝置同步的偏好（docs/CLOUD_SYNC.md「現有資料盤點」）。
 *
 * 這些鍵的讀寫一律經過這裡，雲端同步才有一份完整的清單；鍵名與存法沿用舊版，不用搬資料。
 * 沒列在這裡的 maimotion.* 鍵（窗格大小、清單高度、看過的介紹、更新檢查等）只存在本機。
 *
 * 不合併成一個大物件：主視窗和影片視窗共用 localStorage，各寫各的鍵才不會互相蓋掉。
 */
import { PREFS_OBJECT, noteChange, withoutChangeNotes } from './sync/changes';

export interface PrefSpec {
  key: string;
  /**
   * value：整個值算一個欄位。
   * map：值是 JSON 物件，同步時每個鍵各算一個欄位，兩台各加各的不會互相蓋掉。
   */
  shape: 'value' | 'map';
  /** map 裡只存在本機、不同步的鍵。 */
  localEntry?: (entry: string) => boolean;
}

/** 本機影片以檔案路徑為鍵（`file:<路徑>`），換一台電腦路徑就不同，這些不同步。 */
function hasLocalPath(entry: string): boolean {
  return entry.includes('file:');
}

export const SYNCED_PREFS = {
  /** 外觀、深色配色、詳細模式 */
  theme: { key: 'maimotion.theme.v1', shape: 'value' },
  /** 標註者名稱 */
  annotator: { key: 'maimotion.annotator.v1', shape: 'value' },
  /** 標註後自動跳下一顆 */
  annotateAdvance: { key: 'maimotion.annotate-advance.v1', shape: 'value' },
  /** 動態預填：標注時改一顆的手，後面還沒確認的預填跟著換手 */
  annotateFollow: { key: 'maimotion.annotate-follow.v1', shape: 'value' },
  /** 自訂的鍵盤快捷鍵（lib/shortcuts.ts）：每個動作各算一個欄位，只存改過的 */
  shortcuts: { key: 'maimotion.shortcuts.v1', shape: 'map' },
  /** 搜尋對話框上次的目標 */
  searchTarget: { key: 'maimotion.searchTarget', shape: 'value' },
  /** 譜面網站上次選的來源 */
  chartSource: { key: 'maimotion.chartSource', shape: 'value' },
  /** 紀錄清單的資料夾、排序與標籤篩選 */
  recordsView: { key: 'maimotion.records.view', shape: 'value' },
  /** 影片視窗的跟播設定 */
  videoCue: { key: 'maimotion.video-cue.v1', shape: 'value' },
  /** 影片清單是否列出全部影片 */
  videoShowAll: { key: 'maimotion.video-show-all.v1', shape: 'value' },
  /** 影片 id → 所屬的譜面紀錄 */
  videoOwners: { key: 'maimotion.video-owners.v1', shape: 'map' },
  /** 譜面配影片的對齊 */
  videoAlign: { key: 'maimotion.video-align.v1', shape: 'map', localEntry: hasLocalPath },
  /** 影片裡盤面框的位置 */
  handcamRing: { key: 'maimotion.handcam-ring.v1', shape: 'map', localEntry: hasLocalPath },
} as const satisfies Record<string, PrefSpec>;

export type PrefName = keyof typeof SYNCED_PREFS;

/** 沒存過或 localStorage 不能用時回傳 null。 */
export function readPref(name: PrefName): string | null {
  try {
    return localStorage.getItem(SYNCED_PREFS[name].key);
  } catch {
    return null;
  }
}

/** 讀 JSON；沒存過或格式壞掉時回傳 null。 */
export function readPrefJson(name: PrefName): unknown {
  const raw = readPref(name);
  if (raw === null) return null;
  try {
    return JSON.parse(raw) as unknown;
  } catch {
    return null;
  }
}

/** 寫不進去（例如空間滿了）時回傳 false；呼叫端通常只會影響下次開啟時的預設值。 */
export function writePref(name: PrefName, value: string): boolean {
  try {
    localStorage.setItem(SYNCED_PREFS[name].key, value);
    noteChange(PREFS_OBJECT);
    return true;
  } catch {
    return false;
  }
}

export function writePrefJson(name: PrefName, value: unknown): boolean {
  return writePref(name, JSON.stringify(value));
}

const remoteListeners = new Map<PrefName, Set<() => void>>();

/** 另一個視窗、或雲端同步改了這個偏好時呼叫 listener；回傳取消監聽的函式。 */
export function onPrefChange(name: PrefName, listener: () => void): () => void {
  const key = SYNCED_PREFS[name].key;
  const handler = (event: StorageEvent) => {
    if (event.key === key) listener();
  };
  window.addEventListener('storage', handler);
  const own = remoteListeners.get(name) ?? new Set();
  own.add(listener);
  remoteListeners.set(name, own);
  return () => {
    window.removeEventListener('storage', handler);
    own.delete(listener);
  };
}

/** 通知這個視窗的監聽者（自己寫了別人也在看的偏好，例如合併重複紀錄時改了影片歸屬）。 */
export function notifyPref(name: PrefName): void {
  for (const listener of remoteListeners.get(name) ?? []) listener();
}

/**
 * 套回雲端同步來的值（null＝刪掉）：不當成本機修改，並通知這個視窗的監聽者（其他視窗靠 storage 事件）。
 * 寫不進 localStorage 時回傳 false：同步要當成還沒套回、下一輪再試，否則留在本機的舊值之後會被當成新的修改送回雲端。
 */
export function applySyncedPref(storageKey: string, value: string | null): boolean {
  const entry = Object.entries(SYNCED_PREFS).find(([, spec]) => spec.key === storageKey);
  if (!entry) return true;
  const name = entry[0] as PrefName;
  try {
    if (localStorage.getItem(storageKey) === value) return true;
    withoutChangeNotes(() => {
      if (value === null) localStorage.removeItem(storageKey);
      else localStorage.setItem(storageKey, value);
    });
  } catch {
    return false;
  }
  for (const listener of remoteListeners.get(name) ?? []) listener();
  return true;
}
