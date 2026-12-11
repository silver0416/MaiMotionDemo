<script lang="ts">
  /**
   * 某個動作目前的快捷鍵，畫成 <kbd>（跟著設定裡改的按鍵變）。拿掉快捷鍵時什麼都不畫，
   * 呼叫端用 keymap.text(action) 判斷要不要顯示整句提示。
   */
  import { keymap } from '../lib/keymap.svelte';
  import { keyName, type ShortcutId } from '../lib/shortcuts';

  let { action }: { action: ShortcutId } = $props();

  const binding = $derived(keymap.bindings(action)[0]);
</script>

{#if binding}{#if binding.shift}<kbd>Shift</kbd>+{/if}<kbd>{keyName(binding.code)}</kbd>{/if}
