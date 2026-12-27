//! 兩手怎麼分都走不下去、其實打得了的譜面（2026-12-26 使用者回報的 25 首歸納出的原因，各取最短的寫法）。
//!
//! 用 App 的預設（V4.3、快速階梯打開），略過音符不算通過：每一顆都要分到手。
use mai_motion_core::*;

fn analyze(source: &str) -> AnalyzeResponse {
    let mut solver_config = SolverConfig::v3();
    solver_config.v3_variant = Some("v4.3".into());
    analyze_with(source, solver_config)
}

fn analyze_with(source: &str, mut solver_config: SolverConfig) -> AnalyzeResponse {
    solver_config.stair_flow = true;
    analyze_chart_partial(AnalyzeRequest {
        request_id: "stuck".into(),
        source: source.into(),
        first_seconds: 0.0,
        solver_config,
    })
}

fn playable(source: &str) -> AnalyzeResponse {
    checked(source, analyze(source))
}

/// 整首走得通：沒有略過任何音符，每顆音符與每條滑行都有手，兩手的軌跡首尾相接。
fn checked(source: &str, r: AnalyzeResponse) -> AnalyzeResponse {
    assert_eq!(r.status, "ok", "{source}\n{:?}", r.diagnostics);
    let top = &r.solutions[0];
    assert!(top.skipped.is_empty(), "{source}\n{:?}", top.skipped);
    for note in &r.chart.as_ref().unwrap().notes {
        let has = |slide: bool| {
            top.assignments
                .iter()
                .any(|a| a.note_id == note.id && (a.part == "slide") == slide)
        };
        assert!(!note.has_head || has(false), "{} 沒有手", note.key);
        assert!(
            note.motion_start.is_none() || has(true),
            "{} 沒有手畫",
            note.key
        );
    }
    for segments in [&top.left_segments, &top.right_segments] {
        for pair in segments.windows(2) {
            let (end, start) = (pair[0].samples.last().unwrap(), &pair[1].samples[0]);
            assert!((pair[0].end_seconds - pair[1].start_seconds).abs() < 1e-7);
            assert!(end.point().distance(start.point()) < 1e-7);
        }
    }
    r
}

/// 這顆音符（key 的「種類|原文」）的接觸或滑行用到的手，不重複。
fn hands(r: &AnalyzeResponse, text: &str, slide: bool) -> Vec<Hand> {
    let ids: Vec<&String> = r
        .chart
        .as_ref()
        .unwrap()
        .notes
        .iter()
        .filter(|n| n.key.split_once('|').unwrap().1 == text)
        .map(|n| &n.id)
        .collect();
    assert!(!ids.is_empty(), "沒有 {text}");
    let mut out = vec![];
    for a in &r.solutions[0].assignments {
        if ids.contains(&&a.note_id) && (a.part == "slide") == slide && !out.contains(&a.hand) {
            out.push(a.hand);
        }
    }
    out
}

/// 一隻手能包辦的連續音符：全部同一隻手，而且不是按著 `held` 的那一隻。
fn one_free_hand(r: &AnalyzeResponse, texts: &[&str], held: &str) {
    let first = hands(r, texts[0], false);
    assert_eq!(first.len(), 1, "{:?}", r.solutions[0].assignments);
    for text in texts {
        assert_eq!(hands(r, text, false), first, "{text}");
    }
    assert_ne!(hands(r, held, false), first);
}

/// 每一步剛好等於一次接觸的長度（0.03 秒）：手在下一顆的時刻才空出來，沒有時間移動，但滑過去就好。
/// 殿ッ！？ご乱心！？ 1:58、Valsqotch 2:24。
#[test]
fn a_run_whose_step_is_exactly_one_contact() {
    let r = playable("(125){4}5h[4:3],{64}8,1,2,3,{4},,E");
    one_free_hand(&r, &["tap|8", "tap|1", "tap|2", "tap|3"], "hold|5");
    playable("(125){4}1,8,{64}1/8,2,3,4,5,6,7,,{4},E");
}

/// 連刷的每一步比一幀還短（反引號寫的假雙押，一步 7～15 毫秒）。
/// QZKago Requiem 2:11、チューリングの跡 1:44、群青シグナル 2:22。
#[test]
fn a_wipe_faster_than_one_frame() {
    let r = playable("(150){4}5h[4:3],8`1`2,,,E");
    one_free_hand(&r, &["tap|8", "tap|1", "tap|2"], "hold|5");
    let r = playable("(150){4}2/7,2/7`3/6`4/5,,E");
    for (side, other) in [
        (["tap|2", "tap|3", "tap|4"], "tap|7"),
        (["tap|7", "tap|6", "tap|5"], "tap|2"),
    ] {
        one_free_hand(&r, &side, other);
    }
    playable("(150){4}1h[4:1]/8h[4:1],D2/D8`A2/A7`D3/D7`A3/A6,,E");
}

/// 兩條 Slide 出發的同一刻，起點上各有一顆 Tap，正中間還有一顆 Touch：滑出去順路就碰得到。
/// CocktaiL 1:23、Magical Paradox 2:13、TEmPTaTiON 2:10。
#[test]
fn a_centre_touch_when_both_slides_start() {
    for source in [
        "(140){4}2-6[4:1]/7-3[4:1],C/2/7,,,E",
        "(128){4}2-5[4:1]/7-4[4:1],C/2/7,,,E",
    ] {
        let r = playable(source);
        let [right, left] = ["tap|2", "tap|7"].map(|text| hands(&r, text, false));
        assert_ne!(right, left);
        assert_eq!(hands(&r, "touch|C", false).len(), 1);
    }
}

/// 按著按鍵的手張開，同時碰到旁邊的 Touch。Yorugao 1:58、Xaleid◆scopiX 4:13。
#[test]
fn a_button_and_the_touch_beside_it_are_one_hand() {
    let r = playable("(180){4}1/E1/7/E8,,E");
    assert_eq!(hands(&r, "tap|1", false), hands(&r, "touch|E1", false));
    assert_eq!(hands(&r, "tap|7", false), hands(&r, "touch|E8", false));
    playable("(180){4}1/7/E1/E8`2/6/E2/E7,,E");
    playable("(180){4}2v8[4:1]/7v1[4:1]/E3/E7`B3/B6`B4/B5/E5,,,E");
}

/// 同一顆星星一次出發的一整把 Slide：同一隻手照最長的那條畫一次，不必逐條決定誰帶著誰。
/// 前面的音符讓搜尋裡同時有很多種手順；原本這一刻會算到上限，整首沒有結果。
/// プリズム△▽リズム 2:27、Believe the Rainbow 2:20、OTOGEMA 1:40。
#[test]
fn a_fan_of_slides_from_one_star_is_drawn_once() {
    let fan = "5<7[8:2]*<8[8:3]*<1[8:4]*<2[8:5]*<3[8:6]*<4[8:7]*<5[8:8]";
    let r = playable(&format!(
        "(120){{8}}1,2,3,4,1,2,3,4,8,7,1,2,{{4}}{fan},,,,,,E"
    ));
    let slides: Vec<&Note> = r
        .chart
        .as_ref()
        .unwrap()
        .notes
        .iter()
        .filter(|n| n.kind == "slide")
        .collect();
    assert_eq!(slides.len(), 7);
    let mut used: Vec<Vec<Hand>> = slides
        .iter()
        .map(|n| hands(&r, n.key.split_once('|').unwrap().1, true))
        .collect();
    used.dedup();
    assert_eq!(used.len(), 1, "{used:?}");
    assert_eq!(used[0].len(), 1, "{used:?}");
}

/// 先後出發、最後一起收在同一點的 Slide：手從出發畫到底，中途不換手。
/// Round Round Spinning Around 1:19（星星重合）、Everybody Say HARDCORE TANO*C 2:15（速度略有不同，
/// 追著第一條就依序碰過後兩條的每個判定區）。
#[test]
fn slides_that_meet_at_the_end_are_drawn_through() {
    let r =
        playable("(175){8}8>7[1:1],1>7[8:7],2>7[8:6],3<7[8:5],4<7[8:4],5<7[8:3],6<7[8:2],,,,,E");
    for text in ["8>7", "1>7", "2>7", "3<7", "4<7", "5<7", "6<7"] {
        assert_eq!(hands(&r, &format!("slide|{text}"), true).len(), 1, "{text}");
    }
    let r = playable("(170){8}6<4[16:5],8>4[16:3],2>4[16:1],,5-1[8:1],,5/6,,E");
    let first = hands(&r, "slide|6<4", true);
    assert_eq!(first.len(), 1, "{:?}", r.solutions[0].assignments);
    for text in ["slide|8>4", "slide|2>4"] {
        assert_eq!(hands(&r, text, true), first, "{text}");
    }
    assert!(r.solutions[0]
        .warnings
        .iter()
        .any(|w| w.contains("順路畫完")));
}

/// 同一條 WiFi 重複寫好幾次：畫一次就等於都畫了。STARTLINER 2:33、三妖精SAY YA!!! 2:27。
#[test]
fn a_repeated_wifi_is_drawn_once() {
    playable("(120){4}1w5[4:3]*w5[4:3],,,,E");
    playable("(120){4}5w1[4:1]*w1[4:1]*w1[4:1],5,{8}C/B7,B3,,E");
}

/// 兩條慢速 WiFi 同時出發：一隻手畫一條。等速張開會太早碰完，前段放慢就在正解區間內。
/// Xaleid◆scopiX 2:36、PANDORA PARADOXXX 2:21。
#[test]
fn two_slow_wifis_take_one_hand_each() {
    for (source, pair) in [
        (
            "(150){4}1w5[1:1]/8w4[1:1],,,,,,,E",
            ["slide|1w5", "slide|8w4"],
        ),
        (
            "(120){4}4w8[1:1]/5w1[1:1],,,,,,E",
            ["slide|4w8", "slide|5w1"],
        ),
    ] {
        let r = playable(source);
        let [a, b] = pair.map(|text| hands(&r, text, true));
        assert_eq!((a.len(), b.len()), (1, 1), "{source}");
        assert_ne!(a, b, "{source}");
    }
}

/// Touch Hold 結束的那一刻來一整組 Touch：放開的手來不及移動，但在判定區間內晚一點碰得到。
/// IF:U 1:40。
#[test]
fn a_touch_chord_right_when_a_touch_hold_ends() {
    let r = playable("(152){4}Ch[4:2],,B3/E3/A3/D3/E4/D4/B7/E7/A7/D7/E8/D8,,E");
    assert_ne!(hands(&r, "touch|A3", false), hands(&r, "touch|A7", false));
}

/// 沒寫長度的 Touch Hold 按一下就算完成，混在一大組 Touch 裡也照 Touch 處理。もぺもぺ 1:40。
#[test]
fn a_touch_hold_without_length_counts_as_a_touch() {
    playable("(150){8}1,2,3,4,5,6,7,8,1,2,3,4,5,6,7,8,{4}B1/B2/B3/B4/B5/B6/B7/B8/E1/E2/E3/E4/E5/E6/E7/E8/Ch,,E");
}

/// 真的打不了的地方照樣回報，時刻不變；放寬接法不會變出第三隻手。
#[test]
fn a_third_note_with_both_hands_held_is_still_reported() {
    let r = analyze("(120){4}1h[1:1]/7h[1:1],,5,,1,2,3,E");
    let top = &r.solutions[0];
    assert_eq!(top.skipped.len(), 1, "{:?}", top.skipped);
    assert_eq!(top.skipped[0].time_seconds, 1.0);
}

/// 只在走不下去的地方附近放寬：前面隔得夠遠的手順，和把後面換成打得了的寫法時一樣。
#[test]
fn the_rest_of_the_chart_is_left_alone() {
    let lead = "(150){8}1,2,3,4,5/1,6,7,8,1,3,5,7,2/7,,,,{1},,,,{4}";
    let hard = playable(&format!("{lead}5h[4:3],8`1`2,,,E"));
    let easy = playable(&format!("{lead}5h[4:3],8,,,E"));
    let early = |r: &AnalyzeResponse| -> Vec<(String, String, Hand)> {
        r.solutions[0]
            .assignments
            .iter()
            .filter(|a| a.start_seconds < 5.0)
            .map(|a| (a.note_id.clone(), a.part.clone(), a.hand))
            .collect()
    };
    assert!(early(&hard).len() >= 14);
    assert_eq!(early(&hard), early(&easy));
}

/// AI 模型照修正後的手重解時，沿用 V4.3 補救過的地方：整首走得通，修正也套得上去。
#[test]
fn the_ai_model_gets_through_the_same_places() {
    let lead = "(150){8}1,2,3,4,5/1,6,7,8,1,3,5,7,2/7,,,,{4}";
    for hard in [
        "5h[4:3],8`1`2,,,E",
        "2-6[4:1]/7-3[4:1],C/2/7,,,E",
        "1/E1/7/E8,,E",
        "6<4[8:5]/8>4[8:5],2>4[8:3],,,E",
        "5<7[8:2]*<8[8:3]*<1[8:4]*<2[8:5],,,,E",
    ] {
        let source = format!("{lead}{hard}");
        let mut solver_config = SolverConfig::v3();
        solver_config.ml_model = Some("temoto-3-moegi".into());
        let r = checked(&source, analyze_with(&source, solver_config));
        let note = &r.solutions[0].warnings[0];
        assert!(note.starts_with("Temoto-3：修改了"), "{source}\n{note}");
    }
}

/// 手標在跟著別條一起畫的 Slide 上也算數：整把由標的那隻手畫；同一筆標成不同的手時，照樣回報
/// 擱著哪一個標記。
#[test]
fn marks_on_a_slide_drawn_along_are_followed() {
    let follow = |source: &str, marks: &[(&str, &str)]| {
        let chart = parse_chart(source, 0.0).unwrap().chart;
        let notes: Vec<serde_json::Value> = marks
            .iter()
            .map(|(text, hand)| {
                let of = |n: &&Note| n.key.split_once('|').unwrap().1 == *text;
                // 重複寫的同一條取最後一條，也就是跟著畫的那條
                let key = &chart.notes.iter().rev().find(of).unwrap().key;
                serde_json::json!({ "key": key, "track": hand })
            })
            .collect();
        let annotation = serde_json::json!({
            "format": "maimotion-hand-annotation",
            "version": 1,
            "title": "stuck",
            "annotators": ["tester"],
            "chart": { "sha256": "", "firstSeconds": 0, "noteCount": 0, "source": source },
            "notes": notes,
        });
        evaluate_annotation(EvaluateRequest {
            request_id: "stuck".into(),
            source: source.into(),
            first_seconds: 0.0,
            solver_config: SolverConfig::v3(),
            annotation: serde_json::from_value(annotation).unwrap(),
            model_solution: None,
            routes: vec![],
        })
    };
    let drawn = |r: &EvaluateResponse| -> Vec<Hand> {
        let mut hands: Vec<Hand> = vec![];
        for a in &r.human_solution.as_ref().unwrap().assignments {
            if a.part == "slide" && !hands.contains(&a.hand) {
                hands.push(a.hand);
            }
        }
        hands
    };
    let fan = "(120){4}1,5<7[8:2]*<8[8:3]*<1[8:4]*<2[8:5],,,,E";
    let wifi = "(120){4}1w5[4:3]*w5[4:3],,,,E";
    for (name, hand) in [("L", Hand::L), ("R", Hand::R)] {
        for (source, text) in [(fan, "slide|5<8"), (wifi, "slide|1w5")] {
            let r = follow(source, &[(text, name)]);
            assert_eq!(r.status, "ok", "{source} {name}：{:?}", r.diagnostics);
            assert_eq!(drawn(&r), [hand], "{source} {name}");
        }
    }
    let r = follow(fan, &[("slide|5<7", "L"), ("slide|5<8", "R")]);
    assert_eq!(r.status, "human_infeasible");
    let aside = |d: &&Diagnostic| d.code == "annotation_skipped";
    assert_eq!(r.diagnostics.iter().filter(aside).count(), 1);
}
