import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { deflateRawSync } from 'node:zlib';
import { isOlder, parsePackIndex } from '../src/lib/resultPack.ts';
import { zipEntries, zipText } from '../src/lib/zip.ts';

/** 最小的 zip：每個檔案一段開頭加內容，最後是目錄。 */
function zip(files: Record<string, { text: string; stored?: boolean }>, comment = ''): Blob {
  const parts: Buffer[] = [];
  const directory: Buffer[] = [];
  let offset = 0;
  for (const [name, { text, stored }] of Object.entries(files)) {
    const raw = Buffer.from(text, 'utf8');
    const data = stored ? raw : deflateRawSync(raw);
    const method = stored ? 0 : 8;
    const label = Buffer.from(name, 'utf8');
    const head = Buffer.alloc(30);
    head.writeUInt32LE(0x04034b50, 0);
    head.writeUInt16LE(method, 8);
    head.writeUInt32LE(data.length, 18);
    head.writeUInt32LE(raw.length, 22);
    head.writeUInt16LE(label.length, 26);
    // 本機檔頭的額外欄位長度可以和目錄裡的不一樣。
    head.writeUInt16LE(4, 28);
    const item = Buffer.alloc(46);
    item.writeUInt32LE(0x02014b50, 0);
    item.writeUInt16LE(method, 10);
    item.writeUInt32LE(data.length, 20);
    item.writeUInt32LE(raw.length, 24);
    item.writeUInt16LE(label.length, 28);
    item.writeUInt32LE(offset, 42);
    parts.push(head, label, Buffer.alloc(4), data);
    directory.push(item, label);
    offset += 30 + label.length + 4 + data.length;
  }
  const tail = Buffer.concat(directory);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(Object.keys(files).length, 8);
  end.writeUInt16LE(Object.keys(files).length, 10);
  end.writeUInt32LE(tail.length, 12);
  end.writeUInt32LE(offset, 16);
  const note = Buffer.from(comment, 'utf8');
  end.writeUInt16LE(note.length, 20);
  return new Blob([...parts, tail, end, note]);
}

const INDEX = {
  format: 'maimotion-results',
  version: 1,
  id: 'p',
  title: '全曲手順',
  app: '1.5.1',
  revision: 'a+b',
  config: { topK: 3 },
  songs: 1,
  charts: [{ key: '0123456789abcdef', file: 'charts/834-5.json' }],
};

test('讀得出壓縮過和沒壓縮的檔案', async () => {
  const text = '系ぎて '.repeat(400);
  const file = zip({ 'index.json': { text }, '譜面/一.json': { text: '{"a":1}', stored: true } }, '註解');
  const entries = await zipEntries(file);
  assert.deepEqual([...entries.keys()], ['index.json', '譜面/一.json']);
  assert.equal(await zipText(file, entries.get('index.json')!), text);
  assert.equal(await zipText(file, entries.get('譜面/一.json')!), '{"a":1}');
});

test('不是 zip、或只下載了一半都說得出來', async () => {
  await assert.rejects(zipEntries(new Blob(['哈囉'])), /不完整/);
  const file = zip({ 'index.json': { text: 'x' } });
  await assert.rejects(zipEntries(file.slice(0, file.size - 30)), /不完整/);
});

test('目錄讀得回來；別種檔案與比較新的格式會說明', () => {
  const parsed = parsePackIndex(JSON.stringify(INDEX));
  assert.ok(parsed.ok);
  assert.deepEqual([parsed.index.songs, parsed.index.revision, parsed.index.charts], [1, 'a+b', INDEX.charts]);
  const bad = (value: unknown) => {
    const result = parsePackIndex(typeof value === 'string' ? value : JSON.stringify(value));
    return result.ok ? '' : result.error;
  };
  assert.match(bad(''), /不是手順檔/);
  assert.match(bad('null'), /不是手順檔/);
  assert.match(bad({ ...INDEX, format: 'maimotion-task' }), /不是手順檔/);
  assert.match(bad({ ...INDEX, version: 2 }), /更新/);
  assert.match(bad({ ...INDEX, charts: [] }), /沒有譜面/);
  assert.match(bad({ ...INDEX, charts: [{ file: 'x' }] }), /格式/);
  assert.match(bad({ ...INDEX, revision: undefined }), /格式/);
});

test('舊版算的手順認得出來，比較新的照用', () => {
  const now = 'meeting-swap-18+v3-11';
  assert.equal(isOlder(now, now), false);
  // 求解或評分有任何一段比較小，結果就可能不同；數字不是照字面比大小。
  for (const old of ['time-limit-17+v3-11', 'meeting-swap-18+v3-10', 'later-19+v3-10', 'hold-full-8+v3-11']) {
    assert.equal(isOlder(old, now), true, old);
  }
  for (const newer of ['later-19+v3-11', 'meeting-swap-18+v3-12', 'later-100+v3-11']) {
    assert.equal(isOlder(newer, now), false, newer);
  }
  // 看不懂的也重新分析。
  for (const odd of ['', 'a+b', 'meeting-swap-18']) assert.equal(isOlder(odd, now), true, odd);
});

test('目前的修訂號結尾都是數字，不然手順檔會全部當成過期', () => {
  const session = readFileSync(new URL('../src/state/session.svelte.ts', import.meta.url), 'utf8');
  for (const name of ['SOLVER_REVISION', 'SCORING_REVISION']) {
    assert.match(session, new RegExp(`export const ${name} = '[^']*\\d';`), name);
  }
});
