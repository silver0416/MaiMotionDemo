//! 手順決定之後，看每隻手實際打的一整串音，把不該滑的滑移改回抬手，把 Hold 放開後該直接滑出去的改成滑移。
//!
//! 搜尋途中只知道同一隻手的前一顆，換到隔壁鍵又夠緊就先當成滑移，一串敲擊中間剛好換到隔壁鍵時
//! 也會滑一下。真人只有刷鍵和來不及抬手時才貼著面板滑，所以等整首的手都定了，再回頭看前後文。
//! 搜尋時只有上一顆是 Tap 或手掌才會滑，按完 Hold 一律抬手，所以 Hold 放開後滑出去也在這裡補上。
//! 只改動作與對應的成本，不改分配，也不重排方案。門檻都是 Demo 假設。
use super::*;

/// 兩次接觸的間隔在這以內來不及抬手，一律維持滑移。
const NO_LIFT_SECONDS: f64 = 0.08;
/// 剛好三顆的刷鍵在這以內維持滑移；更慢時，前後若是同速的敲擊就跟著抬手。
const SHORT_RUN_SECONDS: f64 = 0.10;
/// 同方向連按每步到這麼久，一隻手就敲得過來，不管幾顆都要明顯比前後快才算刷鍵。
/// 手標譜面裡同一個鍵連按三下以上（只能敲，不能刷），每步 0.1125 秒以上時 99% 用一隻手，0.1 秒以內只有兩成；
/// 0.1 到 0.12 秒之間接在同速的音裡的，幾乎都是兩手輪流刷、或一隻手連刷四顆以上，照舊滑。
const STRIKE_SECONDS: f64 = 0.12;
/// 兩個間隔相差在較長者的這個比例以內，算同一個速度。
const SAME_PACE: f64 = 0.25;
/// 明顯比前後快：前後的間隔都至少是它的這個倍數。兩顆的短刷，和慢到敲得過來的刷鍵都要符合。
const HURRY: f64 = 1.5;
/// 另一隻手以這個速度以內（盤面半徑為 1，每秒）來得及，就算可以直接雙手交替。
/// 手標譜面裡同樣緊、卻分兩手按的相鄰兩鍵，95% 後一隻手的到位速度在 8.9 以內。
const ALTERNATE_SPEED: f64 = 9.0;
/// 相差在這以內的音算同一刻。
const SAME_MOMENT: f64 = 0.002;

/// 譜面上依序出現的時刻（只算要碰的音），以及每顆音在第幾個時刻。
struct Moments<'a> {
    times: Vec<f64>,
    at: BTreeMap<&'a str, usize>,
    notes: BTreeMap<&'a str, &'a Note>,
}

/// 同一隻手前後兩次接觸。
struct Step<'a> {
    from: &'a Note,
    to: &'a Note,
    /// 兩顆各在譜面的第幾個時刻。
    moments: (usize, usize),
    /// 兩個時刻的間隔，和實際接觸的時刻（Touch 可以晚一點接）。
    gap: f64,
    contact: (f64, f64),
    /// 滑過去的；`tail` 是滑移後半段的位置，前半段在它前一格。沒有後半段的是手還按著上一顆就得走，不能改。
    /// 短到和按一下 Tap 沒有差別的 Hold 也算，照 Tap 的規則決定滑不滑。
    slides: bool,
    tail: Option<usize>,
    /// 按完 Hold 放開後移過去的那一段（搜尋時一律當成抬手）。
    leave: Option<usize>,
}

impl<'a> Moments<'a> {
    fn new(chart: &'a Chart) -> Self {
        let mut order: Vec<&Note> = chart
            .notes
            .iter()
            .filter(|n| n.kind != "slide" || n.has_head)
            .collect();
        order.sort_by(|a, b| a.time_seconds.total_cmp(&b.time_seconds));
        let (mut times, mut at) = (Vec::<f64>::new(), BTreeMap::new());
        for note in order {
            if times
                .last()
                .is_none_or(|t| note.time_seconds - t >= SAME_MOMENT)
            {
                times.push(note.time_seconds);
            }
            at.insert(note.id.as_str(), times.len() - 1);
        }
        Self {
            times,
            at,
            notes: chart.notes.iter().map(|n| (n.id.as_str(), n)).collect(),
        }
    }

    /// 一隻手依序碰到的音，兩兩一步。
    fn steps(&self, segments: &[MotionSegment], c: &SolverConfig) -> Vec<Step<'a>> {
        let mut out = vec![];
        // 上一顆與它最後一段的位置、開始接觸的時刻。
        let mut last: Option<(&'a Note, usize, f64)> = None;
        for (i, segment) in segments.iter().enumerate() {
            let Some(id) = segment.note_id.as_deref() else {
                continue;
            };
            let note = self.notes[id];
            let mut start = segment.start_seconds;
            if let Some((from, at, since)) = last {
                if from.id == note.id {
                    start = since;
                } else if let (Some(&a), Some(&b)) =
                    (self.at.get(from.id.as_str()), self.at.get(id))
                {
                    let sliding = |k: usize| segments[k].mode == "glide";
                    let tail = (sliding(at) && at + 2 == i && sliding(at + 1)).then_some(at + 1);
                    let leave = (segments[at].mode == "hold"
                        && at + 2 == i
                        && segments[at + 1].mode == "travel"
                        && matches!(segment.mode.as_str(), "tap" | "glide" | "hold"))
                    .then_some(at + 1);
                    let brief = leave.is_some_and(|k| within_reach(&segments[k], c))
                        && from.end_seconds - from.time_seconds <= c.contact_seconds + EPS
                        && start - since < c.repetition_seconds - EPS;
                    out.push(Step {
                        from,
                        to: note,
                        moments: (a, b),
                        gap: self.times[b] - self.times[a],
                        contact: (since, start),
                        slides: tail.is_some() || sliding(at) && at + 1 == i || brief,
                        tail,
                        leave,
                    });
                }
            }
            last = Some((note, i, start));
        }
        out
    }

    /// 從 `first` 到 `last` 這幾步，前後的間隔（不分哪隻手）都明顯比較長。
    fn hurried(&self, first: &Step, last: &Step) -> bool {
        let (a, b) = (first.moments.0, last.moments.1);
        (a == 0 || self.times[a] - self.times[a - 1] >= HURRY * first.gap - EPS)
            && (b + 1 >= self.times.len()
                || self.times[b + 1] - self.times[b] >= HURRY * last.gap - EPS)
    }
}

/// 移過去的距離在滑移的範圍內。
fn within_reach(moving: &MotionSegment, c: &SolverConfig) -> bool {
    let to = moving.samples.last().unwrap().point();
    let distance = moving.samples[0].point().distance(to);
    distance > EPS && distance <= c.glide_distance
}

fn same_pace(a: f64, b: f64) -> bool {
    (a - b).abs() <= SAME_PACE * a.max(b) + EPS
}

/// 三顆往同一個方向：按鍵看轉向，含 Touch 時看夾角小於 90 度。
fn same_way(a: &Note, b: &Note, c: &Note) -> bool {
    if [a, b, c].iter().all(|n| n.touch_area.is_none()) {
        let turn = |p: &Note, q: &Note| (q.button + 8 - p.button) % 8;
        return turn(a, b) == turn(b, c) && matches!(turn(a, b), 1 | 7);
    }
    let (p, q, r) = (a.position, b.position, c.position);
    (q.x - p.x) * (r.x - q.x) + (q.y - p.y) * (r.y - q.y) > EPS
}

/// 後一步緊接著前一步。
fn joined(steps: &[Step], k: usize) -> bool {
    k + 1 < steps.len() && steps[k].to.id == steps[k + 1].from.id
}

/// 滑移的步驟裡，中間沒有別的音、同方向又同速的連續幾步（起、訖）。不在任何一段裡的滑移中間夾著別的音。
fn runs(steps: &[Step]) -> Vec<(usize, usize)> {
    let next_to = |k: usize| steps[k].slides && steps[k].moments.1 == steps[k].moments.0 + 1;
    let mut out = vec![];
    let mut first = 0;
    while first < steps.len() {
        let mut last = first;
        if next_to(first) {
            while joined(steps, last)
                && next_to(last + 1)
                && same_pace(steps[last].gap, steps[last + 1].gap)
                && same_way(steps[last].from, steps[last].to, steps[last + 1].to)
            {
                last += 1;
            }
            out.push((first, last));
        }
        first = last + 1;
    }
    out
}

/// 另一隻手：依序的步驟、動作，以及按一下要多久。
struct Other<'s, 'a> {
    steps: &'s [Step<'a>],
    segments: &'s [MotionSegment],
    contact: f64,
}

impl Other<'_, '_> {
    /// 改去按這顆來不來得及（過來和離開都算）；那時正碰著別的東西時為 None。
    fn in_time(&self, note: &Note) -> Option<bool> {
        let time = note.time_seconds;
        let touching = |s: &&MotionSegment| !matches!(s.mode.as_str(), "travel" | "idle");
        let split = self
            .segments
            .partition_point(|s| s.end_seconds <= time + EPS);
        let last = self.segments[..split].iter().rfind(touching);
        let next = self.segments[split..].iter().find(touching);
        if next.is_some_and(|s| s.start_seconds <= time + self.contact + EPS) {
            return None;
        }
        let near = |at: &MotionSample, seconds: f64| {
            at.point().distance(note.position) <= ALTERNATE_SPEED * seconds + EPS
        };
        Some(
            last.is_none_or(|s| near(s.samples.last().unwrap(), time - s.end_seconds))
                && next.is_none_or(|s| near(&s.samples[0], s.start_seconds - time - self.contact)),
        )
    }

    /// 兩顆的時刻都空著，而且來得及接走其中一顆、手臂不交叉：可以直接雙手交替，不是短刷。
    fn can_share(&self, step: &Step, hand: Hand) -> bool {
        let (Some(first), Some(second)) = (self.in_time(step.from), self.in_time(step.to)) else {
            return false;
        };
        let open = |mine: Point, theirs: Point| match hand {
            Hand::L => mine.x <= theirs.x + EPS,
            Hand::R => theirs.x <= mine.x + EPS,
        };
        let (a, b) = (step.from.position, step.to.position);
        first && open(b, a) || second && open(a, b)
    }

    /// 三個按鍵的前一刻與後一刻都同速，都是這隻手按的，而且就按在中間那顆或它的隔壁鍵（`near` 以內）：
    /// 中間那顆交給它就是一左一右的交替，不是短刷。手標譜面裡這種三顆，標記者都是兩手交替。
    fn weaves(&self, first: &Step, last: &Step, moments: &Moments, near: f64) -> bool {
        let (from, to) = (first.moments.0, last.moments.1);
        let middle = first.to;
        [first.from, middle, last.to]
            .iter()
            .all(|n| n.touch_area.is_none())
            && self.steps.iter().any(|s| {
                s.moments.0 + 1 == from
                    && s.moments.1 == to + 1
                    && same_pace(moments.times[from] - moments.times[from - 1], first.gap)
                    && same_pace(moments.times[to + 1] - moments.times[to], last.gap)
                    && [s.from, s.to]
                        .iter()
                        .all(|n| n.position.distance(middle.position) <= near + EPS)
            })
            && self.in_time(middle) == Some(true)
    }
}

/// 該改成抬手的步驟。`near` 是隔壁鍵的距離。
fn lifts(steps: &[Step], moments: &Moments, hand: Hand, other: &Other, near: f64) -> Vec<usize> {
    // 來不及抬手的、兩端都是 Touch 的照舊滑過去。
    let fixed = |s: &Step| {
        s.tail.is_none() && s.leave.is_none()
            || s.contact.1 - s.contact.0 <= NO_LIFT_SECONDS + EPS
            || s.from.touch_area.is_some() && s.to.touch_area.is_some()
    };
    let mut slides = vec![false; steps.len()];
    let mut short = vec![];
    for (first, last) in runs(steps) {
        let (start, end) = (&steps[first], &steps[last]);
        let slow = steps[first..=last]
            .iter()
            .any(|s| s.gap >= STRIKE_SECONDS - EPS);
        let keep = match last - first {
            0 => moments.hurried(start, end) && !other.can_share(start, hand),
            _ if slow && !moments.hurried(start, end) => false,
            1 if other.weaves(start, end, moments, near) => false,
            1 => {
                short.push((first, last));
                true
            }
            _ => true,
        };
        slides[first..=last].fill(keep);
    }
    for (k, step) in steps.iter().enumerate() {
        slides[k] |= step.slides && fixed(step);
    }
    // 剛好三顆的刷鍵接在同速的敲擊裡時，要等上面的都決定了才看得出前後是不是敲擊。
    let struck = |k: usize, beside: usize| {
        joined(steps, k.min(beside))
            && !slides[beside]
            && same_pace(steps[k].gap, steps[beside].gap)
    };
    let tied: Vec<(usize, usize)> = short
        .into_iter()
        .filter(|&(first, last)| {
            steps[first].gap.max(steps[last].gap) > SHORT_RUN_SECONDS + EPS
                && (first > 0 && struck(first, first - 1)
                    || last + 1 < steps.len() && struck(last, last + 1))
        })
        .collect();
    for (first, last) in tied {
        for k in first..=last {
            slides[k] = fixed(&steps[k]);
        }
    }
    (0..steps.len())
        .filter(|&k| steps[k].slides && !slides[k])
        .collect()
}

/// 按完 Hold 不抬手、直接滑到下一顆的步驟（`lifted` 是已經決定抬手的步驟）。
/// 短到和 Tap 沒有差別的，已經照 Tap 的規則決定了。其餘的放開不是敲擊，手本來就貼著面板，所以不看前後的節奏：
/// 來不及抬手，或下一顆起是同方向的刷鍵，就從 Hold 一路滑出去。只接一顆敲擊，或要先退回去再刷過來的，照舊抬手。
fn slide_offs(
    steps: &[Step],
    segments: &[MotionSegment],
    lifted: &[usize],
    c: &SolverConfig,
) -> Vec<usize> {
    let slides_off = |k: usize| {
        let step = &steps[k];
        let Some(leave) = step.leave.map(|i| &segments[i]) else {
            return false;
        };
        if step.slides {
            return !lifted.contains(&k);
        }
        let gap = leave.end_seconds - leave.start_seconds;
        let sweeps_on = || {
            joined(steps, k)
                && steps[k + 1].slides
                && !lifted.contains(&(k + 1))
                && same_way(step.from, step.to, steps[k + 1].to)
        };
        within_reach(leave, c)
            && gap < c.repetition_seconds - EPS
            && (gap <= NO_LIFT_SECONDS + EPS
                || step.from.touch_area.is_some() && step.to.touch_area.is_some()
                || sweeps_on())
    };
    (0..steps.len()).filter(|&k| slides_off(k)).collect()
}

/// 把兩隻手不該滑的滑移改成「按一下、抬手、移過去再按」，Hold 放開後該滑出去的改成滑移，並同步改寫成本與動作紀錄。
/// 有改動時回傳 true，呼叫端要重算跨手的成本與分數。
pub(super) fn settle(chart: &Chart, state: &mut State, c: &SolverConfig) -> bool {
    let mut motion = [0, 1].map(|i| state.arms[i].segments.to_vec());
    let concerns = |s: &MotionSegment| matches!(s.mode.as_str(), "glide" | "hold");
    if !motion.iter().flatten().any(concerns) {
        return false;
    }
    let moments = Moments::new(chart);
    let touched = state.assignments.to_vec();
    let steps = [0, 1].map(|i| moments.steps(&motion[i], c));
    let planned = [Hand::L, Hand::R].map(|hand| {
        let (mine, theirs) = (hand.index(), 1 - hand.index());
        let other = Other {
            steps: &steps[theirs],
            segments: &motion[theirs],
            contact: c.contact_seconds,
        };
        // 滑過去的路上順手碰到的 Touch，抬手就碰不到了。
        let brushes = |s: &Step| {
            touched.iter().any(|a| {
                a.hand == hand
                    && a.part == "contact"
                    && a.start_seconds > s.contact.0 + EPS
                    && a.start_seconds < s.contact.1 - EPS
            })
        };
        let mut lifted = lifts(&steps[mine], &moments, hand, &other, c.glide_distance);
        lifted.retain(|&k| !brushes(&steps[mine][k]));
        let slid = slide_offs(&steps[mine], &motion[mine], &lifted, c);
        (lifted, slid)
    });
    if planned
        .iter()
        .all(|(lifted, slid)| lifted.is_empty() && slid.is_empty())
    {
        return false;
    }
    let mut changed = BTreeMap::new();
    for (hand, (lifted, slid)) in [Hand::L, Hand::R].into_iter().zip(&planned) {
        let steps = &steps[hand.index()];
        let segments = &mut motion[hand.index()];
        // 滑出去的路線與時間不變，只是不離開面板。
        for step in slid.iter().map(|&k| &steps[k]) {
            segments[step.leave.unwrap()].mode = "glide".into();
            let key = (hand.index(), step.to.id.as_str());
            changed.insert(key, ActionKind::ContinuousContact);
        }
        // 按完 Hold 的本來就是抬手，不用改。
        for step in lifted.iter().map(|&k| &steps[k]) {
            let Some(tail) = step.tail else { continue };
            let from = segments[tail - 1].samples[0].point();
            let to = segments[tail].samples.last().unwrap().point();
            for (k, mode, end) in [(tail - 1, "tap", from), (tail, "travel", to)] {
                let segment = &mut segments[k];
                let samples = vec![
                    MotionSample::new(segment.start_seconds, from),
                    MotionSample::new(segment.end_seconds, end),
                ];
                for (samples, sign) in [(&segment.samples, -1.0), (&samples, 1.0)] {
                    let (distance, speed, side) = segment_terms(samples, hand, c);
                    state.cost.distance += sign * distance;
                    state.cost.speed += sign * speed;
                    state.cost.side += sign * side;
                }
                segment.mode = mode.into();
                segment.samples = samples;
            }
            // 長按開始不算連打，和搜尋時相同。
            if segments[tail + 1].mode != "hold" {
                let gap = step.to.time_seconds - step.from.time_seconds;
                state.cost.repetition +=
                    c.repetition_weight * (1.0 - gap / c.repetition_seconds).max(0.0).powi(2);
            }
            changed.insert((hand.index(), step.to.id.as_str()), ActionKind::Strike);
        }
        state.arms[hand.index()].segments = segments
            .drain(..)
            .fold(Chain::default(), |chain, segment| chain.push(segment));
    }
    state.actions =
        state
            .actions
            .to_vec()
            .into_iter()
            .fold(Chain::default(), |chain, mut event| {
                let id = event.note_id.as_deref().unwrap_or_default();
                if let (ActionKind::ContinuousContact | ActionKind::Strike, Some(kind)) =
                    (event.kind, changed.get(&(event.hand.index(), id)))
                {
                    event.kind = *kind;
                }
                chain.push(event)
            });
    true
}
