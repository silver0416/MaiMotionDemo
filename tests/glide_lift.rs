//! 滑移只留給刷鍵和來不及抬手的時候（2026-12-22）：一串敲擊中間剛好換到隔壁鍵時要抬手再按。
//! 手都由標註指定，這裡只看同樣的手順之下哪幾步是滑過去、哪幾步是抬手。
use mai_motion_core::*;
use serde_json::json;

fn models() -> Vec<SolverConfig> {
    let v43 = SolverConfig {
        v3_variant: Some("v4.3".into()),
        stair_flow: true,
        ..SolverConfig::v3()
    };
    vec![
        SolverConfig::default(),
        SolverConfig::v2(),
        SolverConfig::v3(),
        v43,
    ]
}

/// 照 `hands`（依音符順序，一字一顆）求解。
fn play(source: &str, hands: &str, config: &SolverConfig) -> (Chart, Solution) {
    let chart = parse_chart(source, 0.0).unwrap().chart;
    assert_eq!(chart.notes.len(), hands.len(), "{source}");
    let notes: Vec<_> = chart
        .notes
        .iter()
        .zip(hands.chars())
        .map(|(n, hand)| json!({"key": n.key, "hand": hand.to_string()}))
        .collect();
    let annotation = serde_json::from_value(json!({
        "format": "maimotion-hand-annotation",
        "version": 1,
        "title": "test",
        "annotators": ["tester"],
        "chart": { "sha256": "", "firstSeconds": 0, "noteCount": 0, "source": source },
        "notes": notes,
    }))
    .unwrap();
    let r = evaluate_annotation(EvaluateRequest {
        request_id: "glide".into(),
        source: source.into(),
        first_seconds: 0.0,
        solver_config: config.clone(),
        annotation,
        model_solution: None,
        routes: vec![],
    });
    assert_eq!(r.status, "ok", "{source}: {:?}", r.diagnostics);
    let solution = r.human_solution.unwrap();
    for (note, hand) in chart.notes.iter().zip(hands.chars()) {
        let hit = solution.assignments.iter().find(|a| a.note_id == note.id);
        assert_eq!(format!("{:?}", hit.unwrap().hand), hand.to_string());
    }
    for segments in [&solution.left_segments, &solution.right_segments] {
        for pair in segments.windows(2) {
            let (end, start) = (pair[0].samples.last().unwrap(), &pair[1].samples[0]);
            assert!((pair[0].end_seconds - pair[1].start_seconds).abs() < 1e-8);
            assert!((end.x - start.x).hypot(end.y - start.y) < 1e-8, "{source}");
        }
    }
    (chart, solution)
}

/// 滑過去的每一步（起點、終點按鍵；Touch 記區號）。
fn slides(chart: &Chart, solution: &Solution) -> Vec<(String, String)> {
    let name = |id: &str| {
        let note = chart.notes.iter().find(|n| n.id == id).unwrap();
        format!(
            "{}{}",
            note.touch_area.as_deref().unwrap_or(""),
            note.button
        )
    };
    let mut out = vec![];
    for segments in [&solution.left_segments, &solution.right_segments] {
        let mut from: Option<&str> = None;
        for segment in segments {
            let Some(id) = segment.note_id.as_deref() else {
                continue;
            };
            if let Some(from) = from.take() {
                out.push((name(from), name(id)));
            }
            from = (segment.mode == "glide").then_some(id);
        }
    }
    out
}

fn check(source: &str, hands: &str, want: &[(&str, &str)]) {
    for config in models() {
        let (chart, solution) = play(source, hands, &config);
        let got = slides(&chart, &solution);
        let got: Vec<_> = got.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let model = (&config.scoring_model, &config.v3_variant);
        assert_eq!(got, want, "{source} {hands} {model:?}");
    }
}

#[test]
fn alternating_hands_lift_when_they_move_to_the_next_button() {
    // 兩手交替、每手 136 毫秒，換到隔壁鍵時中間都夾著另一手的音。
    check("(220){16}4,8,4,8,3,7,3,7,2,6,2,6,E", "RLRLRLRLRLRL", &[]);
    // 只有三顆、前後都空著也一樣：兩顆之間夾著另一手的音，就不是短刷。
    check("(220){4}1,{16}2,7,3,,,,{4}1,E", "RRLRR", &[]);
    // 同時兩手的敲擊一起換到隔壁鍵，前後都是同一個速度。
    check("(137.5){16}2/7,2/7,3/6,3/6,E", "RLRLRLRL", &[]);
    // 等速的一串裡同一隻手連按兩顆，或去了又回來。
    check("(137.5){16}7,1,6,2,3,6,1,7,E", "LRLRRLRL", &[]);
    check("(137.5){16}7,1,6,2,3,2,6,1,E", "LRLRRRLR", &[]);
    // 右手守著 3、左手繞著它交替：左手剛好連按同方向的 4、3、2，也不是短刷。
    check("(137.5){16}3,5,3,4,3,2,3,1,E", "RLRLLLRL", &[]);
}

#[test]
fn sweeps_still_slide() {
    // 同方向四顆以上，接在敲擊後面也一樣。
    let four = [("1", "2"), ("2", "3"), ("3", "4")];
    check("(137.5){16}1,2,3,4,E", "RRRR", &four);
    check("(137.5){16}1,1,2,3,4,4,E", "RRRRRR", &four);
    // 剛好三顆：自成一段就滑；間隔超過 0.1 秒又接在同一隻手同速的敲擊裡時抬手。
    let three = [("1", "2"), ("2", "3")];
    check("(137.5){4}7,{16}1,2,3,,{4}7,E", "LRRRL", &three);
    check("(137.5){16}1,1,2,3,3,E", "RRRRR", &[]);
    check("(160){16}1,1,2,3,3,E", "RRRRR", &three);
    // 兩手輪流各刷三顆：前後雖然都是另一隻手，那隻手自己也在刷。
    let turns = [
        ("2", "3"),
        ("3", "4"),
        ("3", "4"),
        ("4", "5"),
        ("1", "2"),
        ("2", "3"),
    ];
    check("(137.5){16}3,4,5,2,3,4,1,2,3,E", "RRRLLLRRR", &turns);
}

/// 每步 0.12 秒以上的同方向連按，一隻手敲得過來：不管幾顆，都要比前後的音（兩隻手都算）明顯快才算刷鍵。
#[test]
fn slow_runs_slide_only_when_they_stand_out() {
    // 極圏（Standard MASTER）10.6 秒起，兩手合起來每 145 毫秒一下，右手剛好輪到 3、2、1（2026-12-23 使用者回報）。
    check(
        "(207){8}5,3/4,2,3/4,5,3/4,2,1h[4:1]/8h[4:1],,,4h[4:1]/7h[4:1],E",
        "LRLRRLLRLRRLRL",
        &[],
    );
    // 136 毫秒：前後是另一隻手同速的敲擊，三顆、四顆都抬手；只接著一邊也一樣。
    let (three, four) = (
        [("1", "2"), ("2", "3")],
        [("1", "2"), ("2", "3"), ("3", "4")],
    );
    check("(110){16}7,1,2,3,7,E", "LRRRL", &[]);
    check("(110){16}7,1,2,3,4,7,E", "LRRRRL", &[]);
    check("(110){4}7,{16}1,2,3,7,E", "LRRRL", &[]);
    check("(110){16}7,1,2,3,,{4}7,E", "LRRRL", &[]);
    check("(110){16}1,1,2,3,4,4,E", "RRRRRR", &[]);
    // 前後都有空檔就是刷鍵。
    check("(110){4}7,{16}1,2,3,,{4}7,E", "LRRRL", &three);
    check("(110){4}7,{16}1,2,3,4,,{4}7,E", "LRRRRL", &four);
    // 界線在 0.12 秒：剛好 0.12 秒抬手，0.109 秒照滑。
    check("(125){16}7,1,2,3,7,E", "LRRRL", &[]);
    check("(137.5){16}7,1,2,3,7,E", "LRRRL", &three);
    // 途中變慢時看最慢的那一步。
    check("(137.5){16}7,1,(110){16}2,3,7,E", "LRRRL", &[]);
}

#[test]
fn a_quick_pair_slides_only_when_the_other_hand_cannot_share_it() {
    // 另一隻手按著長押。
    let pair = [("2", "3")];
    check("(137.5){4}7h[1:1],{16}2,3,,,{4}2,E", "LRRR", &pair);
    // 兩隻手同時各刷兩顆。
    let both = [("7", "6"), ("2", "3")];
    check("(137.5){4}1/8,{16}2/7,3/6,,,{4}1/8,E", "RLRLRLRL", &both);
    // 另一隻手剛在對面按完，過不來。
    check("(170){32}8,,,2,,3,,,,8,E", "LRRL", &pair);
    // 只來得及接後面那顆，可是兩手會交叉。
    check("(137.5){32}6,,,1,,2,,,,,,6,E", "LRRL", &[("1", "2")]);
    // 另一隻手空著，本來就可以一手一顆。
    check("(137.5){4}7,{16}4,5,,,{4}7,E", "LRRL", &[]);
    check("(137.5){4}7,{16}2,3,,,{4}2,E", "LRRR", &[]);
}

#[test]
fn steps_too_short_to_lift_always_slide() {
    // 75 毫秒來不及抬手，在等速的一串裡、另一隻手空著也一樣。
    check("(200){16}7,2,3,6,E", "LRRL", &[("2", "3")]);
    check("(200){8}7,{16}4,5,{8},7,E", "LRRL", &[("4", "5")]);
}

#[test]
fn touch_strokes_keep_sliding() {
    check("(137.5){16}7,E2,E3,6,E", "LRRL", &[("E2", "E3")]);
}

/// 貼著面板滑過去的路上順手碰到了下一個 Touch：抬手就碰不到了，所以不改。
#[test]
fn a_slide_that_brushes_a_touch_on_the_way_stays() {
    check("(255){16}2,,A1,A2,E", "RRR", &[("2", "A1")]);
    // 路上沒有別的 Touch 時照常抬手。
    check("(255){16}2,,A1,1,E", "RRR", &[("A1", "1")]);
}

/// 按完 Hold 不抬手、直接滑出去的每一步（起點、終點按鍵）。
fn slide_offs(chart: &Chart, solution: &Solution) -> Vec<(String, String)> {
    let name = |id: &Option<String>| {
        let id = id.as_ref().unwrap();
        let note = chart.notes.iter().find(|n| &n.id == id).unwrap();
        format!(
            "{}{}",
            note.touch_area.as_deref().unwrap_or(""),
            note.button
        )
    };
    [&solution.left_segments, &solution.right_segments]
        .into_iter()
        .flat_map(|segments| segments.windows(3))
        .filter(|s| s[0].mode == "hold" && s[1].mode == "glide")
        .map(|s| (name(&s[0].note_id), name(&s[2].note_id)))
        .collect()
}

fn check_offs(source: &str, hands: &str, want: &[(&str, &str)]) {
    for config in models() {
        let (chart, solution) = play(source, hands, &config);
        let got = slide_offs(&chart, &solution);
        let got: Vec<_> = got.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let model = (&config.scoring_model, &config.v3_variant);
        assert_eq!(got, want, "{source} {hands} {model:?}");
        let total = solution.cost_breakdown.total();
        assert!((solution.total_cost - total).abs() < 1e-7, "{source}");
    }
}

/// 按完 Hold 手本來就貼在面板上：接著同方向的刷鍵，或來不及抬手時，直接從 Hold 滑出去。
#[test]
fn a_released_hold_slides_into_the_sweep_that_follows() {
    // Panopticon（Standard Re:MASTER）113.9 秒：左手按完 4，隔 136 毫秒刷 5、6、7（2026-12-26 使用者回報）。
    check_offs(
        "(110){64}6,5,2h[32:3]/4h[32:3],,{8},{64}5,6,7h[32:3],,{8},,E",
        "LLRLLLL",
        &[("4", "5")],
    );
    // 要先退回去再刷過來，不是從 Hold 一路滑出去。
    check_offs(
        "(110){64}2,3,4h[32:3],,{8},{64}3,4,5h[32:3],,{8},,E",
        "RRRRRR",
        &[],
    );
    // 後面不是刷鍵：只接一顆、接同一顆連按，或換到隔壁鍵再敲一次，都照舊抬手。
    check_offs("(110){16}4h[16:1],,5,,,,E", "RR", &[]);
    check_offs("(110){16}4h[16:1],,5,5,,,E", "RRR", &[]);
    check_offs("(110){16}4h[16:1],,5,6,7,8,1,E", "LLLLLR", &[]);
    // 放開後隔太久（0.15 秒以上），或不是隔壁鍵。
    check_offs("(110){8}4h[8:1],,{64}5,6,7,,E", "LLLL", &[]);
    check_offs("(110){16}3h[16:1],,{64}5,6,7,,E", "LLLL", &[]);
}

#[test]
fn a_hold_released_too_late_to_lift_slides_off() {
    // 75 毫秒來不及抬手，後面只有一顆也一樣；85 毫秒抬手。
    check_offs("(200){16}4h[16:1],,5,,,,E", "RR", &[("4", "5")]);
    check_offs("(176){16}4h[16:1],,5,,,,E", "RR", &[]);
    // 一連串很短的 Hold，每顆都是滑到下一顆。
    let chain = [("6", "5"), ("5", "4"), ("4", "3")];
    check_offs(
        "(110){64}6h[1:0],5h[1:0],4h[1:0],3h[1:0],,,,,E",
        "LLLL",
        &chain,
    );
    // B.M.S.（Standard MASTER）76.5 秒：每顆長 19 毫秒、每步 37.5 毫秒的刷鍵（2026-12-26 使用者回報）。
    let long: Vec<_> = ["8", "7", "6", "5", "4", "3"]
        .windows(2)
        .map(|w| (w[0], w[1]))
        .collect();
    check_offs(
        "(200){32}8h[64:1],7h[64:1],6h[64:1],5h[64:1],4h[64:1],3h[64:1],,,,E",
        "LLLLLL",
        &long,
    );
    // 滑移距離設 0 就完全不滑。
    let off = SolverConfig {
        glide_distance: 0.0,
        ..SolverConfig::v3()
    };
    let (chart, solution) = play("(200){16}4h[16:1],,5,,,,E", "RR", &off);
    assert!(slide_offs(&chart, &solution).is_empty());
}

/// 短到和按一下 Tap 沒有差別的 Hold，滑不滑和同樣位置的 Tap 一樣。
#[test]
fn a_hold_as_short_as_a_tap_follows_the_tap_rules() {
    // Fragrance（Standard Re:MASTER）65.3 秒：長度 0、每步 83 毫秒，同方向四顆以上是長刷。
    let four = [("3", "4"), ("4", "5"), ("5", "6")];
    check_offs(
        "(180){16}3h[1:0],4h[1:0],5h[1:0],6h[1:0],,,,,E",
        "RRRR",
        &four,
    );
    // 夾在前後同速的敲擊裡也一樣；每步 0.12 秒以上就要明顯比前後快。
    let run = "7,3h[1:0],4h[1:0],5h[1:0],6h[1:0],8,E";
    check_offs(&format!("(180){{16}}{run}"), "LRRRRL", &four);
    check_offs(&format!("(110){{16}}{run}"), "LRRRRL", &[]);
    check_offs(
        "(110){4}7,{16}3h[1:0],4h[1:0],5h[1:0],6h[1:0],,{4}8,E",
        "LRRRRL",
        &four,
    );
    // 按得比一次接觸（0.03 秒）久的就不當成 Tap：同樣的位置，每顆按 55 毫秒，放開後都來得及抬手。
    check_offs(
        "(110){4}7,{16}3h[40:1],4h[40:1],5h[40:1],6h[40:1],,{4}8,E",
        "LRRRRL",
        &[],
    );
    // 兩顆之間夾著另一手的音、或另一隻手可以接走其中一顆的兩顆，都不是短刷。
    check_offs("(220){16}4h[1:0],8,3h[1:0],7,2,E", "RLRLR", &[]);
    check_offs("(137.5){4}7,{16}4h[1:0],5,,,{4}7,E", "LRRL", &[]);
    // 刷鍵裡混著 Tap 也照樣連著滑；比一次接觸長的 Hold 接著短 Hold 的刷鍵，也直接滑出去。
    check_offs(
        "(180){16}3,4h[1:0],5,6h[1:0],7,,,,E",
        "RRRRR",
        &[("4", "5"), ("6", "7")],
    );
    check_offs(
        "(180){16}2h[8:1],,,3h[1:0],4h[1:0],5h[1:0],6h[1:0],,,,E",
        "RRRRR",
        &[("2", "3"), ("3", "4"), ("4", "5"), ("5", "6")],
    );
}

/// 改成抬手的動作與成本，和一開始就不准滑移時完全一樣（同樣的手順）。
#[test]
fn a_lifted_step_costs_the_same_as_a_plain_strike() {
    for (source, hands) in [
        ("(137.5){16}1,2,2,2,2,2,2,2,2,E", "RRRRRRRRR"),
        ("(220){16}4,8,4,8,3,7,3,7,2,6,2,6,E", "RLRLRLRLRLRL"),
        ("(137.5){16}7,1,6,2,3,2,6,1,E", "LRLRRRLR"),
        ("(137.5){16}7,1,6,2,3h[16:1],6,,1,E", "LRLRRLR"),
        ("(110){16}1,1,2,3,4,4,E", "RRRRRR"),
    ] {
        for config in models() {
            let (_, lifted) = play(source, hands, &config);
            let off = SolverConfig {
                glide_distance: 0.0,
                ..config
            };
            let (_, plain) = play(source, hands, &off);
            let motion = |s: &Solution| {
                let all = s.left_segments.iter().chain(&s.right_segments);
                all.map(|m| (m.mode.clone(), m.note_id.clone(), m.start_seconds))
                    .collect::<Vec<_>>()
            };
            assert_eq!(motion(&lifted), motion(&plain), "{source}");
            let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-7, "{source}: {a} ≠ {b}");
            near(lifted.total_cost, plain.total_cost);
            near(lifted.total_cost, lifted.cost_breakdown.total());
            match (&lifted.score, &plain.score) {
                (Some(SolutionScore::V3(a)), Some(SolutionScore::V3(b))) => {
                    near(a.total(), b.total())
                }
                (Some(SolutionScore::V2(a)), Some(SolutionScore::V2(b))) => {
                    near(a.ranking_value(), b.ranking_value())
                }
                (None, None) => {}
                _ => panic!("兩邊的評分方式不同"),
            }
        }
    }
}

/// 學權重用的掛鉤要照改過的動作重算，才會等於回報的總成本。
#[test]
fn probes_rescore_the_lifted_motion() {
    use mai_motion_core::scoring_v3::TuningV3;
    let source = "(220){16}4,8,4,8,3,7,3,7,2,6,2,6,E";
    let tuning: &'static TuningV3 = Box::leak(Box::new(TuningV3::default()));
    let (r, totals) = with_probes(&[tuning], || {
        analyze_chart(AnalyzeRequest {
            request_id: "glide".into(),
            source: source.into(),
            first_seconds: 0.0,
            solver_config: SolverConfig::v3(),
        })
    });
    assert_eq!(r.status, "ok", "{:?}", r.diagnostics);
    let best = &r.solutions[0];
    let hands: String = best
        .assignments
        .iter()
        .map(|a| format!("{:?}", a.hand))
        .collect();
    assert_eq!(hands, "RLRLRLRLRLRL");
    assert!(slides(r.chart.as_ref().unwrap(), best).is_empty());
    let Some(SolutionScore::V3(score)) = &best.score else {
        panic!("沒有 V3 分數");
    };
    let (probed, reported) = (totals[0], score.total());
    assert!((probed - reported).abs() < 1e-7, "{probed} ≠ {reported}");
}
