/**
 * 雲端那一端（Rust 的 src-tauri/src/sync/）：登入、中斷連結，以及同步引擎用的後端。
 * 權杖只在 Rust 裡，這裡只拿得到「列出變更、讀、寫」與帳號名稱。
 */

import type { SyncBackend } from './engine';

export type CloudProvider = 'google' | 'dropbox' | 'onedrive';

export interface CloudConnection {
  provider: CloudProvider;
  /** 雲端位置的代號（google:<帳號>、dropbox:<帳號>、onedrive:<App 資料夾>）；跟同步狀態記的不同時，同步狀態整個重來。 */
  location: string;
  name: string | null;
  email: string | null;
}

export interface CloudStatus {
  /** 這份建置能用的雲端；自行編譯、沒有用戶端設定的版本是空的。 */
  providers: CloudProvider[];
  connection: CloudConnection | null;
}

/** auth＝授權失效要重新連結；offline＝連不上；busy＝雲端忙碌或限流；cancelled＝取消登入；other＝其他。 */
export type CloudErrorKind = 'auth' | 'offline' | 'busy' | 'cancelled' | 'other';

export class CloudError extends Error {
  readonly kind: CloudErrorKind;

  constructor(kind: CloudErrorKind, message: string) {
    super(message);
    this.kind = kind;
  }
}

const KINDS: readonly CloudErrorKind[] = ['auth', 'offline', 'busy', 'cancelled', 'other'];

function toCloudError(error: unknown): CloudError {
  if (error && typeof error === 'object' && 'message' in error) {
    const kind = (error as { kind?: unknown }).kind;
    return new CloudError(
      KINDS.includes(kind as CloudErrorKind) ? (kind as CloudErrorKind) : 'other',
      String((error as { message: unknown }).message),
    );
  }
  return new CloudError('other', typeof error === 'string' ? error : String(error));
}

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke } = await import('@tauri-apps/api/core');
  try {
    return await invoke<T>(command, args);
  } catch (error) {
    throw toCloudError(error);
  }
}

export const cloud = {
  status: () => call<CloudStatus>('sync_status'),
  /** 開瀏覽器登入，等使用者按允許；取消時丟 kind=cancelled。 */
  login: (provider: CloudProvider) => call<CloudConnection>('sync_login', { provider }),
  cancelLogin: () => call<void>('sync_login_cancel'),
  /** Dropbox 的回呼埠都被佔用時（收到 PASTE_EVENT），把 Dropbox 網頁上顯示的授權碼送回 Rust。 */
  pasteCode: (code: string) => call<void>('sync_login_paste', { code }),
  /** 刪掉這台的權杖與連結資訊（不向雲端撤銷，其他裝置照常同步）。 */
  logout: () => call<void>('sync_logout'),
  /** 開著同步時，關閉主視窗前 Rust 會先送 sync-flush 事件，等 closeReady。 */
  setActive: (active: boolean) => call<void>('sync_set_active', { active }),
  closeReady: () => call<void>('sync_close_ready'),
};

/** 同步引擎用的雲端後端：路徑與文字交給 Rust。 */
export class TauriBackend implements SyncBackend {
  changes(cursor: string | null): Promise<{ paths: string[]; cursor: string }> {
    return call('sync_changes', { cursor });
  }

  read(path: string): Promise<string | null> {
    return call('sync_read', { path });
  }

  write(path: string, text: string): Promise<void> {
    return call('sync_write', { path, text });
  }
}

/** Rust 要使用者貼授權碼時送的事件（內容是雲端代號）。 */
export const PASTE_EVENT = 'sync-login-paste';

export const PROVIDER_LABEL: Record<CloudProvider, string> = {
  google: 'Google 雲端硬碟',
  dropbox: 'Dropbox',
  onedrive: 'OneDrive',
};

/** 登入用的帳號種類（按鈕「用 … 帳號連結」、授權失效的說明）。 */
export const ACCOUNT_LABEL: Record<CloudProvider, string> = {
  google: 'Google',
  dropbox: 'Dropbox',
  onedrive: 'Microsoft',
};

/** 各家帳戶裡管理已連結應用程式的頁面：要讓所有電腦都停止同步時到這裡移除。 */
export const CONNECTED_APPS_URL: Record<CloudProvider, string> = {
  google: 'https://myaccount.google.com/connections',
  dropbox: 'https://www.dropbox.com/account/connected_apps',
  onedrive: 'https://account.live.com/consent/Manage',
};
