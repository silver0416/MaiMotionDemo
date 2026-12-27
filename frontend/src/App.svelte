<script lang="ts">
  import { tick, untrack } from 'svelte';
  import { fade, fly } from 'svelte/transition';
  import DiscStage from './components/DiscStage.svelte';
  import Transport from './components/Transport.svelte';
  import SolutionPanel from './components/SolutionPanel.svelte';
  import NoteInspector from './components/NoteInspector.svelte';
  import ConfigPanel from './components/ConfigPanel.svelte';
  import ViewPanel from './components/ViewPanel.svelte';
  import AnnotatePanel from './components/AnnotatePanel.svelte';
  import RecordsPanel from './components/RecordsPanel.svelte';
  import NewChartDialog from './components/NewChartDialog.svelte';
  import SearchDialog from './components/SearchDialog.svelte';
  import SettingsDialog, { type SettingsFocus } from './components/SettingsDialog.svelte';
  import ResizeHandle from './components/ResizeHandle.svelte';
  import Toaster from './components/Toaster.svelte';
  import ImportDialog from './components/ImportDialog.svelte';
  import ReleaseNotesDialog from './components/ReleaseNotesDialog.svelte';
  import DropOverlay from './components/DropOverlay.svelte';
  import Icon, { type IconName } from './components/Icon.svelte';
  import Dropdown from './components/Dropdown.svelte';
  import SkeletonList from './components/SkeletonList.svelte';
  import { GUIDE_URL, openExternalUrl } from './lib/api';
  import { afterPaint } from './lib/frame';
  import { keymap } from './lib/keymap.svelte';
  import type { AnnotateShortcut } from './lib/shortcuts';
  import { reducedMotion } from './lib/press';
  import { segmented } from './lib/segmented';
  import { playback } from './state/playback.svelte';
  import { errorLog } from './state/errorLog.svelte';
  import { markers } from './state/markers.svelte';
  import { annotation } from './state/annotation.svelte';
  import { doubt } from './state/doubt.svelte';
  import { chartDraftRequest } from './state/dropImport.svelte';
  import { cancelGroup, markGroupAt } from './state/groups';
  import { labelTask } from './state/labelTask.svelte';
  import { records } from './state/records.svelte';
  import type { ChartRecord } from './state/records.svelte';
  import { session } from './state/session.svelte';
  import { toasts } from './state/toasts.svelte';
  import { updateState } from './state/update.svelte';
  import { videoSync } from './state/videoSync.svelte';
  import { cloudSync } from './state/cloudSync.svelte';
  import { showConciseIntroOnce } from './state/conciseIntro';
  import { showDiscDefaultsIntroOnce } from './state/discDefaultsIntro';
  import { showApproachIntroOnce } from './state/approachIntro';
  import { showHandStyleIntroOnce } from './state/handStyleIntro';
  import { showCloudSyncIntroOnce } from './state/cloudSyncIntro';

  type Tab = 'solution' | 'note' | 'config' | 'view' | 'annotate';

  const ALL_TABS: { id: Tab; label: string; icon: IconName }[] = [
    { id: 'solution', label: '方案', icon: 'compare' },
    { id: 'note', label: '逐項', icon: 'circle-dot' },
    { id: 'config', label: '參數', icon: 'sliders' },
    { id: 'view', label: '顯示', icon: 'eye' },
    { id: 'annotate', label: '標注', icon: 'hand' },
  ];

  const LEFT_DEFAULT = 248;
  const RIGHT_DEFAULT = 360;
  const LEFT_MIN = 180;
  const RIGHT_MIN = 280;
  /** 盤面與播放列至少要留下的寬度。 */
  const CENTER_MIN = 420;
  /** 收合後左欄只留直立膠囊的寬度。 */
  const CAPSULE_WIDTH = 40;
  const PANE_ANIMATION_MS = 260;
  const PANE_STORAGE_KEY = 'maimotion.panes.v1';

  function loadPanes(): { left: number; right: number; collapsed: boolean } {
    try {
      const raw = JSON.parse(localStorage.getItem(PANE_STORAGE_KEY) ?? 'null') as unknown;
      if (raw && typeof raw === 'object') {
        const { left, right, collapsed } = raw as Record<string, unknown>;
        if (typeof left === 'number' && typeof right === 'number') {
          return { left, right, collapsed: collapsed === true };
        }
      }
    } catch {
      // 讀不到就用預設寬度。
    }
    return { left: LEFT_DEFAULT, right: RIGHT_DEFAULT, collapsed: false };
  }

  const savedPanes = loadPanes();

  let tab = $state<Tab>('solution');

  // 標記指示檔的曲目只讀譜、沒有模型的結果：只留顯示與標注，打開時直接切到標注。
  const inTask = $derived(labelTask.current !== null);
  const tabs = $derived(inTask ? ALL_TABS.filter(({ id }) => id === 'view' || id === 'annotate') : ALL_TABS);
  $effect(() => {
    if (inTask) tab = 'annotate';
  });

  let tabSlot: HTMLElement | null = $state(null);
  let tabMeasure: HTMLElement | null = $state(null);
  /**
   * 分頁列放不下時改成下拉選單。看不見的量尺把分頁照一般分段鈕的寬度排開（每顆左右各留 10px），
   * 側欄比它窄就切換；量的是實際字寬，換配色字型或字型晚載入也會重算。
   */
  let compactTabs = $state(false);

  $effect(() => {
    const slot = tabSlot;
    const measure = tabMeasure;
    if (!slot || !measure) return;
    const update = () => (compactTabs = slot.clientWidth < measure.offsetWidth);
    const observer = new ResizeObserver(update);
    observer.observe(slot);
    observer.observe(measure);
    update();
    return () => observer.disconnect();
  });

  /** 重的分頁（標註）晚一個畫面才掛上：先畫出分頁切換與骨架，不讓點擊卡住。 */
  const HEAVY_TABS: ReadonlySet<Tab> = new Set(['annotate']);
  let deferredTab = $state<Tab>('solution');
  /** 實際掛載的分頁。 */
  const shownTab = $derived(HEAVY_TABS.has(tab) ? deferredTab : tab);
  /** 依賴分析結果的分頁：分析或載入時蓋上骨架。 */
  const RESULT_TABS: ReadonlySet<Tab> = new Set(['solution', 'note', 'annotate']);

  $effect(() => {
    const next = tab;
    if (!HEAVY_TABS.has(next)) {
      deferredTab = next;
      return;
    }
    if (untrack(() => deferredTab) === next) return;
    return afterPaint(() => (deferredTab = next));
  });
  let dialogOpen = $state(false);
  let searchOpen = $state(false);
  let settingsOpen = $state(false);
  /** 要設定頁打開時直接切到某個分類、捲到某一段（通知上的「開啟設定」用）；nonce 每次加一。 */
  let settingsFocus = $state<SettingsFocus | null>(null);

  // 雲端同步（只有桌面版）：已經連結就開始即時同步；通知上按「前往查看」時打開設定頁（設定頁自己切到雲端同步分類）。
  // 讀完連結狀態後，沒連結的人第一次開啟（新安裝或更新上來）跳一次介紹通知（見 state/cloudSyncIntro.ts）。
  $effect(() => {
    if (session.desktop) untrack(() => void cloudSync.init().then(showCloudSyncIntroOnce));
  });
  let seenSyncRequest = untrack(() => cloudSync.settingsRequest);
  $effect(() => {
    const request = cloudSync.settingsRequest;
    if (request === seenSyncRequest) return;
    seenSyncRequest = request;
    settingsOpen = true;
  });
  /** 指定時新增視窗以編輯模式打開這筆紀錄。 */
  let editingRecord = $state<ChartRecord | null>(null);

  function editRecord(record: ChartRecord) {
    editingRecord = record;
    dialogOpen = true;
  }

  function createRecord() {
    editingRecord = null;
    dialogOpen = true;
  }

  // 拖進來的譜面被核心退回時，通知上的按鈕用新增視窗打開它看診斷。
  chartDraftRequest.open = createRecord;
  let innerWidth = $state(1280);
  let leftWidth = $state(savedPanes.left);
  let rightWidth = $state(savedPanes.right);
  let collapsed = $state(savedPanes.collapsed);
  /** 只有收合／展開的那一小段時間讓欄寬轉場，拖曳調寬時不能有延遲。 */
  let animatingPane = $state(false);
  let animationTimer: ReturnType<typeof setTimeout> | undefined;

  // 視窗變窄時，欄寬上限跟著收，盤面永遠留得下來。
  const leftMax = $derived(Math.max(LEFT_MIN, Math.min(480, innerWidth - rightWidth - CENTER_MIN)));
  const rightMax = $derived(
    Math.max(
      RIGHT_MIN,
      Math.min(640, innerWidth - (collapsed ? CAPSULE_WIDTH : leftWidth) - CENTER_MIN),
    ),
  );
  const shownLeft = $derived(Math.min(leftWidth, leftMax));
  const shownRight = $derived(Math.min(rightWidth, rightMax));
  const columns = $derived(
    `${collapsed ? CAPSULE_WIDTH : shownLeft}px minmax(0, 1fr) ${shownRight}px`,
  );
  const motion = (duration: number) => (reducedMotion() ? 0 : duration);

  $effect(() => {
    const panes = JSON.stringify({ left: leftWidth, right: rightWidth, collapsed });
    try {
      localStorage.setItem(PANE_STORAGE_KEY, panes);
    } catch {
      // 無法保存時只影響下次啟動的欄寬。
    }
  });

  /** 使用指南（文件站）：桌面版用系統瀏覽器開，瀏覽器預覽開新分頁；開不了就跳錯誤通知。 */
  async function openGuide() {
    try {
      await openExternalUrl(GUIDE_URL);
    } catch (error) {
      toasts.show({
        id: 'guide-open',
        tone: 'error',
        title: '無法開啟使用指南',
        body: `${typeof error === 'string' ? error : String(error)}。可以直接在瀏覽器開 ${GUIDE_URL}`,
      });
    }
  }

  async function setCollapsed(next: boolean) {
    if (collapsed === next) return;
    clearTimeout(animationTimer);
    animatingPane = !reducedMotion();
    collapsed = next;
    animationTimer = setTimeout(() => (animatingPane = false), PANE_ANIMATION_MS + 40);
    // 按下的按鈕會被換掉，焦點移到另一個狀態的切換鈕，鍵盤使用者不會掉回頁首。
    await tick();
    document.getElementById(next ? 'records-expand' : 'records-collapse')?.focus();
  }

  // 單一播放時鐘：整個應用只有這一個 requestAnimationFrame 迴圈。
  $effect(() => {
    let frame = requestAnimationFrame(function loop(now: number) {
      playback.frame(now);
      frame = requestAnimationFrame(loop);
    });
    return () => cancelAnimationFrame(frame);
  });

  // 真人標註跟著目前開啟的紀錄；換紀錄時先存檔再載入另一份（不論開著哪個分頁）。
  $effect(() => {
    annotation.bind(records.active);
  });

  // 模型沒把握的地方：換了結果或候選方案就重新問核心。
  $effect(() => {
    void session.solution;
    untrack(() => void doubt.refresh());
  });

  // 影片同步視窗：譜面狀態、選到的音符與播放狀態都送過去。
  $effect(() => videoSync.start());

  $effect(() => {
    void videoSync.chartState;
    untrack(() => videoSync.sendState());
  });

  // 標註步驟換了（Slide 的起點與滑行是兩步）：影片跳到那一步的時間。
  $effect(() => {
    const step = annotation.currentStep;
    if (step) untrack(() => videoSync.cue(step.note.id, step.time));
  });

  $effect(() => {
    const playing = playback.playing;
    const rate = playback.rate;
    untrack(() => videoSync.playbackChanged(playing, rate));
  });

  $effect(() => {
    const time = playback.time;
    untrack(() => videoSync.timeChanged(time));
  });

  // 在盤面點到音符時，右側自動切到音符明細；正在標註時留在標註分頁，標記指示檔的曲目一律到標註分頁。
  $effect(() => {
    if (session.selectedNoteId && untrack(() => tab) !== 'annotate') tab = untrack(() => inTask) ? 'annotate' : 'note';
  });

  // 參數改過但還沒重新生成：右下角常駐提醒，直到重新生成或還原參數。
  $effect(() => {
    const show = session.stale && session.phase !== 'analyzing';
    untrack(() => {
      if (show) {
        toasts.show({
          id: 'stale',
          tone: 'info',
          title: '結果已過期',
          body: '參數已變更，盤面仍是舊參數的分析結果。',
          sticky: true,
          action: { label: '重新生成', run: () => void session.analyze() },
        });
      } else {
        toasts.dismiss('stale');
      }
    });
  });

  // v1.2.0 起預設精簡模式：從舊版更新上來的人第一次開啟時跳一次介紹（見 state/conciseIntro.ts）。
  void showConciseIntroOnce();

  // 盤面的預設顯示換過（照遊戲上色、打擊效果、盤面格線）：更新上來的人第一次開啟時跳一次通知，
  // 上面直接有這三個開關（見 state/discDefaultsIntro.ts）。
  void showDiscDefaultsIntroOnce();

  // 飛入時間的範圍與預設換過、Touch 多了自己的進場時間：更新上來的人第一次開啟時跳一次通知，
  // 按「調整」直接切到「顯示」分頁、捲到「音符呈現」（見 state/approachIntro.ts）。
  void showApproachIntroOnce(async () => {
    tab = 'view';
    await tick();
    document
      .getElementById('note-display-settings')
      ?.scrollIntoView({ block: 'start', behavior: reducedMotion() ? 'auto' : 'smooth' });
  });

  // 盤面上的手可以換成手掌樣式（預設仍是圓圈）：更新上來的人第一次開啟時跳一次通知，
  // 上面是手掌的示意圖，按「開啟設定」直接到設定頁的「手部樣式」（見 state/handStyleIntro.ts）。
  void showHandStyleIntroOnce(() => {
    settingsFocus = { section: 'appearance', anchor: 'settings-hands', nonce: (settingsFocus?.nonce ?? 0) + 1 };
    settingsOpen = true;
  });

  // 每次開啟都自動檢查一次更新；有新版才提示，失敗靜默忽略。從舊版更新過來時先自動刪掉舊版。
  $effect(() => {
    let cancelled = false;
    (async () => {
      await updateState.init();
      await updateState.removePrevious();
      if (cancelled || !updateState.shouldAutoCheck()) return;
      const info = await updateState.check();
      if (cancelled || !info?.hasUpdate) return;
      if (updateState.canSelfUpdate) {
        toasts.show({
          id: 'update-available',
          tone: 'info',
          title: `有新版本 v${info.latest}`,
          body: updateState.installsPackage
            ? '可以直接下載更新，安裝時需要輸入管理員密碼。'
            : '可以直接下載更新，完成後重新啟動就換成新版。',
          sticky: true,
          action: { label: '下載更新', icon: 'download', run: () => void updateState.download() },
        });
        return;
      }
      toasts.show({
        id: 'update-available',
        tone: 'info',
        title: `有新版本 v${info.latest}`,
        body: updateState.manualHint,
        action: { label: '前往下載', icon: 'download', run: () => void updateState.openDownload() },
      });
    })();
    return () => {
      cancelled = true;
    };
  });

  function isTyping(target: EventTarget | null): boolean {
    if (!(target instanceof HTMLElement)) return false;
    const name = target.tagName;
    return (
      name === 'INPUT' || name === 'TEXTAREA' || name === 'SELECT' || target.isContentEditable
    );
  }

  function onKeydown(event: KeyboardEvent) {
    if (dialogOpen || searchOpen || settingsOpen) return;
    if (isTyping(event.target) || event.ctrlKey || event.metaKey || event.altKey) return;
    // Esc 固定不能改：取消正在標的分支起點、清單多選或分組。
    if (event.key === 'Escape') {
      if (tab === 'annotate' && annotation.handleEscape()) event.preventDefault();
      else if (annotation.groupStart !== null) {
        event.preventDefault();
        cancelGroup();
      }
      return;
    }
    const action = keymap.match(event, 'main');
    if (!action) return;
    // 焦點在按鈕上時 Enter 照常按那顆按鈕。
    if ((event.code === 'Enter' || event.code === 'NumpadEnter') && event.target instanceof HTMLButtonElement) return;
    if (action.startsWith('annot.')) {
      if (tab !== 'annotate') return;
      if (action === 'annot.group') {
        // 分組以顆為單位：對目前選取的音符標第一顆／最後一顆。
        if (!annotation.groupsAvailable) return;
        event.preventDefault();
        markGroupAt(session.selectedNote);
        return;
      }
      if (annotation.handleShortcut(action as AnnotateShortcut)) event.preventDefault();
      return;
    }
    switch (action) {
      case 'play.toggle':
        event.preventDefault();
        playback.toggle();
        break;
      case 'play.back':
      case 'play.forward':
      case 'play.backLong':
      case 'play.forwardLong': {
        event.preventDefault();
        const size = action === 'play.backLong' || action === 'play.forwardLong' ? 1 : 0.1;
        playback.nudge(action === 'play.back' || action === 'play.backLong' ? -size : size);
        break;
      }
      case 'play.home':
        event.preventDefault();
        playback.reset();
        break;
      case 'loop.toggle':
        event.preventDefault();
        playback.setLoop(!playback.loopEnabled);
        break;
      case 'loop.start':
      case 'loop.end':
        if (!session.result) break;
        event.preventDefault();
        if (action === 'loop.start') playback.setLoopStart(playback.time);
        else playback.setLoopEnd(playback.time);
        if (!playback.loopEnabled) playback.setLoop(true);
        break;
      case 'marker.add':
        if (!markers.available) break;
        event.preventDefault();
        markers.add(Math.round(playback.time * 1000) / 1000);
        break;
      case 'marker.prev':
      case 'marker.next': {
        const target = action === 'marker.prev' ? markers.previous(playback.time) : markers.next(playback.time);
        if (!target) break;
        event.preventDefault();
        playback.seek(target.time);
        break;
      }
      default:
        break;
    }
  }
</script>

<svelte:window onkeydown={onKeydown} bind:innerWidth />

<div class="app">
  <main class="layout" class:is-animating={animatingPane} style={`grid-template-columns:${columns}`}>
    <div class="column records-column" class:is-collapsed={collapsed}>
      {#if collapsed}
        <nav
          class="capsule"
          aria-label="譜面紀錄（已收合）"
          in:fade={{ duration: motion(160), delay: motion(110) }}
          out:fade={{ duration: motion(90) }}
        >
          <button
            id="records-expand"
            class="capsule-btn press-squash"
            onclick={() => setCollapsed(false)}
            aria-label="展開譜面紀錄"
            title="展開譜面紀錄"
          >
            <Icon name="chevron-right" size={16} />
          </button>
          <button
            class="capsule-btn"
            onclick={createRecord}
            aria-label="新增譜面"
            title="新增譜面"
          >
            <Icon name="plus" size={16} />
          </button>
          <button
            class="capsule-btn"
            onclick={() => (searchOpen = true)}
            aria-label="搜尋譜面"
            title="搜尋譜面（Majdata／simai Wiki）"
          >
            <Icon name="search" size={16} />
          </button>
          <span class="capsule-rule" aria-hidden="true"></span>
          <button
            class="capsule-btn"
            class:has-errors={errorLog.entries.length > 0}
            onclick={() => (settingsOpen = true)}
            aria-label={errorLog.entries.length > 0 ? `設定（${errorLog.entries.length} 筆錯誤紀錄）` : '設定'}
            title="設定"
          >
            <Icon name="settings" size={16} />
          </button>
        </nav>
      {:else}
        <div
          class="records-slot"
          style={`width:${shownLeft}px`}
          in:fly={{ x: -20, duration: motion(220), delay: motion(60) }}
          out:fly={{ x: -20, duration: motion(140) }}
        >
          <aside class="pane records-pane" aria-label="譜面紀錄">
            <RecordsPanel
              onCreate={createRecord}
              onEdit={editRecord}
              onSettings={() => (settingsOpen = true)}
              onGuide={() => void openGuide()}
              onSearch={() => (searchOpen = true)}
              onCollapse={() => setCollapsed(true)}
            />
          </aside>
          <ResizeHandle
            label="調整譜面紀錄欄寬度"
            side="right"
            value={shownLeft}
            min={LEFT_MIN}
            max={leftMax}
            defaultValue={LEFT_DEFAULT}
            direction={1}
            onChange={(value) => (leftWidth = value)}
          />
        </div>
      {/if}
    </div>

    <section class="stage-column">
      <div class="stage-area">
        <DiscStage />
      </div>
      <div class="transport-slot">
        <Transport />
      </div>
    </section>

    <div class="column side-wrap">
      <aside class="pane side-column">
        <div class="tabbar" bind:this={tabSlot}>
          {#if compactTabs}
            <Dropdown
              wide
              align="start"
              options={tabs}
              value={tab}
              onChange={(next) => (tab = next)}
              label="側欄面板"
            />
          {:else}
            <div class="seg" role="group" aria-label="側欄面板" use:segmented>
              {#each tabs as item (item.id)}
                <button
                  class="tab seg-btn"
                  aria-pressed={tab === item.id}
                  onclick={() => (tab = item.id)}
                >
                  <Icon name={item.icon} size={14} />
                  {item.label}
                </button>
              {/each}
            </div>
          {/if}
          <div class="seg seg--fit tab-measure" bind:this={tabMeasure} aria-hidden="true">
            {#each tabs as item (item.id)}
              <span class="seg-btn">
                <Icon name={item.icon} size={14} />
                {item.label}
              </span>
            {/each}
          </div>
        </div>
        <div class="side-main">
          <div class="side-body scroll">
            {#if shownTab !== tab}
              <SkeletonList label="載入分頁" />
            {:else if tab === 'solution'}
              <SolutionPanel />
            {:else if tab === 'note'}
              <NoteInspector />
            {:else if tab === 'config'}
              <ConfigPanel />
            {:else if tab === 'annotate'}
              <AnnotatePanel />
            {:else}
              <ViewPanel />
            {/if}
          </div>
          {#if session.loading && RESULT_TABS.has(tab)}
            <div class="skeleton-veil">
              <SkeletonList label={session.phase === 'analyzing' ? '分析中' : '載入中'} />
            </div>
          {/if}
        </div>
      </aside>
      <ResizeHandle
        label="調整資訊欄寬度"
        side="left"
        value={shownRight}
        min={RIGHT_MIN}
        max={rightMax}
        defaultValue={RIGHT_DEFAULT}
        direction={-1}
        onChange={(value) => (rightWidth = value)}
      />
    </div>
  </main>

  <NewChartDialog
    bind:open={dialogOpen}
    bind:editing={editingRecord}
    onAnnotationImported={() => (tab = 'annotate')}
  />
  <SearchDialog bind:open={searchOpen} />
  <SettingsDialog bind:open={settingsOpen} focus={settingsFocus} />
  <ImportDialog />
  <ReleaseNotesDialog />
  <Toaster />
  <DropOverlay />
</div>

<style>
  .app {
    height: 100%;
    background: var(--c-bg);
  }

  /* 三欄：譜面紀錄｜盤面與播放列｜資訊分頁。欄寬由面板邊緣上的分隔線拖曳，中間吃剩下的空間。 */
  .layout {
    display: grid;
    grid-template-rows: minmax(0, 1fr);
    column-gap: var(--space-3);
    height: 100%;
    padding: var(--space-3);
    min-height: 0;
  }

  .layout.is-animating {
    transition: grid-template-columns 260ms cubic-bezier(0.2, 0.8, 0.2, 1);
  }

  /* 欄位外框：分隔線掛在面板邊緣，跨出面板一半，不能被面板的 overflow 裁掉。 */
  .column {
    position: relative;
    min-height: 0;
    min-width: 0;
  }

  /* 轉場期間面板維持原寬、由欄位裁切，文字不會被擠到換行；
     多留幾像素給跨在邊緣上的分隔線。 */
  .records-column {
    overflow: clip;
    overflow-clip-margin: 8px;
  }

  .records-slot {
    position: absolute;
    top: 0;
    bottom: 0;
    left: 0;
  }

  .records-pane {
    height: 100%;
  }

  .capsule {
    position: absolute;
    top: 0;
    left: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: var(--space-1);
    width: 40px;
    padding: 4px;
    background: var(--c-panel);
    border: 1px solid var(--c-border);
    border-radius: 999px;
  }

  .capsule-btn {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 30px;
    height: 30px;
    padding: 0;
    color: var(--c-text-dim);
    background: none;
    border: none;
    border-radius: 999px;
    cursor: pointer;
  }

  .capsule-btn:hover {
    color: var(--c-text);
    background: var(--c-control-hover);
  }

  .capsule-rule {
    width: 20px;
    height: 1px;
    background: var(--c-border);
  }

  /* 有未回報的錯誤：圖示右上角一個實心點，另有 aria-label 說明筆數。 */
  .capsule-btn.has-errors {
    position: relative;
  }

  .capsule-btn.has-errors::after {
    content: '';
    position: absolute;
    top: 5px;
    right: 5px;
    width: 7px;
    height: 7px;
    background: var(--c-danger);
    border: 1px solid var(--c-panel);
    border-radius: 999px;
  }

  .pane {
    min-height: 0;
    min-width: 0;
    background: var(--c-panel);
    border: 1px solid var(--c-border);
    border-radius: var(--radius-md);
    overflow: hidden;
  }

  /* 盤面欄位的高度固定，切換譜面時盤面不會被重新縮放。 */
  .stage-column {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    min-height: 0;
    min-width: 0;
  }

  .transport-slot {
    flex: none;
  }

  /* 盤面所在的儲存格：可用高度扣掉播放列之後剩下的空間，
     DiscStage 以絕對定位置中並等比例縮放，播放列因此永遠留在視窗內。 */
  .stage-area {
    position: relative;
    flex: 1 1 auto;
    min-height: 0;
    min-width: 0;
  }

  .side-wrap {
    display: grid;
    grid-template-rows: minmax(0, 1fr);
  }

  .side-column {
    display: grid;
    grid-template-rows: auto minmax(0, 1fr);
  }

  /* 第一層：分段控制。整條是一個凹槽，選中的分頁是滑動的反白膠囊；
     第二層（例如標註分頁裡的子頁）用 .seg--soft，兩層一眼就分得出來。
     側欄窄到分頁擠在一起時換成同高的下拉選單（見 compactTabs）。 */
  .tabbar {
    position: relative;
    margin: var(--space-2);
  }

  .tab {
    padding: 0 var(--space-1);
  }

  /* 量尺：和分頁列同字型同圖示，照一般分段鈕的自然寬度排開，不顯示也不佔版面。 */
  .tab-measure {
    position: absolute;
    top: 0;
    left: 0;
    width: max-content;
    visibility: hidden;
    pointer-events: none;
  }

  .side-main {
    position: relative;
    min-height: 0;
  }

  .side-body {
    height: 100%;
    min-height: 0;
  }

  /* 只有真的很窄（低於 900px）才改成上下排列並允許整頁捲動，分隔線隱藏。 */
  @media (max-width: 899px) {
    .layout {
      display: flex;
      flex-direction: column;
      gap: var(--space-3);
      overflow: auto;
    }

    .layout :global(.handle) {
      display: none;
    }

    .records-column {
      flex: none;
      height: 240px;
    }

    .records-column.is-collapsed {
      height: 40px;
    }

    .records-slot {
      width: 100% !important;
    }

    .capsule {
      flex-direction: row;
      width: auto;
    }

    .capsule-rule {
      width: 1px;
      height: 20px;
    }

    .stage-column {
      flex: none;
    }

    .stage-area {
      flex: 0 0 auto;
      height: min(52vh, 460px);
      min-height: 260px;
    }

    .side-wrap {
      flex: none;
    }

    .side-column {
      min-height: 360px;
      height: min(70vh, 620px);
    }
  }
</style>
