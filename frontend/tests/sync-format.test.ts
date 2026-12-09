// 雲端同步 v1 格式（frontend/src/lib/sync/format.ts）的測試。執行：npm run test:web
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import {
  applyOrganizeFields,
  applyPrefFields,
  applyRecordFields,
  applySettingsFields,
  compareStamps,
  laterStamp,
  mergeFields,
  nextStamp,
  organizeFields,
  prefFields,
  readSyncFile,
  rebaseDraft,
  recordFields,
  settingsFields,
  stampChanges,
  type Fields,
  type Stamp,
} from '../src/lib/sync/format.ts';

/** lib/annotation.ts 的 emptyDraft（測試不能在執行時 import Svelte 那邊的模組）。 */
function emptyDraft() {
  return {
    title: '',
    annotators: [] as string[],
    memo: '',
    notes: {},
    ranges: [],
    groups: [],
    updatedAt: 0,
    branches: [],
    route: [] as string[],
    active: 'main',
    mainColor: '#f0b429',
  };
}

function fieldsOf(values: Record<string, unknown>, at: Stamp): Fields {
  return stampChanges(values, {}, at);
}

describe('時間戳', () => {
  it('同一毫秒內遞增序號，時鐘倒退時仍然比上一個大', () => {
    const a = nextStamp(null, 1000, 'A');
    const b = nextStamp(a, 1000, 'A');
    const c = nextStamp(b, 900, 'A');
    assert.deepEqual(a, [1000, 0, 'A']);
    assert.ok(compareStamps(b, a) > 0);
    assert.ok(compareStamps(c, b) > 0);
    assert.deepEqual(nextStamp(c, 2000, 'A'), [2000, 0, 'A']);
  });

  it('看過別台較新的時間戳後，本機發出的時間戳會比它大', () => {
    const remote: Stamp = [5000, 3, 'B'];
    const clock = laterStamp([1000, 0, 'A'], remote);
    assert.ok(compareStamps(nextStamp(clock, 1200, 'A'), remote) > 0);
  });

  it('毫秒與序號都相同時比裝置 id', () => {
    assert.ok(compareStamps([1, 0, 'A'], [1, 0, 'B']) < 0);
    assert.equal(compareStamps([1, 0, 'A'], [1, 0, 'A']), 0);
  });
});

describe('欄位合併', () => {
  const a = fieldsOf({ x: 1, y: 'a' }, [10, 0, 'A']);
  const b = fieldsOf({ x: 2, z: true }, [20, 0, 'B']);
  const c = stampChanges({ y: 'c' }, a, [30, 0, 'C']);

  it('取時間戳較新的值', () => {
    const merged = mergeFields(a, b);
    assert.deepEqual(merged.x, { v: 2, t: [20, 0, 'B'] });
    assert.deepEqual(merged.y, { v: 'a', t: [10, 0, 'A'] });
  });

  it('順序與重複合併不影響結果', () => {
    assert.deepEqual(mergeFields(a, b), mergeFields(b, a));
    assert.deepEqual(mergeFields(mergeFields(a, b), c), mergeFields(a, mergeFields(b, c)));
    assert.deepEqual(mergeFields(mergeFields(a, b), b), mergeFields(a, b));
  });

  it('沒變的欄位沿用原本的時間戳，變了的換新，消失的寫墓碑', () => {
    const before = fieldsOf({ same: { p: 1, q: [1, 2] }, changed: 1, gone: 'x' }, [10, 0, 'A']);
    const after = stampChanges({ same: { q: [1, 2], p: 1 }, changed: 2, added: 3 }, before, [20, 0, 'A']);
    assert.deepEqual(after.same.t, [10, 0, 'A']);
    assert.deepEqual(after.changed, { v: 2, t: [20, 0, 'A'] });
    assert.deepEqual(after.added, { v: 3, t: [20, 0, 'A'] });
    assert.deepEqual(after.gone, { d: true, t: [20, 0, 'A'] });
    // 墓碑原樣保留，不會重新蓋時間戳。
    assert.deepEqual(stampChanges({}, after, [30, 0, 'A']).gone, after.gone);
  });

  it('刪掉的欄位不會被別台較舊的副本救回來', () => {
    const old = fieldsOf({ x: 1 }, [10, 0, 'B']);
    const deleted = stampChanges({}, fieldsOf({ x: 1 }, [10, 0, 'A']), [20, 0, 'A']);
    assert.deepEqual(mergeFields(old, deleted).x, { d: true, t: [20, 0, 'A'] });
  });
});

describe('譜面紀錄', () => {
  const record = {
    id: 'rec-1',
    createdAt: 100,
    source: '&title=Test\n',
    sourceHash: 'h1',
    name: '練習',
    tags: ['交替'],
    annotation: {
      ...emptyDraft(),
      title: 'Test',
      annotators: ['silver'],
      updatedAt: 500,
      notes: { n1: { key: 'n1', hand: 'L' }, n2: { key: 'n2', hand: 'R' } },
      branches: [{ id: 'b1', name: '分支', parent: 'main', merge: 'main', from: 1, to: 2, memo: '', color: '#5fc98a', notes: {} }],
      route: ['b1'],
      active: 'b1',
      video: { kind: 'local', path: 'C:/v.mp4', title: 'v', offset: 1 },
    },
  };

  it('本機的路線、目前的線與本機影片不進欄位，套回時沿用本機的', () => {
    const fields = recordFields(record as never);
    assert.ok(!('annotation.route' in fields));
    assert.ok(!('annotation.active' in fields));
    assert.ok(!('annotation.video' in fields));
    assert.equal(fields['annotation.note.n1'], record.annotation.notes.n1);
    const back = applyRecordFields(record as never, fieldsOf(fields, [1, 0, 'A']), emptyDraft as never);
    assert.deepEqual(back, record);
  });

  it('本機沒有這筆時從空殼建起來', () => {
    const fields = fieldsOf(recordFields(record as never), [1, 0, 'A']);
    const built = applyRecordFields({ id: 'rec-1' } as never, fields, emptyDraft as never)!;
    assert.equal(built.name, '練習');
    assert.deepEqual(Object.keys(built.annotation!.notes), ['n1', 'n2']);
    assert.deepEqual(built.annotation!.route, []);
    assert.equal(built.annotation!.active, 'main');
    assert.equal(built.annotation!.video, undefined);
  });

  it('兩台各改不同音符，合併後兩邊的修改都在', () => {
    const base = fieldsOf(recordFields(record as never), [1, 0, 'A']);
    const onA = structuredClone(record);
    onA.annotation.notes.n1 = { key: 'n1', hand: 'R' };
    const onB = structuredClone(record);
    onB.annotation.notes.n2 = { key: 'n2', hand: 'L' };
    const a = stampChanges(recordFields(onA as never), base, [10, 0, 'A']);
    const b = stampChanges(recordFields(onB as never), base, [11, 0, 'B']);
    const merged = applyRecordFields(record as never, mergeFields(a, b), emptyDraft as never)!;
    assert.deepEqual(merged.annotation!.notes, { n1: { key: 'n1', hand: 'R' }, n2: { key: 'n2', hand: 'L' } });
  });

  it('分支被別台刪掉時，本機路線裡的它也拿掉', () => {
    const base = fieldsOf(recordFields(record as never), [1, 0, 'A']);
    const withoutBranch = structuredClone(record);
    withoutBranch.annotation.branches = [];
    const b = stampChanges(recordFields(withoutBranch as never), base, [10, 0, 'B']);
    const merged = applyRecordFields(record as never, mergeFields(base, b), emptyDraft as never)!;
    assert.deepEqual(merged.annotation!.branches, []);
    assert.deepEqual(merged.annotation!.route, []);
    assert.equal(merged.annotation!.active, 'main');
  });

  it('整筆刪掉後套回得到 null', () => {
    const base = fieldsOf(recordFields(record as never), [1, 0, 'A']);
    assert.equal(applyRecordFields(record as never, stampChanges({}, base, [10, 0, 'A']), emptyDraft as never), null);
  });

  it('編輯器還沒存的修改疊在同步來的草稿上，其餘換成同步來的', () => {
    const base = structuredClone(record.annotation);
    const mine = structuredClone(base);
    mine.notes.n1 = { key: 'n1', hand: 'R' };
    mine.memo = '我改的';
    mine.route = [];
    const theirs = structuredClone(base);
    theirs.notes.n2 = { key: 'n2', hand: 'L' };
    theirs.memo = '別台改的';
    theirs.title = '別台的標題';
    const out = rebaseDraft(base as never, mine as never, theirs as never, emptyDraft() as never);
    assert.deepEqual(out.notes, { n1: { key: 'n1', hand: 'R' }, n2: { key: 'n2', hand: 'L' } });
    assert.equal(out.memo, '我改的');
    assert.equal(out.title, '別台的標題');
    // 路線與本機影片是編輯器自己的。
    assert.deepEqual(out.route, []);
    assert.deepEqual(out.video, record.annotation.video);
  });

  it('編輯器刪掉的音符不會被同步來的草稿加回來', () => {
    const base = structuredClone(record.annotation);
    const mine = structuredClone(base);
    delete (mine.notes as Record<string, unknown>).n2;
    const out = rebaseDraft(base as never, mine as never, structuredClone(base) as never, emptyDraft() as never);
    assert.deepEqual(Object.keys(out.notes), ['n1']);
  });
});

describe('顯示設定與參數', () => {
  const stored = {
    view: { showNotes: true, zoom: 1.5 },
    config: { beamWidth: 8 },
    firstSeconds: 2,
    lineup: 3,
    viewLineup: 2,
  };

  it('縮放與預設值版號不同步，套回時沿用本機的', () => {
    const fields = settingsFields(stored);
    assert.deepEqual(Object.keys(fields).sort(), ['config.beamWidth', 'firstSeconds', 'view.showNotes']);
    const remote = fieldsOf({ ...fields, 'view.showNotes': false, 'view.zoom': 3 }, [5, 0, 'B']);
    const back = applySettingsFields({ ...stored, view: { ...stored.view, zoom: 0.8 } }, remote);
    assert.deepEqual(back, { ...stored, view: { showNotes: false, zoom: 0.8 } });
  });
});

describe('資料夾與標籤', () => {
  const base = { folders: [{ id: 'f1', name: '常練', createdAt: 1 }], tags: [{ name: 'b', color: '#111' }, { name: 'a', color: '#222' }] };

  it('兩台各加一個資料夾都留下；標籤沿用本機順序，新的排在後面', () => {
    const start = fieldsOf(organizeFields(base), [1, 0, 'A']);
    const a = stampChanges(organizeFields({ ...base, folders: [...base.folders, { id: 'f2', name: 'A 加的', createdAt: 5 }] }), start, [10, 0, 'A']);
    const b = stampChanges(organizeFields({ ...base, tags: [...base.tags, { name: 'c', color: '#333' }] }), start, [11, 0, 'B']);
    const merged = applyOrganizeFields(base, mergeFields(a, b));
    assert.deepEqual(merged.folders.map((folder) => folder.id), ['f1', 'f2']);
    assert.deepEqual(merged.tags.map((tag) => tag.name), ['b', 'a', 'c']);
  });

  it('「兩筆都留」的紀錄跟著同步，兩台各記的都留下', () => {
    const start = fieldsOf(organizeFields(base), [1, 0, 'A']);
    const a = stampChanges(organizeFields({ ...base, distinct: ['r1|r2'] }), start, [10, 0, 'A']);
    const b = stampChanges(organizeFields({ ...base, distinct: ['r3|r4'] }), start, [11, 0, 'B']);
    assert.deepEqual(applyOrganizeFields(base, mergeFields(a, b)).distinct, ['r1|r2', 'r3|r4']);
  });
});

describe('偏好', () => {
  const specs = {
    theme: { key: 'k.theme', shape: 'value' as const },
    align: { key: 'k.align', shape: 'map' as const, localEntry: (entry: string) => entry.includes('file:') },
  };
  const storage: Record<string, string> = {
    'k.theme': '{"appearance":"dark"}',
    'k.align': JSON.stringify({ 'h|yt:abc': { offset: 1 }, 'h|file:C:/v.mp4': { offset: 2 } }),
  };
  const read = (key: string) => storage[key] ?? null;

  it('本機檔案的鍵不同步，套回時保留本機的', () => {
    const fields = prefFields(specs, read);
    assert.deepEqual(Object.keys(fields).sort(), ['pref.align.h|yt:abc', 'pref.theme']);
    const remote = fieldsOf({ 'pref.theme': '{"appearance":"light"}', 'pref.align.h|yt:xyz': { offset: 3 } }, [5, 0, 'B']);
    const written = applyPrefFields(specs, remote, read);
    assert.equal(written['k.theme'], '{"appearance":"light"}');
    assert.deepEqual(JSON.parse(written['k.align']!), { 'h|file:C:/v.mp4': { offset: 2 }, 'h|yt:xyz': { offset: 3 } });
  });
});

describe('雲端上的檔案', () => {
  it('比這一版新的格式回傳 newer，壞掉的回傳 null', () => {
    assert.equal(readSyncFile('{"schema":2,"device":"A","kind":"record","fields":{}}'), 'newer');
    assert.equal(readSyncFile('not json'), null);
    assert.equal(readSyncFile('{"schema":1,"device":"A","kind":"other","fields":{}}'), null);
  });

  it('時間戳格式不對的欄位略過', () => {
    const file = readSyncFile(
      JSON.stringify({ schema: 1, device: 'A', kind: 'prefs', fields: { ok: { v: 1, t: [1, 0, 'A'] }, bad: { v: 1, t: 'x' }, gone: { d: true, t: [2, 0, 'A'] } } }),
    );
    assert.ok(file && file !== 'newer');
    assert.deepEqual(Object.keys(file.fields).sort(), ['gone', 'ok']);
  });
});
