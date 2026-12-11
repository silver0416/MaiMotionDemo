/**
 * 可以自訂的鍵盤快捷鍵（2026-12-10 使用者要求「設定中增加可以自己更換鍵盤快捷鍵」）。
 *
 * 只收 App 自己的單鍵快捷鍵：主視窗的播放與時間軸、標注分頁、影片同步視窗。
 * 跟著焦點走的慣例按鍵不在這裡、也不能改：Esc（取消、關閉）、Tab、對話框的 Enter／Ctrl+Enter、
 * 清單的 Ctrl+A／Ctrl+Space／Shift+F10、時間軸標籤的 F2／Delete、片段把手的方向鍵。
 *
 * 按鍵以實體位置（KeyboardEvent.code）記：Shift 會改變 event.key（Shift+1 是「!」），用 code 才分得清
 * 「1」和「Shift+1」。只支援單鍵或 Shift＋單鍵；Ctrl、Alt、⌘ 留給系統與文字輸入。
 */

export type ShortcutScope = 'main' | 'video';
export type ShortcutGroup = 'playback' | 'annotate' | 'video';

export interface Binding {
  code: string;
  shift: boolean;
}

interface ActionSpec {
  label: string;
  group: ShortcutGroup;
  /** 在哪個視窗有效；標注的按鍵在影片視窗按也會送到主視窗。 */
  scopes: readonly ShortcutScope[];
  defaults: readonly string[];
}

/** 順序就是設定頁列出的順序。 */
const ACTIONS = {
  'play.toggle': { label: '播放／暫停', group: 'playback', scopes: ['main'], defaults: ['Space'] },
  'play.back': { label: '後退 0.1 秒', group: 'playback', scopes: ['main'], defaults: ['ArrowLeft'] },
  'play.forward': { label: '前進 0.1 秒', group: 'playback', scopes: ['main'], defaults: ['ArrowRight'] },
  'play.backLong': { label: '後退 1 秒', group: 'playback', scopes: ['main'], defaults: ['Shift+ArrowLeft'] },
  'play.forwardLong': { label: '前進 1 秒', group: 'playback', scopes: ['main'], defaults: ['Shift+ArrowRight'] },
  'play.home': { label: '回到開頭', group: 'playback', scopes: ['main'], defaults: ['Home'] },
  'loop.toggle': { label: '開關循環片段', group: 'playback', scopes: ['main'], defaults: ['KeyL'] },
  'loop.start': { label: '目前時間設為片段起點', group: 'playback', scopes: ['main'], defaults: ['KeyI'] },
  'loop.end': { label: '目前時間設為片段終點', group: 'playback', scopes: ['main'], defaults: ['KeyO'] },
  'marker.add': { label: '在目前時間加標籤', group: 'playback', scopes: ['main'], defaults: ['KeyM'] },
  'marker.prev': { label: '跳到上一個標籤', group: 'playback', scopes: ['main'], defaults: ['BracketLeft'] },
  'marker.next': { label: '跳到下一個標籤', group: 'playback', scopes: ['main'], defaults: ['BracketRight'] },

  'annot.left': { label: '這一步標左手', group: 'annotate', scopes: ['main', 'video'], defaults: ['KeyA'] },
  'annot.right': { label: '這一步標右手', group: 'annotate', scopes: ['main', 'video'], defaults: ['KeyD'] },
  'annot.allLeft': { label: '整顆標左手', group: 'annotate', scopes: ['main', 'video'], defaults: ['Shift+KeyA'] },
  'annot.allRight': { label: '整顆標右手', group: 'annotate', scopes: ['main', 'video'], defaults: ['Shift+KeyD'] },
  'annot.confidence': { label: '切換這一步的信心', group: 'annotate', scopes: ['main', 'video'], defaults: ['KeyS'] },
  'annot.confirm': { label: '確認這一步的預填', group: 'annotate', scopes: ['main', 'video'], defaults: ['Enter'] },
  'annot.clear': {
    label: '清除這顆的標注',
    group: 'annotate',
    scopes: ['main', 'video'],
    defaults: ['Delete', 'Backspace'],
  },
  'annot.next': { label: '跳到下一步還沒確認的', group: 'annotate', scopes: ['main', 'video'], defaults: ['KeyN'] },
  'annot.lineNext': { label: '換下一種打法', group: 'annotate', scopes: ['main', 'video'], defaults: ['KeyB'] },
  'annot.linePrev': { label: '換上一種打法', group: 'annotate', scopes: ['main', 'video'], defaults: ['Shift+KeyB'] },
  'annot.group': { label: '分組（標第一顆／最後一顆）', group: 'annotate', scopes: ['main'], defaults: ['KeyG'] },

  'video.toggle': { label: '播放／暫停影片', group: 'video', scopes: ['video'], defaults: ['Space'] },
  'video.prevFrame': { label: '上一格', group: 'video', scopes: ['video'], defaults: ['ArrowLeft'] },
  'video.nextFrame': { label: '下一格', group: 'video', scopes: ['video'], defaults: ['ArrowRight'] },
  'video.back': { label: '後退 1 秒', group: 'video', scopes: ['video'], defaults: ['Shift+ArrowLeft'] },
  'video.forward': { label: '前進 1 秒', group: 'video', scopes: ['video'], defaults: ['Shift+ArrowRight'] },
  'video.replay': { label: '重播這顆 Note', group: 'video', scopes: ['video'], defaults: ['KeyR'] },
  'video.prevNote': { label: '上一顆 Note', group: 'video', scopes: ['video'], defaults: ['ArrowUp'] },
  'video.nextNote': { label: '下一顆 Note', group: 'video', scopes: ['video'], defaults: ['ArrowDown'] },
} as const satisfies Record<string, ActionSpec>;

export type ShortcutId = keyof typeof ACTIONS;
export type AnnotateShortcut = Extract<ShortcutId, `annot.${string}`>;

export const SHORTCUT_IDS = Object.keys(ACTIONS) as ShortcutId[];

export const SHORTCUT_GROUPS: { id: ShortcutGroup; label: string; desktop?: boolean }[] = [
  { id: 'playback', label: '播放與時間軸' },
  { id: 'annotate', label: '標注' },
  { id: 'video', label: '影片同步視窗', desktop: true },
];

export function isShortcutId(value: string): value is ShortcutId {
  return Object.hasOwn(ACTIONS, value);
}

export function actionLabel(id: ShortcutId): string {
  return ACTIONS[id].label;
}

export function actionGroup(id: ShortcutId): ShortcutGroup {
  return ACTIONS[id].group;
}

export function actionScopes(id: ShortcutId): readonly ShortcutScope[] {
  return ACTIONS[id].scopes;
}

/** 「Shift+KeyA」→ { code: 'KeyA', shift: true }；格式不對回傳 null。 */
export function parseBinding(text: string): Binding | null {
  const shift = text.startsWith('Shift+');
  const code = shift ? text.slice('Shift+'.length) : text;
  if (!/^[A-Za-z][A-Za-z0-9]*$/.test(code)) return null;
  return { code, shift };
}

export function bindingText(binding: Binding): string {
  return binding.shift ? `Shift+${binding.code}` : binding.code;
}

export function sameBinding(a: Binding, b: Binding): boolean {
  return a.code === b.code && a.shift === b.shift;
}

export function defaultBindings(id: ShortcutId): Binding[] {
  return ACTIONS[id].defaults.map((text) => parseBinding(text)).filter((binding) => binding !== null);
}

/** 自訂過的動作：id → 按鍵（空陣列＝拿掉快捷鍵）。沒列的照預設。 */
export type ShortcutOverrides = Partial<Record<ShortcutId, string[]>>;

/** 從存檔讀回：不認得的動作與壞掉的按鍵丟掉。 */
export function cleanOverrides(raw: unknown): ShortcutOverrides {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return {};
  const result: ShortcutOverrides = {};
  for (const [id, value] of Object.entries(raw as Record<string, unknown>)) {
    if (!isShortcutId(id) || !Array.isArray(value)) continue;
    result[id] = value.filter((item): item is string => typeof item === 'string' && parseBinding(item) !== null);
  }
  return result;
}

export function bindingsOf(id: ShortcutId, overrides: ShortcutOverrides): Binding[] {
  const custom = overrides[id];
  if (!custom) return defaultBindings(id);
  return custom.map((text) => parseBinding(text)).filter((binding) => binding !== null);
}

export function isCustomized(id: ShortcutId, overrides: ShortcutOverrides): boolean {
  const custom = overrides[id];
  if (!custom) return false;
  const now = custom.join(' ');
  return now !== ACTIONS[id].defaults.join(' ');
}

function shareScope(a: ShortcutId, b: ShortcutId): boolean {
  return ACTIONS[a].scopes.some((scope) => (ACTIONS[b].scopes as readonly ShortcutScope[]).includes(scope));
}

/**
 * 按下的鍵對應哪個動作。先找完全相符的；按著 Shift 又沒有動作用到「Shift+這個鍵」時，
 * 照沒按 Shift 找（舊版 Shift+L 也會開關循環，沿用）。
 */
export function matchShortcut(
  event: Pick<KeyboardEvent, 'code' | 'shiftKey'>,
  scope: ShortcutScope,
  overrides: ShortcutOverrides,
): ShortcutId | null {
  const find = (shift: boolean) =>
    SHORTCUT_IDS.find(
      (id) =>
        (ACTIONS[id].scopes as readonly ShortcutScope[]).includes(scope) &&
        bindingsOf(id, overrides).some((binding) => binding.code === event.code && binding.shift === shift),
    ) ?? null;
  return find(event.shiftKey) ?? (event.shiftKey ? find(false) : null);
}

/** 不能設成快捷鍵的鍵：Esc 與 Tab 有固定用途，修飾鍵單獨按沒有意義。 */
const RESERVED = new Set([
  'Escape',
  'Tab',
  'ShiftLeft',
  'ShiftRight',
  'ControlLeft',
  'ControlRight',
  'AltLeft',
  'AltRight',
  'MetaLeft',
  'MetaRight',
  'CapsLock',
  'ContextMenu',
  'Fn',
  'FnLock',
  'NumLock',
  'ScrollLock',
  'Unidentified',
  '',
]);

export type CaptureResult = { ok: true; binding: Binding } | { ok: false; reason: 'modifier' | 'reserved' };

/** 設定頁錄新按鍵時，把按下的鍵轉成 Binding。 */
export function bindingFromEvent(
  event: Pick<KeyboardEvent, 'code' | 'shiftKey' | 'ctrlKey' | 'altKey' | 'metaKey'>,
): CaptureResult {
  if (RESERVED.has(event.code)) return { ok: false, reason: 'reserved' };
  if (event.ctrlKey || event.altKey || event.metaKey) return { ok: false, reason: 'modifier' };
  if (!parseBinding(event.code)) return { ok: false, reason: 'reserved' };
  return { ok: true, binding: { code: event.code, shift: event.shiftKey } };
}

/**
 * 把 id 的按鍵換成 binding：同一個視窗裡原本用這個鍵的其他動作把它拿掉（被拿掉的列在 moved）。
 * 回傳新的 overrides，不改傳入的物件。
 */
export function assignBinding(
  id: ShortcutId,
  binding: Binding,
  overrides: ShortcutOverrides,
): { overrides: ShortcutOverrides; moved: ShortcutId[] } {
  return takeBindings(id, [binding], overrides);
}

/** 還原成預設的按鍵；和換按鍵一樣，預設的鍵被別項拿去用了就讓那一項讓出來。 */
export function restoreDefault(
  id: ShortcutId,
  overrides: ShortcutOverrides,
): { overrides: ShortcutOverrides; moved: ShortcutId[] } {
  return takeBindings(id, defaultBindings(id), overrides);
}

function takeBindings(
  id: ShortcutId,
  bindings: Binding[],
  overrides: ShortcutOverrides,
): { overrides: ShortcutOverrides; moved: ShortcutId[] } {
  const next: ShortcutOverrides = { ...overrides };
  const moved: ShortcutId[] = [];
  for (const other of SHORTCUT_IDS) {
    if (other === id || !shareScope(id, other)) continue;
    const current = bindingsOf(other, next);
    const kept = current.filter((item) => !bindings.some((binding) => sameBinding(item, binding)));
    if (kept.length === current.length) continue;
    next[other] = kept.map(bindingText);
    moved.push(other);
  }
  next[id] = bindings.map(bindingText);
  return { overrides: normalize(next), moved };
}

/** 和預設一樣的就不存，存檔只留真的改過的。 */
function normalize(overrides: ShortcutOverrides): ShortcutOverrides {
  const result: ShortcutOverrides = {};
  for (const id of SHORTCUT_IDS) {
    const custom = overrides[id];
    if (custom && isCustomized(id, overrides)) result[id] = custom;
  }
  return result;
}

/** 同一個視窗裡用到同一個鍵的其他動作（兩台裝置各改各的、同步合併後可能撞在一起）。 */
export function clashesOf(id: ShortcutId, overrides: ShortcutOverrides): ShortcutId[] {
  const mine = bindingsOf(id, overrides);
  return SHORTCUT_IDS.filter(
    (other) =>
      other !== id &&
      shareScope(id, other) &&
      bindingsOf(other, overrides).some((binding) => mine.some((item) => sameBinding(item, binding))),
  );
}

const NAMED: Record<string, string> = {
  Space: 'Space',
  Enter: 'Enter',
  NumpadEnter: 'Enter',
  Backspace: 'Backspace',
  Delete: 'Del',
  Insert: 'Ins',
  Home: 'Home',
  End: 'End',
  PageUp: 'PgUp',
  PageDown: 'PgDn',
  ArrowLeft: '←',
  ArrowRight: '→',
  ArrowUp: '↑',
  ArrowDown: '↓',
  Minus: '-',
  Equal: '=',
  BracketLeft: '[',
  BracketRight: ']',
  Backslash: '\\',
  IntlBackslash: '\\',
  IntlYen: '¥',
  IntlRo: 'ろ',
  Semicolon: ';',
  Quote: "'",
  Backquote: '`',
  Comma: ',',
  Period: '.',
  Slash: '/',
  NumpadAdd: 'Num +',
  NumpadSubtract: 'Num -',
  NumpadMultiply: 'Num *',
  NumpadDivide: 'Num /',
  NumpadDecimal: 'Num .',
  Pause: 'Pause',
  PrintScreen: 'PrtSc',
};

/** 畫面上顯示的鍵名（不含 Shift）。 */
export function keyName(code: string): string {
  if (NAMED[code]) return NAMED[code];
  const letter = /^Key([A-Z])$/.exec(code);
  if (letter) return letter[1];
  const digit = /^Digit(\d)$/.exec(code);
  if (digit) return digit[1];
  const numpad = /^Numpad(\d)$/.exec(code);
  if (numpad) return `Num ${numpad[1]}`;
  return code;
}

/** 「Shift+A」這種純文字，給 title、通知內文用。 */
export function bindingLabel(binding: Binding): string {
  return binding.shift ? `Shift+${keyName(binding.code)}` : keyName(binding.code);
}
