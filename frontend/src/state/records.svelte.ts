import { isHumanLabeled, type AnnotationDraft } from '../lib/annotation';
import {
  STORE_EVALUATIONS,
  STORE_RECORDS,
  STORE_SETTINGS,
  dbDelete,
  dbDeleteAnalysesBySource,
  dbDeleteByIndex,
  dbGet,
  dbGetAll,
  dbPut,
  hashText,
} from '../lib/db';
import { withoutChangeNotes } from '../lib/sync/changes';

/** 從 Majdata 匯入時記下的來源；id 是 Majdata 每次上傳唯一的 song id。 */
export interface MajdataOrigin {
  id: string;
  title: string;
  artist: string;
  designer: string;
  uploader: string;
  levels: (string | null)[];
}

/** simai Wiki 的難度 key，依顯示順序排列；索引與 &inote_1… 對齊（DX 沒有 easy）。 */
export const WIKI_DIFFICULTIES = [
  { key: 'easy', label: 'EASY' },
  { key: 'basic', label: 'BASIC' },
  { key: 'advanced', label: 'ADVANCED' },
  { key: 'expert', label: 'EXPERT' },
  { key: 'master', label: 'MASTER' },
  { key: 'reMaster', label: 'Re:MASTER' },
] as const;

export type WikiDifficultyKey = (typeof WIKI_DIFFICULTIES)[number]['key'];

export const WIKI_TYPE_LABEL: Record<'standard' | 'deluxe', string> = {
  standard: 'Standard',
  deluxe: 'DX',
};

/** 從 simai Wiki 匯入時記下的來源；同 pageId＋chartType＋difficulty 視為同一張。 */
export interface WikiOrigin {
  pageId: number;
  chartType: 'standard' | 'deluxe';
  difficulty: WikiDifficultyKey;
  title: string;
  level: string | null;
  pageUrl: string;
}

/** 從 adxdls 匯入時記下的來源；同 slug＋difficulty 視為同一張（slug 已區分 Standard／DX）。 */
export interface AdxOrigin {
  slug: string;
  chartType: 'standard' | 'deluxe';
  difficulty: WikiDifficultyKey;
  title: string;
  artist: string;
  /** 定數字串（`12.8` 等）。 */
  level: string | null;
  designer: string | null;
  pageUrl: string;
}

export function wikiDifficultyLabel(key: string): string {
  return WIKI_DIFFICULTIES.find((item) => item.key === key)?.label ?? key;
}

export interface ChartRecord {
  id: string;
  /** 新增時間（epoch 毫秒），顯示為副標。 */
  createdAt: number;
  source: string;
  /** 使用者自訂名稱；空白時以譜面開頭（&title 或第一行）當標題。 */
  name?: string;
  /** 原文 SHA-256，用來判斷兩筆是否為同一份譜面、清除分析快取。 */
  sourceHash?: string;
  majdata?: MajdataOrigin;
  /** 舊紀錄沒有這個欄位。 */
  wiki?: WikiOrigin;
  adx?: AdxOrigin;
  /** 使用者在時間軸上加的標籤，依時間排序。 */
  markers?: TimelineMarker[];
  /** 真人手順標註草稿（lib/annotation.ts）；舊紀錄沒有。 */
  annotation?: AnnotationDraft;
  /** 所在資料夾 id；沒有表示「未分類」。一筆只放一個資料夾。 */
  folder?: string;
  /** 標籤名稱（顏色在 Records.tags），依加入順序。 */
  tags?: string[];
  /** 標記指示檔的曲目才有（見 GuestRecords）：只能標這些步驟，一段一組。 */
  sections?: string[][];
  // 最後開啟時間不放在紀錄裡（2026-12-09 起），見 Records.opened。
}

/** 譜面紀錄的資料夾，只有一層。 */
export interface RecordFolder {
  id: string;
  name: string;
  createdAt: number;
}

/** 標籤；紀錄以名稱引用，重新命名時一併改掉。 */
export interface RecordTag {
  name: string;
  color: string;
}

/** 標籤色盤：在深色底上清楚，避開左右手的粉紅與藍色。 */
export const TAG_COLORS = ['#f0b429', '#5fc98a', '#a78bfa', '#f08a4b', '#3fc1b0', '#c9d36a', '#8ea3ff', '#e87c9a', '#b0a58f'];

export function nextTagColor(used: string[]): string {
  return TAG_COLORS.find((color) => !used.includes(color)) ?? TAG_COLORS[used.length % TAG_COLORS.length];
}

export function isTagColor(value: unknown): value is string {
  return typeof value === 'string' && /^#[0-9a-f]{6}$/i.test(value);
}

/** 資料夾與標籤清單存在 settings store 的這個鍵。 */
const ORGANIZE_KEY = 'records.organize';

/**
 * 各紀錄最後開啟的時間（紀錄 id → epoch 毫秒）存在 settings store 的這個鍵，只存在本機、不跨裝置同步。
 * 2026-12-09 以前是紀錄本身的 openedAt 欄位：每點開一次就整筆重寫，雲端同步時會變成每點一次就上傳一次
 * （docs/CLOUD_SYNC.md）。讀到舊紀錄時搬過來並從紀錄拿掉。
 */
const OPENED_KEY = 'records.opened';

function cleanOpened(value: unknown): Record<string, number> {
  const out: Record<string, number> = {};
  if (typeof value !== 'object' || value === null) return out;
  for (const [id, time] of Object.entries(value as Record<string, unknown>)) {
    if (typeof time === 'number' && Number.isFinite(time)) out[id] = time;
  }
  return out;
}

interface StoredOrganize {
  folders: RecordFolder[];
  tags: RecordTag[];
  /** 重複但使用者選了「兩筆都留」的紀錄（lib/sync/duplicates.ts 的 pairKey），跟著雲端同步。 */
  distinct?: string[];
}

/** 資料夾與標籤名稱：連續空白併成一個、去頭尾，最多 40 字。 */
export function cleanName(value: string): string {
  return value.replace(/\s+/g, ' ').trim().slice(0, 40);
}

function cleanFolders(value: unknown): RecordFolder[] {
  if (!Array.isArray(value)) return [];
  const seen = new Set<string>();
  const out: RecordFolder[] = [];
  for (const item of value) {
    if (typeof item !== 'object' || item === null) continue;
    const { id, name, createdAt } = item as Partial<RecordFolder>;
    if (typeof id !== 'string' || typeof name !== 'string' || !cleanName(name) || seen.has(id)) continue;
    seen.add(id);
    out.push({ id, name: cleanName(name), createdAt: Number.isFinite(createdAt) ? (createdAt as number) : 0 });
  }
  return out;
}

function cleanTagList(value: unknown): RecordTag[] {
  if (!Array.isArray(value)) return [];
  const seen = new Set<string>();
  const out: RecordTag[] = [];
  for (const item of value) {
    if (typeof item !== 'object' || item === null) continue;
    const { name, color } = item as Partial<RecordTag>;
    const clean = typeof name === 'string' ? cleanName(name) : '';
    if (!clean || seen.has(clean)) continue;
    seen.add(clean);
    out.push({ name: clean, color: isTagColor(color) ? color : TAG_COLORS[0] });
  }
  return out;
}

/** 真人已確認的標註數（主線）；排序「標註進度」用。 */
export function recordLabeled(record: ChartRecord): number {
  const notes = record.annotation?.notes;
  return notes ? Object.values(notes).filter(isHumanLabeled).length : 0;
}

/** 排序用的難度：最高一個難度的數值，「+」加 0.5；沒有難度為 -1。 */
export function recordTopLevel(record: ChartRecord): number {
  let top = -1;
  for (const level of recordLevels(record)) {
    if (!level) continue;
    const value = Number.parseFloat(level);
    if (Number.isFinite(value)) top = Math.max(top, value + (level.includes('+') ? 0.5 : 0));
  }
  return top;
}

export interface TimelineMarker {
  id: string;
  /** 譜面時間（秒）。 */
  time: number;
  label: string;
}

/** 讀回資料庫時過濾掉格式不對的標籤。 */
export function cleanMarkers(value: unknown): TimelineMarker[] {
  if (!Array.isArray(value)) return [];
  return value
    .filter(
      (item): item is TimelineMarker =>
        typeof item === 'object' &&
        item !== null &&
        typeof (item as TimelineMarker).id === 'string' &&
        typeof (item as TimelineMarker).label === 'string' &&
        Number.isFinite((item as TimelineMarker).time),
    )
    .sort((a, b) => a.time - b.time);
}

const LEGACY_STORAGE_KEY = 'maimotion.records.v1';

function isRecord(value: unknown): value is ChartRecord {
  if (typeof value !== 'object' || value === null) return false;
  const item = value as Record<string, unknown>;
  return (
    typeof item.id === 'string' &&
    typeof item.createdAt === 'number' &&
    typeof item.source === 'string' &&
    (item.name === undefined || typeof item.name === 'string')
  );
}

function loadLegacy(): ChartRecord[] {
  try {
    const raw = localStorage.getItem(LEGACY_STORAGE_KEY);
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    return Array.isArray(parsed) ? parsed.filter(isRecord) : [];
  } catch {
    return [];
  }
}

function pad(value: number): string {
  return String(value).padStart(2, '0');
}

/** 讀 maidata.txt 的 `&key=value`（取第一個）。 */
export function maidataField(source: string, key: string): string {
  const escaped = key.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  return new RegExp(`^&${escaped}=(.*)$`, 'm').exec(source)?.[1]?.trim() ?? '';
}

/** 譜面開頭：maidata.txt 取 &title，否則取第一個非空白行。 */
export function sourceHeading(source: string): string {
  const title = maidataField(source, 'title');
  if (title) return title;
  const line = source.split('\n').find((item) => item.trim().length > 0);
  return line?.trim() ?? '（空白）';
}

/** 譜面網站（Wiki／adxdls）匯入的一筆只有一個難度，標題改用來源資訊，並註明種類與難度區分同曲的多筆。 */
export function wikiHeading(wiki: Pick<WikiOrigin, 'title' | 'chartType' | 'difficulty'>): string {
  return `${wiki.title}（${WIKI_TYPE_LABEL[wiki.chartType] ?? wiki.chartType} ${wikiDifficultyLabel(wiki.difficulty)}）`;
}

/** 主標：自訂名稱，沒有就用 Wiki／adxdls 來源或譜面開頭。 */
export function recordTitle(record: ChartRecord): string {
  const name = record.name?.trim();
  if (name) return name;
  const origin = record.wiki ?? record.adx;
  return origin ? wikiHeading(origin) : sourceHeading(record.source);
}

/** 副標：新增時間。 */
export function recordDate(record: ChartRecord): string {
  const date = new Date(record.createdAt);
  return (
    `${date.getFullYear()}/${pad(date.getMonth() + 1)}/${pad(date.getDate())} ` +
    `${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`
  );
}

/** 依 &inote_1… 排列的難度；Majdata 匯入以來源資料為準，否則讀 &lv_N。 */
export function recordLevels(record: ChartRecord): (string | null)[] {
  if (record.majdata) return record.majdata.levels;
  if (record.wiki) {
    const { difficulty, level } = record.wiki;
    return WIKI_DIFFICULTIES.map((item) => (item.key === difficulty ? level?.trim() || '?' : null));
  }
  return Array.from({ length: 7 }, (_, index) => {
    const hasChart = new RegExp(`^&inote_${index + 1}=`, 'm').test(record.source);
    const level = maidataField(record.source, `lv_${index + 1}`);
    return hasChart || level ? level || '?' : null;
  });
}

/** 本機搜尋用的文字欄位。 */
export function recordSearchText(record: ChartRecord): string {
  return [
    record.name ?? '',
    maidataField(record.source, 'title'),
    maidataField(record.source, 'artist'),
    maidataField(record.source, 'des'),
    record.majdata?.title ?? '',
    record.majdata?.artist ?? '',
    record.majdata?.designer ?? '',
    record.majdata?.uploader ?? '',
    record.wiki ? wikiHeading(record.wiki) : '',
    record.adx ? wikiHeading(record.adx) : '',
    record.adx?.artist ?? '',
    record.adx?.designer ?? '',
    record.name || maidataField(record.source, 'title') || record.wiki ? '' : sourceHeading(record.source),
  ]
    .join('\n')
    .toLowerCase();
}

/**
 * 開得起來、但不在譜面紀錄清單裡的紀錄：標記指示檔的曲目（state/labelTask.svelte.ts）。
 * 標注、時間軸標籤與影片同步照常使用，存到自己的地方，不會出現在清單、也不會跟著雲端同步。
 */
export interface GuestRecords {
  get(id: string): ChartRecord | null;
  save(id: string, changes: Pick<ChartRecord, 'annotation' | 'markers'>): void;
}

export interface AddOptions {
  name?: string;
  majdata?: MajdataOrigin;
  wiki?: WikiOrigin;
  adx?: AdxOrigin;
  /** 預設新增後就切過去；批量匯入時不切換目前的譜面。 */
  activate?: boolean;
}

/**
 * 譜面紀錄：存在 IndexedDB（lib/db.ts）。舊版 localStorage 的紀錄第一次啟動時搬過去。
 * 資料庫不可用時只保留在記憶體，本次執行期間仍可使用。
 */
export class Records {
  /** 新的在前。 */
  items = $state<ChartRecord[]>([]);
  folders = $state<RecordFolder[]>([]);
  tags = $state<RecordTag[]>([]);
  /** 重複但要兩筆都留的紀錄（見 StoredOrganize.distinct） */
  distinct = $state<string[]>([]);
  #activeId = $state<string | null>(null);
  /** 各紀錄最後開啟的時間（排序「最近開啟」用），只存在本機；見 OPENED_KEY。 */
  opened = $state<Record<string, number>>({});

  /** 不在清單裡的紀錄；由 labelTask 接上來。 */
  guest: GuestRecords | null = null;

  /** 目前開啟的紀錄；切換時記下開啟時間。 */
  get activeId(): string | null {
    return this.#activeId;
  }

  set activeId(id: string | null) {
    this.#activeId = id;
    if (id && !this.guest?.get(id)) {
      this.opened[id] = Date.now();
      this.#saveOpened();
    }
  }
  /** 資料庫讀取完成前清單是空的，畫面用來區分「載入中」與「沒有紀錄」。 */
  loaded = $state(false);
  /** 紀錄是從資料庫讀出來的（讀不到資料庫時是 false：清單是空的，但不代表紀錄都刪了，雲端同步要停下來）。 */
  storageOk = false;

  constructor() {
    void this.#load();
  }

  async #load(): Promise<void> {
    const organize = await dbGet<StoredOrganize>(STORE_SETTINGS, ORGANIZE_KEY);
    // 讀取期間新建的資料夾與標籤保留在後面。
    this.folders = cleanFolders([...(organize?.folders ?? []), ...this.folders]);
    this.tags = cleanTagList([...(organize?.tags ?? []), ...this.tags]);
    this.distinct = [
      ...new Set([...(Array.isArray(organize?.distinct) ? organize.distinct : []), ...this.distinct]),
    ].filter((key): key is string => typeof key === 'string');
    const stored = await dbGetAll<unknown>(STORE_RECORDS);
    let items = (stored ?? []).filter(isRecord);
    const legacy = loadLegacy();
    if (legacy.length > 0) {
      const known = new Set(items.map((item) => item.id));
      const moved = legacy.filter((item) => !known.has(item.id));
      let ok = stored !== null;
      for (const record of moved) {
        record.sourceHash = await hashText(record.source);
        if (stored !== null) ok = (await dbPut(STORE_RECORDS, $state.snapshot(record))) && ok;
      }
      items = [...items, ...moved];
      if (ok) {
        try {
          localStorage.removeItem(LEGACY_STORAGE_KEY);
        } catch {
          // 下次啟動會再比對一次 id，不會重複搬移。
        }
      }
    }
    await this.#loadOpened(items);
    // 補齊舊紀錄缺少的原文雜湊。
    for (const record of items) {
      if (record.sourceHash) continue;
      record.sourceHash = await hashText(record.source);
      void dbPut(STORE_RECORDS, record);
    }
    // 資料夾已不存在的改回未分類；標籤只留字串，缺顏色的補上。
    const folderIds = new Set(this.folders.map((folder) => folder.id));
    for (const record of items) {
      if (record.folder !== undefined && !folderIds.has(record.folder)) delete record.folder;
      if (record.tags !== undefined) {
        record.tags = Array.isArray(record.tags)
          ? [...new Set(record.tags.filter((tag) => typeof tag === 'string').map(cleanName).filter(Boolean))]
          : [];
        if (record.tags.length === 0) delete record.tags;
        for (const name of record.tags ?? []) this.#ensureTag(name);
      }
    }
    items.sort((a, b) => b.createdAt - a.createdAt);
    // 讀取期間新增的紀錄保留在最前面。
    const added = this.items.filter((item) => !items.some((other) => other.id === item.id));
    this.items = [...added, ...items];
    this.storageOk = stored !== null;
    this.loaded = true;
  }

  /**
   * 讀回開啟時間；舊紀錄的 openedAt 先存進 OPENED_KEY，再從紀錄拿掉（順序不能反，中途中斷才不會弄丟）。
   * 已經沒有對應紀錄的時間丟掉；讀取期間開啟過的以記憶體裡較新的為準。
   */
  async #loadOpened(items: ChartRecord[]): Promise<void> {
    const loaded = cleanOpened(await dbGet<unknown>(STORE_SETTINGS, OPENED_KEY));
    const legacy = items.filter((record) => 'openedAt' in record);
    for (const record of legacy) {
      const time = (record as { openedAt?: unknown }).openedAt;
      if (typeof time === 'number' && Number.isFinite(time) && time > (loaded[record.id] ?? 0)) {
        loaded[record.id] = time;
      }
    }
    const known = new Set([...items.map((item) => item.id), ...this.items.map((item) => item.id)]);
    const next: Record<string, number> = {};
    for (const [id, time] of Object.entries(loaded)) if (known.has(id)) next[id] = time;
    this.opened = { ...next, ...this.opened };
    if (legacy.length === 0) {
      if (Object.keys(next).length !== Object.keys(loaded).length) this.#saveOpened();
      return;
    }
    if (!(await dbPut(STORE_SETTINGS, $state.snapshot(this.opened), OPENED_KEY))) return;
    for (const record of legacy) {
      delete (record as { openedAt?: unknown }).openedAt;
      void dbPut(STORE_RECORDS, record);
    }
  }

  #saveOpened(): void {
    void dbPut(STORE_SETTINGS, $state.snapshot(this.opened), OPENED_KEY);
  }

  get(id: string | null): ChartRecord | null {
    if (!id) return null;
    return this.items.find((item) => item.id === id) ?? this.guest?.get(id) ?? null;
  }

  get active(): ChartRecord | null {
    return this.get(this.activeId);
  }

  findByMajdataId(songId: string): ChartRecord | null {
    return this.items.find((item) => item.majdata?.id === songId) ?? null;
  }

  findByWiki(pageId: number, chartType: string, difficulty: string): ChartRecord | null {
    return (
      this.items.find(
        (item) =>
          item.wiki?.pageId === pageId &&
          item.wiki.chartType === chartType &&
          item.wiki.difficulty === difficulty,
      ) ?? null
    );
  }

  findByAdx(slug: string, difficulty: string): ChartRecord | null {
    return this.items.find((item) => item.adx?.slug === slug && item.adx.difficulty === difficulty) ?? null;
  }

  findByHash(sourceHash: string): ChartRecord | null {
    return this.items.find((item) => item.sourceHash === sourceHash) ?? null;
  }

  async add(source: string, options: AddOptions = {}): Promise<ChartRecord> {
    const name = options.name?.trim();
    const record: ChartRecord = {
      id: `rec-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 7)}`,
      createdAt: Date.now(),
      source,
      sourceHash: await hashText(source),
      ...(name ? { name } : {}),
      ...(options.majdata ? { majdata: options.majdata } : {}),
      ...(options.wiki ? { wiki: options.wiki } : {}),
      ...(options.adx ? { adx: options.adx } : {}),
    };
    this.items = [record, ...this.items];
    if (options.activate !== false) this.activeId = record.id;
    void dbPut(STORE_RECORDS, $state.snapshot(record));
    return record;
  }

  /** 既有紀錄補上 Majdata 來源（原文完全相同的舊匯入），下次搜尋可直接辨識。 */
  attachMajdata(id: string, majdata: MajdataOrigin): void {
    const index = this.items.findIndex((item) => item.id === id);
    if (index < 0) return;
    const next = { ...this.items[index], majdata };
    this.items[index] = next;
    void dbPut(STORE_RECORDS, $state.snapshot(next));
  }

  /** 既有紀錄補上 Wiki 來源（原文完全相同的舊紀錄）。已有 Wiki 來源的不覆蓋。 */
  attachWiki(id: string, wiki: WikiOrigin): void {
    const index = this.items.findIndex((item) => item.id === id);
    if (index < 0 || this.items[index].wiki) return;
    const next = { ...this.items[index], wiki };
    this.items[index] = next;
    void dbPut(STORE_RECORDS, $state.snapshot(next));
  }

  /** 既有紀錄補上 adxdls 來源（原文完全相同的舊紀錄）。已有 adxdls 來源的不覆蓋。 */
  attachAdx(id: string, adx: AdxOrigin): void {
    const index = this.items.findIndex((item) => item.id === id);
    if (index < 0 || this.items[index].adx) return;
    const next = { ...this.items[index], adx };
    this.items[index] = next;
    void dbPut(STORE_RECORDS, $state.snapshot(next));
  }

  /**
   * 編輯既有紀錄的名稱與原文。來源資訊（Majdata／Wiki／adxdls）保留；
   * 原文改變時換掉雜湊，舊原文若沒有其他紀錄使用，一併清掉它的分析快取。
   */
  async update(id: string, changes: { name: string; source: string }): Promise<ChartRecord | null> {
    const index = this.items.findIndex((item) => item.id === id);
    if (index < 0) return null;
    const current = this.items[index];
    const name = changes.name.trim();
    const next: ChartRecord = { ...current, source: changes.source };
    if (name) next.name = name;
    else delete next.name;
    const oldHash = current.sourceHash;
    if (changes.source !== current.source) next.sourceHash = await hashText(changes.source);
    // 雜湊計算期間紀錄可能被刪掉。
    const latest = this.items.findIndex((item) => item.id === id);
    if (latest < 0) return null;
    this.items[latest] = next;
    void dbPut(STORE_RECORDS, $state.snapshot(next));
    if (oldHash && oldHash !== next.sourceHash && !this.items.some((item) => item.sourceHash === oldHash)) {
      void dbDeleteAnalysesBySource(oldHash);
    }
    return next;
  }

  /** 清除使用者資料後呼叫：只清記憶體，資料庫由呼叫端清空。 */
  reset(): void {
    this.items = [];
    this.folders = [];
    this.tags = [];
    this.distinct = [];
    this.opened = {};
    this.#activeId = null;
  }

  /** 改一筆紀錄的部分欄位並寫回資料庫；值為 undefined 的欄位會被移除。 */
  #patch(id: string, changes: Partial<ChartRecord>): void {
    const index = this.items.findIndex((item) => item.id === id);
    if (index < 0) return;
    const next: ChartRecord = { ...this.items[index], ...changes };
    for (const key of Object.keys(changes) as (keyof ChartRecord)[]) {
      if (changes[key] === undefined) delete next[key];
    }
    this.items[index] = next;
    void dbPut(STORE_RECORDS, $state.snapshot(next));
  }

  #saveOrganize(): void {
    void dbPut(
      STORE_SETTINGS,
      $state.snapshot({ folders: this.folders, tags: this.tags, distinct: this.distinct }),
      ORGANIZE_KEY,
    );
  }

  // ---- 資料夾 ----

  folderById(id: string | undefined): RecordFolder | null {
    return id ? (this.folders.find((folder) => folder.id === id) ?? null) : null;
  }

  folderByName(name: string): RecordFolder | null {
    const clean = cleanName(name);
    return this.folders.find((folder) => folder.name === clean) ?? null;
  }

  /** 建立資料夾；同名的已存在就回傳它。名稱空白回傳 null。 */
  createFolder(name: string): RecordFolder | null {
    const clean = cleanName(name);
    if (!clean) return null;
    const existing = this.folderByName(clean);
    if (existing) return existing;
    const folder: RecordFolder = {
      id: `fld-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 7)}`,
      name: clean,
      createdAt: Date.now(),
    };
    this.folders = [...this.folders, folder];
    this.#saveOrganize();
    return folder;
  }

  /** 重新命名；名稱空白或與其他資料夾同名時不改，回傳 false。 */
  renameFolder(id: string, name: string): boolean {
    const clean = cleanName(name);
    const other = this.folderByName(clean);
    if (!clean || (other && other.id !== id)) return false;
    this.folders = this.folders.map((folder) => (folder.id === id ? { ...folder, name: clean } : folder));
    this.#saveOrganize();
    return true;
  }

  /** 刪除資料夾；裡面的紀錄改回「未分類」，紀錄本身不刪。回傳被移出的紀錄 id（復原用）。 */
  deleteFolder(id: string): string[] {
    const moved = this.items.filter((item) => item.folder === id).map((item) => item.id);
    this.folders = this.folders.filter((folder) => folder.id !== id);
    for (const record of moved) this.#patch(record, { folder: undefined });
    this.#saveOrganize();
    return moved;
  }

  /** 把資料夾放回去（刪除後復原）。 */
  restoreFolder(folder: RecordFolder, ids: string[]): void {
    if (!this.folderById(folder.id)) {
      this.folders = [...this.folders, folder].sort((a, b) => a.createdAt - b.createdAt);
      this.#saveOrganize();
    }
    this.moveTo(ids, folder.id);
  }

  /** 把紀錄移到資料夾；null 表示「未分類」。 */
  moveTo(ids: string[], folderId: string | null): void {
    for (const id of ids) this.#patch(id, { folder: folderId ?? undefined });
  }

  // ---- 標籤 ----

  tagColor(name: string): string {
    return this.tags.find((tag) => tag.name === name)?.color ?? TAG_COLORS[TAG_COLORS.length - 1];
  }

  /** 標籤不存在就建立（沒給顏色時自動配色）；回傳正規化後的名稱，空白回傳 null。 */
  #ensureTag(name: string, color?: string): string | null {
    const clean = cleanName(name);
    if (!clean) return null;
    if (!this.tags.some((tag) => tag.name === clean)) {
      const pick = isTagColor(color) ? color : nextTagColor(this.tags.map((tag) => tag.color));
      this.tags = [...this.tags, { name: clean, color: pick }];
      this.#saveOrganize();
    }
    return clean;
  }

  createTag(name: string, color?: string): string | null {
    return this.#ensureTag(name, color);
  }

  setTagColor(name: string, color: string): void {
    if (!isTagColor(color)) return;
    this.tags = this.tags.map((tag) => (tag.name === name ? { ...tag, color } : tag));
    this.#saveOrganize();
  }

  /** 重新命名；新名稱已是另一個標籤時兩者合併。名稱空白回傳 false。 */
  renameTag(from: string, to: string): boolean {
    const clean = cleanName(to);
    if (!clean) return false;
    if (clean === from) return true;
    const merging = this.tags.some((tag) => tag.name === clean);
    this.tags = merging
      ? this.tags.filter((tag) => tag.name !== from)
      : this.tags.map((tag) => (tag.name === from ? { ...tag, name: clean } : tag));
    for (const record of this.items.filter((item) => item.tags?.includes(from))) {
      this.#patch(record.id, { tags: [...new Set(record.tags!.map((tag) => (tag === from ? clean : tag)))] });
    }
    this.#saveOrganize();
    return true;
  }

  /** 刪除標籤並從所有紀錄拿掉；回傳原本帶這個標籤的紀錄 id（復原用）。 */
  deleteTag(name: string): string[] {
    const tagged = this.items.filter((item) => item.tags?.includes(name)).map((item) => item.id);
    this.tags = this.tags.filter((tag) => tag.name !== name);
    for (const id of tagged) {
      const tags = this.get(id)!.tags!.filter((tag) => tag !== name);
      this.#patch(id, { tags: tags.length > 0 ? tags : undefined });
    }
    this.#saveOrganize();
    return tagged;
  }

  /** 替這些紀錄加上（on）或拿掉標籤；加上時標籤不存在就建立。 */
  setTag(ids: string[], name: string, on: boolean, color?: string): void {
    const clean = on ? this.#ensureTag(name, color) : cleanName(name);
    if (!clean) return;
    for (const id of ids) {
      const current = this.get(id)?.tags ?? [];
      if (current.includes(clean) === on) continue;
      const tags = on ? [...current, clean] : current.filter((tag) => tag !== clean);
      this.#patch(id, { tags: tags.length > 0 ? tags : undefined });
    }
  }

  /** 併入時間軸標籤：同一時間（1 毫秒內）同名的不重複加入。回傳新增數量。 */
  addMarkers(id: string, markers: { time: number; label: string }[]): number {
    const current = cleanMarkers(this.get(id)?.markers);
    const added = markers.filter(
      (marker) => !current.some((item) => Math.abs(item.time - marker.time) < 0.001 && item.label === marker.label),
    );
    if (added.length === 0) return 0;
    const stamp = Date.now().toString(36);
    this.setMarkers(id, [
      ...current,
      ...added.map((marker, index) => ({
        id: `mk-${stamp}-${index}-${Math.random().toString(36).slice(2, 6)}`,
        time: marker.time,
        label: marker.label,
      })),
    ]);
    return added.length;
  }

  /** 一次刪除多筆；回傳被刪掉的紀錄，交給 restore() 復原。 */
  removeMany(ids: string[]): ChartRecord[] {
    const removed = this.items
      .filter((item) => ids.includes(item.id))
      .map((item) => $state.snapshot(item) as ChartRecord);
    for (const record of removed) this.remove(record.id);
    return removed;
  }

  /** 復原刪除的紀錄；分析快取已經清掉，重新開啟時會再分析一次。 */
  restore(removed: ChartRecord[]): void {
    const known = new Set(this.items.map((item) => item.id));
    const folderIds = new Set(this.folders.map((folder) => folder.id));
    const back = removed.filter((record) => !known.has(record.id));
    for (const record of back) {
      if (record.folder && !folderIds.has(record.folder)) delete record.folder;
      for (const name of record.tags ?? []) this.#ensureTag(name);
      void dbPut(STORE_RECORDS, record);
    }
    this.items = [...this.items, ...back].sort((a, b) => b.createdAt - a.createdAt);
  }

  /** 取代某筆紀錄的真人手順標註並寫回資料庫。 */
  setAnnotation(id: string, annotation: AnnotationDraft): void {
    const index = this.items.findIndex((item) => item.id === id);
    if (index < 0) {
      this.guest?.save(id, { annotation });
      return;
    }
    const next = { ...this.items[index], annotation };
    this.items[index] = next;
    void dbPut(STORE_RECORDS, $state.snapshot(next));
  }

  /** 取代某筆紀錄的時間軸標籤並寫回資料庫。 */
  setMarkers(id: string, markers: TimelineMarker[]): void {
    const index = this.items.findIndex((item) => item.id === id);
    const sorted = [...markers].sort((a, b) => a.time - b.time);
    if (index < 0) {
      this.guest?.save(id, { markers: sorted });
      return;
    }
    const next = { ...this.items[index], markers: sorted };
    this.items[index] = next;
    void dbPut(STORE_RECORDS, $state.snapshot(next));
  }

  // ---- 雲端同步（lib/sync/local.svelte.ts）：套回別台的修改，寫入時不當成本機修改 ----

  /**
   * 套回同步來的紀錄（新增或取代）。原文已由呼叫端換好。
   * 回傳有沒有寫進資料庫：沒寫進去要當成還沒套回，否則下次啟動資料庫裡的舊版會被當成本機修改送回雲端。
   */
  applySynced(record: ChartRecord): Promise<boolean> {
    return withoutChangeNotes(() => this.replace(record));
  }

  /**
   * 整筆換掉（沒有就新增）並寫回資料庫；是本機修改，會跟著同步（合併重複紀錄用）。
   * 舊原文沒有其他紀錄使用時清掉它的分析快取。回傳有沒有寫進資料庫。
   */
  replace(record: ChartRecord): Promise<boolean> {
    const index = this.items.findIndex((item) => item.id === record.id);
    const oldHash = index >= 0 ? this.items[index].sourceHash : undefined;
    for (const name of record.tags ?? []) this.#ensureTag(name);
    if (index >= 0) this.items[index] = record;
    else this.items = [...this.items, record].sort((a, b) => b.createdAt - a.createdAt);
    const saved = dbPut(STORE_RECORDS, $state.snapshot(record));
    if (oldHash && oldHash !== record.sourceHash && !this.items.some((item) => item.sourceHash === oldHash)) {
      void dbDeleteAnalysesBySource(oldHash);
    }
    return saved;
  }

  /** 記下這一對重複紀錄兩筆都留，之後不再問。 */
  markDistinct(key: string): void {
    if (this.distinct.includes(key)) return;
    this.distinct = [...this.distinct, key].sort();
    this.#saveOrganize();
  }

  /** 把一個資料夾併進另一個（同名資料夾）：裡面的紀錄搬過去，再拿掉它。 */
  mergeFolder(dropId: string, keepId: string): void {
    this.moveTo(
      this.items.filter((item) => item.folder === dropId).map((item) => item.id),
      keepId,
    );
    this.folders = this.folders.filter((folder) => folder.id !== dropId);
    this.#saveOrganize();
  }

  /** 套回同步來的刪除。回傳資料庫有沒有刪成功（理由同 applySynced）。 */
  applySyncedRemoval(id: string): Promise<boolean> {
    return withoutChangeNotes(() => this.remove(id));
  }

  /** 套回同步來的資料夾、標籤與「兩筆都留」的紀錄。 */
  applySyncedOrganize(folders: RecordFolder[], tags: RecordTag[], distinct: string[]): void {
    withoutChangeNotes(() => {
      this.folders = folders;
      this.tags = tags;
      this.distinct = distinct;
      this.#saveOrganize();
    });
  }

  /** 刪掉一筆；回傳資料庫有沒有刪成功。 */
  remove(id: string): Promise<boolean> {
    const target = this.get(id);
    this.items = this.items.filter((item) => item.id !== id);
    if (this.activeId === id) this.activeId = null;
    const removed = dbDelete(STORE_RECORDS, id);
    // 比對暫存跟著紀錄（復原刪除時不會回來，和分析快取一樣重新比對即可）。
    void dbDeleteByIndex(STORE_EVALUATIONS, 'recordId', id);
    const hash = target?.sourceHash;
    if (hash && !this.items.some((item) => item.sourceHash === hash)) {
      void dbDeleteAnalysesBySource(hash);
    }
    return removed;
  }
}

export const records = new Records();
