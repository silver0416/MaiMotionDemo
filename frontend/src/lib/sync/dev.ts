/**
 * 開發模式專用：用記憶體裡的假雲端跑即時同步，在瀏覽器預覽裡驗證套回與上傳。
 * main.ts 只在 import.meta.env.DEV 時載入，正式建置不會包進去；使用者看不到也開不了。
 *
 * 用法（瀏覽器主控台）：
 *   const sync = await __maimotionDev.startSync();
 *   await sync.remote('other', 'prefs', { 'pref.annotator': '別台' }, Date.now());
 *   await sync.runner.syncNow();
 *   await sync.cleanup();
 */

import { hashText } from '../db';
import { MemoryBackend, type SyncState } from './engine';
import { SYNC_SCHEMA, syncPath, type Entry, type SyncFile, type SyncKind } from './format';
import { createLocalSide, resolveDuplicate, syncQuestions } from './local.svelte';
import { SyncRunner } from './runner';
import { deleteSyncDatabase, loadSyncState } from './store';

export interface DevSync {
  backend: MemoryBackend;
  runner: SyncRunner;
  state: SyncState;
  /** 假裝另一台裝置寫了一份副本：values 的每個欄位都蓋 [at, 0, device]；值為 null 的欄位寫墓碑。 */
  remote(device: string, object: string, values: Record<string, unknown>, at: number): Promise<void>;
  /** 假裝另一台裝置上傳了原文；回傳雜湊。 */
  chart(text: string): Promise<string>;
  /** 雲端上某個檔案的內容（JSON 檔會解析）。 */
  file(path: string): unknown;
  /** 等使用者決定的重複紀錄；第一次同步留哪邊見 runner.report.held、runner.chooseFirstSync。 */
  questions: typeof syncQuestions;
  resolveDuplicate: typeof resolveDuplicate;
  /** 停止同步並刪掉同步狀態資料庫。 */
  cleanup(): Promise<void>;
}

/** autoStart 為 false 時先不跑第一輪：可以先用 remote() 在假雲端放好別台的資料，再呼叫 runner.start()。 */
export async function startDevSync(autoStart = true): Promise<DevSync> {
  const loaded = await loadSyncState();
  if (!loaded) throw new Error('同步狀態資料庫打不開');
  const backend = new MemoryBackend();
  const runner = new SyncRunner(loaded.state, createLocalSide(loaded.state), backend, loaded.store);
  if (autoStart) await runner.start();
  return {
    backend,
    runner,
    state: loaded.state,
    questions: syncQuestions,
    resolveDuplicate,
    async remote(device, object, values, at) {
      const fields: Record<string, Entry> = {};
      for (const [key, value] of Object.entries(values)) {
        fields[key] = value === null ? { d: true, t: [at, 0, device] } : { v: value, t: [at, 0, device] };
      }
      const record = object.startsWith('record:');
      const kind = (record ? 'record' : object) as SyncKind;
      const id = record ? object.slice('record:'.length) : undefined;
      const file: SyncFile = { schema: SYNC_SCHEMA, device, kind, ...(id ? { id } : {}), fields };
      const path = id ? syncPath.record(device, id) : syncPath[kind as Exclude<SyncKind, 'record'>](device);
      await backend.write(path, JSON.stringify(file));
    },
    async chart(text) {
      const hash = await hashText(text);
      await backend.write(syncPath.chart(hash), text);
      return hash;
    },
    file(path) {
      const text = backend.files.get(path)?.text;
      if (text === undefined) return undefined;
      try {
        return JSON.parse(text) as unknown;
      } catch {
        return text;
      }
    },
    async cleanup() {
      runner.stop();
      loaded.store.close();
      await deleteSyncDatabase();
    },
  };
}
