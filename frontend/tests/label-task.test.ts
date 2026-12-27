// 標記指示檔（frontend/src/lib/labelTask.ts）的測試。執行：npm run test:web
import assert from 'node:assert/strict';
import { registerHooks } from 'node:module';
import { describe, it } from 'node:test';
import type { NoteAnnotation } from '../src/lib/types.ts';

// labelTask.ts 和它用到的檔案照 Vite 的寫法引用（不帶副檔名），在 Node 裡直接跑時補上 .ts。
registerHooks({
  resolve: (specifier, context, next) =>
    next(/^\.{1,2}\/[^.]+$/.test(specifier) ? `${specifier}.ts` : specifier, context),
});
const { countItem, isTaskText, itemName, nextUnfinished, parseTask, searchLevel, splitTaskStep, sumCounts } =
  await import('../src/lib/labelTask.ts');

const item = (over: object = {}) => ({
  title: '曲 A',
  level: 'MASTER 13',
  sha256: 'aaa',
  source: '(120){4}1,2,E',
  sections: [['0.000|tap|1:hand', '0.500|tap|2:hand']],
  ...over,
});
const file = (over: object = {}) =>
  JSON.stringify({ format: 'maimotion-label-task', version: 1, id: 't1', title: '第一批', items: [item()], ...over });

function parsed(input: string) {
  const result = parseTask(input);
  assert.ok(result.ok, result.ok ? '' : result.error);
  return result;
}

describe('標記指示檔', () => {
  it('只有格式名稱對的才算指示檔', () => {
    assert.equal(isTaskText(file()), true);
    assert.equal(isTaskText('{"format":"maimotion-hand-annotation-bundle"}'), false);
    assert.equal(isTaskText('{"memo":"maimotion-label-task"}'), false);
    assert.equal(isTaskText('maimotion-label-task 不是 JSON'), false);
  });

  it('讀出曲目與要標的步驟', () => {
    const { task, errors } = parsed(file());
    assert.deepEqual(errors, []);
    assert.equal(task.id, 't1');
    assert.equal(task.title, '第一批');
    assert.deepEqual(task.items[0], item());
    assert.equal(itemName(task.items[0]), '曲 A（MASTER 13）');
    assert.equal(itemName({ ...task.items[0], level: '' }), '曲 A');
  });

  it('步驟名稱從最後一個冒號切開', () => {
    assert.deepEqual(splitTaskStep('1.250|slide|1-5#2:track'), { key: '1.250|slide|1-5#2', part: 'track' });
    assert.equal(splitTaskStep('1.250|tap|1'), null);
    assert.equal(splitTaskStep('1.250|tap|1:foot'), null);
    assert.equal(splitTaskStep(':hand'), null);
  });

  it('格式不對或重複的步驟拿掉，有問題的曲目略過並說明', () => {
    const { task, errors } = parsed(
      file({
        items: [
          item({ sections: [['0.000|tap|1:hand', '壞掉', 3], [], ['0.000|tap|1:hand'], '不是陣列'] }),
          item({ title: '曲 B', sha256: 'bbb', source: ' ' }),
          item({ title: '曲 C', sha256: 'ccc', sections: [['壞掉']] }),
          item({ title: '曲 D' }),
        ],
      }),
    );
    assert.deepEqual(
      task.items.map((entry) => entry.sections),
      [[['0.000|tap|1:hand']]],
    );
    assert.deepEqual(
      errors.map((line) => line.split('：')[0]),
      ['曲 B', '曲 C', '曲 D'],
    );
  });

  it('版本不認得、沒有編號或沒有能用的曲目時不收', () => {
    for (const input of [
      '壞掉',
      file({ version: 2 }),
      file({ id: '' }),
      file({ items: [] }),
      file({ items: [item({ source: '' })] }),
    ]) {
      assert.equal(parseTask(input).ok, false, input);
    }
  });

  it('一處裡每一步都由人標了才算標完', () => {
    const { task } = parsed(
      file({ items: [item({ sections: [['a:hand', 'a:track'], ['b:hand'], ['c:track']] })] }),
    );
    const [entry] = task.items;
    const notes: Record<string, NoteAnnotation> = {};
    const count = () => countItem(entry, notes);
    assert.deepEqual(countItem(entry, undefined), { done: 0, total: 3 });
    notes.a = { key: 'a', hand: 'L' };
    assert.deepEqual(count(), { done: 0, total: 3 });
    notes.a = { key: 'a', hand: 'L', track: 'R', prefilled: true, prefilledPart: 'track' };
    assert.deepEqual(count(), { done: 0, total: 3 });
    notes.a = { key: 'a', hand: 'L', track: 'R' };
    notes.b = { key: 'b', confidence: 'unsure' };
    assert.deepEqual(count(), { done: 1, total: 3 });
    notes.b = { key: 'b', hand: 'R', confidence: 'unsure' };
    notes.c = { key: 'c', track: 'LR' };
    assert.deepEqual(count(), { done: 3, total: 3 });
    assert.deepEqual(sumCounts([count(), { done: 1, total: 4 }]), { done: 4, total: 7 });
  });

  it('找影片的難度和 Wiki 譜面的寫法一樣，不帶等級數字', () => {
    const level = (text: string) => searchLevel(item({ level: text }));
    assert.equal(level('DX MASTER 13+'), 'でらっくす譜面 MASTER');
    assert.equal(level('Standard Re:MASTER 14'), 'Standard Re:MASTER');
    assert.equal(level('MASTER'), 'MASTER');
    assert.equal(level(''), '');
  });

  it('下一首跳過標完的，到底再從頭找，都標完就沒有', () => {
    const counts = [
      { done: 0, total: 2 },
      { done: 2, total: 2 },
      { done: 1, total: 2 },
    ];
    assert.equal(nextUnfinished(counts, 0), 2);
    assert.equal(nextUnfinished(counts, 2), 0);
    assert.equal(nextUnfinished([counts[1], counts[2]], 1), 1);
    assert.equal(nextUnfinished([counts[1], counts[1]], 0), null);
    // 還沒開過任何一首（-1）時從第一首找起。
    assert.equal(nextUnfinished(counts, -1), 0);
  });
});
