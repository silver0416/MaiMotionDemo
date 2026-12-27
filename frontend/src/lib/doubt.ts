// 模型沒把握的地方：哪些步驟沒把握由核心判斷（src/shape.rs 的 doubtful_spots），
// 這裡只準備要問的資料，再把回來的步驟名稱換成時間與音符；前端不解讀分數。

import { stepTime, type StepPart } from './annotation';
import type { DoubtRequest, Hand, HandOutlook, Note } from './types';

/** 一步的手：確認過的放 known，要問有沒有把握的放 hand；都沒有就不問這一步。 */
export interface StepHands {
  known?: Hand | null;
  hand?: Hand | null;
}

/** 沒把握的一處：第一步到最後一步的時間，和裡面沒把握的那幾步。 */
export interface DoubtSpot {
  from: number;
  to: number;
  steps: { key: string; note: Note; part: StepPart }[];
}

/** 步驟名稱（`<noteId>:hand`、`<noteId>:track`）拆回音符與部分。 */
export function splitStep(key: string): { noteId: string; part: StepPart } {
  const [noteId, part] = key.split(':');
  return { noteId, part: part === 'track' ? 'track' : 'hand' };
}

/** 問核心的資料，照核心給的步驟順序；沒有要問的步驟時回傳 null。 */
export function doubtRequest(
  outlook: HandOutlook,
  handsOf: (step: string) => StepHands | undefined,
): DoubtRequest | null {
  const request: DoubtRequest = { outlook, known: [], hands: [] };
  for (const step of outlook.steps) {
    const { known = null, hand = null } = handsOf(step) ?? {};
    request.known.push(known);
    request.hands.push(hand);
  }
  return request.hands.some((hand) => hand !== null) ? request : null;
}

/**
 * 核心給的每一處換成時間範圍與音符，依時間排；譜面上沒有的步驟略過。
 * 核心是照步數分處的，同一刻有很多顆時會分成幾處；盤面上是同一個地方，合成一處，所以每一處開始的時間都不同。
 */
export function doubtSpots(places: readonly string[][], noteById: ReadonlyMap<string, Note>): DoubtSpot[] {
  const found = places.flatMap((keys) => {
    const steps = keys.flatMap((key) => {
      const { noteId, part } = splitStep(key);
      const note = noteById.get(noteId);
      return note ? [{ key, note, part }] : [];
    });
    if (steps.length === 0) return [];
    const times = steps.map((step) => stepTime(step.note, step.part));
    return [{ from: Math.min(...times), to: Math.max(...times), steps }];
  });
  const spots: DoubtSpot[] = [];
  for (const spot of found.sort((a, b) => a.from - b.from)) {
    const last = spots.at(-1);
    if (last && spot.from <= last.to) {
      last.to = Math.max(last.to, spot.to);
      last.steps.push(...spot.steps);
    } else spots.push(spot);
  }
  return spots;
}

/** 從這個時間往後（或往前）的下一處；到頭就繞回另一端。標記指示檔的每一段也用這個（state/labelTask.svelte.ts）。 */
export function spotFrom<T extends { from: number }>(spots: readonly T[], time: number, direction: 1 | -1): T | null {
  // 跳過去之後播放時間就停在那一處的開頭，差一點點不算另一處。
  const same = 1e-3;
  const ahead = spots.filter((spot) => (direction > 0 ? spot.from > time + same : spot.from < time - same));
  const list = ahead.length > 0 ? ahead : spots;
  return list.at(direction > 0 ? 0 : -1) ?? null;
}
