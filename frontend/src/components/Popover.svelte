<script lang="ts">
  import { tick, type Snippet } from 'svelte';
  import { popOut } from '../lib/pop';

  interface Props {
    /** 視窗座標；align='end' 時以右緣對齊 x。 */
    x: number;
    y: number;
    align?: 'start' | 'end';
    label: string;
    width?: number;
    /** 打開它的按鈕：按在上面不算點到別處（由按鈕自己收起），往上開時也讓開它。 */
    anchor?: HTMLElement | null;
    /** focusBack=false 表示因為點到別處而關閉，焦點留在使用者點的地方。 */
    onClose: (focusBack: boolean) => void;
    children: Snippet;
  }

  let { x, y, align = 'start', label, width = 240, anchor = null, onClose, children }: Props = $props();

  let panel: HTMLElement | null = $state(null);
  let left = $state(0);
  let top = $state(0);

  const MARGIN = 8;

  // 開啟時量一次尺寸，貼近視窗邊緣就往內收；聚焦標了 data-autofocus 的那個，沒有就第一個輸入框或按鈕。
  $effect(() => {
    if (!panel) return;
    // 剛打開時有縮放動畫，getBoundingClientRect 會量得比較小。
    const { offsetWidth: wide, offsetHeight: tall } = panel;
    const wantLeft = align === 'end' ? x - wide : x;
    left = Math.max(MARGIN, Math.min(wantLeft, window.innerWidth - wide - MARGIN));
    const below = y + tall + MARGIN <= window.innerHeight;
    const edge = anchor ? anchor.getBoundingClientRect().top - 4 : y;
    top = below ? y : Math.max(MARGIN, edge - tall);
    const first = (selector: string) => panel?.querySelector<HTMLElement>(selector);
    void tick().then(() => (first('[data-autofocus]') ?? first('input, button'))?.focus());
  });

  $effect(() => {
    const onPointer = (event: PointerEvent) => {
      const target = event.target as Node;
      if (panel && !panel.contains(target) && !anchor?.contains(target)) onClose(false);
    };
    // 面板內的清單可以捲動；只有外面捲動時關閉，否則面板會和觸發它的列錯開。
    const onScroll = (event: Event) => {
      if (panel && !panel.contains(event.target as Node)) onClose(false);
    };
    const dismiss = () => onClose(false);
    document.addEventListener('pointerdown', onPointer, true);
    window.addEventListener('scroll', onScroll, true);
    window.addEventListener('resize', dismiss);
    window.addEventListener('blur', dismiss);
    return () => {
      document.removeEventListener('pointerdown', onPointer, true);
      window.removeEventListener('scroll', onScroll, true);
      window.removeEventListener('resize', dismiss);
      window.removeEventListener('blur', dismiss);
    };
  });

  function onKeydown(event: KeyboardEvent) {
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      onClose(true);
    }
  }
</script>

<div
  bind:this={panel}
  class="popover pop"
  role="dialog"
  aria-label={label}
  tabindex="-1"
  style={`left:${left}px;top:${top}px;width:${width}px`}
  onkeydown={onKeydown}
  oncontextmenu={(event) => event.preventDefault()}
  out:popOut|global
>
  {@render children()}
</div>

<style>
  .popover {
    position: fixed;
    z-index: 50;
    max-height: min(420px, calc(100vh - 16px));
  }
</style>
