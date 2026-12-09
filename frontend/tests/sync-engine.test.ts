// 同步引擎一輪（frontend/src/lib/sync/engine.ts）的測試：兩台假裝置透過記憶體雲端同步。執行：npm run test:web
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import {
  MemoryBackend,
  newState,
  syncOnce,
  type Conflict,
  type LocalSide,
  type StateStore,
  type SyncBackend,
  UNKNOWN_TIME,
  chooseFirstSync,
} from '../src/lib/sync/engine.ts';
import { liveValues } from '../src/lib/sync/format.ts';

/** 假裝置：本機資料直接是「物件 → 欄位值」，套回時整份換掉。 */
/** ask：第一次同步時要問的欄位（本機與雲端都有、值又不同才問）。 */
function device(name: string, cloud: SyncBackend, joined = 1, ask: string[] = []) {
  const data = new Map<string, Record<string, unknown>>();
  const sources = new Map<string, string>();
  const conflicts: Conflict[] = [];
  const local: LocalSide = {
    objects: async () => [...data.keys()],
    read: async (object) => data.get(object) ?? null,
    source: async (hash) => sources.get(hash) ?? null,
    apply: async (object, fields, fetchChart) => {
      const values = liveValues(fields);
      if (Object.keys(values).length === 0) {
        data.delete(object);
        return true;
      }
      if (typeof values.sourceHash === 'string' && !sources.has(values.sourceHash)) {
        const text = await fetchChart(values.sourceHash);
        // 雲端還沒有原文：先不套，下一輪再試。
        if (text === null) return false;
        sources.set(values.sourceHash, text);
      }
      data.set(object, values);
      return true;
    },
    ...(ask.length > 0
      ? {
          compare: (_object: string, mine: Record<string, unknown>, theirs: Record<string, unknown>) =>
            ask.filter((key) => key in mine && key in theirs && mine[key] !== theirs[key]),
        }
      : {}),
  };
  const store: StateStore = {
    saveCopy: async () => {},
    saveQueue: async () => {},
    saveWaiting: async () => {},
    saveChoices: async () => {},
    saveMeta: async () => {},
    addConflicts: async (list) => void conflicts.push(...list),
  };
  const state = newState(name, joined);
  let now = 0;
  return {
    data,
    sources,
    conflicts,
    state,
    /** 本機修改：寫進資料並排進待上傳。 */
    edit(object: string, values: Record<string, unknown> | null, at: number) {
      if (values === null) data.delete(object);
      else data.set(object, values);
      state.pending.set(object, at);
      now = at;
    },
    sync: (backend: SyncBackend = cloud, onProgress?: () => void) => syncOnce(state, local, backend, store, now, onProgress),
  };
}

describe('同步引擎', () => {
  it('A 新增的紀錄同步到 B，原文只上傳一次', async () => {
    const cloud = new MemoryBackend();
    const a = device('A', cloud);
    const b = device('B', cloud);
    a.sources.set('h1', '&title=X\n');
    a.edit('record:r1', { createdAt: 1, sourceHash: 'h1', name: '練習' }, 100);
    assert.equal((await a.sync()).uploaded, 1);
    assert.ok(cloud.files.has('charts/h1.txt'));
    assert.ok(cloud.files.has('devices/A/records/r1.json'));
    const result = await b.sync();
    assert.equal(result.applied, 1);
    assert.deepEqual(b.data.get('record:r1'), { createdAt: 1, sourceHash: 'h1', name: '練習' });
    assert.equal(b.sources.get('h1'), '&title=X\n');
    // B 什麼都沒改，不會上傳任何東西。
    assert.equal(result.uploaded, 0);
  });

  it('下載與上傳時回報進度，上傳時剩下的項數跟著減少', async () => {
    const cloud = new MemoryBackend();
    const a = device('A', cloud);
    const b = device('B', cloud);
    a.edit('record:r1', { createdAt: 1, name: '一' }, 100);
    a.edit('record:r2', { createdAt: 2, name: '二' }, 100);
    a.edit('settings', { firstSeconds: 2 }, 100);
    const steps: string[] = [];
    const remaining: number[] = [];
    const result = await a.sync(cloud, (progress) => {
      steps.push(`${progress.phase} ${progress.done}/${progress.total}`);
      if (progress.done > 0) remaining.push(a.state.unsent.size);
    });
    assert.equal(result.uploaded, 3);
    assert.deepEqual(steps, ['upload 0/3', 'upload 1/3', 'upload 2/3', 'upload 3/3']);
    assert.deepEqual(remaining, [2, 1, 0]);
    // B 第一次同步：下載 A 的三份副本。
    const downloads: string[] = [];
    await b.sync(cloud, (progress) => downloads.push(`${progress.phase} ${progress.done}/${progress.total}`));
    assert.deepEqual(downloads, ['download 0/3', 'download 1/3', 'download 2/3', 'download 3/3']);
  });

  it('兩台各改不同欄位，來回同步後兩邊一致', async () => {
    const cloud = new MemoryBackend();
    const a = device('A', cloud);
    const b = device('B', cloud);
    a.edit('settings', { 'view.showNotes': true, firstSeconds: 2 }, 100);
    await a.sync();
    await b.sync();
    a.edit('settings', { 'view.showNotes': false, firstSeconds: 2 }, 200);
    b.edit('settings', { 'view.showNotes': true, firstSeconds: 3 }, 210);
    await a.sync();
    await b.sync();
    await a.sync();
    assert.deepEqual(a.data.get('settings'), { 'view.showNotes': false, firstSeconds: 3 });
    assert.deepEqual(b.data.get('settings'), a.data.get('settings'));
  });

  it('刪除會傳到另一台', async () => {
    const cloud = new MemoryBackend();
    const a = device('A', cloud);
    const b = device('B', cloud);
    a.sources.set('h1', '&title=X');
    a.edit('record:r1', { createdAt: 1, sourceHash: 'h1' }, 100);
    await a.sync();
    await b.sync();
    assert.ok(b.data.has('record:r1'));
    a.edit('record:r1', null, 200);
    await a.sync();
    await b.sync();
    assert.ok(!b.data.has('record:r1'));
  });

  it('本機還沒上傳的修改被別台較新的值蓋掉時，存進衝突備份', async () => {
    const cloud = new MemoryBackend();
    const a = device('A', cloud);
    const b = device('B', cloud);
    a.edit('prefs', { 'pref.annotator': '原本' }, 50);
    await a.sync();
    await b.sync();
    b.edit('prefs', { 'pref.annotator': 'B 的名字' }, 300);
    await b.sync();
    a.edit('prefs', { 'pref.annotator': 'A 的名字' }, 100);
    const result = await a.sync();
    assert.equal(result.conflicts, 1);
    assert.equal(a.conflicts[0].local, 'A 的名字');
    assert.deepEqual(a.data.get('prefs'), { 'pref.annotator': 'B 的名字' });
  });

  it('上傳失敗時留著，下一輪再送', async () => {
    const cloud = new MemoryBackend();
    const a = device('A', cloud);
    const broken: SyncBackend = {
      changes: (cursor) => cloud.changes(cursor),
      read: (path) => cloud.read(path),
      write: async () => {
        throw new Error('離線');
      },
    };
    a.edit('organize', { 'folder.f1': { name: '常練', createdAt: 1 } }, 100);
    await assert.rejects(a.sync(broken));
    assert.ok(a.state.unsent.has('organize'));
    assert.equal((await a.sync()).uploaded, 1);
    assert.equal(a.state.unsent.size, 0);
  });

  it('第一次連上時雲端已有的值優先，本機才有的照樣上傳', async () => {
    const cloud = new MemoryBackend();
    const a = device('A', cloud, 10);
    a.edit('prefs', { 'pref.theme': 'dark' }, 100);
    await a.sync();
    // B 開始同步前就有自己的偏好，不知道是什麼時候改的。
    const b = device('B', cloud, 5000);
    b.edit('prefs', { 'pref.theme': 'light', 'pref.annotator': 'B' }, UNKNOWN_TIME);
    await b.sync();
    assert.deepEqual(b.data.get('prefs'), { 'pref.theme': 'dark', 'pref.annotator': 'B' });
    await a.sync();
    assert.deepEqual(a.data.get('prefs'), b.data.get('prefs'));
  });

  it('兩台都是原有的資料時，先開始同步的那台優先', async () => {
    const cloud = new MemoryBackend();
    const a = device('A', cloud, 10);
    const b = device('B', cloud, 20);
    a.edit('settings', { firstSeconds: 1 }, UNKNOWN_TIME);
    b.edit('settings', { firstSeconds: 2 }, UNKNOWN_TIME);
    await b.sync();
    await a.sync();
    await b.sync();
    assert.deepEqual(a.data.get('settings'), { firstSeconds: 1 });
    assert.deepEqual(b.data.get('settings'), { firstSeconds: 1 });
  });

  it('已經同步過的物件，啟動時才發現的修改照常算新的', async () => {
    const cloud = new MemoryBackend();
    const a = device('A', cloud, 10);
    const b = device('B', cloud, 20);
    a.edit('settings', { firstSeconds: 1 }, 100);
    await a.sync();
    await b.sync();
    // B 關著同步時改了設定，下次啟動排進待上傳。
    b.edit('settings', { firstSeconds: 3 }, UNKNOWN_TIME);
    await b.sync();
    await a.sync();
    assert.deepEqual(a.data.get('settings'), { firstSeconds: 3 });
  });

  it('同步進行中本機又改的欄位，套回時不會被蓋掉', async () => {
    const cloud = new MemoryBackend();
    const a = device('A', cloud);
    const b = device('B', cloud);
    a.sources.set('h1', '&title=X');
    a.edit('record:r1', { createdAt: 1, sourceHash: 'h1', memo: '一' }, 100);
    await a.sync();
    await b.sync();
    a.edit('record:r1', { createdAt: 1, sourceHash: 'h1', memo: '一', name: 'A 取的名字' }, 200);
    await a.sync();
    // B 在拉下別台修改的那一刻改了 memo。
    const racing: SyncBackend = {
      changes: (cursor) => cloud.changes(cursor),
      read: async (path) => {
        const text = await cloud.read(path);
        if (path.endsWith('/r1.json') && b.data.get('record:r1')?.memo === '一') {
          b.edit('record:r1', { ...b.data.get('record:r1'), memo: 'B 中途改的' }, 300);
        }
        return text;
      },
      write: (path, text) => cloud.write(path, text),
    };
    await b.sync(racing);
    assert.deepEqual(b.data.get('record:r1'), { createdAt: 1, sourceHash: 'h1', memo: 'B 中途改的', name: 'A 取的名字' });
    await a.sync();
    assert.deepEqual(a.data.get('record:r1'), b.data.get('record:r1'));
  });

  it('雲端還沒有原文時先不套，之後補上了再套；本機修改不會把它蓋回去', async () => {
    const cloud = new MemoryBackend();
    const a = device('A', cloud);
    const b = device('B', cloud);
    a.sources.set('h1', '&title=X\n');
    a.edit('record:r1', { createdAt: 1, sourceHash: 'h1', name: '舊' }, 100);
    await a.sync();
    await b.sync();
    // A 換了原文，但原文檔還沒出現在雲端（例如另一個上傳還在路上）。
    a.sources.set('h2', '&title=Y\n');
    a.edit('record:r1', { createdAt: 1, sourceHash: 'h2', name: '新' }, 200);
    a.state.charts.add('h2');
    await a.sync();
    let result = await b.sync();
    assert.equal(result.waiting, 1);
    assert.deepEqual(b.data.get('record:r1'), { createdAt: 1, sourceHash: 'h1', name: '舊' });
    // 等待期間 B 自己動了別的物件，r1 的舊值不會被當成本機修改送出去。
    b.edit('record:r1', b.data.get('record:r1')!, 250);
    result = await b.sync();
    assert.equal(result.uploaded, 0);
    await cloud.write('charts/h2.txt', '&title=Y\n');
    result = await b.sync();
    assert.equal(result.waiting, 0);
    assert.deepEqual(b.data.get('record:r1'), { createdAt: 1, sourceHash: 'h2', name: '新' });
    assert.equal(b.sources.get('h2'), '&title=Y\n');
  });

  it('套回途中出錯，下一輪從同一個位置重拉', async () => {
    const cloud = new MemoryBackend();
    const a = device('A', cloud);
    a.edit('prefs', { 'pref.theme': 'dark' }, 100);
    await a.sync();
    const b = device('B', cloud);
    const failing: SyncBackend = {
      changes: (cursor) => cloud.changes(cursor),
      read: async (path) => {
        if (path.startsWith('devices/A/')) throw new Error('斷線');
        return cloud.read(path);
      },
      write: (path, text) => cloud.write(path, text),
    };
    await assert.rejects(b.sync(failing));
    assert.ok(!b.data.has('prefs'));
    await b.sync();
    assert.deepEqual(b.data.get('prefs'), { 'pref.theme': 'dark' });
  });

  it('第一次同步前就改過的設定，沒動的欄位不會蓋掉雲端的', async () => {
    const cloud = new MemoryBackend();
    const a = device('A', cloud, 10);
    a.edit('settings', { firstSeconds: 1, 'view.showNotes': false }, 100);
    await a.sync();
    a.edit('settings', { firstSeconds: 1, 'view.showNotes': true }, 200);
    await a.sync();
    // B 離線時改了 firstSeconds（整份設定存檔，showNotes 是預設值），連上後才第一次同步。
    const b = device('B', cloud, 5000);
    b.edit('settings', { firstSeconds: 4, 'view.showNotes': false }, 6000);
    await b.sync();
    assert.deepEqual(b.data.get('settings'), { firstSeconds: 1, 'view.showNotes': true });
    // 之後的修改照常比新舊。
    b.edit('settings', { firstSeconds: 4, 'view.showNotes': true }, 7000);
    await b.sync();
    await a.sync();
    assert.deepEqual(a.data.get('settings'), { firstSeconds: 4, 'view.showNotes': true });
  });

  it('第一次同步時兩邊不一樣就先暫停，選雲端的之後換成雲端的', async () => {
    const cloud = new MemoryBackend();
    const a = device('A', cloud, 10);
    a.edit('prefs', { 'pref.theme': 'dark', 'pref.annotator': 'A' }, 100);
    await a.sync();
    const b = device('B', cloud, 5000, ['pref.theme', 'pref.annotator']);
    b.edit('prefs', { 'pref.theme': 'light', 'pref.annotator': 'A', 'pref.recordsView': 'x' }, UNKNOWN_TIME);
    const result = await b.sync();
    assert.equal(result.held, 1);
    assert.deepEqual([...b.state.held.get('prefs')!], ['pref.theme']);
    // 暫停期間 B 的資料不動，也不上傳。
    assert.deepEqual(b.data.get('prefs'), { 'pref.theme': 'light', 'pref.annotator': 'A', 'pref.recordsView': 'x' });
    assert.ok(!cloud.files.has('devices/B/prefs.json'));
    assert.equal((await b.sync()).held, 1);
    chooseFirstSync(b.state, 'prefs', 'cloud', 6000);
    await b.sync();
    assert.equal(b.state.held.size, 0);
    assert.deepEqual(b.data.get('prefs'), { 'pref.theme': 'dark', 'pref.annotator': 'A', 'pref.recordsView': 'x' });
    await a.sync();
    assert.deepEqual(a.data.get('prefs'), b.data.get('prefs'));
  });

  it('選雲端的：這台比雲端那台先開始同步也一樣換成雲端的', async () => {
    const cloud = new MemoryBackend();
    const a = device('A', cloud, 10);
    a.edit('prefs', { 'pref.theme': 'dark', 'pref.annotator': 'A' }, 100);
    await a.sync();
    // B 的同步狀態建得比 A 早（例如第一次連上時沒同步成功），起始時間戳反而比 A 的新。
    const b = device('B', cloud, 5, ['pref.theme']);
    b.edit('prefs', { 'pref.theme': 'light', 'pref.annotator': 'B', 'pref.recordsView': 'x' }, UNKNOWN_TIME);
    await b.sync();
    assert.equal(b.state.held.size, 1);
    chooseFirstSync(b.state, 'prefs', 'cloud', 6000);
    await b.sync();
    assert.deepEqual(b.data.get('prefs'), { 'pref.theme': 'dark', 'pref.annotator': 'A', 'pref.recordsView': 'x' });
    await a.sync();
    assert.deepEqual(a.data.get('prefs'), b.data.get('prefs'));
  });

  it('第三台也選雲端的：換成雲端已有的值，不會蓋掉第二台上傳的', async () => {
    const cloud = new MemoryBackend();
    const a = device('A', cloud, 10);
    a.edit('prefs', { 'pref.theme': 'dark' }, 100);
    await a.sync();
    const b = device('B', cloud, 20, ['pref.theme']);
    b.edit('prefs', { 'pref.theme': 'light', 'pref.annotator': 'B' }, UNKNOWN_TIME);
    await b.sync();
    chooseFirstSync(b.state, 'prefs', 'cloud', 6000);
    await b.sync();
    assert.deepEqual(b.data.get('prefs'), { 'pref.theme': 'dark', 'pref.annotator': 'B' });
    const c = device('C', cloud, 30, ['pref.theme', 'pref.annotator']);
    c.edit('prefs', { 'pref.theme': 'light', 'pref.annotator': 'C', 'pref.recordsView': 'x' }, UNKNOWN_TIME);
    await c.sync();
    assert.equal(c.state.held.size, 1);
    chooseFirstSync(c.state, 'prefs', 'cloud', 7000);
    await c.sync();
    assert.deepEqual(c.data.get('prefs'), { 'pref.theme': 'dark', 'pref.annotator': 'B', 'pref.recordsView': 'x' });
    await a.sync();
    await b.sync();
    assert.deepEqual(a.data.get('prefs'), c.data.get('prefs'));
    assert.deepEqual(b.data.get('prefs'), c.data.get('prefs'));
  });

  it('選雲端的之後、拉的期間又改的欄位不會被雲端蓋掉', async () => {
    const cloud = new MemoryBackend();
    const a = device('A', cloud, 10);
    a.edit('prefs', { 'pref.theme': 'dark', 'pref.annotator': 'A' }, 100);
    await a.sync();
    const b = device('B', cloud, 20, ['pref.theme']);
    b.edit('prefs', { 'pref.theme': 'light', 'pref.annotator': 'B' }, UNKNOWN_TIME);
    await b.sync();
    chooseFirstSync(b.state, 'prefs', 'cloud', 6000);
    const during: SyncBackend = {
      changes: async (cursor) => {
        b.edit('prefs', { 'pref.theme': 'light', 'pref.annotator': '新名字' }, 7000);
        return cloud.changes(cursor);
      },
      read: (path) => cloud.read(path),
      write: (path, text) => cloud.write(path, text),
    };
    await b.sync(during);
    assert.deepEqual(b.data.get('prefs'), { 'pref.theme': 'dark', 'pref.annotator': '新名字' });
    await a.sync();
    assert.deepEqual(a.data.get('prefs'), b.data.get('prefs'));
  });

  it('同一輪後面的物件出錯時，前面的衝突備份已經存下來', async () => {
    const cloud = new MemoryBackend();
    const a = device('A', cloud);
    const b = device('B', cloud);
    a.edit('record:r1', { name: '原本' }, 100);
    await a.sync();
    await b.sync();
    a.edit('record:r1', { name: 'A 的名字' }, 1000);
    b.edit('record:r1', { name: 'B 的名字' }, 2000);
    b.sources.set('h9', '&title=Z\n');
    b.edit('record:r2', { name: '新的', sourceHash: 'h9' }, 2100);
    await b.sync();
    const broken: SyncBackend = {
      changes: (cursor) => cloud.changes(cursor),
      read: async (path) => {
        if (path.startsWith('charts/')) throw new Error('斷線');
        return cloud.read(path);
      },
      write: (path, text) => cloud.write(path, text),
    };
    await assert.rejects(a.sync(broken));
    assert.equal(a.conflicts.length, 1);
    assert.equal(a.conflicts[0].local, 'A 的名字');
  });

  it('上傳又失敗時，衝突備份也已經存下來', async () => {
    const cloud = new MemoryBackend();
    const a = device('A', cloud);
    const b = device('B', cloud);
    a.edit('record:r1', { name: '原本' }, 100);
    await a.sync();
    await b.sync();
    const offline: SyncBackend = {
      changes: (cursor) => cloud.changes(cursor),
      read: (path) => cloud.read(path),
      write: async () => {
        throw new Error('離線');
      },
    };
    a.edit('record:r1', { name: 'A 的名字' }, 1000);
    b.edit('record:r1', { name: 'B 的名字' }, 2000);
    await b.sync();
    // A 拉到 B 較新的名字、蓋掉自己還沒送出的修改，接著上傳失敗。
    await assert.rejects(a.sync(offline));
    assert.equal(a.conflicts.length, 1);
    assert.equal(a.conflicts[0].local, 'A 的名字');
  });

  it('上一輪沒送出去的修改被別台較新的值蓋掉時也會備份', async () => {
    const cloud = new MemoryBackend();
    const a = device('A', cloud);
    const b = device('B', cloud);
    a.edit('record:r1', { name: '原本' }, 100);
    await a.sync();
    await b.sync();
    a.edit('record:r1', { name: 'A 的名字' }, 1000);
    const offline: SyncBackend = {
      changes: (cursor) => cloud.changes(cursor),
      read: (path) => cloud.read(path),
      write: async () => {
        throw new Error('離線');
      },
    };
    await assert.rejects(a.sync(offline));
    b.edit('record:r1', { name: 'B 的名字' }, 2000);
    await b.sync();
    const result = await a.sync();
    assert.equal(result.conflicts, 1);
    assert.equal(a.conflicts[0].local, 'A 的名字');
    assert.deepEqual(a.data.get('record:r1'), { name: 'B 的名字' });
  });

  it('選留這台的：不一樣的值換成這台的，兩邊各自才有的照樣合在一起', async () => {
    const cloud = new MemoryBackend();
    const a = device('A', cloud, 10);
    a.edit('settings', { firstSeconds: 1, 'view.showNotes': true }, 100);
    await a.sync();
    const b = device('B', cloud, 5000, ['firstSeconds', 'view.showNotes']);
    b.edit('settings', { firstSeconds: 2, 'view.zoomish': 3 }, UNKNOWN_TIME);
    await b.sync();
    assert.equal(b.state.held.size, 1);
    chooseFirstSync(b.state, 'settings', 'local', 6000);
    await b.sync();
    assert.deepEqual(b.data.get('settings'), { firstSeconds: 2, 'view.showNotes': true, 'view.zoomish': 3 });
    await a.sync();
    assert.deepEqual(a.data.get('settings'), b.data.get('settings'));
  });

  it('雲端沒有、或值都一樣時不問', async () => {
    const cloud = new MemoryBackend();
    const a = device('A', cloud, 10, ['pref.theme']);
    a.edit('prefs', { 'pref.theme': 'dark' }, UNKNOWN_TIME);
    assert.equal((await a.sync()).held, 0);
    const b = device('B', cloud, 20, ['pref.theme']);
    b.edit('prefs', { 'pref.theme': 'dark', 'pref.annotator': 'B' }, UNKNOWN_TIME);
    assert.equal((await b.sync()).held, 0);
    await a.sync();
    assert.deepEqual(a.data.get('prefs'), { 'pref.theme': 'dark', 'pref.annotator': 'B' });
  });

  it('讀到比這一版新的格式時跳過並回報', async () => {
    const cloud = new MemoryBackend();
    await cloud.write('devices/C/prefs.json', JSON.stringify({ schema: 99, device: 'C', kind: 'prefs', fields: {} }));
    const a = device('A', cloud);
    const result = await a.sync();
    assert.equal(result.newer, true);
    assert.equal(result.applied, 0);
  });
});
