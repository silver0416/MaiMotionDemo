/**
 * 即時同步的排程（docs/CLOUD_SYNC.md「同步時機：即時同步」）。
 *
 * - 推：本機最後一次修改後 PUSH_DELAY_MS 送出；一直在改的話，第一次修改後最晚 PUSH_MAX_DELAY_MS 也會送。
 * - 拉：視窗在前景時每 POLL_MS 問一次；回到前景、連上網路、啟動時馬上同步一次。
 * - 同一時間只跑一輪；跑的時候又要同步，跑完再補一輪。
 * - 出錯時退避重試（BACKOFF_MIN_MS 起每次加倍，最多 BACKOFF_MAX_MS），退避期間本機修改不會提早重試。
 *
 * 只在主視窗跑。影片視窗寫的偏好靠 storage 事件知道。
 */

import { SYNCED_PREFS } from '../prefs';
import { PREFS_OBJECT, onLocalChange, type SyncObject } from './changes';
import {
  UNKNOWN_TIME,
  chooseFirstSync,
  syncOnce,
  type FirstSyncChoice,
  type LocalSide,
  type StateStore,
  type SyncBackend,
  type SyncProgress,
  type SyncResult,
  type SyncState,
} from './engine';

export const PUSH_DELAY_MS = 3_000;
export const PUSH_MAX_DELAY_MS = 10_000;
export const POLL_MS = 30_000;
const FOCUS_MIN_GAP_MS = 5_000;
const QUEUE_SAVE_MS = 1_000;
const BACKOFF_MIN_MS = 15_000;
const BACKOFF_MAX_MS = 10 * 60_000;

export interface SyncReport {
  status: 'off' | 'idle' | 'syncing' | 'error';
  /** 上一輪成功的時間（epoch 毫秒） */
  lastSync: number | null;
  lastResult: SyncResult | null;
  lastError: string | null;
  /** 上一輪錯誤的種類（雲端後端的 CloudError.kind，例如 auth＝要重新連結）；沒有種類時是 null */
  errorKind: string | null;
  /** 還沒上傳的物件數（修改了還沒蓋時間戳的，加上還沒送成功的） */
  queued: number;
  /** 這一輪下載或上傳的進度；沒在下載或上傳時是 null */
  progress: SyncProgress | null;
  /** 雲端有比這一版新的格式（要提示更新 App） */
  newer: boolean;
  /** 第一次同步、本機與雲端不一樣、等使用者選留哪邊的物件與不一樣的欄位 */
  held: { object: SyncObject; fields: string[] }[];
}

export class SyncRunner {
  readonly #state: SyncState;
  readonly #local: LocalSide;
  readonly #backend: SyncBackend;
  readonly #store: StateStore;

  #stopped = true;
  #stops: (() => void)[] = [];
  #running = false;
  #again = false;
  #failures = 0;
  #retryAt: number | null = null;
  #lastStart = 0;
  #pushTimer: ReturnType<typeof setTimeout> | undefined;
  #pushDeadline: number | null = null;
  #pollTimer: ReturnType<typeof setTimeout> | undefined;
  #retryTimer: ReturnType<typeof setTimeout> | undefined;
  #queueTimer: ReturnType<typeof setTimeout> | undefined;
  #listeners = new Set<(report: SyncReport) => void>();

  report: SyncReport = {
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
  #tidied = false;

  constructor(state: SyncState, local: LocalSide, backend: SyncBackend, store: StateStore) {
    this.#state = state;
    this.#local = local;
    this.#backend = backend;
    this.#store = store;
  }

  /** 狀態變了就呼叫 listener；回傳取消訂閱的函式。 */
  subscribe(listener: (report: SyncReport) => void): () => void {
    this.#listeners.add(listener);
    listener(this.report);
    return () => this.#listeners.delete(listener);
  }

  /** 開始即時同步：所有本機物件排進待上傳（沒變的不會上傳），接著馬上同步一輪。 */
  async start(): Promise<void> {
    if (!this.#stopped) return;
    this.#stopped = false;
    this.#stops.push(onLocalChange((object, at) => this.#noteLocal(object, at)));

    const prefKeys = new Set<string>(Object.values(SYNCED_PREFS).map((spec) => spec.key));
    const onStorage = (event: StorageEvent) => {
      if (event.key === null || prefKeys.has(event.key)) this.#noteLocal(PREFS_OBJECT, Date.now());
    };
    const onVisibility = () => {
      if (document.visibilityState === 'visible') this.#syncIfStale();
      else clearTimeout(this.#pollTimer);
    };
    const onFocus = () => this.#syncIfStale();
    const onOnline = () => {
      this.#retryAt = null;
      void this.syncNow();
    };
    window.addEventListener('storage', onStorage);
    document.addEventListener('visibilitychange', onVisibility);
    window.addEventListener('focus', onFocus);
    window.addEventListener('online', onOnline);
    this.#stops.push(() => {
      window.removeEventListener('storage', onStorage);
      document.removeEventListener('visibilitychange', onVisibility);
      window.removeEventListener('focus', onFocus);
      window.removeEventListener('online', onOnline);
    });

    this.#emit({ status: 'idle' });
    for (const object of await this.#local.objects()) {
      if (!this.#state.pending.has(object)) this.#state.pending.set(object, UNKNOWN_TIME);
    }
    if (!this.#stopped) await this.syncNow();
  }

  /** 停止：計時器與監聽全部拿掉。進行中的那一輪會跑完。已經停了就什麼都不做（不再通知）。 */
  stop(): void {
    if (this.#stopped) return;
    this.#stopped = true;
    for (const stop of this.#stops.splice(0)) stop();
    clearTimeout(this.#pushTimer);
    clearTimeout(this.#pollTimer);
    clearTimeout(this.#retryTimer);
    clearTimeout(this.#queueTimer);
    this.#pushDeadline = null;
    this.#emit({ status: 'off' });
  }

  /** 馬上同步一輪；正在跑的話，跑完再補一輪。 */
  async syncNow(): Promise<void> {
    if (this.#stopped) return;
    if (this.#running) {
      this.#again = true;
      return;
    }
    clearTimeout(this.#pushTimer);
    clearTimeout(this.#pollTimer);
    clearTimeout(this.#retryTimer);
    this.#pushDeadline = null;
    this.#running = true;
    this.#lastStart = Date.now();
    this.#emit({ status: 'syncing' });
    try {
      const result = await syncOnce(this.#state, this.#local, this.#backend, this.#store, Date.now(), (progress) =>
        this.#emit({ progress }),
      );
      this.#failures = 0;
      this.#retryAt = null;
      // 套回了別台的東西（或這次啟動第一輪）就整理一次：同名資料夾、重複的紀錄。整理出錯不算同步失敗。
      if (this.#local.tidy && (result.applied > 0 || !this.#tidied)) {
        this.#tidied = true;
        await this.#local.tidy().catch((error: unknown) => console.warn('同步後整理失敗', error));
      }
      this.#emit({
        status: 'idle',
        lastSync: Date.now(),
        lastResult: result,
        lastError: null,
        errorKind: null,
        progress: null,
        newer: this.report.newer || result.newer,
        held: this.#heldList(),
      });
    } catch (error) {
      this.#failures += 1;
      const wait = Math.min(BACKOFF_MIN_MS * 2 ** (this.#failures - 1), BACKOFF_MAX_MS);
      this.#retryAt = Date.now() + wait;
      const kind = error && typeof error === 'object' && 'kind' in error ? String(error.kind) : null;
      this.#emit({
        status: 'error',
        lastError: error instanceof Error ? error.message : String(error),
        errorKind: kind,
        progress: null,
      });
    } finally {
      this.#running = false;
    }
    if (this.#stopped) return;
    if (this.#again) {
      this.#again = false;
      void this.syncNow();
      return;
    }
    if (this.#retryAt !== null) {
      this.#retryTimer = setTimeout(() => void this.syncNow(), this.#retryAt - Date.now());
      return;
    }
    // 這一輪進行中又有的修改，照常延遲送出。
    if (this.#state.pending.size > 0 || this.#state.unsent.size > 0) this.#schedulePush();
    this.#schedulePoll();
  }

  /**
   * 關閉 App 前送出最後一輪：等進行中的那一輪跑完；還有沒上傳的就不管退避、馬上再跑一輪。
   * 呼叫端自己決定等多久（Rust 最多等 5 秒就關）。
   */
  async flush(): Promise<void> {
    if (this.#stopped) return;
    while (this.#running) await new Promise((resolve) => setTimeout(resolve, 50));
    if (this.#state.pending.size === 0 && this.#state.unsent.size === 0) return;
    this.#retryAt = null;
    await this.syncNow();
  }

  /** 使用者選了第一次同步留哪邊（設定頁的詢問）：記下選擇後馬上同步。 */
  async chooseFirstSync(object: SyncObject, choice: FirstSyncChoice): Promise<void> {
    chooseFirstSync(this.#state, object, choice);
    await this.#store.saveChoices(this.#state.held, this.#state.choices);
    await this.#store.saveQueue(this.#state.pending, this.#state.unsent);
    this.#emit({ held: this.#heldList() });
    await this.syncNow();
  }

  #heldList(): SyncReport['held'] {
    return [...this.#state.held].map(([object, fields]) => ({ object, fields }));
  }

  #noteLocal(object: SyncObject, at: number): void {
    if (this.#stopped) return;
    const fresh = !this.#state.pending.has(object);
    this.#state.pending.set(object, at);
    if (fresh) this.#emit({});
    clearTimeout(this.#queueTimer);
    this.#queueTimer = setTimeout(
      () => void this.#store.saveQueue(this.#state.pending, this.#state.unsent).catch(() => {}),
      QUEUE_SAVE_MS,
    );
    this.#schedulePush();
  }

  #schedulePush(): void {
    const now = Date.now();
    this.#pushDeadline ??= now + PUSH_MAX_DELAY_MS;
    let when = Math.min(now + PUSH_DELAY_MS, this.#pushDeadline);
    // 退避期間不提早重試。
    if (this.#retryAt !== null) when = Math.max(when, this.#retryAt);
    clearTimeout(this.#pushTimer);
    this.#pushTimer = setTimeout(() => void this.syncNow(), when - now);
  }

  #schedulePoll(): void {
    clearTimeout(this.#pollTimer);
    if (document.visibilityState !== 'visible') return;
    this.#pollTimer = setTimeout(() => void this.syncNow(), POLL_MS);
  }

  /** 回到前景：剛同步過、或在退避中就不急著再跑。 */
  #syncIfStale(): void {
    if (this.#retryAt !== null) return;
    if (Date.now() - this.#lastStart < FOCUS_MIN_GAP_MS) {
      // 在背景時拉的計時器停了，回來時重新排上。
      if (!this.#running) this.#schedulePoll();
      return;
    }
    void this.syncNow();
  }

  #emit(patch: Partial<SyncReport>): void {
    const queued = new Set<SyncObject>([...this.#state.pending.keys(), ...this.#state.unsent]).size;
    this.report = { ...this.report, ...patch, queued };
    for (const listener of this.#listeners) listener(this.report);
  }
}
