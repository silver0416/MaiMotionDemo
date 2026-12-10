import {
  appDistribution,
  appPackage,
  checkForUpdate,
  downloadUpdate,
  isDesktop,
  openExternalUrl,
  previousVersion,
  restartToUpdate,
  settlePreviousVersion,
} from '../lib/api';
import type { AppDistribution, AppPackage, DownloadedUpdate, UpdateInfo } from '../lib/types';
import { formatBytes, listenEvent } from '../lib/video';
import { releaseNotes } from './releaseNotes.svelte';
import { toasts, type ToastAction } from './toasts.svelte';

const STORAGE_KEY = 'maimotion.update-check.v1';
export const RELEASES_URL = 'https://github.com/silver0416/MaiMotionDemo/releases';

const DISTRIBUTION_LABEL: Record<AppDistribution, string> = {
  portable: 'Portable',
  installed: 'Installer',
  dev: 'Dev',
  preview: 'Preview',
};

/**
 * 「應用程式種類」顯示的名稱。Linux 有兩種包裝，更新方式不同，直接寫出是哪一種；
 * 其他平台照發佈通路。
 */
export function distributionLabel(distribution: AppDistribution, pkg: AppPackage): string {
  if (distribution === 'dev' || distribution === 'preview') return DISTRIBUTION_LABEL[distribution];
  if (pkg === 'appimage') return 'AppImage';
  if (pkg === 'deb') return 'deb';
  return DISTRIBUTION_LABEL[distribution];
}

/** Rust 在使用者於系統的密碼視窗按取消時回傳的字串（self_update.rs 的 INSTALL_CANCELLED）。 */
const INSTALL_CANCELLED = '已取消安裝';

/** 不能在程式內更新時，新版要怎麼換（「設定 → 版本與更新」與新版通知共用）。 */
export function manualUpdateHint(distribution: AppDistribution, pkg: AppPackage): string {
  switch (pkg) {
    case 'deb':
      return '請到 GitHub 下載新版的 .deb 安裝，會直接取代舊版。';
    case 'appimage':
      return '請到 GitHub 下載新版的 AppImage 取代舊檔。';
    case 'app':
      return '請到 GitHub 下載新版，取代舊的 App。';
    case 'exe':
      return distribution === 'installed' ? '請到 GitHub 下載新版安裝。' : '請到 GitHub 下載新版 exe 取代舊檔。';
    default:
      return '請到 GitHub 下載新版。';
  }
}

/** 版本檢查狀態：啟動時自動查一次（桌面版限定），設定頁可手動再查。 */
class UpdateState {
  distribution = $state<AppDistribution>('preview');
  /** 包裝方式（exe、AppImage、deb…）；更新的說明文字依此而定。 */
  pkg = $state<AppPackage>('preview');
  checking = $state(false);
  result = $state<UpdateInfo | null>(null);
  error = $state<string | null>(null);
  lastChecked = $state<number | null>(null);
  /** 程式內更新：下載進度、下載好的檔案與錯誤。 */
  downloading = $state(false);
  progress = $state<{ downloaded: number; total: number } | null>(null);
  downloaded = $state<DownloadedUpdate | null>(null);
  downloadError = $state<string | null>(null);
  restarting = $state(false);
  #initialized = false;

  /** 「應用程式種類」顯示的名稱。 */
  get label(): string {
    return distributionLabel(this.distribution, this.pkg);
  }

  /** 不能在程式內更新時的說明。 */
  get manualHint(): string {
    return manualUpdateHint(this.distribution, this.pkg);
  }

  /**
   * 這一版有可下載的檔案才能在程式內更新：Portable 版（Windows 的 exe、Linux 的 AppImage），
   * 以及 Linux 的 .deb（系統上要有 pkexec 與 apt-get，Rust 才會給檔案）。
   */
  get canSelfUpdate(): boolean {
    const supported = this.distribution === 'portable' || this.pkg === 'deb';
    return supported && !!this.result?.hasUpdate && !!this.result.asset;
  }

  /** .deb：下載後不是換檔案，而是用管理員權限安裝。 */
  get installsPackage(): boolean {
    return this.pkg === 'deb';
  }

  /** 還沒下載時的說明。 */
  get downloadHint(): string {
    return this.installsPackage
      ? '下載後會請你輸入管理員密碼來安裝，裝好就自動重新啟動。'
      : '會下載到目前程式所在的資料夾，完成後重新啟動就換成新版。';
  }

  /** 下載好之後的說明。 */
  get readyHint(): string {
    const file = this.downloaded;
    if (this.installsPackage) return '安裝時會跳出系統的視窗請你輸入管理員密碼，裝好就自動重新啟動。';
    if (file?.fallback) {
      return `程式所在的資料夾不能寫入，已下載到「下載」資料夾（${file.name}）。重新啟動會開啟新版。`;
    }
    return '重新啟動就會換成新版，舊版可以在新版開啟後刪除。';
  }

  /** 下載好之後那顆按鈕的字。 */
  get restartLabel(): string {
    return this.installsPackage ? '安裝並重新啟動' : '重新啟動';
  }

  get percent(): number {
    if (!this.progress || this.progress.total <= 0) return 0;
    return Math.min(100, Math.round((100 * this.progress.downloaded) / this.progress.total));
  }

  async init(): Promise<void> {
    if (this.#initialized) return;
    this.#initialized = true;
    this.lastChecked = readLastChecked();
    try {
      this.distribution = await appDistribution();
    } catch {
      this.distribution = isDesktop() ? 'portable' : 'preview';
    }
    this.pkg = await appPackage();
  }

  /** 每次開啟都自動檢查一次；開發與瀏覽器預覽版不查。 */
  shouldAutoCheck(): boolean {
    if (!isDesktop()) return false;
    return this.distribution !== 'dev' && this.distribution !== 'preview';
  }

  /**
   * 查一次 GitHub Releases。失敗時把錯誤字串放在 `error`，不拋出，
   * 呼叫端（啟動自動檢查）可選擇靜默忽略，設定頁則顯示錯誤。
   */
  async check(): Promise<UpdateInfo | null> {
    if (!isDesktop() || this.checking) return this.result;
    this.checking = true;
    this.error = null;
    try {
      const info = await checkForUpdate();
      this.result = info;
      this.lastChecked = Date.now();
      writeLastChecked(this.lastChecked);
      return info;
    } catch (error) {
      this.error = typeof error === 'string' ? error : String(error);
      return null;
    } finally {
      this.checking = false;
    }
  }

  /** 下載新版；進度與結果以右下角通知顯示。成功回傳 true。 */
  async download(): Promise<boolean> {
    const asset = this.result?.asset;
    if (!asset || this.downloading) return false;
    if (this.downloaded) {
      this.#announceReady();
      return true;
    }
    toasts.dismiss('update-available');
    this.downloading = true;
    this.downloadError = null;
    this.progress = { downloaded: 0, total: asset.size };
    const version = this.result?.latest ?? '';
    const show = () =>
      toasts.show({
        id: 'update-download',
        tone: 'busy',
        title: `正在下載 v${version}`,
        body: `${formatBytes(this.progress?.downloaded)} / ${formatBytes(this.progress?.total)}・${this.percent}%`,
        sticky: true,
        progress: this.percent,
      });
    show();
    let lastPercent = -1;
    const stop = await listenEvent<{ downloaded: number; total: number }>('update-download-progress', (progress) => {
      this.progress = progress;
      if (this.percent !== lastPercent) {
        lastPercent = this.percent;
        show();
      }
    });
    try {
      this.downloaded = await downloadUpdate($state.snapshot(asset));
      this.#announceReady();
      return true;
    } catch (error) {
      this.downloadError = typeof error === 'string' ? error : String(error);
      toasts.show({
        id: 'update-download',
        tone: 'error',
        title: '更新下載失敗',
        body: this.downloadError,
        sticky: true,
        action: { label: '到 GitHub 下載', icon: 'external-link', run: () => void this.openDownload() },
      });
      return false;
    } finally {
      stop();
      this.downloading = false;
    }
  }

  #announceReady(): void {
    const file = this.downloaded;
    if (!file) return;
    toasts.show({
      id: 'update-download',
      tone: 'ok',
      title: `v${this.result?.latest ?? ''} 已下載`,
      body: this.readyHint,
      sticky: true,
      action: { label: this.restartLabel, icon: 'refresh-cw', run: () => void this.restart() },
    });
  }

  /** 開啟新版並關閉目前的程式。.deb 先安裝（要輸入管理員密碼），裝好才重新啟動。 */
  async restart(): Promise<void> {
    if (!this.downloaded || this.restarting) return;
    this.restarting = true;
    if (this.installsPackage) {
      toasts.show({
        id: 'update-download',
        tone: 'busy',
        title: `正在安裝 v${this.result?.latest ?? ''}`,
        body: '請在系統跳出的視窗輸入管理員密碼。裝好之後會自動重新啟動。',
        // 密碼視窗可能被其他視窗蓋住，這句說明不隨「顯示說明文字」的設定隱藏。
        keepBody: true,
        sticky: true,
      });
    }
    try {
      await restartToUpdate();
    } catch (error) {
      this.restarting = false;
      const message = typeof error === 'string' ? error : String(error);
      if (message === INSTALL_CANCELLED) {
        // 在密碼視窗按了取消：回到「已下載」，可以再按一次。
        this.#announceReady();
        return;
      }
      toasts.show({
        id: 'update-download',
        tone: 'error',
        title: this.installsPackage ? '新版沒有安裝成功' : '無法開啟新版',
        body: message,
        sticky: true,
        action: this.installsPackage
          ? { label: '再試一次', icon: 'refresh-cw', run: () => void this.restart() }
          : undefined,
      });
    }
  }

  /**
   * 透過程式內更新重新啟動後，自動刪除舊版的檔案（exe 或 AppImage）。
   * 完成提醒帶「查看更新內容」：列出舊版（不含）到這一版（含）之間每一版的發布說明。
   */
  async removePrevious(): Promise<void> {
    if (!isDesktop()) return;
    const previous = await previousVersion().catch(() => null);
    if (!previous) return;
    const { path } = previous;
    const name = path.split(/[\\/]/).pop() ?? path;
    const version = await import('../lib/api').then(({ appVersion }) => appVersion());
    releaseNotes.remember(previous.version, version);
    const notes: ToastAction = {
      label: '查看更新內容',
      icon: 'file-text',
      run: () => {
        toasts.dismiss('update-previous');
        releaseNotes.show(previous.version, version);
      },
    };
    if (!path) {
      // .deb：套件已經把舊版換掉，沒有舊檔要刪。
      await settlePreviousVersion(false).catch(() => {});
      toasts.show({
        id: 'update-previous',
        tone: 'ok',
        title: `已更新到 v${version}`,
        body: previous.version ? `已從 v${previous.version} 安裝新版。` : '新版已安裝完成。',
        sticky: true,
        action: notes,
      });
      return;
    }
    try {
      await settlePreviousVersion(true);
      toasts.show({
        id: 'update-previous',
        tone: 'ok',
        title: `已更新到 v${version}`,
        body: `已移除舊版 ${name}。`,
        sticky: true,
        action: notes,
      });
    } catch (error) {
      toasts.show({
        id: 'update-previous',
        tone: 'warn',
        title: `已更新到 v${version}，但舊版沒有移除`,
        body: `${typeof error === 'string' ? error : String(error)}。可以之後自己刪除 ${path}。`,
        sticky: true,
        action: notes,
      });
    }
  }

  /** 開啟新版下載頁；還沒檢查過就開 Releases 總覽。 */
  async openDownload(): Promise<void> {
    await openExternalUrl(this.result?.url ?? RELEASES_URL);
  }
}

function readLastChecked(): number | null {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as unknown;
    if (parsed && typeof parsed === 'object' && typeof (parsed as { at?: unknown }).at === 'number') {
      return (parsed as { at: number }).at;
    }
    return null;
  } catch {
    return null;
  }
}

function writeLastChecked(at: number): void {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify({ at }));
  } catch {
    // 存不到只影響下次啟動是否自動再查，不擋更新提示。
  }
}

export const updateState = new UpdateState();
