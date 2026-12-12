//! 姿勢模型（docs/RULEBOOK.md §11）：解完之後，從兩隻手的軌跡推出身體、手肘與手掌方向。
//!
//! 只是顯示用的衍生資料：不參與搜尋與評分，同一份方案算出來的姿勢永遠相同。
//! 參數都是 Demo 的假設，不是完整的人體模型，也不代表真人實際怎麼站。
//!
//! 座標和盤面相同：圓心 (0,0)、半徑 1、y 向下；玩家站在盤面下方（y 為正的那一側）。
//! 角度一律是「從正上方起、順時針為正」的度數。

use crate::model::{MotionSegment, Point, Posture};

/// 取樣間隔（秒）。身體與手肘變化得慢，畫面在兩個取樣之間做線性內插。
pub const POSTURE_STEP_SECONDS: f64 = 1.0 / 30.0;

/// 姿勢模型的參數。長度的單位都是盤面半徑。
#[derive(Clone, Debug, PartialEq)]
pub struct PostureParams {
    /// 肩膀中心到盤面圓心的距離。身體沿著這個半徑的圓弧在盤面下方移動，站在正下方時就是肩膀連線的 y。
    pub body_y: f64,
    /// 身體中心到單側肩膀的距離。
    pub shoulder_half: f64,
    /// 上臂長：手肘軌道是以肩膀為圓心、這個長度為半徑的一段弧。
    pub upper_arm: f64,
    /// 前臂長（手肘到手的位置）。手伸得太遠或太近、手肘又到了軌道盡頭時，前臂在畫面上會變長或變短。
    pub forearm: f64,
    /// 手肘在軌道上的合法範圍：從正上方往外側轉的角度（度）。負的是往內側。
    pub elbow_min_degrees: f64,
    pub elbow_max_degrees: f64,
    /// 身體跟著兩手中點左右移動的比例與上限（肩膀中心的 x）。
    pub lean_gain: f64,
    pub lean_max: f64,
    /// 身體轉向圓心的程度：1 = 肩膀連線永遠正對圓心（人靠到左邊時，身體朝右上、面向盤面）。
    pub facing_gain: f64,
    /// 身體看前後多久的兩手位置（秒，單側）。身體比手慢，而且會在手到之前先靠過去。
    pub lean_window_seconds: f64,
    /// 手腕放鬆時的內八角度（度）。
    pub toe_in_degrees: f64,
    /// 前臂偏離放鬆角度時，手腕吸收掉的比例（0 = 手完全跟著前臂，1 = 手腕全部轉回來）。
    pub wrist_share: f64,
    /// 手腕最多能和前臂差幾度。
    pub wrist_max_degrees: f64,
}

impl Default for PostureParams {
    fn default() -> Self {
        Self {
            body_y: 2.2,
            shoulder_half: 0.55,
            upper_arm: 0.75,
            forearm: 1.55,
            elbow_min_degrees: -15.0,
            elbow_max_degrees: 125.0,
            lean_gain: 1.0,
            lean_max: 0.9,
            facing_gain: 1.0,
            lean_window_seconds: 0.4,
            toe_in_degrees: 10.0,
            wrist_share: 0.65,
            wrist_max_degrees: 35.0,
        }
    }
}

/// 手臂快伸直時放慢的範圍（盤面半徑）。
const STRAIGHTEN_EASE: f64 = 0.15;

/// 一隻手臂的姿勢。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArmPose {
    pub elbow: Point,
    /// 手掌（指尖）的方向。
    pub hand_degrees: f64,
}

/// 從正上方起、順時針為正的角度（弧度）。
fn bearing(from: Point, to: Point) -> f64 {
    (to.x - from.x).atan2(-(to.y - from.y))
}

/// 給定肩膀與手的位置，解出手肘與手掌方向。`left` 為 true 是左手臂；
/// `tilt_degrees` 是身體的朝向（面向圓心時靠左為正），手肘的合法範圍與手腕的放鬆角度都以傾斜後的身體為準。
///
/// 上臂、前臂兩段：手肘永遠彎向身體外側（不會折到身體內側），再夾進軌道的合法範圍；
/// 手掌方向是前臂方向經手腕修正後的結果。對手的位置是連續的：手移動一點點，角度也只變一點點。
pub fn arm_pose(
    left: bool,
    shoulder: Point,
    hand: Point,
    tilt_degrees: f64,
    params: &PostureParams,
) -> ArmPose {
    let tilt = tilt_degrees.to_radians();
    let side = if left { -1.0 } else { 1.0 };
    let upper = params.upper_arm;
    let fore = params.forearm;
    let reach = shoulder.distance(hand);
    // 兩段手臂接得起來的距離範圍；超出時手肘停在最接近的位置，前臂在畫面上伸縮。
    let near = (fore - upper).abs() + 1e-6;
    let far = upper + fore;
    // 快伸直時放慢：照公式算，伸直那一刻手肘會移得非常快（變化率無限大）。
    // 把「離伸直還差多少」在接近 0 的地方壓成平方，手肘就平順地靠到直線上。
    let slack = (far - reach).max(0.0);
    let eased = (slack * slack + STRAIGHTEN_EASE * STRAIGHTEN_EASE).sqrt() - STRAIGHTEN_EASE;
    let clamped = (far - eased).max(near);
    let cosine = (upper * upper + clamped * clamped - fore * fore) / (2.0 * upper * clamped);
    let bend = cosine.clamp(-1.0, 1.0).acos();
    // 以下的方向都是相對於傾斜後的身體。
    let toward_hand = bearing(shoulder, hand) - tilt;
    // 手肘相對正上方往外側轉了多少。
    let outward = (side * (toward_hand + side * bend)).clamp(
        params.elbow_min_degrees.to_radians(),
        params.elbow_max_degrees.to_radians(),
    );
    let elbow_bearing = tilt + side * outward;
    let elbow = Point {
        x: shoulder.x + upper * elbow_bearing.sin(),
        y: shoulder.y - upper * elbow_bearing.cos(),
    };
    // 內八的量：左手順時針、右手逆時針為正。
    let forearm_inward = (-side * (bearing(elbow, hand) - tilt)).to_degrees();
    let relaxed = params.toe_in_degrees;
    let wanted = relaxed + (forearm_inward - relaxed) * (1.0 - params.wrist_share);
    let hand_inward = wanted.clamp(
        forearm_inward - params.wrist_max_degrees,
        forearm_inward + params.wrist_max_degrees,
    );
    ArmPose {
        elbow,
        hand_degrees: tilt_degrees - side * hand_inward,
    }
}

/// 一隻手整段軌跡的折線（時間、位置），用來查任一時刻的位置。
struct HandTrack {
    times: Vec<f64>,
    points: Vec<Point>,
}

impl HandTrack {
    fn new(segments: &[MotionSegment]) -> Self {
        let mut times = Vec::new();
        let mut points = Vec::new();
        for segment in segments {
            for sample in &segment.samples {
                // 時間不往回走；相鄰兩段共用的邊界點留後面那個。
                if times.last().is_some_and(|&last| sample.time_seconds < last) {
                    continue;
                }
                times.push(sample.time_seconds);
                points.push(Point {
                    x: sample.x,
                    y: sample.y,
                });
            }
        }
        Self { times, points }
    }

    fn range(&self) -> Option<(f64, f64)> {
        Some((*self.times.first()?, *self.times.last()?))
    }

    /// `cursor` 是上次查到的位置；時間只會往後查，所以整段軌跡只走一遍。
    fn at(&self, time: f64, cursor: &mut usize) -> Option<Point> {
        if self.times.is_empty() {
            return None;
        }
        while *cursor + 1 < self.times.len() && self.times[*cursor + 1] <= time {
            *cursor += 1;
        }
        let here = self.points[*cursor];
        if *cursor + 1 >= self.times.len() || time <= self.times[*cursor] {
            return Some(here);
        }
        let next = self.points[*cursor + 1];
        let span = self.times[*cursor + 1] - self.times[*cursor];
        let ratio = ((time - self.times[*cursor]) / span).clamp(0.0, 1.0);
        Some(Point {
            x: here.x + (next.x - here.x) * ratio,
            y: here.y + (next.y - here.y) * ratio,
        })
    }
}

/// 前後一小段時間內的加權平均（越接近當下越重）。
fn smooth(values: &[f64], params: &PostureParams) -> Vec<f64> {
    let radius = (params.lean_window_seconds / POSTURE_STEP_SECONDS).round() as isize;
    let count = values.len() as isize;
    (0..count)
        .map(|index| {
            let mut sum = 0.0;
            let mut weight_sum = 0.0;
            for offset in -radius..=radius {
                let at = index + offset;
                if at < 0 || at >= count {
                    continue;
                }
                let phase = offset as f64 / (radius as f64 + 1.0);
                let weight = 0.5 * (1.0 + (std::f64::consts::PI * phase).cos());
                sum += values[at as usize] * weight;
                weight_sum += weight;
            }
            if weight_sum > 0.0 {
                sum / weight_sum
            } else {
                0.0
            }
        })
        .collect()
}

/// 身體：每個取樣的肩膀中心與身體的朝向（弧度，從正上方起順時針為正）。
/// 人會整個靠到手那一側：肩膀中心沿著盤面外圍的圓弧移動，並且轉過來面向圓心，
/// 所以靠到左邊時身體朝右上，兩隻手都能用正手的方向伸進盤面。
fn body_track(middle: &[Point], params: &PostureParams) -> Vec<(Point, f64)> {
    let xs = smooth(&middle.iter().map(|p| p.x).collect::<Vec<_>>(), params);
    let radius = params.body_y;
    xs.iter()
        .map(|&x| {
            let shift = (x * params.lean_gain).clamp(-params.lean_max, params.lean_max);
            let centre = Point {
                x: shift,
                y: (radius * radius - shift * shift).max(0.0).sqrt(),
            };
            let facing = bearing(centre, Point { x: 0.0, y: 0.0 }) * params.facing_gain;
            (centre, facing)
        })
        .collect()
}

fn round_to(value: f64, places: f64) -> f32 {
    ((value * places).round() / places) as f32
}

/// 用預設參數算出一份方案的姿勢。兩手都沒有軌跡時回傳 None。
pub fn compute_posture(left: &[MotionSegment], right: &[MotionSegment]) -> Option<Posture> {
    compute_posture_with(left, right, &PostureParams::default())
}

pub fn compute_posture_with(
    left: &[MotionSegment],
    right: &[MotionSegment],
    params: &PostureParams,
) -> Option<Posture> {
    let left_track = HandTrack::new(left);
    let right_track = HandTrack::new(right);
    let (start, end) = match (left_track.range(), right_track.range()) {
        (Some(a), Some(b)) => (a.0.min(b.0), a.1.max(b.1)),
        (Some(a), None) | (None, Some(a)) => a,
        (None, None) => return None,
    };
    if !start.is_finite() || !end.is_finite() || end < start {
        return None;
    }
    let count = ((end - start) / POSTURE_STEP_SECONDS).ceil() as usize + 1;
    // 只有一隻手有軌跡時，另一隻當作放在自己那一側的預設位置。
    let rest_left = Point { x: -0.45, y: 0.2 };
    let rest_right = Point { x: 0.45, y: 0.2 };
    let mut left_cursor = 0;
    let mut right_cursor = 0;
    let mut hands = Vec::with_capacity(count);
    for index in 0..count {
        let time = (start + index as f64 * POSTURE_STEP_SECONDS).min(end);
        let left_hand = left_track.at(time, &mut left_cursor).unwrap_or(rest_left);
        let right_hand = right_track
            .at(time, &mut right_cursor)
            .unwrap_or(rest_right);
        hands.push((left_hand, right_hand));
    }
    let middle: Vec<Point> = hands
        .iter()
        .map(|(l, r)| Point {
            x: (l.x + r.x) / 2.0,
            y: (l.y + r.y) / 2.0,
        })
        .collect();
    let body = body_track(&middle, params);
    let samples = hands
        .iter()
        .zip(&body)
        .map(|(&(left_hand, right_hand), &(centre, tilt))| {
            // 肩膀連線跟著上半身一起傾斜。
            let across = Point {
                x: params.shoulder_half * tilt.cos(),
                y: params.shoulder_half * tilt.sin(),
            };
            let left_shoulder = Point {
                x: centre.x - across.x,
                y: centre.y - across.y,
            };
            let right_shoulder = Point {
                x: centre.x + across.x,
                y: centre.y + across.y,
            };
            let tilt_degrees = tilt.to_degrees();
            let left_arm = arm_pose(true, left_shoulder, left_hand, tilt_degrees, params);
            let right_arm = arm_pose(false, right_shoulder, right_hand, tilt_degrees, params);
            [
                round_to(centre.x, 1000.0),
                round_to(centre.y, 1000.0),
                round_to(tilt_degrees, 10.0),
                round_to(left_arm.elbow.x, 1000.0),
                round_to(left_arm.elbow.y, 1000.0),
                round_to(left_arm.hand_degrees, 10.0),
                round_to(right_arm.elbow.x, 1000.0),
                round_to(right_arm.elbow.y, 1000.0),
                round_to(right_arm.hand_degrees, 10.0),
            ]
        })
        .collect();
    Some(Posture {
        start_seconds: start,
        step_seconds: POSTURE_STEP_SECONDS,
        shoulder_half: params.shoulder_half,
        upper_arm: params.upper_arm,
        elbow_min_degrees: params.elbow_min_degrees,
        elbow_max_degrees: params.elbow_max_degrees,
        samples,
    })
}
