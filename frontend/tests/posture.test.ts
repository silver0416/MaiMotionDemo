// 姿勢取樣（frontend/src/lib/posture.ts）的測試。執行：npm run test:web
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import { elbowRail, samplePosture } from '../src/lib/posture.ts';
import type { Posture } from '../src/lib/types.ts';

const posture: Posture = {
  startSeconds: -1,
  stepSeconds: 0.5,
  shoulderHalf: 0.55,
  upperArm: 0.75,
  elbowMinDegrees: -15,
  elbowMaxDegrees: 125,
  samples: [
    [0, 2.2, 0, -1.2, 1.8, 10, 1.2, 1.8, -10],
    [-0.4, 2.2, 0, -1.6, 1.7, 20, 0.8, 1.9, -30],
    [-0.4, 2.2, 0, -1.6, 1.7, 20, 0.8, 1.9, -30],
  ],
};

describe('samplePosture', () => {
  it('取樣點上直接是那一列，肩膀在身體兩側', () => {
    const at = samplePosture(posture, -0.5)!;
    assert.deepEqual(at.body, { x: -0.4, y: 2.2 });
    assert.deepEqual(at.left.elbow, { x: -1.6, y: 1.7 });
    assert.equal(at.left.handDegrees, 20);
    assert.equal(at.right.handDegrees, -30);
    assert.ok(Math.abs(at.left.shoulder.x - -0.95) < 1e-9);
    assert.ok(Math.abs(at.right.shoulder.x - 0.15) < 1e-9);
  });

  it('兩個取樣之間線性內插', () => {
    const at = samplePosture(posture, -0.75)!;
    assert.ok(Math.abs(at.body.x - -0.2) < 1e-9);
    assert.ok(Math.abs(at.left.handDegrees - 15) < 1e-9);
    assert.ok(Math.abs(at.right.elbow.x - 1.0) < 1e-9);
  });

  it('時間在範圍外時停在頭尾，同一個時間永遠得到同一個姿勢', () => {
    assert.deepEqual(samplePosture(posture, -5), samplePosture(posture, -1));
    assert.deepEqual(samplePosture(posture, 99), samplePosture(posture, 0));
    assert.deepEqual(samplePosture(posture, -0.3), samplePosture(posture, -0.3));
  });

  it('沒有取樣時回傳 null', () => {
    assert.equal(samplePosture({ ...posture, samples: [] }, 0), null);
  });
});

describe('上半身傾斜', () => {
  it('肩膀連線跟著傾斜角轉，左右肩膀到中心一樣遠', () => {
    const tilted: Posture = { ...posture, samples: [[-0.5, 2.3, -30, -1.6, 1.7, 0, 0.8, 1.9, 0]] };
    const at = samplePosture(tilted, 0)!;
    assert.equal(at.tiltDegrees, -30);
    // 往左傾：左肩比較低（y 比較大）、右肩比較高。
    assert.ok(at.left.shoulder.y > at.body.y && at.right.shoulder.y < at.body.y);
    for (const shoulder of [at.left.shoulder, at.right.shoulder]) {
      assert.ok(Math.abs(Math.hypot(shoulder.x - at.body.x, shoulder.y - at.body.y) - 0.55) < 1e-9);
    }
    // 軌道也跟著轉：同一個相對角度的點，等於沒傾斜時的點繞肩膀轉 -30 度。
    const flat = elbowRail(posture, 'L', at.left.shoulder, 0, 4)[2];
    const turned = elbowRail(posture, 'L', at.left.shoulder, -30, 4)[2];
    const dx = flat.x - at.left.shoulder.x;
    const dy = flat.y - at.left.shoulder.y;
    const angle = (-30 * Math.PI) / 180;
    assert.ok(Math.abs(turned.x - (at.left.shoulder.x + dx * Math.cos(angle) - dy * Math.sin(angle))) < 1e-9);
    assert.ok(Math.abs(turned.y - (at.left.shoulder.y + dx * Math.sin(angle) + dy * Math.cos(angle))) < 1e-9);
  });
});

describe('elbowRail', () => {
  it('軌道上的點到肩膀都是上臂長，左右手往相反方向張開', () => {
    const shoulder = { x: -0.55, y: 2.2 };
    const left = elbowRail(posture, 'L', shoulder, 0, 8);
    assert.equal(left.length, 9);
    for (const point of left) {
      assert.ok(Math.abs(Math.hypot(point.x - shoulder.x, point.y - shoulder.y) - 0.75) < 1e-9);
    }
    const right = elbowRail(posture, 'R', { x: 0.55, y: 2.2 }, 0, 8);
    // 最外側那一端：左手在肩膀左邊，右手在肩膀右邊。
    assert.ok(left[8].x < shoulder.x);
    assert.ok(right[8].x > 0.55);
    assert.ok(Math.abs(left[8].x + right[8].x) < 1e-9);
  });
});
