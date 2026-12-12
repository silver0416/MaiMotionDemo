// 姿勢（身體、手肘、手掌方向）的取樣。
// 資料一律來自 Rust 的 solution.posture（src/posture.rs）；前端只在兩個取樣之間做線性內插，
// 不自己推算身體或手臂，也不拿它改變任何判定。

import type { Hand, Point, Posture } from './types';

export interface ArmSample {
  /** 肩膀與手肘的盤面座標。 */
  shoulder: Point;
  elbow: Point;
  /** 手掌（指尖）的方向：從正上方起、順時針為正的度數。 */
  handDegrees: number;
}

export interface PostureSample {
  /** 肩膀中心。 */
  body: Point;
  /** 身體的朝向（度，順時針為正；面向圓心，所以靠到左邊時為正）；肩膀連線與手肘軌道都跟著轉。 */
  tiltDegrees: number;
  left: ArmSample;
  right: ArmSample;
}

/**
 * 某一刻的姿勢。只跟時間有關，所以跳到同一秒一定得到同一個姿勢；
 * 時間在資料範圍外時停在頭尾。沒有取樣（空的資料）回傳 null。
 */
export function samplePosture(posture: Posture, time: number): PostureSample | null {
  const rows = posture.samples;
  if (rows.length === 0 || !(posture.stepSeconds > 0)) return null;
  const position = Math.min(Math.max((time - posture.startSeconds) / posture.stepSeconds, 0), rows.length - 1);
  const index = Math.min(Math.floor(position), rows.length - 1);
  const next = Math.min(index + 1, rows.length - 1);
  const ratio = position - index;
  const a = rows[index];
  const b = rows[next];
  const at = (column: number) => a[column] + (b[column] - a[column]) * ratio;
  const body = { x: at(0), y: at(1) };
  const tiltDegrees = at(2);
  const tilt = (tiltDegrees * Math.PI) / 180;
  const across = { x: posture.shoulderHalf * Math.cos(tilt), y: posture.shoulderHalf * Math.sin(tilt) };
  return {
    body,
    tiltDegrees,
    left: {
      shoulder: { x: body.x - across.x, y: body.y - across.y },
      elbow: { x: at(3), y: at(4) },
      handDegrees: at(5),
    },
    right: {
      shoulder: { x: body.x + across.x, y: body.y + across.y },
      elbow: { x: at(6), y: at(7) },
      handDegrees: at(8),
    },
  };
}

/** 手肘軌道（以肩膀為圓心的一段弧）上的點，從合法範圍的一端到另一端。 */
export function elbowRail(
  posture: Posture,
  hand: Hand,
  shoulder: Point,
  tiltDegrees: number,
  steps = 32,
): Point[] {
  const side = hand === 'L' ? -1 : 1;
  const points: Point[] = [];
  for (let i = 0; i <= steps; i += 1) {
    const outward = posture.elbowMinDegrees + ((posture.elbowMaxDegrees - posture.elbowMinDegrees) * i) / steps;
    const bearing = ((tiltDegrees + side * outward) * Math.PI) / 180;
    points.push({
      x: shoulder.x + posture.upperArm * Math.sin(bearing),
      y: shoulder.y - posture.upperArm * Math.cos(bearing),
    });
  }
  return points;
}
