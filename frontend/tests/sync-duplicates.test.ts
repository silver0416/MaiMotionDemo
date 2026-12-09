// 重複紀錄與同名資料夾（frontend/src/lib/sync/duplicates.ts）的測試。執行：npm run test:web
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import {
  duplicateFolders,
  findDuplicates,
  mergeDuplicate,
  pairKey,
  settleDuplicates,
  survivor,
  type FindOptions,
} from '../src/lib/sync/duplicates.ts';

function draft(notes: Record<string, unknown> = {}, extra: Record<string, unknown> = {}) {
  return {
    title: '',
    annotators: [] as string[],
    memo: '',
    notes,
    ranges: [],
    groups: [],
    updatedAt: 0,
    branches: [] as { id: string }[],
    route: [] as string[],
    active: 'main',
    mainColor: '#f0b429',
    ...extra,
  };
}

function record(id: string, createdAt: number, extra: Record<string, unknown> = {}) {
  return { id, createdAt, source: '&title=X\n', sourceHash: 'h1', ...extra } as never;
}

/** A 開頭的紀錄是 A 台建的，B 開頭的是 B 台建的。 */
const options: FindOptions = { crossDevice: (a, b) => a.id[0] !== b.id[0], distinct: new Set() };

describe('找重複的紀錄', () => {
  it('原文相同就是同一首；留建立時間較早的那筆', () => {
    const pairs = findDuplicates([record('B1', 200), record('A1', 100)], options);
    assert.equal(pairs.length, 1);
    assert.equal(pairs[0].keep.id, 'A1');
    assert.equal(pairs[0].drop.id, 'B1');
    assert.equal(pairs[0].kind, 'auto');
  });

  it('原文不同但來源相同也算；名稱相同不算', () => {
    const wiki = { pageId: 1, chartType: 'deluxe', difficulty: 'master', title: 'X', level: '13', pageUrl: '' };
    const pairs = findDuplicates(
      [
        record('A1', 1, { wiki }),
        record('B1', 2, { sourceHash: 'h2', wiki }),
        record('A2', 3, { sourceHash: 'h3', name: '同名' }),
        record('B2', 4, { sourceHash: 'h4', name: '同名' }),
      ],
      options,
    );
    assert.deepEqual(
      pairs.map((pair) => pair.key),
      [pairKey('A1', 'B1')],
    );
  });

  it('同一台自己建的兩筆、或選過兩筆都留的不算', () => {
    assert.equal(findDuplicates([record('A1', 1), record('A2', 2)], options).length, 0);
    const distinct = new Set([pairKey('A1', 'B1')]);
    assert.equal(findDuplicates([record('A1', 1), record('B1', 2)], { ...options, distinct }).length, 0);
  });

  it('只有一邊標過直接合併，以標過的那筆為主', () => {
    const [pair] = findDuplicates(
      [record('A1', 1), record('B1', 2, { annotation: draft({ n1: { hand: 'L' } }) })],
      options,
    );
    assert.equal(pair.kind, 'auto');
    assert.equal(pair.prefer, 'drop');
  });

  it('兩邊都標過而且不一樣要問，並數出標得不一樣的音符', () => {
    const [pair] = findDuplicates(
      [
        record('A1', 1, { annotation: draft({ n1: { hand: 'L' }, n2: { hand: 'R' } }) }),
        record('B1', 2, { annotation: draft({ n1: { hand: 'R' }, n3: { hand: 'L' } }) }),
      ],
      options,
    );
    assert.equal(pair.kind, 'ask');
    assert.equal(pair.reason, 'both-annotated');
    assert.equal(pair.conflicts, 1);
  });

  it('兩邊標的一模一樣不用問', () => {
    const same = draft({ n1: { hand: 'L' } });
    const [pair] = findDuplicates(
      [record('A1', 1, { annotation: same }), record('B1', 2, { annotation: { ...same, updatedAt: 9 } })],
      options,
    );
    assert.equal(pair.kind, 'auto');
  });

  it('原文不同、兩邊都標過要問；只有一邊標過就留那一邊的原文', () => {
    const majdata = { id: 'm1', title: 'X', artist: '', designer: '', uploader: '', levels: [] };
    const ask = findDuplicates(
      [
        record('A1', 1, { majdata, annotation: draft({ n1: { hand: 'L' } }) }),
        record('B1', 2, { majdata, sourceHash: 'h2', annotation: draft({ n1: { hand: 'L' } }) }),
      ],
      options,
    );
    assert.equal(ask[0].reason, 'different-source');
    const auto = findDuplicates(
      [record('A1', 1, { majdata }), record('B1', 2, { majdata, sourceHash: 'h2', markers: [{ id: 'm', time: 1, label: 'x' }] })],
      options,
    );
    assert.equal(auto[0].kind, 'auto');
    assert.equal(auto[0].prefer, 'drop');
  });

  it('兩台各自判斷都留同一筆', () => {
    const a = record('B9', 100);
    const b = record('A9', 100);
    assert.equal(survivor(a, b)[0], survivor(b, a)[0]);
  });
});

describe('合併重複的紀錄', () => {
  const keep = record('A1', 1, {
    name: '我的名字',
    tags: ['交替'],
    markers: [{ id: 'k', time: 1, label: '起' }],
    annotation: draft({ n1: { hand: 'L' }, n2: { hand: 'R' } }, { memo: 'A 的備註', annotators: ['A'], route: ['b1'], branches: [{ id: 'b1' }] }),
  });
  const drop = record('B1', 2, {
    folder: 'f1',
    tags: ['練習'],
    markers: [{ id: 'd', time: 1, label: '起' }, { id: 'd2', time: 2, label: '中' }],
    annotation: draft({ n1: { hand: 'R' }, n3: { hand: 'L' } }, { memo: '', annotators: ['B'], branches: [{ id: 'b2' }] }),
  });

  it('合併：兩邊的音符、分支、標註者、時間軸標籤、標籤都在，衝突用選的那一邊', () => {
    const out = mergeDuplicate(keep, drop, { kind: 'merge', prefer: 'drop' });
    assert.equal(out.id, 'A1');
    assert.equal(out.createdAt, 1);
    assert.deepEqual(out.annotation!.notes, { n1: { hand: 'R' }, n2: { hand: 'R' }, n3: { hand: 'L' } });
    assert.deepEqual(
      out.annotation!.branches.map((branch) => branch.id),
      ['b2', 'b1'],
    );
    assert.deepEqual(out.annotation!.annotators.sort(), ['A', 'B']);
    // drop 的備註是空的，用 keep 的。
    assert.equal(out.annotation!.memo, 'A 的備註');
    assert.deepEqual(
      out.markers!.map((marker) => marker.label),
      ['起', '中'],
    );
    assert.deepEqual(out.tags, ['練習', '交替']);
    assert.equal(out.folder, 'f1');
    assert.equal(out.name, '我的名字');
  });

  it('只留一邊：標註與時間軸標籤只用那一邊的，留下的仍是較早那筆的 id', () => {
    const out = mergeDuplicate(keep, drop, { kind: 'use', side: 'drop' });
    assert.equal(out.id, 'A1');
    assert.deepEqual(out.annotation!.notes, { n1: { hand: 'R' }, n3: { hand: 'L' } });
    assert.equal(out.markers!.length, 2);
  });

  it('原文不同時就算選合併，標註也只用選的那一邊（音符對不上另一份原文）', () => {
    const other = { ...drop, sourceHash: 'h2', source: '&title=Y\n' };
    const out = mergeDuplicate(keep, other as never, { kind: 'merge', prefer: 'drop' });
    assert.equal(out.sourceHash, 'h2');
    assert.deepEqual(Object.keys(out.annotation!.notes), ['n1', 'n3']);
  });
});

describe('整理重複的紀錄', () => {
  it('三筆重複時一次併一對再重找：另外兩筆標得不一樣就要問，不會直接蓋掉', () => {
    let list = [
      record('A1', 1),
      record('B1', 2, { annotation: draft({ n1: { hand: 'L' } }) }),
      record('C1', 3, { annotation: draft({ n1: { hand: 'R' } }) }),
    ] as { id: string }[];
    const anyDevice: FindOptions = { crossDevice: (a, b) => a.id[0] !== b.id[0], distinct: new Set() };
    const asks = settleDuplicates(
      () => findDuplicates(list as never, anyDevice),
      (pair) => {
        const merged = mergeDuplicate(pair.keep, pair.drop, { kind: 'merge', prefer: pair.prefer });
        list = list.filter((item) => item.id !== pair.drop.id).map((item) => (item.id === merged.id ? merged : item));
        return true;
      },
    );
    assert.equal(asks.length, 1);
    assert.equal(asks[0].reason, 'both-annotated');
    assert.equal(list.length, 2);
    const kept = list.find((item) => item.id === 'A1') as { annotation: { notes: Record<string, unknown> } };
    assert.deepEqual(kept.annotation.notes, { n1: { hand: 'L' } });
  });
});

describe('同名資料夾', () => {
  it('留建立時間較早的', () => {
    const out = duplicateFolders([
      { id: 'b', name: '常練', createdAt: 20 },
      { id: 'x', name: '其他', createdAt: 5 },
      { id: 'a', name: '常練', createdAt: 10 },
      { id: 'c', name: '常練', createdAt: 30 },
    ]);
    assert.deepEqual(
      out.map(({ keep, drop }) => `${keep.id}<${drop.id}`),
      ['a<b', 'a<c'],
    );
  });
});
