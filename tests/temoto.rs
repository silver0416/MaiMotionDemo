//! Temoto 模型：Rust 推論必須與 PyTorch 一致，整條流程的結果動作上做得到。
use mai_motion_core::scoring_v3::{variant_tuning, with_tuning, V3_VARIANTS};
use mai_motion_core::shape::{right_probability, ShapeInput, ShapeModel};
use mai_motion_core::temoto::{features, TemotoModel, MODEL_IDS};
use mai_motion_core::*;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::LazyLock;

const CHART: &str = include_str!("charts/speed_first_full.txt");

fn request(ml: Option<&str>) -> AnalyzeRequest {
    let mut solver_config = SolverConfig::v3();
    solver_config.ml_model = ml.map(Into::into);
    AnalyzeRequest {
        request_id: "temoto".into(),
        source: CHART.into(),
        first_seconds: 0.0,
        solver_config,
    }
}

/// 參考機率算出來時求解器給的手順（charts/speed_first_hands.json：每顆音符兩個字，接觸的手與滑行的
/// 手）。推論照存下來的手順比對，求解器之後改了手順也不受影響。
fn reference_solution(chart: &Chart, name: &str) -> Solution {
    let table: serde_json::Value =
        serde_json::from_str(include_str!("charts/speed_first_hands.json")).unwrap();
    let hands = table[name].as_str().unwrap().as_bytes();
    assert_eq!(hands.len(), 2 * chart.notes.len());
    let mut request = request(None);
    request.source = "(120){4}1,E".into();
    let mut solution = analyze_chart(request).solutions.remove(0);
    solution.assignments.clear();
    for (note, hands) in chart.notes.iter().zip(hands.chunks(2)) {
        for (part, hand) in ["contact", "slide"].into_iter().zip(hands) {
            if *hand != b'-' {
                solution.assignments.push(Assignment {
                    note_id: note.id.clone(),
                    part: part.into(),
                    hand: if *hand == b'R' { Hand::R } else { Hand::L },
                    start_seconds: note.time_seconds,
                    end_seconds: note.end_seconds,
                });
            }
        }
    }
    solution
}

#[test]
fn builtin_models_load() {
    for id in MODEL_IDS {
        let model = TemotoModel::builtin(id).expect(id);
        assert_eq!(model.name, id);
    }
    assert!(TemotoModel::builtin("temoto-9").is_none());
    // akane 附帶 V3.1 的權重，tokiwa 用出貨的 V3
    assert!(TemotoModel::builtin("temoto-1-akane")
        .unwrap()
        .tuning()
        .is_some());
    assert!(TemotoModel::builtin("temoto-1-tokiwa")
        .unwrap()
        .tuning()
        .is_none());
    // 改動門檻：tokiwa 要把握 0.6 才改，akane 0.5
    assert_eq!(
        TemotoModel::builtin("temoto-1-tokiwa").unwrap().flip_at(),
        0.6
    );
    assert_eq!(
        TemotoModel::builtin("temoto-1-akane").unwrap().flip_at(),
        0.5
    );
    // ruri：分組架構，附帶 V3.2 的權重，門檻 0.5
    let ruri = TemotoModel::builtin("temoto-1-ruri").unwrap();
    assert!(ruri.grouped());
    assert!(!TemotoModel::builtin("temoto-1-akane").unwrap().grouped());
    assert_eq!(ruri.flip_at(), 0.5);
    assert_eq!(
        serde_json::to_value(ruri.tuning().unwrap()).unwrap(),
        serde_json::to_value(variant_tuning("v3.2").unwrap()).unwrap()
    );
    // rurikon（ruri 的網路）與 ayame（V4 重訓）：分組架構，附帶 V4 的權重（含 touchPalm、tripletAlt），門檻 0.5
    for id in ["temoto-1-rurikon", "temoto-1-ayame"] {
        let model = TemotoModel::builtin(id).unwrap();
        assert!(model.grouped(), "{id}");
        assert_eq!(model.flip_at(), 0.5, "{id}");
        assert_eq!(
            serde_json::to_value(model.tuning().unwrap()).unwrap(),
            serde_json::to_value(variant_tuning("v4").unwrap()).unwrap(),
            "{id}"
        );
    }
    // konruri（紺瑠璃）與 shoubu（菖蒲，しょうぶ）：同樣兩個網路（共用模型檔）改配 V4.1 的權重，門檻 0.5；
    // yamabuki（山吹）與 entan（鉛丹，山吹再補影片的 Touch／Slide 標籤）是 TemotoAI-2：分組架構，
    // 模型檔本身附 V4.1 的權重，門檻 0.5
    for id in [
        "temoto-1-konruri",
        "temoto-1-shoubu",
        "temoto-2-yamabuki",
        "temoto-2-entan",
    ] {
        let model = TemotoModel::builtin(id).unwrap();
        assert!(model.grouped(), "{id}");
        assert_eq!(model.flip_at(), 0.5, "{id}");
        assert_eq!(
            serde_json::to_value(model.tuning().unwrap()).unwrap(),
            serde_json::to_value(variant_tuning("v4.1").unwrap()).unwrap(),
            "{id}"
        );
    }
}

/// asagi（浅葱，TemotoAI-2）：再加 51 首手標與第 3 版特徵「兩手現在在哪裡」；2026-11-23 換成照 V4.3 的手
/// 重訓的版本，模型檔附 V4.3 的權重，門檻 0.5。
#[test]
fn asagi_carries_v43_tuning() {
    let model = TemotoModel::builtin("temoto-2-asagi").unwrap();
    assert!(model.grouped());
    assert_eq!(model.flip_at(), 0.5);
    assert_eq!(
        serde_json::to_value(model.tuning().unwrap()).unwrap(),
        serde_json::to_value(variant_tuning("v4.3").unwrap()).unwrap()
    );
}

/// moegi（萌黄，TemotoAI-3）：第一段就是浅葱，網路、權重與門檻都沒動，只多了看整首的第二段。
#[test]
fn moegi_keeps_asagi_as_its_first_stage() {
    let asagi = TemotoModel::builtin("temoto-2-asagi").unwrap();
    let moegi = TemotoModel::builtin("temoto-3-moegi").unwrap();
    assert!(asagi.shape().is_none());
    assert!(moegi.shape().is_some());
    assert_eq!(moegi.note_head(), "Temoto-3");
    assert_eq!(asagi.note_head(), "Temoto-2");
    assert!(moegi.grouped());
    assert_eq!(moegi.flip_at(), asagi.flip_at());
    assert_eq!(
        serde_json::to_value(moegi.tuning().unwrap()).unwrap(),
        serde_json::to_value(asagi.tuning().unwrap()).unwrap()
    );
    let chart = parse_chart(CHART, 0.0).unwrap().chart;
    let input = features(&chart, None);
    assert_eq!(moegi.predict(&input), asagi.predict(&input));
}

/// 萌黄第二段的輸入，和 `solve_with_outlook` 裡做的一樣：浅葱各成員的把握，加上浅葱重新求解後的手。
fn second_stage() -> (Chart, ShapeInput, &'static ShapeModel) {
    let asagi = TemotoModel::builtin("temoto-2-asagi").unwrap();
    let chart = parse_chart(CHART, 0.0).unwrap().chart;
    let (order, members) = with_tuning(asagi.tuning().unwrap(), || {
        let input = features(&chart, Some(&reference_solution(&chart, "asagiBase")));
        let members = asagi.predict_members(&input);
        (input.order, members)
    });
    let corrected = reference_solution(&chart, "asagi");
    let picture = ShapeInput::new(&chart, &corrected, &order, &members);
    let shape = TemotoModel::builtin("temoto-3-moegi")
        .unwrap()
        .shape()
        .unwrap();
    (chart, picture, shape)
}

/// 參考機率由 J:\MaiMotionML\shape\parity_moegi.py --ref 以同一組 f16 權重算出；步驟的順序、
/// 每一步原本用哪隻手也一起比對。取消旗標立起來時不給結果。
#[test]
fn second_stage_matches_pytorch() {
    let reference: serde_json::Value =
        serde_json::from_str(include_str!("charts/temoto_moegi_speed_first_ref.json")).unwrap();
    let (chart, picture, shape) = second_stage();
    let keys: Vec<String> = picture
        .steps
        .iter()
        .map(|s| {
            let mark = if s.track { "~" } else { "" };
            format!("{}{mark}", chart.notes[s.note].key)
        })
        .collect();
    let hands: Vec<i8> = picture.steps.iter().map(|s| s.hand).collect();
    assert_eq!(serde_json::json!(keys), reference["keys"], "步驟的順序不同");
    assert_eq!(serde_json::json!(hands), reference["hand"], "原本的手不同");
    let right = right_probability(&shape.scores(&picture, None).unwrap());
    let want = reference["p"].as_array().unwrap();
    assert_eq!(right.len(), want.len());
    for (i, (p, want)) in right.iter().zip(want).enumerate() {
        let want = want.as_f64().unwrap();
        assert!((p - want).abs() < 1e-4, "{}：{p} ≠ {want}", keys[i]);
    }
    let stop = AtomicBool::new(true);
    assert!(shape.scores(&picture, Some(&stop)).is_none());
}

static MOEGI: LazyLock<AnalyzeResponse> = LazyLock::new(|| {
    let mut moegi = request(Some("temoto-3-moegi"));
    moegi.solver_config.stair_flow = true;
    analyze_chart(moegi)
});

/// 萌黄的結果附上的換手依據，和最佳方案每一步的手：接觸與滑行都有，一步不缺。
fn moegi_hands() -> (HandOutlook, Vec<Option<Hand>>) {
    let outlook = MOEGI.hand_outlook.clone().unwrap();
    let assignments = &MOEGI.solutions[0].assignments;
    let hands: Vec<Option<Hand>> = outlook
        .steps
        .iter()
        .map(|step| {
            let (id, part) = step.split_once(':').unwrap();
            let mine =
                |a: &&Assignment| a.note_id == id && (a.part == "slide") == (part == "track");
            assignments.iter().find(mine).map(|a| a.hand)
        })
        .collect();
    assert!(hands.iter().all(Option::is_some));
    (outlook, hands)
}

/// 萌黄的結果附上每一步換手的依據，標注頁改了一顆就能算出後面哪些要跟著換；其他模型不附。
#[test]
fn moegi_result_carries_what_following_edits_needs() {
    let json = serde_json::to_value(&*MOEGI).unwrap();
    assert_eq!(json["handOutlook"]["flipAt"], 0.6);
    let mut asagi = request(Some("temoto-2-asagi"));
    asagi.source = "(120){4}1,2,3,4,E".into();
    let json = serde_json::to_value(analyze_chart(asagi)).unwrap();
    assert_eq!(json["status"], "ok");
    assert!(json.get("handOutlook").is_none(), "只有萌黄附上換手的依據");
    let (outlook, hands) = moegi_hands();

    // 一步一步換成另一隻手，前面的都當成確認過：跟著換的只會是還沒確認的，結果固定
    let other = |hand: Option<Hand>| hand.map(|h| if h == Hand::L { Hand::R } else { Hand::L });
    let mut followed = 0;
    for i in 0..60 {
        let mut request = FollowRequest {
            outlook: outlook.clone(),
            before: vec![None; hands.len()],
            after: vec![None; hands.len()],
            drafts: hands.clone(),
        };
        request.before[..=i].copy_from_slice(&hands[..=i]);
        request.after[..=i].copy_from_slice(&hands[..=i]);
        request.after[i] = other(hands[i]);
        request.drafts[..=i].fill(None);
        let steps = follow_edit(&request).unwrap();
        assert_eq!(steps, follow_edit(&request).unwrap());
        assert!(steps.iter().all(|s| outlook.steps[i + 1..].contains(s)));
        followed += steps.len();
    }
    assert!(followed > 0);
}

/// 沒把握的地方只佔一小部分，而且確認一步之後會照著重算：全部看完需要確認的步數比一開始列出來的少。
#[test]
fn moegi_doubts_settle_as_steps_are_confirmed() {
    let (outlook, hands) = moegi_hands();
    let ask = |known: &[Option<Hand>]| {
        let request = DoubtRequest {
            outlook: outlook.clone(),
            known: known.to_vec(),
            hands: hands.clone(),
        };
        let spots = doubtful_spots(&request).unwrap();
        let place = |s: &String| outlook.steps.iter().position(|step| step == s).unwrap();
        let places = |spot: &Vec<String>| spot.iter().map(place).collect::<Vec<_>>();
        spots.iter().map(places).collect::<Vec<_>>()
    };
    let mut known = vec![None; hands.len()];
    let spots = ask(&known);
    let listed = spots.concat();
    assert!(!listed.is_empty() && listed.len() * 5 < hands.len());
    assert!(listed.is_sorted_by(|a, b| a < b));
    // 不同處之間至少隔開 5 步
    assert!(spots.windows(2).all(|w| w[1][0] - w[0][w[0].len() - 1] > 4));

    let mut checked = 0;
    while let Some(&step) = ask(&known).concat().first() {
        assert!(known[step].is_none(), "確認過的不能再列");
        known[step] = hands[step];
        checked += 1;
    }
    assert!(checked < listed.len(), "{checked}／{}", listed.len());
}

/// 提醒文字裡的基座名稱照模型附帶的權重，不是一律寫 V3。
#[test]
fn base_label_follows_model_tuning() {
    for (id, label) in [
        ("temoto-1-tokiwa", "V3"),
        ("temoto-1-akane", "V3.1"),
        ("temoto-1-ruri", "V3.2"),
        ("temoto-1-rurikon", "V4"),
        ("temoto-1-ayame", "V4"),
        ("temoto-1-konruri", "V4.1"),
        ("temoto-1-shoubu", "V4.1"),
        ("temoto-2-yamabuki", "V4.1"),
        ("temoto-2-entan", "V4.1"),
        ("temoto-2-asagi", "V4.3"),
        ("temoto-3-moegi", "V4.3"),
    ] {
        assert_eq!(
            TemotoModel::builtin(id).unwrap().base_label(),
            label,
            "{id}"
        );
    }
}

/// 分組架構（ruri）：參考機率由 J:\MaiMotionML\g1\export_group.py --ref 以同一組 f16 權重算出。
/// 參考的輸入是模型附帶的 V3.2 權重下的手順（存在 speed_first_hands.json）與自動分組；這首超過一個
/// 推論視窗，切段也一起比對。
#[test]
fn group_inference_matches_pytorch() {
    let reference: serde_json::Value =
        serde_json::from_str(include_str!("charts/temoto_ruri_speed_first_ref.json")).unwrap();
    let reference = &reference[0];
    let model = TemotoModel::builtin("temoto-1-ruri").unwrap();
    let chart = parse_chart(CHART, 0.0).unwrap().chart;
    let input = with_tuning(model.tuning().unwrap(), || {
        features(&chart, Some(&reference_solution(&chart, "ruri")))
    });
    let keys: Vec<&str> = input
        .order
        .iter()
        .map(|&i| chart.notes[i].key.as_str())
        .collect();
    let want_keys: Vec<&str> = reference["keys"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k.as_str().unwrap())
        .collect();
    assert_eq!(keys, want_keys, "音符排序與訓練資料不同");
    assert_eq!(
        input.gdesc.len() as u64,
        reference["groups"].as_u64().unwrap(),
        "自動分組數不同"
    );
    assert!(keys.len() > 256, "要超過一個推論視窗才測得到切段");
    let p = model.predict(&input);
    for (i, row) in reference["p"].as_array().unwrap().iter().enumerate() {
        for c in 0..2 {
            let want = row[c].as_f64().unwrap() as f32;
            assert!(
                (p[i][c] - want).abs() < 1e-5,
                "{} 第 {c} 項：{} ≠ {want}",
                keys[i],
                p[i][c]
            );
        }
    }
}

/// 參考機率由訓練程式以同一組 f16 權重算出（J:\MaiMotionML\export_model.py --ref）。
/// 參考的輸入是當時的 V3 手順（還沒有自動分組），存在 speed_first_hands.json。
#[test]
fn inference_matches_pytorch() {
    let reference: serde_json::Value =
        serde_json::from_str(include_str!("charts/temoto_tokiwa_speed_first_ref.json")).unwrap();
    let chart = parse_chart(CHART, 0.0).unwrap().chart;
    let input = features(&chart, Some(&reference_solution(&chart, "tokiwa")));
    let keys: Vec<&str> = input
        .order
        .iter()
        .map(|&i| chart.notes[i].key.as_str())
        .collect();
    let want_keys: Vec<&str> = reference["keys"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k.as_str().unwrap())
        .collect();
    assert_eq!(keys, want_keys, "音符排序與訓練資料不同");
    let p = TemotoModel::builtin("temoto-1-tokiwa")
        .unwrap()
        .predict(&input);
    for (i, row) in reference["p"].as_array().unwrap().iter().enumerate() {
        for c in 0..2 {
            let want = row[c].as_f64().unwrap() as f32;
            assert!(
                (p[i][c] - want).abs() < 1e-4,
                "{} 第 {c} 項：{} ≠ {want}",
                keys[i],
                p[i][c]
            );
        }
    }
}

/// 每個模型各解一整首；一個一個來要將近兩分鐘，所以同時解幾個。
#[test]
fn ml_model_corrects_and_stays_feasible() {
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while let Some(id) = MODEL_IDS.get(next.fetch_add(1, Ordering::Relaxed)) {
                    corrects_and_stays_feasible(id);
                }
            });
        }
    });
}

fn corrects_and_stays_feasible(id: &str) {
    let response = analyze_chart(request(Some(id)));
    assert_eq!(response.status, "ok", "{id}: {:?}", response.diagnostics);
    let top = &response.solutions[0];
    // 提醒開頭照系列：TemotoAI-3 寫 Temoto-3、TemotoAI-2 寫 Temoto-2，其餘 Temoto-1（前端認這個開頭）
    let head = if id.starts_with("temoto-3-") {
        "Temoto-3"
    } else if id.starts_with("temoto-2-") {
        "Temoto-2"
    } else {
        "Temoto-1"
    };
    assert!(
        top.warnings[0].starts_with(head),
        "{id}: {}",
        top.warnings[0]
    );
    assert!(
        top.warnings[0].contains("修改了"),
        "{id}: {}",
        top.warnings[0]
    );
    assert_eq!(top.config_snapshot.ml_model.as_deref(), Some(id));
}

#[test]
fn ml_model_is_v3_only_and_validated() {
    let mut c = SolverConfig::v2();
    c.ml_model = Some("temoto-1-tokiwa".into());
    assert!(c.validate().is_err());
    let mut c = SolverConfig::v3();
    c.ml_model = Some("temoto-9".into());
    assert!(c.validate().is_err());
    // wire：V3 接受 mlModel，省略時為 None 且不輸出
    let c: SolverConfig =
        serde_json::from_str(r#"{"scoringModel":"human-motion-v3","mlModel":"temoto-1-akane"}"#)
            .unwrap();
    assert_eq!(c.ml_model.as_deref(), Some("temoto-1-akane"));
    let plain = serde_json::to_value(SolverConfig::v3()).unwrap();
    assert!(plain.get("mlModel").is_none());
    assert!(serde_json::from_str::<SolverConfig>(
        r#"{"scoringModel":"hand-affinity-v2","mlModel":"temoto-1-akane"}"#
    )
    .is_err());
}

/// V3 變體：V3.1 是重新擬合的權重，V3.2 只再把 starSwitch 降到 0.1。
#[test]
fn v3_variants_are_builtin_tunings() {
    let v31 = variant_tuning("v3.1").unwrap();
    let v32 = variant_tuning("v3.2").unwrap();
    assert!(variant_tuning("v3.9").is_none());
    assert_eq!(v32.star_switch, 0.1);
    assert!((v31.star_switch - 0.5724).abs() < 1e-3);
    let (mut a, mut b) = (
        serde_json::to_value(v31).unwrap(),
        serde_json::to_value(v32).unwrap(),
    );
    a.as_object_mut().unwrap().remove("starSwitch");
    b.as_object_mut().unwrap().remove("starSwitch");
    assert_eq!(a, b, "V3.2 和 V3.1 只差 starSwitch");
    // V3.1 就是茜附帶的權重
    assert_eq!(
        serde_json::to_value(
            TemotoModel::builtin("temoto-1-akane")
                .unwrap()
                .tuning()
                .unwrap()
        )
        .unwrap(),
        serde_json::to_value(v31).unwrap()
    );
}

#[test]
fn v3_variant_is_validated_and_used() {
    for id in V3_VARIANTS {
        let mut c = SolverConfig::v3();
        c.v3_variant = Some(id.into());
        assert!(c.validate().is_ok(), "{id}");
        // Temoto 模型自帶基座，不能再指定變體
        c.ml_model = Some("temoto-1-akane".into());
        assert!(c.validate().is_err(), "{id}");
    }
    let mut c = SolverConfig::v3();
    c.v3_variant = Some("v3.9".into());
    assert!(c.validate().is_err());
    let mut c = SolverConfig::v2();
    c.v3_variant = Some("v3.1".into());
    assert!(c.validate().is_err());
    // wire：只有 V3 接受，省略時不輸出
    let c: SolverConfig =
        serde_json::from_str(r#"{"scoringModel":"human-motion-v3","v3Variant":"v3.2"}"#).unwrap();
    assert_eq!(c.v3_variant.as_deref(), Some("v3.2"));
    assert!(serde_json::to_value(SolverConfig::v3())
        .unwrap()
        .get("v3Variant")
        .is_none());
    assert!(serde_json::from_str::<SolverConfig>(
        r#"{"scoringModel":"hand-affinity-v2","v3Variant":"v3.2"}"#
    )
    .is_err());
    // 分析時用變體的權重：和直接套 V3.2 權重求解的結果相同
    let mut req = request(None);
    req.solver_config.v3_variant = Some("v3.2".into());
    let with_variant = analyze_chart(req);
    assert_eq!(with_variant.status, "ok", "{:?}", with_variant.diagnostics);
    assert_eq!(
        with_variant.solutions[0]
            .config_snapshot
            .v3_variant
            .as_deref(),
        Some("v3.2")
    );
    let direct = with_tuning(variant_tuning("v3.2").unwrap(), || {
        analyze_chart(request(None))
    });
    let hands = |r: &AnalyzeResponse| {
        r.solutions[0]
            .assignments
            .iter()
            .map(|a| (a.note_id.clone(), a.part.clone(), a.hand))
            .collect::<Vec<_>>()
    };
    assert_eq!(hands(&with_variant), hands(&direct));
}
