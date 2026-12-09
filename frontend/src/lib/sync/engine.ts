/**
 * 同步引擎的一輪（docs/CLOUD_SYNC.md「第二階段設計」）：蓋時間戳 → 拉 → 套回 → 推。
 *
 * 只靠介面接本機（LocalSide）、雲端（SyncBackend）與狀態保存（StateStore），
 * 所以可以在 Node 裡用假的本機與記憶體雲端測（frontend/tests/sync-engine.test.ts）。
 * 這個檔案執行時只能 import 同資料夾、不碰瀏覽器的模組，而且要寫副檔名（Node 直接跑）。
 */

import type { SyncObject } from './changes.ts';
import {
  SYNC_SCHEMA,
  isLive,
  laterStamp,
  liveValues,
  mergeFields,
  nextStamp,
  readSyncFile,
  stampChanges,
  syncPath,
  type Entry,
  type Fields,
  type Stamp,
  type SyncFile,
  type SyncKind,
} from './format.ts';

/** 雲端：只認得路徑與文字。各家 API 後端實作這個介面。 */
export interface SyncBackend {
  /** cursor 之後有變的檔案路徑與新的 cursor；cursor 為 null 時列出全部。 */
  changes(cursor: string | null): Promise<{ paths: string[]; cursor: string }>;
  /** 檔案內容；不存在時回傳 null。 */
  read(path: string): Promise<string | null>;
  write(path: string, text: string): Promise<void>;
}

/** 本機資料：讀出目前的欄位、套回合併後的欄位。 */
export interface LocalSide {
  /** 所有本機物件（啟動時全部排進待上傳；沒變的不會真的上傳）。 */
  objects(): Promise<SyncObject[]>;
  /** 本機目前的欄位；物件不存在（例如紀錄刪了）時回傳 null。 */
  read(object: SyncObject): Promise<Record<string, unknown> | null>;
  /** 紀錄的原文（上傳 charts/ 用）；找不到時回傳 null。 */
  source(sourceHash: string): Promise<string | null>;
  /**
   * 套回合併後的完整欄位；本機沒有的原文用 fetchChart 下載。
   * 還不能套（例如雲端還沒有那份原文）時回傳 false，下一輪再試；本機的資料要保持原樣。
   */
  apply(
    object: SyncObject,
    fields: Fields,
    fetchChart: (sourceHash: string) => Promise<string | null>,
  ): Promise<boolean>;
  /**
   * 第一次同步這個物件時，本機與雲端都有、值又不一樣、要先問使用者留哪邊的欄位（沒有就回傳空陣列）。
   * 有的話這個物件先暫停（不上傳、不套回），等 chooseFirstSync。沒實作＝從不問，雲端已有的值優先。
   */
  compare?(object: SyncObject, local: Record<string, unknown>, remote: Record<string, unknown>): string[];
  /** 每輪同步之後的整理（例如合併重複的紀錄）；這裡做的修改是本機修改，下一輪上傳。 */
  tidy?(): Promise<void>;
  /** 停用：之後 apply 一律回傳 false、tidy 不做事（進行中的那一輪不會再寫回本機）。 */
  close?(): void;
}

/** 第一次同步時本機與雲端不一樣，使用者選留哪邊：cloud＝雲端的、local＝這台的。 */
export type FirstSyncChoice = 'cloud' | 'local';

/** 一個被別台較新的值蓋掉的本機修改（還沒上傳過），存起來讓使用者找回。 */
export interface Conflict {
  object: SyncObject;
  field: string;
  local: unknown;
  remote: Entry;
  at: number;
}

export interface SyncState {
  device: string;
  /** 這台開始同步的時間（epoch 毫秒），算起始時間戳用（見 baselineStamp） */
  joined: number;
  /** 本機發出或看過的最新時間戳 */
  clock: Stamp | null;
  /** 後端的變更位置 */
  cursor: string | null;
  /** 每個物件這台的副本（合併後的完整欄位） */
  copies: Map<SyncObject, Fields>;
  /** 待蓋時間戳的物件 → 最後修改時間（epoch 毫秒）；UNKNOWN_TIME 表示不知道什麼時候改的（啟動時排進來的） */
  pending: Map<SyncObject, number>;
  /** 副本有本機修改、還沒上傳成功的物件 */
  unsent: Set<SyncObject>;
  /** 已上傳的原文雜湊 */
  charts: Set<string>;
  /** 拉下來、還沒能套回本機的別台欄位（下一輪再試） */
  waiting: Map<SyncObject, Fields>;
  /** 等使用者選留哪邊的物件 → 不一樣的欄位（見 LocalSide.compare） */
  held: Map<SyncObject, string[]>;
  /** 使用者對第一次同步的選擇 */
  choices: Map<SyncObject, FirstSyncChoice>;
}

export interface StateStore {
  /**
   * 存一個物件的副本。有 queue 時待上傳清單一起存（同一個交易）：副本存了、清單沒存就關掉 App 的話，
   * 下次啟動副本已經是新值、卻不在待上傳裡，那個修改就永遠送不出去。
   */
  saveCopy(
    object: SyncObject,
    fields: Fields,
    queue?: { pending: Map<SyncObject, number>; unsent: Set<SyncObject> },
  ): Promise<void>;
  saveQueue(pending: Map<SyncObject, number>, unsent: Set<SyncObject>): Promise<void>;
  saveWaiting(waiting: Map<SyncObject, Fields>): Promise<void>;
  saveMeta(meta: { clock: Stamp | null; cursor: string | null; charts: Set<string> }): Promise<void>;
  addConflicts(conflicts: Conflict[]): Promise<void>;
  saveChoices(held: Map<SyncObject, string[]>, choices: Map<SyncObject, FirstSyncChoice>): Promise<void>;
}

/** 一輪同步進行中的進度：download＝下載別台的副本，upload＝上傳這台的修改。 */
export interface SyncProgress {
  phase: 'download' | 'upload';
  done: number;
  total: number;
}

export interface SyncResult {
  uploaded: number;
  applied: number;
  /** 還不能套回、留到下一輪的物件數 */
  waiting: number;
  /** 等使用者選留哪邊的物件數 */
  held: number;
  conflicts: number;
  /** 讀到比這一版新的格式（要提示更新 App） */
  newer: boolean;
}

export function newState(device: string, joined: number = Date.now()): SyncState {
  return {
    device,
    joined,
    clock: null,
    cursor: null,
    copies: new Map(),
    pending: new Map(),
    unsent: new Set(),
    charts: new Set(),
    waiting: new Map(),
    held: new Map(),
    choices: new Map(),
  };
}

/** 啟動時把所有本機物件排進待上傳用的修改時間：不知道是什麼時候改的。 */
export const UNKNOWN_TIME = 0;

/**
 * 起始時間戳：這台第一次同步時，本機原有的資料蓋這個。毫秒是負的「開始同步的時間」，
 * 所以任何真的修改（正的毫秒）都比它新；兩台的原有資料相比，先開始同步的那台較新。
 * 也就是第一次連上時，雲端上已經有的值優先，本機才有的資料照樣保留並上傳。
 */
function baselineStamp(state: SyncState): Stamp {
  return [-state.joined, 0, state.device];
}

/**
 * 待上傳物件的時間戳。這台還沒有副本的物件（第一次同步前就有的資料，包括離線時第一次同步前的修改）
 * 一律用起始時間戳：只改到一個設定，整份設定存檔時其他沒動的欄位也會在裡面，不能讓它們蓋掉雲端的值。
 * 有副本之後，只有跟副本不同的欄位會換新的時間戳。
 */
function stampFor(state: SyncState, object: SyncObject, at: number, now: number): Stamp {
  const time = at === UNKNOWN_TIME ? now : at;
  // 使用者選了使用本裝置資料：照真的修改時間，蓋過雲端不一樣的值。
  if (!state.copies.has(object) && state.choices.get(object) !== 'local') return baselineStamp(state);
  return nextStamp(state.clock, time, state.device);
}

/**
 * 使用者選了第一次同步留哪邊。cloud：雲端已有的欄位直接用雲端的值，本機才有的欄位照樣保留並上傳（見 syncOnce）；
 * local：這台的值照現在的時間蓋時間戳，雲端不一樣的值被蓋掉（兩邊各自才有的照樣合在一起）。
 */
export function chooseFirstSync(state: SyncState, object: SyncObject, choice: FirstSyncChoice, now = Date.now()): void {
  state.held.delete(object);
  state.choices.set(object, choice);
  state.pending.set(object, choice === 'local' ? now : UNKNOWN_TIME);
}

function kindOf(object: SyncObject): SyncKind {
  return object.startsWith('record:') ? 'record' : (object as SyncKind);
}

function pathOf(device: string, object: SyncObject): string {
  const kind = kindOf(object);
  return kind === 'record' ? syncPath.record(device, object.slice('record:'.length)) : syncPath[kind](device);
}

function objectOf(file: SyncFile): SyncObject | null {
  if (file.kind !== 'record') return file.kind;
  return file.id ? `record:${file.id}` : null;
}

/** 別台裝置的副本檔（devices/<別台>/ 底下、不是 device.json 與快照）。 */
function isOtherCopy(path: string, device: string): boolean {
  return (
    path.startsWith('devices/') &&
    !path.startsWith(`devices/${device}/`) &&
    !path.endsWith('/device.json') &&
    !path.endsWith('/snapshot.json')
  );
}

/**
 * 跑一輪同步。後端出錯時往外丟：沒上傳成功的物件留在 unsent；
 * 拉下來的變更要套回本機之後才寫進副本，變更位置也是全部處理完才往前推，所以下一輪會從同一個位置重拉。
 * onProgress：下載別台的副本、上傳這台的修改時，開始前與每處理完一個各呼叫一次（畫面上的進度條）。
 */
export async function syncOnce(
  state: SyncState,
  local: LocalSide,
  backend: SyncBackend,
  store: StateStore,
  now: number = Date.now(),
  onProgress?: (progress: SyncProgress) => void,
): Promise<SyncResult> {
  const result: SyncResult = { uploaded: 0, applied: 0, waiting: 0, held: 0, conflicts: 0, newer: false };

  // 1. 本機修改蓋上修改時間的時間戳。第一次同步、可能要問使用者的物件先等拉完再說。
  const pending = new Map(state.pending);
  const changedHere = new Map<SyncObject, Set<string>>();
  // 上一輪沒送成功的物件：這台蓋的欄位可能是還沒上傳的修改，被別台蓋掉時也要備份。
  const unsentBefore = new Set(state.unsent);
  const firstTime: SyncObject[] = [];
  const stampPending = async (object: SyncObject, at: number) => {
    const before = state.copies.get(object) ?? {};
    const stamp = stampFor(state, object, at, now);
    const after = stampChanges((await local.read(object)) ?? {}, before, stamp);
    const changed = Object.keys(after).filter((key) => after[key] !== before[key]);
    if (changed.length > 0) {
      state.clock = laterStamp(state.clock, stamp);
      state.copies.set(object, after);
      state.unsent.add(object);
      changedHere.set(object, new Set(changed));
      await store.saveCopy(object, after, { pending: state.pending, unsent: state.unsent });
    }
    if (state.pending.get(object) === at) state.pending.delete(object);
  };
  // 選了使用雲端資料、還沒有副本的物件：記下現在的本機值，拉完再處理（見步驟 3）。
  const adopt = new Map<SyncObject, Record<string, unknown>>();
  for (const [object, at] of pending) {
    if (state.held.has(object)) continue;
    if (!state.copies.has(object) && state.choices.get(object) === 'cloud') {
      adopt.set(object, (await local.read(object)) ?? {});
      continue;
    }
    if (local.compare && !state.copies.has(object) && !state.choices.has(object)) {
      firstTime.push(object);
      continue;
    }
    await stampPending(object, at);
  }
  await store.saveQueue(state.pending, state.unsent);

  // 2. 拉：別台的副本先收進 incoming（含上一輪還沒能套回的）。
  const { paths, cursor } = await backend.changes(state.cursor);
  const incoming = new Map(state.waiting);
  const downloads = paths.filter((path) => isOtherCopy(path, state.device));
  if (downloads.length > 0) onProgress?.({ phase: 'download', done: 0, total: downloads.length });
  for (const [index, path] of downloads.entries()) {
    const text = await backend.read(path);
    onProgress?.({ phase: 'download', done: index + 1, total: downloads.length });
    const file = text === null ? null : readSyncFile(text);
    if (file === 'newer') {
      result.newer = true;
      continue;
    }
    const object = file && objectOf(file);
    if (!file || !object) continue;
    incoming.set(object, mergeFields(incoming.get(object) ?? {}, file.fields));
    // 時鐘推到看過的最大時間戳：之後本機的修改一定比看過的新。
    for (const entry of Object.values(file.fields)) state.clock = laterStamp(state.clock, entry.t);
  }

  // 第一次同步的物件：雲端也有而且不一樣就暫停、等使用者選；否則照常蓋時間戳（雲端已有的值優先）。
  for (const object of firstTime) {
    const remote = incoming.get(object);
    const differs =
      remote && local.compare
        ? local.compare(object, (await local.read(object)) ?? {}, liveValues(remote))
        : [];
    if (differs.length > 0) state.held.set(object, differs);
    else await stampPending(object, pending.get(object)!);
  }
  await store.saveQueue(state.pending, state.unsent);

  // 3. 併進這台的副本並套回本機；套回成功才寫進副本。
  const fetchChart = (sourceHash: string) => backend.read(syncPath.chart(sourceHash));
  const waiting = new Map<SyncObject, Fields>();
  for (const [object, remote] of incoming) {
    if (state.held.has(object)) {
      waiting.set(object, remote);
      continue;
    }
    const base = adopt.get(object);
    if (base) {
      // 使用雲端資料：雲端已有的欄位（含刪掉的）直接用雲端的，本機才有的蓋起始時間戳一起上傳。
      // 不靠時間戳比新舊：這台的起始時間戳可能比雲端那台的新，別台選雲端時蓋的時間戳也可能一樣。
      adopt.delete(object);
      const current = (await local.read(object)) ?? {};
      const stamp = baselineStamp(state);
      const own = Object.fromEntries(Object.entries(current).filter(([key]) => !(key in remote)));
      let merged = mergeFields(stampChanges(own, {}, stamp), remote);
      // 這一輪進行中（拉的時候）使用者又改的欄位：照修改時間蓋上去，不讓給雲端。
      const at = state.pending.get(object);
      const edited = nextStamp(state.clock, at === undefined || at === UNKNOWN_TIME ? now : at, state.device);
      const edits = Object.entries(stampChanges(current, stampChanges(base, {}, stamp), edited)).filter(
        ([, entry]) => entry.t === edited,
      );
      if (edits.length > 0) merged = mergeFields(merged, Object.fromEntries(edits));
      if (!(await local.apply(object, merged, fetchChart))) {
        waiting.set(object, remote);
        continue;
      }
      state.clock = laterStamp(state.clock, edits.length > 0 ? edited : stamp);
      state.copies.set(object, merged);
      state.unsent.add(object);
      if (at !== undefined && state.pending.get(object) === at) state.pending.delete(object);
      await store.saveCopy(object, merged, { pending: state.pending, unsent: state.unsent });
      result.applied += 1;
      continue;
    }
    const before = state.copies.get(object) ?? {};
    let merged = mergeFields(before, remote);
    const newer = Object.keys(merged).filter((key) => merged[key] !== before[key]);
    if (newer.length === 0) continue;
    // 這一輪進行中本機又改過：那些修改先蓋上時間戳一起併進去，套回時才不會被蓋掉。
    const at = state.pending.get(object);
    let stamp: Stamp | null = null;
    if (at !== undefined) {
      stamp = stampFor(state, object, at, now);
      merged = mergeFields(merged, stampChanges((await local.read(object)) ?? {}, before, stamp));
    }
    if (!(await local.apply(object, merged, fetchChart))) {
      waiting.set(object, remote);
      continue;
    }
    const mine = changedHere.get(object);
    const retried = unsentBefore.has(object);
    const lost: Conflict[] = [];
    for (const key of newer) {
      const entry = merged[key];
      const old = before[key];
      const unsentHere = mine?.has(key) || (retried && isLive(old) && old.t[2] === state.device);
      if (unsentHere && isLive(old) && entry.t[2] !== state.device) {
        lost.push({ object, field: key, local: old.v, remote: entry, at: now });
      }
    }
    // 衝突備份在副本之前存：副本存了之後這一輪才中斷的話，下一輪就找不到被蓋掉的值了。
    if (lost.length > 0) {
      await store.addConflicts(lost);
      result.conflicts += lost.length;
    }
    if (stamp) {
      state.clock = laterStamp(state.clock, stamp);
      state.unsent.add(object);
      if (state.pending.get(object) === at) state.pending.delete(object);
    }
    state.copies.set(object, merged);
    await store.saveCopy(object, merged, stamp ? { pending: state.pending, unsent: state.unsent } : undefined);
    result.applied += 1;
  }
  // 選了使用雲端資料、雲端卻已經沒有的：照一般的第一次同步上傳。
  for (const object of adopt.keys()) await stampPending(object, pending.get(object)!);
  state.cursor = cursor;
  state.waiting = waiting;
  result.waiting = [...waiting.keys()].filter((object) => !state.held.has(object)).length;
  result.held = state.held.size;
  await store.saveWaiting(waiting);
  await store.saveChoices(state.held, state.choices);

  // 4. 推：先送原文，再送副本；每送成功一個就從 unsent 拿掉。
  const uploads = [...state.unsent];
  if (uploads.length > 0) onProgress?.({ phase: 'upload', done: 0, total: uploads.length });
  for (const object of uploads) {
    const fields = state.copies.get(object) ?? {};
    const hash = liveValues(fields).sourceHash;
    if (typeof hash === 'string' && !state.charts.has(hash)) {
      const text = await local.source(hash);
      if (text !== null) {
        await backend.write(syncPath.chart(hash), text);
        state.charts.add(hash);
      }
    }
    const kind = kindOf(object);
    const file: SyncFile = {
      schema: SYNC_SCHEMA,
      device: state.device,
      kind,
      ...(kind === 'record' ? { id: object.slice('record:'.length) } : {}),
      fields,
    };
    await backend.write(pathOf(state.device, object), JSON.stringify(file));
    state.unsent.delete(object);
    result.uploaded += 1;
    onProgress?.({ phase: 'upload', done: result.uploaded, total: uploads.length });
  }

  await store.saveQueue(state.pending, state.unsent);
  await store.saveMeta({ clock: state.clock, cursor: state.cursor, charts: state.charts });
  return result;
}

/** 開發與測試用的雲端：全部存在記憶體，cursor 是寫入序號。不對使用者開放。 */
export class MemoryBackend implements SyncBackend {
  readonly files = new Map<string, { text: string; seq: number }>();
  #seq = 0;

  async changes(cursor: string | null): Promise<{ paths: string[]; cursor: string }> {
    const since = cursor === null ? 0 : Number(cursor);
    const paths = [...this.files.entries()].filter(([, file]) => file.seq > since).map(([path]) => path);
    return { paths, cursor: String(this.#seq) };
  }

  async read(path: string): Promise<string | null> {
    return this.files.get(path)?.text ?? null;
  }

  async write(path: string, text: string): Promise<void> {
    this.#seq += 1;
    this.files.set(path, { text, seq: this.#seq });
  }
}
