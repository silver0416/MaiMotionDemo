import type { IconName } from '../components/Icon.svelte';

export type ToastTone = 'busy' | 'ok' | 'warn' | 'error' | 'info';

/** 通知上方的示意圖（Toaster 依名稱挑元件）。 */
export type ToastArt = 'slide-to-cloud' | 'hand-glove';

export interface ToastAction {
  label: string;
  /** 預設是重新整理圖示。 */
  icon?: IconName;
  run: () => void;
}

export interface Toast {
  id: string;
  tone: ToastTone;
  title: string;
  body?: string;
  /** sticky 的通知要使用者自己關；其餘幾秒後自動消失。 */
  sticky?: boolean;
  action?: ToastAction;
  /** 0–100：在文字下方顯示進度條。 */
  progress?: number;
  /** 精簡模式下一般通知的內文算說明、不顯示；這則的內文就是重點時設 true（例：精簡模式介紹）。 */
  keepBody?: boolean;
  /** 通知上的開關（畫成 switch，一個一列），例：精簡模式介紹上的「詳細模式」。 */
  toggles?: ToastToggle[];
  /** 通知上方滿版的示意圖；下面的文字與按鈕照常。 */
  art?: ToastArt;
}

export interface ToastToggle {
  label: string;
  /** 目前是否打開；在畫面上讀取，狀態改了開關跟著變。 */
  checked: () => boolean;
  set: (on: boolean) => void;
}

const AUTO_DISMISS_MS = 4000;

/** 右下角的狀態通知。同一個 id 再次 show 會原地取代內容，不會疊出第二則。 */
export class Toasts {
  items = $state<Toast[]>([]);

  #timers = new Map<string, ReturnType<typeof setTimeout>>();

  show(toast: Toast): void {
    this.#clearTimer(toast.id);
    const index = this.items.findIndex((item) => item.id === toast.id);
    if (index >= 0) this.items[index] = toast;
    else this.items.push(toast);
    if (!toast.sticky && toast.tone !== 'busy') {
      this.#timers.set(
        toast.id,
        setTimeout(() => this.dismiss(toast.id), AUTO_DISMISS_MS),
      );
    }
  }

  dismiss(id: string): void {
    this.#clearTimer(id);
    this.items = this.items.filter((item) => item.id !== id);
  }

  #clearTimer(id: string): void {
    const timer = this.#timers.get(id);
    if (timer !== undefined) clearTimeout(timer);
    this.#timers.delete(id);
  }
}

export const toasts = new Toasts();
