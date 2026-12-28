//! Transition audit: inspect physical events, not merely the reported score.
use super::*;
use crate::scoring_v3::ContactKey;
fn initial() -> State {
    State {
        v2: Default::default(),
        v3: Default::default(),
        actions: Default::default(),
        group_origin: 0,
        arms: [
            Arm {
                point: button(7),
                free: -1.,
                last_tap: None,
                segments: Default::default(),
            },
            Arm {
                point: button(2),
                free: -1.,
                last_tap: None,
                segments: Default::default(),
            },
        ],
        cost: Default::default(),
        assignments: Default::default(),
        handovers: Default::default(),
        palms: Default::default(),
        active_palms: [None, None],
        held_touch: [None, None],
        owners: Default::default(),
        wifi_pairs: Default::default(),
        engaged: Default::default(),
        pending: 0.,
        deposit: Default::default(),
        last_handover: Default::default(),
        used_touch_sweep: false,
        lenient_in_group: false,
        finished: Default::default(),
        suspended: Default::default(),
        resumed: Default::default(),
        used_early_slide: false,
        used_touch_group: false,
        rescue: false,
        no_gap: false,
        used_absorb: false,
        bundled: BTreeMap::new(),
        bundle_lead: BTreeMap::new(),
        used_bundle: false,
        carried: BTreeMap::new(),
        committed: BTreeMap::new(),
        used_carry: false,
        swept: BTreeMap::new(),
        used_sweep: false,
        used_pair_press: false,
        assign_mark: 0,
        forced_handovers: Default::default(),
        single_track: Default::default(),
        dropped: Default::default(),
    }
}
#[test]
fn slide_handover_remains_available_before_another_contact() {
    let c = SolverConfig::v3();
    for (source, allowed) in [
        ("(120){4}1-5[4:2],E", false),
        ("(120){4}1-5[4:2],{8},8,E", true),
    ] {
        let chart = parse_chart(source, 0.0).unwrap().chart;
        let ts = tasks(&chart, &c).unwrap();
        let mut slide = ts.iter().filter(|t| t.mode == "slide");
        let first = slide.next().unwrap();
        let second = slide.next().unwrap();
        let old = assign(&initial(), first, Hand::R, &chart, &c, false).remove(0);
        let switched = assign(&old, second, Hand::L, &chart, &c, false);
        assert_eq!(!switched.is_empty(), allowed);
        if allowed {
            let next = &switched[0];
            let h = next.handovers.last().unwrap();
            assert_eq!(h.from, Hand::R);
            assert_eq!(h.to, Hand::L);
            assert!((h.end_seconds - h.start_seconds - c.handover_seconds).abs() < EPS);
            assert_eq!(next.arms[Hand::R.index()].free, h.end_seconds);
        }
    }
}
#[test]
fn physical_strikes_and_glide_rewrite_keep_original_action() {
    let c = SolverConfig::v3();
    let chart = parse_chart("(240){24}1,2,3h[4:1],E", 0.).unwrap().chart;
    let ts = tasks(&chart, &c).unwrap();
    let mut s = initial();
    let context = v3::Context::new(&chart, &c).unwrap();
    for task in ts {
        let mut next = assign(&s, &task, Hand::R, &chart, &c, false).remove(0);
        context.update(&s, &mut next).unwrap();
        context.verify(&next).unwrap();
        s = next;
    }
    let actions = s.actions.to_vec();
    assert_eq!(actions.len(), 3);
    assert_eq!(actions[0].kind, ActionKind::Strike);
    assert_eq!(actions[1].kind, ActionKind::ContinuousContact);
    assert_eq!(actions[2].kind, ActionKind::ContinuousContact);
    assert_eq!(actions[0].note_id.as_deref(), Some("n0"));
    assert!(s.arms[1]
        .segments
        .to_vec()
        .iter()
        .any(|s| s.mode == "glide"));
    // Independent verification must detect corruption in an event-derived term.
    s.v3.parts.workload += 1.;
    assert_eq!(context.verify(&s).unwrap_err().code, "invalid_score");
}
#[test]
fn palm_is_one_action_and_extension_is_not_a_new_action() {
    let c = SolverConfig::v3();
    let chart = parse_chart("(120){8}Ch[4:2]/B1,B2,E", 0.).unwrap().chart;
    let ts = tasks(&chart, &c).unwrap();
    let group: Vec<_> = ts.iter().filter(|t| t.start == 0.).cloned().collect();
    let candidate = palm_candidates(&group, &chart, c.palm_radius)
        .into_iter()
        .find(|p| p.covered.len() == 2)
        .unwrap();
    let s = initial();
    let mut next = assign_palm(&s, &candidate, &group, Hand::R, &chart, &c, false).remove(0);
    let context = v3::Context::new(&chart, &c).unwrap();
    context.update(&s, &mut next).unwrap();
    context.verify(&next).unwrap();
    assert_eq!(next.actions.len, 1);
    assert_eq!(next.actions.last().unwrap().kind, ActionKind::Palm);
    assert_eq!(next.assignments.len, 2);
    let later = ts.iter().find(|t| t.start > 0.).unwrap();
    let mut extended = extend_palm_to_touch(&next, later, Hand::R, &chart, &c).unwrap();
    context.update(&next, &mut extended).unwrap();
    context.verify(&extended).unwrap();
    assert_eq!(extended.actions.len, 1);
    assert_eq!(extended.assignments.len, 3);
}
#[test]
fn slide_tracking_pickup_brush_and_duplicate_contact_add_no_action() {
    let c = SolverConfig::v3();
    let chart = parse_chart("(120){4}1-5[4:1],{16},E2,E", 0.).unwrap().chart;
    let ts = tasks(&chart, &c).unwrap();
    let context = v3::Context::new(&chart, &c).unwrap();
    let mut s = initial();
    for task in ts.iter().filter(|t| t.note == 0) {
        let mut next = assign(&s, task, Hand::R, &chart, &c, false).remove(0);
        context.update(&s, &mut next).unwrap();
        context.verify(&next).unwrap();
        s = next;
    }
    assert_eq!(s.actions.len, 1);
    // Only the slide head is a genuine contact: checkpoints never observe ownership.
    let owned = |s: &State| {
        s.v3.roles
            .ownership
            .entries()
            .map(|(k, e)| (k, e.owner))
            .collect::<Vec<_>>()
    };
    assert_eq!(owned(&s), [(ContactKey::Button(1), Hand::R)]);
    let touch = ts.iter().find(|t| t.note == 1).unwrap();
    let mut brushed = brush_touch(&s, touch, Hand::R, &chart, &c).unwrap();
    context.update(&s, &mut brushed).unwrap();
    context.verify(&brushed).unwrap();
    assert_eq!(brushed.actions.len, 1);
    assert_eq!(owned(&brushed), owned(&s));
    let chart = parse_chart("(120){4}1/1,E", 0.).unwrap().chart;
    let ts = tasks(&chart, &c).unwrap();
    let mut s = initial();
    for t in &ts {
        s = assign(&s, t, Hand::R, &chart, &c, false).remove(0);
    }
    assert_eq!(s.assignments.len, 2);
    assert_eq!(s.actions.len, 1);
}
#[test]
fn screen_sweep_records_continuous_contacts_in_each_hands_time_order() {
    let c = SolverConfig::v3();
    let source = format!(
        "(120){{4}}{},E",
        ["A", "B", "D", "E"]
            .into_iter()
            .flat_map(|area| (1..=8).map(move |i| format!("{area}{i}")))
            .chain(["C".into()])
            .collect::<Vec<_>>()
            .join("/")
    );
    let chart = parse_chart(&source, 0.).unwrap().chart;
    let ts = tasks(&chart, &c).unwrap();
    let s = initial();
    let mut next = assign_touch_sweep(&s, &ts, &chart, &c, false).unwrap();
    let context = v3::Context::new(&chart, &c).unwrap();
    context.update(&s, &mut next).unwrap();
    context.verify(&next).unwrap();
    // 33 顆各有接觸；同一高度的一排只算一個動作。
    assert_eq!(next.assignments.len, 33);
    assert!(next.actions.len < 33);
    for hand in [Hand::L, Hand::R] {
        let events: Vec<_> = next
            .actions
            .to_vec()
            .into_iter()
            .filter(|e| e.hand == hand)
            .collect();
        assert!(events
            .iter()
            .all(|e| e.kind == ActionKind::ContinuousContact));
        assert!(events
            .windows(2)
            .all(|p| p[1].time_seconds >= p[0].time_seconds));
        // 由上往下刷：y 向下增加。
        assert!(events
            .windows(2)
            .all(|p| p[1].point.y >= p[0].point.y - 1e-9));
        // 手掌沿半邊中線直直往下：移到最上面之後 x 不變、y 只增不減。
        let glide = next.arms[hand.index()]
            .segments
            .to_vec()
            .into_iter()
            .find(|s| s.mode == "glide")
            .unwrap();
        assert!(glide.samples[1..].windows(2).all(|p| {
            let (a, b) = (p[0].point(), p[1].point());
            (b.x - a.x).abs() < 1e-9 && b.y >= a.y
        }));
    }
    assert_eq!(next.v3.parts.jack_fatigue, 0.);
}

fn placed(l: u8, r: u8, travel: f64) -> State {
    let mut s = initial();
    s.arms[0].point = button(l);
    s.arms[1].point = button(r);
    s.v3.parts.travel = travel;
    s
}
#[test]
fn future_role_changes_rank_but_never_the_reported_score() {
    let c = SolverConfig::v3();
    let chart = parse_chart("(120){8}13,{16}2,2,{8}3,1,E", 0.)
        .unwrap()
        .chart;
    let context = v3::Context::new(&chart, &c).unwrap();
    // A: slightly cheaper now, both hands crowd the middle of the 1/3 phrase.
    // B: slightly more expensive now, hands already on the two anchors.
    let mut states = vec![placed(2, 2, 0.10), placed(1, 3, 0.12)];
    context.plan(&mut states, -0.05).unwrap();
    let (a, b) = (&states[0], &states[1]);
    assert!(a.v3.future.anchor_readiness > 0.);
    assert_eq!(b.v3.future.anchor_readiness, 0.);
    let rank = |s: &State| s.v3.rank_score.as_ref().unwrap().total();
    let score = |s: &State| s.v3.score.as_ref().unwrap().total();
    assert!(rank(b) < rank(a), "{} / {}", rank(b), rank(a));
    assert!(score(a) < score(b));
    for s in &states {
        assert!((score(s) - s.v3.parts.values().iter().sum::<f64>()).abs() < 1e-12);
        assert!((rank(s) - score(s) - s.v3.future.total()).abs() < 1e-12);
    }
    assert_eq!(v3::compare(a, b, true), std::cmp::Ordering::Less);
    let mut sorted = states.clone();
    sorted.sort_by(|x, y| v3::compare(x, y, false));
    assert_eq!(sorted[0].arms[0].point.distance(button(1)), 0.);
}
#[test]
fn return_readiness_keeps_the_helper_that_can_leave_the_cluster() {
    let c = SolverConfig::v3();
    let chart = parse_chart("(150){16}7,6,7,6,7,{8}2,E", 0.).unwrap().chart;
    let context = v3::Context::new(&chart, &c).unwrap();
    // After the last 6: the phrase finishes on 7, then the right side needs 2.
    let time = chart.notes[3].time_seconds;
    let mut states = vec![placed(7, 6, 0.), placed(7, 3, 0.)];
    context.plan(&mut states, time).unwrap();
    let (stuck, ready) = (&states[0], &states[1]);
    assert!(
        ready.v3.future.return_readiness < stuck.v3.future.return_readiness,
        "{:?} / {:?}",
        ready.v3.future,
        stuck.v3.future
    );
    assert_eq!(v3::compare(ready, stuck, false), std::cmp::Ordering::Less);
    assert_eq!(v3::compare(ready, stuck, true), std::cmp::Ordering::Equal);
}
#[test]
fn lookahead_window_is_bounded_by_groups_and_seconds() {
    let chart = parse_chart("(240){32}1,2,3,4,5,6,7,8,1,2,3,4,E", 0.)
        .unwrap()
        .chart;
    let look = v3::lookahead::Lookahead::from_chart(&chart);
    let w = look.window(-1e-3);
    assert_eq!(w.len(), v3::lookahead::LOOKAHEAD_MAX_GROUPS);
    let slow = parse_chart("(60){4}1,2,3,4,E", 0.).unwrap().chart;
    let look = v3::lookahead::Lookahead::from_chart(&slow);
    // 1 second apart: only the next onset within 0.8 s is visible.
    assert_eq!(look.window(0.5).len(), 1);
    assert_eq!(look.window(0.1).len(), 0);
    assert_eq!(look.revisit(ContactKey::Button(2), 0.5), Some(1.0));
}
/// 刷鍵每一步剛好 0.03 秒，手在下一顆的時刻才空出來：手已經固定（TemotoAI 照修正後的手重解）時
/// 可以滑過去，不必靠補救；沒開 no_gap 就和以前一樣走不下去。
#[test]
fn a_fixed_hand_slides_on_the_moment_it_is_free() {
    let c = SolverConfig::v3();
    let chart = parse_chart("(125){4}5h[4:3],{64}8,1,2,3,{4},,E", 0.)
        .unwrap()
        .chart;
    let hand = |n: &Note| if n.button == 5 { Hand::L } else { Hand::R };
    let mut rules = HandRules {
        contact: chart
            .notes
            .iter()
            .map(|n| (n.id.clone(), hand(n)))
            .collect(),
        rescue: Some(vec![]),
        ..HandRules::default()
    };
    assert!(solve_constrained(&chart, &c, &rules).is_err());
    rules.no_gap = true;
    let solutions = solve_constrained(&chart, &c, &rules).unwrap();
    assert!(solutions[0].rescued.is_empty() && solutions[0].skipped.is_empty());
    assert_eq!(solutions[0].assignments.len(), chart.notes.len());
}
/// 平常每 4 秒才留一份 beam，放寬範圍照樣剛好從走不下去的 1 秒前開始；補救過之後留得密一點。
/// 自己補救過才算到上限的，錯誤代碼要分得出來。
#[test]
fn rescue_starts_one_second_back_wherever_the_snapshots_are() {
    let chart = parse_chart("(120){4}1,E", 0.).unwrap().chart;
    let beam = [initial()];
    let times = |r: &Rescue| r.snapshots.iter().map(|s| s.time).collect::<Vec<_>>();
    let mut rescue = Rescue::new(RESCUE_LEVELS.len(), vec![]);
    for i in 0..=40 {
        let time = 0.25 * f64::from(i);
        assert_eq!(rescue.enter(time), None);
        rescue.remember(time, i as usize, &beam, None, 0);
    }
    assert_eq!(times(&rescue), [0.0, 4.0, 8.0]);
    assert_eq!(rescue.limit_code(), "search_limit");
    assert_eq!(rescue.rewind(10.0, &chart).unwrap().cursor, 32);
    let span = &rescue.spans[0];
    assert_eq!((span.from, span.to, span.level), (9.0, 10.5, 0));
    assert_eq!(rescue.limit_code(), RESCUE_LIMIT);
    for i in 32..=40 {
        let time = 0.25 * f64::from(i);
        assert_eq!(rescue.enter(time).is_some(), time >= 9.0);
        rescue.remember(time, i as usize, &beam, None, 0);
    }
    assert_eq!(times(&rescue), [0.0, 4.0, 8.0, 8.5, 9.0, 9.5, 10.0]);
    // 只用指定範圍的（TemotoAI 重解）沒有自己補救
    assert_eq!(Rescue::new(0, rescue.spans).limit_code(), "search_limit");
}
/// 餵給 Temoto 的基座碰頭時照舊各滑各的，解完開關要恢復原狀。
#[test]
fn the_base_shown_to_the_models_does_not_swap_to_uncross() {
    let chart = parse_chart("(120){4}1-5[4:1]/8-4[4:1],,,E", 0.)
        .unwrap()
        .chart;
    let handovers = || {
        solve(&chart, &SolverConfig::v3()).unwrap()[0]
            .handovers
            .len()
    };
    assert_eq!(without_easing_swaps(handovers), 0);
    assert_eq!(handovers(), 2);
}
/// 限制的是開始滑的手時（follow_swaps），互換之後該用的手跟著對調；標註不設，整條都要是那隻手。
#[test]
fn a_fixed_starting_hand_follows_the_swap() {
    let c = SolverConfig::v3();
    let chart = parse_chart("(120){4}1-5[4:1]/8-4[4:1],,,E", 0.)
        .unwrap()
        .chart;
    let hands = [Hand::R, Hand::L].map(|hand| vec![(f64::NEG_INFINITY, hand)]);
    let ids = chart.notes.iter().map(|n| n.id.clone());
    let mut rules = HandRules {
        track: ids.zip(hands).collect(),
        ..HandRules::default()
    };
    for (follow_swaps, handovers) in [(false, 0), (true, 2)] {
        rules.follow_swaps = follow_swaps;
        let solutions = solve_constrained(&chart, &c, &rules).unwrap();
        assert_eq!(solutions[0].handovers.len(), handovers);
    }
}
