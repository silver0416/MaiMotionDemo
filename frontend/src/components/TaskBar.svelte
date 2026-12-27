<script lang="ts">
  // 標記指示檔的曲目列：換曲目、在要標的幾段之間移動、循環播放一段；全部標完時顯示完成標記與匯出。
  // 只有開著指示檔的曲目時才出現，放在播放列最上面。
  import { bounce } from '../lib/press';
  import { isDone, itemName } from '../lib/labelTask';
  import { labelTask } from '../state/labelTask.svelte';
  import Icon from './Icon.svelte';
  import Popover from './Popover.svelte';

  const current = $derived(labelTask.current);
  const counts = $derived(current ? labelTask.counts(current.task.id) : []);
  const finished = $derived(counts.every(isDone));

  let trigger: HTMLButtonElement | null = $state(null);
  let menu = $state<{ x: number; y: number } | null>(null);

  function toggleMenu() {
    const rect = trigger?.getBoundingClientRect();
    menu = menu || !rect ? null : { x: rect.left, y: rect.bottom + 4 };
  }

  function closeMenu(focusBack: boolean) {
    menu = null;
    if (focusBack) trigger?.focus();
  }

  function openSong(index: number) {
    closeMenu(true);
    if (current && index !== current.index) void labelTask.open(current.task.id, index);
  }

  /** 上下鍵在曲目之間移動，和其他選單一樣。 */
  function onSongKeydown(event: KeyboardEvent) {
    const move = event.key === 'ArrowDown' ? 1 : event.key === 'ArrowUp' ? -1 : 0;
    if (move === 0) return;
    event.preventDefault();
    const songs = [...(event.currentTarget as HTMLElement).querySelectorAll('button')];
    const at = songs.indexOf(document.activeElement as HTMLButtonElement);
    songs[(at + move + songs.length) % songs.length]?.focus();
  }

  $effect(() => labelTask.followLoop());
</script>

{#if current}
  <div class="row row-wrap task-bar">
    <button
      bind:this={trigger}
      class="btn song"
      onclick={toggleMenu}
      aria-haspopup="dialog"
      aria-expanded={menu !== null}
      title={`換曲目（目前是「${itemName(current.item)}」）`}
    >
      <Icon name="list-checks" />
      <span class="mono">{current.index + 1}／{counts.length}</span>
      <span class="song-name">{itemName(current.item)}</span>
      <Icon name="chevron-down" size={14} />
    </button>

    <div class="row">
      <button class="btn btn--icon" use:bounce={-1} onclick={() => labelTask.move(-1)} aria-label="上一段" title="上一段">
        <Icon name="chevron-left" />
      </button>
      <span class="small section-at">
        第 <span class="mono">{labelTask.at < 0 ? '—' : labelTask.at + 1}／{labelTask.sections.length}</span> 段
      </span>
      <button class="btn btn--icon" use:bounce={1} onclick={() => labelTask.move(1)} aria-label="下一段" title="下一段">
        <Icon name="chevron-right" />
      </button>
    </div>
    <button
      class="btn"
      onclick={() => labelTask.playSection()}
      disabled={labelTask.at < 0}
      title="從這一段前 2 秒開始循環播放"
    >
      <Icon name="play" />播放這一段
    </button>

    {#if finished}
      <div class="row finished">
        <span class="badge" role="status"><Icon name="circle-check" size={13} />全部標完</span>
        <button class="btn" onclick={() => void labelTask.export(current.task.id)}><Icon name="download" />匯出標記檔</button>
      </div>
    {/if}
  </div>

  {#if menu}
    <Popover x={menu.x} y={menu.y} width={340} anchor={trigger} label="換曲目" onClose={closeMenu}>
      <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
      <ul class="songs scroll" onkeydown={onSongKeydown}>
        {#each current.task.items as item, index (item.sha256)}
          {@const count = counts[index]}
          {@const active = index === current.index}
          <li>
            <button
              class="pop-item"
              class:is-active={active}
              style={`--i:${Math.min(index, 12)}`}
              aria-current={active ? 'true' : undefined}
              data-autofocus={active ? true : undefined}
              title={itemName(item)}
              onclick={() => openSong(index)}
            >
              <span class="mono xsmall muted index">{index + 1}</span>
              <span class="name">{item.title}</span>
              <span class="xsmall muted">{item.level}</span>
              <span class="count mono xsmall">
                {#if isDone(count)}<Icon name="circle-check" size={14} /><span class="sr-only">已標完</span>{:else}{count.done}／{count.total}{/if}
              </span>
            </button>
          </li>
        {/each}
      </ul>
    </Popover>
  {/if}
{/if}

<style>
  /* 換曲目時寬度不變，右邊的按鈕才不會跟著移動；位置不夠時先縮曲名。 */
  .song {
    flex: 1 1 200px;
    min-width: 0;
    max-width: 300px;
  }

  .song-name {
    flex: 1 1 auto;
    text-align: left;
  }

  .finished {
    margin-left: auto;
  }

  .song-name,
  .name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  /* 段數變動時兩側的按鈕不跟著移動。 */
  .section-at {
    min-width: 7em;
    text-align: center;
  }

  .songs {
    min-height: 0;
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .songs .pop-item {
    width: 100%;
  }

  .songs .pop-item.is-active {
    background: var(--c-control-hover);
    font-weight: 600;
  }

  .index {
    flex: none;
    width: 2ch;
    text-align: right;
  }

  .name {
    flex: 1 1 auto;
  }

  .count {
    display: flex;
    flex: none;
    justify-content: flex-end;
    min-width: 5ch;
  }
</style>
