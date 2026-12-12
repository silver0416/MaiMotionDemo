// 手套內八角度（frontend/src/lib/glove.ts）的測試。執行：npm run test:web
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import { frontArc, gloveAngle } from '../src/lib/glove.ts';

describe('gloveAngle', () => {
  it('兩手在盤面中央都是內八：左手順時針、右手逆時針', () => {
    assert.equal(gloveAngle('L', { x: 0, y: 0 }), 14);
    assert.equal(gloveAngle('R', { x: 0, y: 0 }), -14);
  });

  it('左右對稱：鏡射的位置得到相反的角度', () => {
    for (const point of [{ x: 0.4, y: -0.3 }, { x: -0.8, y: 0.5 }, { x: 0.1, y: 0.9 }]) {
      assert.equal(gloveAngle('L', point), -gloveAngle('R', { x: -point.x, y: point.y }));
    }
  });

  it('伸到另一側轉得比較多，伸到自己那一側轉得比較少', () => {
    assert.ok(gloveAngle('L', { x: 0.6, y: 0 }) > gloveAngle('L', { x: 0, y: 0 }));
    assert.ok(gloveAngle('L', { x: -0.6, y: 0 }) < gloveAngle('L', { x: 0, y: 0 }));
    assert.ok(gloveAngle('R', { x: -0.6, y: 0 }) < gloveAngle('R', { x: 0, y: 0 }));
  });

  it('靠近玩家（盤面下方）轉得比較多', () => {
    assert.ok(gloveAngle('L', { x: 0, y: 0.7 }) > gloveAngle('L', { x: 0, y: -0.7 }));
  });

  it('整個盤面上都維持內八，不會變成外八或橫過來', () => {
    for (let x = -1.2; x <= 1.2; x += 0.2) {
      for (let y = -1.2; y <= 1.2; y += 0.2) {
        const left = gloveAngle('L', { x, y });
        const right = gloveAngle('R', { x, y });
        assert.ok(left >= 4 && left <= 32, `L ${x},${y} → ${left}`);
        assert.ok(right <= -4 && right >= -32, `R ${x},${y} → ${right}`);
      }
    }
  });
});

describe('frontArc', () => {
  it('是手指那一側的四分之一圈：兩端在左上與右上 45 度、到原點的距離等於半徑', () => {
    const match = /^M(-?[\d.]+) (-?[\d.]+)A([\d.]+) ([\d.]+) 0 0 1 (-?[\d.]+) (-?[\d.]+)$/.exec(frontArc(40));
    assert.ok(match);
    const [x1, y1, rx, ry, x2, y2] = match.slice(1).map(Number);
    assert.equal(rx, 40);
    assert.equal(ry, 40);
    // 左右對稱、都在上半（y 向下，所以是負的）。
    assert.equal(x1, -x2);
    assert.equal(y1, y2);
    assert.ok(x1 < 0 && y1 < 0);
    assert.equal(x1, y1);
    assert.ok(Math.abs(Math.hypot(x1, y1) - 40) < 0.02);
  });
});
