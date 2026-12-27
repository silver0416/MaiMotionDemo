//! 存下來的結果：一張譜的分析縮到幾十 KB，之後載入同一張譜不用重算（手順檔，見 docs/CONTRACT.md）。
//!
//! 佔空間的是兩樣：
//! - 兩手路徑的取樣點：時間取到 0.01 毫秒、座標取到萬分之一（盤面半徑是 1），只記和前一點的差。音符本身的
//!   時間照譜面還原，敲擊和音符仍然完全對得上。姿勢可以從兩手的路徑重算，不存。
//! - 模型每一步的 64 個分數：換一種寫法（見 `StoredOutlook`），還原後一個都不差。

use crate::model::*;
use crate::posture::compute_posture;
use crate::shape::{HandOutlook, COMBOS, MEMORY};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashMap;

/// 一秒、一個盤面半徑各分成幾格。
const TICKS: f64 = 1e5;
const CELLS: f64 = 1e4;

/// 路徑每一段在做什麼、一筆指派是音符的哪個部分，各用一個字母。
const MODES: [(&str, char); 8] = [
    ("tap", 't'),
    ("hold", 'h'),
    ("palm", 'p'),
    ("slide", 's'),
    ("handover", 'x'),
    ("glide", 'g'),
    ("travel", 'v'),
    ("idle", 'i'),
];
const PARTS: [(&str, char); 4] = [
    ("head", 'h'),
    ("contact", 'c'),
    ("slide", 's'),
    ("group", 'g'),
];

/// 一張譜存下來的結果。音符都用在譜面裡的順序（從 0 數）表示。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredResult {
    /// 候選方案，照名次。
    pub solutions: Vec<StoredSolution>,
    /// 模型每一步的分數；只有 TemotoAI-3 有。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outlook: Option<StoredOutlook>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredSolution {
    pub score: Option<SolutionScore>,
    pub score_breakdown: Option<SolutionScoreBreakdown>,
    pub scoring_model: Option<String>,
    pub warnings: Vec<String>,
    pub assignments: StoredAssignments,
    pub handovers: Vec<Handover>,
    pub palm_placements: Vec<PalmPlacement>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<SkippedPart>,
    /// 求解時自己換掉的參數（例如備用的手掌半徑）；多半沒有。
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub config: Map<String, Value>,
    pub left: StoredTrack,
    pub right: StoredTrack,
}

/// 每一筆指派：哪顆音符的哪個部分（h 頭、c 接觸、s 滑行、g Touch Group）、哪隻手、起訖。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredAssignments {
    /// 第幾顆音符，和前一筆的差。
    pub note: Vec<i64>,
    pub part: String,
    pub hand: String,
    /// 開始時間（0.01 毫秒）和前一筆的差。
    pub start: Vec<i64>,
    pub length: Vec<i64>,
}

/// 一隻手從頭到尾的路徑，分成一段一段。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredTrack {
    /// 每一段在做什麼：t 敲、h 按住、p 手掌、s 滑星、x 換手、g 刷過去、v 空中移動、i 停著。
    pub mode: String,
    /// 每一段是哪顆音符；沒有的是 -1。
    pub note: Vec<i64>,
    /// 每一段有幾個取樣點；第一點和最後一點就是這一段的起訖。
    pub points: Vec<usize>,
    /// 取樣點的時間（0.01 毫秒）與座標（萬分之一），各自和前一點的差。
    pub t: Vec<i64>,
    pub x: Vec<i64>,
    pub y: Vec<i64>,
}

/// `HandOutlook`。一步的 64 個分數是前 6 步各種左右組合下的，彼此很像：換成平均和差來存，多半接近 0，
/// 壓縮後少四成多。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredOutlook {
    /// 每一步是第幾顆音符（和前一步的差）的哪個部分（h 接觸、t 滑行）。
    pub note: Vec<i64>,
    pub part: String,
    /// 每一步 64 個數字，見 `differences`；順序見 `order`，寫法見 `write_number`。
    pub scores: String,
    pub flip_at: f64,
}

const MISMATCH: &str = "存下來的結果和這份譜面對不起來";

/// 譜面內容的代號：音符的種類、位置、時間、拍點和滑星路線都相同就相同，和文字的寫法（換行、註解、標題）無關。
/// 手順檔靠它認出載入的是哪一張譜。
pub fn chart_key(chart: &Chart) -> String {
    // FNV-1a；標準函式庫的雜湊不保證每一版都一樣。
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut add = |bytes: &[u8]| {
        for &byte in bytes {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    };
    // 同一個時間用不同的寫法算出來，會差在最後幾位；譜面的時間很常剛好在一半，所以格線挪開一點。
    let grid = |v: f64| ((v * 1e4 + 0.3719).floor() as i64).to_le_bytes();
    let paths: HashMap<&str, &SlidePath> = chart.paths.iter().map(|p| (p.id.as_str(), p)).collect();
    for note in &chart.notes {
        add(note.kind.as_bytes());
        add(note.touch_area.as_deref().unwrap_or("-").as_bytes());
        let m = &note.modifiers;
        add(&[
            note.button,
            note.has_head.into(),
            m.break_note.into(),
            m.ex.into(),
        ]);
        for time in [
            Some(note.time_seconds),
            Some(note.end_seconds),
            note.motion_start,
            note.motion_end,
            Some(note.beat),
        ] {
            add(&grid(time.unwrap_or(-1.0)));
        }
        if let Some(path) = note.path_id.as_deref().and_then(|id| paths.get(id)) {
            for point in [0.25, 0.5, 0.75, 1.0].map(|u| path.at(u)) {
                add(&grid(point.x));
                add(&grid(point.y));
            }
        }
    }
    format!("{hash:016x}")
}

fn letter(table: &[(&str, char)], name: &str) -> Result<char, String> {
    let found = table.iter().find(|(known, _)| *known == name);
    found
        .map(|(_, c)| *c)
        .ok_or_else(|| format!("沒有這一種：{name}"))
}

fn name(table: &[(&str, char)], letter: char) -> Result<String, String> {
    let found = table.iter().find(|(_, known)| *known == letter);
    found
        .map(|(name, _)| (*name).into())
        .ok_or_else(|| MISMATCH.into())
}

fn tick(seconds: f64) -> i64 {
    (seconds * TICKS).round() as i64
}

/// 只記和前一個的差。
#[derive(Default)]
struct Delta(i64);
impl Delta {
    fn pack(&mut self, value: i64) -> i64 {
        value - std::mem::replace(&mut self.0, value)
    }
    fn unpack(&mut self, step: i64) -> i64 {
        self.0 += step;
        self.0
    }
}

fn times(note: &Note) -> impl Iterator<Item = f64> {
    let own = [
        Some(note.time_seconds),
        Some(note.end_seconds),
        note.motion_start,
        note.motion_end,
    ];
    own.into_iter().flatten()
}

/// 音符的時間照譜面還原，其他時間取到 0.01 毫秒。
struct Clock(HashMap<i64, f64>);
impl Clock {
    fn new(chart: &Chart) -> Self {
        let mut exact = HashMap::new();
        for time in chart.notes.iter().flat_map(times) {
            exact.entry(tick(time)).or_insert(time);
        }
        Self(exact)
    }
    /// 和這顆音符自己的時間同一格，就用它自己的（同一刻的幾顆，時間可能差在最後一位小數）。
    fn of(&self, note: &Note, at: i64) -> f64 {
        times(note)
            .find(|&time| tick(time) == at)
            .unwrap_or_else(|| self.at(at))
    }
    fn at(&self, tick: i64) -> f64 {
        self.0.get(&tick).copied().unwrap_or(tick as f64 / TICKS)
    }
}

impl StoredTrack {
    fn new(segments: &[MotionSegment], index: &HashMap<&str, usize>) -> Result<Self, String> {
        let mut out = Self::default();
        let [mut t, mut x, mut y] = [Delta::default(), Delta::default(), Delta::default()];
        for segment in segments {
            out.mode.push(letter(&MODES, &segment.mode)?);
            out.note.push(match &segment.note_id {
                Some(id) => *index.get(id.as_str()).ok_or(MISMATCH)? as i64,
                None => -1,
            });
            out.points.push(segment.samples.len());
            for sample in &segment.samples {
                out.t.push(t.pack(tick(sample.time_seconds)));
                out.x.push(x.pack((sample.x * CELLS).round() as i64));
                out.y.push(y.pack((sample.y * CELLS).round() as i64));
            }
        }
        Ok(out)
    }

    fn restore(&self, chart: &Chart, clock: &Clock) -> Result<Vec<MotionSegment>, String> {
        let total: usize = self.points.iter().sum();
        let segments = self.mode.chars().count();
        if [self.note.len(), self.points.len()] != [segments; 2]
            || [self.t.len(), self.x.len(), self.y.len()] != [total; 3]
        {
            return Err(MISMATCH.into());
        }
        let [mut t, mut x, mut y] = [Delta::default(), Delta::default(), Delta::default()];
        let mut at = 0;
        let mut out = Vec::with_capacity(segments);
        for ((mode, &note), &points) in self.mode.chars().zip(&self.note).zip(&self.points) {
            let samples: Vec<MotionSample> = (at..at + points)
                .map(|i| MotionSample {
                    time_seconds: clock.at(t.unpack(self.t[i])),
                    x: x.unpack(self.x[i]) as f64 / CELLS,
                    y: y.unpack(self.y[i]) as f64 / CELLS,
                })
                .collect();
            at += points;
            let (Some(first), Some(last)) = (samples.first(), samples.last()) else {
                return Err(MISMATCH.into());
            };
            out.push(MotionSegment {
                mode: name(&MODES, mode)?,
                note_id: if note < 0 {
                    None
                } else {
                    Some(note_at(chart, note)?.id.clone())
                },
                start_seconds: first.time_seconds,
                end_seconds: last.time_seconds,
                samples,
            });
        }
        Ok(out)
    }
}

/// 差的順序：牽涉的步數少的在前，越後面越接近 0。
fn order() -> [usize; COMBOS] {
    let mut order = std::array::from_fn(|k| k);
    order.sort_by_key(|k: &usize| (k.count_ones(), *k));
    order
}

/// 一次比對前面的一步：只差那一步左右手的兩個分數，換成平均（無條件捨去）和差。
fn differences(v: &mut [i32; COMBOS]) {
    for bit in 0..MEMORY {
        for i in (0..COMBOS).filter(|i| i >> bit & 1 == 0) {
            let (left, right) = (v[i], v[i | 1 << bit]);
            v[i | 1 << bit] = left - right;
            v[i] = right + ((left - right) >> 1);
        }
    }
}

/// `differences` 倒過來做。
fn undo_differences(v: &mut [i32; COMBOS]) {
    for bit in (0..MEMORY).rev() {
        for i in (0..COMBOS).filter(|i| i >> bit & 1 == 0) {
            let (mean, difference) = (v[i], v[i | 1 << bit]);
            v[i | 1 << bit] = mean - (difference >> 1);
            v[i] = v[i | 1 << bit] + difference;
        }
    }
}

/// 一個字代表 0–89：從 # 開始的 ASCII 字元，跳過 JSON 要跳脫的反斜線。
fn digit(d: u32) -> char {
    char::from(35 + d as u8 + u8::from(d >= 57))
}

fn undigit(c: char) -> Option<u32> {
    match u32::from(c) {
        c @ 35..=91 => Some(c - 35),
        c @ 93..=125 => Some(c - 36),
        _ => None,
    }
}

/// 0、-1、1、-2、2…… 依序是 0–89，一個數字一個字；放不下的寫成 ~ 加三個字。
fn write_number(out: &mut String, n: i32) {
    let z = (n << 1 ^ n >> 31) as u32;
    if z < 90 {
        out.push(digit(z));
    } else {
        out.extend(['~', digit(z / 8100), digit(z / 90 % 90), digit(z % 90)]);
    }
}

fn read_number(chars: &mut std::str::Chars) -> Option<i32> {
    let z = match chars.next()? {
        '~' => (0..3).try_fold(0, |z, _| Some(z * 90 + undigit(chars.next()?)?))?,
        c => undigit(c)?,
    };
    Some((z >> 1) as i32 ^ -((z & 1) as i32))
}

impl StoredOutlook {
    fn new(outlook: &HandOutlook, index: &HashMap<&str, usize>) -> Result<Self, String> {
        let mut out = Self {
            flip_at: outlook.flip_at,
            ..Self::default()
        };
        let mut last = Delta::default();
        for step in &outlook.steps {
            let (id, part) = step.split_once(':').ok_or(MISMATCH)?;
            out.note
                .push(last.pack(*index.get(id).ok_or(MISMATCH)? as i64));
            out.part.push(if part == "track" { 't' } else { 'h' });
        }
        let score = |hex: &[u8]| {
            u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16)
                .ok()
                .map(|b| i32::from(b as i8))
        };
        let scores: Vec<i32> = outlook
            .scores
            .as_bytes()
            .chunks(2)
            .map(score)
            .collect::<Option<_>>()
            .ok_or(MISMATCH)?;
        let order = order();
        for row in scores.chunks(COMBOS) {
            let mut row: [i32; COMBOS] = row.try_into().map_err(|_| MISMATCH)?;
            differences(&mut row);
            order
                .iter()
                .for_each(|&k| write_number(&mut out.scores, row[k]));
        }
        Ok(out)
    }

    fn restore(&self, chart: &Chart) -> Result<HandOutlook, String> {
        let mut last = Delta::default();
        let step = |(&note, part): (&i64, char)| {
            let id = &note_at(chart, last.unpack(note))?.id;
            Ok(format!(
                "{id}:{}",
                if part == 't' { "track" } else { "hand" }
            ))
        };
        let steps: Vec<String> = self
            .note
            .iter()
            .zip(self.part.chars())
            .map(step)
            .collect::<Result<_, String>>()?;
        let order = order();
        let mut numbers = self.scores.chars();
        let mut scores = String::with_capacity(steps.len() * COMBOS * 2);
        for _ in &steps {
            let mut row = [0; COMBOS];
            for k in order {
                row[k] = read_number(&mut numbers).ok_or(MISMATCH)?;
            }
            undo_differences(&mut row);
            row.iter()
                .for_each(|&v| scores += &format!("{:02x}", v as i8));
        }
        if numbers.next().is_some() || self.note.len() != steps.len() {
            return Err(MISMATCH.into());
        }
        Ok(HandOutlook {
            steps,
            scores,
            flip_at: self.flip_at,
        })
    }
}

fn fields(config: &SolverConfig) -> Result<Map<String, Value>, String> {
    match serde_json::to_value(config) {
        Ok(Value::Object(fields)) => Ok(fields),
        _ => Err(MISMATCH.into()),
    }
}

/// `used` 和 `config` 不同的欄位；`used` 沒有的欄位記成 null。
fn differences_from(
    config: &SolverConfig,
    used: &SolverConfig,
) -> Result<Map<String, Value>, String> {
    let (config, mut used) = (fields(config)?, fields(used)?);
    for name in config.keys() {
        used.entry(name.clone()).or_insert(Value::Null);
    }
    used.retain(|name, value| config.get(name) != Some(value));
    Ok(used)
}

fn note_at(chart: &Chart, index: i64) -> Result<&Note, String> {
    let note = usize::try_from(index).ok().and_then(|i| chart.notes.get(i));
    note.ok_or_else(|| MISMATCH.into())
}

impl StoredResult {
    /// 把一次分析的方案與依據縮起來；`config` 是送出去的參數。
    pub fn new(
        chart: &Chart,
        config: &SolverConfig,
        solutions: &[Solution],
        outlook: Option<&HandOutlook>,
    ) -> Result<Self, String> {
        let index = chart
            .notes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id.as_str(), i))
            .collect();
        let solution = |s: &Solution| StoredSolution::new(s, &index, config);
        Ok(Self {
            solutions: solutions
                .iter()
                .map(solution)
                .collect::<Result<_, String>>()?,
            outlook: outlook.map(|o| StoredOutlook::new(o, &index)).transpose()?,
        })
    }

    /// 還原成方案與依據；`chart` 要是同一張譜，`config` 是當初求解的參數。
    pub fn restore(
        &self,
        chart: &Chart,
        config: &SolverConfig,
    ) -> Result<(Vec<Solution>, Option<HandOutlook>), String> {
        let clock = Clock::new(chart);
        let solution = |(i, s): (usize, &StoredSolution)| {
            s.restore(format!("solution-{}", i + 1), chart, &clock, config)
        };
        Ok((
            self.solutions
                .iter()
                .enumerate()
                .map(solution)
                .collect::<Result<_, String>>()?,
            self.outlook
                .as_ref()
                .map(|o| o.restore(chart))
                .transpose()?,
        ))
    }
}

impl StoredSolution {
    fn new(
        solution: &Solution,
        index: &HashMap<&str, usize>,
        config: &SolverConfig,
    ) -> Result<Self, String> {
        let mut assignments = StoredAssignments::default();
        let [mut note, mut start] = [Delta::default(), Delta::default()];
        for a in &solution.assignments {
            assignments
                .note
                .push(note.pack(*index.get(a.note_id.as_str()).ok_or(MISMATCH)? as i64));
            assignments.part.push(letter(&PARTS, &a.part)?);
            assignments
                .hand
                .push(if a.hand == Hand::L { 'L' } else { 'R' });
            assignments.start.push(start.pack(tick(a.start_seconds)));
            assignments
                .length
                .push(tick(a.end_seconds) - tick(a.start_seconds));
        }
        Ok(Self {
            score: solution.score.clone(),
            score_breakdown: solution.score_breakdown.clone(),
            scoring_model: solution.scoring_model.clone(),
            warnings: solution.warnings.clone(),
            assignments,
            handovers: solution.handovers.clone(),
            palm_placements: solution.palm_placements.clone(),
            skipped: solution.skipped.clone(),
            config: differences_from(config, &solution.config_snapshot)?,
            left: StoredTrack::new(&solution.left_segments, index)?,
            right: StoredTrack::new(&solution.right_segments, index)?,
        })
    }

    fn restore(
        &self,
        id: String,
        chart: &Chart,
        clock: &Clock,
        config: &SolverConfig,
    ) -> Result<Solution, String> {
        let a = &self.assignments;
        if [a.part.len(), a.hand.len(), a.start.len(), a.length.len()] != [a.note.len(); 4] {
            return Err(MISMATCH.into());
        }
        let [mut at, mut start] = [Delta::default(), Delta::default()];
        let mut assignments = Vec::with_capacity(a.note.len());
        for (i, (part, hand)) in a.part.chars().zip(a.hand.chars()).enumerate() {
            let from = start.unpack(a.start[i]);
            let note = note_at(chart, at.unpack(a.note[i]))?;
            assignments.push(Assignment {
                note_id: note.id.clone(),
                part: name(&PARTS, part)?,
                hand: if hand == 'L' { Hand::L } else { Hand::R },
                start_seconds: clock.of(note, from),
                end_seconds: clock.of(note, from + a.length[i]),
            });
        }
        let mut used = fields(config)?;
        used.extend(self.config.clone());
        let left_segments = self.left.restore(chart, clock)?;
        let right_segments = self.right.restore(chart, clock)?;
        // 交接的時間要和滑行指派的起點完全相同，才認得出是交接，不是兩手一起滑。
        let mut handovers = self.handovers.clone();
        for h in &mut handovers {
            h.start_seconds = clock.at(tick(h.start_seconds));
            h.end_seconds = clock.at(tick(h.end_seconds));
        }
        Ok(Solution {
            id,
            total_cost: 0.0,
            cost_breakdown: CostBreakdown::default(),
            score: self.score.clone(),
            score_breakdown: self.score_breakdown.clone(),
            scoring_model: self.scoring_model.clone(),
            assignments,
            handovers,
            palm_placements: self.palm_placements.clone(),
            config_snapshot: serde_json::from_value(Value::Object(used))
                .map_err(|e| e.to_string())?,
            warnings: self.warnings.clone(),
            skipped: self.skipped.clone(),
            posture: compute_posture(&left_segments, &right_segments),
            left_segments,
            right_segments,
            rescued: vec![],
        })
    }
}
