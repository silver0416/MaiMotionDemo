<script lang="ts">
  import Icon from './Icon.svelte';
  import VirtualList from './VirtualList.svelte';
  import { HAND_LABEL, KIND_LABEL, PART_LABEL, shapeLabel } from '../lib/contract';
  import { noteBadges, noteTarget, simultaneousSlideHands } from '../lib/notes';
  import { PALM_APPROX_HINT, coveredTargets, palmSeconds } from '../lib/palm';
  import { TOUCH_AREA_PLACE } from '../lib/touch';
  import { formatClock, formatNumber } from '../lib/format';
  import { doubt } from '../state/doubt.svelte';
  import { playback } from '../state/playback.svelte';
  import { session } from '../state/session.svelte';
  import type { Assignment, Hand, Handover, Note, Solution } from '../lib/types';

  const note = $derived<Note | null>(session.selectedNote);

  function handsOf(solution: Solution, noteId: string): string {
    const list = solution.assignments.filter((item) => item.noteId === noteId);
    const handover = solution.handovers.filter((item) => item.noteId === noteId);
    return handsText(list, handover);
  }

  /** 清單每列的手（模型沒把握的加「?」，和盤面標籤一樣）：用 session 依音符分好的索引，不逐列掃整份方案。 */
  function currentHands(noteId: string): string {
    const hands = handsText(session.assignmentsByNote.get(noteId) ?? [], session.handoversByNote.get(noteId) ?? []);
    return doubt.has(noteId) ? `${hands}?` : hands;
  }

  function handsText(list: Assignment[], handover: Handover[]): string {
    if (list.length === 0) return '—';
    if (handover.length > 0) {
      return `${handover[0].from}→${handover[handover.length - 1].to}`;
    }
    if (simultaneousSlideHands(list).length > 0) return 'L+R';
    const hands = [...new Set(list.map((item) => item.hand))] as Hand[];
    return hands.join('/');
  }

  function pick(noteId: string, seek: boolean) {
    session.selectNote(noteId);
    if (!seek) return;
    const target = session.noteById.get(noteId);
    if (target) playback.seek(target.timeSeconds);
  }

  /** 清單只畫看得到的列；列高兩種（多一行旗標與否），含列間 2px 間隔。 */
  const ROW_HEIGHT = 31;
  const ROW_FLAGS_HEIGHT = 47;

  const noteIndex = $derived(new Map(session.notes.map((item, index) => [item.id, index])));
  /** 選取的音符捲進可視範圍（清單、盤面或「目前時間音符」選的都一樣）。 */
  const focusIndex = $derived(session.selectedNoteId ? (noteIndex.get(session.selectedNoteId) ?? null) : null);

  /** 播放時間最接近的音符；同樣接近時取較早的一顆。 */
  const nearestNote = $derived.by(() => {
    let best: Note | null = null;
    let bestGap = Infinity;
    for (const item of session.notes) {
      const gap = Math.abs(item.timeSeconds - playback.time);
      if (gap < bestGap) {
        best = item;
        bestGap = gap;
      }
    }
    return best;
  });

  function selectNearest() {
    const target = nearestNote;
    if (!target) return;
    session.selectNote(target.id);
  }

  function seekNoteTime(target: Note | null) {
    if (target) playback.seek(target.timeSeconds);
  }

  function seekMotionStart(target: Note | null) {
    if (target && target.motionStart !== null) playback.seek(target.motionStart);
  }

  function holdSeconds(target: Note): number {
    return Math.max(target.endSeconds - target.timeSeconds, 0);
  }

  /** 清單第二行只講長度與煙火，其他修飾留在明細，短音符仍保持一行。 */
  function rowFlags(item: Note): string[] {
    const out: string[] = [];
    if (item.kind === 'hold' || item.kind === 'touchHold') {
      out.push(`持續 ${formatNumber(holdSeconds(item), 2)} 秒`);
    }
    if (item.modifiers.fireworks) out.push('煙火');
    if (session.palmByNoteId.has(item.id)) out.push('一掌覆蓋');
    return out;
  }

  const badges = $derived(note ? noteBadges(note) : []);
  const assignments = $derived(note ? (session.assignmentsByNote.get(note.id) ?? []) : []);
  const handovers = $derived(note ? (session.handoversByNote.get(note.id) ?? []) : []);
  /** 部分解：這顆在目前候選裡被略過的部分（模型走不下去、沒有指派手）。 */
  const skippedHere = $derived(note ? (session.solution?.skipped ?? []).filter((part) => part.noteId === note.id) : []);
  const skippedText = $derived(
    note
      ? skippedHere
          .map((part) => (part.part === 'slide' ? '滑行' : note.kind === 'slide' && note.hasHead ? '起點' : '接觸'))
          .join('與')
      : '',
  );
  /** 兩手同時各滑一段（WiFi 2+1）；有交接時不算，交接另有說明。 */
  const dualSlide = $derived(handovers.length === 0 && simultaneousSlideHands(assignments).length > 0);
  /** 這一列的手模型沒把握；一條滑行有兩列時（中途換手、兩手一起滑）只標先開始滑的那一列。 */
  function isDoubtful(item: Assignment): boolean {
    if (item.part !== 'slide') return doubt.steps.has(`${item.noteId}:hand`);
    if (!doubt.steps.has(`${item.noteId}:track`)) return false;
    const slides = assignments.filter((other) => other.part === 'slide');
    return item === slides.reduce((first, other) => (other.startSeconds < first.startSeconds ? other : first));
  }
  /** 覆蓋這顆音符的手掌動作，直接取核心結果，不在前端重算覆蓋組。 */
  const palm = $derived(note ? (session.palmByNoteId.get(note.id) ?? null) : null);
</script>

<div class="stack">
  <section class="section">
    <div class="section-title">
      <span>Note</span>
      {#if session.notes.length > 0}
        <button
          class="linkish xsmall"
          title="選取播放時間最接近的 Note（不改變播放時間）"
          onclick={selectNearest}
        >
          <Icon name="crosshair" size={12} />目前位置{nearestNote ? `：${nearestNote.id}` : ''}
        </button>
      {/if}
      {#if note}
        <button class="linkish xsmall" onclick={() => session.selectNote(null)}><Icon name="x" size={12} />取消選取</button>
      {/if}
    </div>

    {#if session.notes.length === 0}
      <p class="small muted">這個結果沒有譜面 Notes。</p>
    {:else}
      <VirtualList
        class="note-list"
        items={session.notes}
        heightOf={(item) => (rowFlags(item).length > 0 ? ROW_FLAGS_HEIGHT : ROW_HEIGHT)}
        keyOf={(item) => item.id}
        {focusIndex}
        label="Notes 清單"
      >
        {#snippet row(item: Note, _index: number, style: string)}
          {@const flags = rowFlags(item)}
          <div class="note-slot" {style}>
            <button
              class="note-row"
              data-note-id={item.id}
              class:is-selected={session.selectedNoteId === item.id}
              onclick={() => pick(item.id, true)}
            >
              <span class="cell-id mono">{item.id}</span>
              <span class="cell-target mono">{noteTarget(item)}</span>
              <span class="cell-kind">{KIND_LABEL[item.kind] ?? item.kind}</span>
              <span class="cell-time mono">{formatClock(item.timeSeconds)}</span>
              <span class="cell-hand mono">
                {session.solution ? currentHands(item.id) : '—'}
              </span>
              {#if flags.length > 0}
                <span class="cell-flags">{flags.join('・')}</span>
              {/if}
            </button>
          </div>
        {/snippet}
      </VirtualList>
    {/if}
  </section>

  {#if note}
    <section class="section">
      <div class="section-title"><span>{note.id} 明細</span></div>
      <dl class="kv">
        <dt>種類</dt>
        <dd>{KIND_LABEL[note.kind] ?? note.kind}</dd>
        <dt>落點</dt>
        <dd>{noteTarget(note)}</dd>
        {#if note.touchArea}
          <dt>感應區</dt>
          <dd>{TOUCH_AREA_PLACE[note.touchArea] ?? note.touchArea}</dd>
        {/if}
        {#if note.pathId}
          {@const path = session.pathById.get(note.pathId)}
          {#if path}
            <dt>形狀</dt>
            <dd>{shapeLabel(path.shape)} {path.startButton}→{path.endButton}</dd>
          {/if}
        {/if}
        {#if badges.length > 0}
          <dt>修飾</dt>
          <dd>{badges.join('、')}</dd>
        {/if}
        <dt>判定時間</dt>
        <dd>{formatClock(note.timeSeconds)}</dd>
        <dt>結束時間</dt>
        <dd>{formatClock(note.endSeconds)}</dd>
        {#if note.kind === 'hold' || note.kind === 'touchHold'}
          <dt>持續時間</dt>
          <dd>{formatNumber(holdSeconds(note), 2)} 秒</dd>
        {/if}
        {#if note.modifiers.fireworks}
          <dt>煙火</dt>
          <dd>判定時間在落點擴散一次</dd>
        {/if}
        {#if note.motionStart !== null}
          <dt>移動開始</dt>
          <dd>{formatClock(note.motionStart)}</dd>
        {/if}
        {#if note.motionEnd !== null}
          <dt>移動結束</dt>
          <dd>{formatClock(note.motionEnd)}</dd>
        {/if}
        <dt>盤面座標</dt>
        <dd>{formatNumber(note.position.x, 3)}, {formatNumber(note.position.y, 3)}</dd>
        <dt>原文位置</dt>
        <dd>第 {note.sourceSpan.line} 行 第 {note.sourceSpan.column} 欄</dd>
      </dl>
      {#if note.touchArea === 'C'}
        <p class="small muted help" style="margin-top: var(--space-2)">
          simai 的 C、C1、C2 在核心合併為同一個 C，共用中央這一個落點。
        </p>
      {/if}
      <div class="row row-wrap" style="margin-top: var(--space-3)">
        <button class="btn btn--icon" onclick={() => seekNoteTime(note)}><Icon name="clock" />跳到判定時間</button>
        {#if note.motionStart !== null}
          <button class="btn btn--icon" onclick={() => seekMotionStart(note)}><Icon name="to-start" />跳到移動開始</button>
        {/if}
      </div>
    </section>

    <section class="section">
      <div class="section-title"><span>目前候選的分配</span></div>
      {#if skippedHere.length > 0}
        <p class="small" style="margin-bottom: var(--space-2)">
          模型在 <span class="mono">{formatClock(skippedHere[0].timeSeconds)}</span> 走不下去，這顆的{skippedText}先略過、沒有指派手。
        </p>
      {/if}
      {#if assignments.length === 0}
        {#if skippedHere.length === 0}
          <p class="small muted">這個候選沒有此 Note 的指派資料。</p>
        {/if}
      {:else}
        <table class="table">
          <thead>
            <tr>
              <th>部分</th>
              <th>手</th>
              <th>區間</th>
            </tr>
          </thead>
          <tbody>
            {#each assignments as assignment, index (index)}
              <tr>
                <td>{PART_LABEL[assignment.part] ?? assignment.part}</td>
                <td>
                  <span
                    class="badge"
                    class:badge--left={assignment.hand === 'L'}
                    class:badge--right={assignment.hand === 'R'}>{assignment.hand}</span
                  >
                  {#if isDoubtful(assignment)}<span class="badge badge--quiet">沒把握</span>{/if}
                </td>
                <td class="mono xsmall">
                  {formatClock(assignment.startSeconds)} – {formatClock(assignment.endSeconds)}
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      {/if}

      {#if dualSlide}
        <p class="small" style="margin-top: var(--space-3)">
          L 與 R 同時各滑一段<span class="help">，軌道進度同步；兩手位置各自取自核心輸出的軌跡</span>。
        </p>
      {/if}

      {#if handovers.length > 0}
        <p class="small" style="margin-top: var(--space-3)">
          {#each handovers as handover, index (index)}
            {#if handover.swap}
              {formatClock(handover.startSeconds)} 兩手在同一點碰頭，由 {handover.from} 換成 {handover.to}；
              互換不需要移動，因此沒有重疊時間。
            {:else}
              {formatClock(handover.startSeconds)} – {formatClock(handover.endSeconds)}
              由 {handover.from} 交給 {handover.to}，重疊期間兩手都在軌道上。
            {/if}
          {/each}
        </p>
      {/if}
    </section>

    {#if palm}
      <section class="section">
        <div class="section-title"><span>一掌覆蓋</span></div>
        <dl class="kv">
          <dt>手</dt>
          <dd>
            <span
              class="badge"
              class:badge--left={palm.hand === 'L'}
              class:badge--right={palm.hand === 'R'}>{palm.hand}</span
            >
            {HAND_LABEL[palm.hand]}
          </dd>
          <dt>覆蓋落點</dt>
          <dd>{coveredTargets(palm, session.noteById).join('・')}</dd>
          <dt>覆蓋 Touch</dt>
          <dd>{palm.coveredNoteIds.join('、')}</dd>
          <dt>覆蓋區間</dt>
          <dd>{formatClock(palm.startSeconds)} – {formatClock(palm.endSeconds)}</dd>
          <dt>時長</dt>
          <dd>{formatNumber(palmSeconds(palm), 2)} 秒</dd>
          <dt>掌心</dt>
          <dd>{formatNumber(palm.center.x, 3)}, {formatNumber(palm.center.y, 3)}</dd>
          <dt>半徑</dt>
          <dd>{formatNumber(palm.radius, 2)}</dd>
        </dl>
        <p class="small muted help" style="margin-top: var(--space-2)">
          這一掌佔用到其中最晚釋放的時刻，期間該手不接別處。{PALM_APPROX_HINT}
        </p>
        <div class="row row-wrap" style="margin-top: var(--space-3)">
          <button class="btn btn--icon" onclick={() => playback.seek(palm.startSeconds)}>
            <Icon name="to-start" />
            跳到覆蓋開始
          </button>
          <button class="btn btn--icon" onclick={() => playback.seek(palm.endSeconds)}>
            <Icon name="to-end" />
            跳到覆蓋結束
          </button>
        </div>
      </section>
    {/if}

    {#if session.solutions.length > 1}
      <section class="section">
        <div class="section-title"><span>候選之間的差異</span></div>
        <table class="table">
          <thead>
            <tr>
              <th>候選</th>
              <th>這顆 Note</th>
              <th>效率／姿態／負荷</th>
            </tr>
          </thead>
          <tbody>
            {#each session.solutions as item, index (item.id)}
              <tr class:is-current={index === session.solutionIndex}>
                <td>
                  <button class="linkish" onclick={() => session.selectSolution(index)}>{item.id}</button>
                </td>
                <td class="mono">{handsOf(item, note.id)}</td>
                <td class="mono xsmall">
                  {formatNumber(item.score.movement, 2)}／{formatNumber(item.score.posture, 2)}／{formatNumber(
                    item.score.fatigue,
                    2,
                  )}
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      </section>
    {/if}
  {:else}
    <section class="section">
      <p class="small muted">在盤面或清單選一顆 Note。</p>
    </section>
  {/if}
</div>

<style>
  .section :global(.note-list) {
    max-height: 220px;
    border-radius: var(--radius-item);
    background: var(--c-bg);
    padding: var(--space-1);
  }

  .note-row {
    width: 100%;
    height: calc(100% - 2px);
    display: grid;
    grid-template-columns: 38px 46px minmax(0, 1fr) auto 44px;
    align-items: center;
    gap: 1px var(--space-1);
    padding: var(--space-1) 10px;
    font-size: var(--fs-sm);
    text-align: left;
    background: transparent;
    border: 1px solid transparent;
    border-radius: 12px;
    cursor: pointer;
    transition: background-color 120ms ease;
  }

  .cell-id {
    font-size: var(--fs-xs);
    color: var(--c-text-dim);
  }

  .cell-target {
    font-weight: 700;
  }

  .cell-kind,
  .cell-time {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }

  .cell-kind {
    color: var(--c-text-dim);
  }

  /* 只有 Hold／Touch Hold、煙火與一掌覆蓋會多出這一行，一般音符仍是單行。 */
  .cell-flags {
    grid-column: 2 / -1;
    font-size: var(--fs-xs);
    color: var(--c-text-dim);
    line-height: var(--lh-tight);
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }

  .note-row:hover {
    background: var(--c-control);
  }

  .note-row.is-selected {
    border-color: var(--c-accent);
    background: var(--c-control-hover);
  }

  .cell-hand {
    text-align: right;
    font-weight: 700;
  }

  tr.is-current td {
    background: var(--c-control);
  }
</style>
