// 標注的「動態預填」：改了一顆的手之後，準備問 Rust 的資料。哪些步驟該換手由核心算（src/shape.rs 的 follow_edit），
// 這裡只決定哪些步驟「可以」跟著換；前端不解讀分數。

import type { FollowRequest, Hand, HandOutlook, NoteAnnotation } from './types';
import type { StepPart } from './annotation';

/** 標注清單的一步，依清單順序；已經是改過之後的樣子。 */
export interface FollowRow {
  key: string;
  time: number;
  /** 目前的手；還沒標、兩手一起滑時是 null。 */
  hand: Hand | null;
  /** 還沒確認的模型預填。從影片推測的預填不算：那是看到的打法，和確認過的一樣當成確定的手。 */
  draft: boolean;
  /** 由哪條打法線負責。 */
  line: string;
}

/** 這一步的手；還沒標、兩手一起滑（L+R）時是 null。 */
export function stepHand(mark: Pick<NoteAnnotation, 'hand' | 'track'> | undefined, part: StepPart): Hand | null {
  const hand = part === 'hand' ? mark?.hand : mark?.track;
  return hand === 'L' || hand === 'R' ? hand : null;
}

/**
 * 改了手之後要問核心的資料；swapped 是這次換了手的步驟（→ 原本的手）。沒有可以跟著換的步驟時回傳 null。
 *
 * 可以跟著換的步驟：還沒確認的模型預填、和改的那一步在同一條打法線、排在它後面。同一瞬間而排在前面的
 * （已經看過了）只有會和它變成同一隻手時才算。
 */
export function followRequest(
  outlook: HandOutlook,
  rows: readonly FollowRow[],
  swapped: ReadonlyMap<string, Hand>,
): FollowRequest | null {
  const first = rows.findIndex((row) => swapped.has(row.key));
  if (first < 0) return null;
  const edited = rows[first];
  const indexOf = new Map(rows.map((row, index) => [row.key, index]));
  const request: FollowRequest = { outlook, before: [], after: [], drafts: [] };
  for (const key of outlook.steps) {
    const index = indexOf.get(key) ?? -1;
    const row = index < 0 ? null : rows[index];
    const was = swapped.get(key) ?? null;
    const known = row && !row.draft ? row.hand : null;
    const free =
      !!row &&
      row.draft &&
      row.line === edited.line &&
      (index > first || (row.time === edited.time && row.hand === edited.hand));
    request.before.push(was ?? known);
    request.after.push(known);
    request.drafts.push(free ? row.hand : null);
  }
  return request.drafts.some((hand) => hand !== null) ? request : null;
}
