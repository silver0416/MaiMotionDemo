/**
 * 同步狀態資料庫 maimotion-sync（docs/CLOUD_SYNC.md「第二階段設計」）。
 *
 * 照 maimotion-evaluations 的做法另開一個資料庫，主資料庫的版本號不動。
 * - meta：裝置 id、開始同步的時間、時鐘、後端的變更位置、已上傳的原文、待上傳清單、還沒能套回的別台欄位、
 *   第一次同步等使用者選的物件與選擇
 * - copies：每個物件這台的副本（合併後的完整欄位）
 * - conflicts：被別台較新的值蓋掉的本機修改，保留最近 CONFLICT_LIMIT 份
 *
 * 打不開時回傳 null：同步整個停用，App 照常只存在本機。
 */

import type { SyncObject } from './changes.ts';
import { newState, type Conflict, type FirstSyncChoice, type StateStore, type SyncState } from './engine.ts';
import type { Fields, Stamp } from './format.ts';

const DB_NAME = 'maimotion-sync';
const DB_VERSION = 1;
const STORE_META = 'meta';
const STORE_COPIES = 'copies';
const STORE_CONFLICTS = 'conflicts';
const CONFLICT_LIMIT = 200;

/** 衝突備份的一筆（autoIncrement 鍵，越後面越新）。 */
export interface StoredConflict extends Conflict {
  seq?: number;
}

function request<T>(req: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
}

function finished(tx: IDBTransaction): Promise<void> {
  return new Promise((resolve, reject) => {
    tx.oncomplete = () => resolve();
    tx.onerror = () => reject(tx.error);
    tx.onabort = () => reject(tx.error);
  });
}

function openSyncDb(): Promise<IDBDatabase | null> {
  return new Promise((resolve) => {
    if (typeof indexedDB === 'undefined') {
      resolve(null);
      return;
    }
    let req: IDBOpenDBRequest;
    try {
      req = indexedDB.open(DB_NAME, DB_VERSION);
    } catch {
      resolve(null);
      return;
    }
    req.onupgradeneeded = () => {
      const db = req.result;
      if (!db.objectStoreNames.contains(STORE_META)) db.createObjectStore(STORE_META);
      if (!db.objectStoreNames.contains(STORE_COPIES)) db.createObjectStore(STORE_COPIES);
      if (!db.objectStoreNames.contains(STORE_CONFLICTS)) {
        db.createObjectStore(STORE_CONFLICTS, { keyPath: 'seq', autoIncrement: true });
      }
    };
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => resolve(null);
    req.onblocked = () => resolve(null);
  });
}

function newDeviceId(): string {
  return crypto.randomUUID().replace(/-/g, '').slice(0, 16);
}

/** 寫入一組 meta 鍵（同一個交易）。 */
async function putMeta(db: IDBDatabase, values: Record<string, unknown>): Promise<void> {
  const tx = db.transaction(STORE_META, 'readwrite');
  const meta = tx.objectStore(STORE_META);
  for (const [key, value] of Object.entries(values)) meta.put(value, key);
  await finished(tx);
}

class IndexedDbStore implements StateStore {
  readonly #db: IDBDatabase;

  constructor(db: IDBDatabase) {
    this.#db = db;
  }

  async saveCopy(
    object: SyncObject,
    fields: Fields,
    queue?: { pending: Map<SyncObject, number>; unsent: Set<SyncObject> },
  ): Promise<void> {
    const tx = this.#db.transaction(queue ? [STORE_COPIES, STORE_META] : STORE_COPIES, 'readwrite');
    tx.objectStore(STORE_COPIES).put(fields, object);
    if (queue) {
      const meta = tx.objectStore(STORE_META);
      meta.put([...queue.pending], 'pending');
      meta.put([...queue.unsent], 'unsent');
    }
    await finished(tx);
  }

  saveQueue(pending: Map<SyncObject, number>, unsent: Set<SyncObject>): Promise<void> {
    return putMeta(this.#db, { pending: [...pending], unsent: [...unsent] });
  }

  saveWaiting(waiting: Map<SyncObject, Fields>): Promise<void> {
    return putMeta(this.#db, { waiting: [...waiting] });
  }

  saveChoices(held: Map<SyncObject, string[]>, choices: Map<SyncObject, FirstSyncChoice>): Promise<void> {
    return putMeta(this.#db, { held: [...held], choices: [...choices] });
  }

  saveMeta(meta: { clock: Stamp | null; cursor: string | null; charts: Set<string> }): Promise<void> {
    return putMeta(this.#db, { clock: meta.clock, cursor: meta.cursor, charts: [...meta.charts] });
  }

  async addConflicts(conflicts: Conflict[]): Promise<void> {
    const tx = this.#db.transaction(STORE_CONFLICTS, 'readwrite');
    const store = tx.objectStore(STORE_CONFLICTS);
    for (const conflict of conflicts) store.add(conflict);
    const keys = await request(store.getAllKeys());
    for (const key of keys.slice(0, Math.max(0, keys.length - CONFLICT_LIMIT))) store.delete(key);
    await finished(tx);
  }

  /** 記下這份同步狀態屬於哪個雲端位置（換帳號或換雲端時整個重來）。 */
  saveLocation(location: string): Promise<void> {
    return putMeta(this.#db, { location });
  }

  /** 關掉資料庫連線（清除前要先關，否則刪不掉）。 */
  close(): void {
    this.#db.close();
  }

  /** 衝突備份，新的在前。 */
  async conflicts(): Promise<StoredConflict[]> {
    const tx = this.#db.transaction(STORE_CONFLICTS, 'readonly');
    const all = await request(tx.objectStore(STORE_CONFLICTS).getAll());
    return (all as StoredConflict[]).reverse();
  }
}

export interface LoadedSync {
  state: SyncState;
  store: IndexedDbStore;
  /** 這份同步狀態屬於哪個雲端位置；還沒連過真的雲端時是 null。 */
  location: string | null;
}

/** 讀回同步狀態；第一次用時產生裝置 id 並記下開始同步的時間。資料庫打不開時回傳 null。 */
export async function loadSyncState(): Promise<LoadedSync | null> {
  const db = await openSyncDb();
  if (!db) return null;
  try {
    const tx = db.transaction([STORE_META, STORE_COPIES], 'readonly');
    const meta = tx.objectStore(STORE_META);
    const copiesStore = tx.objectStore(STORE_COPIES);
    const [location, device, joined, clock, cursor, charts, pending, unsent, waiting, held, choices, copyKeys, copyValues] = await Promise.all([
      request(meta.get('location')),
      request(meta.get('device')),
      request(meta.get('joined')),
      request(meta.get('clock')),
      request(meta.get('cursor')),
      request(meta.get('charts')),
      request(meta.get('pending')),
      request(meta.get('unsent')),
      request(meta.get('waiting')),
      request(meta.get('held')),
      request(meta.get('choices')),
      request(copiesStore.getAllKeys()),
      request(copiesStore.getAll()),
    ]);
    const store = new IndexedDbStore(db);
    if (typeof device !== 'string' || typeof joined !== 'number') {
      const state = newState(newDeviceId());
      await putMeta(db, { device: state.device, joined: state.joined });
      return { state, store, location: null };
    }
    const state = newState(device, joined);
    state.clock = Array.isArray(clock) ? (clock as unknown as Stamp) : null;
    state.cursor = typeof cursor === 'string' ? cursor : null;
    state.charts = new Set(Array.isArray(charts) ? (charts as string[]) : []);
    state.pending = new Map(Array.isArray(pending) ? (pending as [SyncObject, number][]) : []);
    state.unsent = new Set(Array.isArray(unsent) ? (unsent as SyncObject[]) : []);
    state.waiting = new Map(Array.isArray(waiting) ? (waiting as [SyncObject, Fields][]) : []);
    state.held = new Map(Array.isArray(held) ? (held as [SyncObject, string[]][]) : []);
    state.choices = new Map(Array.isArray(choices) ? (choices as [SyncObject, FirstSyncChoice][]) : []);
    copyKeys.forEach((key, index) => state.copies.set(String(key), copyValues[index] as Fields));
    return { state, store, location: typeof location === 'string' ? location : null };
  } catch {
    return null;
  }
}

/** 清掉同步狀態資料庫：換了雲端位置時重來，或開發時把假雲端的痕跡收乾淨。 */
export function deleteSyncDatabase(): Promise<void> {
  return new Promise((resolve) => {
    try {
      const req = indexedDB.deleteDatabase(DB_NAME);
      req.onsuccess = () => resolve();
      req.onerror = () => resolve();
      req.onblocked = () => resolve();
    } catch {
      resolve();
    }
  });
}
