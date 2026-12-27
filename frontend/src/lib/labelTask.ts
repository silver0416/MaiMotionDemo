// 標記指示檔（maimotion-label-task 第 1 版）：一個檔裝好幾首，每首指定要標的幾處，標記者只標那些地方。
// 這裡只處理資料（讀檔、進度、下一首）；開啟、保存與匯出在 state/labelTask.svelte.ts。
//
// 標出來的內容就是一般的標注草稿，匯出也用現有的整包標記檔（lib/bundle.ts），沒指定的步驟留空。

import { isPrefilledPart, type StepPart } from './annotation';
import type { NoteAnnotation } from './types';

export const TASK_FORMAT = 'maimotion-label-task';
export const TASK_VERSION = 1;

/** 指示檔裡的一首。 */
export interface TaskItem {
  title: string;
  /** 難度與等級，例如「DX MASTER 13+」；沒有就是空字串 */
  level: string;
  /** 原譜的 SHA-256；同一份指示檔裡靠它分辨是哪一首 */
  sha256: string;
  source: string;
  /** 要標的每一處，依時間排；內容是步驟名稱：`<音符穩定鍵>:hand` 或 `<音符穩定鍵>:track` */
  sections: string[][];
}

export interface LabelTask {
  /** 同一個 id 再放進來算同一份，進度接著用 */
  id: string;
  title: string;
  items: TaskItem[];
}

export type TaskParse = { ok: true; task: LabelTask; errors: string[] } | { ok: false; error: string };

function text(value: unknown): string {
  return typeof value === 'string' ? value.trim() : '';
}

function object(value: unknown): Record<string, unknown> {
  return typeof value === 'object' && value !== null ? (value as Record<string, unknown>) : {};
}

/** 檔案文字是不是標記指示檔；不是 JSON 也只是回傳 false。 */
export function isTaskText(input: string): boolean {
  // 先看有沒有這個格式名稱，一般的標記檔（可能好幾 MB）就不必多解析一次。
  if (!input.includes(TASK_FORMAT)) return false;
  try {
    return object(JSON.parse(input)).format === TASK_FORMAT;
  } catch {
    return false;
  }
}

/** 步驟名稱拆成音符穩定鍵與部分；格式不對時回傳 null。 */
export function splitTaskStep(step: string): { key: string; part: StepPart } | null {
  const cut = step.lastIndexOf(':');
  const part = step.slice(cut + 1);
  return cut > 0 && (part === 'hand' || part === 'track') ? { key: step.slice(0, cut), part } : null;
}

/** 每一處只留格式對、前面沒出現過的步驟；空的拿掉。 */
function cleanSections(value: unknown): string[][] {
  const seen = new Set<string>();
  return (Array.isArray(value) ? value : [])
    .map((steps: unknown) =>
      (Array.isArray(steps) ? steps : []).filter((step: unknown): step is string => {
        if (typeof step !== 'string' || !splitTaskStep(step) || seen.has(step)) return false;
        seen.add(step);
        return true;
      }),
    )
    .filter((steps) => steps.length > 0);
}

/** 讀指示檔。有問題的曲目略過並記在 errors，其他照常；整份都不能用才算失敗。 */
export function parseTask(input: string): TaskParse {
  let data: Record<string, unknown>;
  try {
    data = object(JSON.parse(input));
  } catch {
    return { ok: false, error: '不是有效的 JSON。' };
  }
  if (data.format !== TASK_FORMAT) return { ok: false, error: '不是標記指示檔。' };
  if (data.version !== TASK_VERSION) {
    return { ok: false, error: `標記指示檔版本 ${String(data.version)} 不支援，請先更新 MaiMotionDemo。` };
  }
  const id = text(data.id);
  if (!id) return { ok: false, error: '標記指示檔不完整（沒有編號）。' };
  const items: TaskItem[] = [];
  const errors: string[] = [];
  (Array.isArray(data.items) ? data.items : []).forEach((value: unknown, index) => {
    const raw = object(value);
    const title = text(raw.title) || `第 ${index + 1} 首`;
    const source = typeof raw.source === 'string' ? raw.source : '';
    const sha256 = text(raw.sha256);
    const sections = cleanSections(raw.sections);
    if (!source.trim() || !sha256) errors.push(`${title}：沒有附原譜。`);
    else if (sections.length === 0) errors.push(`${title}：沒有指定要標的地方。`);
    else if (items.some((item) => item.sha256 === sha256)) errors.push(`${title}：和前面的曲目重複。`);
    else items.push({ title, level: text(raw.level), sha256, source, sections });
  });
  if (items.length === 0) {
    return { ok: false, error: errors.length > 0 ? errors.join('；') : '標記指示檔裡沒有任何曲目。' };
  }
  return { ok: true, task: { id, title: text(data.title) || '標記指示檔', items }, errors };
}

/** 曲名加上難度，用在清單與紀錄標題。 */
export function itemName(item: TaskItem): string {
  return item.level ? `${item.title}（${item.level}）` : item.title;
}

/** 找影片用的難度：寫法和從 Wiki 開的譜面一樣，DX 寫成「でらっくす譜面」，不帶等級數字。 */
export function searchLevel(item: TaskItem): string {
  return item.level.replace(/^DX\b/, 'でらっくす譜面').replace(/\s*\d+\+?$/, '');
}

/** 這一步有沒有人標了手（還沒確認的預填不算）。 */
export function isTaskStepDone(notes: Record<string, NoteAnnotation> | undefined, step: string): boolean {
  const at = splitTaskStep(step);
  const mark = at ? notes?.[at.key] : undefined;
  if (!at || !mark || isPrefilledPart(mark, at.part)) return false;
  return (at.part === 'hand' ? mark.hand : mark.track) !== undefined;
}

export interface TaskCount {
  done: number;
  total: number;
}

/** 這首標完了幾處；一處裡的每一步都標了才算。 */
export function countItem(item: TaskItem, notes: Record<string, NoteAnnotation> | undefined): TaskCount {
  const done = item.sections.filter((steps) => steps.every((step) => isTaskStepDone(notes, step))).length;
  return { done, total: item.sections.length };
}

export function sumCounts(counts: readonly TaskCount[]): TaskCount {
  return counts.reduce((sum, item) => ({ done: sum.done + item.done, total: sum.total + item.total }), {
    done: 0,
    total: 0,
  });
}

export function isDone(count: TaskCount): boolean {
  return count.done >= count.total;
}

/** 從第 from 首的下一首開始找還沒標完的，到底再從頭找（最後才輪到自己）；都標完了回傳 null。 */
export function nextUnfinished(counts: readonly TaskCount[], from: number): number | null {
  for (let offset = 1; offset <= counts.length; offset += 1) {
    const index = (from + offset + counts.length) % counts.length;
    if (!isDone(counts[index])) return index;
  }
  return null;
}
