//! TemotoAI-3 的第二段：把整首譜攤成一張圖，前後一起決定每一步用哪隻手。接在 TemotoAI-2 的結果後面。
//!
//! 流程：每一次接觸、每一段滑行各算一步 → 整首譜畫成「時間 × 盤面角度」的圖（每秒 50 格、一圈 16 格）
//! → 卷積網路讀這一步前後各約 3 秒的圖，配上前 6 步落在哪裡、各用哪隻手（64 種左右組合各算一次），
//! 估「這一步用右手比左手好多少」→ 整首的走法用動態規劃一起算，得到每一步用右手的機率。
//! 和前一段的手不同、把握又過門檻的步驟才換手（見 `temoto.rs` 的 `solve_with_outlook`）。
//!
//! 圖、特徵與網路必須和訓練程式（J:\MaiMotionML\shape 的 librender.py、joint.py、joint3.py）完全一致；
//! `tests/temoto.rs` 用 PyTorch 算好的參考機率比對。
//!
//! 計算只用加、乘、除，順序固定、不用 FMA，所以有沒有 AVX2 算出來的位元都相同。
use crate::model::*;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// 圖、特徵的格式版本（模型檔標頭的 `shapeFeatures`）。
pub const SHAPE_FEATURE_VERSION: u32 = 1;
/// 圖每秒幾格、頭尾各留幾秒空白。
const FPS: f64 = 50.0;
const PAD_SECONDS: f64 = 2.0;
/// 盤面一圈分成幾格：0 在正上方、順時針，按鍵在奇數格，D／E 區在偶數格。
const ANGLES: usize = 16;
/// 圖層：0 點擊與長押的頭、1 長押中、2 星星頭、3／4 滑行中（靠外圈／靠中央的份量）、
/// 5 外圈 Touch（A、D）、6 內圈 Touch（B、E）、7 中央 Touch、8 Touch Hold 按住中。
const LAYERS: usize = 9;
/// 網路看到的聲道：上面的圖層、前一段對每一步的把握、這一格的角度（sin、−cos）。
const CHANNELS: usize = LAYERS + 3;
/// 一次看幾格時間（約 20 秒）；頭尾各 `MARGIN` 格只當前後文，不取結果。
const WINDOW: usize = 1024;
const MARGIN: usize = 200;
/// 第一層把時間縮成一半。
const HALF: usize = WINDOW / 2;
/// 網路每一層的聲道數，與正規化的分組數。
const WIDTH: usize = 48;
const GROUPS: usize = 8;
/// 合分時記得前幾步的手，以及它們的左右組合數。組合的第 b 個位元是往前第 b+1 步（1 右）。
pub const MEMORY: usize = 6;
pub const COMBOS: usize = 1 << MEMORY;
/// 特徵：前面每一步（最後 `PAST_SIDED` 欄左右對調時變號）、這一步不分左右的、分左右的（對調時全部變號）。
const PAST: usize = 24;
const PAST_SIDED: usize = 4;
const STILL: usize = 24;
const SIDED: usize = 17;
/// 合分網路的寬度。
const HIDDEN: usize = 160;
const NARROW: usize = 80;
const PLACE: usize = 64;

// ---- 步驟與圖 ----

/// 一步：一次接觸（點擊、長押、星星頭、Touch）或一段滑行。
#[derive(Clone, Debug)]
pub struct Step {
    /// chart.notes 的索引。
    pub note: usize,
    pub track: bool,
    pub start: f32,
    pub end: f32,
    pub from: [f32; 2],
    pub to: [f32; 2],
    /// 0 點擊、1 長押、2 星星頭、3 滑行、4 Touch、5 Touch Hold。
    pub kind: usize,
    /// 0 外圈、1 內圈、2 中央。
    pub ring: usize,
    /// 同一個位置（區代號、編號）；滑行記起點按鍵。
    pub place: (u8, u8),
    pub angle: usize,
    pub column: usize,
    /// 滑行對應的星星頭是第幾步。
    pub head: Option<usize>,
    /// 前一段給的手：−1 左、1 右、0 沒有。
    pub hand: i8,
    /// 前一段各成員用右手把握（logit）的平均與標準差。
    pub belief: f32,
    pub spread: f32,
}

/// 整首譜的步驟與攤平的圖。
pub struct ShapeInput {
    pub steps: Vec<Step>,
    /// 圖有幾格時間。
    pub width: usize,
    /// 圖層 × 角度 × 時間。
    pub picture: Vec<f32>,
}

/// 盤面角度，以格為單位（0..=16）。
fn angle_of(x: f64, y: f64) -> f64 {
    let turn = 2.0 * std::f64::consts::PI;
    x.atan2(-y).rem_euclid(turn) / turn * ANGLES as f64
}

fn angle_cell(x: f64, y: f64) -> usize {
    angle_of(x, y).round_ties_even() as usize % ANGLES
}

fn column_of(time: f64) -> usize {
    ((time + PAD_SECONDS) * FPS).round_ties_even().max(0.0) as usize
}

fn ring_of(area: Option<&str>) -> usize {
    match area.and_then(|a| a.chars().next()) {
        None | Some('A' | 'D') => 0,
        Some('B' | 'E') => 1,
        Some(_) => 2,
    }
}

/// 線段取樣點之間線性內插（與 numpy.interp 相同）。
fn sample_path(samples: &[PathSample], u: f64) -> (f64, f64) {
    let next = samples.partition_point(|s| s.u <= u);
    if next == 0 {
        return (samples[0].x, samples[0].y);
    }
    let a = &samples[next - 1];
    let Some(b) = samples.get(next) else {
        return (a.x, a.y);
    };
    let k = (u - a.u) / (b.u - a.u);
    (a.x + (b.x - a.x) * k, a.y + (b.y - a.y) * k)
}

/// 畫圖用的筆：同一格被畫好幾次時取最大的。
struct Canvas {
    width: usize,
    cells: Vec<f32>,
}
impl Canvas {
    fn dot(&mut self, layer: usize, angle: usize, column: usize, value: f64) {
        if column < self.width {
            let cell = &mut self.cells[(layer * ANGLES + angle % ANGLES) * self.width + column];
            *cell = cell.max(value as f32);
        }
    }
    /// 角度落在兩格之間時照距離分給兩格。
    fn stroke(&mut self, layer: usize, angle: f64, columns: std::ops::Range<usize>, weight: f64) {
        let low = angle.floor();
        let part = angle - low;
        for (cell, share) in [(low as usize, 1.0 - part), (low as usize + 1, part)] {
            if share > 1e-6 {
                for column in columns.clone() {
                    self.dot(layer, cell, column, weight * share);
                }
            }
        }
    }
    fn circle(&mut self, layer: usize, columns: std::ops::Range<usize>) {
        for angle in 0..ANGLES {
            for column in columns.clone() {
                self.dot(layer, angle, column, 1.0);
            }
        }
    }
}

fn paint(chart: &Chart) -> Canvas {
    let end = chart
        .notes
        .iter()
        .map(|n| {
            n.time_seconds
                .max(n.end_seconds)
                .max(n.motion_end.unwrap_or(0.0))
        })
        .fold(0.0, f64::max);
    let width = column_of(end) + (PAD_SECONDS * FPS) as usize + 1;
    let mut canvas = Canvas {
        width,
        cells: vec![0.0; LAYERS * ANGLES * width],
    };
    for note in &chart.notes {
        let angle = angle_of(note.position.x, note.position.y);
        let at = column_of(note.time_seconds);
        let ring = ring_of(note.touch_area.as_deref());
        let slide = note.kind == "slide";
        if !slide || note.has_head {
            let layer = match note.kind.as_str() {
                "tap" | "hold" => 0,
                "slide" => 2,
                _ => 5 + ring,
            };
            let held = matches!(note.kind.as_str(), "hold" | "touchHold");
            let until = column_of(note.end_seconds).max(at + 1);
            if ring == 2 {
                canvas.circle(layer, at..at + 1);
                if held {
                    canvas.circle(8, at..until);
                }
            } else {
                canvas.stroke(layer, angle, at..at + 1, 1.0);
                if held {
                    let layer = if note.kind == "hold" { 1 } else { 8 };
                    canvas.stroke(layer, angle, at..until, 1.0);
                }
            }
        }
        let path = slide_path(chart, note);
        if let (Some(start), Some(path)) = (note.motion_start, path) {
            let end = note.motion_end.unwrap_or(start);
            let first = column_of(start);
            for column in first..=column_of(end).max(first + 1) {
                let u = (column as f64 / FPS - PAD_SECONDS - start) / (end - start).max(1e-6);
                let (x, y) = sample_path(&path.samples, u.clamp(0.0, 1.0));
                let radius = x.hypot(y).min(1.0);
                let angle = angle_of(x, y);
                let low = angle.floor();
                let part = angle - low;
                for (layer, weight) in [(3, radius), (4, 1.0 - radius)] {
                    canvas.dot(layer, low as usize, column, weight * (1.0 - part));
                    canvas.dot(layer, low as usize + 1, column, weight * part);
                }
            }
        }
    }
    // 訓練用的圖存成 0～255 的整數
    for cell in &mut canvas.cells {
        *cell = (*cell * 255.0).round_ties_even() / 255.0;
    }
    canvas
}

fn slide_path<'a>(chart: &'a Chart, note: &Note) -> Option<&'a SlidePath> {
    if note.kind != "slide" {
        return None;
    }
    let id = note.path_id.as_deref()?;
    chart
        .paths
        .iter()
        .find(|p| p.id == id)
        .filter(|p| !p.samples.is_empty())
}

/// 各成員用右手的機率 → 把握（logit）的平均與標準差。
fn belief_of(members: impl Iterator<Item = f32>) -> (f32, f32) {
    let logits: Vec<f32> = members
        .map(|p| {
            let p = p.clamp(0.002, 0.998);
            (p / (1.0 - p)).ln()
        })
        .collect();
    let n = logits.len().max(1) as f32;
    let mean = logits.iter().sum::<f32>() / n;
    let var = logits.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / n;
    (mean, var.sqrt())
}

impl ShapeInput {
    /// `order` 是音符照（時間、x）的順序；`members[k][i]` 是前一段第 k 個成員對第 i 顆用右手的機率
    /// ［接觸, 滑行］；手取自前一段重新求解後的 `solution`。
    pub fn new(
        chart: &Chart,
        solution: &Solution,
        order: &[usize],
        members: &[Vec<[f32; 2]>],
    ) -> Self {
        // 滑行看開始滑的手：指派是照左右手排的，中途換過手的要依時間取第一段
        let mut hands = std::collections::HashMap::new();
        let mut assignments: Vec<_> = solution.assignments.iter().collect();
        assignments.sort_by(|a, b| a.start_seconds.total_cmp(&b.start_seconds));
        for a in assignments {
            hands
                .entry((a.note_id.as_str(), a.part == "slide"))
                .or_insert(if a.hand == Hand::R { 1i8 } else { -1 });
        }
        // 排序鍵：3 毫秒一格的時間、滑行排在接觸前面、x
        let mut keyed: Vec<((f64, u8, f64), Step)> = vec![];
        for (i, &ni) in order.iter().enumerate() {
            let note = &chart.notes[ni];
            let mut push = |track: bool, start: f64, end: f64, from: Point, to: Point| {
                let (belief, spread) = belief_of(members.iter().map(|m| m[i][usize::from(track)]));
                let area = note.touch_area.as_deref().filter(|_| !track);
                keyed.push((
                    (
                        (start / 0.003).round_ties_even(),
                        u8::from(!track),
                        note.position.x,
                    ),
                    Step {
                        note: ni,
                        track,
                        start: start as f32,
                        end: end as f32,
                        from: [from.x as f32, from.y as f32],
                        to: [to.x as f32, to.y as f32],
                        kind: match note.kind.as_str() {
                            "tap" => 0,
                            "hold" => 1,
                            "slide" if track => 3,
                            "slide" => 2,
                            "touch" => 4,
                            _ => 5,
                        },
                        ring: ring_of(area),
                        place: (
                            area.and_then(|a| a.bytes().next()).unwrap_or(0),
                            note.button,
                        ),
                        angle: angle_cell(from.x, from.y),
                        column: column_of(start),
                        head: None,
                        hand: hands.get(&(note.id.as_str(), track)).copied().unwrap_or(0),
                        belief,
                        spread,
                    },
                ));
            };
            let at = note.position;
            if note.kind != "slide" || note.has_head {
                let held = matches!(note.kind.as_str(), "hold" | "touchHold");
                let end = if held {
                    note.end_seconds
                } else {
                    note.time_seconds
                };
                push(false, note.time_seconds, end, at, at);
            }
            if let (Some(start), Some(path)) = (note.motion_start, slide_path(chart, note)) {
                let (a, b) = (&path.samples[0], &path.samples[path.samples.len() - 1]);
                push(
                    true,
                    start,
                    note.motion_end.unwrap_or(start),
                    Point { x: a.x, y: a.y },
                    Point { x: b.x, y: b.y },
                );
            }
        }
        keyed.sort_by(|(a, _), (b, _)| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mut steps: Vec<Step> = keyed.into_iter().map(|(_, step)| step).collect();
        let heads: std::collections::HashMap<usize, usize> = steps
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.track)
            .map(|(i, s)| (s.note, i))
            .collect();
        for step in steps.iter_mut().filter(|s| s.track) {
            step.head = heads.get(&step.note).copied();
        }
        let canvas = paint(chart);
        Self {
            steps,
            width: canvas.width,
            picture: canvas.cells,
        }
    }

    /// 每一步的特徵。
    pub fn features(&self) -> Vec<StepFeatures> {
        let s = &self.steps;
        let n = s.len();
        let after = s.last().map_or(0.0, |s| s.start) + 3.0;
        let long: Vec<usize> = (0..n).filter(|&j| matches!(s[j].kind, 1 | 3 | 5)).collect();
        (0..n)
            .map(|i| {
                let a = &s[i];
                let mut f = StepFeatures {
                    known: i.min(MEMORY),
                    past: [[0.0; PAST]; MEMORY],
                    still: [0.0; STILL],
                    sided: [0.0; SIDED],
                    own: a
                        .head
                        .and_then(|h| (i as isize - h as isize - 1).try_into().ok())
                        .filter(|&d: &usize| d < MEMORY),
                };
                for w in 0..f.known {
                    let j = i - 1 - w;
                    let b = &s[j];
                    let since = (a.start - b.start).clamp(0.0, 4.0);
                    let gap = a.start - b.end;
                    let held = matches!(b.kind, 1 | 3 | 5);
                    let (dx, dy) = (a.from[0] - b.to[0], a.from[1] - b.to[1]);
                    let p = &mut f.past[w];
                    p[0] = (-since / 0.1).exp();
                    p[1] = (-since / 0.25).exp();
                    p[2] = (-since / 0.8).exp();
                    p[3] = since / 2.0;
                    p[4] = f32::from(gap < -0.004);
                    p[5] = (-gap).clamp(0.0, 2.0);
                    p[6] = f32::from(held && gap.abs() <= 0.035);
                    p[7] = (-gap.max(0.0) / 0.12).exp();
                    p[8] = f32::from(since < 0.004);
                    p[9] = f32::from(a.place == b.place);
                    p[10] = f32::from(a.head == Some(j));
                    p[11] = b.to[1];
                    p[12] = dy;
                    p[13] = (dx * dx + dy * dy).sqrt();
                    p[14 + b.kind] = 1.0;
                    p[20] = b.to[0];
                    p[21] = dx;
                    p[22] = b.belief / 4.0;
                    p[23] = f32::from(b.hand);
                }
                let next = |k: usize| s.get(i + k);
                let wait = |k: usize| next(k).map_or(after, |b| b.start) - a.start;
                f.still[a.kind] = 1.0;
                f.still[6 + a.ring] = 1.0;
                f.still[9] = a.from[1];
                f.still[10] = a.to[1] - a.from[1];
                f.still[11] = (a.end - a.start).clamp(0.0, 3.0);
                for k in 1..=3 {
                    f.still[11 + k] = wait(k).clamp(0.0, 2.0);
                    f.still[14 + k] = (-wait(k).max(0.0) / 0.12).exp();
                }
                // 步驟照 3 毫秒一格排序，同時的一定相鄰
                let near = |b: &&Step| (b.start - a.start).abs() < 0.02;
                let same = s[..i]
                    .iter()
                    .rev()
                    .take_while(near)
                    .chain(s[i..].iter().take_while(near))
                    .filter(|b| (b.start - a.start).abs() < 0.004)
                    .count();
                f.still[18] = same as f32 / 3.0;
                f.still[19] = a.from[0].abs();
                f.still[20] = a.spread / 2.0;
                f.sided[0] = a.from[0];
                f.sided[1] = a.to[0] - a.from[0];
                f.sided[2] = a.belief / 4.0;
                f.sided[3] = f32::from(a.hand);
                for k in 1..=4 {
                    f.sided[3 + k] = next(k).map_or(0.0, |b| b.belief / 4.0);
                    f.sided[7 + k] = next(k).map_or(0.0, |b| f32::from(b.hand));
                }
                for k in 1..=3 {
                    f.sided[11 + k] = next(k).map_or(0.0, |b| b.from[0]);
                }
                // 這一步落下時還按著、還在滑的：哪隻手、最久還要多久放開（自己的星星不算）
                let (mut on, mut far) = ([0f32; 2], [0f32; 2]);
                for &j in &long {
                    let b = &s[j];
                    if b.start < a.start - 0.004 && b.end > a.start + 0.004 && a.head != Some(j) {
                        f.still[23] = f.still[23].max(b.end - a.start).min(2.0);
                        if b.hand != 0 {
                            let side = usize::from(b.hand > 0);
                            on[side] = 1.0;
                            if j + MEMORY < i {
                                far[side] = 1.0;
                            }
                        }
                    }
                }
                f.still[21] = on[1] + on[0];
                f.sided[15] = on[1] - on[0];
                f.still[22] = far[1] + far[0];
                f.sided[16] = far[1] - far[0];
                f
            })
            .collect()
    }
}

/// 一步的特徵。
#[derive(Clone, Debug)]
pub struct StepFeatures {
    /// 前面有幾步（最多 `MEMORY`）。
    pub known: usize,
    /// 往前第 w+1 步。
    pub past: [[f32; PAST]; MEMORY],
    pub still: [f32; STILL],
    pub sided: [f32; SIDED],
    /// 自己的星星頭是往前第幾步（0 起算）。
    pub own: Option<usize>,
}
impl StepFeatures {
    fn mirrored(&self) -> Self {
        let mut f = self.clone();
        for p in &mut f.past {
            p[PAST - PAST_SIDED..].iter_mut().for_each(|v| *v = -*v);
        }
        f.sided.iter_mut().for_each(|v| *v = -*v);
        f
    }
}

// ---- 運算 ----

/// 一次算幾欄：圖的 64 格時間，或合分的 64 種左右組合。
const TILE: usize = 64;

/// 加權和的取樣位置：第 j 項從輸入的第 `offsets[j]` 個開始取 `TILE` 個。
struct Taps {
    offsets: Vec<u32>,
    reach: usize,
}
impl Taps {
    fn new(offsets: impl Iterator<Item = usize>) -> Self {
        let offsets: Vec<u32> = offsets.map(|o| o as u32).collect();
        let reach = offsets.iter().max().map_or(0, |&o| o as usize + TILE);
        Self { offsets, reach }
    }

    /// `acc[t] += Σ_j weights[j] × input[offsets[j] + t]`，照 j 的順序加。
    fn add(&self, input: &[f32], weights: &[f32], acc: &mut [f32; TILE]) {
        assert!(input.len() >= self.reach && weights.len() == self.offsets.len());
        #[cfg(target_arch = "x86_64")]
        if std::arch::is_x86_feature_detected!("avx2") {
            // SAFETY: 有 AVX2；上面確認過每一項的 TILE 個都在 input 之內。
            unsafe { add_avx2(input.as_ptr(), &self.offsets, weights, acc) };
            return;
        }
        add_portable(input, &self.offsets, weights, acc);
    }
}

fn add_portable(input: &[f32], offsets: &[u32], weights: &[f32], acc: &mut [f32; TILE]) {
    let line = |o: u32| -> &[f32; TILE] { input[o as usize..][..TILE].try_into().unwrap() };
    let (fours, rest) = offsets.split_at(offsets.len() / 4 * 4);
    let (four_w, rest_w) = weights.split_at(fours.len());
    for (o, w) in fours.chunks_exact(4).zip(four_w.chunks_exact(4)) {
        let (a, b, c, d) = (line(o[0]), line(o[1]), line(o[2]), line(o[3]));
        for t in 0..TILE {
            acc[t] = acc[t] + w[0] * a[t] + w[1] * b[t] + w[2] * c[t] + w[3] * d[t];
        }
    }
    for (&o, &w) in rest.iter().zip(rest_w) {
        let a = line(o);
        for t in 0..TILE {
            acc[t] += w * a[t];
        }
    }
}

/// 和 [`add_portable`] 相同的加法順序，一次 8 個。
///
/// # Safety
/// CPU 要有 AVX2；`input` 從每個位移起要有 `TILE` 個可讀，`weights` 和 `offsets` 一樣長。
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn add_avx2(input: *const f32, offsets: &[u32], weights: &[f32], acc: &mut [f32; TILE]) {
    use std::arch::x86_64::*;
    let out = acc.as_mut_ptr();
    macro_rules! lanes {
        ($($name:ident $at:literal),*) => {
            $(let mut $name = _mm256_loadu_ps(out.add($at));)*
            for (&o, &w) in offsets.iter().zip(weights) {
                let from = input.add(o as usize);
                let w = _mm256_set1_ps(w);
                $($name = _mm256_add_ps($name, _mm256_mul_ps(w, _mm256_loadu_ps(from.add($at))));)*
            }
            $(_mm256_storeu_ps(out.add($at), $name);)*
        };
    }
    lanes!(a 0, b 8, c 16, d 24, e 32, f 40, g 48, h 56);
}

/// e 的 y 次方，y ≤ 0：拆成 2 的整數次方乘上小範圍的多項式。
#[inline(always)]
fn exp_negative(y: f32) -> f32 {
    /// 加上它再看位元，就是四捨五入後的整數（1.5 × 2²³）。
    const ROUND: f32 = 12_582_912.0;
    let y = if y < -87.0 { -87.0 } else { y };
    let k = y * std::f32::consts::LOG2_E + ROUND;
    let n = k - ROUND;
    let r = y - n * 0.693_359_4 + n * 2.121_944_4e-4;
    let p = ((((1.987_569_1e-4 * r + 1.398_199_9e-3) * r + 8.333_452e-3) * r + 4.166_579_6e-2) * r
        + 1.666_666_5e-1)
        * r
        + 0.5;
    let scale = f32::from_bits(
        k.to_bits()
            .wrapping_sub(ROUND.to_bits())
            .wrapping_add(127)
            .wrapping_shl(23),
    );
    (1.0 + r + p * r * r) * scale
}

/// GELU（erf 版，和 PyTorch 預設相同），誤差在 1e-6 以內。erf 用 Abramowitz–Stegun 7.1.26。
#[inline(always)]
fn gelu_one(x: f32) -> f32 {
    let z = x.abs() * std::f32::consts::FRAC_1_SQRT_2;
    let t = 1.0 / (1.0 + 0.327_591_1 * z);
    let p = t
        * (0.254_829_6
            + t * (-0.284_496_74 + t * (1.421_413_7 + t * (-1.453_152 + t * 1.061_405_4))));
    let tail = 0.5 * p * exp_negative(-z * z);
    x * if x < 0.0 { tail } else { 1.0 - tail }
}

#[inline(always)]
fn gelu_all(values: &mut [f32]) {
    for v in values {
        *v = gelu_one(*v);
    }
}

/// # Safety
/// CPU 要有 AVX2。
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn gelu_avx2(values: &mut [f32]) {
    gelu_all(values);
}

fn gelu(values: &mut [f32]) {
    #[cfg(target_arch = "x86_64")]
    if std::arch::is_x86_feature_detected!("avx2") {
        // SAFETY: 有 AVX2。
        return unsafe { gelu_avx2(values) };
    }
    gelu_all(values)
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

// ---- 網路 ----

/// 權重一列對應一個輸出。
struct Weights {
    w: Vec<f32>,
    b: Vec<f32>,
    inputs: usize,
}
impl Weights {
    fn row(&self, out: usize) -> &[f32] {
        &self.w[out * self.inputs..(out + 1) * self.inputs]
    }
}

struct Block {
    dilation: usize,
    norm_in: Weights,
    /// 3 × 5 的膨脹卷積。
    around: Weights,
    /// 這一格與同時整圈的平均。
    mix: Weights,
    norm_out: Weights,
    out: Weights,
}

struct ShapeNet {
    first: Weights,
    blocks: Vec<Block>,
    norm: Weights,
    up: Weights,
    /// 前面一步 → 64 維；每一種左右組合把同一隻手的加起來。
    place: Weights,
    place_out: Weights,
    still: Weights,
    hands: Weights,
    narrow: Weights,
    last: Weights,
    /// 前一段的把握直接加進分數的比重。
    keep: f32,
}

/// 圖用的取樣位置與暫存。每個執行緒各一份。
struct Scratch {
    image: Vec<f32>,
    x: Vec<f32>,
    padded: Vec<f32>,
    z: Vec<f32>,
    mean: Vec<f32>,
    mixed: Vec<f32>,
}

/// 膨脹卷積左右最多讀到幾格外（膨脹 16、核寬 5）。
const EDGE: usize = 32;
const LINE: usize = HALF + 2 * EDGE;
/// 第一層把偶數格、奇數格分開放，左右各留幾格空白。
const IMAGE_EDGE: usize = 4;
const IMAGE_LINE: usize = HALF + 2 * IMAGE_EDGE;

impl Scratch {
    fn new() -> Self {
        Self {
            image: vec![0.0; (ANGLES + 2) * CHANNELS * 2 * IMAGE_LINE],
            x: vec![0.0; ANGLES * WIDTH * HALF],
            padded: vec![0.0; (ANGLES + 2) * WIDTH * LINE],
            z: vec![0.0; ANGLES * WIDTH * HALF],
            mean: vec![0.0; WIDTH * HALF],
            mixed: vec![0.0; WIDTH * HALF],
        }
    }

    /// 把視窗（從圖的第 `from` 格起）抄進第一層的輸入；上下各多抄一列，讓角度方向頭尾相接。
    /// `mirrored`：左右對調，把握變號。
    fn load(&mut self, input: &ShapeInput, belief: &[f32], from: isize, mirrored: bool) {
        self.image.fill(0.0);
        for row in 0..ANGLES + 2 {
            let angle = (row + ANGLES - 1) % ANGLES;
            let source = if mirrored {
                (ANGLES - angle) % ANGLES
            } else {
                angle
            };
            let turn = angle as f64 * std::f64::consts::PI / 8.0;
            let lines =
                &mut self.image[row * CHANNELS * 2 * IMAGE_LINE..][..CHANNELS * 2 * IMAGE_LINE];
            for (channel, pair) in lines.chunks_exact_mut(2 * IMAGE_LINE).enumerate() {
                let (even, odd) = pair.split_at_mut(IMAGE_LINE);
                let mut put = |t: usize, v: f32| {
                    let line = if t % 2 == 0 { &mut *even } else { &mut *odd };
                    line[IMAGE_EDGE + t / 2] = v;
                };
                let (line, sign) = match channel {
                    0..LAYERS => (
                        &input.picture[(channel * ANGLES + source) * input.width..][..input.width],
                        1.0,
                    ),
                    LAYERS => (
                        &belief[source * input.width..][..input.width],
                        if mirrored { -1.0 } else { 1.0 },
                    ),
                    _ => {
                        let v = if channel == LAYERS + 1 {
                            turn.sin()
                        } else {
                            -turn.cos()
                        };
                        (0..WINDOW).for_each(|t| put(t, v as f32));
                        continue;
                    }
                };
                for t in (-from).max(0)..(input.width as isize - from).min(WINDOW as isize) {
                    put(t as usize, sign * line[(from + t) as usize]);
                }
            }
        }
    }

    fn pixel(&self, channel: usize, angle: usize, t: usize) -> f32 {
        let line = ((angle + 1) * CHANNELS + channel) * 2 + t % 2;
        self.image[line * IMAGE_LINE + IMAGE_EDGE + t / 2]
    }
}

fn row_of(x: &[f32], angle: usize, channel: usize) -> &[f32] {
    &x[(angle * WIDTH + channel) * HALF..][..HALF]
}

/// 分組正規化：每個聲道的倍率與位移（整個視窗一起算平均與變異數）。
fn group_norm(x: &[f32], norm: &Weights) -> [[f32; 2]; WIDTH] {
    const LANES: usize = 16;
    let size = WIDTH / GROUPS;
    let mut out = [[0.0; 2]; WIDTH];
    for group in 0..GROUPS {
        let (mut sum, mut square) = (0f64, 0f64);
        for angle in 0..ANGLES {
            for channel in group * size..(group + 1) * size {
                let (mut a, mut q) = ([0f32; LANES], [0f32; LANES]);
                for part in row_of(x, angle, channel).chunks_exact(LANES) {
                    for k in 0..LANES {
                        a[k] += part[k];
                        q[k] += part[k] * part[k];
                    }
                }
                sum += a.iter().map(|&v| f64::from(v)).sum::<f64>();
                square += q.iter().map(|&v| f64::from(v)).sum::<f64>();
            }
        }
        let n = (size * ANGLES * HALF) as f64;
        let mean = sum / n;
        let scale = 1.0 / (square / n - mean * mean + 1e-5).sqrt();
        for (channel, out) in out.iter_mut().enumerate().skip(group * size).take(size) {
            let w = f64::from(norm.w[channel]) * scale;
            *out = [w as f32, (f64::from(norm.b[channel]) - mean * w) as f32];
        }
    }
    out
}

/// 1 × 1 卷積的取樣位置：同一格的每個聲道。
fn channels_at() -> Taps {
    Taps::new((0..WIDTH).map(|c| c * HALF))
}

fn tile(x: &mut [f32], line: usize, t: usize) -> &mut [f32; TILE] {
    (&mut x[line * HALF + t * TILE..][..TILE])
        .try_into()
        .unwrap()
}

impl ShapeNet {
    /// 看圖：每個位置（角度、視窗內的時間）給一個 `WIDTH` 維的形狀向量。
    fn look(&self, s: &mut Scratch, spots: &[(usize, usize)]) -> Vec<[f32; WIDTH]> {
        const TILES: usize = HALF / TILE;
        let same = channels_at();
        // 第一層：3 × 7，時間每 2 格取一次。奇偶分開放，所以位移差是奇數的在另一半
        let first = Taps::new((0..CHANNELS).flat_map(|c| {
            (0..3).flat_map(move |row| {
                (-3isize..=3).map(move |d| {
                    let line = (row * CHANNELS + c) * 2 + d.rem_euclid(2) as usize;
                    (line * IMAGE_LINE + IMAGE_EDGE).wrapping_add_signed(d.div_euclid(2))
                })
            })
        }));
        for angle in 0..ANGLES {
            let image = &s.image[angle * CHANNELS * 2 * IMAGE_LINE..];
            for t in 0..TILES {
                for c in 0..WIDTH {
                    let mut acc = [self.first.b[c]; TILE];
                    first.add(&image[t * TILE..], self.first.row(c), &mut acc);
                    *tile(&mut s.x, angle * WIDTH + c, t) = acc;
                }
            }
        }
        for block in &self.blocks {
            // 正規化後抄到左右補零、上下頭尾相接的暫存
            let norm = group_norm(&s.x, &block.norm_in);
            for row in 0..ANGLES + 2 {
                let angle = (row + ANGLES - 1) % ANGLES;
                for (c, [scale, shift]) in norm.iter().enumerate() {
                    let to = &mut s.padded[(row * WIDTH + c) * LINE + EDGE..][..HALF];
                    for (to, v) in to.iter_mut().zip(row_of(&s.x, angle, c)) {
                        *to = v * scale + shift;
                    }
                }
            }
            let around = Taps::new((0..WIDTH).flat_map(|c| {
                (0..3).flat_map(move |row| {
                    (0..5).map(move |k| {
                        (row * WIDTH + c) * LINE + EDGE + k * block.dilation - 2 * block.dilation
                    })
                })
            }));
            for angle in 0..ANGLES {
                let input = &s.padded[angle * WIDTH * LINE..];
                for t in 0..TILES {
                    for c in 0..WIDTH {
                        let mut acc = [block.around.b[c]; TILE];
                        around.add(&input[t * TILE..], block.around.row(c), &mut acc);
                        *tile(&mut s.z, angle * WIDTH + c, t) = acc;
                    }
                }
            }
            gelu(&mut s.z);
            // 同一時間整圈的平均：和角度無關的部分先算好
            s.mean.fill(0.0);
            for ring in s.z.chunks_exact(WIDTH * HALF) {
                for (m, v) in s.mean.iter_mut().zip(ring) {
                    *m += v / ANGLES as f32;
                }
            }
            for t in 0..TILES {
                for c in 0..WIDTH {
                    let mut acc = [block.mix.b[c]; TILE];
                    same.add(&s.mean[t * TILE..], &block.mix.row(c)[WIDTH..], &mut acc);
                    *tile(&mut s.mixed, c, t) = acc;
                }
            }
            for ring in s.z.chunks_exact_mut(WIDTH * HALF) {
                for t in 0..TILES {
                    let mut out = [[0f32; TILE]; WIDTH];
                    for (c, acc) in out.iter_mut().enumerate() {
                        *acc = *tile(&mut s.mixed, c, t);
                        same.add(&ring[t * TILE..], &block.mix.row(c)[..WIDTH], acc);
                    }
                    for (c, acc) in out.iter().enumerate() {
                        *tile(ring, c, t) = *acc;
                    }
                }
            }
            gelu(&mut s.z);
            // 正規化併進下一層的權重，結果加回原本的
            let norm = group_norm(&s.z, &block.norm_out);
            let mut weights = block.out.w.clone();
            let mut bias = block.out.b.clone();
            for (row, b) in weights.chunks_exact_mut(WIDTH).zip(&mut bias) {
                for (w, [scale, shift]) in row.iter_mut().zip(&norm) {
                    *b += *w * shift;
                    *w *= scale;
                }
            }
            for angle in 0..ANGLES {
                let input = &s.z[angle * WIDTH * HALF..];
                for t in 0..TILES {
                    for c in 0..WIDTH {
                        let acc = tile(&mut s.x, angle * WIDTH + c, t);
                        acc.iter_mut().for_each(|v| *v += bias[c]);
                        same.add(&input[t * TILE..], &weights[c * WIDTH..][..WIDTH], acc);
                    }
                }
            }
        }
        // 最後一層接回原本的解析度：只算用得到的位置
        let norm = group_norm(&s.x, &self.norm);
        spots
            .iter()
            .map(|&(angle, at)| {
                let mut seen = [[0f32; 3]; WIDTH + CHANNELS];
                // 這一格和前後各一格；超出視窗的補零
                let near = (0..3)
                    .filter_map(|k| Some((k, (at + k).checked_sub(1).filter(|&t| t < WINDOW)?)));
                for (k, t) in near {
                    let mut deep: [f32; WIDTH] = std::array::from_fn(|c| {
                        row_of(&s.x, angle, c)[t / 2] * norm[c][0] + norm[c][1]
                    });
                    gelu(&mut deep);
                    for (c, v) in deep.into_iter().enumerate() {
                        seen[c][k] = v;
                    }
                    for c in 0..CHANNELS {
                        seen[WIDTH + c][k] = s.pixel(c, angle, t);
                    }
                }
                std::array::from_fn(|c| self.up.b[c] + dot(self.up.row(c), seen.as_flattened()))
            })
            .collect()
    }

    /// 合分：64 種左右組合下，這一步用右手比左手好多少。`seen` 是這一步與前一步位置的形狀向量。
    fn judge(&self, seen: [&[f32; WIDTH]; 2], f: &StepFeatures, belief: f32) -> [f32; COMBOS] {
        type Hidden = [f32; HIDDEN];
        let add = |to: &mut Hidden, from: &Hidden| {
            to.iter_mut().zip(from).for_each(|(a, b)| *a += b);
        };
        // 和前面的手無關的部分
        let input: Vec<f32> = seen
            .iter()
            .flat_map(|v| v.iter())
            .chain(&f.still)
            .chain(&f.sided)
            .copied()
            .collect();
        let still: Hidden = std::array::from_fn(|c| {
            self.still.b[c] + self.hands.b[c] + dot(self.still.row(c), &input)
        });
        // 前面每一步，用左手、用右手各貢獻多少；以及它是那隻手最近一步時另外貢獻多少
        const LAST: usize = 2 * PLACE;
        const HANDS: usize = LAST + 2 * (PAST + 1);
        let mut used = [[[0f32; HIDDEN]; 2]; MEMORY];
        let mut latest = [[[0f32; HIDDEN]; 2]; MEMORY];
        for w in 0..f.known {
            let past = &f.past[w];
            let mut place: [f32; PLACE] =
                std::array::from_fn(|c| self.place.b[c] + dot(self.place.row(c), past));
            gelu(&mut place);
            let place: [f32; PLACE] = std::array::from_fn(|c| {
                (self.place_out.b[c] + dot(self.place_out.row(c), &place)) / 2.0
            });
            for c in 0..HIDDEN {
                let row = self.hands.row(c);
                for side in 0..2 {
                    let sign = if side == 1 { 1.0 } else { -1.0 };
                    used[w][side][c] =
                        dot(&row[side * PLACE..][..PLACE], &place) + sign * row[HANDS + w];
                    let last = &row[LAST + side * (PAST + 1)..][..PAST + 1];
                    latest[w][side][c] = dot(&last[..PAST], past) + last[PAST];
                }
            }
        }
        let mut hidden = vec![0f32; HIDDEN * COMBOS];
        for combo in 0..COMBOS {
            let mut sum = still;
            let mut met = [false; 2];
            for w in 0..f.known {
                let side = combo >> w & 1;
                add(&mut sum, &used[w][side]);
                if !std::mem::replace(&mut met[side], true) {
                    add(&mut sum, &latest[w][side]);
                }
            }
            if let Some(own) = f.own {
                let sign = if combo >> own & 1 == 1 { 1.0 } else { -1.0 };
                for (c, v) in sum.iter_mut().enumerate() {
                    *v += sign * self.hands.row(c)[HANDS + MEMORY];
                }
            }
            for (c, v) in sum.into_iter().enumerate() {
                hidden[c * COMBOS + combo] = v;
            }
        }
        gelu(&mut hidden);
        let mut narrow = vec![0f32; NARROW * COMBOS];
        let from = Taps::new((0..HIDDEN).map(|c| c * COMBOS));
        for (c, line) in narrow.chunks_exact_mut(COMBOS).enumerate() {
            let mut acc = [self.narrow.b[c]; TILE];
            from.add(&hidden, self.narrow.row(c), &mut acc);
            line.copy_from_slice(&acc);
        }
        gelu(&mut narrow);
        let mut out = [self.last.b[0] + self.keep * belief; COMBOS];
        Taps::new((0..NARROW).map(|c| c * COMBOS)).add(&narrow, self.last.row(0), &mut out);
        out
    }
}

// ---- 模型 ----

/// 看形狀、整首一起選的網路（好幾個取平均）。
pub struct ShapeModel {
    nets: Vec<ShapeNet>,
    /// 用另一隻手的機率要超過多少才換。
    flip_at: f64,
}

impl ShapeModel {
    /// 標頭 `arch` 為 `shape` 的模型檔（權重已還原成 f32）。
    pub(crate) fn load(header: &serde_json::Value, weights: &[f32]) -> Result<Self, String> {
        if header["shapeFeatures"].as_u64() != Some(u64::from(SHAPE_FEATURE_VERSION)) {
            return Err(format!(
                "模型需要第 {} 版形狀特徵，這個版本是第 {SHAPE_FEATURE_VERSION} 版",
                header["shapeFeatures"]
            ));
        }
        for (name, want) in [
            ("hidden", WIDTH),
            ("window", WINDOW),
            ("margin", MARGIN),
            ("memory", MEMORY),
        ] {
            if header[name].as_u64() != Some(want as u64) {
                return Err(format!(
                    "形狀網路的 {name} 是 {}，程式是 {want}",
                    header[name]
                ));
            }
        }
        let dilations: Vec<usize> = header["dilations"]
            .as_array()
            .ok_or("缺少 dilations")?
            .iter()
            .filter_map(|v| v.as_u64().map(|v| v as usize))
            .collect();
        if dilations.iter().any(|d| d * 2 > EDGE) {
            return Err("形狀網路的膨脹超過程式支援的範圍".into());
        }
        let mut nets = vec![];
        for table in header["nets"].as_array().ok_or("模型沒有網路")? {
            // 讀一層：權重與偏移，並確認輸出、輸入的大小
            let layer = |name: &str, outputs: usize, inputs: usize| -> Result<Weights, String> {
                let tensor = |name: String, size: usize| -> Result<Vec<f32>, String> {
                    let entry = &table[&name];
                    let start = entry[0].as_u64().ok_or(format!("缺少 {name}"))? as usize;
                    let shape = entry[1].as_array().ok_or(format!("缺少 {name}"))?;
                    let have: u64 = shape.iter().filter_map(|v| v.as_u64()).product();
                    if have != size as u64 {
                        return Err(format!("{name} 有 {have} 個權重，程式要 {size} 個"));
                    }
                    Ok(weights
                        .get(start..start + size)
                        .ok_or("權重長度不符")?
                        .to_vec())
                };
                Ok(Weights {
                    w: tensor(format!("{name}.weight"), outputs * inputs)?,
                    b: tensor(format!("{name}.bias"), outputs)?,
                    inputs,
                })
            };
            let blocks = dilations
                .iter()
                .enumerate()
                .map(|(i, &dilation)| {
                    Ok(Block {
                        dilation,
                        norm_in: layer(&format!("b.{i}.n1"), WIDTH, 1)?,
                        around: layer(&format!("b.{i}.a"), WIDTH, WIDTH * 15)?,
                        mix: layer(&format!("b.{i}.g"), WIDTH, WIDTH * 2)?,
                        norm_out: layer(&format!("b.{i}.n2"), WIDTH, 1)?,
                        out: layer(&format!("b.{i}.o"), WIDTH, WIDTH)?,
                    })
                })
                .collect::<Result<_, String>>()?;
            nets.push(ShapeNet {
                first: layer("i", WIDTH, CHANNELS * 21)?,
                blocks,
                norm: layer("n", WIDTH, 1)?,
                up: layer("up", WIDTH, (WIDTH + CHANNELS) * 3)?,
                place: layer("phi.0", PLACE, PAST)?,
                place_out: layer("phi.2", PLACE, PLACE)?,
                still: layer("s1", HIDDEN, 2 * WIDTH + STILL + SIDED)?,
                hands: layer("d1", HIDDEN, 2 * PLACE + 2 * (PAST + 1) + MEMORY + 1)?,
                narrow: layer("o.2", NARROW, HIDDEN)?,
                last: layer("o.5", 1, NARROW)?,
                keep: table["k"].as_f64().ok_or("缺少 k")? as f32,
            });
        }
        if nets.is_empty() {
            return Err("模型沒有網路".into());
        }
        Ok(Self {
            nets,
            flip_at: header["flipAt"].as_f64().unwrap_or(0.5),
        })
    }

    /// 每一步 × 64 種左右組合的分數（正著看、左右對調各一次，所有網路平均）。取消時回傳 None。
    pub fn scores(
        &self,
        input: &ShapeInput,
        cancel: Option<&AtomicBool>,
    ) -> Option<Vec<[f32; COMBOS]>> {
        let steps = &input.steps;
        let mut out = vec![[0f32; COMBOS]; steps.len()];
        if steps.is_empty() {
            return Some(out);
        }
        let straight = input.features();
        let mirrored: Vec<_> = straight.iter().map(StepFeatures::mirrored).collect();
        // 前一段的把握畫在每一步的位置上
        let mut belief = vec![0f32; ANGLES * input.width];
        for s in steps {
            belief[s.angle * input.width + s.column.min(input.width - 1)] = s.belief / 6.0;
        }
        // 一個視窗取中間那一段的步驟；沒有步驟的視窗不用算
        let core = WINDOW - 2 * MARGIN;
        let mut windows: Vec<(isize, Vec<usize>)> = vec![];
        for from in (0..input.width).step_by(core) {
            let inside: Vec<usize> = (0..steps.len())
                .filter(|&i| (from..from + core).contains(&steps[i].column))
                .collect();
            if !inside.is_empty() {
                windows.push((from as isize - MARGIN as isize, inside));
            }
        }
        let jobs: Vec<(usize, usize, bool)> = (0..windows.len())
            .flat_map(|w| (0..self.nets.len()).flat_map(move |k| [(w, k, false), (w, k, true)]))
            .collect();
        let run = |s: &mut Scratch, (w, k, flip): (usize, usize, bool)| -> Vec<[f32; COMBOS]> {
            let (from, inside) = &windows[w];
            let features = if flip { &mirrored } else { &straight };
            s.load(input, &belief, *from, flip);
            let spot = |i: usize| {
                let angle = steps[i].angle;
                let at = (steps[i].column as isize - from).clamp(0, WINDOW as isize - 1);
                (
                    if flip {
                        (ANGLES - angle) % ANGLES
                    } else {
                        angle
                    },
                    at as usize,
                )
            };
            let spots: Vec<_> = inside
                .iter()
                .flat_map(|&i| [spot(i), spot(i.saturating_sub(1))])
                .collect();
            let seen = self.nets[k].look(s, &spots);
            inside
                .iter()
                .zip(seen.chunks_exact(2))
                .map(|(&i, seen)| {
                    let belief = if flip {
                        -steps[i].belief
                    } else {
                        steps[i].belief
                    };
                    let mut row = self.nets[k].judge([&seen[0], &seen[1]], &features[i], belief);
                    if flip {
                        // 對調後的「右」是原本的左：組合反過來、分數變號
                        row.reverse();
                        row.iter_mut().for_each(|v| *v = -*v);
                    }
                    row
                })
                .collect()
        };
        let next = AtomicUsize::new(0);
        let stopped = || cancel.is_some_and(|c| c.load(Ordering::Relaxed));
        let threads = std::thread::available_parallelism()
            .map_or(4, |n| n.get())
            .min(jobs.len());
        let mut done: Vec<(usize, Vec<[f32; COMBOS]>)> = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..threads)
                .map(|_| {
                    scope.spawn(|| {
                        let mut scratch = Scratch::new();
                        let mut mine = vec![];
                        while !stopped() {
                            let j = next.fetch_add(1, Ordering::Relaxed);
                            let Some(&job) = jobs.get(j) else { break };
                            mine.push((j, run(&mut scratch, job)));
                        }
                        mine
                    })
                })
                .collect();
            workers
                .into_iter()
                .flat_map(|w| w.join().unwrap())
                .collect()
        });
        if stopped() {
            return None;
        }
        // 照固定順序加總，和哪個執行緒先算完無關
        done.sort_by_key(|(j, _)| *j);
        let share = 1.0 / (2 * self.nets.len()) as f32;
        for (j, rows) in &done {
            for (&i, row) in windows[jobs[*j].0].1.iter().zip(rows) {
                for (o, v) in out[i].iter_mut().zip(row) {
                    *o += v * share;
                }
            }
        }
        Some(out)
    }

    /// 整首一起選之後要換手的步驟；`scores` 是 [`Self::scores`] 算出來的。
    pub fn changes(&self, input: &ShapeInput, scores: &[[f32; COMBOS]]) -> Vec<usize> {
        input
            .steps
            .iter()
            .zip(right_probability(scores))
            .enumerate()
            .filter(|(_, (step, right))| match step.hand {
                1 => 1.0 - right > self.flip_at,
                -1 => *right > self.flip_at,
                _ => false,
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// 把分數收成標注頁「動態預填」要用的資料。
    pub fn outlook(
        &self,
        chart: &Chart,
        input: &ShapeInput,
        scores: &[[f32; COMBOS]],
    ) -> HandOutlook {
        let steps = input.steps.iter().map(|s| {
            let part = if s.track { "track" } else { "hand" };
            format!("{}:{part}", chart.notes[s.note].id)
        });
        HandOutlook {
            steps: steps.collect(),
            scores: pack(scores),
            flip_at: self.flip_at,
        }
    }
}

/// 每一步用右手的機率：把整首所有走法一起算（狀態是前 `MEMORY` 步的手，往前、往後各走一趟）。
pub fn right_probability(scores: &[[f32; COMBOS]]) -> Vec<f64> {
    right_probability_given(scores, &[])
}

/// 同 [`right_probability`]，但 `known` 裡有手的步驟就是用那隻手（沒列到的當成還不知道）。
fn right_probability_given(scores: &[[f32; COMBOS]], known: &[Option<Hand>]) -> Vec<f64> {
    type State = [f64; COMBOS];
    /// 兩個對數機率相加。
    fn join(a: f64, b: f64) -> f64 {
        let (high, low) = if a > b { (a, b) } else { (b, a) };
        if low == f64::NEG_INFINITY {
            high
        } else {
            high + (low - high).exp().ln_1p()
        }
    }
    let gain = |i: usize, combo: usize, right: usize| match known.get(i).copied().flatten() {
        Some(hand) if hand.index() != right => f64::NEG_INFINITY,
        _ => f64::from(scores[i][combo]) * if right == 1 { 0.5 } else { -0.5 },
    };
    let step = |combo: usize, right: usize| (combo << 1 | right) & (COMBOS - 1);
    let settle = |state: &mut State| {
        let top = state.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        state.iter_mut().for_each(|v| *v -= top);
    };
    let n = scores.len();
    let mut before = Vec::with_capacity(n);
    let mut state = [0f64; COMBOS];
    for i in 0..n {
        before.push(state);
        let mut next = [f64::NEG_INFINITY; COMBOS];
        for combo in 0..COMBOS {
            for right in 0..2 {
                let to = &mut next[step(combo, right)];
                *to = join(*to, state[combo] + gain(i, combo, right));
            }
        }
        settle(&mut next);
        state = next;
    }
    let mut out = vec![0.0; n];
    let mut after = [0f64; COMBOS];
    for i in (0..n).rev() {
        let mut side = [f64::NEG_INFINITY; 2];
        let mut previous = [f64::NEG_INFINITY; COMBOS];
        for combo in 0..COMBOS {
            for right in 0..2 {
                let rest = gain(i, combo, right) + after[step(combo, right)];
                side[right] = join(side[right], before[i][combo] + rest);
                previous[combo] = join(previous[combo], rest);
            }
        }
        out[i] = 1.0 / (1.0 + (side[0] - side[1]).exp());
        settle(&mut previous);
        after = previous;
    }
    out
}

// ---- 標注的「動態預填」：改一顆的手，後面還沒確認的預填跟著換手 ----

/// 每一步在「前 `MEMORY` 步的各種左右組合」下，這一步偏向右手多少。跟著分析結果回給前端保存，
/// 標注者改了一顆的手，就能馬上重算後面，不必再跑網路。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandOutlook {
    /// 每一步是哪顆的哪個部分：`<音符 id>:hand`（接觸）、`<音符 id>:track`（滑行），依時間。
    pub steps: Vec<String>,
    /// 每步 `COMBOS` 個分數；一個分數一個 byte（單位 `SCORE_UNIT`），寫成十六進位。
    pub scores: String,
    /// 另一隻手的機率超過多少才換手。
    pub flip_at: f64,
}

/// 分數存進結果時的單位。實際分數在 ±12.1 以內，一個 byte 裝得下；用標過的譜面模擬，
/// 和不取整的結果幾乎一樣。
const SCORE_UNIT: f32 = 0.1;

fn pack(scores: &[[f32; COMBOS]]) -> String {
    let mut out = String::with_capacity(scores.len() * COMBOS * 2);
    for v in scores.iter().flatten() {
        let byte = (v / SCORE_UNIT).round().clamp(-127.0, 127.0) as i8 as u8;
        for digit in [byte >> 4, byte & 15] {
            out.push(char::from(b"0123456789abcdef"[usize::from(digit)]));
        }
    }
    out
}

fn unpack(text: &str) -> Option<Vec<[f32; COMBOS]>> {
    let digit = |b: u8| char::from(b).to_digit(16);
    let mut values = Vec::with_capacity(text.len() / 2);
    for pair in text.as_bytes().chunks(2) {
        let &[high, low] = pair else { return None };
        let byte = (digit(high)? << 4 | digit(low)?) as u8;
        values.push(f32::from(byte as i8) * SCORE_UNIT);
    }
    let rows = values.chunks(COMBOS);
    rows.map(|row| row.try_into().ok()).collect()
}

/// 標注者改了手，問後面哪些步驟該跟著換。三份手都和 `outlook.steps` 一一對應，沒有的是 null。
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FollowRequest {
    pub outlook: HandOutlook,
    /// 改之前確定的手：真人確認過的步驟，加上這次改的那一步原本的手。
    pub before: Vec<Option<Hand>>,
    /// 改之後確定的手：同上，這次改的那一步換成新的手。
    pub after: Vec<Option<Hand>>,
    /// 可以跟著換的步驟（還沒確認的預填）目前的手。
    pub drafts: Vec<Option<Hand>>,
}

/// 改之前和改之後，用另一隻手的機率要差多少，才算是因為這一改而換手。
const FOLLOW_SHIFT: f64 = 0.4;

/// 改了一顆之後該跟著換手的步驟（`outlook.steps` 裡的名稱）。
///
/// 改之前和改之後各把整首算一次：原本認為是目前這隻手、改了之後另一隻手的機率超過 `flip_at`，
/// 而且比原本多 `FOLLOW_SHIFT` 以上的才換。只看左右手的習慣，不重新求解，所以不保證動作做得到。
pub fn follow_edit(request: &FollowRequest) -> Result<Vec<String>, String> {
    let FollowRequest {
        outlook,
        before,
        after,
        drafts,
    } = request;
    let scores = unpack(&outlook.scores).ok_or("分數的格式不對")?;
    let n = outlook.steps.len();
    if [scores.len(), before.len(), after.len(), drafts.len()] != [n; 4] {
        return Err(format!(
            "步驟有 {n} 個，但分數有 {} 步、手有 {}／{}／{} 個",
            scores.len(),
            before.len(),
            after.len(),
            drafts.len()
        ));
    }
    let old = right_probability_given(&scores, before);
    let new = right_probability_given(&scores, after);
    let follows = |i: usize| {
        let Some(hand) = drafts[i] else { return false };
        let other = |right: f64| if hand == Hand::R { 1.0 - right } else { right };
        let (old, new) = (other(old[i]), other(new[i]));
        old < 0.5 && new > outlook.flip_at && new - old > FOLLOW_SHIFT
    };
    Ok((0..n)
        .filter(|&i| follows(i))
        .map(|i| outlook.steps[i].clone())
        .collect())
}

// ---- 沒把握的地方：模型對目前這隻手不到 `SURE` 把握的步驟，提醒人先檢查 ----

/// 問哪些地方沒把握。兩份手都和 `outlook.steps` 一一對應，沒有的是 null。
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoubtRequest {
    pub outlook: HandOutlook,
    /// 真人確認過的手。其他步驟會照這些手重算，所以確認了關鍵的一步，附近常常就跟著有把握了。
    pub known: Vec<Option<Hand>>,
    /// 目前的手。
    pub hands: Vec<Option<Hand>>,
}

/// 對目前的手不到這個把握，就算沒把握。用沒訓練過的 90 首標過的譜面模擬，照這個標準檢查，每首大約看
/// 31 步，選錯的手從 12 步減到 2.3 步（0.9 時看 22 步、剩 4 步）。
const SURE: f64 = 0.95;
/// 兩個沒把握的步驟相隔不超過這麼多步，就算同一處。
const SPOT_GAP: usize = 4;

/// 目前的手有哪些地方沒把握。每一處列出沒把握的那幾步（`outlook.steps` 裡的名稱），依時間排；
/// 確認過的步驟不會再列出來。
pub fn doubtful_spots(request: &DoubtRequest) -> Result<Vec<Vec<String>>, String> {
    let steps = &request.outlook.steps;
    let sure = confidence(request)?;
    let mut spots: Vec<Vec<String>> = Vec::new();
    let mut last = 0;
    for i in (0..steps.len()).filter(|&i| sure[i].is_some_and(|p| p < SURE)) {
        let step = steps[i].clone();
        match spots.last_mut() {
            Some(spot) if i - last <= SPOT_GAP => spot.push(step),
            _ => spots.push(vec![step]),
        }
        last = i;
    }
    Ok(spots)
}

/// 模型對每一步目前的手有幾成把握；確認過的、沒有手的步驟是 None。
pub fn confidence(request: &DoubtRequest) -> Result<Vec<Option<f64>>, String> {
    let DoubtRequest {
        outlook,
        known,
        hands,
    } = request;
    let scores = unpack(&outlook.scores).ok_or("分數的格式不對")?;
    let n = outlook.steps.len();
    if [scores.len(), known.len(), hands.len()] != [n; 3] {
        return Err(format!(
            "步驟有 {n} 個，但分數有 {} 步、手有 {}／{} 個",
            scores.len(),
            known.len(),
            hands.len()
        ));
    }
    let right = right_probability_given(&scores, known);
    let sure = |i: usize| match (known[i], hands[i]) {
        (None, Some(Hand::R)) => Some(right[i]),
        (None, Some(Hand::L)) => Some(1.0 - right[i]),
        _ => None,
    };
    Ok((0..n).map(sure).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gelu_matches_the_exact_one() {
        // 高斯分布的累積用積分算，和近似比
        let mut worst = 0f64;
        for i in -800..=800 {
            let x = f64::from(i) / 100.0;
            let steps = 4000;
            let width = x / steps as f64;
            let area: f64 = (0..steps)
                .map(|k| {
                    let at = (k as f64 + 0.5) * width;
                    (-at * at / 2.0).exp() * width
                })
                .sum();
            let exact = x * (0.5 + area / (2.0 * std::f64::consts::PI).sqrt());
            let mut got = [x as f32];
            gelu(&mut got);
            assert_eq!(got[0].to_bits(), gelu_one(x as f32).to_bits(), "x = {x}");
            worst = worst.max((f64::from(got[0]) - exact).abs());
        }
        assert!(worst < 1.5e-6, "最大誤差 {worst:e}");
    }

    #[test]
    fn fast_sums_are_bit_identical() {
        // 有 AVX2 時走另一條路，結果的位元要相同
        let noise = |i: usize| ((i * 7919 % 1013) as f32 / 1013.0 - 0.5) * 3.7;
        let input: Vec<f32> = (0..4096).map(noise).collect();
        let taps = Taps::new((0..723).map(|j| j * 37 % 4000));
        let weights: Vec<f32> = (0..723).map(|j| noise(j * 31 + 5)).collect();
        let (mut a, mut b) = ([0.25; TILE], [0.25; TILE]);
        taps.add(&input, &weights, &mut a);
        add_portable(&input, &taps.offsets, &weights, &mut b);
        assert_eq!(a.map(f32::to_bits), b.map(f32::to_bits));
    }

    #[test]
    fn whole_song_probability_matches_brute_force() {
        // 10 步、每一種走法都列出來加總；第二輪指定其中三步的手，只算符合的走法
        let n = 10;
        let scores: Vec<[f32; COMBOS]> = (0..n)
            .map(|i| std::array::from_fn(|c| ((i * 131 + c * 57) % 97) as f32 / 20.0 - 2.4))
            .collect();
        let mut some = vec![None; n];
        (some[2], some[3], some[8]) = (Some(Hand::R), Some(Hand::L), Some(Hand::L));
        for known in [vec![], some] {
            let (mut right, mut total) = (vec![0f64; n], 0f64);
            for start in 0..COMBOS {
                for path in 0..1usize << n {
                    let fits = |(i, k): (usize, &Option<Hand>)| {
                        k.is_none_or(|hand| hand.index() == path >> i & 1)
                    };
                    if !known.iter().enumerate().all(fits) {
                        continue;
                    }
                    let (mut combo, mut sum) = (start, 0f64);
                    for (i, row) in scores.iter().enumerate() {
                        let hand = path >> i & 1;
                        sum += f64::from(row[combo]) * (hand as f64 - 0.5);
                        combo = (combo << 1 | hand) & (COMBOS - 1);
                    }
                    let p = sum.exp();
                    total += p;
                    for (i, r) in right.iter_mut().enumerate() {
                        *r += p * (path >> i & 1) as f64;
                    }
                }
            }
            let got = right_probability_given(&scores, &known);
            for (got, want) in got.iter().zip(&right) {
                assert!(
                    (got - want / total).abs() < 1e-9,
                    "{got} ≠ {}",
                    want / total
                );
            }
        }
    }

    /// 兩手輪流的一串（上一步是右手就偏好左手，反過來也一樣）。
    fn alternating(n: usize) -> HandOutlook {
        let row = std::array::from_fn(|combo| if combo & 1 == 1 { -6.0 } else { 6.0 });
        HandOutlook {
            steps: (0..n).map(|i| format!("n{i}:hand")).collect(),
            scores: pack(&vec![row; n]),
            flip_at: 0.6,
        }
    }

    fn hands(text: &str) -> Vec<Option<Hand>> {
        text.chars()
            .map(|c| match c {
                'L' => Some(Hand::L),
                'R' => Some(Hand::R),
                _ => None,
            })
            .collect()
    }

    fn follow(before: &str, after: &str, drafts: &str) -> Vec<String> {
        follow_edit(&FollowRequest {
            outlook: alternating(before.len()),
            before: hands(before),
            after: hands(after),
            drafts: hands(drafts),
        })
        .unwrap()
    }

    #[test]
    fn later_drafts_follow_an_edit() {
        // 右左右左右左，第一步改成左：後面整串跟著反過來
        assert_eq!(
            follow("R.....", "L.....", ".LRLRL"),
            ["n1:hand", "n2:hand", "n3:hand", "n4:hand", "n5:hand"]
        );
        // 再改回右手：剛才換過的全部換回來
        assert_eq!(
            follow("L.....", "R.....", ".RLRLR"),
            ["n1:hand", "n2:hand", "n3:hand", "n4:hand", "n5:hand"]
        );
        // 改成的手和後面本來就合：不動
        assert!(follow("R.....", "L.....", ".RLRLR").is_empty());
    }

    #[test]
    fn confirmed_and_blank_steps_never_follow() {
        // 第三步確認過是右手：後面的依據是它，不跟著第一步換
        assert!(follow("R.R...", "L.R...", "...LRL").is_empty());
        // 沒有手的步驟、不在 drafts 裡的步驟不會出現在結果裡
        assert_eq!(follow("R.....", "L.....", "..R..."), ["n2:hand"]);
    }

    fn doubts(outlook: &HandOutlook, known: &str, now: &str) -> Vec<Vec<String>> {
        doubtful_spots(&DoubtRequest {
            outlook: outlook.clone(),
            known: hands(known),
            hands: hands(now),
        })
        .unwrap()
    }

    #[test]
    fn confirming_one_step_settles_the_rest_of_the_spot() {
        // 只知道要左右輪流、不知道從哪隻手開始：每一步都沒把握，連在一起算一處
        let all = ["n0:hand", "n1:hand", "n2:hand", "n3:hand", "n4:hand"];
        let outlook = alternating(5);
        assert_eq!(doubts(&outlook, ".....", "RLRLR"), [all]);
        // 確認第一步是右手：後面跟著確定，整處都不用再看
        assert!(doubts(&outlook, "R....", "RLRLR").is_empty());
        // 第一步其實是左手：後面全部和它不合，確認過的那一步不再列出來
        assert_eq!(doubts(&outlook, "L....", "LLRLR"), [&all[1..]]);
    }

    #[test]
    fn under_95_percent_is_doubtful() {
        // 2.9 分是 94.8% 的把握，3.0 分是 95.3%
        let outlook = HandOutlook {
            steps: vec!["n0:hand".into(), "n1:hand".into()],
            scores: pack(&[[2.9; COMBOS], [3.0; COMBOS]]),
            flip_at: 0.6,
        };
        assert_eq!(doubts(&outlook, "..", "RR"), [["n0:hand"]]);
    }

    #[test]
    fn nearby_doubts_make_one_spot() {
        // 只有第 2、6、11 步分不出左右，其他一定是右手
        let n = 14;
        let rows: Vec<[f32; COMBOS]> = (0..n)
            .map(|i| [if [2, 6, 11].contains(&i) { 0.0 } else { 9.0 }; COMBOS])
            .collect();
        let outlook = HandOutlook {
            steps: (0..n).map(|i| format!("n{i}:hand")).collect(),
            scores: pack(&rows),
            flip_at: 0.6,
        };
        let (none, right) = (".".repeat(n), "R".repeat(n));
        let want = [vec!["n2:hand", "n6:hand"], vec!["n11:hand"]];
        assert_eq!(doubts(&outlook, &none, &right), want);
        // 沒有手的步驟不列；用了很不可能的那隻手也算沒把握
        assert_eq!(doubts(&outlook, &none, "RR.RRR.RRRR.RL"), [["n13:hand"]]);
        // 份數對不上時不猜
        let request = DoubtRequest {
            outlook,
            known: hands("..."),
            hands: hands(&right),
        };
        assert!(doubtful_spots(&request).is_err());
    }

    #[test]
    fn outlook_scores_survive_packing() {
        let scores: Vec<[f32; COMBOS]> = (0..3)
            .map(|i| std::array::from_fn(|c| (i * COMBOS + c) as f32 / 8.0 - 12.0))
            .collect();
        let text = pack(&scores);
        assert_eq!(text.len(), 3 * COMBOS * 2);
        let back = unpack(&text).unwrap();
        for (a, b) in scores.iter().flatten().zip(back.iter().flatten()) {
            assert!((a - b).abs() <= SCORE_UNIT / 2.0 + 1e-4, "{a} → {b}");
        }
        // 超出範圍的夾住，不會繞回另一邊
        assert_eq!(unpack(&pack(&[[99.0; COMBOS]])).unwrap()[0][0], 12.7);
        // 長度不對、不是十六進位：不當成分數
        assert!(unpack(&text[1..]).is_none());
        assert!(unpack(&text[2..]).is_none());
        assert!(unpack(&text.replace('0', "g")).is_none());
        let mut short = alternating(4);
        short.steps.pop();
        let request = FollowRequest {
            outlook: short,
            before: hands("...."),
            after: hands("...."),
            drafts: hands("...."),
        };
        assert!(follow_edit(&request).is_err());
    }

    #[test]
    fn angles_put_buttons_on_odd_cells() {
        let at = |turn: f64| {
            let a = turn * std::f64::consts::TAU;
            angle_cell(a.sin(), -a.cos())
        };
        // 1 號鍵在正上方往右 22.5 度，8 號鍵在往左 22.5 度；正上方是 D1
        assert_eq!(at(1.0 / 16.0), 1);
        assert_eq!(at(15.0 / 16.0), 15);
        assert_eq!(at(0.0), 0);
        assert_eq!(at(-1e-18), 0);
    }
}
