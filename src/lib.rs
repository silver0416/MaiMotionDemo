pub mod annotation;
mod geometry;
mod judge;
mod model;
mod parser;
mod posture;
pub mod scoring;
pub mod scoring_v3;
/// TemotoAI-3 的第二段；公開給比對用的例子與測試。
#[doc(hidden)]
pub mod shape;
mod solver;
mod stored;
pub mod temoto;

pub use annotation::{
    evaluate_annotation, EvaluateRequest, EvaluateResponse, HandAnnotation, RouteAnnotation,
    RouteScore, MAIN_ROUTE,
};
/// 依 Slide 判定佇列模擬手部折線（測試與驗證用）。
#[doc(hidden)]
pub use judge::{finger_reach, simulate_route};
pub use model::*;
pub use parser::{parse_chart, ParseOutput};
/// 姿勢模型（顯示用的衍生資料，見 docs/RULEBOOK.md §11）。
pub use posture::{
    arm_pose, compute_posture, compute_posture_with, ArmPose, PostureParams, POSTURE_STEP_SECONDS,
};
/// 標注的「動態預填」：改了手之後，後面還沒確認的步驟哪些要跟著換。
pub use shape::{
    confidence, doubtful_spots, follow_edit, DoubtRequest, FollowRequest, HandOutlook,
};
/// Debug-only V3 replay of the Top-1 candidate's ownership, roles and lookahead.
pub use solver::trace_v3;
/// 可中斷的分析：旗標設為 true 後，進行中的求解盡快結束。
pub use solver::with_cancel;
/// 學權重用：求解後以探測權重重算最佳路線的總成本（examples/learn_weights.rs）。
#[doc(hidden)]
pub use solver::with_probes;
/// 分組認知樣板：樂句切分（學習用）、換樣板表（評估用）、給定分組（研究用）與自動分組
/// （motion_group_keys 是 app 標註預填分組用的擬人切法）。
#[doc(hidden)]
pub use solver::{
    auto_group_keys, auto_group_rules, motion_group_keys, phrase_shapes, set_templates, with_groups,
};
/// 存下來的結果：不用重算就打得開（見 docs/CONTRACT.md「手順檔」）。
pub use stored::{chart_key, StoredResult};

pub fn analyze_chart(request: AnalyzeRequest) -> AnalyzeResponse {
    analyze(request, false)
}

/// App 用的分析：模型本身走不下去時不整份放棄，略過做不到的音符、其餘照常求解（部分解）。
/// 略過的部分列在每個方案的 skipped，狀態仍是 ok。
pub fn analyze_chart_partial(request: AnalyzeRequest) -> AnalyzeResponse {
    analyze(request, true)
}

/// 只讀譜、不求解：盤面照常顯示音符，沒有任何方案。標記指示檔的曲目用，標記者不能看到模型的手。
pub fn read_chart(request_id: String, source: &str) -> AnalyzeResponse {
    let mut response = blank_response(request_id, 4);
    if let Some(chart) = parse_into(&mut response, source, 0.0) {
        response.status = "ok".into();
        response.chart = Some(chart);
    }
    response
}

/// 打開存下來的結果：譜面照原文讀，方案直接還原，不用重算；和分析的回應一樣，只差取整。
/// 對不起來時狀態是 invalid。
pub fn open_result(
    request_id: String,
    source: &str,
    stored: &StoredResult,
    config: &SolverConfig,
) -> AnalyzeResponse {
    let mut response = read_chart(request_id, source);
    let Some(chart) = &response.chart else {
        return response;
    };
    match stored.restore(chart, config) {
        Ok((solutions, outlook)) => {
            response.solutions = solutions;
            response.hand_outlook = outlook;
        }
        Err(message) => {
            response.status = "invalid".into();
            response
                .diagnostics
                .push(Diagnostic::plain("result_mismatch", message));
        }
    }
    response
}

fn blank_response(request_id: String, schema_version: u32) -> AnalyzeResponse {
    AnalyzeResponse {
        schema_version,
        request_id,
        status: "invalid".into(),
        diagnostics: vec![],
        chart: None,
        solutions: vec![],
        hand_outlook: None,
    }
}

/// 解析原文，提醒與錯誤都記進回應；讀不過時回傳 None，狀態是 unsupported 或 invalid。
fn parse_into(response: &mut AnalyzeResponse, source: &str, first_seconds: f64) -> Option<Chart> {
    match parse_chart(source, first_seconds) {
        Ok(parsed) => {
            response.diagnostics.extend(parsed.notices);
            Some(parsed.chart)
        }
        Err(diagnostic) => {
            response.status = if diagnostic.code == "unsupported" {
                "unsupported"
            } else {
                "invalid"
            }
            .into();
            response.diagnostics.push(diagnostic);
            None
        }
    }
}

fn analyze(request: AnalyzeRequest, partial: bool) -> AnalyzeResponse {
    let schema_version = if request.solver_config.is_v3() {
        4
    } else if request.solver_config.is_v2() {
        3
    } else {
        2
    };
    let mut response = blank_response(request.request_id, schema_version);
    if let Err(message) = request.solver_config.validate() {
        response
            .diagnostics
            .push(Diagnostic::plain("invalid_config", message));
        return response;
    }
    let Some(chart) = parse_into(&mut response, &request.source, request.first_seconds) else {
        return response;
    };
    let solved = match request
        .solver_config
        .ml_model
        .as_deref()
        .and_then(temoto::TemotoModel::builtin)
    {
        Some(model) => temoto::solve_with_outlook(&chart, &request.solver_config, model, partial)
            .map(|(solutions, outlook)| {
                response.hand_outlook = outlook;
                solutions
            }),
        None => scoring_v3::with_variant(request.solver_config.v3_variant.as_deref(), || {
            if partial {
                solver::solve_partial(&chart, &request.solver_config)
            } else {
                solver::solve(&chart, &request.solver_config)
            }
        }),
    };
    match solved {
        Ok(solutions) => {
            response.status = "ok".into();
            response.solutions = solutions;
        }
        Err(diagnostic) => {
            response.status = diagnostic.code.clone();
            response.diagnostics.push(diagnostic);
        }
    }
    response.chart = Some(chart);
    response
}
