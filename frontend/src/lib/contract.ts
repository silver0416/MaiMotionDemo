import type {
  AnalyzeStatus,
  BaseChoice,
  BaseSolverConfig,
  ConfigDraft,
  Hand,
  MlModelId,
  MotionMode,
  ScoringModel,
  Solution,
  SolverConfig,
  V3PreferenceControls,
  V3ScoreBreakdown,
  V3VariantId,
} from './types';

/**
 * 評分方式只剩人類動作 V3。V1（legacy-v1）與 V2（hand-affinity-v2）已從產品移除：
 * 前端只送 V3，保存過的舊選擇一律換成 V3（見 migrateDraft），舊版的快取與回應不再採用。
 */
export const SCORING_V3 = 'human-motion-v3' satisfies ScoringModel;

/** V3 回應的 schemaVersion。 */
export const SCHEMA_VERSION = 4;

export const SCORING_LABEL = '人類動作';

/** 與 src/model.rs 的 SolverConfig::default() 一致的共用欄位。 */
export const DEFAULT_BASE: BaseSolverConfig = {
  beamWidth: 128,
  topK: 3,
  allowHandover: true,
  checkpointSeconds: 0.05,
  contactSeconds: 0.03,
  handoverSeconds: 0.04,
  handoverCooldown: 0.2,
  slidePickupSeconds: 0.12,
  glideDistance: 0.8,
  preparationSeconds: 1,
  repetitionSeconds: 0.15,
  palmRadius: 0.5,
  palmFallbackRadius: 0.7,
  holdEarlyRelease: false,
};

/** 與 src/scoring_v3.rs 的 PreferenceConfigV3::default() 一致。 */
export const DEFAULT_V3_PREFERENCES: V3PreferenceControls = {
  homePreference: 60,
  travelComfort: 5.2,
  jackTolerance: 60,
  handoverWillingness: 40,
};

export const DEFAULT_DRAFT: ConfigDraft = {
  ...DEFAULT_BASE,
  v3: { ...DEFAULT_V3_PREFERENCES },
  slideShortcut: false,
  // 2026-11-07 使用者決定預設打開（Rust 的 SolverConfig 預設關閉）
  stairFlow: true,
  // 2026-12-24 使用者決定預設改成萌黄（之前是浅葱）；模型附帶自己的基座，v3Variant 一律為 null
  mlModel: 'temoto-3-moegi',
  v3Variant: null,
};

/**
 * Temoto 模型（與 src/temoto.rs 的 MODEL_IDS 一致）。介面上只標系列名稱（label），
 * 選項卡只用 color 區分：moegi＝萌黄色（TemotoAI-3）；yamabuki＝山吹色、entan＝鉛丹色、asagi＝浅葱色（TemotoAI-2）；konruri＝紺瑠璃、shoubu＝菖蒲色（しょうぶいろ）、
 * rurikon＝瑠璃紺、ayame＝菖蒲色（あやめいろ）、ruri＝瑠璃色、akane＝茜色、tokiwa＝常磐色（TemotoAI-1）。
 * 2026-10-30 使用者決定：主卡是瑠璃紺（瑠璃＋V4）與菖蒲（V4 重訓），舊的三個收進「顯示更多模型」。
 * 2026-11-05 使用者決定：主卡換成紺瑠璃與菖蒲（しょうぶ），是同樣兩個網路改配 V4.1；
 * 瑠璃紺與菖蒲（あやめ）收進「顯示更多模型」。
 * 2026-11-07 使用者決定：主卡加上山吹（TemotoAI-2，只用手標譜面訓練，配 V4.1），紺瑠璃與菖蒲（しょうぶ）
 * 仍是主卡、排在山吹下一排；AI 卡一律半寬。各清單的順序就是參數頁的順序。
 * 2026-11-09 使用者決定：主卡再加鉛丹（TemotoAI-2，山吹的設定再補影片的 Touch／Slide 標籤，配 V4.1），放在山吹旁。
 * 2026-11-22 使用者決定：主卡再加浅葱（TemotoAI-2，配 V4.1），排在鉛丹後面（山吹、鉛丹、浅葱）。
 * 2026-11-22 使用者決定：TemotoAI-1 全部收進「顯示更多模型」，紺瑠璃與菖蒲（しょうぶ）排在最前面（由新到舊）；
 * 主卡只剩 V4.1 與三張 TemotoAI-2。
 * 2026-11-23 使用者決定：基座主卡換成 V4.3，V4.1 收進「顯示更多模型」；浅葱換成照 V4.3 的手重訓的版本，
 * 附帶的基座改成 V4.3（id、顏色、系列名稱不變）；山吹、鉛丹仍配 V4.1。
 * 2026-11-24 使用者決定：主卡只留浅葱，並成為預設；基座 V4.3、山吹、鉛丹都收進「顯示更多模型」，
 * 由新到舊排在最前面（鉛丹、山吹在紺瑠璃前面）。浅葱的模型檔換成新訓練的版本（id、顏色、系列名稱、附帶的 V4.3 都不變）。
 * 2026-12-24 使用者決定：主卡換成萌黄（TemotoAI-3：浅葱跑完之後再看整首的形狀、前後一起選手，配 V4.3），並成為預設；
 * 浅葱收進「顯示更多模型」，排在 AI 卡第一張。
 */
/** 介面顯示的系列名稱（2026-10-16 起 TemotoAI-1；山吹 2026-11-07、鉛丹 2026-11-09、浅葱 2026-11-22 起是 TemotoAI-2；萌黄 2026-12-24 起是 TemotoAI-3）。核心提醒文字的開頭是 Temoto-1／Temoto-2／Temoto-3。 */
export type TemotoLabel = 'TemotoAI-1' | 'TemotoAI-2' | 'TemotoAI-3';
export type TemotoColor =
  | 'moegi'
  | 'yamabuki'
  | 'entan'
  | 'asagi'
  | 'konruri'
  | 'shoubu'
  | 'rurikon'
  | 'ayame'
  | 'ruri'
  | 'akane'
  | 'tokiwa';
export interface TemotoModel {
  id: MlModelId;
  color: TemotoColor;
  label: TemotoLabel;
  /** 模型附帶的基座（與 tests/temoto.rs 的 base_label_follows_model_tuning 一致）。 */
  base: BaseChoice;
}
export const MAIN_MODELS: readonly TemotoModel[] = [
  { id: 'temoto-3-moegi', color: 'moegi', label: 'TemotoAI-3', base: 'v4.3' },
];
export const MORE_MODELS: readonly TemotoModel[] = [
  { id: 'temoto-2-asagi', color: 'asagi', label: 'TemotoAI-2', base: 'v4.3' },
  { id: 'temoto-2-entan', color: 'entan', label: 'TemotoAI-2', base: 'v4.1' },
  { id: 'temoto-2-yamabuki', color: 'yamabuki', label: 'TemotoAI-2', base: 'v4.1' },
  { id: 'temoto-1-konruri', color: 'konruri', label: 'TemotoAI-1', base: 'v4.1' },
  { id: 'temoto-1-shoubu', color: 'shoubu', label: 'TemotoAI-1', base: 'v4.1' },
  { id: 'temoto-1-rurikon', color: 'rurikon', label: 'TemotoAI-1', base: 'v4' },
  { id: 'temoto-1-ayame', color: 'ayame', label: 'TemotoAI-1', base: 'v4' },
  { id: 'temoto-1-ruri', color: 'ruri', label: 'TemotoAI-1', base: 'v3.2' },
  { id: 'temoto-1-akane', color: 'akane', label: 'TemotoAI-1', base: 'v3.1' },
  { id: 'temoto-1-tokiwa', color: 'tokiwa', label: 'TemotoAI-1', base: 'v3' },
];
export const TEMOTO_MODELS: readonly TemotoModel[] = [...MAIN_MODELS, ...MORE_MODELS];

/** TemotoAI 的卡畫面上只有系列名稱與顏色（使用者指定）；給輔助技術的名稱另外帶上顏色。 */
export const TEMOTO_COLOR_NAME: Record<TemotoColor, string> = {
  moegi: '萌黄色',
  yamabuki: '山吹色',
  entan: '鉛丹色',
  asagi: '浅葱色',
  konruri: '紺瑠璃',
  shoubu: '菖蒲色，しょうぶいろ',
  rurikon: '瑠璃紺',
  ayame: '菖蒲色，あやめいろ',
  ruri: '瑠璃色',
  akane: '茜色',
  tokiwa: '常磐色',
};

export function isMlModelId(value: unknown): value is MlModelId {
  return TEMOTO_MODELS.some((model) => model.id === value);
}

/** 評分方式的選擇：基座（V4.3、V4.1…）或 Temoto 模型。參數頁的卡片與比對頁的模型選單共用。 */
export type ScoringChoice = { kind: 'base'; id: BaseChoice } | { kind: 'ml'; id: MlModelId };

/** 換評分方式後的參數草稿：選了模型就不另外選基座（模型附帶自己的基座），null 回到預設（2026-12-24 起是萌黄）。 */
export function withScoring(draft: ConfigDraft, choice: ScoringChoice | null): ConfigDraft {
  if (!choice) return { ...draft, mlModel: DEFAULT_DRAFT.mlModel, v3Variant: DEFAULT_DRAFT.v3Variant };
  return choice.kind === 'ml'
    ? { ...draft, mlModel: choice.id, v3Variant: null }
    : { ...draft, mlModel: null, v3Variant: choice.id };
}

/** 草稿目前選的評分方式；兩者都沒選與 projectConfig 一樣當作原始 V3。 */
export function scoringOf(draft: ConfigDraft): ScoringChoice {
  return draft.mlModel ? { kind: 'ml', id: draft.mlModel } : { kind: 'base', id: draft.v3Variant ?? 'v3' };
}

export function sameScoring(a: ScoringChoice, b: ScoringChoice): boolean {
  return a.kind === b.kind && a.id === b.id;
}

/** V3 變體（與 src/scoring_v3.rs 的 V3_VARIANTS 一致）。 */
export const V3_VARIANTS: readonly { id: V3VariantId; label: string }[] = [
  { id: 'v3.1', label: 'V3.1' },
  { id: 'v3.2', label: 'V3.2' },
  { id: 'v4', label: 'V4' },
  { id: 'v4.1', label: 'V4.1' },
  { id: 'v4.3', label: 'V4.3' },
];

export function isV3VariantId(value: unknown): value is V3VariantId {
  return V3_VARIANTS.some((variant) => variant.id === value);
}

/**
 * 參數頁的基座卡：V4 取代 V3 成為主卡（2026-10-29 使用者決定），2026-11-05 再換成 V4.1，2026-11-23 再換成 V4.3；
 * 2026-11-24 起主區只留一張 TemotoAI、沒有基座卡，V4.3 也收進「顯示更多模型」。
 * 基座全部在「顯示更多模型」裡留作對照，由新到舊從上往下排（2026-11-05 使用者指定）。
 */
export const MORE_BASES: readonly { id: BaseChoice; label: string }[] = [
  { id: 'v4.3', label: 'V4.3' },
  { id: 'v4.1', label: 'V4.1' },
  { id: 'v4', label: 'V4' },
  { id: 'v3.2', label: 'V3.2' },
  { id: 'v3.1', label: 'V3.1' },
  { id: 'v3', label: 'V3' },
];

/**
 * 主卡換代的版號：1＝V4、瑠璃紺、菖蒲（あやめ）（2026-10-30），2＝V4.1、紺瑠璃、菖蒲（しょうぶ）（2026-11-05），
 * 3＝V4.3（2026-11-23；只換基座主卡，選了 TemotoAI 的不動，浅葱沿用同一個 id、只換模型檔）。
 * 2026-11-07 加上山吹、2026-11-09 加上鉛丹、2026-11-22 加上浅葱（都是 TemotoAI-2）都沒有換掉任何主卡，版號不變。
 * 2026-11-22 把 TemotoAI-1（紺瑠璃、菖蒲しょうぶ）收進「顯示更多模型」，沒有對應的新主卡，所以不換、版號也不變：
 * 原本選紺瑠璃或菖蒲しょうぶ的維持選中，卡片改在「顯示更多模型」裡（會自動展開）。
 * 4＝浅葱（2026-11-24；主卡只留浅葱）：上一代的主卡基座 V4.3、山吹、鉛丹都換成浅葱，這一代第一次出現基座換成模型；
 * 本來就選浅葱的不動（同一個 id，只換模型檔）。
 * 5＝萌黄（2026-12-24）：上一代的主卡浅葱換成萌黄。
 * 存檔的版號比這個舊時，選的若是當時的主卡就一代一代換成這一代對應的主卡；主動從「顯示更多模型」選的不動。
 * 例：第 1 代選 V4 的 V4 → V4.1 → V4.3 → 浅葱 → 萌黄；第 2 代選紺瑠璃的維持紺瑠璃；第 3 代選 V4.1 的維持 V4.1。
 */
export const MAIN_LINEUP = 5;
const toModel = (id: MlModelId): ScoringChoice => ({ kind: 'ml', id });
const toBase = (id: BaseChoice): ScoringChoice => ({ kind: 'base', id });
/** 每一代換主卡時的對應：索引 k 是從第 k+1 代換到第 k+2 代；選的模型或基座各自換成這一代的主卡（可以是模型或基座）。 */
const NEXT_MAIN: readonly {
  model: Partial<Record<MlModelId, ScoringChoice>>;
  base: Partial<Record<BaseChoice, ScoringChoice>>;
}[] = [
  {
    model: { 'temoto-1-rurikon': toModel('temoto-1-konruri'), 'temoto-1-ayame': toModel('temoto-1-shoubu') },
    base: { v4: toBase('v4.1') },
  },
  { model: {}, base: { 'v4.1': toBase('v4.3') } },
  {
    model: { 'temoto-2-yamabuki': toModel('temoto-2-asagi'), 'temoto-2-entan': toModel('temoto-2-asagi') },
    base: { 'v4.3': toModel('temoto-2-asagi') },
  },
  { model: { 'temoto-2-asagi': toModel('temoto-3-moegi') }, base: {} },
];

/** 從存檔的版號（沒寫是 1）換到目前的主卡。 */
export function promoteMainCards(draft: ConfigDraft, from = 1): ConfigDraft {
  let next = draft;
  for (let k = Math.max(from, 1) - 1; k < MAIN_LINEUP - 1; k++) {
    const step = NEXT_MAIN[k];
    if (!step) break;
    const to = next.mlModel
      ? step.model[next.mlModel]
      : next.v3Variant
        ? step.base[next.v3Variant]
        : undefined;
    if (to) next = withScoring(next, to);
  }
  return next;
}

function isBaseChoice(value: unknown): value is BaseChoice {
  return value === 'v3' || isV3VariantId(value);
}

/** 基座在畫面上的名稱：V3 變體用它的標籤，原始 V3（'v3' 或沒選）是 V3（Temoto 模型另顯示系列名稱 label）。 */
export function v3Label(variant: BaseChoice | null | undefined): string {
  return V3_VARIANTS.find((item) => item.id === variant)?.label ?? 'V3';
}

export const BASE_KEYS = Object.keys(DEFAULT_BASE) as (keyof BaseSolverConfig)[];
export const V3_PREFERENCE_KEYS = Object.keys(DEFAULT_V3_PREFERENCES) as (keyof V3PreferenceControls)[];

/** 投影成送給 Rust 的 solverConfig：共用欄位、V3 四個控制、slideShortcut 與 stairFlow。 */
export function projectConfig(draft: ConfigDraft): SolverConfig {
  const config = { scoringModel: SCORING_V3 } as Record<string, unknown>;
  for (const key of BASE_KEYS) config[key] = draft[key];
  for (const key of V3_PREFERENCE_KEYS) config[key] = draft.v3[key];
  config.slideShortcut = draft.slideShortcut;
  config.stairFlow = draft.stairFlow;
  if (draft.mlModel) config.mlModel = draft.mlModel;
  else if (draft.v3Variant && draft.v3Variant !== 'v3') config.v3Variant = draft.v3Variant;
  return config as unknown as SolverConfig;
}

function finiteNumber(value: unknown): value is number {
  return typeof value === 'number' && Number.isFinite(value);
}

/**
 * 把資料庫讀回的參數合併到目前草稿，逐欄檢查型別，損壞或不認得的值保留目前值。
 * 加入 V3 前保存的資料沒有 `v3`，使用 V3 預設。保存過的 scoringModel 與 V1／V2 的數值
 * 直接忽略（評分方式只剩 V3），不換算成 V3 的數值。
 */
/**
 * 過去的 V3 預設快速移動容忍：90（V3.1 以前按秒數累積，實際上從不觸發）與 6.5（依真人標註擬合前）。
 * 保存的舊預設值換成新預設，使用者自訂的其他值保留。
 */
const LEGACY_V3_TRAVEL_COMFORT = [90, 6.5];

export function migrateDraft(stored: unknown, current: ConfigDraft): ConfigDraft {
  let next = cloneDraft(current);
  if (!stored || typeof stored !== 'object') return next;
  const raw = stored as Record<string, unknown>;
  const target = next as unknown as Record<string, unknown>;
  for (const key of BASE_KEYS) {
    const value = raw[key];
    const reference = target[key];
    if (typeof reference === 'number' ? finiteNumber(value) : typeof value === typeof reference) {
      target[key] = value;
    }
  }
  if (typeof raw.slideShortcut === 'boolean') next.slideShortcut = raw.slideShortcut;
  // 加入開關前保存的參數沒有這個欄位：用目前的預設（打開）
  if (typeof raw.stairFlow === 'boolean') next.stairFlow = raw.stairFlow;
  // 評分方式整組看存檔，不和目前草稿的一半混在一起（預設是 TemotoAI，存檔只有基座時不能被預設的模型蓋掉）。
  // 兩者只能選一個；舊資料或手改的資料兩個都有時以 Temoto 模型為準。
  if (isMlModelId(raw.mlModel)) next = withScoring(next, { kind: 'ml', id: raw.mlModel });
  else if (isBaseChoice(raw.v3Variant)) next = withScoring(next, { kind: 'base', id: raw.v3Variant });
  // 兩者都沒選的是 V4 之前的預設 V3（或沒有這兩個欄位的更舊資料）：改用目前的預設（萌黄）。之後主動選 V3 的會存成 'v3'。
  else next = withScoring(next, null);
  const v3 = raw.v3;
  if (v3 && typeof v3 === 'object') {
    for (const key of V3_PREFERENCE_KEYS) {
      const value = (v3 as Record<string, unknown>)[key];
      if (key === 'travelComfort' && LEGACY_V3_TRAVEL_COMFORT.includes(value as number)) continue;
      if (finiteNumber(value)) next.v3[key] = value;
    }
  }
  return next;
}

/** 設定或快照是不是 V3；沒有 scoringModel 的舊資料是 V1。 */
export function isV3Config(config: { scoringModel?: string }): boolean {
  return config.scoringModel === SCORING_V3;
}

/** 每個欄位都必須是有限數值；NaN、Infinity 或字串代表資料損壞。 */
function numbersAt(value: unknown, keys: readonly string[]): boolean {
  if (!value || typeof value !== 'object') return false;
  return keys.every((key) => finiteNumber((value as Record<string, unknown>)[key]));
}

/** 確認分數欄位真的是 V3 的形狀，避免畫面讀到 undefined。 */
function hasScoreShape(solution: Solution): boolean {
  return (
    numbersAt(solution.score, ['movement', 'posture', 'fatigue', 'total']) &&
    numbersAt(solution.scoreBreakdown, V3_BREAKDOWN_KEYS)
  );
}

/**
 * 檢查回應是不是 V3：schemaVersion 對得上，而且每個方案的 scoringModel 與分數欄位都是 V3。
 * 一致時回傳 null，否則回傳給使用者看的原因。新結果與快取都要經過這一關；
 * V1／V2 時期留下的快取因此會重新分析。
 */
export function responseMismatch(response: { schemaVersion: number; solutions: Solution[] }): string | null {
  if (response.schemaVersion !== SCHEMA_VERSION) {
    return (
      `核心回傳 schemaVersion ${response.schemaVersion}，與「${SCORING_LABEL}」需要的 ` +
      `${SCHEMA_VERSION} 不符；結果未套用。`
    );
  }
  for (const solution of response.solutions ?? []) {
    if ((solution as { scoringModel?: string }).scoringModel !== SCORING_V3 || !hasScoreShape(solution)) {
      return `核心回傳的方案 ${solution.id} 不是「${SCORING_LABEL}」的評分格式，結果未套用。`;
    }
  }
  return null;
}

export interface V3ScoreItem {
  key: keyof V3ScoreBreakdown;
  label: string;
  hint: string;
}

export interface V3ScoreGroup {
  id: 'movement' | 'posture' | 'fatigue';
  label: string;
  /** 候選摘要用的短名稱 */
  short: string;
  hint: string;
  items: V3ScoreItem[];
}

/** V3 方案面板的三群分數與十個分項，依 Rust 的 ScoreBreakdownV3 欄位。 */
export const V3_SCORE_GROUPS: V3ScoreGroup[] = [
  {
    id: 'movement',
    label: '動作效率',
    short: '動作效率',
    hint: '移動距離、超過容忍速度的部分與 Slide 趕接；越低越省力。',
    items: [
      { key: 'travel', label: '移動距離', hint: '接觸之間的移動長度；低速移動也會計入。' },
      { key: 'speedStrain', label: '高速移動', hint: '移動速度超過「快速移動容忍」的額外負擔，依移動距離累計；極短時間的大移動最吃力。' },
      { key: 'compressionStrain', label: 'Slide 趕接', hint: '晚接或提早掃完造成比原定更快的追蹤。' },
    ],
  },
  {
    id: 'posture',
    label: '姿態與分工',
    short: '姿態',
    hint: '手離開本側、雙手交叉、Slide 中途換手與打破短期分工；越低越自然。',
    items: [
      { key: 'excursion', label: '跨區', hint: '手到另一側的程度與停留時間，由「左右分工傾向」控制。' },
      { key: 'crossExposure', label: '雙手交叉', hint: '左手位於右手右邊的程度，加上兩手同時停在對側的持續時間；短暫交叉很便宜，一直交叉才會累積。平面代理，不是手臂碰撞。' },
      { key: 'handover', label: 'Slide 換手', hint: 'Slide 中途交給另一隻手的附加費。' },
      { key: 'ownershipSwitch', label: '打破分工', hint: '同一鍵位剛由某隻手處理又改用另一隻手，或離開局部分工去接另一隻手負責的目標；隨時間衰減，同時音會減輕。' },
    ],
  },
  {
    id: 'fatigue',
    label: '短期負荷',
    short: '短期負荷',
    hint: '同點高速連打、來回折返與短時間集中在同一隻手；越低越輕鬆。',
    items: [
      { key: 'jackFatigue', label: '同點高速連打', hint: '同一隻手高速重複敲同一位置，由「同點連打容忍」控制。' },
      { key: 'reversal', label: '反覆折返', hint: '同一隻手短時間內來回改變移動方向。' },
      { key: 'workload', label: '單手集中負荷', hint: '短時間內動作集中在同一隻手；不懲罰另一隻手閒置。' },
    ],
  },
];

export const V3_BREAKDOWN_KEYS: (keyof V3ScoreBreakdown)[] = V3_SCORE_GROUPS.flatMap((group) =>
  group.items.map((item) => item.key),
);

export const MODE_LABEL: Record<MotionMode, string> = {
  travel: '移動中',
  glide: '滑移中',
  tap: '敲擊',
  hold: '按住',
  slide: '滑行',
  handover: '交接中',
  palm: '手掌覆蓋',
  idle: '待命',
};

export const PART_LABEL: Record<string, string> = {
  head: 'Slide 起點',
  contact: '接觸',
  slide: 'Slide 軌道',
  group: 'Group 連帶判定',
};

export const KIND_LABEL: Record<string, string> = {
  tap: 'Tap',
  hold: 'Hold',
  slide: 'Slide',
  touch: 'Touch',
  touchHold: 'Touch Hold',
};

/** 形狀符號 → 一般人看得懂的名稱。 */
export const SHAPE_LABEL: Record<string, string> = {
  '-': '直線',
  '^': '圓弧',
  '<': '逆向圓弧',
  '>': '順向圓弧',
  v: '折返中心',
  V: '大 V',
  p: '左繞圈',
  q: '右繞圈',
  pp: '左大繞圈',
  qq: '右大繞圈',
  s: 'S 形',
  z: 'Z 形',
  w: 'Wifi',
};

export function shapeLabel(shape: string): string {
  if (SHAPE_LABEL[shape]) return SHAPE_LABEL[shape];
  return shape;
}

export const STATUS_LABEL: Record<AnalyzeStatus, string> = {
  ok: '分析完成',
  invalid: '語法錯誤',
  unsupported: '尚未支援的語法',
  no_solution: '模型找不到可行方案',
  search_limit: '搜尋達到上限',
};

export const STATUS_HINT: Record<AnalyzeStatus, string> = {
  ok: '',
  invalid: '下方診斷標出行列位置。',
  unsupported: '這段語法不在支援範圍，核心不會改成 Tap 帶過。',
  no_solution: '譜面合法，但這組參數找不到可行的雙手動作，因此只顯示譜面層。',
  search_limit: '已達計算預算；可調小搜尋寬度或縮短片段。',
};

export const HAND_LABEL: Record<Hand, string> = { L: '左手', R: '右手' };

export const SUPPORT_NOTES: { title: string; body: string }[] = [
  { title: '節奏', body: '(120) {4} {#0.25} , ` E ||註解' },
  { title: 'Tap', body: '1–8，同時音 / 或直接連寫；修飾 b x $ $$' },
  { title: 'Hold', body: '1h[4:1] 1h[#1.5] 1h[120#4:1]' },
  { title: 'Touch', body: 'A1–A8 B1–B8 C D1–D8 E1–E8，Touch Hold Ch[4:1]，煙火 f' },
  { title: 'Slide 形狀', body: '- ^ < > v V p q pp qq s z w' },
  { title: 'Slide 長度', body: '[4:1] [#1.5] [160#8:1] [等待##移動]' },
  { title: 'Slide 組合', body: '連續 1-3-5[4:1]、接續 1-3[4:1]-5[4:1]、同頭 *、無頭 ? !' },
  { title: '檔案', body: '可直接貼 maidata.txt，自動取難度最高的 &inote_n' },
  { title: '上限', body: '10000 個 Notes、3600 秒；超出計算預算會回報 search_limit' },
];

export interface ConfigIssue {
  field: string;
  message: string;
}

/**
 * 參數欄位的合法範圍，與 src/model.rs SolverConfig::validate()、
 * src/scoring.rs PreferenceConfig::validate() 及 src/scoring_v3.rs PreferenceConfigV3::validate()
 * 一致（含端點）。V2 與 V3 同名的 homePreference／travelComfort／handoverWillingness 範圍相同。
 */
export const CONFIG_RANGE = {
  beamWidth: { min: 1, max: 256 },
  topK: { min: 1, max: 5 },
  checkpointSeconds: { min: 0.02, max: 0.2 },
  contactSeconds: { min: 0.001, max: 1 },
  handoverSeconds: { min: 0.001, max: 0.2 },
  handoverCooldown: { min: 0.001, max: 10 },
  slidePickupSeconds: { min: 0, max: 2 },
  glideDistance: { min: 0, max: 2 },
  palmRadius: { min: 0, max: 1 },
  palmFallbackRadius: { min: 0, max: 1 },
  preparationSeconds: { min: 0.01, max: 10 },
  repetitionSeconds: { min: 0.001, max: 10 },
  homePreference: { min: 0, max: 100 },
  travelComfort: { min: 1, max: 200 },
  jackTolerance: { min: 0, max: 100 },
  handoverWillingness: { min: 0, max: 100 },
  firstSeconds: { min: 0, max: 120 },
} as const;

/** 錯誤清單上顯示的欄位名稱。 */
export const FIELD_LABEL: Record<string, string> = {
  beamWidth: '搜尋寬度',
  topK: '保留候選方案數',
  checkpointSeconds: '搜尋取樣間隔',
  contactSeconds: '敲擊接觸時間',
  handoverSeconds: '換手重疊時間',
  handoverCooldown: '兩次換手最短間隔',
  slidePickupSeconds: 'Slide 最晚接上時間',
  glideDistance: '相鄰連擊滑移距離',
  palmRadius: '手掌半徑',
  palmFallbackRadius: '備用手掌半徑',
  preparationSeconds: '開始前預備時間',
  repetitionSeconds: '同手連打判定間隔',
  homePreference: '左右分工傾向',
  travelComfort: '快速移動容忍',
  jackTolerance: '同點連打容忍',
  handoverWillingness: 'Slide 換手意願',
  firstSeconds: '起始秒數',
};

/** 草稿中哪些欄位屬於進階區；有錯誤時自動展開。 */
export const ADVANCED_FIELDS = new Set<string>([
  'beamWidth',
  'topK',
  'checkpointSeconds',
  'contactSeconds',
  'handoverSeconds',
  'handoverCooldown',
  'slidePickupSeconds',
  'glideDistance',
  'palmRadius',
  'palmFallbackRadius',
  'preparationSeconds',
  'repetitionSeconds',
  'firstSeconds',
]);

function outside(value: number, range: { min: number; max: number }): boolean {
  return !Number.isFinite(value) || value < range.min || value > range.max;
}

/**
 * 對應 Rust 的驗證，先在前端提示，實際仍由 Rust 判定。
 * 只檢查這次評分方式會送出的欄位；另一版保存在草稿裡的值不影響送出。
 */
export function validateConfig(config: ConfigDraft, firstSeconds: number): ConfigIssue[] {
  const issues: ConfigIssue[] = [];
  const R = CONFIG_RANGE;
  const positives: [string, number][] = [
    ['checkpointSeconds', config.checkpointSeconds],
    ['contactSeconds', config.contactSeconds],
    ['handoverSeconds', config.handoverSeconds],
    ['handoverCooldown', config.handoverCooldown],
    ['preparationSeconds', config.preparationSeconds],
    ['repetitionSeconds', config.repetitionSeconds],
  ];
  for (const [field, value] of positives) {
    if (!Number.isFinite(value) || value <= 0) {
      issues.push({ field, message: '時間與速度參數必須為有限正數' });
    }
  }
  if (!Number.isInteger(config.beamWidth) || config.beamWidth < 1 || config.beamWidth > 256) {
    issues.push({ field: 'beamWidth', message: '搜尋寬度必須是 1–256 的整數' });
  }
  if (!Number.isInteger(config.topK) || config.topK < 1 || config.topK > 5) {
    issues.push({ field: 'topK', message: '候選數必須是 1–5 的整數' });
  }
  if (config.topK > config.beamWidth) {
    issues.push({ field: 'topK', message: '候選數不可大於搜尋寬度' });
  }
  if (config.checkpointSeconds < 0.02 || config.checkpointSeconds > 0.2) {
    issues.push({ field: 'checkpointSeconds', message: '搜尋取樣間隔必須是 0.02–0.2 秒' });
  }
  if (config.handoverSeconds > config.checkpointSeconds) {
    issues.push({ field: 'handoverSeconds', message: '交接重疊不可超過搜尋取樣間隔' });
  }
  if (
    !Number.isFinite(config.slidePickupSeconds) ||
    config.slidePickupSeconds < 0 ||
    config.slidePickupSeconds > 2
  ) {
    issues.push({ field: 'slidePickupSeconds', message: 'Slide 最晚接上時間必須是 0–2 秒' });
  }
  if (
    !Number.isFinite(config.glideDistance) ||
    config.glideDistance < 0 ||
    config.glideDistance > 2
  ) {
    issues.push({ field: 'glideDistance', message: '滑移距離必須是 0–2' });
  }
  if (!Number.isFinite(config.palmRadius) || config.palmRadius < 0 || config.palmRadius > 1) {
    issues.push({ field: 'palmRadius', message: '手掌半徑必須是 0–1；0 表示關閉手掌覆蓋' });
  }
  if (outside(config.palmFallbackRadius, CONFIG_RANGE.palmFallbackRadius)) {
    issues.push({ field: 'palmFallbackRadius', message: '備用手掌半徑必須是 0–1' });
  }
  if (config.preparationSeconds > 10) {
    issues.push({ field: 'preparationSeconds', message: '預備時間最多 10 秒' });
  }
  const first = (field: string) => issues.some((issue) => issue.field === field);
  if (!first('contactSeconds') && outside(config.contactSeconds, R.contactSeconds)) {
    issues.push({ field: 'contactSeconds', message: '接觸時間必須是 0.001–1 秒' });
  }
  if (!first('repetitionSeconds') && outside(config.repetitionSeconds, R.repetitionSeconds)) {
    issues.push({ field: 'repetitionSeconds', message: '連打判定間隔必須是 0.001–10 秒' });
  }
  if (!first('preparationSeconds') && outside(config.preparationSeconds, R.preparationSeconds)) {
    issues.push({ field: 'preparationSeconds', message: '預備時間必須是 0.01–10 秒' });
  }
  if (!first('handoverSeconds') && outside(config.handoverSeconds, R.handoverSeconds)) {
    issues.push({ field: 'handoverSeconds', message: '換手重疊時間必須是 0.001–0.2 秒' });
  }
  if (
    !first('handoverCooldown') &&
    (!Number.isFinite(config.handoverCooldown) ||
      config.handoverCooldown < config.handoverSeconds ||
      config.handoverCooldown > 10)
  ) {
    issues.push({ field: 'handoverCooldown', message: '換手最短間隔必須介於換手重疊時間與 10 秒之間' });
  }
  // 欄位名稱用 wire 名稱回報；數值存在 config.v3。
  for (const key of V3_PREFERENCE_KEYS) {
    const range = R[key];
    if (outside(config.v3[key], range)) {
      issues.push({ field: key, message: `必須是 ${range.min}–${range.max} 的有限數值` });
    }
  }
  if (outside(firstSeconds, R.firstSeconds)) {
    issues.push({ field: 'firstSeconds', message: '起始秒數必須是 0–120 秒' });
  }
  return issues;
}

/** 比較兩份已投影的設定（含 scoringModel 與欄位集合）。 */
export function configEquals(a: SolverConfig, b: SolverConfig): boolean {
  const left = a as unknown as Record<string, unknown>;
  const right = b as unknown as Record<string, unknown>;
  if (left.scoringModel !== right.scoringModel) return false;
  const keys = new Set([...Object.keys(left), ...Object.keys(right)]);
  keys.delete('scoringModel');
  for (const key of keys) {
    if (left[key] !== right[key]) return false;
  }
  return true;
}

export function cloneDraft(draft: ConfigDraft): ConfigDraft {
  return { ...draft, v3: { ...draft.v3 } };
}
