// 手順檔：很多張譜算好的手順。匯入後譜面清單不會多出東西；載入譜面時（搜尋、開啟紀錄、拖進譜面檔）
// session 先來這裡找，有同一張譜就直接顯示，不用再分析。檔案整個存在本機的 maimotion-results 資料庫，
// 格式見 lib/resultPack.ts。

import { chartKey } from '../lib/api';
import { DEFAULT_DRAFT, configEquals, projectConfig } from '../lib/contract';
import { STORE_RESULTS, dbDelete, dbGetAll, dbPut } from '../lib/db';
import { PACK_INDEX, isOlder, parsePackIndex, type PackIndex } from '../lib/resultPack';
import type { SolverConfig } from '../lib/types';
import { zipEntries, zipText, type ZipEntry } from '../lib/zip';

export interface ResultPack extends PackIndex {
  addedAt: number;
  file: Blob;
}

/** 拖進來或選的檔案是不是手順檔（zip）；其他匯入的檔案都是文字檔。 */
export function isPackFile(file: File): boolean {
  return /\.zip$/i.test(file.name);
}

/** 這份手順是不是用同樣的參數算的。算的時候還沒有的參數，當成目前的預設值。 */
export function sameConfig(pack: PackIndex, config: SolverConfig): boolean {
  return configEquals({ ...projectConfig(DEFAULT_DRAFT), ...pack.config }, config);
}

class ResultPacks {
  /** 匯入的手順檔，新的在前；同一張譜好幾份都有時用新的。 */
  packs = $state.raw<readonly ResultPack[]>([]);
  /** 每一份：譜面的代號 → 在 zip 裡的位置。用到才讀。 */
  #places = new Map<ResultPack, Promise<Map<string, ZipEntry>>>();
  #ready: Promise<void>;

  constructor() {
    this.#ready = dbGetAll<ResultPack>(STORE_RESULTS).then((packs) => {
      this.packs = (packs ?? []).sort((a, b) => b.addedAt - a.addedAt);
    });
  }

  /**
   * 匯入手順檔；同一份再匯入一次就換成新的。errors 是不能用的檔案（包含比 current 這個修訂號舊的），
   * saved 是存進了資料庫、下次打開還在。
   */
  async add(
    files: readonly File[],
    current: string,
  ): Promise<{ added: { pack: ResultPack; saved: boolean }[]; errors: string[] }> {
    await this.#ready;
    const added: { pack: ResultPack; saved: boolean }[] = [];
    const errors: string[] = [];
    for (const file of files) {
      try {
        const index = (await zipEntries(file)).get(PACK_INDEX);
        const parsed = parsePackIndex(index ? await zipText(file, index) : '');
        if (!parsed.ok) throw new Error(parsed.error);
        const { app, revision } = parsed.index;
        if (isOlder(revision, current)) throw new Error(`這是 v${app} 算的，已經過期，請改用新的手順檔。`);
        const pack: ResultPack = { ...parsed.index, addedAt: Date.now(), file };
        this.packs = [pack, ...this.packs.filter((other) => other.id !== pack.id)];
        added.push({ pack, saved: await dbPut(STORE_RESULTS, pack) });
      } catch (error) {
        errors.push(`${file.name}：${error instanceof Error ? error.message : String(error)}`);
      }
    }
    return { added, errors };
  }

  /** 這張譜用這組參數算好的結果（核心存下來的原樣）；沒有、或只有比 current 這個修訂號舊的時是 null。 */
  async find(
    source: string,
    config: SolverConfig,
    current: string,
  ): Promise<{ pack: ResultPack; result: unknown } | null> {
    await this.#ready;
    const packs = this.packs.filter((pack) => !isOlder(pack.revision, current) && sameConfig(pack, config));
    const key = packs.length > 0 ? await chartKey(source) : null;
    if (!key) return null;
    for (const pack of packs) {
      const place = (await this.#placesIn(pack)).get(key);
      if (place) return { pack, result: JSON.parse(await zipText(pack.file, place)) };
    }
    return null;
  }

  #placesIn(pack: ResultPack): Promise<Map<string, ZipEntry>> {
    let places = this.#places.get(pack);
    if (!places) {
      places = zipEntries(pack.file).then((entries) => {
        const found = pack.charts.flatMap(({ key, file }) => {
          const entry = entries.get(file);
          return entry ? [[key, entry] as const] : [];
        });
        return new Map(found);
      });
      this.#places.set(pack, places);
    }
    return places;
  }

  async remove(pack: ResultPack): Promise<void> {
    this.packs = this.packs.filter((other) => other !== pack);
    this.#places.delete(pack);
    await dbDelete(STORE_RESULTS, pack.id);
  }

  /** 清除使用者資料後呼叫。 */
  reset(): void {
    this.packs = [];
    this.#places.clear();
  }
}

export const resultPacks = new ResultPacks();
