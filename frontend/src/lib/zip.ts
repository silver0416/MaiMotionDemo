// 讀 zip（只讀；不壓縮或 deflate）。手順檔是一張譜一個 JSON 的 zip，要用哪張才解哪張，
// 兩百多 MB 的檔案不用整個讀進記憶體。

export interface ZipEntry {
  offset: number;
  /** 壓縮後的大小。 */
  size: number;
  method: number;
}

const END = 0x06054b50;
const DIRECTORY = 0x02014b50;
const DEFLATE = 8;

async function view(file: Blob, start: number, end: number): Promise<DataView> {
  return new DataView(await file.slice(start, end).arrayBuffer());
}

/** 檔名 → 在 zip 裡的位置。不是完整的 zip 時丟出原因。 */
export async function zipEntries(file: Blob): Promise<Map<string, ZipEntry>> {
  // 結尾紀錄固定 22 個位元組，後面最多再接 65535 個位元組的註解。
  const tail = await view(file, Math.max(0, file.size - 22 - 0xffff), file.size);
  let at = tail.byteLength - 22;
  while (at >= 0 && tail.getUint32(at, true) !== END) at -= 1;
  if (at < 0) throw new Error('檔案不完整。');
  const start = tail.getUint32(at + 16, true);
  const directory = await view(file, start, start + tail.getUint32(at + 12, true));
  const decoder = new TextDecoder();
  const entries = new Map<string, ZipEntry>();
  for (let p = 0; p + 46 <= directory.byteLength && directory.getUint32(p, true) === DIRECTORY; ) {
    const nameLength = directory.getUint16(p + 28, true);
    const name = decoder.decode(new Uint8Array(directory.buffer, p + 46, nameLength));
    entries.set(name, {
      method: directory.getUint16(p + 10, true),
      size: directory.getUint32(p + 20, true),
      offset: directory.getUint32(p + 42, true),
    });
    p += 46 + nameLength + directory.getUint16(p + 30, true) + directory.getUint16(p + 32, true);
  }
  if (entries.size !== tail.getUint16(at + 10, true)) throw new Error('檔案不完整。');
  return entries;
}

/** 解出一個檔案的文字（UTF-8）。 */
export async function zipText(file: Blob, entry: ZipEntry): Promise<string> {
  const head = await view(file, entry.offset, entry.offset + 30);
  const start = entry.offset + 30 + head.getUint16(26, true) + head.getUint16(28, true);
  const data = file.slice(start, start + entry.size);
  if (entry.method === 0) return data.text();
  if (entry.method !== DEFLATE) throw new Error('檔案的壓縮方式不支援。');
  return new Response(data.stream().pipeThrough(new DecompressionStream('deflate-raw'))).text();
}
