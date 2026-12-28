import {
  CANCELLED,
  analyzeChart,
  appVersion,
  cancelAnalysis,
  isDesktop,
  nextRequestId,
  openResult,
  readChart,
} from '../lib/api';
import { STORE_ANALYSES, dbGet, dbPut, hashText, stableJson } from '../lib/db';
import {
  DEFAULT_DRAFT,
  STATUS_HINT,
  STATUS_LABEL,
  cloneDraft,
  configEquals,
  projectConfig,
  responseMismatch,
  isV3Config,
  validateConfig,
  withScoring,
  type ScoringChoice,
} from '../lib/contract';
import { buildTrack, type Track } from '../lib/motion';
import { palmByNote } from '../lib/palm';
import { skippedSpots } from '../lib/skipped';
import { isFireworkTouch, isTouchNote, sensorKey } from '../lib/touch';
import type {
  AnalyzeRequest,
  AnalyzeStatus,
  AnalyzeResponse,
  Assignment,
  Chart,
  ConfigDraft,
  Handover,
  MlModelId,
  Note,
  PalmPlacement,
  SlidePath,
  Solution,
  SolverConfig,
  TouchSensor,
  BaseChoice,
} from '../lib/types';
import { playback } from './playback.svelte';
import { resultPacks, type ResultPack } from './resultPacks.svelte';
import { toasts } from './toasts.svelte';

export type Phase = 'empty' | 'analyzing' | 'ready';

/** 分析狀態通知共用同一個 id，新的狀態直接取代舊的。 */
export const ANALYSIS_TOAST = 'analysis';

export interface ResultBundle {
  response: AnalyzeResponse;
  /** 產生這份結果的原文；紀錄清單另外保存原文，重新生成不會覆寫紀錄。 */
  source: string;
  /** 實際送出的版本化設定（已投影），用來判斷結果是否過期。 */
  config: SolverConfig;
  firstSeconds: number;
  receivedAt: number;
  /** 從資料庫載入的既有分析或匯入的手順檔，沒有重新求解。 */
  fromCache?: boolean;
  /** 只讀了譜、沒有求解（標記指示檔的曲目）：沒有任何方案，和參數無關。 */
  chartOnly?: boolean;
}

/** 呼叫核心失敗（IPC 錯誤、版本不符等）時保留的請求，供複製除錯資訊。 */
export interface AnalyzeFailure {
  request: AnalyzeRequest;
  message: string;
  at: number;
}

interface CachedAnalysis {
  key: string;
  sourceHash: string;
  createdAt: number;
  response: AnalyzeResponse;
  config: SolverConfig;
  firstSeconds: number;
}

/**
 * Rust 求解規則的修訂號。改了演算法但 App 版本號沒變時，舊快取（包含 no_solution）
 * 仍會被採用；每次求解行為改變就遞增這個值，讓舊結果自然失效。
 * judgment-1：依判定規則加入滑移最短一幀、Hold 結尾提早放手、Touch 晚接與順帶碰觸。
 * judgment-2：Touch Group 過半判定、Slide 進入最後判定區後可離手；s/z 方向與 pp/qq 形狀修正。
 * judgment-3：Touch 感應區代表點依盤面配置圖重新量測（A 0.80、B 0.465、D 0.87、E 0.645），順帶碰觸距離 0.2 → 0.28。
 * slide-wifi-4：WiFi 三線同時滑行由兩手 2+1 分擔；一般 Slide 除非別的音符需要，否則維持原手。
 * slide-judge-queue-6：V3 依 Slide 判定佇列抄近並在尾判正解時刻完成；同時 Slide／WiFi 可一手張開覆蓋；
 *   追 Slide 的手可用 A 區順手點 Tap；Beam 合併未來等價的狀態。
 * note-key-7：音符輸出穩定鍵 key（真人標註對應用）；舊快取沒有這個欄位。
 * hold-full-8：Hold 預設按到結尾，提早放手改為 holdEarlyRelease 選項。
 * wifi-pair-9：V3 WiFi 預設雙手 2+1，單手張開只在 2+1 做不到或另一手在滑行期間要接別的音符時使用。
 * partial-solve-10：重疊的滑星可一手畫、滑星路徑上的 Touch 由滑行的手碰掉；一手同按相鄰兩鍵、
 *   同路線兩條 Slide 一筆畫完合法；模型本身走不下去的地方先略過、其餘照常求解（部分解）。
 * touch-slap-11：整組都是 Touch 時改列舉兩手的動作（8 顆以上直接用、較少時逐顆展開走不下去才用），
 *   一次很多顆的 Touch 不再算到上限；搜尋達到上限時標出卡住的時間與音符。照標註或 TemotoAI 的修正求解時，
 *   Touch Group 連帶判定的那幾顆照指定的手記錄（AI 模型的結果也會跟著變）。
 * nearby-relax-12：走不下去的地方才讓附近的 Slide 提早離手、附近的 Hold 提早放手，不再整首都跟著放寬。
 * glide-lift-13：滑移只留給刷鍵與來不及抬手的時候，一串敲擊中間換到隔壁鍵改成抬手；左右手分配不變。
 * glide-lift-14：同方向連按每步 0.12 秒以上時，要比前後的音（兩隻手都算）明顯快才滑，否則抬手；左右手分配不變。
 * hold-slide-15：Hold 放開後接同方向的刷鍵、或來不及抬手時，直接滑到隔壁鍵，不再先抬手；左右手分配不變。
 * stuck-rescue-16：走不下去時先退回前一小段、放寬接法重走，原本略過或算到上限的譜面多半整首走得通；
 *   重複寫的 WiFi 與一次出發的一整把 Slide 只畫一次，沒寫長度的 Touch Hold 照 Touch 處理。
 * time-limit-17：一輪最多算 60 秒（原本 20 秒）；之前算到上限而沒有結果的譜要重算，其餘結果不變。
 * meeting-swap-18：兩條滑星碰頭時，不換手就會一路交叉的改成兩手互換；開始滑的手與其他音符幾乎不變。
 */
export const SOLVER_REVISION = 'meeting-swap-18';

/**
 * 個別評分方式的修訂號，只併入該版的快取鍵，不影響其他版本已存在的快取。
 * V3 係數仍在校準；核心調整 V3 排序但 App 版本號沒變時遞增這裡。
 * v3-1：human-motion-v3 首次接入（schemaVersion 4）。
 * v3-2：Hold 結束的同一瞬間可提早放開去接 Slide；長 Slide 可放開後再由任一手接回；
 *   同一鍵重打不洗掉回頭方向（間隔從到達算起）；連打負荷權重 3 → 4。
 * v3-3：Slide 預設沿星星路徑畫到終點，不抄近、不為少畫一段提早離手（抄近改為 slideShortcut 選項）；
 *   同時的 Slide／WiFi 由手掌沿星星覆蓋；追 Slide 的手掌範圍內的 Tap 可順手點到。
 * v3-4：權重依真人標註擬合（接觸交叉加重、單手負荷歸零、星星起點與滑行換手加成本），
 *   快速移動容忍預設 6.5 → 5.2。
 * v3-5：階梯（連續相鄰鍵）與 Touch 一筆畫中途換手加成本，權重重新擬合。
 * v3-6：分組認知——依節奏切成樂句，手法偏離由標註學出的樣板時加成本。
 * v3-7：自動分組預設開啟（groupAuto 0.5）——同鍵反覆、階梯、兩顆交替、一側一手的組內手型不合時加成本；
 *   快速同鍵連打嚴格交替並接續前一手。
 * v3-8：TemotoAI-1 常磐只採用模型把握 0.6 以上的修改（茜維持 0.5）。
 * v3-9：新增基座 V4.3（V4.1 再加三條節奏規則）並成為預設；TemotoAI-2 浅葱換成照 V4.3 的手重訓、配 V4.3 的版本（模型 id 不變，所以用修訂號讓舊結果失效）。
 * v3-10：浅葱換成新訓練的版本（2026-11-24；模型 id 不變，所以用修訂號讓舊結果失效）。
 * v3-11：萌黄的結果附上每一步換手的依據（handOutlook，標注的「動態預填」用）；舊快取沒有這個欄位。
 */
export const SCORING_REVISION = 'v3-11';

/** 兩個修訂號合起來，結尾都要是數字；手順檔的 revision 也是這個，比較小的是舊版算的，不再使用。 */
export const RESULT_REVISION = `${SOLVER_REVISION}+${SCORING_REVISION}`;

/** 快取鍵：核心版本＋求解修訂＋原文雜湊＋起始秒數＋已投影的參數。任一項不同就重新分析。 */
async function cacheKey(
  source: string,
  firstSeconds: number,
  config: SolverConfig,
): Promise<{ key: string; sourceHash: string }> {
  const [version, sourceHash] = await Promise.all([appVersion(), hashText(source)]);
  return {
    key: `${version}|${RESULT_REVISION}|${sourceHash}|${firstSeconds}|${stableJson(config)}`,
    sourceHash,
  };
}

export interface Bounds {
  start: number;
  end: number;
}

export class Session {
  readonly desktop = isDesktop();

  /** 目前盤面對應的原文；由譜面紀錄或新增視窗寫入。 */
  source = $state('');
  firstSeconds = $state(0);
  /** 參數頁草稿，兩版欄位並存；送出前才依評分方式投影。 */
  config = $state<ConfigDraft>(cloneDraft(DEFAULT_DRAFT));

  result = $state<ResultBundle | null>(null);
  phase = $state<Phase>('empty');
  /** IPC 失敗或被拒絕（例如核心忙碌）的訊息；不會清掉上一份結果。 */
  errorMessage = $state<string | null>(null);
  lastRequestId = $state<string | null>(null);
  /** 最近一次呼叫核心失敗的請求；成功分析或清除後歸零。 */
  lastFailure = $state<AnalyzeFailure | null>(null);

  solutionIndex = $state(0);
  selectedNoteId = $state<string | null>(null);
  /**
   * 盤面暫時改看「照真人標註求解」的方案（標註分頁的比對結果）。
   * 不是模型候選；切換候選或重新分析時自動取消。
   * 用 raw：只會整份換掉、不會就地修改；而且要保留傳進來的那個物件，
   * 比對頁靠「是不是同一個物件」判斷按鈕目前是不是在看照標註的打法（比對暫存是 raw 物件，
   * 深層 $state 會另外包一層代理，永遠對不上）。
   */
  humanView = $state.raw<Solution | null>(null);

  /** 開啟紀錄時正在查快取（還沒決定要不要送核心）。 */
  fetching = $state(false);
  /** 分析或載入中：盤面、播放列與側欄改顯示載入骨架。 */
  loading = $derived(this.phase === 'analyzing' || this.fetching);

  #pendingRequestId: string | null = null;
  /** 開啟紀錄時的快取查詢序號，只套用最後一次。 */
  #loadToken = 0;

  response = $derived<AnalyzeResponse | null>(this.result?.response ?? null);
  chart = $derived<Chart | null>(this.result?.response.chart ?? null);
  solutions = $derived<Solution[]>(this.result?.response.solutions ?? []);
  solution = $derived<Solution | null>(
    this.humanView ?? this.solutions[this.solutionIndex] ?? this.solutions[0] ?? null,
  );

  configIssues = $derived(validateConfig(this.config, this.firstSeconds));

  /** 這次會送給 Rust 的設定。 */
  requestConfig = $derived<SolverConfig>(projectConfig(this.config));

  /** 參數與結果不一致時，畫面必須標示結果不是目前參數的分析。 */
  stale = $derived.by(() => {
    const result = this.result;
    if (!result || result.chartOnly) return false;
    return (
      result.source !== this.source ||
      result.firstSeconds !== this.firstSeconds ||
      !configEquals(result.config, this.requestConfig)
    );
  });

  notes = $derived<Note[]>(this.chart?.notes ?? []);

  noteById = $derived.by(() => {
    const map = new Map<string, Note>();
    for (const note of this.notes) map.set(note.id, note);
    return map;
  });

  /** Rust 輸出的 33 個 simai 可指名落點；舊格式沒有這個欄位時當成沒有資料。 */
  touchSensors = $derived<TouchSensor[]>(this.chart?.touchSensors ?? []);

  touchNotes = $derived<Note[]>(this.notes.filter(isTouchNote));

  hasTouchNotes = $derived(this.touchNotes.length > 0);

  /** 這份譜面實際用到的落點，用來加重盤面上對應的參考標記。 */
  usedSensorKeys = $derived.by(() => {
    const keys = new Set<string>();
    for (const note of this.touchNotes) keys.add(sensorKey(note.touchArea, note.button));
    return keys;
  });

  /** 先篩出有煙火的音符，播放時每幀只需檢查這一小組。 */
  fireworkNotes = $derived<Note[]>(this.notes.filter(isFireworkTouch));

  pathById = $derived.by(() => {
    const map = new Map<string, SlidePath>();
    for (const path of this.chart?.paths ?? []) map.set(path.id, path);
    return map;
  });

  assignmentsByNote = $derived.by(() => {
    const map = new Map<string, Assignment[]>();
    for (const assignment of this.solution?.assignments ?? []) {
      const list = map.get(assignment.noteId);
      if (list) list.push(assignment);
      else map.set(assignment.noteId, [assignment]);
    }
    return map;
  });

  handoversByNote = $derived.by(() => {
    const map = new Map<string, Handover[]>();
    for (const handover of this.solution?.handovers ?? []) {
      const list = map.get(handover.noteId);
      if (list) list.push(handover);
      else map.set(handover.noteId, [handover]);
    }
    return map;
  });

  /** Rust 的手掌覆蓋結果；舊版核心沒有這個欄位時當成沒有手掌動作。 */
  palmPlacements = $derived<PalmPlacement[]>(this.solution?.palmPlacements ?? []);

  hasPalms = $derived(this.palmPlacements.length > 0);

  /** noteId → 覆蓋它的手掌；音符明細與清單用來標示「一掌覆蓋」。 */
  palmByNoteId = $derived.by(() => palmByNote(this.palmPlacements));

  leftTrack = $derived<Track | null>(this.solution ? buildTrack(this.solution.leftSegments) : null);
  rightTrack = $derived<Track | null>(this.solution ? buildTrack(this.solution.rightSegments) : null);

  leftStarts = $derived<number[]>(
    this.solution?.leftSegments.map((segment) => segment.startSeconds) ?? [],
  );
  rightStarts = $derived<number[]>(
    this.solution?.rightSegments.map((segment) => segment.startSeconds) ?? [],
  );

  selectedNote = $derived<Note | null>(
    this.selectedNoteId ? (this.noteById.get(this.selectedNoteId) ?? null) : null,
  );

  bounds = $derived.by<Bounds>(() => this.computeBounds());

  hasHands = $derived(this.solution !== null);

  computeBounds(): Bounds {
    const chart = this.chart;
    let start = 0;
    let end = chart?.durationSeconds ?? 1;
    for (const note of chart?.notes ?? []) {
      start = Math.min(start, note.timeSeconds);
      end = Math.max(end, note.endSeconds);
    }
    const solution = this.solution;
    if (solution) {
      for (const segments of [solution.leftSegments, solution.rightSegments]) {
        if (segments.length === 0) continue;
        start = Math.min(start, segments[0].startSeconds);
        end = Math.max(end, segments[segments.length - 1].endSeconds);
      }
    }
    if (!(end > start)) end = start + 1;
    return { start, end };
  }

  setSource(value: string): void {
    this.source = value;
  }

  selectSolution(index: number): void {
    if (index < 0 || index >= this.solutions.length) return;
    this.solutionIndex = index;
    this.humanView = null;
    const bounds = this.computeBounds();
    // 候選切換只改軌跡，保留目前播放時間。
    playback.setRange(bounds.start, bounds.end);
  }

  selectNote(noteId: string | null): void {
    this.selectedNoteId = noteId;
  }

  /** 切換 Temoto 模型；null 回到預設（2026-12-24 起是萌黄）。mlModel 是投影後設定的一部分，快取鍵自然分開。 */
  setMlModel(id: MlModelId | null): void {
    this.config = id ? withScoring(this.config, { kind: 'ml', id }) : withScoring(this.config, null);
  }

  /** 切換基座（V4.3、V4.1、V4、V3.2、V3.1 或原始 V3）。選了基座就不用 Temoto 模型。 */
  setV3Variant(id: BaseChoice): void {
    this.config = withScoring(this.config, { kind: 'base', id });
  }

  /** 參數頁與比對頁的模型選單共用：換評分方式（基座或 Temoto 模型）。 */
  setScoring(choice: ScoringChoice): void {
    this.config = withScoring(this.config, choice);
  }

  /** 還原預設數值。 */
  resetConfig(): void {
    this.config = cloneDraft(DEFAULT_DRAFT);
    this.firstSeconds = 0;
  }

  #applyResult(bundle: ResultBundle): void {
    // 同一份原文只是換參數重新生成：保留播放時間與循環範圍，方便在同一段對照前後差異。
    const sameChart = this.result !== null && this.result.source === bundle.source;
    const previousNote = this.selectedNoteId;
    this.result = bundle;
    this.solutionIndex = 0;
    this.humanView = null;
    this.selectedNoteId =
      sameChart && previousNote && bundle.response.chart?.notes.some((note) => note.id === previousNote)
        ? previousNote
        : null;
    this.phase = 'ready';
    const bounds = this.computeBounds();
    if (sameChart) playback.setRange(bounds.start, bounds.end);
    else playback.resetRange(bounds.start, bounds.end);
  }

  /**
   * 桌面版：呼叫 Rust 核心分析 `source`。匯入的手順檔裡有這張譜就直接用，不重算；
   * `fresh` 是一定要重算：畫面上已經是目前參數的結果，還按「重新生成」。
   * `accept` 回傳 false 時不套用結果（例如新增視窗裡語法錯誤，盤面保留原本的譜面），
   * 只把核心回應交回呼叫端顯示診斷。瀏覽器預覽沒有核心，直接回傳 null。
   */
  async analyze(
    source: string = this.source,
    accept: (response: AnalyzeResponse) => boolean = () => true,
    fresh: boolean = source === this.source && this.result !== null && !this.stale,
  ): Promise<AnalyzeResponse | null> {
    if (!this.desktop) {
      this.#fail('瀏覽器預覽沒有 Rust 核心，無法分析譜面。請改用桌面版。');
      return null;
    }
    if (this.configIssues.length > 0) {
      this.#fail('參數超出核心允許範圍，請先修正「參數」分頁的紅字項目。');
      return null;
    }
    // 直接呼叫分析時，還在查快取的開啟動作作廢。
    ++this.#loadToken;
    const requestId = nextRequestId();
    const request: AnalyzeRequest = {
      requestId,
      source,
      firstSeconds: this.firstSeconds,
      solverConfig: projectConfig(this.config),
    };
    const previousPhase: Phase = this.result ? 'ready' : 'empty';
    // 核心收到新請求會取消還在跑的舊請求，舊的回應以 CANCELLED 失敗並在下面被丟棄。
    this.#pendingRequestId = requestId;
    this.lastRequestId = requestId;
    this.errorMessage = null;
    this.fetching = !fresh;
    const stored = fresh ? null : await this.#openStored(request);
    if (this.#pendingRequestId !== requestId) return null;
    this.fetching = false;
    if (stored && accept(stored.response)) {
      this.#dropPending();
      this.source = source;
      this.lastFailure = null;
      this.#applyResult({
        response: stored.response,
        source,
        config: request.solverConfig,
        firstSeconds: request.firstSeconds,
        receivedAt: Date.now(),
        fromCache: true,
      });
      const { app, revision } = stored.pack;
      const newer = revision === RESULT_REVISION ? '' : `這是 v${app} 算的，要用目前的版本重算請按「重新生成」`;
      this.#announce(stored.response, '已載入算好的手順', newer);
      return stored.response;
    }
    this.phase = 'analyzing';
    toasts.show({ id: ANALYSIS_TOAST, tone: 'busy', title: '分析中', sticky: true });
    try {
      const response = await analyzeChart(request);
      // 只採用最後一次送出的 requestId，其餘直接丟棄。
      if (this.#pendingRequestId !== requestId) return null;
      this.#pendingRequestId = null;
      if (response.requestId !== requestId) {
        this.phase = previousPhase;
        this.#fail(`核心回傳的 requestId（${response.requestId}）與這次請求不符，已忽略。`, request);
        return null;
      }
      // schemaVersion 與每個方案的 scoringModel、分數形狀都必須是 V3。
      const mismatch = responseMismatch(response);
      if (mismatch) {
        this.phase = previousPhase;
        this.#fail(mismatch, request);
        return null;
      }
      if (!accept(response)) {
        this.phase = previousPhase;
        toasts.dismiss(ANALYSIS_TOAST);
        return response;
      }
      this.source = source;
      const bundle: ResultBundle = {
        response,
        source,
        config: request.solverConfig,
        firstSeconds: request.firstSeconds,
        receivedAt: Date.now(),
      };
      this.lastFailure = null;
      this.#applyResult(bundle);
      this.#announce(response);
      void this.#store(bundle);
      return response;
    } catch (error) {
      if (this.#pendingRequestId !== requestId) return null;
      this.#pendingRequestId = null;
      this.phase = previousPhase;
      if (error === CANCELLED) {
        // 被標註比對之類的其他工作取代；不是錯誤。
        toasts.dismiss(ANALYSIS_TOAST);
        return null;
      }
      this.#fail(typeof error === 'string' ? error : String(error), request);
      return null;
    }
  }

  /**
   * 開啟既有紀錄：同一份原文、同樣參數與核心版本分析過就直接從資料庫載入，
   * 否則交給 Rust 分析（結果會寫回資料庫）。進行中的分析直接中斷，不必等它跑完。
   */
  async load(source: string): Promise<AnalyzeResponse | null> {
    const token = ++this.#loadToken;
    this.fetching = true;
    try {
      return await this.#load(source, token);
    } finally {
      if (token === this.#loadToken) this.fetching = false;
    }
  }

  async #load(source: string, token: number): Promise<AnalyzeResponse | null> {
    if (this.configIssues.length === 0) {
      const config = projectConfig(this.config);
      const firstSeconds = this.firstSeconds;
      const { key } = await cacheKey(source, firstSeconds, config);
      const cached = await dbGet<CachedAnalysis>(STORE_ANALYSES, key);
      if (token !== this.#loadToken) return null;
      // 快取也要通過版本檢查；舊格式或別版的資料一律重新分析，不嘗試轉換。
      if (
        cached?.response &&
        isV3Config(cached.config ?? {}) &&
        responseMismatch(cached.response) === null
      ) {
        this.#dropPending();
        this.source = source;
        this.errorMessage = null;
        this.lastFailure = null;
        this.lastRequestId = cached.response.requestId;
        this.#applyResult({
          response: cached.response,
          source,
          config: cached.config,
          firstSeconds: cached.firstSeconds,
          receivedAt: cached.createdAt,
          fromCache: true,
        });
        this.#announce(cached.response, '已載入先前的分析');
        return cached.response;
      }
    }
    if (token !== this.#loadToken) return null;
    return this.analyze(source, undefined, false);
  }

  /** 匯入的手順檔裡這張譜算好的結果；沒有、舊版算的、參數不同或讀不出來時是 null，照常分析。 */
  async #openStored(request: AnalyzeRequest): Promise<{ response: AnalyzeResponse; pack: ResultPack } | null> {
    const { requestId, source, firstSeconds, solverConfig } = request;
    if (firstSeconds !== 0) return null;
    try {
      const found = await resultPacks.find(source, solverConfig, RESULT_REVISION);
      if (!found) return null;
      const response = await openResult(requestId, source, found.result, solverConfig);
      return response.status === 'ok' && responseMismatch(response) === null ? { response, pack: found.pack } : null;
    } catch (error) {
      console.warn('手順檔讀不出來，照常分析', error);
      return null;
    }
  }

  /** 還在分析別的譜：直接中斷，盤面改用別的結果。 */
  #dropPending(): void {
    if (this.#pendingRequestId === null) return;
    this.#pendingRequestId = null;
    if (this.desktop) void cancelAnalysis().catch(() => {});
  }

  /**
   * 只讀譜、不求解（標記指示檔的曲目）：盤面上只有音符，標記者看不到模型的手。
   * 不寫快取也不跳分析通知。讀不過時丟出原因，盤面維持原本的譜面；中途又開了別的譜時回傳 false。
   */
  async loadChart(source: string): Promise<boolean> {
    if (!this.desktop) throw new Error('瀏覽器預覽沒有 Rust 核心，請改用桌面版。');
    const token = ++this.#loadToken;
    this.fetching = true;
    try {
      const response = await readChart(nextRequestId(), source);
      if (token !== this.#loadToken) return false;
      if (!response.chart || response.status !== 'ok') {
        const problem = response.diagnostics.find((item) => item.severity === 'error') ?? response.diagnostics[0];
        throw new Error(problem?.message ?? '這份譜面讀不出來。');
      }
      this.#dropPending();
      toasts.dismiss(ANALYSIS_TOAST);
      this.source = source;
      this.errorMessage = null;
      this.lastFailure = null;
      this.lastRequestId = response.requestId;
      this.#applyResult({
        response,
        source,
        config: projectConfig(this.config),
        firstSeconds: 0,
        receivedAt: Date.now(),
        chartOnly: true,
      });
      return true;
    } finally {
      if (token === this.#loadToken) this.fetching = false;
    }
  }

  async #store(bundle: ResultBundle): Promise<void> {
    const { key, sourceHash } = await cacheKey(bundle.source, bundle.firstSeconds, bundle.config);
    const entry: CachedAnalysis = {
      key,
      sourceHash,
      createdAt: bundle.receivedAt,
      response: $state.snapshot(bundle.response) as AnalyzeResponse,
      config: $state.snapshot(bundle.config) as SolverConfig,
      firstSeconds: bundle.firstSeconds,
    };
    await dbPut(STORE_ANALYSES, entry);
  }

  #fail(message: string, request?: AnalyzeRequest): void {
    this.errorMessage = message;
    if (request) this.lastFailure = { request, message, at: Date.now() };
    toasts.show({ id: ANALYSIS_TOAST, tone: 'error', title: '分析未完成', body: message, sticky: true });
  }

  /** `loaded` 是沒有重新求解時的標題；`note` 是一定要讓使用者看到的補充。 */
  #announce(response: AnalyzeResponse, loaded?: string, note = ''): void {
    const status = response.status as AnalyzeStatus;
    const label = STATUS_LABEL[status] ?? status;
    if (status === 'ok') {
      const notes = response.chart?.notes.length ?? 0;
      const candidates = response.solutions.length;
      // 部分解：模型有幾處走不下去、先略過（位置列在「方案」分頁）。
      const skipped = skippedSpots(response.solutions[0]?.skipped).length;
      toasts.show({
        id: ANALYSIS_TOAST,
        tone: skipped > 0 ? 'warn' : 'ok',
        title: loaded ?? label,
        body: [
          `${notes} 個 Notes・${candidates} 個候選方案`,
          ...(skipped > 0 ? [`有 ${skipped} 處模型走不下去，先略過，位置見「方案」分頁`] : []),
          ...(note ? [note] : []),
        ].join('；'),
        keepBody: note !== '',
      });
      return;
    }
    const errors = response.diagnostics.filter((item) => item.severity === 'error').length;
    const hint = STATUS_HINT[status] ?? '';
    toasts.show({
      id: ANALYSIS_TOAST,
      tone: 'warn',
      title: label,
      body: errors > 0 ? `${hint} 共 ${errors} 項診斷，詳見「方案」分頁。` : hint,
      sticky: true,
    });
  }

  /** 盤面改看照真人標註求得的方案；null 回到模型候選。 */
  showHuman(solution: Solution | null): void {
    this.humanView = solution;
    const bounds = this.computeBounds();
    playback.setRange(bounds.start, bounds.end);
  }

  clearResult(): void {
    this.result = null;
    this.humanView = null;
    this.source = '';
    toasts.dismiss(ANALYSIS_TOAST);
    this.phase = 'empty';
    this.selectedNoteId = null;
    this.solutionIndex = 0;
    this.errorMessage = null;
    this.lastFailure = null;
    // 沒有譜面可播：停下來，時間軸回到空的範圍。
    playback.resetRange(0, 1);
  }
}

export const session = new Session();
