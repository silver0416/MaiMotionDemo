// 自訂快捷鍵（frontend/src/lib/shortcuts.ts）的測試。執行：npm run test:web
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import {
  assignBinding,
  bindingFromEvent,
  bindingLabel,
  bindingsOf,
  clashesOf,
  cleanOverrides,
  isCustomized,
  matchShortcut,
  restoreDefault,
  SHORTCUT_IDS,
  type ShortcutOverrides,
} from '../src/lib/shortcuts.ts';

const key = (code: string, shiftKey = false) => ({ code, shiftKey });

describe('預設快捷鍵', () => {
  it('和改版前的按鍵一樣', () => {
    assert.equal(matchShortcut(key('Space'), 'main', {}), 'play.toggle');
    assert.equal(matchShortcut(key('ArrowLeft'), 'main', {}), 'play.back');
    assert.equal(matchShortcut(key('ArrowLeft', true), 'main', {}), 'play.backLong');
    assert.equal(matchShortcut(key('KeyA'), 'main', {}), 'annot.left');
    assert.equal(matchShortcut(key('KeyA', true), 'main', {}), 'annot.allLeft');
    assert.equal(matchShortcut(key('KeyB', true), 'main', {}), 'annot.linePrev');
    assert.equal(matchShortcut(key('Backspace'), 'main', {}), 'annot.clear');
    assert.equal(matchShortcut(key('Delete'), 'main', {}), 'annot.clear');
    assert.equal(matchShortcut(key('BracketRight'), 'main', {}), 'marker.next');
  });

  it('影片視窗有自己的播放鍵，標注鍵也收、分組不收', () => {
    assert.equal(matchShortcut(key('Space'), 'video', {}), 'video.toggle');
    assert.equal(matchShortcut(key('ArrowRight'), 'video', {}), 'video.nextFrame');
    assert.equal(matchShortcut(key('ArrowRight', true), 'video', {}), 'video.forward');
    assert.equal(matchShortcut(key('KeyD'), 'video', {}), 'annot.right');
    assert.equal(matchShortcut(key('KeyG'), 'video', {}), null);
    assert.equal(matchShortcut(key('KeyL'), 'video', {}), null);
  });

  it('按著 Shift 又沒有 Shift 的對應時，照沒按 Shift 找', () => {
    assert.equal(matchShortcut(key('KeyL', true), 'main', {}), 'loop.toggle');
    assert.equal(matchShortcut(key('Space', true), 'main', {}), 'play.toggle');
  });

  it('同一個視窗裡預設沒有重複的鍵', () => {
    for (const id of SHORTCUT_IDS) assert.deepEqual(clashesOf(id, {}), [], id);
  });
});

describe('換按鍵', () => {
  it('換成沒人用的鍵：只改這一項，舊鍵失效', () => {
    const { overrides, moved } = assignBinding('marker.add', { code: 'KeyK', shift: false }, {});
    assert.deepEqual(moved, []);
    assert.deepEqual(overrides, { 'marker.add': ['KeyK'] });
    assert.equal(matchShortcut(key('KeyK'), 'main', overrides), 'marker.add');
    assert.equal(matchShortcut(key('KeyM'), 'main', overrides), null);
  });

  it('換成別項在用的鍵：那一項讓出來', () => {
    const { overrides, moved } = assignBinding('marker.add', { code: 'KeyL', shift: false }, {});
    assert.deepEqual(moved, ['loop.toggle']);
    assert.deepEqual(bindingsOf('loop.toggle', overrides), []);
    assert.equal(matchShortcut(key('KeyL'), 'main', overrides), 'marker.add');
  });

  it('只在同一個視窗裡讓：主視窗的播放鍵換成 R 不影響影片視窗的重播', () => {
    const { overrides, moved } = assignBinding('play.toggle', { code: 'KeyR', shift: false }, {});
    assert.deepEqual(moved, []);
    assert.equal(matchShortcut(key('KeyR'), 'video', overrides), 'video.replay');
  });

  it('標注鍵兩個視窗都有效，所以和影片視窗的鍵也要讓', () => {
    const { moved } = assignBinding('annot.left', { code: 'KeyR', shift: false }, {});
    assert.deepEqual(moved, ['video.replay']);
  });

  it('有兩個鍵的動作只讓出撞到的那一個', () => {
    const { overrides, moved } = assignBinding('annot.next', { code: 'Backspace', shift: false }, {});
    assert.deepEqual(moved, ['annot.clear']);
    assert.deepEqual(bindingsOf('annot.clear', overrides), [{ code: 'Delete', shift: false }]);
  });

  it('改回和預設一樣的鍵就不存', () => {
    const first = assignBinding('marker.add', { code: 'KeyK', shift: false }, {}).overrides;
    const back = assignBinding('marker.add', { code: 'KeyM', shift: false }, first).overrides;
    assert.deepEqual(back, {});
    assert.equal(isCustomized('marker.add', back), false);
  });

  it('拿掉快捷鍵（空陣列）算改過', () => {
    assert.equal(isCustomized('marker.add', { 'marker.add': [] }), true);
    assert.equal(matchShortcut(key('KeyM'), 'main', { 'marker.add': [] }), null);
  });

  it('還原預設時，預設的鍵被別項拿去用了就讓那一項讓出來', () => {
    const taken = assignBinding('marker.add', { code: 'KeyL', shift: false }, {}).overrides;
    const { overrides, moved } = restoreDefault('loop.toggle', taken);
    assert.deepEqual(moved, ['marker.add']);
    assert.equal(matchShortcut(key('KeyL'), 'main', overrides), 'loop.toggle');
    assert.deepEqual(bindingsOf('marker.add', overrides), []);
    assert.deepEqual(clashesOf('loop.toggle', overrides), []);
  });

  it('同步合併後撞在一起的鍵列得出來', () => {
    const merged: ShortcutOverrides = { 'marker.add': ['KeyL'] };
    assert.deepEqual(clashesOf('marker.add', merged), ['loop.toggle']);
    assert.deepEqual(clashesOf('loop.toggle', merged), ['marker.add']);
  });
});

describe('錄新按鍵', () => {
  const press = (code: string, mods: Partial<Record<'shiftKey' | 'ctrlKey' | 'altKey' | 'metaKey', boolean>> = {}) => ({
    code,
    shiftKey: false,
    ctrlKey: false,
    altKey: false,
    metaKey: false,
    ...mods,
  });

  it('單鍵與 Shift＋單鍵可以', () => {
    assert.deepEqual(bindingFromEvent(press('KeyQ')), { ok: true, binding: { code: 'KeyQ', shift: false } });
    assert.deepEqual(bindingFromEvent(press('Digit1', { shiftKey: true })), {
      ok: true,
      binding: { code: 'Digit1', shift: true },
    });
  });

  it('Ctrl、Alt、⌘ 組合鍵與 Esc、Tab 不行', () => {
    assert.deepEqual(bindingFromEvent(press('KeyQ', { ctrlKey: true })), { ok: false, reason: 'modifier' });
    assert.deepEqual(bindingFromEvent(press('KeyQ', { metaKey: true })), { ok: false, reason: 'modifier' });
    assert.deepEqual(bindingFromEvent(press('Escape')), { ok: false, reason: 'reserved' });
    assert.deepEqual(bindingFromEvent(press('Tab')), { ok: false, reason: 'reserved' });
  });
});

describe('存檔與顯示', () => {
  it('讀回時丟掉不認得的動作與壞掉的按鍵', () => {
    assert.deepEqual(cleanOverrides({ 'play.toggle': ['KeyP', 'Shift+', 3], 'nope.action': ['KeyA'], 'loop.end': 'KeyO' }), {
      'play.toggle': ['KeyP'],
    });
    assert.deepEqual(cleanOverrides(null), {});
    assert.deepEqual(cleanOverrides(['KeyA']), {});
  });

  it('鍵名用一般人看得懂的寫法', () => {
    assert.equal(bindingLabel({ code: 'KeyA', shift: true }), 'Shift+A');
    assert.equal(bindingLabel({ code: 'ArrowLeft', shift: false }), '←');
    assert.equal(bindingLabel({ code: 'BracketLeft', shift: false }), '[');
    assert.equal(bindingLabel({ code: 'Digit7', shift: false }), '7');
    assert.equal(bindingLabel({ code: 'Numpad7', shift: false }), 'Num 7');
    assert.equal(bindingLabel({ code: 'Delete', shift: false }), 'Del');
  });
});
