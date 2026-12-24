//! TemotoAI-3 第二段的比對資料：每首輸出第一段的把握與手、步驟、圖、特徵、分數與要換的步驟，
//! 給訓練程式（J:\MaiMotionML\shape\parity_moegi.py）從同一份譜面自己算一遍再比。
//! cargo run --release --example shape_parity -- <輸出.json> <譜面.txt | 評估包.json#編號> …
use mai_motion_core::shape::{right_probability, ShapeInput};
use mai_motion_core::temoto::{features, TemotoModel};
use mai_motion_core::*;
use serde_json::{json, Value};

fn main() {
    let mut args = std::env::args().skip(1);
    let out = args.next().expect("輸出檔");
    let first = TemotoModel::builtin("temoto-2-asagi").unwrap();
    let shape = TemotoModel::builtin("temoto-3-moegi")
        .unwrap()
        .shape()
        .unwrap();
    let songs: Vec<Value> = args
        .map(|arg| {
            let text = |p: &str| std::fs::read_to_string(p).expect(p);
            let (source, first_seconds) = match arg.rsplit_once('#') {
                Some((bundle, index)) => {
                    let bundle: Value = serde_json::from_str(&text(bundle)).unwrap();
                    let c = &bundle["items"][index.parse::<usize>().unwrap()]["annotation"]["chart"];
                    (
                        c["source"].as_str().unwrap().to_string(),
                        c["firstSeconds"].as_f64().unwrap_or(0.0),
                    )
                }
                None => (text(&arg), 0.0),
            };
            let solve = |ml: Option<&str>| {
                let mut solver_config = SolverConfig::v3();
                solver_config.stair_flow = true;
                solver_config.ml_model = ml.map(Into::into);
                analyze_chart_partial(AnalyzeRequest {
                    request_id: "parity".into(),
                    source: source.clone(),
                    first_seconds,
                    solver_config,
                })
            };
            let chart = parse_chart(&source, first_seconds).unwrap().chart;
            // 第一段：底層模型的手 → 各成員的把握；重新求解後的手
            let (input, members) = scoring_v3::with_tuning(first.tuning().unwrap(), || {
                let base = solve(None);
                let input = features(&chart, base.solutions.first());
                let members = first.predict_members(&input);
                (input, members)
            });
            let asagi = solve(Some("temoto-2-asagi"));
            let top = &asagi.solutions[0];
            let picture = ShapeInput::new(&chart, top, &input.order, &members);
            let clock = std::time::Instant::now();
            let scores = shape.scores(&picture, None).unwrap();
            let seconds = clock.elapsed().as_secs_f64();
            eprintln!(
                "{arg}：{} 步、{} 格，第二段 {seconds:.2} 秒",
                picture.steps.len(),
                picture.width
            );
            json!({
                "name": arg,
                "chart": &chart,
                "order": &input.order,
                "members": members.iter().map(|m| m.iter().map(|p| p.to_vec()).collect::<Vec<_>>()).collect::<Vec<_>>(),
                "assignments": &top.assignments,
                "steps": picture.steps.iter().map(|s| json!({
                    "note": s.note, "track": s.track, "t0": s.start, "t1": s.end, "from": s.from, "to": s.to,
                    "kind": s.kind, "ring": s.ring, "ang": s.angle, "col": s.column,
                    "head": s.head.map_or(-1, |h| h as i64), "hand": s.hand, "lg": s.belief, "sd": s.spread,
                })).collect::<Vec<_>>(),
                "width": picture.width,
                "picture": picture.picture.iter().map(|v| (v * 255.0).round() as u8).collect::<Vec<_>>(),
                "features": picture.features().iter().map(|f| json!({
                    "known": f.known, "past": f.past.iter().map(|p| p.to_vec()).collect::<Vec<_>>(),
                    "still": f.still.to_vec(), "sided": f.sided.to_vec(), "own": f.own.map_or(-1, |o| o as i64),
                })).collect::<Vec<_>>(),
                "scores": scores.iter().map(|s| s.to_vec()).collect::<Vec<_>>(),
                "right": right_probability(&scores),
                "changes": shape.changes(&picture, &scores),
                "seconds": seconds,
            })
        })
        .collect();
    std::fs::write(&out, serde_json::to_string(&songs).unwrap()).unwrap();
}
