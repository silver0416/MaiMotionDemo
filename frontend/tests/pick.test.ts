// 盤面點選（frontend/src/lib/pick.ts）的測試。執行：npm run test:web
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import { pickNote, type PickShape } from '../src/lib/pick.ts';

const tap: PickShape = { id: 'tap', kind: 'spot', at: { x: 0.5, y: 0 }, radius: 0.1 };
const hold: PickShape = { id: 'hold', kind: 'bar', from: { x: 0.9, y: 0 }, to: { x: 0.3, y: 0 }, radius: 0.1 };
const slide: PickShape = {
  id: 'slide',
  kind: 'track',
  points: [{ x: -0.9, y: 0 }, { x: 0, y: 0 }, { x: 0, y: 0.9 }],
  radius: 0.07,
};
const wifi: PickShape = {
  id: 'wifi',
  kind: 'fan',
  outline: [{ x: 0, y: -0.9 }, { x: 0.6, y: 0.8 }, { x: -0.6, y: 0.8 }],
};

describe('盤面點選', () => {
  it('Tap 中間的空洞也算', () => {
    assert.equal(pickNote({ x: 0.5, y: 0 }, [tap]), 'tap');
    assert.equal(pickNote({ x: 0.5, y: 0.11 }, [tap]), null);
  });

  it('Hold 的整條內部都算，頭尾之外不算', () => {
    assert.equal(pickNote({ x: 0.6, y: 0.05 }, [hold]), 'hold');
    assert.equal(pickNote({ x: 0.1, y: 0 }, [hold]), null);
  });

  it('Slide 沿著轉彎的軌道都算', () => {
    assert.equal(pickNote({ x: -0.5, y: 0.06 }, [slide]), 'slide');
    assert.equal(pickNote({ x: 0.05, y: 0.7 }, [slide]), 'slide');
    assert.equal(pickNote({ x: -0.5, y: 0.2 }, [slide]), null);
  });

  it('WiFi 整面扇形都算', () => {
    assert.equal(pickNote({ x: 0.3, y: 0.5 }, [wifi]), 'wifi');
    assert.equal(pickNote({ x: 0.5, y: -0.5 }, [wifi]), null);
  });

  it('疊在一起時小的優先，和先後順序無關', () => {
    assert.equal(pickNote({ x: 0.5, y: 0 }, [tap, hold]), 'tap');
    assert.equal(pickNote({ x: 0.5, y: 0 }, [hold, tap]), 'tap');
    assert.equal(pickNote({ x: 0, y: 0.5 }, [wifi, slide]), 'slide');
    assert.equal(pickNote({ x: 0, y: 0.5 }, [slide, wifi]), 'slide');
  });

  it('同一級選最近的；完全重疊時選畫在上面的', () => {
    const near: PickShape = { ...tap, id: 'near', at: { x: 0.56, y: 0 } };
    assert.equal(pickNote({ x: 0.55, y: 0 }, [near, tap]), 'near');
    assert.equal(pickNote({ x: 0.5, y: 0 }, [tap, { ...tap, id: 'top' }]), 'top');
  });

  it('沒有東西可選', () => {
    assert.equal(pickNote({ x: 0, y: 0 }, []), null);
    assert.equal(pickNote({ x: 0, y: 0 }, [{ id: 'a', kind: 'track', points: [], radius: 1 }]), null);
  });
});
