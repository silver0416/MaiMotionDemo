/**
 * 本機修改的通知（docs/CLOUD_SYNC.md「第二階段設計」）。
 *
 * 寫入點（lib/db.ts、lib/prefs.ts）在寫入的當下同步呼叫 noteChange，同步引擎訂閱後排程上傳。
 * 套回別台的修改時用 withoutChangeNotes 包住寫入的那一刻，才不會被當成本機修改再傳回去。
 *
 * 這個檔案不能 import 其他模組：db.ts 與 prefs.ts 都 import 它。
 */

/** 同步的物件：`record:<紀錄 id>`、`settings`、`organize`、`prefs`。 */
export type SyncObject = string;

export const SETTINGS_OBJECT = 'settings';
export const ORGANIZE_OBJECT = 'organize';
export const PREFS_OBJECT = 'prefs';
const RECORD_PREFIX = 'record:';

export function recordObject(id: string): SyncObject {
  return RECORD_PREFIX + id;
}

/** `record:<id>` 的 id；不是紀錄時回傳 null。 */
export function recordIdOf(object: SyncObject): string | null {
  return object.startsWith(RECORD_PREFIX) ? object.slice(RECORD_PREFIX.length) : null;
}

type Listener = (object: SyncObject, at: number) => void;

const listeners = new Set<Listener>();
let muted = 0;

/** 寫入點呼叫：這個物件在 at（epoch 毫秒）被本機改了。 */
export function noteChange(object: SyncObject, at: number = Date.now()): void {
  if (muted > 0) return;
  for (const listener of listeners) listener(object, at);
}

/** 訂閱本機修改；回傳取消訂閱的函式。 */
export function onLocalChange(listener: Listener): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** fn 執行期間的寫入不發通知。只涵蓋同步執行的部分：非同步的寫入要在 await 之前呼叫寫入函式。 */
export function withoutChangeNotes<T>(fn: () => T): T {
  muted += 1;
  try {
    return fn();
  } finally {
    muted -= 1;
  }
}
