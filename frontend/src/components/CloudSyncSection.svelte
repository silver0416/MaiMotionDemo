<script lang="ts">
  /**
   * 設定頁的「雲端同步」分類（只有桌面版）：三家雲端各一顆按鈕（Google 雲端硬碟、Dropbox、OneDrive）、同步狀態、中斷連結，
   * 以及要使用者決定的事（第一次同步留哪邊、兩台各自標過的重複譜面）。
   *
   * 存取範圍、存了什麼等細節寫在文件站的「雲端同步」頁（2026-12-10 使用者要求從這裡移過去）；
   * 這裡只留一句「資料只會在你的電腦和你自己的雲端之間傳送」（2026-12-10 使用者定的文字）與文件、隱私權政策的連結，不加 .help，精簡模式也看得到。
   *
   * 標誌照各家品牌規範（assets/cloud/SOURCES.md）：原檔不改色、按鈕用中性底，不用品牌色當底色。
   * OneDrive 的產品圖示要微軟授權，改用 Microsoft 四色方塊（2026-12-10 使用者同意）。
   */
  import Icon from './Icon.svelte';
  import { openExternalUrl } from '../lib/api';
  import { ACCOUNT_LABEL, CONNECTED_APPS_URL, PROVIDER_LABEL, type CloudProvider } from '../lib/sync/cloud';
  import googleDriveLogo from '../assets/cloud/google-drive.png';
  import dropboxGlyph from '../assets/cloud/dropbox-glyph.svg';
  import microsoftLogo from '../assets/cloud/microsoft-logo.svg';
  import { PREFS_OBJECT, SETTINGS_OBJECT, type SyncObject } from '../lib/sync/changes';
  import type { DuplicateChoice } from '../lib/sync/duplicates';
  import type { DuplicateQuestion } from '../lib/sync/local.svelte';
  import { cloudSync } from '../state/cloudSync.svelte';

  const PRIVACY_URL = 'https://maimotiondemo.bapu.dev/privacy';
  const GUIDE_URL = 'https://maimotiondemo.bapu.dev/more/cloud-sync';

  /** 各家按鈕的標誌（原檔，不改色）。size 讓三個標誌看起來一樣大：Dropbox 的原檔四周留白較多。 */
  const LOGO: Record<CloudProvider, { src: string; size: number }> = {
    google: { src: googleDriveLogo, size: 20 },
    dropbox: { src: dropboxGlyph, size: 30 },
    onedrive: { src: microsoftLogo, size: 18 },
  };

  /** Dropbox 要貼授權碼時輸入的內容。 */
  let code = $state('');

  /** 中斷連結要按兩次。 */
  let confirmingDisconnect = $state(false);
  /** 重複的譜面：其餘都用同樣的選擇。 */
  let applyToAll = $state(false);

  const report = $derived(cloudSync.report);
  const connection = $derived(cloudSync.connection);
  const syncing = $derived(report.status === 'syncing');
  const connecting = $derived(cloudSync.phase === 'connecting');

  /** 下載或上傳中的進度（同步中才有）。 */
  const progress = $derived(syncing ? report.progress : null);
  const percent = $derived(progress && progress.total > 0 ? Math.round((progress.done / progress.total) * 100) : 0);

  const statusText = $derived.by(() => {
    if (cloudSync.authExpired) return '授權已失效';
    if (progress) return progress.phase === 'upload' ? '上傳中…' : '下載中…';
    if (report.status === 'syncing') return '同步中…';
    if (report.status === 'error') return '同步失敗，稍後自動重試';
    if (report.status === 'off') return '已停止';
    return report.queued > 0 ? '有修改等待上傳' : '已同步';
  });

  function formatTime(epoch: number | null): string {
    if (epoch === null) return '—';
    const date = new Date(epoch);
    const pad = (value: number) => String(value).padStart(2, '0');
    return `${date.getFullYear()}/${pad(date.getMonth() + 1)}/${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
  }

  const PREF_LABEL: Record<string, string> = {
    'pref.theme': '外觀',
    'pref.annotator': '標注者名稱',
    'pref.annotateAdvance': '標完自動跳下一顆',
    'pref.annotateFollow': '動態預填',
  };

  function heldTitle(object: SyncObject): string {
    if (object === SETTINGS_OBJECT) return '參數與顯示設定';
    if (object === PREFS_OBJECT) return '外觀與標注者';
    return object;
  }

  function heldDetail(object: SyncObject, fields: string[]): string {
    if (object === PREFS_OBJECT) return fields.map((field) => PREF_LABEL[field] ?? field).join('、') + '不一樣';
    return `有 ${fields.length} 項不一樣`;
  }

  function submitCode(event: SubmitEvent) {
    event.preventDefault();
    void cloudSync.submitCode(code);
    code = '';
  }

  async function disconnect() {
    if (!confirmingDisconnect) {
      confirmingDisconnect = true;
      return;
    }
    confirmingDisconnect = false;
    await cloudSync.disconnect();
  }

  /** 重複譜面的選項：side 是「這台的」或「另一台的」（兩筆都不是這台建的時，「這台的」指較早建立的那筆）。 */
  type Pick = { action: 'merge' | 'use'; side: 'here' | 'other' } | { action: 'both' };

  /** 這一對裡「這台的」是 keep 還是 drop（records 照 keep、drop 排）。 */
  function hereSide(question: DuplicateQuestion): 'keep' | 'drop' {
    return !question.records[0].here && question.records[1].here ? 'drop' : 'keep';
  }

  function choiceFor(question: DuplicateQuestion, pick: Pick): DuplicateChoice | 'both' {
    if (pick.action === 'both') return 'both';
    const here = hereSide(question);
    const side = pick.side === 'here' ? here : here === 'keep' ? 'drop' : 'keep';
    return pick.action === 'merge' ? { kind: 'merge', prefer: side } : { kind: 'use', side };
  }

  function resolve(question: DuplicateQuestion, pick: Pick) {
    const targets = applyToAll ? [...cloudSync.duplicates] : [question];
    for (const target of targets) cloudSync.resolveDuplicate(target.key, choiceFor(target, pick));
    if (cloudSync.duplicates.length === 0) applyToAll = false;
  }

  /** 兩邊都有人建時叫「這台／另一台」，都是別台建的叫「較早／較晚」。 */
  function sideNames(question: DuplicateQuestion): { here: string; other: string } {
    return question.records.some((record) => record.here)
      ? { here: '這台', other: '另一台' }
      : { here: '較早建立', other: '較晚建立' };
  }

  function sideRecord(question: DuplicateQuestion, side: 'here' | 'other') {
    const here = hereSide(question) === 'keep' ? 0 : 1;
    return question.records[side === 'here' ? here : 1 - here];
  }
</script>

<section class="block" aria-labelledby="settings-sync">
  <div class="block-head">
    <h3 id="settings-sync">雲端同步</h3>
    {#if cloudSync.phase === 'connected' && !cloudSync.authExpired}
      <button class="btn" onclick={() => cloudSync.syncNow()} disabled={syncing || report.status === 'off'}>
        <Icon name={syncing ? 'loader' : 'refresh-cw'} spin={syncing} />立即同步
      </button>
    {/if}
  </div>

  {#if cloudSync.phase === 'loading'}
    <div class="loading" role="status" aria-label="讀取雲端同步狀態">
      <span class="skeleton skeleton--line" style="width:40%"></span>
      <span class="skeleton skeleton--line" style="width:65%"></span>
    </div>
  {:else if cloudSync.phase === 'unavailable'}
    <p class="field-hint">
      這份建置沒有雲端同步。<span class="help">只有從 GitHub 下載的正式版能連結雲端；自行編譯的版本沒有雲端帳號的金鑰。</span>
    </p>
  {:else if cloudSync.phase === 'disconnected' || cloudSync.phase === 'connecting'}
    <p class="small">跨裝置同步譜面紀錄、標注和設定。資料只會在你的裝置和你自己的雲端之間傳送。</p>
    <div class="providers" role="group" aria-label="連結雲端">
      {#each cloudSync.providers as item (item)}
        {@const busy = connecting && cloudSync.connectingTo === item}
        <button
          class="btn provider"
          aria-label={`連結 ${PROVIDER_LABEL[item]}`}
          aria-busy={busy}
          disabled={connecting && !busy}
          onclick={() => void cloudSync.connect(item)}
        >
          <span class="provider-logo" aria-hidden="true">
            <img src={LOGO[item].src} alt="" width={LOGO[item].size} height={LOGO[item].size} draggable="false" />
          </span>
          <span class="provider-name">{PROVIDER_LABEL[item]}</span>
          {#if busy}<Icon name="loader" spin size={14} />{/if}
        </button>
      {/each}
    </div>
    <p class="small links">
      <button class="linkish" onclick={() => void openExternalUrl(GUIDE_URL)}>
        存取內容和限制<Icon name="external-link" size={12} />
      </button>
      <button class="linkish" onclick={() => void openExternalUrl(PRIVACY_URL)}>
        隱私權政策<Icon name="external-link" size={12} />
      </button>
    </p>
    {#if connecting && cloudSync.needsCode}
      <form class="paste" onsubmit={submitCode}>
        <label class="small" for="sync-code">
          在瀏覽器按「允許」後，Dropbox 會顯示一組授權碼，複製後貼在這裡。<span class="help"
            >App 平常用來接收登入結果的連接埠被其他程式佔用了，所以改用這個方式。</span
          >
        </label>
        <div class="paste-row">
          <input id="sync-code" class="input" bind:value={code} autocomplete="off" spellcheck="false" placeholder="授權碼" />
          <button class="btn btn--primary" type="submit" disabled={!code.trim()}>送出</button>
          <button class="btn" type="button" onclick={() => cloudSync.cancelConnect()}>取消</button>
        </div>
      </form>
    {:else if connecting && cloudSync.connectingTo}
      <div class="waiting">
        <p class="small" role="status">
          已在瀏覽器開啟 {ACCOUNT_LABEL[cloudSync.connectingTo]} 的登入頁，同意授權後會自動回到這裡。
        </p>
        <button class="btn" onclick={() => cloudSync.cancelConnect()}>取消</button>
      </div>
    {/if}
    {#if cloudSync.connectError}
      <p class="field-error" role="alert">沒有連結成功：{cloudSync.connectError}</p>
    {/if}
  {:else if connection}
    <dl class="kv info">
      <dt>雲端</dt>
      <dd>{PROVIDER_LABEL[connection.provider]}</dd>
      <dt>帳號</dt>
      <dd>
        {#if connection.name || connection.email}
          {connection.name ?? ''}{#if connection.name && connection.email}<span class="muted">（{connection.email}）</span>{:else}{connection.email ?? ''}{/if}
        {:else}
          <span class="muted">—</span>
        {/if}
      </dd>
      <dt>狀態</dt>
      <dd role="status">{statusText}</dd>
      <dt>上次同步</dt>
      <dd>{formatTime(report.lastSync)}</dd>
      <dt>等待上傳</dt>
      <dd>{report.queued} 項</dd>
    </dl>

    {#if progress}
      <div class="progress">
        <div
          class="bar-track"
          role="progressbar"
          aria-label={progress.phase === 'upload' ? '上傳進度' : '下載進度'}
          aria-valuemin={0}
          aria-valuemax={progress.total}
          aria-valuenow={progress.done}
          aria-valuetext={`${progress.done}／${progress.total}`}
        >
          <div class="bar-fill" style={`width:${percent}%`}></div>
        </div>
        <span class="xsmall mono progress-count">{progress.done}／{progress.total}</span>
      </div>
    {/if}

    {#if cloudSync.authExpired}
      <div class="alert alert--warn" role="alert">
        <div class="alert-title">{ACCOUNT_LABEL[connection.provider]} 的授權已失效</div>
        <p>
          重新連結之前，修改只存在這台裝置。可能是在 {ACCOUNT_LABEL[connection.provider]} 帳戶移除了存取權，或太久沒有使用。
        </p>
        <div class="actions">
          <button
            class="btn"
            onclick={() => void cloudSync.connect(connection.provider)}
            disabled={cloudSync.phase !== 'connected'}
          >
            <Icon name="cloud" />重新連結
          </button>
        </div>
      </div>
    {:else if report.status === 'error' && report.lastError}
      <p class="field-error" role="alert">
        {report.lastError}<span class="help">。修改都還在這台裝置，會自動重試。</span>
      </p>
    {/if}
    {#if cloudSync.connectError}
      <p class="field-error" role="alert">沒有連結成功：{cloudSync.connectError}</p>
    {/if}
    {#if report.newer}
      <div class="alert alert--warn" role="alert">
        <div class="alert-title">雲端上有新版 App 寫的資料</div>
        <p>請更新 App，那些資料才會同步過來；其他資料照常同步。</p>
      </div>
    {/if}

    <div class="row">
      <div class="row-text">
        <div class="row-title">中斷連結</div>
        <p class="field-hint">
          這台裝置停止同步並刪除授權，本機資料保留，其他裝置照常同步。
          <span class="help">
            要讓所有裝置都停止，到
            <button class="linkish" onclick={() => void openExternalUrl(CONNECTED_APPS_URL[connection.provider])}
              >{ACCOUNT_LABEL[connection.provider]} 帳戶的應用程式權限</button
            >
            移除 MaiMotionDemo。
          </span>
        </p>
        {#if confirmingDisconnect}
          <p class="field-error">再按一次「確定中斷」才會執行。</p>
        {/if}
      </div>
      <div class="row-actions">
        {#if confirmingDisconnect}
          <button class="btn" onclick={() => (confirmingDisconnect = false)}>取消</button>
        {/if}
        <button class="btn" class:btn--danger={confirmingDisconnect} onclick={() => void disconnect()}>
          {confirmingDisconnect ? '確定中斷' : '中斷連結'}
        </button>
      </div>
    </div>
  {/if}
</section>

{#if cloudSync.phase === 'connected' && report.held.length > 0}
  <section class="block" aria-labelledby="settings-sync-held">
    <div class="block-head">
      <h3 id="settings-sync-held">這台和雲端的設定不一樣</h3>
    </div>
    <p class="field-hint help">第一次同步時兩邊都改過，要留哪一邊？沒選之前，這些設定先不同步。</p>
    {#each report.held as item (item.object)}
      <div class="row">
        <div class="row-text">
          <div class="row-title">{heldTitle(item.object)}</div>
          <p class="field-hint">{heldDetail(item.object, item.fields)}</p>
        </div>
        <div class="row-actions">
          <button class="btn" onclick={() => void cloudSync.chooseFirstSync(item.object, 'cloud')}>使用雲端資料</button>
          <button class="btn" onclick={() => void cloudSync.chooseFirstSync(item.object, 'local')}>使用本裝置資料</button>
        </div>
      </div>
    {/each}
  </section>
{/if}

{#if cloudSync.phase === 'connected' && cloudSync.duplicates.length > 0}
  <section class="block" aria-labelledby="settings-sync-duplicates">
    <div class="block-head">
      <h3 id="settings-sync-duplicates">重複的譜面 <span class="muted mono">{cloudSync.duplicates.length}</span></h3>
    </div>
    <p class="field-hint help">
      兩台裝置各自加入了同一份譜面，而且兩邊都標過。合併會把兩邊的標注放在一起，同一顆 Note 標得不一樣時用你選的那邊。
    </p>
    {#if cloudSync.duplicates.length > 1}
      <label class="check">
        <input type="checkbox" bind:checked={applyToAll} />
        <span>其餘都用同樣的選擇</span>
      </label>
    {/if}
    {#each cloudSync.duplicates as question (question.key)}
      {@const names = sideNames(question)}
      {@const here = sideRecord(question, 'here')}
      {@const other = sideRecord(question, 'other')}
      <div class="dup">
        <div class="row-title dup-title" title={here.title}>{here.title}</div>
        <dl class="kv dup-sides">
          <dt>{names.here}</dt>
          <dd>標了 {here.notes} 顆・時間軸標籤 {here.markers} 個</dd>
          <dt>{names.other}</dt>
          <dd>標了 {other.notes} 顆・時間軸標籤 {other.markers} 個</dd>
        </dl>
        <p class="field-hint">
          {#if question.reason === 'different-source'}
            兩邊的譜面原文不一樣，只能留其中一邊的標注。
          {:else}
            有 {question.conflicts} 顆標得不一樣。
          {/if}
        </p>
        <div class="dup-actions">
          {#if question.reason === 'both-annotated'}
            <button class="btn" onclick={() => resolve(question, { action: 'merge', side: 'here' })}>合併，以{names.here}為準</button>
            <button class="btn" onclick={() => resolve(question, { action: 'merge', side: 'other' })}>合併，以{names.other}為準</button>
          {/if}
          <button class="btn" onclick={() => resolve(question, { action: 'use', side: 'here' })}>只留{names.here}的</button>
          <button class="btn" onclick={() => resolve(question, { action: 'use', side: 'other' })}>只留{names.other}的</button>
          <button class="btn" onclick={() => resolve(question, { action: 'both' })}>兩筆都留</button>
        </div>
      </div>
    {/each}
  </section>
{/if}

<style>
  /* 和設定頁其他區塊一樣：區塊之間只用分隔線，不再加一層外框。 */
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

  .block-head h3 {
    display: flex;
    align-items: baseline;
    gap: var(--space-2);
  }

  .loading {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  /* 三家雲端各一顆：一樣大、一樣的中性底，顏色只來自標誌原檔（各家品牌規範不允許品牌色底）。 */
  .providers {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(160px, 1fr));
    gap: var(--space-2);
    max-width: 560px;
  }

  .provider {
    justify-content: flex-start;
    gap: var(--space-2);
    min-height: 40px;
    padding-inline: var(--space-3) var(--space-4);
    font-weight: 600;
  }

  /* 標誌放在固定大小的框裡置中，三顆按鈕的文字才會對齊。 */
  .provider-logo {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex: none;
    width: 30px;
    height: 30px;
  }

  .provider-logo img {
    display: block;
    object-fit: contain;
  }

  .provider-name {
    flex: 1 1 auto;
    min-width: 0;
    text-align: left;
  }

  .links {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1) var(--space-4);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }

  .waiting {
    display: flex;
    align-items: center;
    gap: var(--space-3);
  }

  .paste {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  .paste-row {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }

  .paste-row .input {
    flex: 1 1 auto;
    min-width: 0;
  }

  .waiting p {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    flex: 1 1 auto;
    min-width: 0;
  }

  .info dd {
    min-width: 0;
    overflow-wrap: anywhere;
  }

  /* 進度條＋數字：數字固定寬度，進度條長度不跟著跳。 */
  .progress {
    display: flex;
    align-items: center;
    gap: var(--space-3);
  }

  .progress .bar-track {
    flex: 1 1 auto;
  }

  .progress-count {
    flex: none;
    min-width: 72px;
    text-align: right;
  }

  /* 一個項目一列：左邊說明、右邊按鈕，列與列之間一條分隔線（同設定頁的 .data-row）。 */
  .row {
    display: flex;
    align-items: flex-start;
    gap: var(--space-4);
  }

  .row + .row,
  .kv + .row,
  .progress + .row,
  .alert + .row,
  .field-error + .row {
    padding-top: var(--space-3);
    border-top: 1px solid var(--c-border);
  }

  .row-text {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    flex: 1 1 auto;
    min-width: 0;
  }

  .row-title {
    font-weight: 600;
  }

  .row-actions {
    display: flex;
    gap: var(--space-2);
    flex: none;
  }

  .alert .actions {
    margin-top: var(--space-2);
  }

  .dup {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding-top: var(--space-3);
    border-top: 1px solid var(--c-border);
  }

  .dup-title {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .dup-sides dd {
    font-family: inherit;
  }

  .dup-actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }

  @media (max-width: 559px) {
    .row,
    .waiting,
    .paste-row {
      flex-direction: column;
      align-items: stretch;
      gap: var(--space-2);
    }
  }
</style>
