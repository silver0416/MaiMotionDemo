//! 同一份譜面只換手部限制、反覆重解時，從限制改變之前的地方接著走，不必每次從頭搜尋。
//!
//! Temoto 照修正後的手重解，走不下去就拿掉卡住處附近的修正再試；放寬鏈的每一種設定又各走一輪，
//! 一首歌常要走上百輪，每一輪前面的幾十秒都一模一樣。搜尋逐組往後走，每顆音符的限制與放寬只在
//! 輪到它時才看，所以兩輪搜尋在第一顆設定不同的音符之前，每一步都相同。這裡把走過的路隔一段留
//! 一份 beam：
//! - 從那顆音符之前的最後一份接著走，結果和從頭走完全相同；
//! - 上一次在那之前就走不下去的，這一次一定停在同一處，連走都不必走。
//!
//! 前提是「輪到它時才看」。之後要是讓搜尋提早看後面音符的限制或放寬，或多一項整首都會用到的設定，
//! 這裡的 Own、Whole 要一起改，不然接著走的結果會和從頭走不同。

use super::*;
use std::rc::Rc;

/// 至少展開這麼多次（beam 每個狀態平均）才再留一份：複製 beam 的花費約是這段搜尋的百分之幾。
const MARK_EVERY: u64 = 40;
/// 越早的留得越疏：拿掉一份之後多走的路，最多是它後面本來就得重走的這麼多倍。重解幾乎都從上一次
/// 停的地方前面幾秒接起，遠的那幾份很少用到，留密了只是多佔記憶體。
const THIN: u64 = 3;
/// 兩輪設定不同的音符要比留下的那一份晚這麼多秒以上。同一刻的時間可能差在 EPS 內，所以取得比它大。
const APART: f64 = 1e-6;

thread_local! {
    /// 這個執行緒上反覆重解走過的路（見 Retrying）；None 是每次都從頭走。
    static WALKS: RefCell<Option<Vec<Walk>>> = const { RefCell::new(None) };
}

/// 反覆重解同一份譜面：譜面與設定不變，每次只換手部限制。結果和每次各自呼叫
/// [`solve_constrained`] 相同，只是不重走一樣的路。
pub struct Retrying<'a> {
    chart: &'a Chart,
    c: &'a SolverConfig,
    walks: Vec<Walk>,
}

impl<'a> Retrying<'a> {
    pub fn new(chart: &'a Chart, c: &'a SolverConfig) -> Self {
        Self {
            chart,
            c,
            walks: vec![],
        }
    }

    pub fn solve(&mut self, rules: &HandRules) -> Result<Vec<Solution>, Diagnostic> {
        /// 求解途中 panic 也要收走，這個執行緒之後解別的譜面才不會接到這一首的路。
        struct Lent<'a>(&'a mut Vec<Walk>, Option<Vec<Walk>>);
        impl Drop for Lent<'_> {
            fn drop(&mut self) {
                let outer = self.1.take();
                *self.0 = WALKS.with(|cell| cell.replace(outer)).unwrap_or_default();
            }
        }
        let walks = std::mem::take(&mut self.walks);
        let outer = WALKS.with(|cell| cell.replace(Some(walks)));
        let _lent = Lent(&mut self.walks, outer);
        solve_constrained(self.chart, self.c, rules)
    }
}

/// 整首都一樣的設定；有一項不同就不能沿用。譜面與其餘設定在 Retrying 裡本來就固定。
#[derive(PartialEq)]
struct Whole {
    palm_radius: f64,
    skip: Vec<SkippedPart>,
    rescue: Option<Vec<RescueSpan>>,
    no_gap: bool,
    pair_press: bool,
    follow_swaps: bool,
    /// 一手同按相鄰兩鍵的最後一次放寬重試；只有 pair_press 時才有差別。
    last_pass: bool,
}

/// 一顆音符的限制與放寬，輪到它時才看。
#[derive(PartialEq)]
struct Own {
    contact: Contact,
    track: Track,
}

/// 接觸那一刻起看的。
#[derive(PartialEq)]
struct Contact {
    /// 標註的手。
    hand: Option<Hand>,
    /// Hold 最早可以放手的時刻。
    release: f64,
}

/// 開始滑行那一刻起看的。
#[derive(PartialEq)]
struct Track {
    /// 標註的手。
    hands: Option<Vec<(f64, Hand)>>,
    /// 只限定開始滑的手時，限定到哪裡。
    open: Option<f64>,
    /// 可不可以提早離手。
    leaves: bool,
}

/// 放寬鏈裡的哪一輪；每一輪只留最近一次走過的路。
#[derive(Clone, Copy, PartialEq)]
struct Turn {
    palm_radius: f64,
    hold_early_release: bool,
    relaxed: bool,
    leaves: bool,
    /// 只在走不下去的地方附近放寬（見 solve_nearby）。
    nearby: bool,
    canonical: bool,
}

/// 某一組開始時的搜尋狀態。
pub(super) struct Mark {
    time: f64,
    pub cursor: usize,
    pub expansions: u64,
    pub beam: Vec<State>,
}

/// 一輪搜尋（solve_with）走過的路。
pub(super) struct Walk {
    turn: Turn,
    whole: Whole,
    /// 依 chart.notes 的順序。
    notes: Vec<Own>,
    /// 第一組照標準順序排會不一樣的時刻（見 CANONICAL_ORDER）；走過的部分都一樣時是 None。
    reordered: Option<f64>,
    marks: Vec<Rc<Mark>>,
    /// 走不下去的地方；走完了是 None。
    stuck: Option<Diagnostic>,
}

/// 開始一輪搜尋。不是在反覆重解時回傳 None；已經知道會停在哪裡時直接回傳那個診斷。
pub(super) fn begin(
    chart: &Chart,
    c: &SolverConfig,
    relaxed: bool,
    leave: Leave,
    rules: &HandRules,
) -> Result<Option<Walk>, Diagnostic> {
    WALKS.with(|cell| {
        let mut cell = cell.borrow_mut();
        let Some(walks) = cell.as_mut() else {
            return Ok(None);
        };
        let mut walk = Walk::new(chart, c, relaxed, leave, rules);
        // 可以接的路裡走得最遠的一份：(第幾輪, 留下的前幾份可以用)。
        let mut best: Option<(usize, usize)> = None;
        for (i, old) in walks.iter().enumerate() {
            let until = old.same_until(&walk, chart);
            if let Some(stuck) = &old.stuck {
                if stuck.time_seconds.is_some_and(|time| time < until) {
                    return Err(stuck.clone());
                }
            }
            let usable = old.marks.partition_point(|m| m.time < until);
            let reach = |(i, usable): (usize, usize)| walks[i].marks[usable - 1].cursor;
            if usable > 0 && best.is_none_or(|b| reach((i, usable)) > reach(b)) {
                best = Some((i, usable));
            }
        }
        if let Some((i, usable)) = best {
            walk.marks = walks[i].marks[..usable].to_vec();
            let time = walk.marks[usable - 1].time;
            walk.reordered = walks[i].reordered.filter(|at| *at < time);
        }
        // 這一輪走完會換成新的；先放掉舊的，省下後半段的記憶體。
        walks.retain(|old| old.turn != walk.turn);
        Ok(Some(walk))
    })
}

impl Walk {
    fn new(
        chart: &Chart,
        c: &SolverConfig,
        relaxed: bool,
        leave: Leave,
        rules: &HandRules,
    ) -> Self {
        let leaves = !matches!(leave, Leave::Never);
        let own = |n: &Note| Own {
            contact: Contact {
                hand: rules.contact.get(&n.id).copied(),
                release: if matches!(n.kind.as_str(), "hold" | "touchHold") {
                    earliest_release(n, c)
                } else {
                    n.end_seconds
                },
            },
            track: Track {
                hands: rules.track.get(&n.id).cloned(),
                open: rules.track_open.get(&n.id).copied(),
                leaves: leave.allows(n),
            },
        };
        Self {
            turn: Turn {
                palm_radius: c.palm_radius,
                hold_early_release: c.hold_early_release,
                relaxed,
                leaves,
                nearby: matches!(leave, Leave::Near(_))
                    || HOLD_SPANS.with(|cell| cell.borrow().is_some()),
                canonical: CANONICAL_ORDER.with(Cell::get),
            },
            whole: Whole {
                palm_radius: c.palm_radius,
                skip: rules.skip.clone(),
                rescue: rules.rescue.clone(),
                no_gap: rules.no_gap,
                pair_press: rules.pair_press,
                follow_swaps: rules.follow_swaps,
                last_pass: rules.pair_press && relaxed && leaves && c.hold_early_release,
            },
            notes: chart.notes.iter().map(own).collect(),
            reordered: None,
            marks: vec![],
            stuck: None,
        }
    }

    /// 照 `new` 的設定走，到哪個時刻之前每一步都和這一輪相同。
    fn same_until(&self, new: &Walk, chart: &Chart) -> f64 {
        if self.whole != new.whole {
            return f64::NEG_INFINITY;
        }
        let mut until = f64::INFINITY;
        if self.turn.canonical != new.turn.canonical {
            until = self.reordered.unwrap_or(until);
        }
        // 晚接觸只有 Touch 可以。
        let touch = self.turn.relaxed != new.turn.relaxed;
        for ((old, new), n) in self.notes.iter().zip(&new.notes).zip(&chart.notes) {
            if old.contact != new.contact
                || touch && matches!(n.kind.as_str(), "touch" | "touchHold")
            {
                until = until.min(n.time_seconds);
            }
            if old.track != new.track {
                until = until.min(n.motion_start.unwrap_or(n.time_seconds));
            }
        }
        until - APART
    }

    /// 從這一份接著走；None 是從頭走。
    pub(super) fn mark(&self) -> Option<&Mark> {
        self.marks.last().map(Rc::as_ref)
    }

    /// 開始走 cursor 這一組。離上一份夠遠就留一份，更早的留稀一點。
    pub(super) fn remember(&mut self, time: f64, cursor: usize, beam: &[State], expansions: u64) {
        let last = self.marks.last().map_or(0, |m| m.expansions);
        if expansions - last < MARK_EVERY * beam.len() as u64 {
            return;
        }
        self.marks.push(Rc::new(Mark {
            time,
            cursor,
            expansions,
            beam: beam.to_vec(),
        }));
        let mut k = self.marks.len() - 1;
        while k >= 2 {
            let later = self.marks[k].expansions;
            if later - self.marks[k - 2].expansions <= THIN * (expansions - later) {
                self.marks.remove(k - 1);
            }
            k -= 1;
        }
    }

    /// 這一刻的那一組照標準順序排會不一樣。
    pub(super) fn reorders(&mut self, time: f64) {
        self.reordered.get_or_insert(time);
    }

    /// 走完了，或停在 `stuck`：留給之後的重解。
    pub(super) fn finish(mut self, stuck: Option<&Diagnostic>) {
        self.stuck = stuck.cloned();
        WALKS.with(|cell| {
            if let Some(walks) = cell.borrow_mut().as_mut() {
                walks.push(self);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tap、Hold、Touch、Touch Hold、Slide、碰頭互換與 WiFi 都有的一段，接兩次。
    const BAR: &str = "1,8,2,7,3h[4:1],6,4/5,1-5[4:1],8,2/7,B3,E5,C,1/B4,8,2h[8:3]/7,3,4,6w2[4:1],,,,5,1/8,3>6[4:1],2,B1/B2/B8,7,6-2[8:1]/3,5,Ch[4:1],1,8,1-5[4:1]/8-4[4:1],,,,4/5,2,7,3,6,";

    fn chart() -> Chart {
        crate::parse_chart(&format!("(150){{8}}{BAR}{BAR}E"), 0.0)
            .unwrap()
            .chart
    }

    fn config() -> SolverConfig {
        SolverConfig {
            beam_width: 16,
            ..SolverConfig::v3()
        }
    }

    /// 照基座的手限制每一顆；中途換手的 Slide 與 WiFi 不限制，和 Temoto 一樣。
    fn follow(chart: &Chart, c: &SolverConfig) -> HandRules {
        let base = without_easing_swaps(|| solve(chart, c)).unwrap();
        let solution = &base[0];
        let mut rules = HandRules {
            rescue: Some(solution.rescued.clone()),
            no_gap: true,
            follow_swaps: true,
            ..HandRules::default()
        };
        for a in &solution.assignments {
            if a.part != "slide" {
                rules.contact.insert(a.note_id.clone(), a.hand);
            } else if rules
                .track
                .insert(a.note_id.clone(), vec![(f64::NEG_INFINITY, a.hand)])
                .is_some()
            {
                rules.track.insert(a.note_id.clone(), vec![]);
            }
        }
        rules.track.retain(|_, hands| !hands.is_empty());
        rules
    }

    fn told(result: &Result<Vec<Solution>, Diagnostic>) -> String {
        match result {
            Ok(solutions) => serde_json::to_string(solutions).unwrap(),
            Err(e) => serde_json::to_string(e).unwrap(),
        }
    }

    /// 一直換限制重解：做得到、做不到的結果（手順、軌跡、成本、提醒、停在哪裡）都和每次從頭解一樣。
    #[test]
    fn carrying_on_matches_starting_over() {
        let (chart, c) = (chart(), config());
        let mut rules = follow(&chart, &c);
        let ids: Vec<String> = chart.notes.iter().map(|n| n.id.clone()).collect();
        let mut retrying = Retrying::new(&chart, &c);
        let mut seed = 7u64;
        let mut pick = |n: usize| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        let (mut done, mut stuck, mut swapped) = (0, 0, 0);
        for round in 0..24 {
            let result = retrying.solve(&rules);
            assert_eq!(
                told(&result),
                told(&solve_constrained(&chart, &c, &rules)),
                "第 {round} 次"
            );
            let near = match &result {
                Ok(solutions) => {
                    done += 1;
                    swapped += usize::from(solutions[0].handovers.iter().any(|h| h.swap));
                    None
                }
                Err(e) => {
                    stuck += 1;
                    e.time_seconds
                }
            };
            match near {
                // 卡住就拿掉附近的限制再試，和 temoto::resolve 一樣
                Some(time) if round % 4 != 3 => {
                    for n in &chart.notes {
                        if (time - 0.5..=time + 0.05).contains(&n.time_seconds) {
                            rules.contact.remove(&n.id);
                            rules.track.remove(&n.id);
                        }
                    }
                }
                _ => {
                    for _ in 0..3 {
                        let id = &ids[pick(ids.len())];
                        if let Some(hand) = rules.contact.get_mut(id) {
                            *hand = hand.other();
                        }
                        if let Some(hands) = rules.track.get_mut(id) {
                            hands[0].1 = hands[0].1.other();
                        }
                    }
                }
            }
        }
        assert!(
            done >= 4 && stuck >= 4 && swapped > 0,
            "做得到 {done} 次（有互換 {swapped} 次）、做不到 {stuck} 次"
        );
    }

    /// 手一顆都沒換、只換了 follow_swaps 也不能沿用前一次走過的。候選只留一條，留下的那條有互換。
    #[test]
    fn changing_how_swaps_are_followed_starts_over() {
        let (chart, mut c) = (chart(), config());
        let mut rules = follow(&chart, &c);
        c.beam_width = 1;
        // 基座讓 1-5/8-4 交叉著出發，碰頭之後才不交叉；反過來就要靠互換
        let pairs = chart.notes.iter().filter(|n| {
            n.kind == "slide"
                && chart
                    .notes
                    .iter()
                    .any(|m| m.kind == "slide" && m.button == 8 && m.time_seconds == n.time_seconds)
        });
        for n in pairs {
            let hand = if n.button == 8 { Hand::L } else { Hand::R };
            rules.contact.insert(n.id.clone(), hand);
            rules
                .track
                .insert(n.id.clone(), vec![(f64::NEG_INFINITY, hand)]);
        }
        let mut retrying = Retrying::new(&chart, &c);
        let swaps = [true, false, true].map(|follow_swaps| {
            rules.follow_swaps = follow_swaps;
            let result = retrying.solve(&rules);
            assert_eq!(told(&result), told(&solve_constrained(&chart, &c, &rules)));
            result.is_ok_and(|s| s[0].handovers.iter().any(|h| h.swap))
        });
        assert_eq!(swaps, [true, false, true]);
    }

    /// 只重走改過的地方之後：前面留下的 beam 是同一份。停在改過的地方之前的，連走都不走。
    #[test]
    fn only_what_follows_the_change_is_walked_again() {
        let (chart, c) = (chart(), config());
        let mut rules = follow(&chart, &c);
        let mut retrying = Retrying::new(&chart, &c);
        let marks = |retrying: &Retrying| -> Vec<Rc<Mark>> {
            retrying
                .walks
                .iter()
                .flat_map(|w| w.marks.clone())
                .collect()
        };
        let flip = |rules: &mut HandRules, at: f64| {
            let note = chart
                .notes
                .iter()
                .find(|n| n.time_seconds > at - EPS)
                .unwrap();
            let hand = rules.contact.get_mut(&note.id).unwrap();
            *hand = hand.other();
            note.time_seconds
        };
        retrying.solve(&rules).unwrap();
        let before = marks(&retrying);
        let end = chart.notes.last().unwrap().time_seconds;
        let changed = flip(&mut rules, end);
        let _ = retrying.solve(&rules);
        let shared = marks(&retrying)
            .iter()
            .filter(|m| before.iter().any(|b| Rc::ptr_eq(b, m)))
            .map(|m| m.time)
            .fold(0.0, f64::max);
        assert!(shared > 0.8 * end && shared < changed, "{shared} / {end}");

        // 開頭那組 4/5 兩顆都交給左手一定做不到（沒有開放一手同按）；再改更後面的，停的地方不變
        let chord = |n: &&Note| (n.time_seconds - 1.2).abs() < 1e-6;
        for n in chart.notes.iter().filter(chord) {
            rules.contact.insert(n.id.clone(), Hand::L);
        }
        let stuck = retrying.solve(&rules).unwrap_err();
        let before = marks(&retrying);
        flip(&mut rules, end);
        let again = retrying.solve(&rules).unwrap_err();
        assert_eq!(told(&Err(again)), told(&Err(stuck)));
        let after = marks(&retrying);
        assert_eq!(before.len(), after.len());
        assert!(before.iter().zip(&after).all(|(a, b)| Rc::ptr_eq(a, b)));
    }
}
