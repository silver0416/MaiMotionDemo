/**
 * 雲端同步 v1 格式（docs/CLOUD_SYNC.md）：只做資料轉換與合併，不碰網路、也不碰資料庫。
 *
 * - 每台裝置只寫自己的副本；副本是「欄位名 → 值＋時間戳」。
 * - 合併時每個欄位取時間戳較新的一份；不管合併順序、做幾次，結果都一樣。
 * - 刪除是寫一個墓碑，不是拿掉欄位；否則別台的副本會讓它復活。
 *
 * 這個檔案執行時不能 import 其他模組（只能 import type）：測試直接用 Node 跑 TypeScript
 * （frontend/tests/sync-format.test.ts）。
 */

import type { AnnotationBranch, AnnotationDraft } from '../annotation';
import type { ChartRecord, RecordFolder, RecordTag } from '../../state/records.svelte';

export const SYNC_SCHEMA = 1;

// ---- 時間戳 ----

/**
 * 混合邏輯時鐘（HLC）：[毫秒, 同一毫秒內的序號, 裝置 id]，依序比大小。
 * 毫秒取「現在」與「看過的最大值」中較大的，所以就算某台電腦的時鐘慢了，新的修改也不會輸給舊的。
 */
export type Stamp = readonly [ms: number, seq: number, device: string];

export function compareStamps(a: Stamp, b: Stamp): number {
  return a[0] - b[0] || a[1] - b[1] || (a[2] < b[2] ? -1 : a[2] > b[2] ? 1 : 0);
}

/** 兩個時間戳中較新的；last 為 null 時就是 seen。看過別台的時間戳後用這個更新本機時鐘。 */
export function laterStamp(last: Stamp | null, seen: Stamp): Stamp {
  return last && compareStamps(last, seen) >= 0 ? last : seen;
}

/** 本機的下一個時間戳：比 last（本機發出或看過的最新時間戳）大，也不早於現在。 */
export function nextStamp(last: Stamp | null, now: number, device: string): Stamp {
  if (!last || now > last[0]) return [now, 0, device];
  return [last[0], last[1] + 1, device];
}

function isStamp(value: unknown): value is Stamp {
  return (
    Array.isArray(value) &&
    value.length === 3 &&
    Number.isFinite(value[0]) &&
    Number.isInteger(value[1]) &&
    typeof value[2] === 'string'
  );
}

// ---- 欄位 ----

/** 一個欄位：v 是值；d 為 true 是墓碑（已刪除，沒有值）。 */
export type Entry = { readonly v: unknown; readonly t: Stamp } | { readonly d: true; readonly t: Stamp };
export type Fields = Readonly<Record<string, Entry>>;

export function isLive(entry: Entry | undefined): entry is { readonly v: unknown; readonly t: Stamp } {
  return entry !== undefined && !('d' in entry);
}

/** 兩份副本合併：每個欄位取時間戳較新的。 */
export function mergeFields(a: Fields, b: Fields): Fields {
  const out: Record<string, Entry> = { ...a };
  for (const [key, entry] of Object.entries(b)) {
    const mine = out[key];
    if (!mine || compareStamps(entry.t, mine.t) > 0) out[key] = entry;
  }
  return out;
}

/** 活著的欄位的值。 */
export function liveValues(fields: Fields): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const [key, entry] of Object.entries(fields)) if (isLive(entry)) out[key] = entry.v;
  return out;
}

/**
 * 本機目前的欄位跟上次的副本比：沒變的沿用原本的時間戳，變了或新增的蓋上 at，
 * 消失的寫墓碑。回傳這台裝置新的完整副本。
 */
export function stampChanges(current: Record<string, unknown>, previous: Fields, at: Stamp): Fields {
  const out: Record<string, Entry> = {};
  for (const [key, value] of Object.entries(current)) {
    if (value === undefined) continue;
    const before = previous[key];
    out[key] = isLive(before) && jsonEqual(before.v, value) ? before : { v: value, t: at };
  }
  for (const [key, before] of Object.entries(previous)) {
    if (key in out) continue;
    out[key] = isLive(before) ? { d: true, t: at } : before;
  }
  return out;
}

/**
 * 還沒存的本機修改疊到同步後的值上（三方合併）：base 是上次存檔時的欄位值，mine 是現在的，theirs 是同步後的。
 * mine 跟 base 不一樣的欄位用 mine（mine 沒有＝刪掉），其餘用 theirs。
 */
export function rebaseValues(
  base: Record<string, unknown>,
  mine: Record<string, unknown>,
  theirs: Record<string, unknown>,
): Record<string, unknown> {
  const out = { ...theirs };
  for (const key of new Set([...Object.keys(base), ...Object.keys(mine)])) {
    if (jsonEqual(base[key], mine[key])) continue;
    if (key in mine) out[key] = mine[key];
    else delete out[key];
  }
  return out;
}

/** JSON 值相等（物件不看鍵的順序；值為 undefined 的鍵視為不存在）。 */
export function jsonEqual(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (typeof a !== 'object' || typeof b !== 'object' || a === null || b === null) return false;
  if (Array.isArray(a) !== Array.isArray(b)) return false;
  if (Array.isArray(a) && Array.isArray(b)) {
    return a.length === b.length && a.every((item, index) => jsonEqual(item, b[index]));
  }
  const left = Object.entries(a as Record<string, unknown>).filter(([, value]) => value !== undefined);
  const right = b as Record<string, unknown>;
  const rightCount = Object.values(right).filter((value) => value !== undefined).length;
  return left.length === rightCount && left.every(([key, value]) => jsonEqual(value, right[key]));
}

// ---- 雲端上的檔案 ----

export type SyncKind = 'record' | 'settings' | 'organize' | 'prefs';

/** 雲端上一個副本檔的內容。 */
export interface SyncFile {
  schema: number;
  device: string;
  kind: SyncKind;
  /** record 才有：紀錄 id */
  id?: string;
  fields: Fields;
}

/** 檔案在同步位置裡的路徑；Google Drive 的應用程式資料夾不分層，後端自己把 `/` 換掉。 */
export const syncPath = {
  meta: 'meta.json',
  chart: (sourceHash: string) => `charts/${sourceHash}.txt`,
  device: (device: string) => `devices/${device}/device.json`,
  record: (device: string, id: string) => `devices/${device}/records/${id}.json`,
  settings: (device: string) => `devices/${device}/settings.json`,
  organize: (device: string) => `devices/${device}/organize.json`,
  prefs: (device: string) => `devices/${device}/prefs.json`,
  snapshot: (device: string) => `devices/${device}/snapshot.json`,
};

/**
 * 讀一個副本檔。格式比這一版新時回傳 'newer'：跳過這份並提示更新 App，
 * 不能拿舊版的理解去合併（每台只寫自己的檔案，所以舊版也不會把新格式寫壞）。
 */
export function readSyncFile(text: string): SyncFile | 'newer' | null {
  let data: unknown;
  try {
    data = JSON.parse(text);
  } catch {
    return null;
  }
  if (typeof data !== 'object' || data === null) return null;
  const file = data as Record<string, unknown>;
  if (!Number.isInteger(file.schema) || typeof file.device !== 'string' || typeof file.kind !== 'string') return null;
  if ((file.schema as number) > SYNC_SCHEMA) return 'newer';
  if (!['record', 'settings', 'organize', 'prefs'].includes(file.kind)) return null;
  if (typeof file.fields !== 'object' || file.fields === null) return null;
  const fields: Record<string, Entry> = {};
  for (const [key, raw] of Object.entries(file.fields as Record<string, unknown>)) {
    if (typeof raw !== 'object' || raw === null) continue;
    const entry = raw as Record<string, unknown>;
    if (!isStamp(entry.t)) continue;
    if (entry.d === true) fields[key] = { d: true, t: entry.t };
    else if ('v' in entry) fields[key] = { v: entry.v, t: entry.t };
  }
  return {
    schema: file.schema as number,
    device: file.device,
    kind: file.kind as SyncKind,
    ...(typeof file.id === 'string' ? { id: file.id } : {}),
    fields,
  };
}

// ---- 譜面紀錄 ----

/** 紀錄上跟著同步的欄位。原文另外存成 charts/<sha256>.txt，這裡只有雜湊。 */
const RECORD_KEYS = ['createdAt', 'name', 'sourceHash', 'majdata', 'wiki', 'adx', 'markers', 'folder', 'tags'] as const;

/**
 * 標註草稿上整個算一欄的欄位；notes 以音符 key、branches 以分支 id 各算一欄。
 * route、active、mainColor 註明只存在本機，不同步；本機影片的連結（路徑換台電腦就不對）也不同步。
 */
const DRAFT_KEYS = ['title', 'annotators', 'memo', 'ranges', 'groups', 'updatedAt', 'video'] as const;

const DRAFT = 'annotation.';
const NOTE = 'annotation.note.';
const BRANCH = 'annotation.branch.';

export function recordFields(record: ChartRecord): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const key of RECORD_KEYS) if (record[key] !== undefined) out[key] = record[key];
  if (record.annotation) Object.assign(out, draftValues(record.annotation));
  return out;
}

/** 草稿上跟著同步的欄位（`annotation.*`）。 */
function draftValues(draft: AnnotationDraft): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const key of DRAFT_KEYS) {
    if (draft[key] === undefined) continue;
    if (key === 'video' && draft.video?.kind === 'local') continue;
    out[DRAFT + key] = draft[key];
  }
  for (const [noteKey, note] of Object.entries(draft.notes)) out[NOTE + noteKey] = note;
  for (const branch of draft.branches) out[BRANCH + branch.id] = branch;
  return out;
}

/**
 * 把合併後的欄位套回紀錄。base 是本機的紀錄（本機沒有這筆時，給只有 id 的空殼），
 * 不同步的部分從 base 沿用。原文不在欄位裡：sourceHash 變了時由呼叫端換上對應的原文。
 * 沒有 sourceHash 或 createdAt（整筆被刪掉）時回傳 null。
 */
export function applyRecordFields(
  base: ChartRecord,
  fields: Fields,
  newDraft: () => AnnotationDraft,
): ChartRecord | null {
  const values = liveValues(fields);
  if (typeof values.sourceHash !== 'string' || typeof values.createdAt !== 'number') return null;
  const next: Record<string, unknown> = { ...base };
  for (const key of RECORD_KEYS) {
    if (key in values) next[key] = values[key];
    else delete next[key];
  }
  const record = next as unknown as ChartRecord;
  if (!Object.keys(values).some((key) => key.startsWith(DRAFT))) {
    delete record.annotation;
    return record;
  }
  record.annotation = draftFrom(values, base.annotation, newDraft());
  return record;
}

/**
 * 欄位值（只看 `annotation.*`）組回草稿。不同步的部分（route、active、mainColor、本機影片）沿用 local，
 * 沒有值的欄位用 fresh（空白草稿）的。
 */
function draftFrom(
  values: Record<string, unknown>,
  local: AnnotationDraft | undefined,
  fresh: AnnotationDraft,
): AnnotationDraft {
  const draft: AnnotationDraft = { ...fresh, ...(local ?? {}) };
  for (const key of DRAFT_KEYS) {
    if ((DRAFT + key) in values) (draft as unknown as Record<string, unknown>)[key] = values[DRAFT + key];
    else if (key === 'video' && local?.video?.kind === 'local') draft.video = local.video;
    else if (key === 'video') delete draft.video;
    else (draft as unknown as Record<string, unknown>)[key] = fresh[key];
  }
  draft.notes = {};
  const branches = new Map<string, AnnotationBranch>();
  for (const [key, value] of Object.entries(values)) {
    if (key.startsWith(NOTE)) draft.notes[key.slice(NOTE.length)] = value as AnnotationDraft['notes'][string];
    else if (key.startsWith(BRANCH)) branches.set(key.slice(BRANCH.length), value as AnnotationBranch);
  }
  draft.branches = keepOrder(local?.branches.map((branch) => branch.id) ?? [], branches, (a, b) =>
    a.from - b.from || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0),
  );
  // 本機選的路線與正在設定的線，指到已經不存在的分支時拿掉。
  draft.route = draft.route.filter((id) => branches.has(id));
  if (draft.active !== fresh.active && !branches.has(draft.active)) draft.active = fresh.active;
  return draft;
}

/**
 * 編輯器還沒存的修改疊到同步後的草稿上。base 是編輯器上次存檔（或載入）時的草稿，mine 是編輯器現在的草稿，
 * theirs 是同步後紀錄上的草稿：mine 跟 base 不一樣的欄位用 mine，其餘用 theirs。
 * 不同步的部分（目前的路線、正在設定的線、主線顏色、本機影片）沿用 mine。
 */
export function rebaseDraft(
  base: AnnotationDraft,
  mine: AnnotationDraft,
  theirs: AnnotationDraft,
  fresh: AnnotationDraft,
): AnnotationDraft {
  return draftFrom(rebaseValues(draftValues(base), draftValues(mine), draftValues(theirs)), mine, fresh);
}

/** 照 order 的順序排，order 裡沒有的（新加的）照 compare 排在後面。 */
function keepOrder<T>(order: string[], items: Map<string, T>, compare: (a: T, b: T) => number): T[] {
  const known = order.filter((id) => items.has(id)).map((id) => items.get(id)!);
  const added = [...items.entries()].filter(([id]) => !order.includes(id)).map(([, item]) => item);
  return [...known, ...added.sort(compare)];
}

// ---- 顯示設定與參數（settings store 的 'app'） ----

/** settings store 'app' 的形狀（state/settings.svelte.ts 的 StoredSettings）。 */
export interface StoredSettingsShape {
  view: Record<string, unknown>;
  config: Record<string, unknown>;
  firstSeconds: number;
  lineup?: number;
  viewLineup?: number;
}

/**
 * 只存在本機的顯示設定：zoom（盤面縮放）跟視窗大小有關。
 * lineup、viewLineup 也不同步：它們記的是「這一台已經套用到第幾代預設值」，
 * 同步了會讓別台重跑一次預設值重設，或跳過該做的重設。
 */
export const LOCAL_VIEW_KEYS: readonly string[] = ['zoom'];

export function settingsFields(stored: StoredSettingsShape): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(stored.view)) {
    if (value !== undefined && !LOCAL_VIEW_KEYS.includes(key)) out[`view.${key}`] = value;
  }
  for (const [key, value] of Object.entries(stored.config)) if (value !== undefined) out[`config.${key}`] = value;
  out.firstSeconds = stored.firstSeconds;
  return out;
}

/** 套回 settings；本機的 zoom、lineup、viewLineup 沿用 base。沒有值的欄位讀取時會用預設值。 */
export function applySettingsFields(base: StoredSettingsShape, fields: Fields): StoredSettingsShape {
  return applySettingsValues(base, liveValues(fields));
}

/** applySettingsFields 的欄位值版本（values 是 settingsFields 的形狀）。 */
export function applySettingsValues(base: StoredSettingsShape, values: Record<string, unknown>): StoredSettingsShape {
  const view: Record<string, unknown> = {};
  for (const key of LOCAL_VIEW_KEYS) if (base.view[key] !== undefined) view[key] = base.view[key];
  const config: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(values)) {
    if (key.startsWith('view.') && !LOCAL_VIEW_KEYS.includes(key.slice(5))) view[key.slice(5)] = value;
    else if (key.startsWith('config.')) config[key.slice(7)] = value;
  }
  return {
    ...base,
    view,
    config,
    firstSeconds: typeof values.firstSeconds === 'number' ? values.firstSeconds : base.firstSeconds,
  };
}

// ---- 資料夾與標籤（settings store 的 'records.organize'） ----

export interface OrganizeShape {
  folders: RecordFolder[];
  tags: RecordTag[];
  /** 使用者選了「兩筆都留」的重複紀錄（lib/sync/duplicates.ts 的 pairKey） */
  distinct?: string[];
}

export function organizeFields(organize: OrganizeShape): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const folder of organize.folders) out[`folder.${folder.id}`] = { name: folder.name, createdAt: folder.createdAt };
  for (const tag of organize.tags) out[`tag.${tag.name}`] = { color: tag.color };
  for (const key of organize.distinct ?? []) out[`distinct.${key}`] = true;
  return out;
}

/** 資料夾照建立時間排（和 Records 一致）；標籤沿用本機的順序，新的照名稱排在後面。 */
export function applyOrganizeFields(base: OrganizeShape, fields: Fields): OrganizeShape {
  const folders: RecordFolder[] = [];
  const tags = new Map<string, RecordTag>();
  const distinct: string[] = [];
  for (const [key, value] of Object.entries(liveValues(fields))) {
    const item = value as Record<string, unknown>;
    if (key.startsWith('distinct.')) {
      distinct.push(key.slice(9));
    } else if (key.startsWith('folder.')) {
      folders.push({ id: key.slice(7), name: String(item.name), createdAt: Number(item.createdAt) });
    } else if (key.startsWith('tag.')) {
      const name = key.slice(4);
      tags.set(name, { name, color: String(item.color) });
    }
  }
  folders.sort((a, b) => a.createdAt - b.createdAt || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0));
  return {
    folders,
    tags: keepOrder(base.tags.map((tag) => tag.name), tags, (a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0)),
    distinct: distinct.sort(),
  };
}

// ---- localStorage 的偏好（lib/prefs.ts） ----

/** lib/prefs.ts 的 PrefSpec；這裡不能在執行時 import，所以另外寫一份形狀。 */
export interface PrefShape {
  key: string;
  shape: 'value' | 'map';
  localEntry?: (entry: string) => boolean;
}

/** value 的偏好整個值一欄（`pref.<名稱>`）；map 的每個鍵一欄（`pref.<名稱>.<鍵>`），只存在本機的鍵略過。 */
export function prefFields(
  specs: Readonly<Record<string, PrefShape>>,
  read: (key: string) => string | null,
): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const [name, spec] of Object.entries(specs)) {
    const raw = read(spec.key);
    if (raw === null) continue;
    if (spec.shape === 'value') {
      out[`pref.${name}`] = raw;
      continue;
    }
    const map = parseObject(raw);
    for (const [entry, value] of Object.entries(map)) {
      if (!spec.localEntry?.(entry)) out[`pref.${name}.${entry}`] = value;
    }
  }
  return out;
}

/**
 * 套回偏好：回傳每個 localStorage 鍵該寫的新值（null＝刪掉）。
 * map 的偏好由合併結果重組，再加回只存在本機的鍵。
 */
export function applyPrefFields(
  specs: Readonly<Record<string, PrefShape>>,
  fields: Fields,
  read: (key: string) => string | null,
): Record<string, string | null> {
  const values = liveValues(fields);
  const out: Record<string, string | null> = {};
  for (const [name, spec] of Object.entries(specs)) {
    if (spec.shape === 'value') {
      const value = values[`pref.${name}`];
      out[spec.key] = typeof value === 'string' ? value : null;
      continue;
    }
    const prefix = `pref.${name}.`;
    const map: Record<string, unknown> = {};
    for (const [entry, value] of Object.entries(parseObject(read(spec.key)))) {
      if (spec.localEntry?.(entry)) map[entry] = value;
    }
    for (const [key, value] of Object.entries(values)) {
      if (key.startsWith(prefix)) map[key.slice(prefix.length)] = value;
    }
    out[spec.key] = Object.keys(map).length > 0 ? JSON.stringify(map) : null;
  }
  return out;
}

function parseObject(raw: string | null): Record<string, unknown> {
  if (raw === null) return {};
  try {
    const data: unknown = JSON.parse(raw);
    return typeof data === 'object' && data !== null && !Array.isArray(data) ? (data as Record<string, unknown>) : {};
  } catch {
    return {};
  }
}
