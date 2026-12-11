/**
 * 目前的快捷鍵（預設＋使用者改過的），主視窗與影片同步視窗共用。
 * 規則與動作清單在 lib/shortcuts.ts；這裡只負責讀寫偏好，並在另一個視窗或雲端同步改了時跟著更新。
 */
import { onPrefChange, readPrefJson, writePrefJson } from './prefs';
import {
  assignBinding,
  bindingLabel,
  bindingsOf,
  clashesOf,
  cleanOverrides,
  isCustomized,
  matchShortcut,
  restoreDefault,
  type Binding,
  type ShortcutId,
  type ShortcutOverrides,
  type ShortcutScope,
} from './shortcuts';

class Keymap {
  overrides = $state<ShortcutOverrides>(cleanOverrides(readPrefJson('shortcuts')));

  constructor() {
    onPrefChange('shortcuts', () => (this.overrides = cleanOverrides(readPrefJson('shortcuts'))));
  }

  /** 這個視窗按下的鍵對應的動作；沒有就回傳 null。 */
  match(event: Pick<KeyboardEvent, 'code' | 'shiftKey'>, scope: ShortcutScope): ShortcutId | null {
    return matchShortcut(event, scope, this.overrides);
  }

  bindings(id: ShortcutId): Binding[] {
    return bindingsOf(id, this.overrides);
  }

  /** 第一個按鍵的文字（「Shift+A」）；拿掉快捷鍵時回傳 null。 */
  text(id: ShortcutId): string | null {
    const first = this.bindings(id)[0];
    return first ? bindingLabel(first) : null;
  }

  /** 接在按鈕說明後面的「（Space）」；沒有快捷鍵時是空字串。 */
  hint(id: ShortcutId): string {
    const text = this.text(id);
    return text ? `（${text}）` : '';
  }

  isCustomized(id: ShortcutId): boolean {
    return isCustomized(id, this.overrides);
  }

  clashes(id: ShortcutId): ShortcutId[] {
    return clashesOf(id, this.overrides);
  }

  /** 換成新的按鍵；回傳因此失去這個按鍵的其他動作。 */
  assign(id: ShortcutId, binding: Binding): ShortcutId[] {
    const { overrides, moved } = assignBinding(id, binding, this.overrides);
    this.#save(overrides);
    return moved;
  }

  /** 拿掉這個動作的快捷鍵。 */
  unbind(id: ShortcutId): void {
    this.#save({ ...this.overrides, [id]: [] });
  }

  /** 還原預設；回傳因此失去按鍵的其他動作。 */
  reset(id: ShortcutId): ShortcutId[] {
    const { overrides, moved } = restoreDefault(id, this.overrides);
    this.#save(overrides);
    return moved;
  }

  resetAll(): void {
    this.#save({});
  }

  get anyCustomized(): boolean {
    return Object.keys(this.overrides).length > 0;
  }

  #save(overrides: ShortcutOverrides): void {
    this.overrides = overrides;
    writePrefJson('shortcuts', overrides);
  }
}

export const keymap = new Keymap();
