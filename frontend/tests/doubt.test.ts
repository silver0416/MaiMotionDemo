// 模型沒把握的地方（frontend/src/lib/doubt.ts）的測試。執行：npm run test:web
import assert from 'node:assert/strict';
import { registerHooks } from 'node:module';
import { describe, it } from 'node:test';
import type { HandOutlook, Note } from '../src/lib/types.ts';

// doubt.ts 和它用到的檔案照 Vite 的寫法引用（不帶副檔名），在 Node 裡直接跑時補上 .ts。
registerHooks({
  resolve: (specifier, context, next) =>
    next(/^\.{1,2}\/[^.]+$/.test(specifier) ? `${specifier}.ts` : specifier, context),
});
const { doubtRequest, doubtSpots, spotFrom } = await import('../src/lib/doubt.ts');

const outlook: HandOutlook = { steps: ['a:hand', 'a:track', 'b:hand'], scores: '', flipAt: 0.6 };

function note(id: string, timeSeconds: number, motionStart: number | null = null): Note {
  return { id, timeSeconds, motionStart } as unknown as Note;
}

describe('模型沒把握的地方', () => {
  it('照核心給的步驟順序放手，沒有的步驟留空', () => {
    const hands: Record<string, object> = { 'b:hand': { hand: 'R' }, 'a:hand': { known: 'L' } };
    const request = doubtRequest(outlook, (step) => hands[step]);
    assert.deepEqual(request?.known, ['L', null, null]);
    assert.deepEqual(request?.hands, [null, null, 'R']);
    assert.equal(request?.outlook, outlook);
  });

  it('全部確認過就不用問', () => {
    assert.equal(doubtRequest(outlook, () => ({ known: 'L' })), null);
    assert.equal(doubtRequest(outlook, () => undefined), null);
  });

  it('每一處的時間從第一步到最後一步，滑行看開始滑的時間', () => {
    const notes = new Map([note('a', 1, 1.5), note('b', 2), note('c', 5)].map((item) => [item.id, item]));
    const spots = doubtSpots([['a:hand', 'a:track', 'b:hand'], ['c:hand'], ['沒有:hand']], notes);
    assert.deepEqual(
      spots.map((spot) => [spot.from, spot.to, spot.steps.map((step) => step.key)]),
      [
        [1, 2, ['a:hand', 'a:track', 'b:hand']],
        [5, 5, ['c:hand']],
      ],
    );
    assert.equal(doubtSpots([['a:track']], notes)[0].from, 1.5);
  });

  it('同一刻分成幾處的合成一處', () => {
    const notes = new Map([note('a', 3), note('b', 3), note('c', 3), note('d', 4)].map((item) => [item.id, item]));
    const spots = doubtSpots([['a:hand'], ['b:hand', 'd:hand'], ['c:hand']], notes);
    assert.deepEqual(
      spots.map((spot) => [spot.from, spot.to, spot.steps.map((step) => step.key)]),
      [[3, 4, ['a:hand', 'b:hand', 'd:hand', 'c:hand']]],
    );
  });

  it('上一處、下一處跳過目前所在的那一處，到頭繞回去', () => {
    const spots = [1, 5, 9].map((from) => ({ from, to: from, steps: [] }));
    assert.equal(spotFrom(spots, 0, 1)?.from, 1);
    assert.equal(spotFrom(spots, 5, 1)?.from, 9);
    assert.equal(spotFrom(spots, 5.0004, -1)?.from, 1);
    assert.equal(spotFrom(spots, 6, -1)?.from, 5);
    assert.equal(spotFrom(spots, 9, 1)?.from, 1);
    assert.equal(spotFrom(spots, 1, -1)?.from, 9);
    assert.equal(spotFrom([], 3, 1), null);
  });
});
