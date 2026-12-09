/**
 * 重複的譜面紀錄與同名資料夾（docs/CLOUD_SYNC.md「重複的譜面」）。
 *
 * 兩台各自匯入同一首，同步後會變成兩筆。判斷看原文雜湊與來源（同一個 Majdata／simai Wiki／adxdls 譜面），
 * 不看名稱：同名的常是同一首歌的不同難度。只有一邊做過事（標註、時間軸標籤）就直接合併；
 * 兩邊都標過而且不一樣、或來源相同但原文不同，才要問使用者。
 *
 * 留下哪一筆固定是建立時間較早的（一樣時 id 較小的），兩台同時處理也會選同一筆，不會各自刪掉對方那筆。
 *
 * 純邏輯，執行時只 import 同資料夾的 format.ts（Node 直接跑 frontend/tests/sync-duplicates.test.ts）。
 */

import type { AnnotationBranch, AnnotationDraft } from '../annotation';
import type { ChartRecord, RecordFolder, TimelineMarker } from '../../state/records.svelte';
import { jsonEqual } from './format.ts';

/** 判斷同一首用的鍵：原文雜湊與各來源的譜面。 */
export function chartKeys(record: ChartRecord): string[] {
  const keys: string[] = [];
  if (record.sourceHash) keys.push(`hash:${record.sourceHash}`);
  if (record.majdata?.id) keys.push(`majdata:${record.majdata.id}`);
  if (record.wiki) keys.push(`wiki:${record.wiki.pageId}|${record.wiki.chartType}|${record.wiki.difficulty}`);
  if (record.adx) keys.push(`adx:${record.adx.slug}|${record.adx.difficulty}`);
  return keys;
}

/** 一對紀錄的鍵（id 排序後以 | 相接），「兩筆都留」記的就是它。 */
export function pairKey(a: string, b: string): string {
  return a < b ? `${a}|${b}` : `${b}|${a}`;
}

function before(a: { createdAt: number; id: string }, b: { createdAt: number; id: string }): boolean {
  return a.createdAt < b.createdAt || (a.createdAt === b.createdAt && a.id < b.id);
}

/** 合併時留下的一筆在前：建立時間較早的，一樣時 id 較小的。 */
export function survivor<T extends { createdAt: number; id: string }>(a: T, b: T): [keep: T, drop: T] {
  return before(a, b) ? [a, b] : [b, a];
}

function workOf(record: ChartRecord) {
  const draft = record.annotation;
  return {
    notes: draft?.notes ?? {},
    branches: draft?.branches ?? [],
    memo: draft?.memo.trim() ?? '',
    ranges: draft?.ranges ?? [],
    groups: draft?.groups ?? [],
    markers: record.markers ?? [],
  };
}

/** 使用者在這筆紀錄上做過的事：標註（音符、分支、備註、範圍、分組）或時間軸標籤。 */
export function hasWork(record: ChartRecord): boolean {
  const work = workOf(record);
  return (
    Object.keys(work.notes).length > 0 ||
    work.branches.length > 0 ||
    work.memo !== '' ||
    work.ranges.length > 0 ||
    work.groups.length > 0 ||
    work.markers.length > 0
  );
}

/** 兩邊都標了、但標的不一樣的音符數（主線）。 */
export function conflictingNotes(a: ChartRecord, b: ChartRecord): number {
  const left = a.annotation?.notes ?? {};
  const right = b.annotation?.notes ?? {};
  return Object.keys(left).filter((key) => key in right && !jsonEqual(left[key], right[key])).length;
}

export interface DuplicatePair {
  /** pairKey(keep.id, drop.id) */
  key: string;
  /** 合併後留下的一筆 */
  keep: ChartRecord;
  drop: ChartRecord;
  /** auto：直接合併；ask：要問使用者 */
  kind: 'auto' | 'ask';
  /** ask 的原因：both-annotated＝兩邊都標過而且不一樣；different-source＝來源相同但原文不同 */
  reason?: 'both-annotated' | 'different-source';
  /** auto 時內容以哪一筆為主（做過事的那筆） */
  prefer: 'keep' | 'drop';
  /** 兩邊都標了、但標的不一樣的音符數 */
  conflicts: number;
}

export interface FindOptions {
  /** 兩筆是不是不同裝置建立的；同一台自己建的兩筆是使用者自己的事，不動。 */
  crossDevice(a: ChartRecord, b: ChartRecord): boolean;
  /** 使用者選了「兩筆都留」的 pairKey */
  distinct: ReadonlySet<string>;
}

function classify(keep: ChartRecord, drop: ChartRecord): Omit<DuplicatePair, 'key' | 'keep' | 'drop'> {
  const keepWork = hasWork(keep);
  const dropWork = hasWork(drop);
  const conflicts = conflictingNotes(keep, drop);
  if (keep.sourceHash !== drop.sourceHash) {
    // 原文不同時標註對不上另一份原文，只能留一份；只有一邊做過事就留那一邊的。
    if (keepWork !== dropWork) return { kind: 'auto', prefer: keepWork ? 'keep' : 'drop', conflicts };
    return { kind: 'ask', reason: 'different-source', prefer: 'keep', conflicts };
  }
  if (keepWork && dropWork && !jsonEqual(workOf(keep), workOf(drop))) {
    return { kind: 'ask', reason: 'both-annotated', prefer: 'keep', conflicts };
  }
  return { kind: 'auto', prefer: dropWork && !keepWork ? 'drop' : 'keep', conflicts };
}

/**
 * 找出重複的紀錄。同一首（共用任一個 chartKeys）的紀錄成一組，組裡最早的那筆和其他每一筆各成一對；
 * 同一台建的、或使用者選過兩筆都留的不算。
 */
export function findDuplicates(records: readonly ChartRecord[], options: FindOptions): DuplicatePair[] {
  const parent = records.map((_, index) => index);
  const root = (index: number): number => {
    while (parent[index] !== index) index = parent[index] = parent[parent[index]];
    return index;
  };
  const owner = new Map<string, number>();
  records.forEach((record, index) => {
    for (const key of chartKeys(record)) {
      const other = owner.get(key);
      if (other === undefined) owner.set(key, index);
      else parent[root(index)] = root(other);
    }
  });
  const groups = new Map<number, ChartRecord[]>();
  records.forEach((record, index) => {
    const group = groups.get(root(index)) ?? [];
    group.push(record);
    groups.set(root(index), group);
  });
  const pairs: DuplicatePair[] = [];
  for (const group of groups.values()) {
    if (group.length < 2) continue;
    const keep = group.reduce((best, record) => (before(record, best) ? record : best));
    for (const drop of group) {
      if (drop === keep) continue;
      const key = pairKey(keep.id, drop.id);
      if (options.distinct.has(key) || !options.crossDevice(keep, drop)) continue;
      pairs.push({ key, keep, drop, ...classify(keep, drop) });
    }
  }
  return pairs;
}

/**
 * 能直接合併的重複紀錄全部併掉，回傳還要問使用者的。一次只併一對就重找：同一首有三筆以上時，
 * 前一次合併會改變留下那筆的內容（例如原本沒標過、併進來一份標註），後面幾對要照新的內容重新判斷，
 * 不然兩份標得不一樣的標註會被直接蓋掉、沒有問。
 * find：照目前的紀錄找重複；merge：併一對，那對有一筆已經不在時回傳 false（剩下的下次整理再處理）。
 */
export function settleDuplicates(find: () => DuplicatePair[], merge: (pair: DuplicatePair) => boolean): DuplicatePair[] {
  let pairs = find();
  for (let left = pairs.length; left > 0; left -= 1) {
    const next = pairs.find((pair) => pair.kind === 'auto');
    if (!next || !merge(next)) break;
    pairs = find();
  }
  return pairs.filter((pair) => pair.kind === 'ask');
}

/**
 * 處理一對重複紀錄的方式。merge：合併成一筆，兩邊都標了而標的不一樣的地方用 prefer 那一筆的；
 * use：只留 side 那一筆的內容（標註、時間軸標籤、原文）。不論哪種，留下的都是 keep 那筆的 id。
 */
export type DuplicateChoice = { kind: 'merge'; prefer: 'keep' | 'drop' } | { kind: 'use'; side: 'keep' | 'drop' };

function mergeMarkers(primary: TimelineMarker[], secondary: TimelineMarker[]): TimelineMarker[] {
  const out = [...primary];
  for (const marker of secondary) {
    if (!out.some((item) => Math.abs(item.time - marker.time) < 0.001 && item.label === marker.label)) out.push(marker);
  }
  return out.sort((a, b) => a.time - b.time);
}

/** 兩份同一原文的標註合成一份：兩邊都有的地方用 primary 的。目前的路線、正在設定的線、主線顏色沿用 primary 的。 */
export function mergeDrafts(primary: AnnotationDraft | undefined, secondary: AnnotationDraft | undefined) {
  if (!primary) return secondary;
  if (!secondary) return primary;
  const branches = new Map<string, AnnotationBranch>();
  for (const branch of primary.branches) branches.set(branch.id, branch);
  for (const branch of secondary.branches) if (!branches.has(branch.id)) branches.set(branch.id, branch);
  const draft: AnnotationDraft = {
    ...primary,
    title: primary.title || secondary.title,
    annotators: [...new Set([...primary.annotators, ...secondary.annotators])],
    memo: primary.memo.trim() ? primary.memo : secondary.memo,
    notes: { ...secondary.notes, ...primary.notes },
    ranges: primary.ranges.length > 0 ? primary.ranges : secondary.ranges,
    groups: primary.groups.length > 0 ? primary.groups : secondary.groups,
    updatedAt: Math.max(primary.updatedAt, secondary.updatedAt),
    branches: [...branches.values()],
  };
  if (!draft.video && secondary.video) draft.video = secondary.video;
  return draft;
}

/** 照 choice 把一對重複紀錄合成留下的那一筆（id 與建立時間是 keep 的）。 */
export function mergeDuplicate(keep: ChartRecord, drop: ChartRecord, choice: DuplicateChoice): ChartRecord {
  const side = choice.kind === 'merge' ? choice.prefer : choice.side;
  const primary = side === 'keep' ? keep : drop;
  const secondary = side === 'keep' ? drop : keep;
  const together = choice.kind === 'merge' && keep.sourceHash === drop.sourceHash;
  const out: ChartRecord = {
    id: keep.id,
    createdAt: keep.createdAt,
    source: primary.source,
    sourceHash: primary.sourceHash,
  };
  const name = primary.name ?? secondary.name;
  if (name !== undefined) out.name = name;
  const majdata = primary.majdata ?? secondary.majdata;
  if (majdata) out.majdata = majdata;
  const wiki = primary.wiki ?? secondary.wiki;
  if (wiki) out.wiki = wiki;
  const adx = primary.adx ?? secondary.adx;
  if (adx) out.adx = adx;
  const folder = primary.folder ?? secondary.folder;
  if (folder !== undefined) out.folder = folder;
  const tags = [...new Set([...(primary.tags ?? []), ...(secondary.tags ?? [])])];
  if (tags.length > 0) out.tags = tags;
  const markers = together ? mergeMarkers(primary.markers ?? [], secondary.markers ?? []) : (primary.markers ?? []);
  if (markers.length > 0) out.markers = markers;
  const annotation = together ? mergeDrafts(primary.annotation, secondary.annotation) : primary.annotation;
  if (annotation) out.annotation = annotation;
  return out;
}

/** 同名的資料夾（兩台各建了一個）：留建立時間較早的那個。 */
export function duplicateFolders(folders: readonly RecordFolder[]): { keep: RecordFolder; drop: RecordFolder }[] {
  const byName = new Map<string, RecordFolder>();
  const out: { keep: RecordFolder; drop: RecordFolder }[] = [];
  for (const folder of folders) {
    const other = byName.get(folder.name);
    if (!other) {
      byName.set(folder.name, folder);
      continue;
    }
    const [keep, drop] = survivor(other, folder);
    byName.set(folder.name, keep);
    out.push({ keep, drop });
  }
  return out;
}
