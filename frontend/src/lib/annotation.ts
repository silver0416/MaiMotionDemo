// 真人手順標註：草稿、預填、檔案格式（maimotion-hand-annotation 第 1 版）與合併。
// 這裡只處理資料；比對與「照標註求解」由 Rust 核心負責。

import {
  ANNOTATION_FORMAT,
  ANNOTATION_VERSION,
  type AnnotationBranchFile,
  type Confidence,
  type Hand,
  type HandAnnotation,
  type HandoverMark,
  type Note,
  type NoteAnnotation,
  type NoteGroup,
  type RangeMemo,
  type Solution,
  type TrackHand,
} from './types';
import { cleanLink, linkFromFile, linkToFile, type VideoLink } from './video';

/** 存在譜面紀錄裡的編輯狀態；notes 以音符穩定鍵為索引。 */
export interface AnnotationDraft {
  title: string;
  annotators: string[];
  memo: string;
  notes: Record<string, NoteAnnotation>;
  ranges: RangeMemo[];
  /** 分組（看譜時覺得是一組的範圍） */
  groups: NoteGroup[];
  /** 最後編輯時間（epoch 毫秒） */
  updatedAt: number;
  /** 對照用的真人影片與同步偏移 */
  video?: VideoLink;
  /** 其他打法的分支 */
  branches: AnnotationBranch[];
  /**
   * 目前路線選了哪些分支（依選的先後，空陣列是全走主線）；不同段落可以各選一條（2026-11-08 起）。
   * 只存在本機，不寫進標註檔。舊草稿沒有這一欄，讀進來時由 active 換算。
   */
  route: string[];
  /** 「打法」分頁正在設定的線（MAIN_LINE 或分支 id），也是最後點選的線；只存在本機 */
  active: string;
  /** 主線在分支圖上的顏色；只存在本機 */
  mainColor: string;
}

/** 主線的 id；分支的 parent 指向它表示從主線分出來。 */
export const MAIN_LINE = 'main';
export const MAIN_NAME = '主線';

/**
 * 分支圖的線色。避開左右手的粉紅與藍色，在深色底上都清楚；第一個給主線。
 * 路線沒走到的線一律畫灰色，所以同時出現的顏色不多。
 */
export const LINE_COLORS = ['#f0b429', '#5fc98a', '#a78bfa', '#f08a4b', '#3fc1b0', '#c9d36a', '#8ea3ff', '#e8e3d3'];

export function isColor(value: unknown): value is string {
  return typeof value === 'string' && /^#[0-9a-f]{6}$/i.test(value);
}

/** 還沒被用掉的第一個顏色；都用過就依數量輪替。 */
export function nextLineColor(used: string[]): string {
  const taken = new Set(used.map((color) => color.toLowerCase()));
  return LINE_COLORS.find((color) => !taken.has(color)) ?? LINE_COLORS[1 + (used.length % (LINE_COLORS.length - 1))];
}

/**
 * 打法分支（編輯用）：from～to 這段的步驟用自己的手順。
 * 分支前沿著 parent（分出的線）走，分支後沿著 merge（併入的線）走；兩者可以不同。
 */
export interface AnnotationBranch {
  id: string;
  name: string;
  parent: string;
  merge: string;
  from: number;
  to: number;
  memo: string;
  by?: string;
  /** 分支圖上的線色 */
  color: string;
  notes: Record<string, NoteAnnotation>;
}

export const CONFIDENCE_LABEL: Record<Confidence, string> = {
  sure: '確定',
  unsure: '不確定',
  either: '皆可',
};

export function emptyDraft(title = ''): AnnotationDraft {
  return {
    title,
    annotators: [],
    memo: '',
    notes: {},
    ranges: [],
    groups: [],
    updatedAt: 0,
    branches: [],
    route: [],
    active: MAIN_LINE,
    mainColor: LINE_COLORS[0],
  };
}

function isHand(value: unknown): value is Hand {
  return value === 'L' || value === 'R';
}

function isTrack(value: unknown): value is TrackHand {
  return value === 'L' || value === 'R' || value === 'LR';
}

function isConfidence(value: unknown): value is Confidence {
  return value === 'sure' || value === 'unsure' || value === 'either';
}

function text(value: unknown): string {
  return typeof value === 'string' ? value : '';
}

function finite(value: unknown): value is number {
  return typeof value === 'number' && Number.isFinite(value);
}

/** 這顆音符需要標哪些部分：Slide 要標滑行手，有起點觸碰的還要標起點。 */
export function neededParts(note: Note): { hand: boolean; track: boolean } {
  const slide = note.kind === 'slide';
  return { hand: !slide || note.hasHead, track: slide };
}

/** 標註的一步：接觸（含 Slide 起點）或 Slide 滑行。 */
export type StepPart = 'hand' | 'track';

/** 這一步的時間：接觸為判定時間，滑行為開始移動的時間。 */
export function stepTime(note: Note, part: StepPart): number {
  return part === 'hand' ? note.timeSeconds : (note.motionStart ?? note.timeSeconds);
}

/** 這顆音符的第一步（信心與備註記在這一步）。 */
export function firstPart(note: Note): StepPart {
  return neededParts(note).hand ? 'hand' : 'track';
}

/**
 * 一步負責的欄位。Slide 的起點與滑行可以分屬不同的打法分支，
 * 所以一顆音符的標註依步驟拆開：接觸的手、滑行的手與換手各自跟著那一步；信心與備註跟著第一步。
 */
export function partFields(note: Note, part: StepPart): (keyof NoteAnnotation)[] {
  const fields: (keyof NoteAnnotation)[] = part === 'hand' ? ['hand'] : ['track', 'handovers'];
  if (part === firstPart(note)) fields.push('confidence', 'memo');
  else fields.push('trackConfidence');
  return fields;
}

/** 有起點的 Slide：起點與滑行分兩步標，各有自己的信心。 */
function twoSteps(note: Note): boolean {
  return note.kind === 'slide' && note.hasHead;
}

/** 這一步的信心：有起點的 Slide 滑行那一步看 trackConfidence（沒有時沿用 confidence），其他看 confidence。 */
export function stepConfidence(note: Note, mark: NoteAnnotation | undefined, part: StepPart): Confidence {
  if (part === 'track' && twoSteps(note)) return mark?.trackConfidence ?? mark?.confidence ?? 'sure';
  return mark?.confidence ?? 'sure';
}

/** 設定滑行那一步的信心；和起點相同就省略（省略時沿用 confidence）。 */
export function setTrackConfidence(note: Note, mark: NoteAnnotation, value: Confidence | undefined): void {
  if (!twoSteps(note) || value === undefined || value === (mark.confidence ?? 'sure')) delete mark.trackConfidence;
  else mark.trackConfidence = value;
}

/** 標註沒有任何內容（手順、信心、備註都沒有）。 */
export function isEmptyMark(mark: NoteAnnotation): boolean {
  return (
    mark.hand === undefined &&
    mark.track === undefined &&
    !mark.memo &&
    mark.confidence === undefined &&
    mark.trackConfidence === undefined
  );
}

/** 手順欄位（不含信心與備註），比較兩條線是否打法不同時用。 */
export function partHands(mark: NoteAnnotation | undefined, part: StepPart): string {
  if (!mark) return '';
  return part === 'hand' ? (mark.hand ?? '') : JSON.stringify([mark.track ?? '', mark.handovers ?? []]);
}

/**
 * 這一筆裡哪幾步是還沒確認的預填。只看有手的步驟：hand 是接觸的手，track 是滑行的手（連同換手）。
 * prefilledPart 指明只有那一步是預填；舊存檔只有 prefilled，表示有手的步驟都是預填。
 */
export function prefilledParts(mark: NoteAnnotation | undefined): Record<StepPart, boolean> {
  if (!mark?.prefilled) return { hand: false, track: false };
  return {
    hand: mark.hand !== undefined && mark.prefilledPart !== 'track',
    track: mark.track !== undefined && mark.prefilledPart !== 'hand',
  };
}

/** 這一步是還沒確認的預填。 */
export function isPrefilledPart(mark: NoteAnnotation | undefined, part: StepPart): boolean {
  return prefilledParts(mark)[part];
}

/** 這一步是還沒確認的預填，而且不是從影片推測的。 */
export function isModelDraft(mark: NoteAnnotation | undefined, part: StepPart): boolean {
  return isPrefilledPart(mark, part) && mark?.prefilledFrom === undefined;
}

/**
 * 記下哪幾步是預填（就地修改），沒有手的步驟不算。只要有一步是預填 prefilled 就是 true，
 * 只認 prefilled 的程式（評測、訓練腳本）會整顆略過，不會把預填當成真人資料；
 * 另一步是真人標的時才用 prefilledPart 指明預填的是哪一步。
 */
export function setPrefilled(mark: NoteAnnotation, parts: Record<StepPart, boolean>): void {
  const hand = parts.hand && mark.hand !== undefined;
  const track = parts.track && mark.track !== undefined;
  delete mark.prefilledPart;
  if (!hand && !track) {
    delete mark.prefilled;
    delete mark.prefilledFrom;
    return;
  }
  mark.prefilled = true;
  if (!track && mark.track !== undefined) mark.prefilledPart = 'hand';
  else if (!hand && mark.hand !== undefined) mark.prefilledPart = 'track';
}

/** 兩步取自不同的兩筆、組成 mark 時，記下各步是不是預填、是不是影片推測的（就地修改）。 */
function joinPrefilled(mark: NoteAnnotation, hand: NoteAnnotation | undefined, track: NoteAnnotation | undefined): void {
  const drafts = { hand: isPrefilledPart(hand, 'hand'), track: isPrefilledPart(track, 'track') };
  setPrefilled(mark, drafts);
  if ((drafts.hand && hand?.prefilledFrom) || (drafts.track && track?.prefilledFrom)) mark.prefilledFrom = 'video';
}

/** 只留真人確認過的步驟：拿掉預填的手（信心與備註照舊）；沒有剩下任何手時回傳 undefined。送去比對用。 */
export function humanMark(mark: NoteAnnotation | undefined): NoteAnnotation | undefined {
  if (!mark) return undefined;
  const pre = prefilledParts(mark);
  const out: NoteAnnotation = { ...mark };
  if (pre.hand) delete out.hand;
  if (pre.track) {
    delete out.track;
    delete out.handovers;
  }
  delete out.prefilled;
  delete out.prefilledPart;
  delete out.prefilledFrom;
  return out.hand !== undefined || out.track !== undefined ? out : undefined;
}

/**
 * 把一顆音符各步的標註組成一份：source 給出負責那一步的線上的標註。
 * 兩步由同一條線負責時直接回傳那一筆；分屬不同的線時，各步的預填跟著各自那一筆。
 */
export function composeMark(
  note: Note,
  source: (part: StepPart) => NoteAnnotation | undefined,
): NoteAnnotation | undefined {
  const need = neededParts(note);
  if (!need.hand || !need.track) return source(need.hand ? 'hand' : 'track');
  const hand = source('hand');
  const track = source('track');
  if (hand === track) return hand;
  if (!hand && !track) return undefined;
  const out: NoteAnnotation = { key: (hand ?? track)!.key };
  if (hand?.hand !== undefined) out.hand = hand.hand;
  if (hand?.confidence !== undefined) out.confidence = hand.confidence;
  if (hand?.memo) out.memo = hand.memo;
  if (track?.track !== undefined) out.track = track.track;
  if (track?.handovers) out.handovers = track.handovers;
  // 滑行的信心以那一條線自己的標註計算，和起點不同時才寫出來。
  if (track) {
    const trackConfidence = stepConfidence(note, track, 'track');
    if (trackConfidence !== (out.confidence ?? 'sure')) out.trackConfidence = trackConfidence;
  }
  const by = hand?.by ?? track?.by;
  if (by) out.by = by;
  joinPrefilled(out, hand, track);
  return isEmptyMark(out) ? undefined : out;
}

/** 音符是否為 WiFi（可以兩手一起滑）。 */
export function isWifi(note: Note, shape: string | undefined): boolean {
  return note.kind === 'slide' && shape === 'w';
}

/** 有人確認過的標註：至少有一步有手，而且那一步不是預填。 */
export function isHumanLabeled(mark: NoteAnnotation | undefined): boolean {
  if (!mark) return false;
  if (!mark.prefilled) return mark.hand !== undefined || mark.track !== undefined;
  // 有預填時，只有 prefilledPart 以外的那一步可能是真人標的。
  return (
    (mark.prefilledPart === 'track' && mark.hand !== undefined) ||
    (mark.prefilledPart === 'hand' && mark.track !== undefined)
  );
}

/** 需要的部分都填了（不論是否為預填）。 */
export function isFilled(note: Note, mark: NoteAnnotation | undefined): boolean {
  if (!mark) return false;
  const need = neededParts(note);
  return (!need.hand || mark.hand !== undefined) && (!need.track || mark.track !== undefined);
}

function cleanHandovers(value: unknown): HandoverMark[] {
  if (!Array.isArray(value)) return [];
  return value
    .filter(
      (item): item is HandoverMark =>
        typeof item === 'object' && item !== null && finite((item as HandoverMark).at) && isHand((item as HandoverMark).to),
    )
    .map((item) => ({ at: item.at, to: item.to }))
    .sort((a, b) => a.at - b.at);
}

/** 把任意輸入整理成合法的單顆標註；沒有 key 或沒有任何內容時回傳 null。 */
export function cleanMark(value: unknown): NoteAnnotation | null {
  if (typeof value !== 'object' || value === null) return null;
  const raw = value as Record<string, unknown>;
  if (typeof raw.key !== 'string' || raw.key === '') return null;
  const mark: NoteAnnotation = { key: raw.key };
  if (isHand(raw.hand)) mark.hand = raw.hand;
  if (isTrack(raw.track)) mark.track = raw.track;
  const handovers = cleanHandovers(raw.handovers);
  if (handovers.length > 0) mark.handovers = handovers;
  if (isConfidence(raw.confidence) && raw.confidence !== 'sure') mark.confidence = raw.confidence;
  // 滑行的信心和起點不同才有意義；「確定」也要保留（起點不確定、滑行確定）。
  if (isConfidence(raw.trackConfidence) && raw.trackConfidence !== (mark.confidence ?? 'sure')) {
    mark.trackConfidence = raw.trackConfidence;
  }
  if (raw.prefilled === true) {
    mark.prefilled = true;
    if (raw.prefilledPart === 'hand' || raw.prefilledPart === 'track') mark.prefilledPart = raw.prefilledPart;
    if (raw.prefilledFrom === 'video') mark.prefilledFrom = 'video';
  }
  if (text(raw.memo)) mark.memo = text(raw.memo);
  if (text(raw.by)) mark.by = text(raw.by);
  return isEmptyMark(mark) ? null : mark;
}

function cleanRanges(value: unknown): RangeMemo[] {
  if (!Array.isArray(value)) return [];
  const out: RangeMemo[] = [];
  for (const item of value) {
    if (typeof item !== 'object' || item === null) continue;
    const raw = item as Record<string, unknown>;
    if (!finite(raw.from) || !finite(raw.to) || !text(raw.memo)) continue;
    const range: RangeMemo = { from: Math.min(raw.from, raw.to), to: Math.max(raw.from, raw.to), memo: text(raw.memo) };
    if (text(raw.by)) range.by = text(raw.by);
    out.push(range);
  }
  return out.sort((a, b) => a.from - b.from);
}

const GROUP_LABEL_MAX = 40;

export function cleanGroups(value: unknown): NoteGroup[] {
  if (!Array.isArray(value)) return [];
  const out: NoteGroup[] = [];
  for (const item of value) {
    if (typeof item !== 'object' || item === null) continue;
    const raw = item as Record<string, unknown>;
    const keys = Array.isArray(raw.keys)
      ? [...new Set(raw.keys.filter((key): key is string => typeof key === 'string' && key !== ''))]
      : [];
    let group: NoteGroup;
    if (keys.length >= 2) group = { keys };
    // v0.4.11 的時間範圍分組，開啟譜面後才換得成音符。
    else if (finite(raw.from) && finite(raw.to)) group = { keys: [], from: Math.min(raw.from, raw.to), to: Math.max(raw.from, raw.to) };
    else continue;
    if (text(raw.label)) group.label = text(raw.label).slice(0, GROUP_LABEL_MAX);
    if (text(raw.by)) group.by = text(raw.by);
    if (raw.prefilled === true) group.prefilled = true;
    if (!out.some((other) => sameGroup(other, group))) out.push(group);
  }
  return out;
}

function cleanNotes(value: unknown): Record<string, NoteAnnotation> {
  const notes: Record<string, NoteAnnotation> = {};
  if (typeof value !== 'object' || value === null) return notes;
  // 草稿以鍵為索引，標註檔是陣列；兩種都收。
  for (const item of Object.values(value as Record<string, unknown>)) {
    const mark = cleanMark(item);
    if (mark) notes[mark.key] = mark;
  }
  return notes;
}

/**
 * 整理分支清單：缺欄位的丟掉，分出／併入的線找不到或互相繞圈的改接主線，
 * 並依被參照的線在前的順序排好。
 */
function cleanBranches(value: unknown): AnnotationBranch[] {
  if (!Array.isArray(value)) return [];
  const list: AnnotationBranch[] = [];
  const ids = new Set<string>();
  for (const item of value) {
    if (typeof item !== 'object' || item === null) continue;
    const raw = item as Record<string, unknown>;
    const id = text(raw.id);
    if (!id || id === MAIN_LINE || ids.has(id) || !finite(raw.from) || !finite(raw.to)) continue;
    ids.add(id);
    list.push({
      id,
      name: text(raw.name) || '未命名打法',
      parent: text(raw.parent) || MAIN_LINE,
      merge: text(raw.merge) || text(raw.parent) || MAIN_LINE,
      from: Math.min(raw.from, raw.to),
      to: Math.max(raw.from, raw.to),
      memo: text(raw.memo),
      ...(text(raw.by) ? { by: text(raw.by) } : {}),
      color: isColor(raw.color) ? raw.color : '',
      notes: cleanNotes(raw.notes),
    });
  }
  // 舊資料或別人的檔案沒有顏色：依序補上沒用過的顏色。
  for (const branch of list) {
    if (!branch.color) branch.color = nextLineColor([LINE_COLORS[0], ...list.map((item) => item.color).filter(Boolean)]);
  }
  const byId = new Map(list.map((branch) => [branch.id, branch]));
  for (const branch of list) {
    if (branch.parent !== MAIN_LINE && !byId.has(branch.parent)) branch.parent = MAIN_LINE;
    if (branch.merge !== MAIN_LINE && !byId.has(branch.merge)) branch.merge = branch.parent;
  }
  // 分出與併入的線都能接回主線才算有效；接不回去的（互相繞圈）改接主線。
  const ok = new Set([MAIN_LINE]);
  let progress = true;
  while (progress) {
    progress = false;
    for (const branch of list) {
      if (ok.has(branch.id) || !ok.has(branch.parent) || !ok.has(branch.merge)) continue;
      ok.add(branch.id);
      progress = true;
    }
  }
  for (const branch of list) {
    if (ok.has(branch.id)) continue;
    branch.parent = MAIN_LINE;
    branch.merge = MAIN_LINE;
  }
  return sortBranches(list);
}

/** 每條分支的層級：主線為 0，分支比它分出與併入的線都深一層。 */
export function branchDepths(list: AnnotationBranch[]): Map<string, number> {
  const byId = new Map(list.map((branch) => [branch.id, branch]));
  const depths = new Map<string, number>([[MAIN_LINE, 0]]);
  const visit = (id: string, seen: Set<string>): number => {
    const known = depths.get(id);
    if (known !== undefined) return known;
    const branch = byId.get(id);
    if (!branch || seen.has(id)) return 0;
    seen.add(id);
    const depth = 1 + Math.max(visit(branch.parent, seen), visit(branch.merge, seen));
    depths.set(id, depth);
    return depth;
  };
  for (const branch of list) visit(branch.id, new Set());
  return depths;
}

/** 被參照的線在前（層級淺的先）、同層依開始時間排序。 */
export function sortBranches(list: AnnotationBranch[]): AnnotationBranch[] {
  const depths = branchDepths(list);
  const depth = (branch: AnnotationBranch) => depths.get(branch.id) ?? 0;
  return [...list].sort((a, b) => depth(a) - depth(b) || a.from - b.from || a.to - b.to);
}

/** 從資料庫讀回的草稿；格式不對時回傳 null。 */
export function cleanDraft(value: unknown): AnnotationDraft | null {
  if (typeof value !== 'object' || value === null) return null;
  const raw = value as Record<string, unknown>;
  const notes = cleanNotes(raw.notes);
  const video = cleanLink(raw.video);
  const branches = cleanBranches(raw.branches);
  const active = branches.some((branch) => branch.id === text(raw.active)) ? text(raw.active) : MAIN_LINE;
  // 舊草稿只記一條線：路線就是那一條。
  const route = Array.isArray(raw.route)
    ? raw.route.filter((id): id is string => typeof id === 'string')
    : active === MAIN_LINE
      ? []
      : [active];
  return {
    title: text(raw.title),
    annotators: Array.isArray(raw.annotators) ? raw.annotators.filter((a): a is string => typeof a === 'string' && a !== '') : [],
    memo: text(raw.memo),
    notes,
    ranges: cleanRanges(raw.ranges),
    groups: cleanGroups(raw.groups),
    updatedAt: finite(raw.updatedAt) ? raw.updatedAt : 0,
    ...(video ? { video } : {}),
    branches,
    route: cleanRoute(branches, route),
    active,
    mainColor: isColor(raw.mainColor) ? raw.mainColor : LINE_COLORS[0],
  };
}

// ---- 打法分支與路線 ----
//
// 每條分支只管 from～to 這段。單選一條線時（lineAt）：在它的範圍內用它的手順，
// 範圍之前沿著分出的線、之後沿著併入的線繼續找，最後回到主線。
// 目前路線可以同時選好幾條（route，2026-11-08 起）：不同段落各走各的分支，
// 每個選擇照單選展開，同一時間取最裡層的那條（見 routeLineAt）。

const TIME_EPS = 1e-4;

export function inBranch(branch: { from: number; to: number }, time: number): boolean {
  return time >= branch.from - TIME_EPS && time <= branch.to + TIME_EPS;
}

/**
 * 走 line 這條路線時，這個時間的步驟歸哪條線：在它的範圍內就是它，
 * 範圍之前沿著分出的線、之後沿著併入的線繼續找，最後回到主線。
 */
export function lineAt(branches: AnnotationBranch[], line: string, time: number): string {
  const seen = new Set<string>();
  let cursor = line;
  while (cursor !== MAIN_LINE && !seen.has(cursor)) {
    seen.add(cursor);
    const branch = branches.find((item) => item.id === cursor);
    if (!branch) return MAIN_LINE;
    if (inBranch(branch, time)) return cursor;
    cursor = time < branch.from ? branch.parent : branch.merge;
  }
  return MAIN_LINE;
}

/** 這條線（或它往下接的線）是否依賴 id：分出或併入的路上會經過 id。用來避免設定成繞圈。 */
export function dependsOn(branches: AnnotationBranch[], line: string, id: string): boolean {
  const seen = new Set<string>();
  const stack = [line];
  while (stack.length > 0) {
    const cursor = stack.pop()!;
    if (cursor === id) return true;
    if (cursor === MAIN_LINE || seen.has(cursor)) continue;
    seen.add(cursor);
    const branch = branches.find((item) => item.id === cursor);
    if (branch) stack.push(branch.parent, branch.merge);
  }
  return false;
}

/** 只走一條線的路線（主線是什麼分支都不選）。 */
export function lineRoute(line: string): string[] {
  return line === MAIN_LINE ? [] : [line];
}

/**
 * 選擇的走法可能改變的時間點：各分支的起訖，以及相鄰兩點之間的中點。
 * lineAt 在兩點之間不會變，查這些時間就涵蓋了所有情況。
 */
function probeTimes(branches: AnnotationBranch[]): number[] {
  const edges = [...new Set(branches.flatMap((branch) => [branch.from, branch.to]))].sort((a, b) => a - b);
  return edges.flatMap((time, index) => (index + 1 < edges.length ? [time, (time + edges[index + 1]) / 2] : [time]));
}

/** 同一時間走這兩條線不衝突：有一條是主線、同一條，或一條是從另一條往下分出的。 */
function nests(branches: AnnotationBranch[], a: string, b: string): boolean {
  return a === MAIN_LINE || b === MAIN_LINE || a === b || dependsOn(branches, a, b) || dependsOn(branches, b, a);
}

/** 兩個選擇在某段各走不同、互不包含的分支（同一段的兩種打法），不能同時選。 */
function clashes(branches: AnnotationBranch[], a: string, b: string, times: number[]): boolean {
  return times.some((time) => !nests(branches, lineAt(branches, a, time), lineAt(branches, b, time)));
}

/** 整理路線的選擇：拿掉不存在或重複的分支；互相衝突時留後選的。 */
export function cleanRoute(branches: AnnotationBranch[], route: readonly string[]): string[] {
  const ids = new Set(branches.map((branch) => branch.id));
  const times = probeTimes(branches);
  const kept: string[] = [];
  for (const line of [...route].reverse()) {
    if (!ids.has(line) || kept.includes(line)) continue;
    if (kept.some((other) => clashes(branches, line, other, times))) continue;
    kept.push(line);
  }
  return kept.reverse();
}

/**
 * 走 route 這組選擇時，這個時間的步驟歸哪條線：每個選擇照 lineAt 展開，
 * 同一時間有好幾個選擇走到分支時取最裡層的（往下分出的優先），分不出裡外時取後選的；都沒走到就是主線。
 */
export function routeLineAt(branches: AnnotationBranch[], route: readonly string[], time: number): string {
  let best = MAIN_LINE;
  for (const pick of route) {
    const line = lineAt(branches, pick, time);
    if (line === MAIN_LINE || line === best) continue;
    if (best === MAIN_LINE || !dependsOn(branches, best, line)) best = line;
  }
  return best;
}

/**
 * 在 time 這一步改走 line（主線也可以），回傳新的選擇。其他段落選的分支照舊，只拿掉：
 * 這一步原本走別條分支的選擇（line 是從那條往下分出的就保留），以及和 line 同一段衝突的選擇。
 */
export function pickRoute(branches: AnnotationBranch[], route: readonly string[], line: string, time: number): string[] {
  const branch = branches.find((item) => item.id === line);
  if (line !== MAIN_LINE && !branch) return [...route];
  // 點到分支範圍外的列（例如分支開始前就在滑的 Slide 滑行步驟）時，看分支範圍內最近的時間。
  const at = branch ? Math.min(Math.max(time, branch.from), branch.to) : time;
  const times = probeTimes(branches);
  const kept = route.filter((pick) => {
    if (pick === line) return false;
    const here = lineAt(branches, pick, at);
    if (here !== MAIN_LINE && here !== line && !(branch && dependsOn(branches, line, here))) return false;
    return !branch || !clashes(branches, pick, line, times);
  });
  return branch ? [...kept, line] : kept;
}

/** 路線有走到的分支（主線不列）。 */
export function routeBranches(branches: AnnotationBranch[], route: readonly string[]): Set<string> {
  const used = new Set<string>();
  for (const time of probeTimes(branches)) {
    const line = routeLineAt(branches, route, time);
    if (line !== MAIN_LINE) used.add(line);
  }
  return used;
}

/** 兩組選擇在每個時刻走的線都一樣（例如 [D] 和 [B, D]，D 是從 B 分出的）。 */
export function sameRoute(branches: AnnotationBranch[], a: readonly string[], b: readonly string[]): boolean {
  return probeTimes(branches).every((time) => routeLineAt(branches, a, time) === routeLineAt(branches, b, time));
}

/** 比對時某一段主線以外的一種走法：section 是第幾段（依分支順序，從 0 起），picks 是選的分支（依分支順序）。 */
export interface RouteOption {
  section: number;
  picks: string[];
}

/** 一段的分支多到組合列不完時（實際標註一段最多 4 條），只列前面這麼多種。 */
const SECTION_OPTION_LIMIT = 4096;

/**
 * 比對用（2026-11-09 起）：互不影響的每一段，以及每段主線以外可以走的組合，規則同 pickRoute：
 * 同一時刻各走不同、互不包含的分支不能同時選；選了從分支再分出的分支，那段也走它的上一層。
 * 影響範圍（走那條線時不是主線的時刻）重疊的分支算同一段；每個時刻走的線都一樣的組合只留先找到的那種
 * （例如 B、B＋D 都列，D 單獨就是 B＋D，不另列）。每種走法只在自己那段和主線不同，
 * 所以 Rust 每段各挑一種就能找出整首最好的組合。和固定評測的 bench.route_groups 同一套規則。
 */
export function routeSections(branches: AnnotationBranch[]): RouteOption[] {
  const times = probeTimes(branches);
  const ids = branches.map((branch) => branch.id);
  const reach = new Map(
    ids.map((id) => [id, new Set(times.flatMap((time, k) => (lineAt(branches, id, time) === MAIN_LINE ? [] : [k])))]),
  );
  const root = new Map(ids.map((id) => [id, id]));
  const find = (id: string): string => {
    let cursor = id;
    while (root.get(cursor) !== cursor) cursor = root.get(cursor)!;
    return cursor;
  };
  for (let a = 0; a < ids.length; a += 1) {
    for (let b = a + 1; b < ids.length; b += 1) {
      const other = reach.get(ids[b])!;
      if ([...reach.get(ids[a])!].some((k) => other.has(k))) root.set(find(ids[a]), find(ids[b]));
    }
  }
  // Map 依插入順序：每段第一次出現在它最前面的分支，段就依分支順序排。
  const sections = new Map<string, string[]>();
  for (const id of ids) sections.set(find(id), [...(sections.get(find(id)) ?? []), id]);
  const out: RouteOption[] = [];
  [...sections.values()].forEach((members, section) => {
    const probes = [...new Set(members.flatMap((id) => [...reach.get(id)!]))].sort((a, b) => a - b);
    const seen = new Set<string>();
    let visited = 0;
    const walk = (start: number, picks: string[]) => {
      visited += 1;
      const signature = probes.map((k) => routeLineAt(branches, picks, times[k])).join('\n');
      if (!seen.has(signature)) {
        seen.add(signature);
        if (picks.length > 0) out.push({ section, picks });
      }
      for (let next = start; next < members.length && visited < SECTION_OPTION_LIMIT; next += 1) {
        if (picks.some((pick) => clashes(branches, pick, members[next], times))) continue;
        walk(next + 1, [...picks, members[next]]);
      }
    };
    walk(0, []);
  });
  return out;
}

/** 某條線自己的手順表。 */
export function lineMarks(draft: AnnotationDraft, id: string): Record<string, NoteAnnotation> | undefined {
  if (id === MAIN_LINE) return draft.notes;
  return draft.branches.find((branch) => branch.id === id)?.notes;
}

/** 沿著某條路線（選了哪些分支），這顆音符這一步的標註（負責那一步的線上的那一筆）。 */
export function stepSource(
  draft: AnnotationDraft,
  route: readonly string[],
  note: Note,
  part: StepPart,
): NoteAnnotation | undefined {
  if (!note.key) return undefined;
  return lineMarks(draft, routeLineAt(draft.branches, route, stepTime(note, part)))?.[note.key];
}

/** 走某條路線時每顆音符的手順（依步驟組合成單一份，用於進度、比對與送給 Rust）。預設是目前路線。 */
export function routeMarks(
  draft: AnnotationDraft,
  notes: Note[],
  route: readonly string[] = draft.route,
): Record<string, NoteAnnotation> {
  const out: Record<string, NoteAnnotation> = {};
  for (const note of notes) {
    if (!note.key) continue;
    const mark = composeMark(note, (part) => stepSource(draft, route, note, part));
    if (mark) out[note.key] = mark;
  }
  return out;
}

export function lineName(draft: AnnotationDraft, id: string): string {
  if (id === MAIN_LINE) return MAIN_NAME;
  return draft.branches.find((branch) => branch.id === id)?.name ?? MAIN_NAME;
}

/** 新分支的預設名稱：打法 B、C、D…（主線視為 A）。 */
export function nextBranchName(branches: AnnotationBranch[]): string {
  const used = new Set(branches.map((branch) => branch.name));
  for (let index = 1; index < 26; index += 1) {
    const name = `打法 ${String.fromCharCode(65 + index)}`;
    if (!used.has(name)) return name;
  }
  return `打法 ${branches.length + 2}`;
}

export function newBranchId(): string {
  return `b${Date.now().toString(36)}${Math.random().toString(36).slice(2, 6)}`;
}

/**
 * 分支圖的軌道：主線在第 0 軌，分支放在分出與併入的線右邊第一條時間上不重疊的軌道。
 * 和 git 分支圖一樣，同時存在的分支並排，錯開的分支共用軌道。
 * extent 可給出分支在畫面上實際延伸的時間（標註清單要算進 Slide 較晚的滑行步驟）。
 */
export function assignLanes(
  branches: AnnotationBranch[],
  extent: (branch: AnnotationBranch) => [number, number] = (branch) => [branch.from, branch.to],
): Map<string, number> {
  const lanes = new Map<string, number>([[MAIN_LINE, 0]]);
  const placed: AnnotationBranch[] = [];
  for (const branch of sortBranches(branches)) {
    let lane = Math.max(lanes.get(branch.parent) ?? 0, lanes.get(branch.merge) ?? 0) + 1;
    const [from, to] = extent(branch);
    const clash = (value: number) =>
      placed.some((other) => {
        if (lanes.get(other.id) !== value) return false;
        const [otherFrom, otherTo] = extent(other);
        return otherFrom <= to + TIME_EPS && from <= otherTo + TIME_EPS;
      });
    while (clash(lane)) lane += 1;
    lanes.set(branch.id, lane);
    placed.push(branch);
  }
  return lanes;
}

/** 一格分支圖：這一列上某條軌道怎麼畫。 */
export interface LaneCell {
  lane: number;
  /** 這條軌道是哪條線 */
  line: string;
  /** line 直線穿過；start 從分出的線分出；end 併入併入的線；single 同一列分出又併入 */
  kind: 'line' | 'start' | 'end' | 'single';
  /** 分出的線的軌道 */
  from: number;
  /** 併入的線的軌道 */
  to: number;
  /** 路線在這一列走這條軌道 */
  on: boolean;
}

export interface LaneRow {
  cells: LaneCell[];
  /** 路線在這一列停靠的軌道與那條線 */
  stop: number;
  stopLine: string;
}

/** 一條分支在圖上連續出現的列：[第一列, 最後一列]（含）。 */
export type LaneRun = [number, number];

/**
 * 依各列音符的時間，找出每條分支從第幾列畫到第幾列：一條分支是一整條連續的線。
 * 標註清單依步驟時間排序，分支開始前就在滑的 Slide，滑行步驟會夾在分支這段裡；
 * 那幾列分支線照樣經過，停靠點則畫在實際負責的線上（見 laneRows 的 owners）。
 */
export function spansByTime(times: number[], branches: AnnotationBranch[]): Map<string, LaneRun[]> {
  const spans = new Map<string, LaneRun[]>();
  for (const branch of branches) {
    let first = -1;
    let last = -1;
    times.forEach((time, index) => {
      if (!inBranch(branch, time)) return;
      if (first < 0) first = index;
      last = index;
    });
    if (first >= 0) spans.set(branch.id, [[first, last]]);
  }
  return spans;
}

/**
 * 把分支範圍轉成每一列的圖。times 是每一列的時間，tracks 是每一列路線走哪條線（決定上色），
 * owners 可另外指定每一列的停靠點畫在哪條線（省略時同 tracks）。
 *
 * 分出與併入的曲線要接在「那一列交界處真的畫著的線」上：設定的線在那裡還沒開始、已經結束，
 * 或因為清單篩選沒有列可畫時，就沿著它的分出／併入方向往下找，最後一定接得到主線，不會畫出懸空的線。
 */
export function laneRows(
  times: number[],
  runs: Map<string, LaneRun[]>,
  branches: AnnotationBranch[],
  lanes: Map<string, number>,
  tracks: string[],
  owners?: string[],
): LaneRow[] {
  const byId = new Map(branches.map((branch) => [branch.id, branch]));
  const count = times.length;
  const spanOf = (id: string) => runs.get(id)?.[0];
  /** 沿著 line 找第 index 列上緣（edge='top'）或下緣（'bottom'）畫著的線。 */
  const present = (line: string, index: number, edge: 'top' | 'bottom'): string => {
    const seen = new Set<string>();
    let cursor = line;
    while (cursor !== MAIN_LINE && !seen.has(cursor)) {
      seen.add(cursor);
      const branch = byId.get(cursor);
      if (!branch) return MAIN_LINE;
      const span = spanOf(cursor);
      if (span && (edge === 'top' ? span[0] < index && index <= span[1] : span[0] <= index && index < span[1])) {
        return cursor;
      }
      // 還沒開始就往分出的線找，已經結束就往併入的線找；沒有列可畫時看時間。
      const before = span ? (edge === 'top' ? index <= span[0] : index < span[0]) : times[index] < branch.from;
      cursor = before ? branch.parent : branch.merge;
    }
    return MAIN_LINE;
  };
  /**
   * 這一列真的畫著的線：路線圖上同一時間可能有好幾站，路線要走的分支可能還沒畫到（分出站在後面）
   * 或已經畫完；這時沿分出／併入的線找，停靠點與上色才不會落在沒有線的地方。
   */
  const drawn = (line: string, index: number): string => {
    const seen = new Set<string>();
    let cursor = line;
    while (cursor !== MAIN_LINE && !seen.has(cursor)) {
      seen.add(cursor);
      const branch = byId.get(cursor);
      if (!branch) return MAIN_LINE;
      const span = spanOf(cursor);
      if (span && index >= span[0] && index <= span[1]) return cursor;
      cursor = (span ? index < span[0] : times[index] < branch.from) ? branch.parent : branch.merge;
    }
    return MAIN_LINE;
  };
  const rows: LaneRow[] = [];
  for (let index = 0; index < count; index += 1) {
    const runAt = (id: string) => runs.get(id)?.find((run) => index >= run[0] && index <= run[1]);
    const track = drawn(tracks[index] ?? MAIN_LINE, index);
    const owner = drawn(owners?.[index] ?? track, index);
    const cells: LaneCell[] = [{ lane: 0, line: MAIN_LINE, kind: 'line', from: 0, to: 0, on: track === MAIN_LINE }];
    for (const id of runs.keys()) {
      const span = runAt(id);
      if (!span) continue;
      const kind = span[0] === span[1] ? 'single' : index === span[0] ? 'start' : index === span[1] ? 'end' : 'line';
      const branch = byId.get(id);
      const starts = kind === 'start' || kind === 'single';
      const ends = kind === 'end' || kind === 'single';
      cells.push({
        lane: lanes.get(id) ?? 0,
        line: id,
        kind,
        from: starts ? (lanes.get(present(branch?.parent ?? MAIN_LINE, index, 'top')) ?? 0) : 0,
        to: ends ? (lanes.get(present(branch?.merge ?? MAIN_LINE, index, 'bottom')) ?? 0) : 0,
        on: track === id,
      });
    }
    rows.push({ cells, stop: lanes.get(owner) ?? 0, stopLine: owner });
  }
  return rows;
}

/** 模型方案在某顆音符上的手部分工，用來預填與比對顯示。整首要算時用 modelMarks，不要逐顆呼叫。 */
export function modelMark(solution: Solution, note: Note): Omit<NoteAnnotation, 'key'> {
  return markFrom(
    solution.assignments.filter((item) => item.noteId === note.id),
    solution.handovers.filter((item) => item.noteId === note.id),
  );
}

/**
 * 整首的模型分工：先把分配與交接依音符分好再逐顆組合。逐顆呼叫 modelMark 要對每顆掃一次整份方案
 * （1000 顆約 0.2 秒，而且方案是響應式代理），切到標註分頁會卡一下。
 */
export function modelMarks(solution: Solution, notes: readonly Note[]): Map<string, Omit<NoteAnnotation, 'key'>> {
  const assignments = new Map<string, Solution['assignments']>();
  for (const item of solution.assignments) {
    const list = assignments.get(item.noteId);
    if (list) list.push(item);
    else assignments.set(item.noteId, [item]);
  }
  const handovers = new Map<string, Solution['handovers']>();
  for (const item of solution.handovers) {
    const list = handovers.get(item.noteId);
    if (list) list.push(item);
    else handovers.set(item.noteId, [item]);
  }
  const out = new Map<string, Omit<NoteAnnotation, 'key'>>();
  for (const note of notes) out.set(note.id, markFrom(assignments.get(note.id) ?? [], handovers.get(note.id) ?? []));
  return out;
}

function markFrom(
  list: Solution['assignments'],
  noteHandovers: Solution['handovers'],
): Omit<NoteAnnotation, 'key'> {
  const out: Omit<NoteAnnotation, 'key'> = {};
  const contact = list
    .filter((item) => item.part !== 'slide')
    .sort((a, b) => a.startSeconds - b.startSeconds)[0];
  if (contact) out.hand = contact.hand;
  const slides = list.filter((item) => item.part === 'slide').sort((a, b) => a.startSeconds - b.startSeconds);
  const handovers = [...noteHandovers].sort((a, b) => a.startSeconds - b.startSeconds);
  if (slides.length > 0) {
    const first = slides[0];
    // 交接期間兩手也會重疊；只有不是交接造成的重疊才算兩手一起滑（WiFi 2+1）。
    const both = slides.some(
      (item) =>
        item.hand !== first.hand &&
        item.startSeconds < first.endSeconds &&
        first.startSeconds < item.endSeconds &&
        !handovers.some((h) => Math.abs(h.startSeconds - item.startSeconds) < 1e-9),
    );
    out.track = both ? 'LR' : first.hand;
    if (!both && handovers.length > 0) {
      out.handovers = handovers.map((item) => ({ at: item.startSeconds, to: item.to }));
    }
  }
  return out;
}

function stamp(value: number): string {
  return value > 0 ? new Date(value).toISOString() : '';
}

/** 音符穩定鍵開頭的秒數；沒有解析結果時用來依時間排列。 */
function keyTime(key: string): number {
  const time = Number.parseFloat(key);
  return Number.isFinite(time) ? time : Infinity;
}

/**
 * 草稿轉成標註檔；只輸出有內容的音符，依譜面順序排列。
 * keys 是依譜面順序的音符穩定鍵（Rust 解析結果）；拿不到時傳 null，改依鍵開頭的秒數排列、
 * noteCount 記 0。
 */
export function toFile(
  draft: AnnotationDraft,
  chart: { source: string; sha256: string; firstSeconds: number; keys: string[] | null },
): HandAnnotation {
  const order = new Map((chart.keys ?? []).map((key, index) => [key, index]));
  const rank = (key: string) => order.get(key) ?? (chart.keys ? Infinity : keyTime(key));
  const video = linkToFile(draft.video);
  const sorted = (marks: Record<string, NoteAnnotation>) =>
    Object.values(marks)
      .sort((a, b) => rank(a.key) - rank(b.key) || (a.key < b.key ? -1 : 1))
      .map((mark) => ({ ...mark }));
  const branches: AnnotationBranchFile[] = draft.branches.map((branch) => ({
    id: branch.id,
    name: branch.name,
    parent: branch.parent,
    ...(branch.merge !== branch.parent ? { merge: branch.merge } : {}),
    from: branch.from,
    to: branch.to,
    ...(branch.memo ? { memo: branch.memo } : {}),
    ...(branch.by ? { by: branch.by } : {}),
    color: branch.color,
    notes: sorted(branch.notes),
  }));
  return {
    format: ANNOTATION_FORMAT,
    version: ANNOTATION_VERSION,
    title: draft.title,
    annotators: [...draft.annotators],
    updatedAt: stamp(draft.updatedAt),
    chart: {
      sha256: chart.sha256,
      firstSeconds: chart.firstSeconds,
      noteCount: chart.keys?.length ?? 0,
      source: chart.source,
    },
    memo: draft.memo,
    notes: sorted(draft.notes),
    ranges: draft.ranges.map((range) => ({ ...range })),
    ...(draft.groups.length > 0 ? { groups: draft.groups.map((group) => ({ ...group, keys: [...group.keys] })) } : {}),
    ...(video ? { video } : {}),
    ...(branches.length > 0 ? { branches } : {}),
  };
}

/**
 * 標註檔文字：一般 JSON，但每顆音符與每段備註各佔一行，原譜放在最後，
 * 方便貼上、閱讀與用 diff 比對不同人的標註。
 */
export function serialize(file: HandAnnotation): string {
  const line = (value: unknown) => JSON.stringify(value);
  const list = (items: unknown[], indent = '  ') =>
    items.length === 0 ? '[]' : `[\n${items.map((item) => `${indent}  ${line(item)}`).join(',\n')}\n${indent}]`;
  // 分支的欄位放一行，手順同樣每顆一行。
  const branchList = (items: AnnotationBranchFile[]) =>
    `[\n${items
      .map(({ notes, ...head }) => `    ${line(head).slice(0, -1)}, "notes": ${list(notes, '    ')}}`)
      .join(',\n')}\n  ]`;
  return [
    '{',
    `  "format": ${line(file.format)},`,
    `  "version": ${file.version},`,
    `  "title": ${line(file.title)},`,
    `  "annotators": ${line(file.annotators)},`,
    `  "updatedAt": ${line(file.updatedAt)},`,
    `  "memo": ${line(file.memo)},`,
    ...(file.video ? [`  "video": ${line(file.video)},`] : []),
    `  "ranges": ${list(file.ranges)},`,
    ...(file.groups && file.groups.length > 0 ? [`  "groups": ${list(file.groups)},`] : []),
    `  "notes": ${list(file.notes)},`,
    ...(file.branches && file.branches.length > 0 ? [`  "branches": ${branchList(file.branches)},`] : []),
    `  "chart": ${line(file.chart)}`,
    '}',
    '',
  ].join('\n');
}

export type ParseResult = { ok: true; file: HandAnnotation; skipped: number } | { ok: false; error: string };

/** 讀取貼上或開啟的標註檔文字；不合規的單顆標註略過並回報數量。 */
export function parseFile(input: string): ParseResult {
  let raw: unknown;
  try {
    raw = JSON.parse(input);
  } catch {
    return { ok: false, error: '不是有效的 JSON。請貼上完整的標注檔內容。' };
  }
  if (isRecordObject(raw) && raw.format === 'maimotion-hand-annotation-bundle') {
    return { ok: false, error: '這是多份譜面的整包標記檔，請在「新增」視窗貼上或用「開啟標記檔」匯入。' };
  }
  if (isRecordObject(raw) && raw.format === 'maimotion-label-task') {
    return { ok: false, error: '這是標記指示檔，請把檔案拖進視窗，或用「新增」視窗的「開啟標記檔」打開。' };
  }
  return parseValue(raw);
}

function isRecordObject(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null;
}

/** 已經 JSON.parse 過的標註檔（整包標註檔裡的每一份也用這個）。 */
export function parseValue(raw: unknown): ParseResult {
  if (typeof raw !== 'object' || raw === null) return { ok: false, error: '標注檔內容是空的。' };
  const data = raw as Record<string, unknown>;
  if (data.format !== ANNOTATION_FORMAT) {
    return { ok: false, error: `不是真人手順標注檔（format 應為 ${ANNOTATION_FORMAT}）。` };
  }
  if (data.version !== ANNOTATION_VERSION) {
    return { ok: false, error: `標注檔版本 ${String(data.version)} 不支援，本版只讀第 ${ANNOTATION_VERSION} 版。` };
  }
  const chart = data.chart as Record<string, unknown> | undefined;
  if (!chart || typeof chart.source !== 'string' || chart.source.trim() === '') {
    return { ok: false, error: '標注檔沒有附原譜，無法對應 Notes。' };
  }
  const input_notes = Array.isArray(data.notes) ? data.notes : [];
  const video = linkToFile(linkFromFile(data.video));
  const notes = input_notes.map(cleanMark).filter((mark): mark is NoteAnnotation => mark !== null);
  const branches: AnnotationBranchFile[] = cleanBranches(data.branches).map(({ notes: marks, memo, merge: into, ...branch }) => ({
    ...branch,
    ...(into !== branch.parent ? { merge: into } : {}),
    ...(memo ? { memo } : {}),
    notes: Object.values(marks),
  }));
  return {
    ok: true,
    skipped: input_notes.length - notes.length,
    file: {
      format: ANNOTATION_FORMAT,
      version: ANNOTATION_VERSION,
      title: text(data.title),
      annotators: Array.isArray(data.annotators)
        ? data.annotators.filter((a): a is string => typeof a === 'string' && a !== '')
        : [],
      updatedAt: text(data.updatedAt),
      chart: {
        sha256: text(chart.sha256),
        firstSeconds: finite(chart.firstSeconds) ? chart.firstSeconds : 0,
        noteCount: finite(chart.noteCount) ? chart.noteCount : 0,
        source: chart.source,
      },
      memo: text(data.memo),
      notes,
      ranges: cleanRanges(data.ranges),
      ...(cleanGroups(data.groups).length > 0 ? { groups: cleanGroups(data.groups) } : {}),
      ...(video ? { video } : {}),
      ...(branches.length > 0 ? { branches } : {}),
    },
  };
}

/** 同樣的音符視為同一組；舊版時間範圍的分組比兩端（1 毫秒內）。 */
export function sameGroup(a: NoteGroup, b: NoteGroup): boolean {
  if (a.keys.length > 0 || b.keys.length > 0) {
    const set = new Set(a.keys);
    return a.keys.length === b.keys.length && b.keys.every((key) => set.has(key));
  }
  return Math.abs((a.from ?? 0) - (b.from ?? 0)) < 1e-3 && Math.abs((a.to ?? 0) - (b.to ?? 0)) < 1e-3;
}

export interface MergeResult {
  draft: AnnotationDraft;
  /** 新增的音符標註數 */
  added: number;
  /** 手順不同的音符鍵；fill 模式保留自己的，replace 模式採用匯入的 */
  conflicts: string[];
  /** 新加入的打法分支數 */
  branches: number;
}

/** 這一步在這一筆裡的狀態：沒有手、預填、真人標的。 */
function partState(mark: NoteAnnotation, part: StepPart): 'none' | 'prefill' | 'human' {
  if ((part === 'hand' ? mark.hand : mark.track) === undefined) return 'none';
  return isPrefilledPart(mark, part) ? 'prefill' : 'human';
}

/** 接觸那一步取自 handFrom、滑行那一步取自 trackFrom，組成一筆；信心跟著各自那一步。 */
function combineParts(handFrom: NoteAnnotation, trackFrom: NoteAnnotation): NoteAnnotation {
  const out: NoteAnnotation = { key: handFrom.key };
  if (handFrom.hand !== undefined) out.hand = handFrom.hand;
  if (trackFrom.track !== undefined) out.track = trackFrom.track;
  if (trackFrom.handovers) out.handovers = trackFrom.handovers.map((item) => ({ ...item }));
  const trackConfidence = trackFrom.trackConfidence ?? trackFrom.confidence ?? 'sure';
  // 沒有接觸的手時（沒有起點的 Slide，或兩邊都還沒標起點），confidence 就是滑行的信心。
  const confidence = out.hand !== undefined ? (handFrom.confidence ?? 'sure') : trackConfidence;
  if (confidence !== 'sure') out.confidence = confidence;
  if (out.hand !== undefined && out.track !== undefined && trackConfidence !== confidence) {
    out.trackConfidence = trackConfidence;
  }
  joinPrefilled(out, handFrom, trackFrom);
  return out;
}

/**
 * 合併同一顆音符的兩筆標註，逐步決定用哪一邊：真人標的優先於預填，預填只補空白的步驟；
 * 兩邊都是真人標的而手不同時算衝突，fill 保留自己的、replace 改用對方的。備註取聯集。
 * added：補進了自己原本沒有的真人步驟。
 */
function mergeMark(
  mine: NoteAnnotation,
  theirs: NoteAnnotation,
  mode: 'fill' | 'replace',
): { mark: NoteAnnotation; added: boolean; conflict: boolean } {
  let added = false;
  let conflict = false;
  let theirsHuman = false;
  const take: Record<StepPart, boolean> = { hand: false, track: false };
  for (const part of ['hand', 'track'] as const) {
    const own = partState(mine, part);
    const other = partState(theirs, part);
    if (own === 'human' && other === 'human') {
      const different = partHands(mine, part) !== partHands(theirs, part);
      if (different) conflict = true;
      take[part] = different && mode === 'replace';
    } else {
      take[part] = other === 'human' || (other === 'prefill' && own === 'none');
      if (other === 'human') added = true;
    }
    if (take[part] && other === 'human') theirsHuman = true;
  }
  const mark: NoteAnnotation =
    take.hand === take.track
      ? { ...(take.hand ? theirs : mine), key: mine.key }
      : combineParts(take.hand ? theirs : mine, take.track ? theirs : mine);
  const memo = [mine.memo, theirs.memo].filter((value, index, all) => value && all.indexOf(value) === index).join(' / ');
  if (memo) mark.memo = memo;
  else delete mark.memo;
  const by = theirsHuman ? (theirs.by ?? mine.by) : mine.by;
  if (by) mark.by = by;
  else delete mark.by;
  return { mark, added, conflict };
}

/** 把對方一條線的手順合併進 marks（就地修改）。 */
function mergeMarks(
  marks: Record<string, NoteAnnotation>,
  theirs: NoteAnnotation[],
  mode: 'fill' | 'replace',
): { added: number; conflicts: string[] } {
  let added = 0;
  const conflicts: string[] = [];
  for (const item of theirs) {
    const current = marks[item.key];
    if (!current) {
      marks[item.key] = { ...item };
      if (isHumanLabeled(item)) added += 1;
      continue;
    }
    const result = mergeMark(current, item, mode);
    marks[item.key] = result.mark;
    if (result.added) added += 1;
    if (result.conflict) conflicts.push(item.key);
  }
  return { added, conflicts };
}

/**
 * 合併匯入的標註，以步驟為單位（Slide 的起點與滑行分開看）。
 * - fill：只補自己沒標（或只是預填）的步驟，手順不同的保留自己的並列為衝突。
 * - replace：匯入的真人標註為準，覆蓋同一步；匯入檔沒標的步驟保留自己的。
 * 兩種模式下對方的預填都只補自己空白的步驟，不會蓋掉任何真人標註。
 * 兩種模式的備註都會保留雙方內容，區段備註與標註者名單取聯集。
 * 打法分支以 id 對應：同一條分支照同樣規則合併手順，自己沒有的整條加入。
 */
export function merge(mine: AnnotationDraft, file: HandAnnotation, mode: 'fill' | 'replace'): MergeResult {
  const draft: AnnotationDraft = {
    ...mine,
    notes: { ...mine.notes },
    ranges: [...mine.ranges],
    groups: [...mine.groups],
    annotators: [...mine.annotators],
    branches: mine.branches.map((branch) => ({ ...branch, notes: { ...branch.notes } })),
  };
  const main = mergeMarks(draft.notes, file.notes, mode);
  let added = main.added;
  const conflicts = [...main.conflicts];
  let branches = 0;
  for (const theirs of file.branches ?? []) {
    const current = draft.branches.find((branch) => branch.id === theirs.id);
    if (!current) {
      const notes: Record<string, NoteAnnotation> = {};
      for (const mark of theirs.notes) notes[mark.key] = { ...mark };
      draft.branches.push({
        ...theirs,
        merge: theirs.merge ?? theirs.parent,
        memo: theirs.memo ?? '',
        color: theirs.color ?? '',
        notes,
      });
      branches += 1;
      continue;
    }
    const result = mergeMarks(current.notes, theirs.notes, mode);
    added += result.added;
    conflicts.push(...result.conflicts.map((key) => `${current.id}:${key}`));
    if (theirs.memo && !current.memo.includes(theirs.memo)) {
      current.memo = current.memo ? `${current.memo}\n\n${theirs.memo}` : theirs.memo;
    }
  }
  // parent 可能是對方檔案裡才有的分支；重新整理確保都接得回主線。
  draft.branches = cleanBranches(draft.branches);
  draft.route = cleanRoute(draft.branches, mine.route);
  for (const range of file.ranges) {
    const exists = draft.ranges.some(
      (item) => item.from === range.from && item.to === range.to && item.memo === range.memo,
    );
    if (!exists) draft.ranges.push({ ...range });
  }
  draft.ranges.sort((a, b) => a.from - b.from);
  for (const group of file.groups ?? []) {
    const same = draft.groups.find((item) => sameGroup(item, group));
    if (!same) {
      draft.groups.push({ ...group, keys: [...group.keys] });
      continue;
    }
    if (!same.label && group.label) same.label = group.label;
    // 和手順一樣：自己這組還是預填草稿、對方已經確認時，以對方的為準（預填不算真人分組）。
    if (same.prefilled && !group.prefilled) {
      delete same.prefilled;
      if (group.by) same.by = group.by;
    }
  }
  for (const name of file.annotators) {
    if (!draft.annotators.includes(name)) draft.annotators.push(name);
  }
  if (file.memo && !draft.memo.includes(file.memo)) {
    draft.memo = draft.memo ? `${draft.memo}\n\n${file.memo}` : file.memo;
  }
  if (!draft.title) draft.title = file.title;
  // 自己還沒挑影片時，沿用對方的影片與同步偏移。
  const video = linkFromFile(file.video);
  if (!draft.video && video) draft.video = video;
  return { draft, added, conflicts, branches };
}

/**
 * 標註進度：需要標的步驟都由人確認過的音符數，以及還有預填步驟的音符數（不論其他步驟標了沒）；
 * marks 通常是目前路線展開後的手順。
 */
export function progress(
  marks: Record<string, NoteAnnotation>,
  notes: Note[],
): { done: number; total: number; prefilled: number } {
  let done = 0;
  let prefilled = 0;
  for (const note of notes) {
    const mark = note.key ? marks[note.key] : undefined;
    if (!mark) continue;
    const pre = prefilledParts(mark);
    if (pre.hand || pre.track) prefilled += 1;
    else if (isFilled(note, mark)) done += 1;
  }
  return { done, total: notes.length, prefilled };
}

/** 檔名：標題轉成安全字元，附日期。 */
export function fileName(title: string, now = new Date()): string {
  const base = (title || 'chart').replace(/[\\/:*?"<>|\s]+/g, '_').slice(0, 60);
  const day = `${now.getFullYear()}${String(now.getMonth() + 1).padStart(2, '0')}${String(now.getDate()).padStart(2, '0')}`;
  return `${base}.${day}.maimotion-hands.json`;
}
