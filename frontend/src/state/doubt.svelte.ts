// 盤面上這個方案有哪些地方模型沒把握：盤面標籤、時間軸、「方案」與「逐項」分頁共用一份。

import { modelMarks } from '../lib/annotation';
import { doubtfulSpots } from '../lib/api';
import { doubtRequest, doubtSpots, splitStep, type DoubtSpot } from '../lib/doubt';
import { stepHand } from '../lib/follow';
import type { HandOutlook, Solution } from '../lib/types';
import { session } from './session.svelte';
import { toasts } from './toasts.svelte';

class DoubtStore {
  #found = $state.raw<{ solution: Solution; spots: DoubtSpot[] } | null>(null);

  /** 依時間排。看的是照標注的打法、或結果沒有附依據（不是 TemotoAI-3）時是空的。 */
  spots = $derived<DoubtSpot[]>(this.#found?.solution === session.solution ? (this.#found?.spots ?? []) : []);

  /** 沒把握的步驟（`<noteId>:hand`、`<noteId>:track`）。 */
  steps: ReadonlySet<string> = $derived(
    new Set(this.spots.flatMap((spot) => spot.steps.map((step) => step.key))),
  );

  /** 這顆有哪一步沒把握。 */
  has(noteId: string): boolean {
    return this.steps.has(`${noteId}:hand`) || this.steps.has(`${noteId}:track`);
  }

  /** 問核心目前的方案哪裡沒把握；方案一換就要重問（App 開著時由它呼叫）。 */
  async refresh(): Promise<void> {
    const { solution, humanView } = session;
    const outlook = session.response?.handOutlook;
    if (!session.desktop || !solution || humanView || !outlook) return;
    const marks = modelMarks(solution, session.notes);
    const request = doubtRequest($state.snapshot(outlook) as HandOutlook, (step) => {
      const { noteId, part } = splitStep(step);
      return { hand: stepHand(marks.get(noteId), part) };
    });
    if (!request) return;
    try {
      const places = await doubtfulSpots(request);
      // 等核心的時候換了方案：那一份另外會問。
      if (session.solution === solution) this.#found = { solution, spots: doubtSpots(places, session.noteById) };
    } catch (error) {
      toasts.show({ id: 'doubt', tone: 'warn', title: '算不出模型哪裡沒把握', body: String(error) });
    }
  }
}

export const doubt = new DoubtStore();
