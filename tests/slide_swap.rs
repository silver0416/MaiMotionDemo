//! 兩條滑星碰頭時的互換（2026-12-29）：不換手就會一路交叉、換了又不用幾乎整個折返的才換，
//! 其他照舊由同一隻手滑到底。Temoto 只決定開始滑的手，之後碰頭一樣可以互換。
use mai_motion_core::*;
use serde_json::json;

fn solve(source: &str, solver_config: SolverConfig) -> (Chart, Solution) {
    let mut r = analyze_chart(AnalyzeRequest {
        request_id: "swap".into(),
        source: source.into(),
        first_seconds: 0.0,
        solver_config,
    });
    assert_eq!(r.status, "ok", "{source}：{:?}", r.diagnostics);
    (r.chart.unwrap(), r.solutions.remove(0))
}

fn temoto() -> SolverConfig {
    SolverConfig {
        ml_model: Some("temoto-3-moegi".into()),
        ..SolverConfig::v3()
    }
}

/// 每條滑星依時間先後是哪些手滑的，同一隻手接著滑算一次。
fn sliding(chart: &Chart, solution: &Solution) -> Vec<Vec<Hand>> {
    let slides = chart.notes.iter().filter(|n| n.kind == "slide");
    slides
        .map(|n| {
            let mut parts: Vec<_> = solution
                .assignments
                .iter()
                .filter(|a| a.note_id == n.id && a.part == "slide")
                .collect();
            parts.sort_by(|a, b| a.start_seconds.total_cmp(&b.start_seconds));
            let mut hands: Vec<Hand> = parts.iter().map(|a| a.hand).collect();
            hands.dedup();
            hands
        })
        .collect()
}

/// 兩條滑星在 `at` 互換了一次，沒有別的換手。
fn assert_swapped(pair: &str, chart: &Chart, solution: &Solution, at: f64) {
    let hands = sliding(chart, solution);
    assert_eq!(hands[0].len(), 2, "{pair}：{hands:?}");
    assert_eq!(hands[1], [hands[0][1], hands[0][0]], "{pair}");
    assert_eq!(solution.handovers.len(), 2, "{pair}");
    for h in &solution.handovers {
        assert!(h.swap, "{pair}");
        assert!((h.start_seconds - at).abs() < 1e-6, "{pair}：{h:?}");
    }
}

#[test]
fn hands_swap_where_they_would_stay_crossed() {
    for pair in [
        "1-5[4:1]/2-6[4:1]",
        "1-5[4:1]/8-4[4:1]",
        "4-8[4:1]/5-1[4:1]",
        "4>5[4:1]/5<4[4:1]",
    ] {
        let source = format!("(120){{4}}{pair},,,E");
        let (chart, solution) = solve(&source, SolverConfig::v3());
        assert_swapped(pair, &chart, &solution, 0.75);
        // 關掉換手就一隻手滑到底
        let fixed = SolverConfig {
            allow_handover: false,
            ..SolverConfig::v3()
        };
        let (chart, solution) = solve(&source, fixed);
        assert!(sliding(&chart, &solution).iter().all(|h| h.len() == 1));
    }
}

/// 迎頭對滑換手要原路折返；交叉不多、換手卻要急轉彎的也不換。
#[test]
fn hands_keep_going_where_a_swap_means_turning_back() {
    for pair in ["1-5[4:1]/5-1[4:1]", "2-6[4:1]/4-8[4:1]"] {
        let (chart, solution) = solve(&format!("(120){{4}}{pair},,,E"), SolverConfig::v3());
        let hands = sliding(&chart, &solution);
        assert_eq!((hands[0].len(), hands[1].len()), (1, 1), "{pair}");
        assert_ne!(hands[0], hands[1], "{pair}");
    }
}

/// 出發那一刻兩個起點都還有 Tap，而且因為浮點誤差排在滑星前面：兩手拍完才接上，剩下的路壓縮在
/// 剩下的時間裡走完，實際碰頭跟著晚一點，一樣換得到。
#[test]
fn hands_that_tap_before_picking_up_swap_a_little_later() {
    for (pair, taps, config) in [
        ("4>5[8:1]/5<4[8:1]", "4/5", SolverConfig::v3()),
        ("4>5[8:1]/5<4[8:1]", "4/5", temoto()),
        // 正中間轉彎的：換不換要看星星碰頭那一刻的方向，不是晚一點的手
        ("2v5[8:1]/6v1[8:1]", "2/6", SolverConfig::v3()),
    ] {
        let source = format!("(140){{8}}8,,,,,{pair},,{taps},,1,8,E");
        let (chart, solution) = solve(&source, config.clone());
        let slide = chart.notes.iter().find(|n| n.kind == "slide").unwrap();
        let pickup = slide.motion_start.unwrap() + config.contact_seconds;
        let starts = solution.assignments.iter().filter(|a| a.part == "slide");
        let first = starts
            .map(|a| a.start_seconds)
            .fold(f64::INFINITY, f64::min);
        assert!((first - pickup).abs() < 1e-6, "這個例子要晚一點才接上");
        let meet = (pickup + slide.motion_end.unwrap()) / 2.0;
        assert_swapped(pair, &chart, &solution, meet);
    }
}

/// 能不能互換都不影響模型選的手：它看的基座照舊不互換，第二段讀前一段的結果時也認得誰先滑。
/// 碰頭兩次的換兩次，最後回到開始滑的那隻手。
#[test]
fn swapping_never_changes_the_hands_the_models_pick() {
    for (pair, swaps) in [
        ("1-6[4:1]/8-3[4:1]", 0),
        ("7-3[4:1]/8-4[4:1]", 1),
        ("4-8[4:1]/5-1[4:1]", 1),
        ("4pp1[4:1]/5qq8[4:1]", 2),
    ] {
        let source = format!("(120){{4}}{pair},,,1,8,E");
        let fixed = SolverConfig {
            allow_handover: false,
            ..temoto()
        };
        let (chart, solution) = solve(&source, temoto());
        let kept = sliding(&chart, &solve(&source, fixed).1);
        for (hands, kept) in sliding(&chart, &solution).iter().zip(kept) {
            assert_eq!(hands.len(), swaps + 1, "{pair}：{hands:?}");
            assert_eq!(kept, hands[..1], "{pair}：{hands:?}");
        }
    }
}

/// 模型給的手只管開始滑的那一段；拿模型的結果當標註（帶著換手時刻）照樣做得到，
/// 標註沒寫換手的還是一隻手滑到底。
#[test]
fn a_swap_survives_the_models_and_annotations() {
    let source = "(120){4}4>5[4:1]/5<4[4:1],,,1,8,E";
    let (chart, solution) = solve(source, temoto());
    assert_swapped(source, &chart, &solution, 0.75);
    let hands = sliding(&chart, &solution);
    let evaluate = |swap: bool| {
        let marks: Vec<_> = (0..2)
            .map(|i| {
                let [from, to] = hands[i][..] else { panic!() };
                let handovers = if swap {
                    json!([{"at": 0.75, "to": to}])
                } else {
                    json!([])
                };
                json!({"key": chart.notes[i].key, "hand": from, "track": from, "handovers": handovers})
            })
            .collect();
        let annotation = serde_json::from_value(json!({
            "format": "maimotion-hand-annotation",
            "version": 1,
            "chart": {"sha256": "", "firstSeconds": 0, "noteCount": 0, "source": source},
            "notes": marks,
        }));
        let r = evaluate_annotation(EvaluateRequest {
            request_id: "swap".into(),
            source: source.into(),
            first_seconds: 0.0,
            solver_config: SolverConfig::v3(),
            annotation: annotation.unwrap(),
            model_solution: None,
            routes: vec![],
        });
        assert_eq!(r.status, "ok", "{:?}", r.diagnostics);
        r.human_solution.unwrap()
    };
    let swapped = evaluate(true);
    assert_swapped(source, &chart, &swapped, 0.75);
    assert_eq!(sliding(&chart, &swapped), hands);
    let kept = [vec![hands[0][0]], vec![hands[1][0]]];
    assert_eq!(sliding(&chart, &evaluate(false)), kept);
}
