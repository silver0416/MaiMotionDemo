/**
 * 雲端同步的開關與狀態（docs/CLOUD_SYNC.md）：連結、中斷連結、即時同步、要使用者決定的事。
 * 只在桌面版主視窗用；設定頁的「雲端同步」分類讀這裡。
 */

import type { SyncObject } from '../lib/sync/changes';
import { CloudError, PASTE_EVENT, TauriBackend, cloud, type CloudConnection, type CloudProvider } from '../lib/sync/cloud';
import type { DuplicateChoice } from '../lib/sync/duplicates';
import type { FirstSyncChoice, LocalSide } from '../lib/sync/engine';
import { createLocalSide, resolveDuplicate, syncQuestions } from '../lib/sync/local.svelte';
import { SyncRunner, type SyncReport } from '../lib/sync/runner';
import { deleteSyncDatabase, loadSyncState, type LoadedSync } from '../lib/sync/store';
import { annotation } from './annotation.svelte';
import { flushSettings } from './settings.svelte';
import { toasts } from './toasts.svelte';

/** loading＝讀取中；unavailable＝這份建置沒有雲端同步；disconnected＝沒連結；connecting＝等瀏覽器登入；connected＝已連結 */
export type CloudPhase = 'loading' | 'unavailable' | 'disconnected' | 'connecting' | 'connected';

const OFF_REPORT: SyncReport = {
  status: 'off',
  lastSync: null,
  lastResult: null,
  lastError: null,
  errorKind: null,
  queued: 0,
  progress: null,
  newer: false,
  held: [],
};

const QUESTIONS_TOAST = 'cloud-sync-questions';

function message(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

class CloudSync {
  phase = $state<CloudPhase>('loading');
  providers = $state<CloudProvider[]>([]);
  connection = $state<CloudConnection | null>(null);
  report = $state<SyncReport>(OFF_REPORT);
  /** 連結失敗的原因（使用者自己取消的不算）。 */
  connectError = $state<string | null>(null);
  /** 正在連結的雲端（connecting 時才有）。 */
  connectingTo = $state<CloudProvider | null>(null);
  /** Dropbox 的回呼埠都被佔用：等使用者把網頁上的授權碼貼回來。 */
  needsCode = $state(false);
  /** 遞增時設定頁打開並切到雲端同步（通知上的按鈕用）。 */
  settingsRequest = $state(0);

  #runner: SyncRunner | null = null;
  #local: LocalSide | null = null;
  #loaded: LoadedSync | null = null;
  #unlistenClose: (() => void) | null = null;
  #unlistenPaste: (() => void) | null = null;
  #started = false;
  /** 清除所有資料時加一：在那之前開始的登入，完成後不用（見 forgetForReset）。 */
  #epoch = 0;
  /** 上次通知過的待決定事項；一樣就不再跳通知。 */
  #notified = '';

  /** 重複的譜面裡要使用者決定的。 */
  get duplicates() {
    return syncQuestions.duplicates;
  }

  /** 授權失效（被撤銷或太久沒用）：要重新連結。 */
  get authExpired(): boolean {
    return this.report.errorKind === 'auth';
  }

  /** App 啟動時呼叫一次：讀連結狀態，已經連結就開始即時同步。 */
  async init(): Promise<void> {
    if (this.#started) return;
    this.#started = true;
    try {
      const status = await cloud.status();
      this.providers = status.providers;
      if (status.providers.length === 0) {
        this.phase = 'unavailable';
        return;
      }
      if (!status.connection) {
        this.phase = 'disconnected';
        return;
      }
      this.connection = status.connection;
      this.phase = 'connected';
      await this.#start(status.connection);
    } catch (error) {
      this.phase = this.connection ? 'connected' : 'disconnected';
      this.report = { ...OFF_REPORT, status: 'error', lastError: message(error) };
    }
  }

  /** 開瀏覽器登入。授權失效時也用這個重新連結。 */
  async connect(provider: CloudProvider): Promise<void> {
    if (this.phase === 'connecting') return;
    const before = this.phase;
    this.connectError = null;
    this.connectingTo = provider;
    this.needsCode = false;
    this.phase = 'connecting';
    const epoch = this.#epoch;
    try {
      await this.#listenPaste();
      const connection = await cloud.login(provider);
      if (epoch !== this.#epoch) {
        // 等登入期間清除了所有資料：這個登入不用，授權也刪掉。
        await cloud.logout().catch(() => {});
        this.phase = 'disconnected';
        return;
      }
      this.#stopRunner();
      this.connection = connection;
      this.phase = 'connected';
      await this.#start(connection);
    } catch (error) {
      this.phase = before === 'connected' && this.connection ? 'connected' : 'disconnected';
      if (!(error instanceof CloudError && error.kind === 'cancelled')) this.connectError = message(error);
    } finally {
      this.connectingTo = null;
      this.needsCode = false;
    }
  }

  cancelConnect(): void {
    void cloud.cancelLogin().catch(() => {});
  }

  /** 送出使用者貼上的授權碼；Rust 接著換權杖，結果由 connect() 收。 */
  async submitCode(code: string): Promise<void> {
    const trimmed = code.trim();
    if (!trimmed) return;
    try {
      await cloud.pasteCode(trimmed);
      this.needsCode = false;
    } catch (error) {
      this.connectError = message(error);
    }
  }

  /** 中斷連結：停止同步、刪掉這台的授權。本機資料與同步狀態保留（再連同一個帳號會接著同步）。 */
  async disconnect(): Promise<void> {
    this.#stopRunner();
    await cloud.setActive(false).catch(() => {});
    try {
      await cloud.logout();
    } catch (error) {
      toasts.show({ id: 'cloud-sync', tone: 'error', title: '無法中斷連結', body: message(error), keepBody: true });
      return;
    }
    this.connection = null;
    this.connectError = null;
    this.phase = 'disconnected';
    this.report = OFF_REPORT;
    syncQuestions.duplicates = [];
    this.#notifyQuestions();
  }

  /**
   * 清除所有使用者資料前呼叫：停止同步、中斷這台的連結、刪掉同步狀態。雲端上的資料不動。
   * 同步狀態一定要刪：留著的話，重新載入後空的本機會被當成「全部刪掉」，送到其他裝置。
   */
  async forgetForReset(): Promise<void> {
    this.#epoch += 1;
    if (this.phase === 'connecting') this.cancelConnect();
    this.#stopRunner();
    if (this.connection) {
      await cloud.setActive(false).catch(() => {});
      await cloud.logout().catch(() => {});
    }
    await deleteSyncDatabase();
    // 畫面先改成沒連結：清除失敗（不會重新載入）時才能重新連結。
    this.connection = null;
    this.connectError = null;
    if (this.phase === 'connected' || this.phase === 'connecting') this.phase = 'disconnected';
    this.report = OFF_REPORT;
    syncQuestions.duplicates = [];
    this.#notifyQuestions();
  }

  syncNow(): void {
    void this.#runner?.syncNow();
  }

  /** 第一次同步時這台與雲端不一樣的設定：使用雲端資料或使用本裝置資料。 */
  async chooseFirstSync(object: SyncObject, choice: FirstSyncChoice): Promise<void> {
    await this.#runner?.chooseFirstSync(object, choice);
  }

  /** 重複的譜面：合併、只留其中一筆的內容，或兩筆都留。合併是本機修改，下一輪自動上傳。 */
  resolveDuplicate(key: string, choice: DuplicateChoice | 'both'): void {
    resolveDuplicate(key, choice);
    this.#notifyQuestions();
  }

  requestSettings(): void {
    this.settingsRequest += 1;
  }

  async #start(connection: CloudConnection): Promise<void> {
    let loaded = await loadSyncState();
    // 換了帳號（或只跑過開發用的假雲端）：同步狀態整個重來，本機資料照樣當成第一次同步上傳。
    const stale = loaded && (loaded.location !== null ? loaded.location !== connection.location : loaded.state.copies.size > 0);
    if (loaded && stale) {
      loaded.store.close();
      await deleteSyncDatabase();
      loaded = await loadSyncState();
    }
    if (!loaded) {
      this.report = { ...OFF_REPORT, status: 'error', lastError: '同步狀態的資料庫打不開，這台裝置暫時無法同步' };
      return;
    }
    if (loaded.location !== connection.location) await loaded.store.saveLocation(connection.location);
    this.#loaded = loaded;
    const local = createLocalSide(loaded.state);
    const runner = new SyncRunner(loaded.state, local, new TauriBackend(), loaded.store);
    this.#runner = runner;
    this.#local = local;
    runner.subscribe((report) => {
      if (this.#runner !== runner) return;
      this.report = report;
      if (report.status === 'error' && report.errorKind === 'auth') {
        // 授權失效：重試也沒用，停下來等使用者重新連結。stop() 會再通知一次（status 變 off），這裡不會再進來。
        runner.stop();
        void cloud.setActive(false).catch(() => {});
      }
      this.#notifyQuestions();
    });
    await cloud.setActive(true).catch(() => {});
    await this.#listenClose();
    await runner.start();
  }

  /** 停止同步：進行中的那一輪會跑完，但不再寫回本機。 */
  #stopRunner(): void {
    this.#runner?.stop();
    this.#runner = null;
    this.#local?.close?.();
    this.#local = null;
    this.#loaded?.store.close();
    this.#loaded = null;
  }

  /** 關閉主視窗前 Rust 送 sync-flush：存下還沒存的修改、送出最後一輪，再請 Rust 關視窗。 */
  async #listenClose(): Promise<void> {
    if (this.#unlistenClose) return;
    const { listen } = await import('@tauri-apps/api/event');
    this.#unlistenClose = await listen('sync-flush', () => {
      void (async () => {
        try {
          annotation.flush();
          flushSettings();
          await this.#runner?.flush();
        } catch {
          // 送不完就算了：下次開啟時會再送（修改都還在本機）。
        } finally {
          await cloud.closeReady().catch(() => {});
        }
      })();
    });
  }

  /** Rust 開不了 Dropbox 的回呼埠時送 PASTE_EVENT：改成請使用者貼授權碼。 */
  async #listenPaste(): Promise<void> {
    if (this.#unlistenPaste) return;
    const { listen } = await import('@tauri-apps/api/event');
    this.#unlistenPaste = await listen<CloudProvider>(PASTE_EVENT, (event) => {
      if (this.phase === 'connecting' && event.payload === this.connectingTo) this.needsCode = true;
    });
  }

  /** 有要使用者決定的事（第一次同步留哪邊、重複的譜面）就跳一則通知；處理完就收掉。 */
  #notifyQuestions(): void {
    const held = this.report.held.map((item) => item.object);
    const duplicates = syncQuestions.duplicates.map((question) => question.key);
    const signature = [...held, ...duplicates].join('\n');
    if (signature === this.#notified) return;
    this.#notified = signature;
    if (signature === '') {
      toasts.dismiss(QUESTIONS_TOAST);
      return;
    }
    const count = held.length + duplicates.length;
    toasts.show({
      id: QUESTIONS_TOAST,
      tone: 'info',
      title: `雲端同步有 ${count} 件事要你決定`,
      body: '在設定的「雲端同步」裡處理；其他資料照常同步。',
      sticky: true,
      action: { label: '前往查看', icon: 'cloud', run: () => this.requestSettings() },
    });
  }
}

export const cloudSync = new CloudSync();
