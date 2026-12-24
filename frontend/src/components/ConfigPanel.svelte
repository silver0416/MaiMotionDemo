<script lang="ts">
  import Icon from './Icon.svelte';
  import NumberField from './NumberField.svelte';
  import {
    ADVANCED_FIELDS,
    CONFIG_RANGE,
    DEFAULT_BASE,
    FIELD_LABEL,
    MAIN_MODELS,
    MORE_BASES,
    MORE_MODELS,
    TEMOTO_COLOR_NAME,
    TEMOTO_MODELS,
    type TemotoModel,
  } from '../lib/contract';
  import { PALM_APPROX_HINT } from '../lib/palm';
  import { session } from '../state/session.svelte';
  import type { ConfigDraft, V3PreferenceControls } from '../lib/types';

  const issues = $derived(session.configIssues);

  function errorOf(field: string): string | null {
    return issues.find((issue) => issue.field === field)?.message ?? null;
  }

  function set<K extends keyof ConfigDraft>(key: K, value: ConfigDraft[K]) {
    session.config = { ...session.config, [key]: value };
  }

  /** 四個行為控制存在草稿的 v3 底下（沿用既有保存資料的位置）。 */
  function setV3<K extends keyof V3PreferenceControls>(key: K, value: V3PreferenceControls[K]) {
    session.config = { ...session.config, v3: { ...session.config.v3, [key]: value } };
  }

  const config = $derived(session.config);
  const R = CONFIG_RANGE;

  /** 選了 Temoto 時打法偏好由模型決定，四個滑桿收起；規則開關與手掌設定照常可調。 */
  const usingTemoto = $derived(config.mlModel !== null);
  const selectedTemoto = $derived(TEMOTO_MODELS.find((model) => model.id === config.mlModel) ?? null);
  /** AI 卡半寬、兩兩並排；同一清單裡換系列時從新的一排開始（2026-11-07 使用者指定）。 */
  const startsRow = (list: readonly TemotoModel[], index: number) =>
    index > 0 && list[index - 1].label !== list[index].label;

  // 2026-12-24 起主區只有萌黄；全部基座（V4.3、V4.1、V4、V3.2、V3.1、原始 V3）、全部 TemotoAI-2 與全部 TemotoAI-1
  // 收在「顯示更多模型」裡；目前選的是其中之一時自動展開，選中的卡不會藏起來。
  let moreOpen = $state(false);
  const moreLabel = $derived(
    MORE_MODELS.some((model) => model.id === config.mlModel)
      ? (selectedTemoto?.label ?? null)
      : config.mlModel === null
        ? (MORE_BASES.find((item) => item.id === config.v3Variant)?.label ?? null)
        : null,
  );
  $effect(() => {
    if (moreLabel) moreOpen = true;
  });

  // 進階區預設收起；裡面有欄位超出範圍時自動展開，避免錯誤藏在看不到的地方。
  let advancedOpen = $state(false);
  const advancedIssue = $derived(issues.some((issue) => ADVANCED_FIELDS.has(issue.field)));
  $effect(() => {
    if (advancedIssue) advancedOpen = true;
  });

  // 關閉手掌覆蓋就是半徑 0。記住上一次的半徑，重新打開時不必再輸入一次。
  let lastPalmRadius = $state(DEFAULT_BASE.palmRadius);
  const palmEnabled = $derived(config.palmRadius > 0);

  function setPalmEnabled(enabled: boolean) {
    if (!enabled) {
      if (config.palmRadius > 0) lastPalmRadius = config.palmRadius;
      set('palmRadius', 0);
      return;
    }
    set('palmRadius', lastPalmRadius > 0 ? lastPalmRadius : DEFAULT_BASE.palmRadius);
  }
</script>

{#snippet temotoCard(model: TemotoModel, newRow = false, solo = false)}
  <button
    class={`model-card model-card--${model.color}`}
    class:model-card--row={newRow}
    class:model-card--solo={solo}
    role="radio"
    aria-checked={config.mlModel === model.id}
    aria-label={`${model.label}（${TEMOTO_COLOR_NAME[model.color]}）`}
    onclick={() => session.setMlModel(model.id)}
  >
    <span class="model-card-name">{model.label}</span>
  </button>
{/snippet}

<div class="stack">
  <section class="section">
    <div class="section-title" id="scoring-title">
      <span>評分方式</span>
      {#if session.stale}
        <span class="badge badge--quiet">需重新生成</span>
      {/if}
    </div>
    <div class="models" role="radiogroup" aria-labelledby="scoring-title">
      {#each MAIN_MODELS as model, index (model.id)}
        {@render temotoCard(model, startsRow(MAIN_MODELS, index), MAIN_MODELS.length === 1)}
      {/each}
    </div>
    <div class="more-row">
      <button
        class="btn btn--ghost more-toggle"
        class:is-open={moreOpen}
        aria-expanded={moreOpen}
        aria-controls="more-models"
        onclick={() => (moreOpen = !moreOpen)}
      >
        {moreOpen ? '收起更多模型' : '顯示更多模型'}
        {#if !moreOpen && moreLabel}
          <span class="more-current">（已選 {moreLabel}）</span>
        {/if}
        <span class="chevron"><Icon name="chevron-down" size={14} /></span>
      </button>
    </div>
    {#if moreOpen}
      <div id="more-models" class="more-models">
        <div class="models" role="radiogroup" aria-label="更多模型">
          {#each MORE_BASES as base (base.id)}
            <button
              class="model-card model-card--v3"
              role="radio"
              aria-checked={config.mlModel === null && config.v3Variant === base.id}
              onclick={() => session.setV3Variant(base.id)}
            >
              <span class="model-card-name">{base.label}</span>
            </button>
          {/each}
          {#each MORE_MODELS as model, index (model.id)}
            {@render temotoCard(model, startsRow(MORE_MODELS, index))}
          {/each}
        </div>
        <p class="field-hint help">
          只用規則的基座（V4.3、V4.1、V4、V3.2、V3.1、V3）、TemotoAI-2 與 TemotoAI-1，留著方便對照。V3.1、V3.2 只換了打法權重；V4 再多考慮四件事：很快連續的相鄰 Notes 用同一隻手帶過、雙押時兩手不交叉、同時好幾個 Touch 散得太開時兩手分著拍、快速三顆一組頭尾同一鍵（例如 6、5、6）時兩手交互；V4.1 再多考慮兩件事：兩手都空著時各打靠自己那一側的 Notes、和長押同時按下的幾顆兩手不交叉，散得太開時也不一隻手硬包；V4.3 再多考慮三件事：好幾串快速刷鍵接在一起時每串交給一隻手、下一串換手，第一串由大部分 Notes 所在那一側的手開始；同一個鍵連按兩顆用同一隻手，接著換到別的鍵時換手；很快的同一鍵連打兩手輪流。
        </p>
      </div>
    {/if}
    <p class="field-hint help" style="margin-top: var(--space-2)">
      TemotoAI 要先跑一次基座（TemotoAI-3 和藍綠色的 TemotoAI-2 是 V4.3，黃、橘兩張 TemotoAI-2 是 V4.1）再照模型修正重算，分析時間是基座的數倍。TemotoAI-3 還會把整首譜攤開來再看一遍，前後一起決定每一步用哪隻手，所以最慢。結果仍由核心確認可行，不代表官方判定。
    </p>
  </section>

  <section class="section">
    <div class="section-title">
      <span>{usingTemoto ? '規則' : '打法偏好'}</span>
    </div>
    <div class="stack">
      {#if usingTemoto}
        <p class="field-hint help">打法由 {selectedTemoto?.label ?? 'TemotoAI'} 決定，四個打法偏好滑桿不使用；下面的規則開關照常有效。</p>
      {:else}
      <NumberField
        label="左右分工傾向"
        hint="越高越偏好左手留在左側、右手留在右側。仍允許在較自然時由另一隻手跨區幫忙。"
        value={config.v3.homePreference}
        min={R.homePreference.min}
        max={R.homePreference.max}
        step={1}
        error={errorOf('homePreference')}
        onValue={(value) => setV3('homePreference', value)}
      />
      <NumberField
        label="快速移動容忍"
        hint="超過這個速度才增加高速負擔，並依移動距離累計，越短促越吃力；優先於左右分工。預設 5.2 依真人標注擬合。低於此速度仍計移動距離。"
        value={config.v3.travelComfort}
        min={R.travelComfort.min}
        max={R.travelComfort.max}
        sliderMin={1}
        sliderMax={12}
        step={0.5}
        unit="半徑/秒"
        error={errorOf('travelComfort')}
        onValue={(value) => setV3('travelComfort', value)}
      />
      <NumberField
        label="同點連打容忍"
        hint="越高越能接受同一隻手高速重複敲同一位置。一兩顆一般不會因此被強制換手。"
        value={config.v3.jackTolerance}
        min={R.jackTolerance.min}
        max={R.jackTolerance.max}
        step={1}
        error={errorOf('jackTolerance')}
        onValue={(value) => setV3('jackTolerance', value)}
      />
      <NumberField
        label="Slide 換手意願"
        hint="越高越願意在 Slide 中途交給另一隻手；最高也不會鼓勵反覆換手。"
        value={config.v3.handoverWillingness}
        min={R.handoverWillingness.min}
        max={R.handoverWillingness.max}
        step={1}
        error={errorOf('handoverWillingness')}
        onValue={(value) => setV3('handoverWillingness', value)}
      />
      {/if}
      <label class="check">
        <input
          type="checkbox"
          checked={config.allowHandover}
          onchange={(event) => set('allowHandover', event.currentTarget.checked)}
        />
        <span>
          允許 Slide 中途換手
          <span class="field-hint help">關掉後一條 Slide 只能由同一隻手完成。</span>
        </span>
      </label>
      <label class="check">
        <input
          type="checkbox"
          checked={config.slideShortcut}
          onchange={(event) => set('slideShortcut', event.currentTarget.checked)}
        />
        <span>
          Slide 依判定區抄近
          <span class="field-hint help">
            打開後手只照判定區走捷徑：可跳過判定區、進最後判定區就離手。預設關閉，手沿星星畫到終點，偷懶只靠手掌同時蓋住多條 Slide 或 Tap。
          </span>
        </span>
      </label>
      <label class="check">
        <input
          type="checkbox"
          checked={config.holdEarlyRelease}
          onchange={(event) => set('holdEarlyRelease', event.currentTarget.checked)}
        />
        <span>
          Hold 可以提早放手
          <span class="field-hint help">
            打開後 Hold 結尾 12 幀不必按住、很短的 Hold 只看頭判，手可以先放開去接別的 Notes。預設關閉，Hold 一律按到結尾。
          </span>
        </span>
      </label>
      <label class="check">
        <input
          type="checkbox"
          checked={config.stairFlow}
          onchange={(event) => set('stairFlow', event.currentTarget.checked)}
        />
        <span>
          快速刷鍵一隻手刷完
          <span class="field-hint help">
            打開後，又快又平均的一串相鄰鍵（例如繞一整圈）由起步那一側的手一路刷完，跨進另一半也不換手。預設打開；關掉時多半照左右半邊分給兩隻手。
          </span>
        </span>
      </label>
    </div>
    <p class="field-hint help" style="margin-top: var(--space-3)">
      數值可輸入小數。折返與單手集中負荷使用固定的內部係數，不開放調整；
      偏好與預設值是本 Demo 的起點，尚未經玩家校準，不代表官方判定或人體能力。
    </p>
  </section>

  <section class="section">
    <details class="advanced" bind:open={advancedOpen}>
      <summary>
        <span class="chevron"><Icon name="chevron-right" size={14} /></span>
        進階設定
        <span class="muted xsmall help">搜尋、時間與手掌覆蓋</span>
        {#if advancedIssue}<span class="badge badge--danger">有欄位超出範圍</span>{/if}
      </summary>

      <div class="advanced-body">
        <div class="stack">
          <div class="group-title">搜尋</div>
          <NumberField
            label="搜尋寬度"
            hint="每個時間點保留多少種可能；越大越仔細也越慢（1–256）。"
            value={config.beamWidth}
            min={R.beamWidth.min}
            max={R.beamWidth.max}
            step={1}
            error={errorOf('beamWidth')}
            onValue={(value) => set('beamWidth', Math.round(value))}
          />
          <NumberField
            label="保留候選方案數"
            hint="最後要比較幾種打法（1–5，且不大於搜尋寬度）。"
            value={config.topK}
            min={R.topK.min}
            max={R.topK.max}
            step={1}
            error={errorOf('topK')}
            onValue={(value) => set('topK', Math.round(value))}
          />
          <NumberField
            label="起始秒數"
            hint="譜面開始前的空白秒數（0–120）。"
            value={session.firstSeconds}
            min={R.firstSeconds.min}
            max={R.firstSeconds.max}
            step={0.1}
            unit="秒"
            error={errorOf('firstSeconds')}
            onValue={(value) => (session.firstSeconds = value)}
          />
        </div>

        <div class="stack">
          <div class="group-title">時間與動作模型</div>
          <NumberField
            label="搜尋取樣間隔"
            hint="Slide 上多久考慮一次換手（0.02–0.2 秒）。"
            value={config.checkpointSeconds}
            min={R.checkpointSeconds.min}
            max={R.checkpointSeconds.max}
            step={0.005}
            unit="秒"
            error={errorOf('checkpointSeconds')}
            onValue={(value) => set('checkpointSeconds', value)}
          />
          <NumberField
            label="敲擊接觸時間"
            hint="Tap 觸碰後停留多久才放開（0.001–1 秒）。要滑向下一個相鄰目標時，最短只需停留一個判定幀（1/60 秒）。"
            value={config.contactSeconds}
            min={R.contactSeconds.min}
            max={R.contactSeconds.max}
            sliderMin={0.005}
            sliderMax={0.2}
            step={0.005}
            unit="秒"
            error={errorOf('contactSeconds')}
            onValue={(value) => set('contactSeconds', value)}
          />
          <NumberField
            label="換手重疊時間"
            hint="交接時兩手同時在軌道上的長度，不可超過搜尋取樣間隔。"
            value={config.handoverSeconds}
            min={R.handoverSeconds.min}
            max={R.handoverSeconds.max}
            sliderMin={0.005}
            step={0.005}
            unit="秒"
            error={errorOf('handoverSeconds')}
            onValue={(value) => set('handoverSeconds', value)}
          />
          <NumberField
            label="相鄰連擊滑移距離"
            hint="連續兩次接觸近到這個距離內、且間隔短於下方的連打判定間隔時，手才可能不抬起、貼著面板滑過去（相鄰鍵約 0.77，隔兩鍵 1.41）。實際只有刷鍵和來不及抬手時才滑，敲擊途中換到隔壁鍵照樣抬手。0 表示關閉。"
            value={config.glideDistance}
            min={R.glideDistance.min}
            max={R.glideDistance.max}
            step={0.05}
            error={errorOf('glideDistance')}
            onValue={(value) => set('glideDistance', value)}
          />
          <NumberField
            label="Slide 最晚接上時間"
            hint="手最晚可以比星星晚多久才接上軌道；接上後仍要在原定終點前走完（0–2 秒）。"
            value={config.slidePickupSeconds}
            min={R.slidePickupSeconds.min}
            max={R.slidePickupSeconds.max}
            sliderMax={1}
            step={0.01}
            unit="秒"
            error={errorOf('slidePickupSeconds')}
            onValue={(value) => set('slidePickupSeconds', value)}
          />
          <NumberField
            label="兩次換手最短間隔"
            hint="避免左右手來回抖動；不可短於換手重疊時間（最多 10 秒）。"
            value={config.handoverCooldown}
            min={R.handoverCooldown.min}
            max={R.handoverCooldown.max}
            sliderMin={0.02}
            sliderMax={2}
            step={0.02}
            unit="秒"
            error={errorOf('handoverCooldown')}
            onValue={(value) => set('handoverCooldown', value)}
          />
          <NumberField
            label="開始前預備時間"
            hint="雙手在第一顆 Note 前多久就定位（0.01–10 秒）。"
            value={config.preparationSeconds}
            min={R.preparationSeconds.min}
            max={R.preparationSeconds.max}
            sliderMin={0.1}
            step={0.1}
            unit="秒"
            error={errorOf('preparationSeconds')}
            onValue={(value) => set('preparationSeconds', value)}
          />
          <NumberField
            label="同手連打判定間隔"
            hint="同一隻手相鄰敲擊短於這個時間就算連打負擔；也是滑移的門檻，長於這個時間就有餘裕抬手（0.001–10 秒）。"
            value={config.repetitionSeconds}
            min={R.repetitionSeconds.min}
            max={R.repetitionSeconds.max}
            sliderMin={0.02}
            sliderMax={1}
            step={0.01}
            unit="秒"
            error={errorOf('repetitionSeconds')}
            onValue={(value) => set('repetitionSeconds', value)}
          />
        </div>

        <div class="stack">
          <div class="group-title">
            手掌覆蓋 Touch
            <span class="muted xsmall">{palmEnabled ? '啟用中' : '已關閉'}</span>
          </div>
          <label class="check">
            <input
              type="checkbox"
              checked={palmEnabled}
              onchange={(event) => setPalmEnabled(event.currentTarget.checked)}
            />
            <span>
              允許一隻手掌同時覆蓋多個 Touch
              <span class="field-hint help">
                關閉等同把半徑設為 0：每個 Touch 都要各自接觸，同時多顆可能因此變成無方案。
              </span>
            </span>
          </label>
          <NumberField
            label="手掌半徑"
            hint="盤面半徑為 1 的圓形近似範圍（0–1）；直接填 0 也等於關閉。"
            value={config.palmRadius}
            min={R.palmRadius.min}
            max={R.palmRadius.max}
            step={0.05}
            error={errorOf('palmRadius')}
            onValue={(value) => set('palmRadius', value)}
          />
          <NumberField
            label="備用手掌半徑"
            hint="平常以上面的手掌半徑為主；整首都找不到方案時，才改用這個較大的半徑重試，結果會註明。不大於手掌半徑或關閉手掌覆蓋時不使用。"
            value={config.palmFallbackRadius}
            min={R.palmFallbackRadius.min}
            max={R.palmFallbackRadius.max}
            step={0.05}
            error={errorOf('palmFallbackRadius')}
            onValue={(value) => set('palmFallbackRadius', value)}
          />
          <p class="field-hint help">{PALM_APPROX_HINT}</p>
          <p class="field-hint help">
            只有同一判定時間的 Touch／Touch Hold 會被併成一掌，Tap 與 Slide 不會；
            覆蓋期間該手不能接別處。實際是否成立由核心判定，改動後要重新生成。
          </p>
        </div>
      </div>
    </details>
  </section>

  <section class="section">
    {#if issues.length > 0}
      <div class="alert alert--error" style="margin-bottom: var(--space-3)">
        <div class="alert-title">參數超出核心允許範圍</div>
        <ul class="small">
          {#each issues as issue, index (index)}
            <li>{FIELD_LABEL[issue.field] ?? issue.field}：{issue.message}</li>
          {/each}
        </ul>
      </div>
    {/if}
    <div class="row row-wrap">
      <button
        class="btn btn--primary"
        onclick={() => session.analyze()}
        disabled={!session.desktop || issues.length > 0}
      >
        <Icon name="refresh-cw" />套用並重新生成
      </button>
      <button class="btn" onclick={() => session.resetConfig()}><Icon name="rotate-ccw" />還原預設</button>
    </div>
    {#if !session.desktop}
      <p class="field-hint" style="margin-top: var(--space-2)">瀏覽器預覽不能重跑搜尋。</p>
    {/if}
  </section>
</div>

<style>
  /* 評分方式：2026-11-24 起主區只有一張 TemotoAI（2026-12-24 起是萌黄），佔一整列（--solo）——好幾張並排時才需要半寬，
     只剩一張還半寬會像右邊缺了一張。扇形維持和半寬卡同樣大小（見下方），不隨卡片放寬而變大。
     分隔列「顯示更多模型」下面：基座 V4.3、V4.1、V4、V3.2、V3.1、V3 由新到舊各佔一整列；
     AI 卡半寬、兩兩並排，換系列時從新的一排開始（使用者指定）：TemotoAI-2 浅葱與鉛丹一排、山吹自己一排，
     七張 TemotoAI-1 由新到舊兩兩並排（紺瑠璃與菖蒲しょうぶ、瑠璃紺與菖蒲あやめ、瑠璃與茜各一排，常磐第四排同尺寸）。 */
  .models {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: var(--space-2);
  }

  .models .model-card--v3,
  .models .model-card--solo {
    grid-column: 1 / -1;
  }

  /* 全寬卡的寬度約是半寬卡的兩倍，扇形半徑從 31cqi 減半，看起來和兩兩並排時一樣大。 */
  .models .model-card--solo::before {
    right: -15.5cqi;
    bottom: -15.5cqi;
    width: 31cqi;
    height: 31cqi;
  }

  .models .model-card--row {
    grid-column-start: 1;
  }

  /* 分隔列：兩側細線，中間是無填滿的膠囊按鈕。 */
  .more-row {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    margin-top: var(--space-2);
  }

  .more-row::before,
  .more-row::after {
    content: '';
    flex: 1;
    min-width: var(--space-3);
    height: 1px;
    background: var(--c-border);
  }

  .more-toggle {
    flex: none;
    gap: var(--space-1);
    min-height: 28px;
    padding: 0 12px;
    font-size: var(--fs-xs);
  }

  .more-current {
    color: var(--c-text);
  }

  .more-toggle .chevron {
    transition: transform 160ms var(--ease-out);
  }

  .more-toggle.is-open .chevron {
    transform: rotate(180deg);
  }

  .more-models {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    margin-top: var(--space-2);
    animation: more-in 180ms var(--ease-out);
  }

  @keyframes more-in {
    from {
      opacity: 0;
      transform: translateY(-4px);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .more-models {
      animation: none;
    }

    .more-toggle .chevron {
      transition: none;
    }
  }

  .advanced > summary {
    list-style: none;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
    font-weight: 600;
    color: var(--c-text);
  }

  .advanced > summary::-webkit-details-marker {
    display: none;
  }

  .chevron {
    display: inline-flex;
    transition: transform 120ms ease;
  }

  .advanced[open] .chevron {
    transform: rotate(90deg);
  }

  .advanced[open] > summary {
    margin-bottom: var(--space-4);
  }

  .advanced-body {
    display: flex;
    flex-direction: column;
    gap: var(--space-5);
  }

  .group-title {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: var(--space-2);
    font-size: var(--fs-sm);
    font-weight: 600;
    letter-spacing: 0.04em;
    color: var(--c-text-dim);
  }
</style>
