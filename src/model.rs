use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}
impl Point {
    pub fn distance(self, other: Self) -> f64 {
        (self.x - other.x).hypot(self.y - other.y)
    }
    pub fn lerp(self, other: Self, u: f64) -> Self {
        Self {
            x: self.x + (other.x - self.x) * u,
            y: self.y + (other.y - self.y) * u,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceSpan {
    pub start: usize,
    pub end: usize,
    pub line: usize,
    pub column: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostic {
    pub code: String,
    pub message: String,
    pub severity: String,
    pub source_span: Option<Box<SourceSpan>>,
    pub note_ids: Vec<String>,
    pub time_seconds: Option<f64>,
}
impl Diagnostic {
    pub fn plain(code: &str, message: String) -> Self {
        Self {
            code: code.into(),
            message,
            severity: "error".into(),
            source_span: None,
            note_ids: vec![],
            time_seconds: None,
        }
    }
    pub fn info(code: &str, message: String) -> Self {
        Self {
            severity: "info".into(),
            ..Self::plain(code, message)
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PathSample {
    pub u: f64,
    pub x: f64,
    pub y: f64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SlidePath {
    pub id: String,
    /// 形狀符號，連續寫法會接起來（例如 `-^`）。純顯示用，不影響求解。
    pub shape: String,
    pub start_button: u8,
    pub end_button: u8,
    pub samples: Vec<PathSample>,
    /// Wifi 的兩條側線；其餘形狀為空。V1/V2 雙手以中央＋側線的中點及另一側線同步追蹤；
    /// V3 依三條判定佇列分工（見 branch_judge_areas）。
    pub branches: Vec<Vec<PathSample>>,
    /// 引導星星進入最後一個判定區時的弧長比例 u（Slide 尾判的正解位置）。
    pub judge_progress: f64,
    /// 依序要通過的判定區（MajdataPlay 判定佇列）；WiFi 為中央那條。
    #[serde(default)]
    pub judge_areas: Vec<JudgeArea>,
    /// WiFi 兩條側線的判定佇列，順序與 branches 相同；其餘形狀為空。
    #[serde(default)]
    pub branch_judge_areas: Vec<Vec<JudgeArea>>,
    /// V3 求解器內部用的手部路線，不輸出。
    #[serde(skip)]
    pub hand_routes: HandRoutes,
}
impl SlidePath {
    pub fn at(&self, u: f64) -> Point {
        sample_at(&self.samples, u)
    }
}

/// 弧長參數化折線在 u 的位置。
pub fn sample_at(samples: &[PathSample], u: f64) -> Point {
    let u = u.clamp(0.0, 1.0);
    let i = samples
        .partition_point(|p| p.u < u)
        .clamp(1, samples.len() - 1);
    let (a, b) = (&samples[i - 1], &samples[i]);
    let span = b.u - a.u;
    let t = if span > 0.0 { (u - a.u) / span } else { 1.0 };
    Point { x: a.x, y: a.y }.lerp(Point { x: b.x, y: b.y }, t.clamp(0.0, 1.0))
}

/// Slide 的一個判定區。依 MajdataPlay 規則：碰到其中任一個感應區就算碰到；
/// 目前的判定區還沒碰到時，碰到下一個判定區可直接跳過它（skippable）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JudgeArea {
    /// 感應區名稱，例如 A1、B8、C。
    pub sensors: Vec<String>,
    pub skippable: bool,
}

/// V3 求解器依判定區抄近算出的手部路線（弧長參數化，u 0→1 對應接上到完成）。
#[derive(Clone, Debug, Default)]
pub struct HandRoutes {
    /// 與另一條同時 Slide 由同一隻手張開覆蓋：(對方音符索引, 共用路線)。
    pub bundles: Vec<(usize, Vec<PathSample>)>,
    /// WiFi：[side] 為中央＋該側線同一手覆蓋的路線；None 表示這種分工不可行。
    pub wifi_pair: [Option<Vec<PathSample>>; 2],
    /// WiFi：[side] 為該側線單獨一手的路線。
    pub wifi_single: [Option<Vec<PathSample>>; 2],
    /// WiFi：單手張開同時覆蓋三條線。
    pub wifi_all: Option<Vec<PathSample>>,
    /// WiFi：等速單手張開會太早碰完（wifi_all 做不到）時，前段放慢、讓三條都在正解區間內完成的
    /// 路線。平常不用，見求解器的 State::rescue。
    pub wifi_all_slow: Option<Vec<PathSample>>,
    /// 星星與這條重疊的其他 Slide（音符索引）：這條出發時對方的星星就在起點，之後兩顆重合到
    /// 其中一條結束。正準時追著對方的手順著畫下去，就同時畫過這條。
    pub carriers: Vec<usize>,
    /// 判定佇列和這條相同、較晚出發的其他 Slide（音符索引）：手照常畫那一條時會依序碰到這條
    /// 剩下的判定區，而且在這條的 Critical Perfect 區間內碰到最後一區。這條在那一條出發前
    /// 放開，就由那一筆一起畫完。
    pub sweepers: Vec<usize>,
    /// 手畫這條就一起畫完、自己不必派手的其他 Slide（音符索引），見 tracking::following。
    pub followers: Vec<usize>,
    /// followers 的反向：這條跟著哪一條畫。
    pub follows: Option<usize>,
    /// 手準時追著對方的星星畫，順路就碰完這條的每個判定區的其他 Slide：(音符索引, 這條完成的
    /// 時刻)。平常不用，見求解器的 State::rescue。
    pub absorbers: Vec<(usize, f64)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub id: String,
    /// 跨版本穩定的定位鍵：`時間(秒, 3 位小數)|種類|位置`，同鍵重複時加 `#2`、`#3`。
    /// 真人標註以此對應音符，解析器改版造成 id 位移時也不會錯位。
    #[serde(default)]
    pub key: String,
    /// tap / hold / slide / touch / touchHold
    pub kind: String,
    /// 按鍵或 Touch 區編號 1–8；Touch C 區為 0。
    pub button: u8,
    /// Touch 區代號 A–E；按鍵音符為 None。
    pub touch_area: Option<String>,
    pub time_seconds: f64,
    pub end_seconds: f64,
    pub position: Point,
    pub path_id: Option<String>,
    pub motion_start: Option<f64>,
    pub motion_end: Option<f64>,
    /// Slide 是否有起點觸碰；`?` `!` 與 `*` 的第二條之後為 false。
    pub has_head: bool,
    /// 從譜面開頭數第幾拍（依當時的 BPM 累計）。給分組對齊拍點用，不輸出。
    #[serde(skip)]
    pub beat: f64,
    pub modifiers: Modifiers,
    pub source_span: SourceSpan,
}

/// simai 可指名的 Touch 落點。C1/C2 在本 Demo 共用中央 C 落點。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TouchSensor {
    pub area: String,
    pub index: u8,
    pub position: Point,
}

/// simai 修飾語。這些只影響判定與外觀，不改變本 Demo 的手部動作模型。
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Modifiers {
    /// `b` Break
    pub break_note: bool,
    /// `x` EX
    pub ex: bool,
    /// `$` 強制星形；`$$` 為旋轉星形
    pub star: bool,
    pub spin_star: bool,
    /// `f` Touch 煙火
    pub fireworks: bool,
    /// Slide 本體的 `b`
    pub break_slide: bool,
    /// Slide 本體的 `x`
    pub ex_slide: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Chart {
    pub duration_seconds: f64,
    pub notes: Vec<Note>,
    pub paths: Vec<SlidePath>,
    /// 盤面上可標示的 Touch 落點，與音符的 position 共用 Rust 幾何。
    pub touch_sensors: Vec<TouchSensor>,
}

#[derive(Clone, Debug)]
pub struct SolverConfig {
    pub scoring_model: String,
    pub home_preference: f64,
    pub travel_comfort: f64,
    pub repeat_tolerance: f64,
    pub jack_tolerance: f64,
    pub handover_willingness: f64,
    pub beam_width: usize,
    pub top_k: usize,
    pub allow_handover: bool,
    pub checkpoint_seconds: f64,
    pub contact_seconds: f64,
    pub handover_seconds: f64,
    pub handover_cooldown: f64,
    /// 手最晚可以比星星晚多久才接上軌道；接上後仍須在原定終點前走完整條路徑。
    pub slide_pickup_seconds: f64,
    /// 同一隻手連續兩次接觸相距在此以內時，視為不抬手的連續滑移：
    /// 手從前一顆的判定時間等速滑到下一顆，不停留、不算重新擊打。0 表示關閉。
    pub glide_distance: f64,
    /// 手掌圓形近似的半徑，盤面半徑為 1；0 表示關閉同時 Touch 覆蓋。
    pub palm_radius: f64,
    /// 備用手掌半徑：用 palm_radius 整首找不到方案時，才改用這個半徑重試（例如開頭雙手拍滿
    /// Touch 的寫法）。不大於 palm_radius，或 palm_radius 為 0（關閉手掌覆蓋）時不重試。
    pub palm_fallback_radius: f64,
    /// V3：Slide 依判定佇列抄近（可跳區、進最後判定區就算完成）。預設 false：
    /// 手沿星星路徑畫到終點，偷懶只靠手掌範圍同時覆蓋多條 Slide 或順手點到 Tap。
    pub slide_shortcut: bool,
    /// Hold／Touch Hold 可以提早放手：結尾 12 幀不檢查按壓、總長不超過頭尾不檢查區間的
    /// 短 Hold 只看頭判。預設 false：一律按到結尾（真人標註裡提早放手去接別的音符很少見）。
    pub hold_early_release: bool,
    /// V3：快速等距的階梯由起步那一側的手一路刷完（stairFlow：那隻手接著打下一格時不收
    /// 鍵位歸屬與進入另一半的成本，權重 1、每步 0.10 秒內，見 `scoring_v3::TuningV3::stair_flow`）。
    /// 預設 false；App 的參數頁預設打開（2026-11-07 使用者決定）。
    pub stair_flow: bool,
    /// V3 限定：以 Temoto 模型修正手順（TemotoAI-1 學玩家手元影片的打法，TemotoAI-2 學手標譜面，TemotoAI-3 再看整首的形狀前後一起選）；None 為純 V3。
    pub ml_model: Option<String>,
    /// V3 限定：改用調過權重的 V3（`v3.1`、`v3.2`、`v4`、`v4.1`、`v4.3`，見 `scoring_v3::V3_VARIANTS`）；None 為原始 V3。
    /// Temoto 模型自帶基座權重，兩者不能同時指定。
    pub v3_variant: Option<String>,
    pub preparation_seconds: f64,
    pub speed_reference: f64,
    pub repetition_seconds: f64,
    pub distance_weight: f64,
    pub speed_weight: f64,
    pub side_weight: f64,
    pub cross_weight: f64,
    pub repetition_weight: f64,
    pub handover_weight: f64,
}
#[derive(Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct SolverConfigWire {
    scoring_model: String,
    home_preference: f64,
    travel_comfort: f64,
    repeat_tolerance: f64,
    jack_tolerance: f64,
    handover_willingness: f64,
    beam_width: usize,
    top_k: usize,
    allow_handover: bool,
    checkpoint_seconds: f64,
    contact_seconds: f64,
    handover_seconds: f64,
    handover_cooldown: f64,
    slide_pickup_seconds: f64,
    glide_distance: f64,
    palm_radius: f64,
    palm_fallback_radius: f64,
    slide_shortcut: bool,
    hold_early_release: bool,
    stair_flow: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    ml_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    v3_variant: Option<String>,
    preparation_seconds: f64,
    speed_reference: f64,
    repetition_seconds: f64,
    distance_weight: f64,
    speed_weight: f64,
    side_weight: f64,
    cross_weight: f64,
    repetition_weight: f64,
    handover_weight: f64,
}
impl Default for SolverConfigWire {
    fn default() -> Self {
        Self::from(&SolverConfig::default())
    }
}
impl From<&SolverConfig> for SolverConfigWire {
    fn from(c: &SolverConfig) -> Self {
        Self {
            scoring_model: c.scoring_model.clone(),
            home_preference: c.home_preference,
            travel_comfort: c.travel_comfort,
            repeat_tolerance: c.repeat_tolerance,
            jack_tolerance: c.jack_tolerance,
            handover_willingness: c.handover_willingness,
            beam_width: c.beam_width,
            top_k: c.top_k,
            allow_handover: c.allow_handover,
            checkpoint_seconds: c.checkpoint_seconds,
            contact_seconds: c.contact_seconds,
            handover_seconds: c.handover_seconds,
            handover_cooldown: c.handover_cooldown,
            slide_pickup_seconds: c.slide_pickup_seconds,
            glide_distance: c.glide_distance,
            palm_radius: c.palm_radius,
            palm_fallback_radius: c.palm_fallback_radius,
            slide_shortcut: c.slide_shortcut,
            hold_early_release: c.hold_early_release,
            stair_flow: c.stair_flow,
            ml_model: c.ml_model.clone(),
            v3_variant: c.v3_variant.clone(),
            preparation_seconds: c.preparation_seconds,
            speed_reference: c.speed_reference,
            repetition_seconds: c.repetition_seconds,
            distance_weight: c.distance_weight,
            speed_weight: c.speed_weight,
            side_weight: c.side_weight,
            cross_weight: c.cross_weight,
            repetition_weight: c.repetition_weight,
            handover_weight: c.handover_weight,
        }
    }
}
impl From<SolverConfigWire> for SolverConfig {
    fn from(c: SolverConfigWire) -> Self {
        Self {
            scoring_model: c.scoring_model,
            home_preference: c.home_preference,
            travel_comfort: c.travel_comfort,
            repeat_tolerance: c.repeat_tolerance,
            jack_tolerance: c.jack_tolerance,
            handover_willingness: c.handover_willingness,
            beam_width: c.beam_width,
            top_k: c.top_k,
            allow_handover: c.allow_handover,
            checkpoint_seconds: c.checkpoint_seconds,
            contact_seconds: c.contact_seconds,
            handover_seconds: c.handover_seconds,
            handover_cooldown: c.handover_cooldown,
            slide_pickup_seconds: c.slide_pickup_seconds,
            glide_distance: c.glide_distance,
            palm_radius: c.palm_radius,
            palm_fallback_radius: c.palm_fallback_radius,
            slide_shortcut: c.slide_shortcut,
            hold_early_release: c.hold_early_release,
            stair_flow: c.stair_flow,
            ml_model: c.ml_model,
            v3_variant: c.v3_variant,
            preparation_seconds: c.preparation_seconds,
            speed_reference: c.speed_reference,
            repetition_seconds: c.repetition_seconds,
            distance_weight: c.distance_weight,
            speed_weight: c.speed_weight,
            side_weight: c.side_weight,
            cross_weight: c.cross_weight,
            repetition_weight: c.repetition_weight,
            handover_weight: c.handover_weight,
        }
    }
}

const LEGACY_KEYS: [&str; 7] = [
    "distanceWeight",
    "speedWeight",
    "sideWeight",
    "crossWeight",
    "repetitionWeight",
    "handoverWeight",
    "speedReference",
];
const V2_KEYS: [&str; 4] = [
    "homePreference",
    "travelComfort",
    "repeatTolerance",
    "handoverWillingness",
];
impl<'de> Deserialize<'de> for SolverConfig {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut value = serde_json::Value::deserialize(deserializer)?;
        let model = value
            .get("scoringModel")
            .and_then(|v| v.as_str())
            .unwrap_or("legacy-v1");
        if !matches!(model, "legacy-v1" | "hand-affinity-v2" | "human-motion-v3") {
            return Err(serde::de::Error::custom("未知 scoringModel"));
        }
        let forbidden: Vec<&str> = match model {
            "human-motion-v3" => LEGACY_KEYS.into_iter().chain(["repeatTolerance"]).collect(),
            "hand-affinity-v2" => LEGACY_KEYS
                .into_iter()
                .chain([
                    "jackTolerance",
                    "slideShortcut",
                    "stairFlow",
                    "mlModel",
                    "v3Variant",
                ])
                .collect(),
            _ => V2_KEYS
                .into_iter()
                .chain([
                    "jackTolerance",
                    "slideShortcut",
                    "stairFlow",
                    "mlModel",
                    "v3Variant",
                ])
                .collect(),
        };
        if let Some(key) = forbidden.iter().find(|key| value.get(**key).is_some()) {
            return Err(serde::de::Error::custom(format!(
                "{model} 不接受 {key}，請勿混用版本參數"
            )));
        }
        if model == "human-motion-v3" {
            let map = value
                .as_object_mut()
                .ok_or_else(|| serde::de::Error::custom("設定需為物件"))?;
            map.entry("homePreference").or_insert(60.0.into());
            map.entry("travelComfort").or_insert(5.2.into());
        }
        serde_json::from_value::<SolverConfigWire>(value)
            .map(Self::from)
            .map_err(serde::de::Error::custom)
    }
}
impl Serialize for SolverConfig {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut value = serde_json::to_value(SolverConfigWire::from(self))
            .map_err(serde::ser::Error::custom)?;
        let map = value.as_object_mut().unwrap();
        if !self.is_v3() {
            map.remove("slideShortcut");
            map.remove("stairFlow");
        }
        if !self.is_legacy() {
            map.remove(if self.is_v3() {
                "repeatTolerance"
            } else {
                "jackTolerance"
            });
            for key in LEGACY_KEYS {
                map.remove(key);
            }
        } else {
            for key in V2_KEYS {
                map.remove(key);
            }
            map.remove("scoringModel");
            map.remove("jackTolerance");
        }
        value.serialize(serializer)
    }
}
impl Default for SolverConfig {
    fn default() -> Self {
        Self {
            scoring_model: "legacy-v1".into(),
            home_preference: 80.0,
            travel_comfort: 30.0,
            repeat_tolerance: 60.0,
            jack_tolerance: 60.0,
            handover_willingness: 40.0,
            beam_width: 128,
            top_k: 3,
            allow_handover: true,
            checkpoint_seconds: 0.05,
            contact_seconds: 0.03,
            handover_seconds: 0.04,
            handover_cooldown: 0.2,
            slide_pickup_seconds: 0.12,
            glide_distance: 0.8,
            palm_radius: 0.5,
            palm_fallback_radius: 0.7,
            slide_shortcut: false,
            hold_early_release: false,
            stair_flow: false,
            ml_model: None,
            v3_variant: None,
            preparation_seconds: 1.0,
            speed_reference: 4.0,
            repetition_seconds: 0.15,
            distance_weight: 1.0,
            speed_weight: 1.0,
            side_weight: 1.0,
            cross_weight: 1.0,
            repetition_weight: 1.0,
            handover_weight: 1.0,
        }
    }
}
impl SolverConfig {
    pub fn v3() -> Self {
        Self {
            scoring_model: crate::scoring_v3::SCORING_MODEL_V3.into(),
            home_preference: 60.0,
            travel_comfort: 5.2,
            ..Self::default()
        }
    }
    pub fn is_v3(&self) -> bool {
        self.scoring_model == crate::scoring_v3::SCORING_MODEL_V3
    }
    pub fn is_legacy(&self) -> bool {
        self.scoring_model == "legacy-v1"
    }
    pub fn preferences_v3(&self) -> crate::scoring_v3::PreferenceConfigV3 {
        crate::scoring_v3::PreferenceConfigV3 {
            home_preference: self.home_preference,
            travel_comfort: self.travel_comfort,
            jack_tolerance: self.jack_tolerance,
            handover_willingness: self.handover_willingness,
        }
    }

    pub fn v2() -> Self {
        Self {
            scoring_model: crate::scoring::SCORING_MODEL.into(),
            ..Self::default()
        }
    }
    pub fn is_v2(&self) -> bool {
        self.scoring_model == crate::scoring::SCORING_MODEL
    }
    pub fn preferences(&self) -> crate::scoring::PreferenceConfig {
        crate::scoring::PreferenceConfig {
            home_preference: self.home_preference,
            travel_comfort: self.travel_comfort,
            repeat_tolerance: self.repeat_tolerance,
            handover_willingness: self.handover_willingness,
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        if !matches!(
            self.scoring_model.as_str(),
            "legacy-v1" | "hand-affinity-v2" | "human-motion-v3"
        ) {
            return Err("未知 scoringModel".into());
        }
        if self.slide_shortcut && !self.is_v3() {
            return Err("slideShortcut 只適用 human-motion-v3".into());
        }
        if self.stair_flow && !self.is_v3() {
            return Err("stairFlow 只適用 human-motion-v3".into());
        }
        if let Some(id) = &self.ml_model {
            if !self.is_v3() {
                return Err("mlModel 只適用 human-motion-v3".into());
            }
            if !crate::temoto::MODEL_IDS.contains(&id.as_str()) {
                return Err(format!("未知 mlModel：{id}"));
            }
        }
        if let Some(id) = &self.v3_variant {
            if !self.is_v3() {
                return Err("v3Variant 只適用 human-motion-v3".into());
            }
            if !crate::scoring_v3::V3_VARIANTS.contains(&id.as_str()) {
                return Err(format!("未知 v3Variant：{id}"));
            }
            if self.ml_model.is_some() {
                return Err("Temoto 模型自帶基座權重，不能和 v3Variant 同時指定".into());
            }
        }
        if !self.is_legacy() {
            if self.is_v3() {
                self.preferences_v3().validate()?;
            } else {
                self.preferences().validate()?;
            }
            if [
                self.distance_weight,
                self.speed_weight,
                self.side_weight,
                self.cross_weight,
                self.repetition_weight,
                self.handover_weight,
            ]
            .iter()
            .any(|v| *v != 1.0)
                || self.speed_reference != 4.0
            {
                return Err("V2/V3 不接受 Legacy 權重".into());
            }
        }
        let values = [
            self.checkpoint_seconds,
            self.contact_seconds,
            self.handover_seconds,
            self.handover_cooldown,
            self.preparation_seconds,
            self.speed_reference,
            self.repetition_seconds,
        ];
        if !self.slide_pickup_seconds.is_finite()
            || !(0.0..=2.0).contains(&self.slide_pickup_seconds)
        {
            return Err("Slide 最晚接上時間必須為 0–2 秒".into());
        }
        if !self.glide_distance.is_finite() || !(0.0..=2.0).contains(&self.glide_distance) {
            return Err("滑移距離必須為 0–2".into());
        }
        if !self.palm_radius.is_finite() || !(0.0..=1.0).contains(&self.palm_radius) {
            return Err("手掌半徑必須為 0–1；0 表示關閉".into());
        }
        if !self.palm_fallback_radius.is_finite()
            || !(0.0..=1.0).contains(&self.palm_fallback_radius)
        {
            return Err("備用手掌半徑必須為 0–1；不大於手掌半徑時不使用".into());
        }
        if values.iter().any(|v| !v.is_finite() || *v <= 0.0) {
            return Err("時間與速度參數必須為有限正數".into());
        }
        if !(1..=256).contains(&self.beam_width)
            || !(1..=5).contains(&self.top_k)
            || self.top_k > self.beam_width
        {
            return Err("beamWidth 必須為 1–256，topK 為 1–5 且不大於 beamWidth".into());
        }
        if !(0.02..=0.2).contains(&self.checkpoint_seconds)
            || self.handover_seconds > self.checkpoint_seconds
            || self.preparation_seconds > 10.0
        {
            return Err("checkpointSeconds 必須為 0.02–0.2；交接重疊不可超過 checkpoint；預備時間最多 10 秒".into());
        }
        if !(0.1..=100.0).contains(&self.speed_reference)
            || !(0.001..=1.0).contains(&self.contact_seconds)
            || !(0.001..=10.0).contains(&self.repetition_seconds)
            || !(0.01..=10.0).contains(&self.preparation_seconds)
            || !(0.001..=0.2).contains(&self.handover_seconds)
            || !(self.handover_seconds..=10.0).contains(&self.handover_cooldown)
        {
            return Err("速度參考須為 0.1–100、接觸時間 0.001–1 秒、連打間隔 0.001–10 秒、預備 0.01–10 秒、交接 0.001–0.2 秒，冷卻須介於交接時間與 10 秒".into());
        }
        if [
            self.distance_weight,
            self.speed_weight,
            self.side_weight,
            self.cross_weight,
            self.repetition_weight,
            self.handover_weight,
        ]
        .iter()
        .any(|v| !v.is_finite() || *v < 0.0 || *v > 100.0)
        {
            return Err("成本權重必須為 0–100 的有限數值".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalyzeRequest {
    pub request_id: String,
    pub source: String,
    #[serde(default)]
    pub first_seconds: f64,
    #[serde(default)]
    pub solver_config: SolverConfig,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalyzeResponse {
    pub schema_version: u32,
    pub request_id: String,
    pub status: String,
    pub diagnostics: Vec<Diagnostic>,
    pub chart: Option<Chart>,
    pub solutions: Vec<Solution>,
    /// 每一步換手的依據，標注頁的「動態預填」用；只有 TemotoAI-3 有，其他模型不輸出這個欄位。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hand_outlook: Option<crate::shape::HandOutlook>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Hand {
    L,
    R,
}
impl Hand {
    pub fn other(self) -> Self {
        match self {
            Self::L => Self::R,
            Self::R => Self::L,
        }
    }
    pub fn index(self) -> usize {
        if self == Self::L {
            0
        } else {
            1
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MotionSample {
    pub time_seconds: f64,
    pub x: f64,
    pub y: f64,
}
impl MotionSample {
    pub fn new(t: f64, p: Point) -> Self {
        Self {
            time_seconds: t,
            x: p.x,
            y: p.y,
        }
    }
    pub fn point(&self) -> Point {
        Point {
            x: self.x,
            y: self.y,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MotionSegment {
    pub mode: String,
    pub note_id: Option<String>,
    pub start_seconds: f64,
    pub end_seconds: f64,
    pub samples: Vec<MotionSample>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Assignment {
    pub note_id: String,
    pub part: String,
    pub hand: Hand,
    pub start_seconds: f64,
    pub end_seconds: f64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Handover {
    pub note_id: String,
    pub from: Hand,
    pub to: Hand,
    pub start_seconds: f64,
    pub end_seconds: f64,
    /// 兩手在同一點碰頭並互換目的地。這種交接沒有重疊時間，兩條 Slide 會同時出現一筆。
    pub swap: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PalmPlacement {
    pub hand: Hand,
    pub center: Point,
    pub radius: f64,
    pub start_seconds: f64,
    pub end_seconds: f64,
    pub covered_note_ids: Vec<String>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CostBreakdown {
    pub distance: f64,
    pub speed: f64,
    pub side: f64,
    pub cross: f64,
    pub repetition: f64,
    pub handover: f64,
}
impl CostBreakdown {
    pub fn total(&self) -> f64 {
        self.distance + self.speed + self.side + self.cross + self.repetition + self.handover
    }
}
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Solution {
    pub id: String,
    #[serde(default)]
    pub total_cost: f64,
    #[serde(default)]
    pub cost_breakdown: CostBreakdown,
    pub score: Option<SolutionScore>,
    pub score_breakdown: Option<SolutionScoreBreakdown>,
    pub scoring_model: Option<String>,
    pub assignments: Vec<Assignment>,
    pub handovers: Vec<Handover>,
    pub palm_placements: Vec<PalmPlacement>,
    pub left_segments: Vec<MotionSegment>,
    pub right_segments: Vec<MotionSegment>,
    pub config_snapshot: SolverConfig,
    pub warnings: Vec<String>,
    /// 部分解略過、沒有指派手的音符部分；完整的方案為空（不輸出這個欄位）。
    #[serde(default)]
    pub skipped: Vec<SkippedPart>,
    /// 姿勢（身體、手肘、手掌方向）：解完之後從兩手軌跡推出來的顯示用資料，不影響分配與評分。
    /// 舊版存下來的結果沒有這個欄位。
    #[serde(default)]
    pub posture: Option<Posture>,
    /// 照平常的接法走不下去、放寬接法重走過的時間範圍（求解器內部用，不輸出）。
    #[serde(skip)]
    pub rescued: Vec<RescueSpan>,
}

/// 求解器補救一處走不下去的地方時，放寬接法的時間範圍與試到第幾級（見 solver 的 Rescue）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RescueSpan {
    pub from: f64,
    pub to: f64,
    pub level: usize,
}

/// 姿勢模型的輸出（src/posture.rs、docs/RULEBOOK.md §11）。座標與盤面相同（圓心 0,0、半徑 1、y 向下），
/// 角度是從正上方起、順時針為正的度數。只供顯示，參數是 Demo 假設，不是完整的人體模型。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Posture {
    /// 第一個取樣的時間；第 i 個取樣在 startSeconds + i × stepSeconds（最後一個不超過軌跡結尾）。
    pub start_seconds: f64,
    pub step_seconds: f64,
    /// 肩膀中心到單側肩膀的距離。肩膀連線跟著身體的朝向轉：
    /// 肩膀在 肩膀中心 ∓ shoulderHalf × (cos 朝向, sin 朝向)。
    pub shoulder_half: f64,
    /// 手肘軌道：以肩膀為圓心、這個長度為半徑的弧。
    pub upper_arm: f64,
    /// 手肘在軌道上的合法範圍：從身體的正前方（傾斜後）往身體外側轉的角度。
    pub elbow_min_degrees: f64,
    pub elbow_max_degrees: f64,
    /// 每個取樣一列：[肩膀中心 x, 肩膀中心 y, 身體朝向（面向圓心，靠左為正）,
    /// 左手肘 x, 左手肘 y, 左手掌角度, 右手肘 x, 右手肘 y, 右手掌角度]。
    pub samples: Vec<[f32; 9]>,
}

/// 模型本身在這裡走不下去（手被佔用、來不及移動等），部分解先略過、不指派手的音符部分。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkippedPart {
    pub note_id: String,
    /// contact：Tap／Hold／Touch 與星星頭的接觸；slide：Slide 的滑行。
    pub part: String,
    /// 走不下去的時刻（秒）；同一刻略過的幾顆是同一處。
    pub time_seconds: f64,
}

impl Serialize for Solution {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("id", &self.id)?;
        if let Some(score) = &self.score {
            map.serialize_entry("score", score)?;
            map.serialize_entry("scoreBreakdown", &self.score_breakdown)?;
            map.serialize_entry("scoringModel", &self.scoring_model)?;
        } else {
            map.serialize_entry("totalCost", &self.total_cost)?;
            map.serialize_entry("costBreakdown", &self.cost_breakdown)?;
        }
        map.serialize_entry("assignments", &self.assignments)?;
        map.serialize_entry("handovers", &self.handovers)?;
        map.serialize_entry("palmPlacements", &self.palm_placements)?;
        map.serialize_entry("leftSegments", &self.left_segments)?;
        map.serialize_entry("rightSegments", &self.right_segments)?;
        map.serialize_entry("configSnapshot", &self.config_snapshot)?;
        map.serialize_entry("warnings", &self.warnings)?;
        if !self.skipped.is_empty() {
            map.serialize_entry("skipped", &self.skipped)?;
        }
        if let Some(posture) = &self.posture {
            map.serialize_entry("posture", posture)?;
        }
        map.end()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SolutionScore {
    V2(crate::scoring::Score),
    V3(crate::scoring_v3::ScoreV3),
}
impl SolutionScore {
    pub fn as_v2(&self) -> Option<&crate::scoring::Score> {
        if let Self::V2(v) = self {
            Some(v)
        } else {
            None
        }
    }
    pub fn as_v3(&self) -> Option<&crate::scoring_v3::ScoreV3> {
        if let Self::V3(v) = self {
            Some(v)
        } else {
            None
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SolutionScoreBreakdown {
    V2(crate::scoring::ScoreBreakdown),
    V3(crate::scoring_v3::ScoreBreakdownV3),
}
impl SolutionScoreBreakdown {
    pub fn as_v2(&self) -> Option<&crate::scoring::ScoreBreakdown> {
        if let Self::V2(v) = self {
            Some(v)
        } else {
            None
        }
    }
    pub fn as_v3(&self) -> Option<&crate::scoring_v3::ScoreBreakdownV3> {
        if let Self::V3(v) = self {
            Some(v)
        } else {
            None
        }
    }
}
