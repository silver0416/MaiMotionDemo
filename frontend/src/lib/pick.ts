import type { Point } from './types';

/*
 * 盤面上點一下選到哪顆音符。
 * 音符的圖形中間是空的、Slide 的箭頭之間有空隙，手的標記又常常正好蓋在音符上，
 * 只靠瀏覽器判斷「點到哪個圖形」會點不到；沒有直接點到音符的圖形時，改用這裡的幾何判斷。
 * 座標與長度都是盤面單位（圓心 0,0、鍵位半徑 1），只看畫面上現在的樣子，和判定無關。
 */

/** 可以點的範圍。一顆音符可以有好幾個（例如 Slide 的星星與軌道）。 */
export type PickShape =
  /** Tap、星星、Touch：一個圓。 */
  | { id: string; kind: 'spot'; at: Point; radius: number }
  /** Hold：頭到尾的長條，兩端是半圓。 */
  | { id: string; kind: 'bar'; from: Point; to: Point; radius: number }
  /** Slide 的軌道：沿著折線的一條帶子。 */
  | { id: string; kind: 'track'; points: Point[]; radius: number }
  /** WiFi 的軌道：整面扇形。 */
  | { id: string; kind: 'fan'; outline: Point[] };

/** 小的優先：同一個位置上，星星與 Tap 先於 Hold，Hold 先於軌道。 */
const RANK: Record<PickShape['kind'], number> = { spot: 0, bar: 1, track: 2, fan: 3 };

/**
 * 點在 point 上會選到的音符；什麼都沒點到回傳 null。
 * 同一級裡選離中心（中線）最近的；一樣近時選後面的，也就是畫在上面的那顆。
 */
export function pickNote(point: Point, shapes: PickShape[]): string | null {
  let best: { id: string; rank: number; distance: number } | null = null;
  for (const shape of shapes) {
    const distance = reach(point, shape);
    if (distance === null) continue;
    const rank = RANK[shape.kind];
    if (!best || rank < best.rank || (rank === best.rank && distance <= best.distance)) {
      best = { id: shape.id, rank, distance };
    }
  }
  return best?.id ?? null;
}

/** 點到中心（中線）的距離；在範圍外是 null。 */
function reach(point: Point, shape: PickShape): number | null {
  switch (shape.kind) {
    case 'spot':
      return within(Math.hypot(point.x - shape.at.x, point.y - shape.at.y), shape.radius);
    case 'bar':
      return within(segmentDistance(point, shape.from, shape.to), shape.radius);
    case 'track': {
      let nearest = Infinity;
      for (let i = 1; i < shape.points.length; i += 1) {
        nearest = Math.min(nearest, segmentDistance(point, shape.points[i - 1], shape.points[i]));
      }
      return within(nearest, shape.radius);
    }
    case 'fan':
      return inside(point, shape.outline) ? 0 : null;
  }
}

function within(distance: number, radius: number): number | null {
  return distance <= radius ? distance : null;
}

/** 點到線段的最短距離；兩端重合時就是到那一點的距離。 */
function segmentDistance(p: Point, a: Point, b: Point): number {
  const dx = b.x - a.x;
  const dy = b.y - a.y;
  const size = dx * dx + dy * dy;
  const k = size > 0 ? Math.min(1, Math.max(0, ((p.x - a.x) * dx + (p.y - a.y) * dy) / size)) : 0;
  return Math.hypot(p.x - a.x - dx * k, p.y - a.y - dy * k);
}

/** 點是否在多邊形裡面（射線法）。 */
function inside(p: Point, outline: Point[]): boolean {
  let hit = false;
  for (let i = 0, j = outline.length - 1; i < outline.length; j = i, i += 1) {
    const a = outline[i];
    const b = outline[j];
    if (a.y > p.y !== b.y > p.y && p.x < ((b.x - a.x) * (p.y - a.y)) / (b.y - a.y) + a.x) hit = !hit;
  }
  return hit;
}
