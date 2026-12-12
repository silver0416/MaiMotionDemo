//! 姿勢模型（src/posture.rs、docs/RULEBOOK.md §11）：解完之後從兩手軌跡推出身體、手肘與手掌方向。
//! 只供顯示，不影響左右手分配與評分。
use mai_motion_core::*;

fn point(x: f64, y: f64) -> Point {
    Point { x, y }
}

fn shoulders(body_x: f64, params: &PostureParams) -> (Point, Point) {
    (
        point(body_x - params.shoulder_half, params.body_y),
        point(body_x + params.shoulder_half, params.body_y),
    )
}

fn analyze(source: &str) -> AnalyzeResponse {
    let response = analyze_chart(AnalyzeRequest {
        request_id: "posture".into(),
        source: source.into(),
        first_seconds: 0.0,
        solver_config: SolverConfig::v3(),
    });
    assert_eq!(response.status, "ok", "{:?}", response.diagnostics);
    response
}

/// 盤面內（含邊緣）的一格格手的位置。
fn disc_points(step: f64) -> Vec<Point> {
    let mut out = Vec::new();
    let mut x: f64 = -1.0;
    while x <= 1.0 + 1e-9 {
        let mut y: f64 = -1.0;
        while y <= 1.0 + 1e-9 {
            if x.hypot(y) <= 1.0 + 1e-9 {
                out.push(point(x, y));
            }
            y += step;
        }
        x += step;
    }
    out
}

#[test]
fn left_and_right_arms_mirror_each_other() {
    let params = PostureParams::default();
    for body_x in [-0.6, 0.0, 0.4] {
        for hand in disc_points(0.25) {
            let (left_shoulder, _) = shoulders(body_x, &params);
            let (_, right_shoulder) = shoulders(-body_x, &params);
            let left = arm_pose(true, left_shoulder, hand, 0.0, &params);
            let right = arm_pose(false, right_shoulder, point(-hand.x, hand.y), 0.0, &params);
            assert!((left.elbow.x + right.elbow.x).abs() < 1e-9);
            assert!((left.elbow.y - right.elbow.y).abs() < 1e-9);
            assert!((left.hand_degrees + right.hand_degrees).abs() < 1e-9);
        }
    }
}

#[test]
fn elbow_stays_on_its_rail_outside_the_disc() {
    let params = PostureParams::default();
    for body_x in [-0.8, -0.3, 0.0, 0.3, 0.8] {
        let (left_shoulder, right_shoulder) = shoulders(body_x, &params);
        for hand in disc_points(0.1) {
            for (left, shoulder) in [(true, left_shoulder), (false, right_shoulder)] {
                let pose = arm_pose(left, shoulder, hand, 0.0, &params);
                // 在軌道上：到肩膀的距離就是上臂長。
                assert!((pose.elbow.distance(shoulder) - params.upper_arm).abs() < 1e-9);
                // 軌道在盤面外。
                assert!(pose.elbow.x.hypot(pose.elbow.y) > 1.0, "{pose:?}");
                // 在合法範圍內：從正上方往外側轉的角度。
                let side = if left { -1.0 } else { 1.0 };
                let outward = (side * (pose.elbow.x - shoulder.x))
                    .atan2(shoulder.y - pose.elbow.y)
                    .to_degrees();
                assert!(
                    outward >= params.elbow_min_degrees - 1e-6
                        && outward <= params.elbow_max_degrees + 1e-6,
                    "{outward}"
                );
            }
        }
    }
}

#[test]
fn hand_direction_changes_smoothly_with_position() {
    let params = PostureParams::default();
    let step = 0.01;
    for body_x in [-0.8, 0.0, 0.8] {
        let (left_shoulder, right_shoulder) = shoulders(body_x, &params);
        for hand in disc_points(0.05) {
            for (dx, dy) in [(step, 0.0), (0.0, step)] {
                let moved = point(hand.x + dx, hand.y + dy);
                for (left, shoulder) in [(true, left_shoulder), (false, right_shoulder)] {
                    let a = arm_pose(left, shoulder, hand, 0.0, &params);
                    let b = arm_pose(left, shoulder, moved, 0.0, &params);
                    // 手移動盤面半徑的 1%，手掌方向最多變 2 度。手肘在手臂快伸直時移得比較快
                    // （伸直的那一刻是連續的，但變化率很大），所以只要求不會跳。
                    assert!(
                        (a.hand_degrees - b.hand_degrees).abs() < 2.0,
                        "{hand:?} {a:?} {b:?}"
                    );
                    assert!(a.elbow.distance(b.elbow) < 0.08, "{hand:?} {a:?} {b:?}");
                }
            }
        }
    }
}

#[test]
fn hands_toe_in_when_the_body_is_centred() {
    let params = PostureParams::default();
    let (left_shoulder, right_shoulder) = shoulders(0.0, &params);
    // 兩手各自在自己那一側、身體在正中央：左手順時針、右手逆時針。
    for hand in [point(-0.5, -0.5), point(-0.3, 0.0), point(-0.6, 0.4)] {
        let left = arm_pose(true, left_shoulder, hand, 0.0, &params);
        let right = arm_pose(false, right_shoulder, point(-hand.x, hand.y), 0.0, &params);
        assert!(left.hand_degrees > 0.0, "{left:?}");
        assert!(right.hand_degrees < 0.0, "{right:?}");
    }
}

#[test]
fn leaning_keeps_both_hands_forehand_on_the_lower_left() {
    // 兩手一直在 5、6 號位：身體靠到左邊並轉過來面向圓心；相對於轉過去的身體，兩隻手對稱、都是正手。
    // 身體不動的話，右手要橫過身體去打。
    let response = analyze("(120){4}5/6,5/6,5/6,5/6,5/6,5/6,E");
    let solution = &response.solutions[0];
    let leaning = solution.posture.as_ref().expect("posture");
    let still = compute_posture_with(
        &solution.left_segments,
        &solution.right_segments,
        &PostureParams {
            lean_gain: 0.0,
            ..PostureParams::default()
        },
    )
    .unwrap();
    // 取第三拍（1.0 秒）附近。
    let index = ((1.0 - leaning.start_seconds) / leaning.step_seconds).round() as usize;
    let with_lean = leaning.samples[index];
    let without = still.samples[index];
    assert!(with_lean[0] < -0.3, "肩膀中心應該往左移：{with_lean:?}");
    assert!(with_lean[2] > 8.0, "身體靠到左邊後應該轉向右上、面向圓心：{with_lean:?}");
    assert_eq!((without[0], without[2]), (0.0, 0.0));
    // 要橫過身體去打的那隻手（右手）：身體靠過去之後，畫面上接近正的；身體不動時斜得多。
    assert!(with_lean[8].abs() + 10.0 < without[8].abs(), "{without:?} {with_lean:?}");
    // 兩隻手仍然是內八（左手順時針、右手逆時針），相對於身體都在手腕的範圍內。
    assert!(with_lean[5] > 0.0 && with_lean[8] < 0.0, "{with_lean:?}");
    let worst = |row: [f32; 9]| (row[5] - row[2]).abs().max((row[8] - row[2]).abs());
    assert!(worst(with_lean) < 35.0, "{with_lean:?}");
}

#[test]
fn tilted_body_carries_the_arm_frame_with_it() {
    // 整個人（肩膀、手）繞著某一點轉 20 度，手肘與手掌方向也跟著轉 20 度：姿勢是相對於身體的。
    let params = PostureParams::default();
    let turn = 20.0_f64.to_radians();
    let rotate = |p: Point| point(p.x * turn.cos() - p.y * turn.sin(), p.x * turn.sin() + p.y * turn.cos());
    let (left_shoulder, _) = shoulders(0.0, &params);
    for hand in [point(-0.5, -0.5), point(0.2, 0.3), point(-0.9, 0.3)] {
        let upright = arm_pose(true, left_shoulder, hand, 0.0, &params);
        let tilted = arm_pose(true, rotate(left_shoulder), rotate(hand), 20.0, &params);
        assert!(tilted.elbow.distance(rotate(upright.elbow)) < 1e-9);
        assert!((tilted.hand_degrees - (upright.hand_degrees + 20.0)).abs() < 1e-9);
    }
}

#[test]
fn posture_covers_the_whole_track_and_is_deterministic() {
    let source = "(120){4}1,8,2,7,3-7[4:1],6,E";
    let first = analyze(source);
    let second = analyze(source);
    for (a, b) in first.solutions.iter().zip(&second.solutions) {
        let posture = a.posture.as_ref().expect("posture");
        assert_eq!(a.posture, b.posture);
        let start = a
            .left_segments
            .iter()
            .chain(&a.right_segments)
            .map(|s| s.start_seconds)
            .fold(f64::INFINITY, f64::min);
        let end = a
            .left_segments
            .iter()
            .chain(&a.right_segments)
            .map(|s| s.end_seconds)
            .fold(f64::NEG_INFINITY, f64::max);
        assert_eq!(posture.start_seconds, start);
        assert_eq!(posture.step_seconds, POSTURE_STEP_SECONDS);
        let last = posture.start_seconds + (posture.samples.len() - 1) as f64 * posture.step_seconds;
        assert!(last >= end - 1e-9 && last < end + posture.step_seconds, "{last} {end}");
        assert!(posture.samples.iter().flatten().all(|v| v.is_finite()));
    }
}

#[test]
fn solutions_saved_before_posture_existed_still_load() {
    let response = analyze("(120){4}1,8,E");
    let mut json = serde_json::to_value(&response).unwrap();
    for solution in json["solutions"].as_array_mut().unwrap() {
        assert!(solution.get("posture").is_some());
        solution.as_object_mut().unwrap().remove("posture");
    }
    let loaded: AnalyzeResponse = serde_json::from_value(json).unwrap();
    assert!(loaded.solutions.iter().all(|s| s.posture.is_none()));
}
