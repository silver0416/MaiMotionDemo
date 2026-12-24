/**
 * 同步引擎在瀏覽器裡的本機端（docs/CLOUD_SYNC.md「第二階段設計」）：從 App 的狀態讀出欄位、把合併後的欄位套回去。
 *
 * - 紀錄、資料夾與標籤：Records 的 applySynced* 方法（更新記憶體與資料庫，不當成本機修改）。
 *   目前開著的紀錄另外叫標註編輯器換上同步後的草稿；原文變了就重新分析。
 * - 設定：還沒存的本機修改疊在同步來的值上，寫回資料庫並套到畫面上。
 * - 偏好：寫回 localStorage 並通知監聽者。
 * - 每輪套回別台的東西後整理一次（tidy）：同名資料夾併成一個；重複的紀錄只有一邊做過事就直接合併，
 *   兩邊都標過而且不一樣的列進 syncQuestions.duplicates，等使用者用 resolveDuplicate 決定。
 */

import { emptyDraft } from '../annotation';
import { hashText } from '../db';
import { SYNCED_PREFS, applySyncedPref, notifyPref, readPrefJson, writePrefJson } from '../prefs';
import { annotation } from '../../state/annotation.svelte';
import { recordTitle, records, type ChartRecord } from '../../state/records.svelte';
import { session } from '../../state/session.svelte';
import {
  applySyncedSettings,
  savedSettings,
  settingsCustomized,
  storedSettings,
  type StoredSettings,
} from '../../state/settings.svelte';
import { ORGANIZE_OBJECT, PREFS_OBJECT, SETTINGS_OBJECT, recordIdOf, recordObject, type SyncObject } from './changes';
import {
  duplicateFolders,
  findDuplicates,
  mergeDuplicate,
  pairKey,
  settleDuplicates,
  survivor,
  type DuplicateChoice,
  type DuplicatePair,
} from './duplicates';
import type { LocalSide, SyncState } from './engine';
import {
  applyOrganizeFields,
  applyPrefFields,
  applyRecordFields,
  applySettingsValues,
  jsonEqual,
  liveValues,
  organizeFields,
  prefFields,
  rebaseValues,
  recordFields,
  settingsFields,
  type Entry,
  type Fields,
  type StoredSettingsShape,
} from './format';

/** 重複的紀錄裡要問使用者的一對（設定頁的詢問畫面用）。 */
export interface DuplicateQuestion {
  key: string;
  /** both-annotated＝兩邊都標過而且不一樣；different-source＝來源相同但原文不同 */
  reason: 'both-annotated' | 'different-source';
  /** 兩邊都標了、但標的不一樣的音符數 */
  conflicts: number;
  /** 兩筆，合併後留下 id 的那筆在前 */
  records: {
    id: string;
    title: string;
    /** 這台建的 */
    here: boolean;
    notes: number;
    markers: number;
    createdAt: number;
    updatedAt: number;
  }[];
}

/** 等使用者決定的同步問題。第一次同步留哪邊的設定見 SyncRunner.report.held。 */
export const syncQuestions = $state<{ duplicates: DuplicateQuestion[] }>({ duplicates: [] });

/**
 * 讀不到 localStorage 時直接丟例外（這一輪失敗、之後再試）：回傳 null 會被當成偏好全刪了。
 */
function readStorage(key: string): string | null {
  return localStorage.getItem(key);
}

/** 第一次同步時兩邊不一樣要問的偏好：外觀與標註者。其他偏好（上次的選擇、清單排序）雲端的優先，不問。 */
const ASKED_PREFS = ['pref.theme', 'pref.annotator', 'pref.annotateAdvance', 'pref.annotateFollow'];

/** 兩邊都有、值又不同的欄位。 */
function differing(keys: Iterable<string>, local: Record<string, unknown>, remote: Record<string, unknown>): string[] {
  return [...keys].filter((key) => key in local && key in remote && !jsonEqual(local[key], remote[key]));
}

function shape(settings: StoredSettings): StoredSettingsShape {
  return settings as unknown as StoredSettingsShape;
}

/**
 * 紀錄與設定都讀完資料庫才開始同步。讀完前的「空的」不能拿去比，否則會被當成全刪了。
 */
async function loaded(): Promise<void> {
  while (!records.loaded || !savedSettings()) await new Promise((resolve) => setTimeout(resolve, 50));
}

function assertLoaded(): void {
  if (!records.loaded || !savedSettings()) throw new Error('本機資料還沒讀完');
  // 讀不到資料庫時本機看起來是空的：拿去比會變成「全部刪掉」，送到其他裝置。
  if (!records.storageOk) throw new Error('讀不到本機資料庫，暫停同步');
}

/** 這筆紀錄目前的欄位（沒有這筆時是 null），用來看下載原文期間本機有沒有改過。 */
function recordNow(id: string): Record<string, unknown> | null {
  const record = records.get(id);
  return record ? recordFields($state.snapshot(record) as ChartRecord) : null;
}

/** 上一次下載、因為本機正在改而沒套回的原文；下一輪不用再下載一次。 */
let fetchedSource: { hash: string; text: string } | null = null;

/**
 * 套回一筆紀錄；寫不進資料庫時回傳 false（下一輪再試）。
 * closed：同步已經停了（例如正在清除所有資料）；等下載的這段期間停掉的話就不寫。
 */
async function applyRecord(
  id: string,
  fields: Fields,
  fetchChart: (sourceHash: string) => Promise<string | null>,
  closed: () => boolean,
): Promise<boolean> {
  const hash = liveValues(fields).sourceHash;
  // 原文先準備好（可能要下載），之後的套回一次同步做完，中間不會插進本機的修改。
  let source: string | null = null;
  if (typeof hash === 'string' && records.get(id)?.sourceHash !== hash) {
    const before = recordNow(id);
    source =
      records.findByHash(hash)?.source ??
      (fetchedSource?.hash === hash ? fetchedSource.text : await fetchChart(hash));
    // 雲端還沒有這份原文，或內容對不上雜湊：先不套，下一輪再試。
    if (source === null || (await hashText(source)) !== hash || closed()) return false;
    // 下載期間本機又改了這筆：fields 是改之前合併的，套上去會蓋掉剛才的修改。
    // 這次先不套，下一輪連同那個修改一起合併（原文先留著，不用再下載）。
    if (!jsonEqual(before, recordNow(id))) {
      fetchedSource = { hash, text: source };
      return false;
    }
    if (fetchedSource?.hash === hash) fetchedSource = null;
  }
  const current = records.get(id);
  const base = current ? ($state.snapshot(current) as ChartRecord) : ({ id } as ChartRecord);
  const next = applyRecordFields(base, fields, () => emptyDraft());
  // 刪除：記憶體裡已經沒有也照樣刪資料庫（上一次可能只刪掉記憶體、資料庫沒刪成功）。
  if (!next) return records.applySyncedRemoval(id);
  if (source !== null) next.source = source;
  else if (!current || current.sourceHash !== next.sourceHash) return false;
  const sourceChanged = current !== null && current.source !== next.source;
  const saved = records.applySynced(next);
  if (records.activeId === id) {
    annotation.syncFromRecord(next);
    if (sourceChanged) void session.load(next.source);
  }
  return saved;
}

function organizeNow() {
  return $state.snapshot({ folders: records.folders, tags: records.tags, distinct: records.distinct });
}

/** 影片歸屬裡指向被併掉那筆的，改指到留下的那筆。 */
function remapVideoOwners(dropId: string, keepId: string): void {
  const owners = readPrefJson('videoOwners');
  if (!owners || typeof owners !== 'object') return;
  let changed = false;
  const next: Record<string, unknown> = {};
  for (const [video, list] of Object.entries(owners as Record<string, unknown>)) {
    if (Array.isArray(list) && list.includes(dropId)) {
      next[video] = [...new Set(list.map((id) => (id === dropId ? keepId : id)))];
      changed = true;
    } else {
      next[video] = list;
    }
  }
  if (!changed) return;
  writePrefJson('videoOwners', next);
  notifyPref('videoOwners');
}

/** 把一對重複紀錄合成留下的那筆、刪掉另一筆（本機修改，會跟著同步）。兩筆有一筆已經不在時回傳 false。 */
function mergePair(keepId: string, dropId: string, choice: DuplicateChoice): boolean {
  // 編輯器還沒存的修改先寫回紀錄，合併才看得到。
  annotation.flush();
  const keep = records.get(keepId);
  const drop = records.get(dropId);
  if (!keep || !drop) return false;
  const next = mergeDuplicate($state.snapshot(keep) as ChartRecord, $state.snapshot(drop) as ChartRecord, choice);
  const active = records.activeId;
  records.replace(next);
  remapVideoOwners(dropId, keepId);
  records.remove(dropId);
  if (active === dropId) records.activeId = keepId;
  else if (active === keepId) annotation.syncFromRecord(next);
  if ((active === dropId || active === keepId) && session.result?.source !== next.source) void session.load(next.source);
  return true;
}

function noteCount(record: ChartRecord): number {
  return Object.keys(record.annotation?.notes ?? {}).length;
}

/**
 * 使用者決定一對重複紀錄怎麼處理（設定頁的詢問）：合併、只留其中一筆的內容，或 'both' 兩筆都留。
 * 不論怎麼選，留下的都是建立時間較早那筆的 id。
 */
export function resolveDuplicate(key: string, choice: DuplicateChoice | 'both'): boolean {
  const [a, b] = key.split('|');
  const first = records.get(a);
  const second = records.get(b);
  syncQuestions.duplicates = syncQuestions.duplicates.filter((question) => question.key !== key);
  if (!first || !second) return false;
  if (choice === 'both') {
    records.markDistinct(pairKey(a, b));
    return true;
  }
  const [keep, drop] = survivor(first, second);
  return mergePair(keep.id, drop.id, choice);
}

export function createLocalSide(state: SyncState): LocalSide {
  /** 紀錄是哪一台建的：副本裡 createdAt 那一欄的時間戳是誰蓋的；還沒蓋過的是這台的。 */
  const origin = (id: string): string =>
    (state.copies.get(recordObject(id))?.createdAt as Entry | undefined)?.t[2] ?? state.device;

  const question = (pair: DuplicatePair): DuplicateQuestion => ({
    key: pair.key,
    reason: pair.reason ?? 'both-annotated',
    conflicts: pair.conflicts,
    records: [pair.keep, pair.drop].map((record) => ({
      id: record.id,
      title: recordTitle(record),
      here: origin(record.id) === state.device,
      notes: noteCount(record),
      markers: record.markers?.length ?? 0,
      createdAt: record.createdAt,
      updatedAt: record.annotation?.updatedAt ?? 0,
    })),
  });

  /** 停掉之後（例如正在清除所有資料）不再寫回本機：進行中的那一輪可能還在下載。 */
  let closed = false;

  return {
    close() {
      closed = true;
    },

    async objects(): Promise<SyncObject[]> {
      await loaded();
      assertLoaded();
      return [...records.items.map((record) => recordObject(record.id)), SETTINGS_OBJECT, ORGANIZE_OBJECT, PREFS_OBJECT];
    },

    async read(object) {
      assertLoaded();
      const id = recordIdOf(object);
      if (id !== null) {
        const record = records.get(id);
        return record ? recordFields($state.snapshot(record) as ChartRecord) : null;
      }
      // 設定讀「上次存檔的」：還沒存的修改存檔時會再發一次通知。
      if (object === SETTINGS_OBJECT) return settingsFields(shape(savedSettings()!));
      if (object === ORGANIZE_OBJECT) return organizeFields(organizeNow());
      if (object === PREFS_OBJECT) return prefFields(SYNCED_PREFS, readStorage);
      return null;
    },

    compare(object, local, remote) {
      // 設定：這台從沒改過（全是預設值）就直接用雲端的。
      if (object === SETTINGS_OBJECT) return settingsCustomized() ? differing(Object.keys(local), local, remote) : [];
      if (object === PREFS_OBJECT) return differing(ASKED_PREFS, local, remote);
      return [];
    },

    async source(sourceHash) {
      return records.findByHash(sourceHash)?.source ?? null;
    },

    async apply(object, fields, fetchChart) {
      assertLoaded();
      if (closed) return false;
      const id = recordIdOf(object);
      if (id !== null) return applyRecord(id, fields, fetchChart, () => closed);
      if (object === SETTINGS_OBJECT) {
        // 還沒存的本機修改（存檔延遲中）疊在同步來的值上，存檔時照常上傳。
        const saved = settingsFields(shape(savedSettings()!));
        const mine = settingsFields(shape(storedSettings()));
        const next = applySettingsValues(shape(storedSettings()), rebaseValues(saved, mine, liveValues(fields)));
        applySyncedSettings(next as unknown as StoredSettings, !jsonEqual(saved, mine));
        return true;
      }
      if (object === ORGANIZE_OBJECT) {
        const next = applyOrganizeFields(organizeNow(), fields);
        records.applySyncedOrganize(next.folders, next.tags, next.distinct ?? []);
        return true;
      }
      if (object === PREFS_OBJECT) {
        // 有一個寫不進去就整個當成還沒套回，下一輪再試（已經寫進去的下次一樣就跳過）。
        let ok = true;
        for (const [key, value] of Object.entries(applyPrefFields(SYNCED_PREFS, fields, readStorage))) {
          ok = applySyncedPref(key, value) && ok;
        }
        return ok;
      }
      return true;
    },

    async tidy() {
      if (!records.loaded || closed) return;
      for (const { keep, drop } of duplicateFolders(records.folders)) records.mergeFolder(drop.id, keep.id);
      // 編輯器還沒存的修改先寫回紀錄，判斷誰做過事時才看得到。
      annotation.flush();
      const asks = settleDuplicates(
        () =>
          findDuplicates(records.items, {
            crossDevice: (a, b) => origin(a.id) !== origin(b.id),
            distinct: new Set(records.distinct),
          }),
        (pair) => mergePair(pair.keep.id, pair.drop.id, { kind: 'merge', prefer: pair.prefer }),
      );
      syncQuestions.duplicates = asks.map(question);
    },
  };
}
