//! 存下來的結果：縮起來再打開，要和原本的分析一樣（路徑在 0.01 毫秒、萬分之一以內）。
use mai_motion_core::*;

const SOURCE: &str = "(180){8}1,2,3,4,1/8,2h[4:1],7,6,5-1[8:1],3,C,E3/B4,1h[2:1]/5,,4>8[4:1],2,\n{16}1,2,3,4,5,6,7,8,1/5,,B2/B7,,8-4[8:1]*-3[8:1],,,,1w5[4:1],,,,,,,,E\n";

fn config() -> SolverConfig {
    SolverConfig {
        ml_model: Some("temoto-3-moegi".into()),
        ..SolverConfig::v3()
    }
}

fn solve(source: &str, solver_config: SolverConfig) -> AnalyzeResponse {
    let response = analyze_chart_partial(AnalyzeRequest {
        request_id: "t".into(),
        source: source.into(),
        first_seconds: 0.0,
        solver_config,
    });
    assert_eq!(response.status, "ok", "{:?}", response.diagnostics);
    response
}

/// 縮起來、寫成 JSON 再打開。
fn reopen(before: &AnalyzeResponse, source: &str, config: &SolverConfig) -> AnalyzeResponse {
    let chart = before.chart.as_ref().unwrap();
    let stored = StoredResult::new(
        chart,
        config,
        &before.solutions,
        before.hand_outlook.as_ref(),
    )
    .unwrap();
    let stored = serde_json::from_str(&serde_json::to_string(&stored).unwrap()).unwrap();
    open_result("again".into(), source, &stored, config)
}

#[test]
fn opens_to_the_same_solutions() {
    let before = solve(SOURCE, config());
    let after = reopen(&before, SOURCE, &config());
    assert_eq!(after.status, "ok", "{:?}", after.diagnostics);
    assert_eq!(before.solutions.len(), after.solutions.len());
    for (a, b) in before.solutions.iter().zip(&after.solutions) {
        same_solution(a, b, &after.chart.as_ref().unwrap().notes);
    }
    // 把握和動態預填都靠這份依據，一個字都不能差
    assert!(before.hand_outlook.is_some());
    assert_eq!(before.hand_outlook, after.hand_outlook);
}

fn same_solution(a: &Solution, b: &Solution, notes: &[Note]) {
    let plain = |s: &Solution| {
        serde_json::to_string(&(&s.id, &s.score, &s.score_breakdown, &s.config_snapshot)).unwrap()
    };
    assert_eq!(plain(a), plain(b));
    assert_eq!(
        (a.assignments.len(), &a.warnings),
        (b.assignments.len(), &b.warnings)
    );
    for (x, y) in a.assignments.iter().zip(&b.assignments) {
        assert_eq!((&x.note_id, &x.part, x.hand), (&y.note_id, &y.part, y.hand));
        assert!(
            (x.start_seconds - y.start_seconds).abs() < 1e-5
                && (x.end_seconds - y.end_seconds).abs() < 1e-5
        );
    }
    // 剛好在音符時間上的，還原後一點都不能差
    let own = |a: &Assignment| {
        let note = notes.iter().find(|n| n.id == a.note_id).unwrap();
        (
            a.start_seconds == note.time_seconds,
            a.end_seconds == note.end_seconds,
        )
    };
    let exact: Vec<_> = a.assignments.iter().map(own).collect();
    assert!(exact.iter().any(|(start, _)| *start));
    assert_eq!(exact, b.assignments.iter().map(own).collect::<Vec<_>>());
    for (x, y) in [
        (&a.left_segments, &b.left_segments),
        (&a.right_segments, &b.right_segments),
    ] {
        assert_eq!(x.len(), y.len());
        for (x, y) in x.iter().zip(y) {
            assert_eq!(
                (&x.mode, &x.note_id, x.samples.len()),
                (&y.mode, &y.note_id, y.samples.len())
            );
            assert_eq!(y.samples[0].time_seconds, y.start_seconds);
            assert_eq!(y.samples.last().unwrap().time_seconds, y.end_seconds);
            for (p, q) in x.samples.iter().zip(&y.samples) {
                assert!((p.time_seconds - q.time_seconds).abs() < 1e-5);
                assert!((p.x - q.x).abs() < 1e-4 && (p.y - q.y).abs() < 1e-4);
            }
        }
    }
    let (p, q) = (a.posture.as_ref().unwrap(), b.posture.as_ref().unwrap());
    assert_eq!(p.samples.len(), q.samples.len());
}

#[test]
fn keeps_any_model_scores() {
    let chart = read_chart(String::new(), SOURCE).chart.unwrap();
    let steps: Vec<String> = chart
        .notes
        .iter()
        .map(|n| format!("{}:hand", n.id))
        .collect();
    // 每一步 64 個分數，兩端的極值都要有
    let mut seed = 7u32;
    let mut byte = || {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        match seed >> 28 {
            0..=3 => 0x7f,
            4..=7 => 0x80,
            _ => (seed >> 16) as u8,
        }
    };
    let scores = (0..steps.len() * 64)
        .map(|_| format!("{:02x}", byte()))
        .collect();
    let outlook = HandOutlook {
        steps,
        scores,
        flip_at: 0.62,
    };
    let stored = StoredResult::new(&chart, &config(), &[], Some(&outlook)).unwrap();
    let stored: StoredResult =
        serde_json::from_str(&serde_json::to_string(&stored).unwrap()).unwrap();
    assert_eq!(stored.restore(&chart, &config()).unwrap().1, Some(outlook));
}

/// 手掌蓋不到時求解器會改用備用的半徑；打開後盤面要照那個半徑畫。
#[test]
fn keeps_parameters_the_solver_changed() {
    let source = "(120){4}1h[1:1],B3h[4:1]/B6h[4:1],,,,E";
    let config = SolverConfig {
        palm_radius: 0.35,
        ..SolverConfig::v3()
    };
    let before = solve(source, config.clone());
    let after = reopen(&before, source, &config);
    let used = |r: &AnalyzeResponse| serde_json::to_value(&r.solutions[0].config_snapshot).unwrap();
    assert_eq!(used(&after)["palmRadius"], 0.7);
    assert_eq!(used(&before), used(&after));
}

#[test]
fn refuses_a_different_chart() {
    let before = solve(SOURCE, config());
    let other = reopen(&before, "(120){4}1,2,E\n", &config());
    assert_eq!(
        (other.status.as_str(), other.solutions.len()),
        ("invalid", 0)
    );
    assert_eq!(other.diagnostics.last().unwrap().code, "result_mismatch");
}

/// 第 1 版手順檔裡的一張譜；格式改了也要打得開已經發出去的檔案。
#[test]
fn opens_a_version_one_file() {
    let stored = serde_json::from_str(include_str!("fixtures/stored_v1.json")).unwrap();
    let after = open_result("t".into(), "(120){4}1,3-7[8:1],E\n", &stored, &config());
    assert_eq!(after.status, "ok", "{:?}", after.diagnostics);
    let (solution, outlook) = (&after.solutions[0], after.hand_outlook.unwrap());
    let steps = solution
        .assignments
        .iter()
        .map(|a| (a.part.as_str(), a.hand, a.start_seconds, a.end_seconds));
    assert_eq!(
        steps.collect::<Vec<_>>(),
        [
            ("contact", Hand::R, 0.0, 0.03),
            ("head", Hand::R, 0.5, 0.53),
            ("slide", Hand::R, 1.0, 1.25)
        ]
    );
    let end = solution
        .right_segments
        .last()
        .unwrap()
        .samples
        .last()
        .unwrap();
    assert_eq!((end.time_seconds, end.x, end.y), (1.25, -0.9239, -0.3827));
    assert_eq!(
        (outlook.steps.len(), outlook.scores.len(), outlook.flip_at),
        (3, 3 * 64 * 2, 0.6)
    );
    assert_eq!(
        [0, 128, 256].map(|i| &outlook.scores[i..i + 4]),
        ["1818", "3232", "fa28"]
    );
}

#[test]
fn chart_key_follows_the_notes_not_the_text() {
    let key = |source: &str| chart_key(&read_chart(String::new(), source).chart.unwrap());
    let plain = "(120){4}1,2h[4:1],3-7[8:1],E1,E\n";
    // 發出去的手順檔裡寫的就是這個值，算法不能改
    assert_eq!(key(plain), "9862edf7e4049c91");
    // 同樣的音符：多了標題與註解、換行不同、拍數寫法不同
    assert_eq!(
        key(plain),
        key("&title=x\n&inote_5=(120){4}1,\n2h[4:1],||comment\n3-7[8:1],E1,\nE\n")
    );
    assert_eq!(key(plain), key("(120){8}1,,2h[8:2],,3-7[8:1],,E1,,E\n"));
    for other in [
        "(121){4}1,2h[4:1],3-7[8:1],E1,E\n",
        "(120){4}1,2h[8:1],3-7[8:1],E1,E\n",
        "(120){4}1,2h[4:1],3>7[8:1],E1,E\n",
        "(120){4}1,2h[4:1],3-7[8:1],E2,E\n",
        "(120){4}1b,2h[4:1],3-7[8:1],E1,E\n",
        "(120){4}1,2h[4:1],3-7[8:1],E1,1,E\n",
    ] {
        assert_ne!(key(plain), key(other), "{other}");
    }
}
