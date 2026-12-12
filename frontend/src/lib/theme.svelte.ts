/**
 * 外觀：深淺模式與配色。依 Claude Design「配色與字體組合」定案保留四組配色，
 * 三組深色（預設、機台霓虹、暖墨）可選，淺色固定用「淺色工作室」。
 * 另有「說明文字 → 詳細模式」（2026-11-09 使用者要求說明可以整個關掉）：關掉就是精簡模式，<html data-help="off">，
 * 標了 .help 的操作說明與提示一律不顯示（見 app.css）。v1.2.0 起預設精簡模式；
 * 從舊版更新上來的人第一次開啟時會跳一則介紹（見 state/conciseIntro.ts）。
 *
 * 「手部樣式」（2026-12-12 使用者要求）：盤面上的手畫成圓圈加 L／R（預設）或白手套。
 * 更新上來的人第一次開啟時會跳一則通知，上面有換成手掌樣式的開關（見 state/handStyleIntro.ts）。
 * 「手部尺寸」：盤面上手的顯示大小（百分比）；只是顯示，不影響左右手分配與判定。
 *
 * 存在 localStorage：主視窗與影片同步視窗同源，啟動時同步讀取（避免先閃一次預設配色），
 * 並透過 storage 事件在兩個視窗之間同步。讀寫經過 lib/prefs.ts（跨裝置同步的偏好）。
 */

import { onPrefChange, readPrefJson, writePrefJson } from './prefs';

export type Appearance = 'system' | 'dark' | 'light';
export type DarkPalette = 'classic' | 'neon' | 'ink';
export type Palette = DarkPalette | 'studio';
/** 盤面上手的樣式：glove＝白手套，circle＝圓圈加 L／R。 */
export type HandStyle = 'glove' | 'circle';

export interface PaletteInfo<Id extends Palette = Palette> {
  id: Id;
  label: string;
  hint: string;
  /** 設定頁的色票：背景、面板、左手、右手、換手。 */
  swatches: readonly string[];
}

export const DARK_PALETTES: readonly PaletteInfo<DarkPalette>[] = [
  {
    id: 'classic',
    label: '預設',
    hint: '冷灰底，粉與藍，系統字型。',
    swatches: ['#0b0d11', '#14181e', '#f2679d', '#4fb8f5', '#f0b429'],
  },
  {
    id: 'neon',
    label: '機台霓虹',
    hint: '偏藍紫的黑，洋紅與青更飽和，數字用 Chakra Petch。',
    swatches: ['#0a0a14', '#13131f', '#ff5fb3', '#3fd6f0', '#ffd23f'],
  },
  {
    id: 'ink',
    label: '暖墨',
    hint: '暖灰底，珊瑚與青綠取代粉藍，標題用楷體。',
    swatches: ['#100e0c', '#1a1714', '#f47a6b', '#4cc3b0', '#f2b350'],
  },
];

export const LIGHT_PALETTE: PaletteInfo<'studio'> = {
  id: 'studio',
  label: '淺色工作室',
  hint: '淺底適合白天與投影，盤面保持黑色。',
  swatches: ['#e9e9e6', '#f7f7f5', '#d63c7a', '#1f72c9', '#d9861a'],
};

export const APPEARANCES: readonly { id: Appearance; label: string }[] = [
  { id: 'system', label: '跟隨系統' },
  { id: 'dark', label: '深色' },
  { id: 'light', label: '淺色' },
];

export const HAND_STYLES: readonly { id: HandStyle; label: string; hint: string }[] = [
  { id: 'circle', label: '圓圈', hint: '圓圈加 L／R，外側的弧線是手指朝的方向。' },
  { id: 'glove', label: '手掌', hint: '白手套，袖口是左右手的顏色，會跟著手的方向轉。' },
];

/** 手的顯示大小（百分比）的範圍；100 是原本的大小。 */
export const HAND_SCALE_RANGE = { min: 60, max: 160, step: 5 } as const;

function clampHandScale(value: number): number {
  const { min, max, step } = HAND_SCALE_RANGE;
  return Math.min(max, Math.max(min, Math.round(value / step) * step));
}

/** help：詳細模式（顯示說明文字）。v1.2.0 起預設關掉＝精簡模式；舊存檔沒有這一項時也是精簡模式（使用者 2026-11-09 指定）。 */
/** dark：深色配色預設是「預設」（classic，原本叫「現狀」）；2026-11-15 使用者指定，之前是機台霓虹。 */
/** hands：手的樣式預設是圓圈（2026-12-12 使用者指定）；舊存檔沒有這一項時也是圓圈。 */
const DEFAULTS = {
  appearance: 'system' as Appearance,
  dark: 'classic' as DarkPalette,
  help: false,
  hands: 'circle' as HandStyle,
  handScale: 100,
};

function load(): {
  appearance: Appearance;
  dark: DarkPalette;
  help: boolean;
  hands: HandStyle;
  handScale: number;
} {
  const raw = readPrefJson('theme');
  if (raw && typeof raw === 'object') {
    const { appearance, dark, help, hands, handScale } = raw as Record<string, unknown>;
    return {
      appearance: APPEARANCES.some((item) => item.id === appearance)
        ? (appearance as Appearance)
        : DEFAULTS.appearance,
      dark: DARK_PALETTES.some((item) => item.id === dark) ? (dark as DarkPalette) : DEFAULTS.dark,
      help: typeof help === 'boolean' ? help : DEFAULTS.help,
      hands: HAND_STYLES.some((item) => item.id === hands) ? (hands as HandStyle) : DEFAULTS.hands,
      handScale:
        typeof handScale === 'number' && Number.isFinite(handScale)
          ? clampHandScale(handScale)
          : DEFAULTS.handScale,
    };
  }
  // 讀不到就用預設外觀。
  return { ...DEFAULTS };
}

const systemQuery =
  typeof matchMedia === 'function' ? matchMedia('(prefers-color-scheme: light)') : null;

class ThemeState {
  appearance = $state<Appearance>(DEFAULTS.appearance);
  dark = $state<DarkPalette>(DEFAULTS.dark);
  /** 詳細模式：顯示操作說明與提示；關掉（精簡模式）時只留標題、數字、狀態與警告。 */
  help = $state(DEFAULTS.help);
  /** 盤面上手的樣式。 */
  hands = $state<HandStyle>(DEFAULTS.hands);
  /** 盤面上手的顯示大小（百分比）。 */
  handScale = $state(DEFAULTS.handScale);
  /** 系統目前是不是淺色；跟隨系統時用。 */
  systemLight = $state(systemQuery?.matches ?? false);

  readonly scheme = $derived<'dark' | 'light'>(
    this.appearance === 'light' || (this.appearance === 'system' && this.systemLight) ? 'light' : 'dark',
  );
  readonly palette = $derived<Palette>(this.scheme === 'light' ? 'studio' : this.dark);

  constructor() {
    const stored = load();
    this.appearance = stored.appearance;
    this.dark = stored.dark;
    this.help = stored.help;
    this.hands = stored.hands;
    this.handScale = stored.handScale;
  }

  setAppearance(next: Appearance) {
    this.appearance = next;
    this.save();
  }

  setDark(next: DarkPalette) {
    this.dark = next;
    this.save();
  }

  setHelp(next: boolean) {
    this.help = next;
    this.save();
  }

  setHands(next: HandStyle) {
    this.hands = next;
    this.save();
  }

  setHandScale(next: number) {
    if (!Number.isFinite(next)) return;
    this.handScale = clampHandScale(next);
    this.save();
  }

  private save() {
    // 無法保存時只影響下次啟動。
    writePrefJson('theme', {
      appearance: this.appearance,
      dark: this.dark,
      help: this.help,
      hands: this.hands,
      handScale: this.handScale,
    });
  }

  /** 套到 <html>：data-palette 決定 tokens，color-scheme 讓原生捲軸與輸入元件跟著深淺，data-help 決定說明文字顯示與否。 */
  apply() {
    const root = document.documentElement;
    root.dataset.palette = this.palette;
    root.dataset.scheme = this.scheme;
    root.dataset.help = this.help ? 'on' : 'off';
    root.style.colorScheme = this.scheme;
  }

  /** 啟動時呼叫一次：立即套用，之後跟著設定、系統深淺與另一個視窗的變更更新。 */
  start() {
    this.apply();
    systemQuery?.addEventListener('change', (event) => (this.systemLight = event.matches));
    onPrefChange('theme', () => {
      const stored = load();
      this.appearance = stored.appearance;
      this.dark = stored.dark;
      this.help = stored.help;
      this.hands = stored.hands;
      this.handScale = stored.handScale;
    });
    $effect.root(() => {
      $effect(() => this.apply());
    });
  }
}

export const theme = new ThemeState();
