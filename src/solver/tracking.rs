//! V3 的「追蹤用譜面」：求解器照舊使用 motion_start／motion_end 與路徑取樣，
//! 這裡只換掉內部譜面的手部路線與結束時間；回傳給前端的譜面仍是原本的星星路徑。
//!
//! - 預設（畫完）：單條 Slide 沿星星路徑畫到終點，不改動。真人的偷懶是用手掌範圍
//!   同時解決多個音符，因此同時出發、同時結束的 Slide 若一隻手掌蓋得住兩顆星星，
//!   就多一條「掌心沿兩顆星星中點走完」的共用路線。
//! - `slideShortcut`：依判定佇列把路線換成抄近路線，手在尾判正解時刻完成最後一區。
//! - 星星重疊的 Slide（見 overlapping）：追著先出發那條的手順著畫，就同時畫過後出發的那條。
//! - 判定佇列相同、較晚出發的 Slide（見 sweeping）：先出發那條放開後，由畫後一條的那一筆畫完。
//! - 重複寫的 WiFi、同一顆星星一次出發的一整把 Slide（見 following）：只畫帶頭的一條，其餘跟著。
//! - 順路就能碰完整條的 Slide（見 absorbing）：只在求解器補救時用。
//! - 沒寫長度的 Touch Hold：按一下就算完成，照 Touch 處理。

use super::{slide_critical_window, CARRY_TOLERANCE, EPS, JUDGE_FRAME};
use crate::judge::{self, Route};
use crate::{Chart, JudgeArea, PathSample, Point, SolverConfig};
use std::collections::{BTreeMap, BTreeSet};

/// 同時完成的判定區離正解區間邊緣至少留這麼多時間。
const WINDOW_MARGIN: f64 = 2.0 * JUDGE_FRAME;
/// 同一刻從同一點出發、星星重疊的 Slide 至少這麼多條，就固定由最長的一條帶著畫。
const FAN_MIN: usize = 4;
/// Slide 從星星頭判定前這麼多秒起就開始收判定（MajdataPlay SlideBase）。
const SLIDE_OPEN_SECONDS: f64 = 0.05;

fn path_index(chart: &Chart, note: usize) -> Option<usize> {
    let id = chart.notes[note].path_id.as_ref()?;
    chart.paths.iter().position(|p| &p.id == id)
}

/// 尾判正解時刻與 Critical Perfect 區間。
fn judge_window(chart: &Chart, note: usize) -> (f64, (f64, f64)) {
    let n = &chart.notes[note];
    let (start, end) = (n.motion_start.unwrap(), n.motion_end.unwrap());
    let progress = chart.paths[path_index(chart, note).unwrap()].judge_progress;
    (
        start + (end - start) * progress,
        slide_critical_window(start, end, progress),
    )
}

/// 把路線的弧長換成時間比例：手等速前進，但若有佇列提早完成（手掌同時覆蓋多條時），
/// 在那一點之前放慢，讓每條佇列的完成時間都落在自己的 Critical Perfect 區間內。
fn timed(
    route: &Route,
    start: f64,
    finish: f64,
    windows: &[(f64, f64)],
) -> Option<Vec<PathSample>> {
    let span = finish - start;
    if span <= EPS {
        return None;
    }
    let earliest = route.completions.iter().copied().fold(1.0, f64::min);
    // 最早完成的佇列需要的最早時間比例。
    let needed = route
        .completions
        .iter()
        .zip(windows)
        .filter(|(c, _)| (**c - earliest).abs() < 1e-9)
        .map(|(_, (low, _))| (low + WINDOW_MARGIN - start) / span)
        .fold(0.0, f64::max);
    let pivot = if earliest < 1.0 - 1e-9 && needed > earliest {
        Some((earliest, needed.min(1.0 - 1e-6)))
    } else {
        None
    };
    let tau = |a: f64| match pivot {
        Some((at, value)) if a <= at => a / at * value,
        Some((at, value)) => value + (a - at) / (1.0 - at) * (1.0 - value),
        None => a,
    };
    for (c, (low, high)) in route.completions.iter().zip(windows) {
        let t = start + tau(*c) * span;
        if t < low - EPS || t > high + EPS {
            return None;
        }
    }
    let arc = route.samples();
    let mut points: Vec<(f64, Point)> = arc
        .iter()
        .map(|s| (s.u, Point { x: s.x, y: s.y }))
        .collect();
    if let Some((at, _)) = pivot {
        if points.iter().all(|(u, _)| (u - at).abs() > 1e-9) {
            let position = crate::sample_at(&arc, at);
            let index = points.partition_point(|(u, _)| *u < at);
            points.insert(index, (at, position));
        }
    }
    Some(
        points
            .into_iter()
            .map(|(u, p)| PathSample {
                u: tau(u),
                x: p.x,
                y: p.y,
            })
            .collect(),
    )
}

/// 把 [f0, f1] 這段時間比例切出來，重新參數化成 0→1。
fn slice(samples: &[PathSample], f0: f64, f1: f64) -> Vec<PathSample> {
    let span = (f1 - f0).max(EPS);
    let mut out = vec![];
    let head = crate::sample_at(samples, f0);
    out.push(PathSample {
        u: 0.0,
        x: head.x,
        y: head.y,
    });
    for s in samples {
        if s.u > f0 + 1e-12 && s.u < f1 - 1e-12 {
            out.push(PathSample {
                u: (s.u - f0) / span,
                x: s.x,
                y: s.y,
            });
        }
    }
    let tail = crate::sample_at(samples, f1);
    out.push(PathSample {
        u: 1.0,
        x: tail.x,
        y: tail.y,
    });
    out
}

fn same(a: f64, b: f64) -> bool {
    (a - b).abs() < EPS
}

/// 同時出發、同時結束的兩條 Slide 由一隻手掌覆蓋、兩條都畫到終點：掌心沿兩顆星星的
/// 中點走，任何時刻兩顆星星都要在手掌半徑內。
fn palm_trace(a: &crate::SlidePath, b: &crate::SlidePath, palm: f64) -> Option<Vec<PathSample>> {
    const STEPS: usize = 128;
    let mut us: Vec<f64> = (0..=STEPS).map(|k| k as f64 / STEPS as f64).collect();
    us.extend(a.samples.iter().chain(&b.samples).map(|s| s.u));
    us.sort_by(f64::total_cmp);
    us.dedup_by(|x, y| (*x - *y).abs() < 1e-9);
    let mut out = Vec::with_capacity(us.len());
    for u in us {
        let (p, q) = (a.at(u), b.at(u));
        if p.distance(q) * 0.5 > palm + EPS {
            return None;
        }
        let m = p.lerp(q, 0.5);
        out.push(PathSample { u, x: m.x, y: m.y });
    }
    Some(out)
}

/// 星星重疊的 Slide 配對 (b, a)：b 出發時 a 的星星就在 b 的起點，之後到其中一條結束前，
/// 兩顆星星都在 CARRY_TOLERANCE 內。例如 1<1、8<8、7<7 各晚 45° 出發、同方向等速的連鎖，
/// 或後半段與另一條疊在一起的 Slide。只比對星星位置，不看判定區。
fn overlapping(chart: &Chart, slides: &[usize]) -> Vec<(usize, usize)> {
    let star = |i: usize, t: f64| {
        let n = &chart.notes[i];
        let (start, end) = (n.motion_start.unwrap(), n.motion_end.unwrap());
        chart.paths[path_index(chart, i).unwrap()].at((t - start) / (end - start))
    };
    let mut out = vec![];
    for &b in slides {
        let (b0, b1) = (
            chart.notes[b].motion_start.unwrap(),
            chart.notes[b].motion_end.unwrap(),
        );
        for &a in slides {
            let (a0, a1) = (
                chart.notes[a].motion_start.unwrap(),
                chart.notes[a].motion_end.unwrap(),
            );
            let until = a1.min(b1);
            // 只差一瞬間的是頭尾相接（a 的終點接 b 的起點），一般接法就做得到，不算重疊。
            if a == b || a0 > b0 + EPS || until < b0 + JUDGE_FRAME {
                continue;
            }
            let steps = (((until - b0) / 0.005).ceil() as usize).clamp(16, 2048);
            let same = (0..=steps).all(|k| {
                let t = b0 + (until - b0) * k as f64 / steps as f64;
                star(a, t).distance(star(b, t)) <= CARRY_TOLERANCE
            });
            if same {
                out.push((b, a));
            }
        }
    }
    out
}

/// 一筆畫完配對 (s, l)：l 的判定佇列和 s 相同、比 s 晚出發而且在 s 結束前出發，手照常畫 l
/// 進入最後判定區的時刻落在 s 的 Critical Perfect 區間內（例如同一條線上一慢一快、同時結束的
/// 兩條 8-4）。判定進度不會倒退，畫 l 的手從頭依序經過每一區，所以 s 在 l 出發前放開的話，
/// 剩下的判定區都會被這一筆碰到。正解時刻與區間看原本的譜面，完成時刻看調整過的路線。
fn sweeping(chart: &Chart, tracking: &Chart, slides: &[usize]) -> Vec<(usize, usize)> {
    let queue = |i: usize| &chart.paths[path_index(chart, i).unwrap()].judge_areas;
    let mut out = vec![];
    for &s in slides {
        if queue(s).is_empty() {
            continue;
        }
        let n = &chart.notes[s];
        let (s0, s1) = (n.motion_start.unwrap(), n.motion_end.unwrap());
        let (_, (low, high)) = judge_window(chart, s);
        for &l in slides {
            let n = &tracking.notes[l];
            let (l0, l1) = (n.motion_start.unwrap(), n.motion_end.unwrap());
            if l == s || l0 <= s0 + EPS || l0 >= s1 - EPS || queue(l) != queue(s) {
                continue;
            }
            let progress = tracking.paths[path_index(tracking, l).unwrap()].judge_progress;
            let reach = l0 + (l1 - l0) * progress;
            if reach >= low - EPS && reach <= high + EPS {
                out.push((s, l));
            }
        }
    }
    out
}

/// 不必自己派手、跟著另一條一起畫完的 Slide：(跟著的, 帶頭的)。
/// - 起點、終點與時間都相同的 WiFi（譜面把同一條重複寫好幾次）：畫一條就等於都畫了。
/// - 同一刻從同一點出發、星星重疊的 Slide 有 FAN_MIN 條以上（5<7*<8*<1…）：畫最長的一條就依序
///   畫完其餘各條。逐條決定誰帶著誰的話，組合隨條數以階乘成長，同一刻就會算到上限。
fn following(chart: &Chart, overlaps: &[(usize, usize)], slides: &[usize]) -> Vec<(usize, usize)> {
    let span = |i: usize| {
        let n = &chart.notes[i];
        (n.motion_start.unwrap(), n.motion_end.unwrap())
    };
    let path = |i: usize| &chart.paths[path_index(chart, i).unwrap()];
    let mut out: Vec<(usize, usize)> = vec![];
    let mut heads: Vec<usize> = vec![];
    for &i in slides.iter().filter(|i| path(**i).branches.len() == 2) {
        let twin = heads.iter().copied().find(|&j| {
            path(j).start_button == path(i).start_button
                && path(j).end_button == path(i).end_button
                && same(span(j).0, span(i).0)
                && same(span(j).1, span(i).1)
        });
        match twin {
            Some(j) => out.push((i, j)),
            None => heads.push(i),
        }
    }
    // 每條的帶頭：同時出發、和它重疊的那些裡最長的一條（同樣長取先寫的）。
    let mut fans: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for &i in slides {
        let lead = overlaps
            .iter()
            .filter(|(b, a)| *b == i && same(span(*a).0, span(i).0))
            .map(|(_, a)| *a)
            .chain([i])
            .min_by(|a, b| span(*b).1.total_cmp(&span(*a).1).then(a.cmp(b)))
            .unwrap();
        if lead != i {
            fans.entry(lead).or_default().push(i);
        }
    }
    for (lead, members) in fans {
        if members.len() + 1 >= FAN_MIN && !out.iter().any(|(i, _)| *i == lead) {
            out.extend(members.into_iter().map(|i| (i, lead)));
        }
    }
    out
}

/// 順路畫完配對 (b, a, 完成時刻)：手準時追著 a 的星星畫，途中就依序碰過 b 的每一個判定區，而且在
/// b 的 Critical Perfect 區間內碰到最後一區（例如 6<4、8>4、2>4 先後出發、速度略有不同、一起收在
/// 4：真人只畫一筆）。Slide 在頭判前就開始收判定，手先經過 b 的起點也算。
fn absorbing(chart: &Chart, tracking: &Chart, slides: &[usize]) -> Vec<(usize, usize, f64)> {
    let mut out = vec![];
    for &b in slides {
        let queue = &chart.paths[path_index(chart, b).unwrap()].judge_areas;
        if queue.is_empty() {
            continue;
        }
        let n = &chart.notes[b];
        let start = n.motion_start.unwrap();
        let (_, (low, high)) = judge_window(chart, b);
        for &a in slides {
            let m = &tracking.notes[a];
            let (a0, a1) = (m.motion_start.unwrap(), m.motion_end.unwrap());
            if a == b || a0 > start + EPS || a1 < start + JUDGE_FRAME {
                continue;
            }
            let from = ((n.time_seconds - SLIDE_OPEN_SECONDS - a0) / (a1 - a0)).clamp(0.0, 1.0);
            let trace: Vec<Point> = slice(
                &tracking.paths[path_index(tracking, a).unwrap()].samples,
                from,
                1.0,
            )
            .iter()
            .map(|s| Point { x: s.x, y: s.y })
            .collect();
            let total = judge::polyline_length(&trace);
            let Some(done) = judge::simulate_route(&trace, &[queue.as_slice()], None) else {
                continue;
            };
            if total <= EPS {
                continue;
            }
            let at = a0 + (from + done[0] / total * (1.0 - from)) * (a1 - a0);
            if at >= low + WINDOW_MARGIN && at <= high - WINDOW_MARGIN {
                out.push((b, a, at));
            }
        }
    }
    out
}

pub(super) fn tracking_chart(chart: &Chart, c: &SolverConfig) -> Chart {
    let mut out = chart.clone();
    for n in &mut out.notes {
        if n.kind == "touchHold" && n.end_seconds <= n.time_seconds + EPS {
            n.kind = "touch".into();
        }
    }
    let slides: Vec<usize> = (0..chart.notes.len())
        .filter(|i| path_index(chart, *i).is_some())
        .collect();
    let path = |i: usize| &chart.paths[path_index(chart, i).unwrap()];
    let wifi = |i: usize| path(i).branches.len() == 2;

    // 接續寫法：沒有起點觸碰、從前一段的終點與結束時間接下去的本體。
    let mut child: BTreeMap<usize, usize> = BTreeMap::new();
    let mut has_parent = BTreeSet::new();
    for &j in &slides {
        let b = &chart.notes[j];
        if b.has_head || wifi(j) {
            continue;
        }
        let parent = slides.iter().copied().find(|&i| {
            let a = &chart.notes[i];
            i != j
                && !wifi(i)
                && !child.contains_key(&i)
                && a.source_span.start == b.source_span.start
                && a.source_span.end == b.source_span.end
                && same(a.motion_end.unwrap(), b.motion_start.unwrap())
                && path(i).end_button == path(j).start_button
        });
        if let Some(i) = parent {
            child.insert(i, j);
            has_parent.insert(j);
        }
    }

    let mut singles = vec![];
    for &first in &slides {
        if has_parent.contains(&first) || wifi(first) {
            continue;
        }
        let mut parts = vec![first];
        while let Some(&next) = child.get(parts.last().unwrap()) {
            parts.push(next);
        }
        if !c.slide_shortcut {
            if parts.len() == 1 {
                singles.push(first);
            }
            continue;
        }
        let queues: Vec<&[JudgeArea]> = parts
            .iter()
            .map(|i| path(*i).judge_areas.as_slice())
            .collect();
        if queues.iter().any(|q| q.is_empty()) {
            continue;
        }
        let joined = judge::join_queues(&queues);
        let start_button = path(first).start_button;
        let Some(route) = judge::route(path(first).at(0.0), &[&joined], None, start_button) else {
            continue;
        };
        let last = *parts.last().unwrap();
        let (finish, window) = judge_window(chart, last);
        let begin = chart.notes[first].motion_start.unwrap();
        let Some(samples) = timed(&route, begin, finish, &[window]) else {
            continue;
        };
        for (k, &note) in parts.iter().enumerate() {
            let n = &chart.notes[note];
            let t0 = n.motion_start.unwrap();
            let t1 = if k + 1 == parts.len() {
                finish
            } else {
                n.motion_end.unwrap()
            };
            let (f0, f1) = (
                (t0 - begin) / (finish - begin),
                (t1 - begin) / (finish - begin),
            );
            let p = path_index(chart, note).unwrap();
            out.paths[p].samples = slice(&samples, f0.clamp(0.0, 1.0), f1.clamp(0.0, 1.0));
            out.paths[p].judge_progress = 1.0;
            out.notes[note].motion_end = Some(t1);
            out.notes[note].end_seconds = t1;
        }
        if parts.len() == 1 {
            singles.push(first);
        }
    }

    let palm = (c.palm_radius > 0.0).then_some(c.palm_radius);

    // 同一時間出發、同一時間結束的 Slide：一隻手可張開同時覆蓋兩條。
    // 同組共用一個完成時刻（各自正解時刻的平均），且必須落在每一條的正解區間內。
    if let Some(palm) = palm {
        let mut groups: Vec<Vec<usize>> = vec![];
        for &i in &singles {
            let n = &chart.notes[i];
            let found = groups.iter_mut().find(|g| {
                let m = &chart.notes[g[0]];
                same(m.motion_start.unwrap(), n.motion_start.unwrap())
                    && same(m.motion_end.unwrap(), n.motion_end.unwrap())
            });
            match found {
                Some(group) => group.push(i),
                None => groups.push(vec![i]),
            }
        }
        for group in groups.into_iter().filter(|g| g.len() >= 2) {
            if !c.slide_shortcut {
                // 畫完：結束時間不變，掌心沿兩顆星星的中點走到終點。
                for (x, &i) in group.iter().enumerate() {
                    for &j in group.iter().skip(x + 1) {
                        let Some(samples) = palm_trace(path(i), path(j), palm) else {
                            continue;
                        };
                        let (pi, pj) =
                            (path_index(chart, i).unwrap(), path_index(chart, j).unwrap());
                        out.paths[pi].hand_routes.bundles.push((j, samples.clone()));
                        out.paths[pj].hand_routes.bundles.push((i, samples));
                    }
                }
                continue;
            }
            let windows: Vec<(f64, (f64, f64))> =
                group.iter().map(|i| judge_window(chart, *i)).collect();
            let finish = windows.iter().map(|(j, _)| j).sum::<f64>() / windows.len() as f64;
            if windows.iter().any(|(_, (low, high))| {
                finish < low + WINDOW_MARGIN || finish > high - WINDOW_MARGIN
            }) {
                continue;
            }
            for &i in &group {
                out.notes[i].motion_end = Some(finish);
                out.notes[i].end_seconds = finish;
            }
            let begin = chart.notes[group[0]].motion_start.unwrap();
            for (x, &i) in group.iter().enumerate() {
                for (y, &j) in group.iter().enumerate().skip(x + 1) {
                    let origin = path(i).at(0.0).lerp(path(j).at(0.0), 0.5);
                    let queues = [
                        path(i).judge_areas.as_slice(),
                        path(j).judge_areas.as_slice(),
                    ];
                    let Some(route) =
                        judge::route(origin, &queues, Some(palm), path(i).start_button)
                    else {
                        continue;
                    };
                    let Some(samples) = timed(&route, begin, finish, &[windows[x].1, windows[y].1])
                    else {
                        continue;
                    };
                    let (pi, pj) = (path_index(chart, i).unwrap(), path_index(chart, j).unwrap());
                    out.paths[pi].hand_routes.bundles.push((j, samples.clone()));
                    out.paths[pj].hand_routes.bundles.push((i, samples));
                }
            }
        }
    }

    // 用調整過的路線與結束時間比對；WiFi 有三條線，不參與。
    let plain: Vec<usize> = slides.iter().copied().filter(|i| !wifi(*i)).collect();
    let overlaps = overlapping(&out, &plain);
    let follows = following(&out, &overlaps, &slides);
    let led = |i: usize| follows.iter().any(|(b, _)| *b == i);
    for (b, a) in overlaps {
        let p = path_index(&out, b).unwrap();
        out.paths[p].hand_routes.carriers.push(a);
    }
    for (s, l) in sweeping(chart, &out, &plain) {
        let p = path_index(&out, s).unwrap();
        out.paths[p].hand_routes.sweepers.push(l);
    }
    // 一把一起畫的 Slide：帶頭的要照星星畫，跟著的才都碰得到，不和別條張開一起覆蓋、也不順路畫完。
    let grouped = |i: usize| led(i) || follows.iter().any(|(_, a)| *a == i);
    for (b, a, at) in absorbing(chart, &out, &plain) {
        if !grouped(b) {
            let p = path_index(&out, b).unwrap();
            out.paths[p].hand_routes.absorbers.push((a, at));
        }
    }
    for &i in &plain {
        let p = path_index(&out, i).unwrap();
        let whole = grouped(i);
        let bundles = &mut out.paths[p].hand_routes.bundles;
        bundles.retain(|(j, _)| !whole && !grouped(*j));
    }

    // 畫完的 WiFi：三顆星星都走到終點。中央＋一側由同一手掌沿兩顆星星的中點覆蓋、
    // 另一側由另一手；或單手張開沿中央星星畫完，手掌範圍在正解區間內碰完三條佇列。
    if !c.slide_shortcut {
        for &i in slides.iter().filter(|i| wifi(**i)) {
            let p = path(i);
            if p.judge_areas.is_empty() || p.branch_judge_areas.len() != 2 {
                continue;
            }
            let mut routes = crate::HandRoutes::default();
            let side = |s: usize| crate::SlidePath {
                samples: p.branches[s].clone(),
                ..p.clone()
            };
            for s in 0..2 {
                routes.wifi_pair[s] = palm_trace(p, &side(s), c.palm_radius);
                routes.wifi_single[s] = Some(p.branches[s].clone());
            }
            if let Some(palm) = palm {
                // 單手：掌心沿兩條側線星星的中點掃過整個扇形直到終點（不抄近、不提早停），
                // 手掌範圍內的感應區都算碰到；三條佇列都要在正解區間內完成。
                let (_, window) = judge_window(chart, i);
                let n = &chart.notes[i];
                let (start, end) = (n.motion_start.unwrap(), n.motion_end.unwrap());
                let Some(sweep) = palm_trace(&side(0), &side(1), f64::INFINITY) else {
                    continue;
                };
                let points: Vec<Point> = sweep.iter().map(|s| Point { x: s.x, y: s.y }).collect();
                let total = judge::polyline_length(&points);
                let queues = [
                    p.judge_areas.as_slice(),
                    p.branch_judge_areas[0].as_slice(),
                    p.branch_judge_areas[1].as_slice(),
                ];
                let in_window =
                    judge::simulate_route(&points, &queues, Some(palm)).is_some_and(|done| {
                        total > EPS
                            && done.iter().all(|d| {
                                let t = start + d / total * (end - start);
                                t >= window.0 - EPS && t <= window.1 + EPS
                            })
                    });
                if in_window {
                    routes.wifi_all = Some(sweep);
                } else {
                    // 慢的 WiFi：手掌比星星早很多就碰到最後一區。前段放慢，三條都落在區間內就做得到。
                    routes.wifi_all_slow = judge::simulate_route(&points, &queues, Some(palm))
                        .and_then(|done| {
                            let route = Route {
                                points: points.clone(),
                                completions: done.iter().map(|d| d / total.max(EPS)).collect(),
                            };
                            timed(&route, start, end, &[window; 3])
                        });
                }
            }
            let usable = (0..2).any(|s| routes.wifi_pair[s].is_some())
                || routes.wifi_all.is_some()
                || routes.wifi_all_slow.is_some();
            if usable {
                out.paths[path_index(chart, i).unwrap()].hand_routes = routes;
            }
        }
        follow(&mut out, &follows);
        return out;
    }

    // WiFi：三條判定佇列。中央＋一側由同一手覆蓋、另一側由另一手，或單手張開覆蓋三條。
    for &i in slides.iter().filter(|i| wifi(**i)) {
        let p = path(i);
        if p.judge_areas.is_empty() || p.branch_judge_areas.len() != 2 {
            continue;
        }
        let (finish, window) = judge_window(chart, i);
        let begin = chart.notes[i].motion_start.unwrap();
        let origin = p.at(0.0);
        let center = p.judge_areas.as_slice();
        let sides = [
            p.branch_judge_areas[0].as_slice(),
            p.branch_judge_areas[1].as_slice(),
        ];
        let reach = Some(c.palm_radius);
        let solve = |queues: &[&[JudgeArea]], palm: Option<f64>| {
            judge::route(origin, queues, palm, p.start_button)
                .and_then(|r| timed(&r, begin, finish, &vec![window; queues.len()]))
        };
        let mut routes = crate::HandRoutes::default();
        for (s, side) in sides.iter().enumerate() {
            routes.wifi_pair[s] = solve(&[center, side], reach);
            routes.wifi_single[s] = solve(&[side], None);
        }
        if palm.is_some() {
            routes.wifi_all = solve(&[center, sides[0], sides[1]], reach);
        }
        let usable = (0..2)
            .any(|s| routes.wifi_pair[s].is_some() && routes.wifi_single[1 - s].is_some())
            || routes.wifi_all.is_some();
        if !usable {
            continue;
        }
        let pi = path_index(chart, i).unwrap();
        out.paths[pi].hand_routes = routes;
        out.paths[pi].judge_progress = 1.0;
        out.notes[i].motion_end = Some(finish);
        out.notes[i].end_seconds = finish;
    }
    follow(&mut out, &follows);
    out
}

/// 記下誰跟著誰畫；WiFi 的手部路線算完才寫，不然會被整筆換掉。
fn follow(out: &mut Chart, follows: &[(usize, usize)]) {
    for &(b, a) in follows {
        let p = path_index(out, b).unwrap();
        out.paths[p].hand_routes.follows = Some(a);
        let p = path_index(out, a).unwrap();
        out.paths[p].hand_routes.followers.push(b);
    }
}
