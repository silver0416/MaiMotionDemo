// 手順檔（*.maimotion-results.zip）：很多張譜算好的手順裝成一個檔，匯入後載入這些譜面就不用再分析。
// zip 裡的 index.json 是目錄，每張譜各一個 JSON（核心存下來的結果，原樣交回核心還原）。
// 欄位說明在 docs/CONTRACT.md「手順檔」。

import type { SolverConfig } from './types';

const PACK_FORMAT = 'maimotion-results';
const PACK_VERSION = 1;
export const PACK_INDEX = 'index.json';

/** 一張譜：內容的代號（核心的 chart_key）和在 zip 裡的檔名。 */
interface PackChart {
  key: string;
  file: string;
}

export interface PackIndex {
  id: string;
  title: string;
  /** 算這些手順的 App 版本、求解的修訂號與參數。 */
  app: string;
  revision: string;
  config: SolverConfig;
  /** 有幾首歌；一首歌有好幾張譜。 */
  songs: number;
  charts: PackChart[];
}

/** 修訂號每一段結尾的數字，例如 `time-limit-17+v3-11` 是 17 和 11；結果會變的時候加一，只增不減。 */
const steps = (revision: string): number[] =>
  revision.split('+').map((part) => Number(/\d+$/.exec(part)?.[0] ?? NaN));

/** 是不是比目前的版本舊；舊版算的不再使用，要重新分析。看不懂的修訂號也當成舊的。 */
export function isOlder(revision: string, current: string): boolean {
  const theirs = steps(revision);
  return steps(current).some((ours, index) => !(theirs[index] >= ours));
}

type Parsed = { ok: true; index: PackIndex } | { ok: false; error: string };

const isText = (value: unknown): value is string => typeof value === 'string';

function isChart(value: unknown): value is PackChart {
  const chart = value as Partial<PackChart> | null;
  return isText(chart?.key) && isText(chart.file);
}

export function parsePackIndex(text: string): Parsed {
  let raw: Record<string, unknown> | null = null;
  try {
    raw = JSON.parse(text) as Record<string, unknown> | null;
  } catch {
    // 下面一起回報。
  }
  if (raw?.format !== PACK_FORMAT) return { ok: false, error: '不是手順檔。' };
  if (typeof raw.version !== 'number' || raw.version > PACK_VERSION) {
    return { ok: false, error: '這份手順檔要用比較新的 MaiMotionDemo 匯入，請先更新。' };
  }
  const { id, title, app, revision, config, songs, charts } = raw;
  if (
    ![id, title, app, revision].every(isText) ||
    typeof songs !== 'number' ||
    !config ||
    !Array.isArray(charts) ||
    !charts.every(isChart)
  ) {
    return { ok: false, error: '目錄的格式不對。' };
  }
  if (charts.length === 0) return { ok: false, error: '裡面沒有譜面。' };
  return { ok: true, index: { id, title, app, revision, config, songs, charts } as PackIndex };
}
