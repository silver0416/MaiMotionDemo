// 標注的「動態預填」準備問核心的資料（frontend/src/lib/follow.ts）的測試。執行：npm run test:web
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import { followRequest, stepHand, type FollowRow } from '../src/lib/follow.ts';
import type { Hand, HandOutlook } from '../src/lib/types.ts';

const MAIN = 'main';

function row(key: string, time: number, hand: Hand | null, draft: boolean, line = MAIN): FollowRow {
  return { key, time, hand, draft, line };
}

function outlook(...steps: string[]): HandOutlook {
  return { steps, scores: '', flipAt: 0.6 };
}

describe('動態預填', () => {
  it('只有改的那一步之後、還沒確認的預填可以跟著換', () => {
    // a 是看過、沒確認的預填；b 剛從左手改成右手；c 確認過；d、e 是還沒看的預填。
    const rows = [
      row('a:hand', 0, 'L', true),
      row('b:hand', 1, 'R', false),
      row('c:hand', 2, 'L', false),
      row('d:hand', 3, 'R', true),
      row('e:hand', 4, 'L', true),
    ];
    const request = followRequest(outlook(...rows.map((item) => item.key)), rows, new Map([['b:hand', 'L']]));
    assert.ok(request);
    // 沒確認的預填不算確定的手；改的那一步前後各用原本的手與新的手。
    assert.deepEqual(request.before, [null, 'L', 'L', null, null]);
    assert.deepEqual(request.after, [null, 'R', 'L', null, null]);
    assert.deepEqual(request.drafts, [null, null, null, 'R', 'L']);
  });

  it('同一瞬間排在前面的，會和改的那一步變成同一隻手才可以換', () => {
    const rows = (hand: Hand) => [row('a:hand', 1, hand, true), row('b:hand', 1, 'R', false), row('c:hand', 2, 'L', true)];
    const ask = (hand: Hand) => followRequest(outlook('a:hand', 'b:hand', 'c:hand'), rows(hand), new Map([['b:hand', 'L']]));
    assert.deepEqual(ask('R')?.drafts, ['R', null, 'L']);
    assert.deepEqual(ask('L')?.drafts, [null, null, 'L']);
  });

  it('別條打法線的預填不動', () => {
    const rows = [row('a:hand', 0, 'R', false), row('b:hand', 1, 'L', true, 'other'), row('c:hand', 2, 'L', true)];
    const request = followRequest(outlook('a:hand', 'b:hand', 'c:hand'), rows, new Map([['a:hand', 'L']]));
    assert.deepEqual(request?.drafts, [null, null, 'L']);
  });

  it('起點和滑行一次一起改時，兩步都算改過', () => {
    const rows = [row('a:hand', 0, 'R', false), row('a:track', 0.5, 'R', false), row('b:hand', 1, 'R', true)];
    const swapped = new Map<string, Hand>([
      ['a:hand', 'L'],
      ['a:track', 'L'],
    ]);
    const request = followRequest(outlook('a:hand', 'a:track', 'b:hand'), rows, swapped);
    assert.deepEqual(request?.before, ['L', 'L', null]);
    assert.deepEqual(request?.after, ['R', 'R', null]);
    assert.deepEqual(request?.drafts, [null, null, 'R']);
  });

  it('沒有可以跟著換的步驟就不用問', () => {
    const rows = [row('a:hand', 0, 'L', true), row('b:hand', 1, 'R', false), row('c:hand', 2, null, false)];
    assert.equal(followRequest(outlook('a:hand', 'b:hand', 'c:hand'), rows, new Map([['b:hand', 'L']])), null);
    // 改的那一步不在清單上（剛換了譜面）時也不問。
    assert.equal(followRequest(outlook('a:hand'), rows, new Map([['z:hand', 'L']])), null);
  });

  it('照核心給的步驟順序對應，清單上沒有的步驟留空', () => {
    const rows = [row('a:hand', 0, 'R', false), row('b:hand', 1, 'L', true)];
    const request = followRequest(outlook('x:hand', 'b:hand', 'a:hand'), rows, new Map([['a:hand', 'L']]));
    assert.deepEqual(request?.before, [null, null, 'L']);
    assert.deepEqual(request?.after, [null, null, 'R']);
    assert.deepEqual(request?.drafts, [null, 'L', null]);
  });

  it('兩手一起滑和還沒標的不算有一隻確定的手', () => {
    assert.equal(stepHand({ key: 'k', track: 'LR' }, 'track'), null);
    assert.equal(stepHand({ key: 'k', hand: 'L' }, 'track'), null);
    assert.equal(stepHand(undefined, 'hand'), null);
    assert.equal(stepHand({ key: 'k', hand: 'L', track: 'R' }, 'track'), 'R');
  });
});
