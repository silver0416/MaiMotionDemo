<script module lang="ts">
  export type SettingsSection =
    | 'about'
    | 'appearance'
    | 'keys'
    | 'errors'
    | 'video'
    | 'export'
    | 'plugins'
    | 'sync'
    | 'data';

  /** 打開設定頁時直接切到某個分類、捲到某一段（元素 id）；nonce 換了才算一次新的要求。 */
  export interface SettingsFocus {
    section: SettingsSection;
    anchor?: string;
    nonce: number;
  }
</script>

<script lang="ts">
  import { tick, untrack } from 'svelte';
  import Icon, { type IconName } from './Icon.svelte';
  import PluginSection from './PluginSection.svelte';
  import CloudSyncSection from './CloudSyncSection.svelte';
  import { cloudSync } from '../state/cloudSync.svelte';
  import PluginSelectDialog from './PluginSelectDialog.svelte';
  import { plugins } from '../state/plugins.svelte';
  import { appVersion, clearWikiCache, openExternalUrl, wikiCacheInfo, type WikiCacheInfo } from '../lib/api';
  import { BUILD_ID, BUILD_TIME, FRONTEND_VERSION } from '../lib/build';
  import {
    SCHEMA_VERSION,
    SCORING_LABEL,
    SCORING_V3,
    TEMOTO_MODELS,
    v3Label,
  } from '../lib/contract';
  import {
    STORE_ANALYSES,
    STORE_EVALUATIONS,
    STORE_RECORDS,
    STORE_RESULTS,
    STORE_SETTINGS,
    STORE_TASKS,
    STORE_TASK_DRAFTS,
    dbClear,
    dbCount,
  } from '../lib/db';
  import { annotation } from '../state/annotation.svelte';
  import { copyText, versionInfoLines } from '../lib/debug';
  import { reducedMotion } from '../lib/press';
  import { isOlder } from '../lib/resultPack';
  import { FAILURE_KIND_LABEL, errorLog } from '../state/errorLog.svelte';
  import { releaseNotes } from '../state/releaseNotes.svelte';
  import { updateState } from '../state/update.svelte';
  import { cacheEvents } from '../state/cacheEvents.svelte';
  import { labelTask } from '../state/labelTask.svelte';
  import { resultPacks, type ResultPack } from '../state/resultPacks.svelte';
  import { records } from '../state/records.svelte';
  import { exportPrefs } from '../state/exportPrefs.svelte';
  import { RESULT_REVISION, SOLVER_REVISION, session } from '../state/session.svelte';
  import { toasts } from '../state/toasts.svelte';
  import { VideoLibrary } from '../state/videoLibrary.svelte';
  import { formatDuration } from '../lib/video';
  import { segmented } from '../lib/segmented';
  import {
    APPEARANCES,
    DARK_PALETTES,
    HAND_SCALE_RANGE,
    HAND_STYLES,
    LIGHT_PALETTE,
    theme,
  } from '../lib/theme.svelte';
  import NumberField from './NumberField.svelte';
  import { GLOVE_BODY, GLOVE_CUFF, frontArc } from '../lib/glove';
  import { keymap } from '../lib/keymap.svelte';
  import {
    SHORTCUT_GROUPS,
    SHORTCUT_IDS,
    actionGroup,
    actionLabel,
    bindingFromEvent,
    bindingLabel,
    type ShortcutId,
  } from '../lib/shortcuts';

  interface Props {
    open: boolean;
    focus?: SettingsFocus | null;
  }

  let { open = $bindable(), focus = null }: Props = $props();

  type Section = SettingsSection;
  const SECTIONS: { id: Section; label: string; icon: IconName; desktop?: boolean }[] = [
    { id: 'about', label: '版本與更新', icon: 'info' },
    { id: 'appearance', label: '外觀', icon: 'palette' },
    { id: 'keys', label: '快捷鍵', icon: 'keyboard' },
    { id: 'video', label: '影片同步', icon: 'video', desktop: true },
    { id: 'export', label: '匯出', icon: 'download', desktop: true },
    { id: 'plugins', label: '外掛', icon: 'plug', desktop: true },
    { id: 'sync', label: '雲端同步', icon: 'cloud', desktop: true },
    { id: 'data', label: '資料管理', icon: 'database' },
    { id: 'errors', label: '錯誤紀錄', icon: 'circle-alert' },
  ];

  let dialog: HTMLDialogElement | null = $state(null);
  /** 左側分類；關閉再開啟時停在上次看的分類。 */
  let section = $state<Section>('about');
  const sections = $derived(SECTIONS.filter((item) => !item.desktop || session.desktop));

  function pickSection(id: Section) {
    section = id;
    // 換分類時取消還沒按第二次的危險操作與還沒按下的快捷鍵。
    confirming = null;
    capturing = null;
  }

  // ---- 快捷鍵（lib/shortcuts.ts、lib/keymap.svelte.ts） ----

  const keyGroups = $derived(
    SHORTCUT_GROUPS.filter((group) => !group.desktop || session.desktop).map((group) => ({
      ...group,
      ids: SHORTCUT_IDS.filter((id) => actionGroup(id) === group.id),
    })),
  );
  /** 正在等使用者按新按鍵的動作。 */
  let capturing = $state<ShortcutId | null>(null);
  /** 剛換好的那一列底下的提示（讓出按鍵、不能用的鍵）。 */
  let keyNote = $state<{ id: ShortcutId; tone: 'info' | 'warn'; text: string } | null>(null);
  /** 先按住的修飾鍵：繼續等真正的那個鍵（Shift+A 會先收到 Shift）。 */
  const MODIFIER_CODES = new Set([
    'ShiftLeft',
    'ShiftRight',
    'ControlLeft',
    'ControlRight',
    'AltLeft',
    'AltRight',
    'MetaLeft',
    'MetaRight',
    'CapsLock',
    'Fn',
  ]);

  function keysText(id: ShortcutId): string {
    return keymap.bindings(id).map(bindingLabel).join('／');
  }

  function toggleCapture(id: ShortcutId) {
    keyNote = null;
    capturing = capturing === id ? null : id;
  }

  function unbindKey(id: ShortcutId) {
    keymap.unbind(id);
    capturing = null;
    keyNote = null;
  }

  function resetKey(id: ShortcutId) {
    keyNote = movedNote(id, keymap.reset(id));
  }

  /** 換了或還原按鍵之後，告訴使用者哪幾項讓出了按鍵。 */
  function movedNote(id: ShortcutId, moved: ShortcutId[]): typeof keyNote {
    if (moved.length === 0) return null;
    const names = (ids: ShortcutId[]) => `「${ids.map(actionLabel).join('」「')}」`;
    const emptied = moved.filter((other) => keymap.bindings(other).length === 0);
    return {
      id,
      tone: 'info',
      text:
        `${keysText(id)} 原本是${names(moved)}的快捷鍵，已改給這一項。` +
        (emptied.length > 0 ? `${names(emptied)}現在沒有快捷鍵。` : ''),
    };
  }

  function resetAllKeys() {
    keymap.resetAll();
    capturing = null;
    keyNote = null;
  }

  // 等按鍵時，在視窗的捕捉階段攔下按鍵：不讓設定視窗的 Esc 關掉視窗，也不讓主視窗的快捷鍵動作。
  $effect(() => {
    const id = capturing;
    if (!id) return;
    const onKey = (event: KeyboardEvent) => {
      // Tab 照常移動焦點；焦點在「不設定」上時 Enter／Space 照常按那顆按鈕。
      if (event.code === 'Tab') return;
      const target = event.target;
      const onAction = target instanceof HTMLElement && target.closest('[data-capture-action]') !== null;
      if (onAction && (event.key === 'Enter' || event.key === ' ')) return;
      event.preventDefault();
      event.stopPropagation();
      if (event.key === 'Escape') {
        capturing = null;
        return;
      }
      if (MODIFIER_CODES.has(event.code)) return;
      const result = bindingFromEvent(event);
      if (!result.ok) {
        keyNote = {
          id,
          tone: 'warn',
          text: result.reason === 'modifier' ? '只能用單一個鍵，或 Shift 加一個鍵。' : '這個鍵不能當快捷鍵，換一個。',
        };
        return;
      }
      capturing = null;
      keyNote = movedNote(id, keymap.assign(id, result.binding));
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  });

  // 關掉設定時放棄還沒按下的快捷鍵。
  $effect(() => {
    if (!open) untrack(() => (capturing = null));
  });

  // 雲端同步的通知按了「前往查看」：切到雲端同步分類（App 會把設定頁打開）。
  let seenSyncRequest = untrack(() => cloudSync.settingsRequest);
  $effect(() => {
    const request = cloudSync.settingsRequest;
    if (request === seenSyncRequest) return;
    seenSyncRequest = request;
    untrack(() => pickSection('sync'));
  });

  // 通知上的「開啟設定」：切到指定的分類，等畫面換好再捲到那一段（App 會把設定頁打開）。
  let seenFocus = untrack(() => focus?.nonce ?? 0);
  $effect(() => {
    const request = focus;
    if (!request || request.nonce === seenFocus) return;
    seenFocus = request.nonce;
    untrack(() => {
      pickSection(request.section);
      if (!request.anchor) return;
      const anchor = request.anchor;
      void tick().then(() =>
        requestAnimationFrame(() =>
          document
            .getElementById(anchor)
            ?.scrollIntoView({ block: 'start', behavior: reducedMotion() ? 'auto' : 'smooth' }),
        ),
      );
    });
  });

  /** 外掛分類（只有桌面版）；Esc 與重新開啟時先收掉它還沒按第二次的確認。 */
  let pluginSection: PluginSection | null = $state(null);

  // 開著外掛分類時重讀清單與各外掛的內容（會啟動外掛程式，所以只在看這一頁時讀）。
  $effect(() => {
    if (open && section === 'plugins' && session.desktop) untrack(() => void plugins.refresh());
  });
  let closeButton: HTMLButtonElement | null = $state(null);
  let version = $state('');
  /** 分析快取筆數；null = 讀不到資料庫。 */
  let cacheCount = $state<number | null>(null);
  /** 標註比對的暫存筆數；null = 讀不到資料庫。 */
  let evaluationCount = $state<number | null>(null);
  /** 桌面核心保存的 simai Wiki 快取；瀏覽器預覽或讀取失敗時為 null。 */
  let wikiCache = $state<WikiCacheInfo | null>(null);
  /** 危險操作要按兩次：第一次只切成確認狀態。 */
  let confirming = $state<'cache' | 'all' | 'videos' | `pack:${string}` | null>(null);
  /** 影片同步用的工具與已下載影片（只有桌面版）。 */
  const videos = new VideoLibrary();
  let working = $state(false);

  let closing = $state(false);
  let pressedOutside = false;
  const CLOSE_MS = 140;
  let closeTimer: ReturnType<typeof setTimeout> | undefined;

  $effect(() => {
    if (!dialog) return;
    if (open) {
      clearTimeout(closeTimer);
      closing = false;
      if (!dialog.open) {
        confirming = null;
        untrack(() => pluginSection?.cancelConfirm());
        void refresh();
        dialog.showModal();
        closeButton?.focus();
      }
    } else if (dialog.open && !closing) {
      if (reducedMotion()) {
        dialog.close();
        return;
      }
      closing = true;
      closeTimer = setTimeout(finishClose, CLOSE_MS);
    }
  });

  function finishClose() {
    closing = false;
    if (!open) dialog?.close();
  }

  function isOutside(event: MouseEvent): boolean {
    if (!dialog || event.target !== dialog) return false;
    const rect = dialog.getBoundingClientRect();
    return (
      event.clientX < rect.left ||
      event.clientX > rect.right ||
      event.clientY < rect.top ||
      event.clientY > rect.bottom
    );
  }

  async function refresh() {
    version = await appVersion();
    await updateState.init();
    cacheCount = await dbCount(STORE_ANALYSES);
    evaluationCount = await dbCount(STORE_EVALUATIONS);
    wikiCache = session.desktop ? await wikiCacheInfo().catch(() => null) : null;
    if (session.desktop) {
      await videos.init();
      await Promise.all([videos.refreshList(), videos.refreshStatus(false)]);
    }
  }

  function videoResult(error: string | null, done: string) {
    toasts.show({
      id: 'settings-video',
      tone: error ? 'error' : 'ok',
      title: error ? '無法刪除影片' : done,
      ...(error ? { body: error } : {}),
    });
  }

  async function removeVideo(id: string) {
    videoResult(await videos.remove(id), '已刪除影片');
  }

  async function clearVideos() {
    if (confirming !== 'videos') {
      confirming = 'videos';
      return;
    }
    working = true;
    const error = await videos.clear();
    working = false;
    confirming = null;
    videoResult(error, '已清除所有下載的影片');
  }

  async function updateTool(tool: 'yt-dlp' | 'deno') {
    const ok = await videos.install(tool);
    toasts.show({
      id: 'settings-video',
      tone: ok ? 'ok' : 'error',
      title: ok ? `${tool === 'deno' ? 'Deno' : 'yt-dlp'} 已是最新版` : '下載失敗',
      ...(ok ? {} : { body: videos.toolError ?? '' }),
    });
  }

  function formatBytes(bytes: number): string {
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
    return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
  }

  const hasCache = $derived(
    (cacheCount ?? 0) > 0 || (evaluationCount ?? 0) > 0 || (wikiCache?.files ?? 0) > 0,
  );

  /** 清除 Wiki 磁碟快取；瀏覽器預覽沒有核心，直接視為成功。回傳錯誤訊息或 null。 */
  async function clearWiki(): Promise<string | null> {
    if (!session.desktop) return null;
    try {
      await clearWikiCache();
      cacheEvents.wikiGeneration += 1;
      return null;
    } catch (error) {
      return typeof error === 'string' ? error : String(error);
    }
  }

  function formatTime(epoch: number): string {
    const date = new Date(epoch);
    const pad = (value: number) => String(value).padStart(2, '0');
    return (
      `${date.getFullYear()}/${pad(date.getMonth() + 1)}/${pad(date.getDate())} ` +
      `${pad(date.getHours())}:${pad(date.getMinutes())}`
    );
  }

  const buildTime = $derived.by(() => {
    const time = Date.parse(BUILD_TIME);
    return Number.isNaN(time) ? BUILD_TIME : formatTime(time);
  });

  /** 目前參數頁選的 TemotoAI；null 是只用基座。畫面上只顯示系列名稱與顏色，複製的版本資訊才帶模型 id。 */
  const temoto = $derived(TEMOTO_MODELS.find((model) => model.id === session.config.mlModel) ?? null);
  /** 基座名稱：TemotoAI 用模型附帶的基座（主卡萌黄與更多模型裡的浅葱是 V4.3，山吹、鉛丹是 V4.1），沒選模型時是參數頁選的基座。 */
  const baseName = $derived(v3Label(temoto ? temoto.base : session.config.v3Variant));

  function versionText(): string {
    return versionInfoLines({
      appVersion: version,
      desktop: session.desktop,
      distribution: updateState.label,
      solverRevision: SOLVER_REVISION,
      config: session.config,
    }).join('\n');
  }

  async function copyVersion() {
    const ok = await copyText(versionText());
    toasts.show({
      id: 'settings-copy',
      tone: ok ? 'ok' : 'error',
      title: ok ? '已複製版本資訊' : '無法寫入剪貼簿',
    });
  }

  /** 查看更新內容：這一版的發布說明；這一版是程式內更新來的，就連同中間跳過的版本一起列（同更新完成的提醒）。 */
  function showReleaseNotes() {
    if (!version) return;
    releaseNotes.show(releaseNotes.rememberedFrom(version), version);
  }

  /** 設定頁手動檢查更新；結果直接顯示在更新區塊，不用 toast。 */
  async function checkUpdateManually() {
    await updateState.init();
    await updateState.check();
  }

  async function openUpdateDownload() {
    await updateState.openDownload();
  }

  async function copyAndClear() {
    const count = errorLog.entries.length;
    if (count === 0) return;
    const ok = await copyText(errorLog.buildReport());
    if (!ok) {
      // 沒複製成功就不清，避免紀錄憑空消失。
      toasts.show({
        id: 'settings-copy',
        tone: 'error',
        title: '無法寫入剪貼簿',
        body: '錯誤紀錄沒有清除，請再試一次。',
      });
      return;
    }
    await errorLog.markReported();
    toasts.show({
      id: 'settings-copy',
      tone: 'ok',
      title: `已複製 ${count} 筆錯誤紀錄`,
      body: '紀錄已清除；同一份建置再發生相同錯誤不會重複記錄。',
    });
  }

  async function removePack(pack: ResultPack) {
    if (confirming !== `pack:${pack.id}`) {
      confirming = `pack:${pack.id}`;
      return;
    }
    confirming = null;
    await resultPacks.remove(pack);
  }

  async function clearCache() {
    if (confirming !== 'cache') {
      confirming = 'cache';
      return;
    }
    working = true;
    const ok = await dbClear(STORE_ANALYSES, STORE_EVALUATIONS);
    if (ok) annotation.forgetEvaluations();
    const wikiError = await clearWiki();
    working = false;
    confirming = null;
    await refresh();
    const problems = [ok ? null : '分析快取：無法存取本機資料庫。', wikiError && `Wiki 快取：${wikiError}`].filter(
      (item): item is string => Boolean(item),
    );
    toasts.show({
      id: 'settings-clear',
      tone: problems.length === 0 ? 'ok' : 'error',
      title: problems.length === 0 ? '已清除暫存資料' : '部分暫存沒有清除',
      body:
        problems.length === 0
          ? '下次開啟譜面會重新分析，simai Wiki 索引會重新下載。'
          : problems.join(' '),
    });
  }

  async function clearAll() {
    if (confirming !== 'all') {
      confirming = 'all';
      return;
    }
    working = true;
    // 先停掉雲端同步、刪掉同步狀態（雲端上的資料不動），清空的本機才不會被當成「全部刪掉」送到其他裝置。
    if (session.desktop) await cloudSync.forgetForReset();
    const ok = await dbClear(
      STORE_RECORDS,
      STORE_SETTINGS,
      STORE_ANALYSES,
      STORE_EVALUATIONS,
      STORE_TASKS,
      STORE_TASK_DRAFTS,
      STORE_RESULTS,
    );
    // Wiki 快取不是使用者資料，清不掉也不擋住重設；下次清除暫存可再試。
    await clearWiki();
    try {
      const keys: string[] = [];
      for (let index = 0; index < localStorage.length; index += 1) {
        const key = localStorage.key(index);
        if (key?.startsWith('maimotion.')) keys.push(key);
      }
      for (const key of keys) localStorage.removeItem(key);
    } catch {
      // localStorage 只存欄寬與搜尋分頁，清不掉不影響資料。
    }
    if (!ok) {
      working = false;
      confirming = null;
      toasts.show({ id: 'settings-clear', tone: 'error', title: '清除失敗', body: '無法存取本機資料庫。' });
      return;
    }
    labelTask.reset();
    resultPacks.reset();
    records.reset();
    errorLog.reset();
    session.clearResult();
    // 重新載入讓所有狀態回到初次啟動，不會被記憶體中的設定寫回資料庫。
    window.location.reload();
  }
</script>

<dialog
  bind:this={dialog}
  class="dialog"
  class:is-closing={closing}
  aria-labelledby="settings-title"
  onclose={() => (open = false)}
  oncancel={(event) => {
    event.preventDefault();
    if (capturing) capturing = null;
    else open = false;
  }}
  onkeydown={(event) => {
    if (event.key === 'Escape') {
      event.preventDefault();
      if (confirming) confirming = null;
      else if (!pluginSection?.cancelConfirm()) open = false;
    }
  }}
  onpointerdown={(event) => (pressedOutside = isOutside(event))}
  onclick={(event) => {
    if (pressedOutside && isOutside(event) && !working) open = false;
    pressedOutside = false;
  }}
>
  <header class="dialog-head">
    <h2 id="settings-title">設定</h2>
    <span class="spacer"></span>
    <button bind:this={closeButton} class="btn btn--round" onclick={() => (open = false)} aria-label="關閉">
      <Icon name="x" />
    </button>
  </header>

  <div class="dialog-main">
  <nav class="side" aria-label="設定分類">
    {#each sections as item (item.id)}
      <button
        class="side-item"
        class:is-active={section === item.id}
        aria-current={section === item.id ? 'page' : undefined}
        onclick={() => pickSection(item.id)}
      >
        <Icon name={item.icon} size={14} />
        <span class="side-label">{item.label}</span>
        {#if item.id === 'errors' && errorLog.entries.length > 0}
          <span class="side-count mono">{errorLog.entries.length}</span>
        {/if}
      </button>
    {/each}
  </nav>

  <div class="dialog-body scroll">
    {#if section === 'about'}
    <section class="block" aria-labelledby="settings-version">
      <div class="block-head">
        <h3 id="settings-version">版本資訊</h3>
        <div class="head-actions">
          {#if session.desktop}
            <button class="btn" onclick={showReleaseNotes} disabled={!version}>
              <Icon name="file-text" />查看更新內容
            </button>
          {/if}
          <button class="btn" onclick={copyVersion}><Icon name="copy" />複製</button>
        </div>
      </div>
      <dl class="kv info">
        <dt>App 版本</dt>
        <dd>
          {#if session.desktop}
            {version || '讀取中…'}
          {:else}
            {FRONTEND_VERSION} <span class="badge badge--sample">瀏覽器預覽</span>
          {/if}
        </dd>
        <dt>Build 號</dt>
        <dd>{BUILD_ID}</dd>
        <dt>應用程式種類</dt>
        <dd>{updateState.label}</dd>
        <dt>建置時間</dt>
        <dd>{buildTime}</dd>
        <dt>判定規則修訂</dt>
        <dd>{SOLVER_REVISION}</dd>
        <dt>模型</dt>
        <dd>
          {#if temoto}
            <span class={`scoring-model scoring-model--${temoto.color}`}><span class="scoring-dot" aria-hidden="true"></span>{temoto.label}</span>
            <span class="muted">基於 {baseName}</span>
          {:else}
            {baseName}
          {/if}
        </dd>
        <dt>評分方式</dt>
        <dd>
          {SCORING_LABEL} <span class="muted mono">{SCORING_V3}・schema {SCHEMA_VERSION}</span>
        </dd>
      </dl>

    </section>

    <section class="block" aria-labelledby="settings-update">
      <div class="block-head">
        <h3 id="settings-update">軟體更新</h3>
        {#if session.desktop}
          <button class="btn" onclick={checkUpdateManually} disabled={updateState.checking}>
            <Icon name={updateState.checking ? 'loader' : 'refresh-cw'} spin={updateState.checking} />
            {updateState.checking ? '檢查中…' : '檢查更新'}
          </button>
        {/if}
      </div>
      {#if !session.desktop}
        <p class="field-hint">瀏覽器預覽沒有版本檢查，請用桌面版查看更新。</p>
      {:else if updateState.checking && !updateState.result}
        <p class="field-hint">正在向 GitHub 查詢最新版本…</p>
      {:else if updateState.result?.hasUpdate}
        <p class="update-available">
          有新版本 <span class="mono">v{updateState.result.latest}</span>
         （目前 <span class="mono">v{updateState.result.current}</span>）
        </p>
        {#if updateState.canSelfUpdate}
          {#if updateState.downloaded}
            {#if updateState.installsPackage}
              <p class="field-hint">已下載 <span class="mono">{updateState.downloaded.name}</span>。{updateState.readyHint}</p>
            {:else}
              <p class="field-hint">
                已下載到 {updateState.downloaded.fallback ? '「下載」資料夾' : '目前程式所在的資料夾'}（<span class="mono">{updateState.downloaded.name}</span>）。
                重新啟動就會換成新版，舊版可以在新版開啟後刪除。
              </p>
            {/if}
          {:else if updateState.downloading}
            <div class="update-progress" role="progressbar" aria-label="下載更新" aria-valuenow={updateState.percent} aria-valuemin={0} aria-valuemax={100}>
              <div class="update-progress-fill" style={`width:${updateState.percent}%`}></div>
            </div>
            <p class="field-hint mono">{updateState.percent}%</p>
          {:else}
            <p class="field-hint help">{updateState.downloadHint}</p>
          {/if}
          {#if updateState.downloadError}
            <p class="field-error">{updateState.downloadError}</p>
          {/if}
          <div class="data-actions">
            {#if updateState.downloaded}
              <button class="btn btn--primary" onclick={() => void updateState.restart()} disabled={updateState.restarting}>
                <Icon name={updateState.restarting ? 'loader' : 'refresh-cw'} spin={updateState.restarting} />
                {updateState.installsPackage ? (updateState.restarting ? '安裝中…' : '安裝並重新啟動') : '重新啟動並更新'}
              </button>
            {:else}
              <button class="btn btn--primary" onclick={() => void updateState.download()} disabled={updateState.downloading}>
                <Icon name={updateState.downloading ? 'loader' : 'download'} spin={updateState.downloading} />
                {updateState.downloading ? '下載中…' : `下載並更新 v${updateState.result.latest}`}
              </button>
            {/if}
            <button class="btn" onclick={openUpdateDownload}>
              <Icon name="external-link" />在 GitHub 查看
            </button>
          </div>
        {:else}
          <p class="field-hint">{updateState.manualHint}</p>
          <div class="data-actions">
            <button class="btn btn--primary" onclick={openUpdateDownload}>
              <Icon name="download" />前往下載 v{updateState.result.latest}
            </button>
          </div>
        {/if}
      {:else if updateState.result}
        <p class="field-hint">
          已是最新版本（<span class="mono">v{updateState.result.current}</span>）。
          {#if updateState.lastChecked}
            <span class="muted">上次檢查：{formatTime(updateState.lastChecked)}</span>
          {/if}
        </p>
      {:else if updateState.error}
        <p class="field-error">{updateState.error}</p>
        <p class="field-hint help">離線或 GitHub 忙碌時會檢查失敗，不影響使用，稍後再試即可。</p>
      {:else}
        <p class="field-hint">
          尚未檢查。<span class="help">每次開啟都會自動檢查一次，也可隨時按「檢查更新」。</span>
        </p>
      {/if}
    </section>

    <!-- 版權聲明：授權要求一定要看得到的內容集中在這一區。整區不加 .help，精簡模式也要看得到。 -->
    <section class="block" aria-labelledby="settings-legal">
      <div class="block-head">
        <h3 id="settings-legal">版權聲明</h3>
      </div>
      <dl class="kv info">
        <!-- AGPL-3.0 要求有操作介面的程式顯示著作權、不附擔保、可依授權再散布，以及去哪裡看授權全文，四樣不能再縮；不加 .help，精簡模式也要看得到。 -->
        <dt>本程式</dt>
        <dd>
          <span class="credit">
            © 2026 maidx project，以 <button
              class="linkish"
              onclick={() => void openExternalUrl('https://www.gnu.org/licenses/agpl-3.0.html')}>AGPL-3.0</button
            > 授權：不附擔保，可依條款再散布。<button
              class="linkish"
              onclick={() => void openExternalUrl('https://github.com/silver0416/MaiMotionDemo')}>原始碼</button
            >
          </span>
        </dd>
        <!-- CC BY-SA 4.0 最少要有作者、授權（附連結）與「已修改」三樣，不能再縮（frontend/src/assets/cloud/SOURCES.md）；不加 .help，精簡模式也要看得到。 -->
        <dt>素材出處</dt>
        <dd>
          <span class="credit">
            <button class="linkish" onclick={() => void openExternalUrl('https://openmoji.org/')}>OpenMoji</button>（<button
              class="linkish"
              onclick={() => void openExternalUrl('https://creativecommons.org/licenses/by-sa/4.0/')}>CC BY-SA 4.0</button
            >），已修改
          </span>
        </dd>
      </dl>
    </section>
    {/if}

    {#if section === 'appearance'}
      <section class="block" aria-labelledby="settings-scheme">
        <div class="block-head">
          <h3 id="settings-scheme">深淺模式</h3>
        </div>
        <div class="seg scheme-seg" role="radiogroup" aria-labelledby="settings-scheme" use:segmented>
          {#each APPEARANCES as item (item.id)}
            <button
              class="seg-btn"
              role="radio"
              aria-checked={theme.appearance === item.id}
              onclick={() => theme.setAppearance(item.id)}
            >
              {item.label}
            </button>
          {/each}
        </div>
        <p class="field-hint">
          目前是{theme.scheme === 'light' ? '淺色' : '深色'}。<span class="help">淺色固定使用「{LIGHT_PALETTE.label}」：{LIGHT_PALETTE.hint}
          主視窗與影片同步視窗一起切換。</span>
        </p>
      </section>

      <section class="block" aria-labelledby="settings-palette">
        <div class="block-head">
          <h3 id="settings-palette">深色配色</h3>
        </div>
        <div class="palettes" role="radiogroup" aria-labelledby="settings-palette">
          {#each DARK_PALETTES as item (item.id)}
            <button
              class="palette"
              role="radio"
              aria-checked={theme.dark === item.id}
              onclick={() => theme.setDark(item.id)}
            >
              <span class="palette-swatches" aria-hidden="true">
                {#each item.swatches as color, index (index)}
                  <span class="palette-swatch" style={`background:${color}`}></span>
                {/each}
              </span>
              <span class="palette-name">
                {item.label}
                {#if theme.dark === item.id}<Icon name="check" size={14} />{/if}
              </span>
              <span class="palette-hint help">{item.hint}</span>
            </button>
          {/each}
        </div>
        {#if theme.scheme === 'light'}
          <p class="field-hint help">目前是淺色模式；切回深色時才會用這裡選的配色。</p>
        {/if}
      </section>

      <section class="block" aria-labelledby="settings-hands">
        <div class="block-head">
          <h3 id="settings-hands">手部樣式</h3>
        </div>
        <div class="palettes" role="radiogroup" aria-labelledby="settings-hands">
          {#each HAND_STYLES as item (item.id)}
            <button
              class="hand-style"
              role="radio"
              aria-checked={theme.hands === item.id}
              onclick={() => theme.setHands(item.id)}
            >
              <!-- 示意圖：縮小的盤面一角，左右手各一隻、稍微內八。和盤面一樣固定黑底。 -->
              <svg class="hand-style-art" viewBox="0 0 200 112" aria-hidden="true">
                <rect class="art-board" width="200" height="112" />
                {#each [['left', 64, 12], ['right', 136, -12]] as const as [side, x, degrees] (side)}
                  <g class={`art-hand art-hand--${side}`} transform={`translate(${x} 58) rotate(${degrees})`}>
                    {#if item.id === 'glove'}
                      <g transform={`scale(${side === 'left' ? -66 : 66} 66)`}>
                        <path class="art-glove" d={GLOVE_BODY} />
                        <rect class="art-cuff" {...GLOVE_CUFF} rx={GLOVE_CUFF.height / 2} />
                      </g>
                    {:else}
                      <path class="art-front" d={frontArc(27)} />
                      <circle class="art-dot" r="20" />
                      <!-- 字母不跟著轉。 -->
                      <text
                        class="art-letter"
                        transform={`rotate(${-degrees})`}
                        text-anchor="middle"
                        dominant-baseline="central"
                      >
                        {side === 'left' ? 'L' : 'R'}
                      </text>
                    {/if}
                  </g>
                {/each}
              </svg>
              <span class="hand-style-text">
                <span class="palette-name">
                  {item.label}
                  {#if theme.hands === item.id}<Icon name="check" size={14} />{/if}
                </span>
                <span class="palette-hint help">{item.hint}</span>
              </span>
            </button>
          {/each}
        </div>
        <div class="hand-scale">
          <NumberField
            label="手部尺寸"
            hint="只改變盤面上手的顯示大小，不影響左右手分配與判定。"
            value={theme.handScale}
            min={HAND_SCALE_RANGE.min}
            max={HAND_SCALE_RANGE.max}
            step={HAND_SCALE_RANGE.step}
            unit="%"
            onValue={(value) => theme.setHandScale(value)}
          />
        </div>
      </section>

      <section class="block" aria-labelledby="settings-help">
        <div class="block-head">
          <h3 id="settings-help">說明文字</h3>
        </div>
        <label class="check">
          <input type="checkbox" checked={theme.help} onchange={(event) => theme.setHelp(event.currentTarget.checked)} />
          <span>
            詳細模式
            <span class="field-hint help">顯示操作說明、欄位提示、圖例與通知內文。關掉是精簡模式（預設），只留標題、數字、狀態與錯誤警告；主視窗與影片同步視窗一起切換。</span>
          </span>
        </label>
      </section>
    {/if}

    {#if section === 'keys'}
      {#each keyGroups as group, index (group.id)}
        <section class="block" aria-labelledby={`settings-keys-${group.id}`}>
          <div class="block-head">
            <h3 id={`settings-keys-${group.id}`}>{group.label}</h3>
            {#if index === 0}
              <div class="head-actions">
                <button class="btn" onclick={resetAllKeys} disabled={!keymap.anyCustomized}>
                  <Icon name="rotate-ccw" />全部還原預設
                </button>
              </div>
            {/if}
          </div>
          {#if index === 0}
            <p class="field-hint help">
              點一下右邊的按鍵，再按下想換成的鍵（可以加 Shift），按 Esc 取消。同一個視窗裡一個鍵只做一件事：換成別項在用的鍵時，那一項會讓出來。
            </p>
          {:else if group.id === 'annotate'}
            <p class="field-hint help">在右側「標注」分頁時有效；在影片同步視窗按也會標到主視窗（分組除外）。</p>
          {:else if group.id === 'video'}
            <p class="field-hint help">在影片同步視窗裡有效。</p>
          {/if}
          <ul class="key-list">
            {#each group.ids as id (id)}
              {@const keys = keysText(id)}
              {@const clashes = keymap.clashes(id)}
              <li class="key-row">
                <span class="key-label">{actionLabel(id)}</span>
                <button
                  class="btn key-btn"
                  class:is-empty={!keys && capturing !== id}
                  aria-pressed={capturing === id}
                  aria-label={`${actionLabel(id)}：${capturing === id ? '請按下新的鍵' : keys || '未設定'}；按一下更換`}
                  onclick={() => toggleCapture(id)}
                >
                  {capturing === id ? '按下新的鍵' : keys || '未設定'}
                </button>
                {#if capturing === id}
                  <button class="btn btn--ghost" data-capture-action onclick={() => unbindKey(id)}>不設定</button>
                {:else if keymap.isCustomized(id)}
                  <button
                    class="btn btn--round"
                    aria-label={`「${actionLabel(id)}」還原預設`}
                    title="還原預設"
                    onclick={() => resetKey(id)}
                  >
                    <Icon name="rotate-ccw" />
                  </button>
                {/if}
                {#if keyNote?.id === id}
                  <p class="field-hint key-note" class:is-warn={keyNote.tone === 'warn'} role="status">{keyNote.text}</p>
                {:else if clashes.length > 0}
                  <p class="field-hint key-note is-warn">和「{clashes.map(actionLabel).join('」「')}」用同一個鍵，只有排前面的那一項有效。</p>
                {/if}
              </li>
            {/each}
          </ul>
        </section>
      {/each}
    {/if}

    {#if section === 'errors'}
    <section class="block" aria-labelledby="settings-errors">
      <div class="block-head">
        <h3 id="settings-errors">
          錯誤紀錄
          <span class="muted mono">{errorLog.entries.length}</span>
        </h3>
        <button class="btn btn--primary" onclick={copyAndClear} disabled={errorLog.entries.length === 0}>
          <Icon name="copy" />複製並清除
        </button>
      </div>
      <p class="field-hint help">
        譜面匯入失敗（下載失敗、呼叫核心失敗、語法錯誤或未支援）會自動記在這裡，相同的錯誤只記一筆並累計次數。
        複製後貼給開發者，紀錄會自動清除，避免下次重複回報。
      </p>

      {#if errorLog.entries.length === 0}
        <p class="empty small muted">目前沒有錯誤紀錄。</p>
      {:else}
        <ul class="errors scroll">
          {#each errorLog.entries as entry (entry.fingerprint)}
            <li class="error">
              <div class="error-head">
                <span class="badge badge--quiet">{FAILURE_KIND_LABEL[entry.kind]}</span>
                <span class="error-title">{entry.origin}・{entry.title}</span>
              </div>
              <p class="error-summary small">{entry.summary}</p>
              <p class="xsmall muted mono">
                {formatTime(entry.lastAt)}{entry.count > 1 ? `・共 ${entry.count} 次` : ''}
              </p>
            </li>
          {/each}
        </ul>
      {/if}
    </section>
    {/if}

    {#if section === 'video' && session.desktop}
      <section class="block" aria-labelledby="settings-video">
        <div class="block-head">
          <h3 id="settings-video">影片同步</h3>
        </div>

        <div class="data-row">
          <div class="data-text">
            <div class="data-title">yt-dlp</div>
            <p class="xsmall muted mono">
              {#if videos.status?.ytDlp}
                {videos.status.ytDlp.version}{videos.status.ytDlp.managed ? '' : '（系統安裝，不由本程式更新）'}
              {:else if videos.status}
                尚未下載
              {:else}
                偵測中…
              {/if}
            </p>
            <p class="field-hint help">搜尋與下載 YouTube 影片用。YouTube 改版後舊版常會失效，下載失敗時先更新。</p>
          </div>
          <div class="data-actions">
            <button class="btn" onclick={() => void updateTool('yt-dlp')} disabled={!!videos.installing['yt-dlp'] || !videos.status?.installable}>
              <Icon name={videos.installing['yt-dlp'] ? 'loader' : 'download'} spin={!!videos.installing['yt-dlp']} />
              {videos.status?.ytDlp?.managed ? '更新' : '下載'}
            </button>
          </div>
        </div>

        <div class="data-row">
          <div class="data-text">
            <div class="data-title">JS 執行環境</div>
            <p class="xsmall muted mono">
              {#if videos.status?.runtime}
                {videos.status.runtime.kind === 'deno' ? 'Deno' : 'Node.js'} {videos.status.runtime.version}{videos.status.runtime.managed ? '' : '（系統安裝）'}
              {:else if videos.status}
                未偵測到
              {:else}
                偵測中…
              {/if}
            </p>
            <p class="field-hint help">yt-dlp 需要它才能通過 YouTube 的檢查。已安裝 Node.js 或 Deno 就不用另外下載。</p>
          </div>
          <div class="data-actions">
            {#if !videos.status?.runtime || videos.status.runtime.managed}
              <button class="btn" onclick={() => void updateTool('deno')} disabled={!!videos.installing.deno || !videos.status?.installable}>
                <Icon name={videos.installing.deno ? 'loader' : 'download'} spin={!!videos.installing.deno} />
                {videos.status?.runtime?.managed ? '更新 Deno' : '下載 Deno'}
              </button>
            {/if}
          </div>
        </div>

        <div class="data-row" class:is-confirming={confirming === 'videos'}>
          <div class="data-text">
            <div class="data-title">已下載的影片</div>
            <p class="xsmall muted mono usage">
              <span>{videos.entries.length} 部・{formatBytes(videos.cache?.bytes ?? 0)}</span>
            </p>
            <p class="field-hint help">刪除後標注裡的影片連結與對齊都會保留，需要時再下載一次即可。</p>
            {#if confirming === 'videos'}
              <p class="field-error">再按一次「確定清除」才會刪除全部影片。</p>
            {/if}
          </div>
          <div class="data-actions">
            {#if confirming === 'videos'}
              <button class="btn" onclick={() => (confirming = null)} disabled={working}>取消</button>
            {/if}
            <button
              class="btn"
              class:btn--danger={confirming === 'videos'}
              onclick={clearVideos}
              disabled={working || (confirming !== 'videos' && (videos.cache?.files ?? 0) === 0)}
            >
              <Icon name="trash" />{confirming === 'videos' ? '確定清除' : '全部清除'}
            </button>
          </div>
        </div>

        {#if videos.entries.length > 0}
          <ul class="video-list">
            {#each videos.entries as entry (entry.id)}
              <li class="video-item">
                <div class="data-text">
                  <span class="small video-title" title={entry.title}>{entry.title}</span>
                  <span class="xsmall muted mono">
                    {formatDuration(entry.duration)}{entry.height ? `・${entry.height}p` : ''}・{formatBytes(entry.bytes)}
                  </span>
                </div>
                <button class="btn btn--icon" onclick={() => void removeVideo(entry.id)} aria-label={`刪除 ${entry.title}`} title="刪除這部影片">
                  <Icon name="trash" />
                </button>
              </li>
            {/each}
          </ul>
        {/if}
      </section>
    {/if}

    {#if section === 'export' && session.desktop}
      <section class="block" aria-labelledby="settings-export">
        <div class="block-head">
          <h3 id="settings-export">匯出</h3>
        </div>

        <div class="data-row">
          <div class="data-text">
            <div class="data-title">預設匯出資料夾</div>
            <p class="xsmall muted mono path">{exportPrefs.dir || '未指定（另存新檔從系統預設位置開始）'}</p>
            <p class="field-hint help">匯出標記檔時，另存新檔會先開在這個資料夾。</p>
          </div>
          <div class="data-actions">
            <button class="btn" onclick={() => void exportPrefs.pickDir()}>
              <Icon name="folder-open" />選擇
            </button>
            {#if exportPrefs.dir}
              <button class="btn" onclick={() => exportPrefs.setDir('')}>
                <Icon name="x" />清除
              </button>
            {/if}
          </div>
        </div>

        <label class="check" class:is-disabled={!exportPrefs.dir}>
          <input
            type="checkbox"
            checked={exportPrefs.skipAsk}
            disabled={!exportPrefs.dir}
            onchange={(event) => exportPrefs.setSkipAsk(event.currentTarget.checked)}
          />
          <span>
            不再詢問位置，直接存到預設資料夾
            <span class="field-hint help">同名檔案已存在時自動加上編號，不會覆寫。需要先指定預設資料夾。</span>
          </span>
        </label>
      </section>
    {/if}

    {#if section === 'plugins' && session.desktop}
      <PluginSection bind:this={pluginSection} />
    {/if}

    {#if section === 'sync' && session.desktop}
      <CloudSyncSection />
    {/if}

    {#if section === 'data'}
    <section class="block" aria-labelledby="settings-data">
      <div class="block-head">
        <h3 id="settings-data">資料管理</h3>
      </div>

      <div class="data-row">
        <div class="data-text">
          <div class="data-title">
            清除暫存資料
          </div>
          <p class="xsmall muted mono usage">
            {#if cacheCount !== null}<span>分析快取 {cacheCount} 筆</span>{/if}
            {#if evaluationCount !== null}<span>比對暫存 {evaluationCount} 筆</span>{/if}
            {#if wikiCache}
              <span>譜面網站快取 {wikiCache.files} 個檔案・{formatBytes(wikiCache.bytes)}</span>
            {/if}
          </p>
          <p class="field-hint help">
            刪除已保存的分析結果、標注比對的暫存{session.desktop ? '，以及 simai Wiki、adxdls 的索引與譜面快取' : ''}。
            譜面紀錄、標注、參數與顯示設定都會保留；下次開啟譜面時重新分析{session.desktop ? '，搜尋譜面網站時重新下載索引' : ''}。
          </p>
        </div>
        <div class="data-actions">
          {#if confirming === 'cache'}
            <button class="btn" onclick={() => (confirming = null)} disabled={working}>取消</button>
          {/if}
          <button
            class="btn"
            class:btn--danger={confirming === 'cache'}
            onclick={clearCache}
            disabled={working || (confirming !== 'cache' && !hasCache)}
          >
            <Icon name="database" />{confirming === 'cache' ? '確定清除' : '清除暫存'}
          </button>
        </div>
      </div>

      {#each resultPacks.packs as pack (pack.id)}
        {@const asking = confirming === `pack:${pack.id}`}
        {@const outdated = isOlder(pack.revision, RESULT_REVISION)}
        <div class="data-row" class:is-confirming={asking}>
          <div class="data-text">
            <div class="data-title">
              <span>手順檔「{pack.title}」</span>
              {#if outdated}<span class="badge badge--quiet">已過期</span>{/if}
            </div>
            <p class="xsmall muted mono usage">
              <span>{pack.songs} 首・{pack.charts.length} 張・{formatBytes(pack.file.size)}</span>
              <span>v{pack.app} 計算</span>
            </p>
            <p class="field-hint help">
              {outdated
                ? '這份是舊版算的，載入這些譜面時會用目前的版本重新分析。可以移除，譜面紀錄與標注不受影響。'
                : '載入這些譜面時直接顯示算好的手順，不用再分析。移除後照常分析，譜面紀錄與標注不受影響。'}
            </p>
          </div>
          <div class="data-actions">
            {#if asking}
              <button class="btn" onclick={() => (confirming = null)}>取消</button>
            {/if}
            <button class="btn" class:btn--danger={asking} onclick={() => removePack(pack)}>
              <Icon name="trash" />{asking ? '確定移除' : '移除'}
            </button>
          </div>
        </div>
      {/each}

      <div class="data-row" class:is-confirming={confirming === 'all'}>
        <div class="data-text">
          <div class="data-title">清除所有使用者資料</div>
          <p class="field-hint">
            刪除全部譜面紀錄（{records.items.length} 筆）、標記指示檔、手順檔、參數與顯示設定、錯誤紀錄、分析與比對暫存、Wiki
            快取、欄寬等介面偏好，回到第一次啟動的狀態。無法復原。{#if cloudSync.connection}已連結的雲端同步也會中斷連結，雲端上的資料不會刪除。{/if}
          </p>
          {#if confirming === 'all'}
            <p class="field-error">再按一次「確定全部清除」才會執行，應用程式會重新載入。</p>
          {/if}
        </div>
        <div class="data-actions">
          {#if confirming === 'all'}
            <button class="btn" onclick={() => (confirming = null)} disabled={working}>取消</button>
          {/if}
          <button class="btn btn--danger" onclick={clearAll} disabled={working}>
            <Icon name={working && confirming === 'all' ? 'loader' : 'trash'} spin={working && confirming === 'all'} />
            {confirming === 'all' ? '確定全部清除' : '清除全部'}
          </button>
        </div>
      </div>
    </section>
    {/if}
  </div>
  </div>
</dialog>

<!-- 外掛要使用者勾選項目時開的對話框；放在設定頁外面，設定頁關掉後動作才結束也開得起來。 -->
{#if session.desktop}
  <PluginSelectDialog />
{/if}

<style>
  /* 固定高度：換分類時對話框不會跟著內容忽大忽小。 */
  .dialog {
    width: min(820px, calc(100vw - 32px));
    height: min(640px, calc(100vh - 32px));
    max-height: calc(100vh - 32px);
    padding: 0;
    color: var(--c-text);
    background: var(--c-panel);
    border: 1px solid var(--c-border);
    border-radius: var(--radius-dialog);
    box-shadow: var(--shadow-dialog);
  }

  .dialog[open] {
    display: flex;
    flex-direction: column;
    animation: dialog-in 220ms cubic-bezier(0.2, 0.9, 0.3, 1.15);
  }

  .dialog[open].is-closing {
    animation: dialog-out 140ms ease-in forwards;
  }

  @keyframes dialog-in {
    from {
      opacity: 0;
      transform: translateY(12px) scale(0.96);
    }
  }

  @keyframes dialog-out {
    to {
      opacity: 0;
      transform: translateY(8px) scale(0.97);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .dialog[open],
    .dialog[open].is-closing {
      animation: none;
    }
  }

  .dialog::backdrop {
    background: none;
  }

  .dialog-head {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-3) var(--space-4);
    border-bottom: 1px solid var(--c-border);
  }

  .dialog-main {
    display: grid;
    grid-template-columns: 168px minmax(0, 1fr);
    flex: 1 1 auto;
    min-height: 0;
  }

  .side {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: var(--space-2);
    border-right: 1px solid var(--c-border);
  }

  .side-item {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    width: 100%;
    min-height: 34px;
    padding: 0 14px;
    color: var(--c-text-dim);
    font: inherit;
    font-size: var(--fs-sm);
    text-align: left;
    background: none;
    border: none;
    border-radius: var(--radius-pill);
    cursor: pointer;
    transition:
      background-color 120ms ease,
      color 120ms ease;
  }

  .side-item:hover {
    color: var(--c-text);
    background: var(--c-control);
  }

  .side-item.is-active {
    color: var(--c-text-strong);
    background: var(--c-control-hover);
  }

  .side-item:focus-visible {
    outline: 2px solid var(--c-focus);
    outline-offset: -2px;
  }

  .side-label {
    flex: 1;
    min-width: 0;
  }

  .side-count {
    padding: 0 6px;
    font-size: var(--fs-xs);
    color: var(--c-on-danger);
    background: var(--c-danger);
    border-radius: var(--radius-pill);
  }

  .scheme-seg {
    max-width: 360px;
  }

  .palettes {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(170px, 1fr));
    gap: var(--space-2);
  }

  /* 配色卡：選中時框線用主色。色票是該配色本身的顏色，不跟著目前配色變。 */
  .palette {
    display: flex;
    flex-direction: column;
    align-items: stretch;
    gap: 6px;
    padding: 12px 14px;
    border: 1px solid transparent;
    border-radius: var(--radius-item);
    background: var(--c-control);
    color: var(--c-text);
    text-align: left;
    cursor: pointer;
    transition:
      background-color 120ms ease,
      border-color 160ms ease,
      transform 90ms ease-out;
  }

  .palette:hover {
    background: var(--c-control-hover);
  }

  .palette:active {
    transform: scale(0.98);
  }

  .palette[aria-checked='true'] {
    border-color: var(--c-primary);
    background: var(--c-control-hover);
  }

  /* 手部樣式卡：上面是示意圖（貼齊卡片邊緣、固定黑底，和盤面一樣），下面是名稱與說明。
     狀態和配色卡一致：選中時框線用主色。 */
  .hand-style {
    display: flex;
    flex-direction: column;
    align-items: stretch;
    padding: 0;
    overflow: hidden;
    border: 1px solid transparent;
    border-radius: var(--radius-item);
    background: var(--c-control);
    color: var(--c-text);
    text-align: left;
    cursor: pointer;
    transition:
      background-color 120ms ease,
      border-color 160ms ease,
      transform 90ms ease-out;
  }

  .hand-style:hover {
    background: var(--c-control-hover);
  }

  .hand-style:active {
    transform: scale(0.98);
  }

  .hand-style[aria-checked='true'] {
    border-color: var(--c-primary);
    background: var(--c-control-hover);
  }

  .hand-scale {
    max-width: 360px;
  }

  .hand-style-art {
    display: block;
    width: 100%;
    height: auto;
  }

  .hand-style-text {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 10px 14px 12px;
  }

  /* 示意圖裡的顏色和盤面一致：固定的黑底與中性色，手色跟著配色。 */
  .art-board {
    fill: #000;
  }

  .art-glove {
    fill: #f6f8fc;
  }

  .art-dot {
    fill: #11151a;
    stroke-width: 3.2;
  }

  .art-front {
    fill: none;
    stroke-width: 2.8;
    stroke-linecap: round;
  }

  .art-letter {
    font-family: var(--font-mono);
    font-size: 18px;
    font-weight: 700;
  }

  .art-hand--left .art-cuff,
  .art-hand--left .art-letter {
    fill: var(--c-left);
  }

  .art-hand--left .art-dot,
  .art-hand--left .art-front {
    stroke: var(--c-left);
  }

  .art-hand--right .art-cuff,
  .art-hand--right .art-letter {
    fill: var(--c-right);
  }

  .art-hand--right .art-dot,
  .art-hand--right .art-front {
    stroke: var(--c-right);
  }

  .palette-swatches {
    display: flex;
    gap: 4px;
  }

  .palette-swatch {
    flex: 1 1 0;
    height: 22px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--c-border-strong);
  }

  .palette-name {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: var(--fs-md);
    font-weight: 600;
    color: var(--c-text-strong);
  }

  .palette-name :global(.icon) {
    color: var(--c-primary);
  }

  .palette-hint {
    font-size: var(--fs-xs);
    line-height: 1.5;
    color: var(--c-text-dim);
  }

  .dialog-body {
    min-height: 0;
  }

  @media (max-width: 560px) {
    .dialog-main {
      grid-template-columns: minmax(0, 1fr);
      grid-template-rows: auto minmax(0, 1fr);
    }

    .side {
      flex-direction: row;
      overflow-x: auto;
      border-right: none;
      border-bottom: 1px solid var(--c-border);
    }

    .side-item {
      width: auto;
      white-space: nowrap;
    }
  }

  /* 區塊之間只用分隔線，不再加一層外框。 */
  .block {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding: var(--space-4);
    border-bottom: 1px solid var(--c-border);
  }

  .block:last-child {
    border-bottom: none;
  }

  .block-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    min-height: 30px;
  }

  .path {
    overflow-wrap: anywhere;
  }

  .check.is-disabled {
    color: var(--c-text-dim);
    cursor: not-allowed;
  }

  .block-head h3 {
    display: flex;
    align-items: baseline;
    gap: var(--space-2);
  }

  /*
   * 快捷鍵：每列「動作｜按鍵｜還原或不設定」，用 subgrid 對齊；按鍵欄固定寬度，
   * 三個分組的按鍵鈕才會上下對齊（最長的預設是「Del／Backspace」）。
   */
  .key-list {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(128px, auto) 64px;
    align-items: center;
    column-gap: var(--space-2);
    row-gap: var(--space-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .key-row {
    display: grid;
    grid-column: 1 / -1;
    grid-template-columns: subgrid;
    align-items: center;
    row-gap: var(--space-1);
  }

  .key-label {
    font-size: var(--fs-sm);
    min-width: 0;
  }

  .key-btn {
    justify-content: center;
    width: 100%;
    font-family: var(--font-mono);
  }

  .key-row > .btn--round,
  .key-row > .btn--ghost {
    justify-self: start;
  }

  .key-btn.is-empty {
    color: var(--c-text-dim);
  }

  .key-note {
    grid-column: 1 / -1;
    margin: 0;
  }

  .key-note.is-warn {
    color: var(--c-accent);
  }

  .head-actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: var(--space-2);
  }

  .info dd {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .empty {
    padding: var(--space-2) 0;
  }

  /* 目前的模型：TemotoAI 以模型原色的圓點區分各個模型，只寫系列名稱（TemotoAI-1／TemotoAI-2／TemotoAI-3），不顯示模型名稱。 */
  .scoring-model {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-weight: 700;
    color: var(--c-text-strong);
  }

  .scoring-dot {
    width: 9px;
    height: 9px;
    border-radius: var(--radius-pill);
    background: var(--dot);
  }

  /* 山吹色原值在淺色配色只有 1.7:1，圓點用 --c-yamabuki（深色配色是原值，淺色配色是加深的 #9c5e00）。 */
  .scoring-model--yamabuki {
    --dot: var(--c-yamabuki);
  }

  /* 鉛丹色同理：原值在淺色配色只有 2.9:1，淺色配色的 --c-entan 是加深的 #bb4025。 */
  .scoring-model--entan {
    --dot: var(--c-entan);
  }

  /* 浅葱色同理：原值在淺色配色只有 2.9:1，淺色配色的 --c-asagi 是加深的 #007884。 */
  .scoring-model--asagi {
    --dot: var(--c-asagi);
  }

  /* 萌黄色同理：原值在淺色配色只有 1.7:1，淺色配色的 --c-moegi 是加深的 #5b750c。 */
  .scoring-model--moegi {
    --dot: var(--c-moegi);
  }

  .scoring-model--konruri {
    --dot: var(--c-konruri-deep);
  }

  .scoring-model--shoubu {
    --dot: var(--c-shoubu-deep);
  }

  .scoring-model--rurikon {
    --dot: var(--c-rurikon-deep);
  }

  .scoring-model--ayame {
    --dot: var(--c-ayame-deep);
  }

  .scoring-model--ruri {
    --dot: var(--c-ruri-deep);
  }

  .scoring-model--tokiwa {
    --dot: var(--c-tokiwa-deep);
  }

  .scoring-model--akane {
    --dot: var(--c-akane-deep);
  }

  .update-available {
    font-weight: 600;
  }

  .errors {
    list-style: none;
    margin: 0;
    padding: 0;
    max-height: 240px;
    border-top: 1px solid var(--c-border);
  }

  .error {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: var(--space-2) 0;
    border-bottom: 1px solid var(--c-border);
  }

  .error:last-child {
    border-bottom: none;
  }

  .error-head {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
  }

  .error-title {
    min-width: 0;
    font-size: var(--fs-sm);
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .error-summary {
    overflow-wrap: anywhere;
  }

  .data-row {
    display: flex;
    align-items: flex-start;
    gap: var(--space-4);
  }

  .data-row + .data-row {
    padding-top: var(--space-3);
    border-top: 1px solid var(--c-border);
  }

  .data-text {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    flex: 1 1 auto;
    min-width: 0;
  }

  .data-title {
    display: flex;
    align-items: baseline;
    gap: var(--space-2);
    font-weight: 600;
  }

  .usage {
    display: flex;
    flex-wrap: wrap;
    gap: 0 var(--space-3);
  }

  .data-actions {
    display: flex;
    gap: var(--space-2);
    flex: none;
  }

  .update-progress {
    height: 6px;
    background: var(--c-control);
    border-radius: var(--radius-pill);
    overflow: hidden;
  }

  .update-progress-fill {
    height: 100%;
    border-radius: var(--radius-pill);
    background: var(--c-primary);
    transition: width 240ms ease-out;
  }

  .video-list {
    display: flex;
    flex-direction: column;
    max-height: 220px;
    margin: 0;
    padding: 0;
    overflow-y: auto;
    list-style: none;
    border-top: 1px solid var(--c-border);
  }

  .video-item {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-2) 0;
    border-bottom: 1px solid var(--c-border);
  }

  .video-title {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  @media (max-width: 559px) {
    .data-row {
      flex-direction: column;
      gap: var(--space-2);
    }
  }

  /* Claude Design 定案的對話框：標題列左側多留空間，標題用顯示字型。 */
  .dialog-head {
    padding: 16px 16px 16px 24px;
  }
</style>
