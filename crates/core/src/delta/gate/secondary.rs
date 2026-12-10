//! 사전등록 §7.2 부가 지표 S4, S6, S8, S9 의 계산과 보고서 JSON.
//!
//! 이 지표들은 판정(§8.2)에 쓰이지 않는다. 입력은 평가 구간에서 이미 채점된 `Scored` 와 부트스트랩 반복
//! 결과뿐이며, 튜닝·선택·임계값 학습으로 되돌아가는 값은 만들지 않는다.
//! - S4: 같은 깨끗한 실행에서 α 만 바꿔 τ_b(α) 를 다시 구하고 `M_b` 를 계산한다(`Scored::tau` 가 α 마다 새로 찾는다).
//! - S6: 사건 단위 `r_e` 를 사건의 학습 구간 타일 등급·현지 시·주입 전 전력 대 `N_ref` 비율별로 평균한다.
//! - S8: `P = 60` 타일-프레임, `L = 4` 의 B0-clutter(`baselines::literal_clutter`).
//! - S9: `M_T* − max(M_B0static, M_B0clutter)`, 최댓값은 부트스트랩 반복마다 그 안에서 취한다.

use serde_json::{Value, json};

use super::baselines::clutter_p;
use super::bootstrap::{self, Rep};
use super::grid::Grid;
use super::protocol::MethodOut;
use super::quant::lower_quantile_sorted;
use super::schedule::{Event, Schedule};
use super::scoring::{Scored, point};

/// §7.2 S4 의 α 값.
pub const S4_ALPHAS: [f64; 2] = [1e-4, 1e-2];

/// §7.2 S6: 주입 전 타일 전력 대 `N_ref(j)` 비율(dB)의 구간 경계. 구간 수는 경계 수 + 1.
pub const RATIO_EDGES_DB: [f64; 3] = [-3.0, 0.0, 3.0];
const RATIO_LABELS: [&str; 4] = ["below -3 dB", "-3 to 0 dB", "0 to 3 dB", "3 dB and above"];
const TERTILE_LABELS: [&str; 3] = ["low", "middle", "high"];

/// 보고서에 올리는 기준선 하나: 이름, 설정 설명, 평가 구간 채점 결과, 주지표 τ(α).
pub struct Arm<'a> {
    pub name: &'a str,
    pub method: String,
    pub scored: &'a Scored,
    pub tau: f64,
}

// ---------------------------------------------------------------- S4

/// S4: 기준선마다 α = 1e-4, 1e-2 에서의 `M_b`. 같은 깨끗한 실행에서 τ_b(α) 를 α 마다 다시 구한다.
pub fn s4_json(arms: &[Arm]) -> Value {
    let rows: Vec<Value> = S4_ALPHAS
        .iter()
        .map(|&alpha| {
            let per: Vec<Value> = arms
                .iter()
                .map(|a| {
                    let p = point(a.scored, alpha);
                    json!({
                        "baseline": a.name,
                        "method": a.method,
                        "tau": p.tau,
                        "far_realised": p.far_realised,
                        "far_realised_flag": if p.far_realised < 0.5 * alpha { "below 0.5 alpha" } else { "" },
                        "M": p.m,
                    })
                })
                .collect();
            json!({"alpha": alpha, "baselines": per})
        })
        .collect();
    Value::Array(rows)
}

// ---------------------------------------------------------------- S9

fn max_or_nan(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.max(b)
    }
}

/// 반복마다 `M_T* − max(M_B0static, M_B0clutter)`. 최댓값은 그 반복 안에서 취한다.
pub fn s9_replicates(reps: &[Vec<Rep>], t: usize, b0: usize, cl: usize) -> Vec<f64> {
    reps.iter()
        .map(|r| r[t].m - max_or_nan(r[b0].m, r[cl].m))
        .collect()
}

/// S9: 점 추정(전체 평가 구간)과 95 % 백분위 구간. 판정에는 쓰이지 않는다.
pub fn s9_json(
    m_t: f64,
    m_b0: f64,
    m_cl: f64,
    reps: &[Vec<Rep>],
    idx: (usize, usize, usize),
) -> Value {
    let hat = m_t - max_or_nan(m_b0, m_cl);
    let iv = bootstrap::interval(&s9_replicates(reps, idx.0, idx.1, idx.2), 0.95);
    json!({
        "difference": hat,
        "ci95": [iv.lo, iv.hi],
        "n_used": iv.n_used,
        "M_T_star": m_t,
        "M_B0_static": m_b0,
        "M_B0_clutter": m_cl,
        "comparator_at_point_estimate": if m_b0.is_nan() || m_cl.is_nan() { Value::Null }
            else if m_cl >= m_b0 { json!("B0-clutter") } else { json!("B0-static") },
        "decision_power": "none",
    })
}

// ---------------------------------------------------------------- S8

/// S8: VectorWarp 문자 그대로의 상수를 쓴 B0-clutter. `sel` 은 선택된 B0-clutter 의 채점 결과다.
/// `reps` 의 열 `i_lit`, `i_sel` 은 각각 S8 설정과 선택된 B0-clutter 다(같은 재표본).
pub fn s8_json(
    lit: &MethodOut,
    sel: &MethodOut,
    reps: &[Vec<Rep>],
    i_lit: usize,
    i_sel: usize,
    dt_ms: i64,
) -> Value {
    use super::baselines::Method;
    let (base, tau_learn, p_frames, leak) = match lit.method {
        Method::Clutter {
            base,
            p_time_s,
            tau_learn,
            leak,
        } => (base, tau_learn, clutter_p(p_time_s, dt_ms), leak),
        _ => (super::baselines::Scale::Mad, f64::NAN, 0, 0),
    };
    let same_as_selected = match sel.method {
        Method::Clutter {
            p_time_s,
            tau_learn: t,
            leak: l,
            ..
        } => clutter_p(p_time_s, dt_ms) == p_frames && l == leak && t == tau_learn,
        _ => false,
    };
    let m_rep: Vec<f64> = reps.iter().map(|r| r[i_lit].m).collect();
    let d_rep: Vec<f64> = reps.iter().map(|r| r[i_lit].m - r[i_sel].m).collect();
    let iv_m = bootstrap::interval(&m_rep, 0.95);
    let iv_d = bootstrap::interval(&d_rep, 0.95);
    json!({
        "method": lit.method.describe(),
        "P_tile_frames": p_frames,
        "P_wall_clock_s": p_frames as f64 * dt_ms as f64 / 1000.0,
        "L": leak,
        "tau_learn": tau_learn,
        "base_scale": base.name(),
        "M": lit.point.m,
        "M_ci95": [iv_m.lo, iv_m.hi],
        "tau": lit.point.tau,
        "far_realised": lit.point.far_realised,
        "b0_clutter_masked_share": lit.masked_share,
        "selected_b0_clutter": sel.method.describe(),
        "selected_b0_clutter_M": sel.point.m,
        "M_minus_selected_b0_clutter": {
            "point": lit.point.m - sel.point.m,
            "ci95": [iv_d.lo, iv_d.hi],
            "n_used": iv_d.n_used,
        },
        "identical_to_selected_configuration": same_as_selected,
    })
}

// ---------------------------------------------------------------- S6

/// 하위 3 분위 경계 두 개(하위 1/3 분위수, 2/3 분위수). 유한 값이 없으면 None.
pub fn tertile_cuts(values: &[f64]) -> Option<(f64, f64)> {
    let mut v: Vec<f64> = values.iter().copied().filter(|x| x.is_finite()).collect();
    v.sort_unstable_by(f64::total_cmp);
    Some((
        lower_quantile_sorted(&v, 1.0 / 3.0)?,
        lower_quantile_sorted(&v, 2.0 / 3.0)?,
    ))
}

/// 값 `x` 의 3 분위 등급(0 하, 1 중, 2 상): 하위 경계 이하는 0, 상위 경계 이하는 1.
pub fn tertile_class(x: f64, cuts: (f64, f64)) -> usize {
    if x <= cuts.0 {
        0
    } else if x <= cuts.1 {
        1
    } else {
        2
    }
}

/// 비율(dB)의 구간 번호: 경계 이상인 경계 수.
pub fn ratio_bin(ratio_db: f64) -> usize {
    RATIO_EDGES_DB.iter().filter(|&&e| ratio_db >= e).count()
}

fn lower_median(mut v: Vec<f64>) -> Option<f64> {
    v.sort_unstable_by(f64::total_cmp);
    lower_quantile_sorted(&v, 0.5)
}

/// 사건 하나의 S6 등급.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventClass {
    /// `N_ref(j)` 3 분위(0 하, 1 중, 2 상).
    pub nref: usize,
    /// B0-static `σ_j` 3 분위.
    pub sigma: usize,
    /// 사건 시작 시각의 현지 시(0–23).
    pub hour: usize,
    /// 주입 전 타일 전력 대 `N_ref(j)` 비율 구간(`RATIO_EDGES_DB`).
    pub ratio: usize,
}

/// 학습 구간 타일 값의 3 분위 경계.
#[derive(Debug, Clone, Copy)]
pub struct ClassCuts {
    pub nref: (f64, f64),
    pub sigma: (f64, f64),
}

/// 사건의 등급. 사건의 타일 값은 유효 핵심 타일이 속한 주파수 타일 값들의 하위 중앙값이다(`N_ref,e` 와 같은 규칙).
/// 비율은 유효 핵심 타일마다 `y[k, j] / N_ref(j)`(주입 전 g.y)를 구해 그 하위 중앙값을 dB 로 바꾼다.
pub fn classify_event(
    g: &Grid,
    ev: &Event,
    nref: &[f64],
    sigma: &[f64],
    cuts: &ClassCuts,
) -> EventClass {
    let jn = g.j_count;
    let mut js: Vec<usize> = ev.core_valid.iter().map(|&i| i % jn).collect();
    js.sort_unstable();
    js.dedup();
    let nref_v = lower_median(js.iter().map(|&j| nref[j]).collect()).unwrap_or(f64::NAN);
    let sig_v = lower_median(js.iter().map(|&j| sigma[j]).collect()).unwrap_or(f64::NAN);
    let ratio_v = lower_median(
        ev.core_valid
            .iter()
            .map(|&i| g.y[i] / nref[i % jn])
            .collect(),
    )
    .unwrap_or(f64::NAN);
    EventClass {
        nref: tertile_class(nref_v, cuts.nref),
        sigma: tertile_class(sig_v, cuts.sigma),
        hour: g.tz.local_fields(ev.t0_ms).hour as usize,
        ratio: ratio_bin(10.0 * ratio_v.log10()),
    }
}

/// `Scored::events` 와 같은 순서(시드 → SNR → 일정의 사건)로 사건 등급을 늘어놓는다. 순서가 어긋나면 오류.
pub fn label_scored_events(
    g: &Grid,
    schedules: &[Schedule],
    n_snr: usize,
    nref: &[f64],
    sigma: &[f64],
    scored: &Scored,
) -> Result<(Vec<EventClass>, ClassCuts), String> {
    let cuts = ClassCuts {
        nref: tertile_cuts(nref).ok_or("S6: no N_ref values")?,
        sigma: tertile_cuts(sigma).ok_or("S6: no sigma values")?,
    };
    let mut labels = Vec::with_capacity(scored.events.len());
    for sched in schedules {
        let per_event: Vec<EventClass> = sched
            .events
            .iter()
            .map(|e| classify_event(g, e, nref, sigma, &cuts))
            .collect();
        for si in 0..n_snr {
            for (e, c) in sched.events.iter().zip(&per_event) {
                let i = labels.len();
                let ok = scored
                    .events
                    .get(i)
                    .is_some_and(|se| se.snr == si && se.core.len() == e.core_valid.len());
                if !ok {
                    return Err(format!(
                        "S6: scored event {i} does not match the schedule order"
                    ));
                }
                labels.push(*c);
            }
        }
    }
    if labels.len() != scored.events.len() {
        return Err("S6: scored events and schedules differ in count".into());
    }
    Ok((labels, cuts))
}

/// 등급별 사건 수(SNR 하나 기준)와 `R(s)`(시드 합침, 사건 평균). 사건이 없는 칸은 NaN.
/// 반환: `(n_events[class], recall[class][snr])`.
pub fn class_recall(
    scored: &Scored,
    tau: f64,
    labels: &[usize],
    n_classes: usize,
) -> (Vec<usize>, Vec<Vec<f64>>) {
    let mut num = vec![vec![0.0f64; scored.n_snr]; n_classes];
    let mut den = vec![vec![0usize; scored.n_snr]; n_classes];
    for (i, e) in scored.events.iter().enumerate() {
        let c = labels[i];
        num[c][e.snr] += scored.event_recall(i, tau);
        den[c][e.snr] += 1;
    }
    let n_events = (0..n_classes)
        .map(|c| den[c].first().copied().unwrap_or(0))
        .collect();
    let recall = (0..n_classes)
        .map(|c| {
            (0..scored.n_snr)
                .map(|s| {
                    if den[c][s] > 0 {
                        num[c][s] / den[c][s] as f64
                    } else {
                        f64::NAN
                    }
                })
                .collect()
        })
        .collect();
    (n_events, recall)
}

/// 한 차원(3 분위 둘, 시, 비율)의 정의: 키, 등급 이름, 사건 등급 추출, 주파수 타일 수 표(3 분위만).
struct Dim {
    key: &'static str,
    labels: Vec<String>,
    pick: fn(&EventClass) -> usize,
    tiles: Option<Vec<usize>>,
}

/// S6: 탐색적 분해. 주지표 τ_b(α) 를 그대로 쓰고 신뢰구간은 내지 않는다.
#[allow(clippy::too_many_arguments)]
pub fn s6_json(
    arms: &[Arm],
    labels: &[EventClass],
    cuts: &ClassCuts,
    nref: &[f64],
    sigma: &[f64],
    sigma_scale: &str,
    snr_db: &[f64],
    alpha: f64,
) -> Value {
    let tile_counts = |v: &[f64], c: (f64, f64)| -> Vec<usize> {
        let mut n = vec![0usize; 3];
        for &x in v {
            n[tertile_class(x, c)] += 1;
        }
        n
    };
    let dims = [
        Dim {
            key: "N_ref_tertile",
            labels: TERTILE_LABELS.iter().map(|s| s.to_string()).collect(),
            pick: |c| c.nref,
            tiles: Some(tile_counts(nref, cuts.nref)),
        },
        Dim {
            key: "B0_static_sigma_tertile",
            labels: TERTILE_LABELS.iter().map(|s| s.to_string()).collect(),
            pick: |c| c.sigma,
            tiles: Some(tile_counts(sigma, cuts.sigma)),
        },
        Dim {
            key: "local_hour_of_event_start",
            labels: (0..24).map(|h| format!("{h:02}")).collect(),
            pick: |c| c.hour,
            tiles: None,
        },
        Dim {
            key: "pre_injection_power_over_N_ref",
            labels: RATIO_LABELS.iter().map(|s| s.to_string()).collect(),
            pick: |c| c.ratio,
            tiles: None,
        },
    ];
    let mut out_dims = Vec::new();
    for d in &dims {
        let lab: Vec<usize> = labels.iter().map(d.pick).collect();
        // 기준선마다 같은 사건 등급이므로 사건 수는 첫 기준선에서 읽는다
        let per_arm: Vec<(Vec<usize>, Vec<Vec<f64>>)> = arms
            .iter()
            .map(|a| class_recall(a.scored, a.tau, &lab, d.labels.len()))
            .collect();
        let classes: Vec<Value> = (0..d.labels.len())
            .map(|c| {
                let n_events = per_arm.first().map_or(0, |p| p.0[c]);
                let bases: Vec<Value> = arms
                    .iter()
                    .zip(&per_arm)
                    .map(|(a, (_, rec))| {
                        let r = &rec[c];
                        let m_class = if !r.is_empty() && r.iter().all(|x| x.is_finite()) {
                            r.iter().sum::<f64>() / r.len() as f64
                        } else {
                            f64::NAN
                        };
                        json!({"baseline": a.name, "R_by_snr": r, "M_class": m_class})
                    })
                    .collect();
                let mut cls = json!({
                    "class": d.labels[c],
                    "n_events_per_snr": n_events,
                    "defined": n_events > 0,
                    "baselines": bases,
                });
                if let Some(t) = &d.tiles {
                    cls["frequency_tiles"] = json!(t[c]);
                }
                cls
            })
            .collect();
        out_dims.push(json!({"dimension": d.key, "classes": classes}));
    }
    json!({
        "alpha": alpha,
        "threshold": "each baseline's primary-metric tau at alpha (clean run); no confidence intervals (exploratory)",
        "snr_db": snr_db,
        "tile_class_cuts": {
            "N_ref_linear": [cuts.nref.0, cuts.nref.1],
            "B0_static_sigma_db": [cuts.sigma.0, cuts.sigma.1],
            "B0_static_sigma_scale": sigma_scale,
        },
        "ratio_bin_edges_db": RATIO_EDGES_DB,
        "events_per_snr_total": labels.len() / snr_db.len().max(1),
        "empty_class_means_undefined": "a class without events reports R as null and defined = false",
        "dimensions": out_dims,
    })
}

/// S6 전체(사건 등급 부여와 분해). 탐색적 지표이므로 실패해도 평가를 멈추지 않고 미정의로 보고한다.
/// 평가는 한 번만 돌리는 실행이라, 판정에 쓰지 않는 지표가 주 결과의 출력을 막아서는 안 된다.
#[allow(clippy::too_many_arguments)]
pub fn s6_or_undefined(
    g: &Grid,
    schedules: &[Schedule],
    arms: &[Arm],
    nref: &[f64],
    sigma: &[f64],
    sigma_scale: &str,
    snr_db: &[f64],
    alpha: f64,
) -> Value {
    let run = || -> Result<Value, String> {
        let first = arms.first().ok_or("S6: no baselines")?;
        let (labels, cuts) =
            label_scored_events(g, schedules, snr_db.len(), nref, sigma, first.scored)?;
        if let Some(a) = arms.iter().find(|a| a.scored.events.len() != labels.len()) {
            return Err(format!(
                "S6: baseline {} has a different event list",
                a.name
            ));
        }
        Ok(s6_json(
            arms,
            &labels,
            &cuts,
            nref,
            sigma,
            sigma_scale,
            snr_db,
            alpha,
        ))
    };
    run().unwrap_or_else(|e| json!({"defined": false, "error": e}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::delta::gate::scoring::DayClean;

    fn one_day(values: Vec<f64>) -> DayClean {
        let mut hours = vec![Vec::new(); 24];
        hours[0] = values.clone();
        let mut all = values;
        all.sort_unstable_by(f64::total_cmp);
        DayClean {
            weekend: false,
            all,
            hours,
        }
    }

    /// 깨끗한 값 0..999 한 날과 사건 하나(SNR 한 개): 핵심 타일 5 개.
    fn thousand_with_one_event() -> Scored {
        Scored::new(
            vec![(0, one_day((0..1000).map(f64::from).collect()))],
            vec![(0, 0, vec![900.0, 991.0, 995.0, 999.0, 1001.0])],
            1,
        )
        .unwrap()
    }

    #[test]
    fn s4_hand_computed_values_and_monotone_in_alpha() {
        let s = thousand_with_one_event();
        // α=1e-2: 허용 10 → τ=990, 핵심 4/5 = 0.8
        let p2 = point(&s, 1e-2);
        assert_eq!(p2.tau, 990.0);
        assert!((p2.m - 0.8).abs() < 1e-12);
        // α=1e-3: 허용 1 → τ=999, 핵심 {999, 1001} = 2/5
        let p3 = point(&s, 1e-3);
        assert_eq!(p3.tau, 999.0);
        assert!((p3.m - 0.4).abs() < 1e-12);
        // α=1e-4: 허용 0.1 → 관측 값 위(+∞), 재현율 0
        let p4 = point(&s, 1e-4);
        assert_eq!(p4.tau, f64::INFINITY);
        assert_eq!(p4.m, 0.0);
        // 보고서 JSON 이 같은 값을 α 순서대로 낸다
        let arm = Arm {
            name: "x",
            method: "x".into(),
            scored: &s,
            tau: p3.tau,
        };
        let v = s4_json(&[arm]);
        assert_eq!(v[0]["alpha"], 1e-4);
        assert_eq!(v[1]["alpha"], 1e-2);
        assert_eq!(v[0]["baselines"][0]["M"], 0.0);
        assert_eq!(v[1]["baselines"][0]["M"], 0.8);
        // α 가 커지면 M 이 줄지 않는다(여러 α 와 여러 사건)
        let many = Scored::new(
            vec![(0, one_day((0..1000).map(f64::from).collect()))],
            vec![
                (0, 0, vec![10.0, 500.0, 990.5]),
                (0, 0, vec![998.0, 999.5]),
                (0, 0, vec![0.0]),
            ],
            1,
        )
        .unwrap();
        let mut last = -1.0;
        for a in [1e-4, 1e-3, 3e-3, 1e-2, 1e-1, 5e-1] {
            let m = point(&many, a).m;
            assert!(m + 1e-12 >= last, "M fell at alpha {a}: {m} < {last}");
            last = m;
        }
    }

    fn rep(m: f64) -> Rep {
        Rep {
            m,
            recall_s: [0.0; 7],
            hour_var: 0.0,
            far_realised: 0.0,
        }
    }

    #[test]
    fn s9_takes_the_maximum_inside_each_replicate() {
        // 열: 0 = T*, 1 = B0-static, 2 = B0-clutter
        let reps = vec![
            vec![rep(0.60), rep(0.30), rep(0.50)], // max 0.50 → 0.10
            vec![rep(0.60), rep(0.55), rep(0.20)], // max 0.55 → 0.05
            vec![rep(0.40), rep(0.45), rep(0.45)], // max 0.45 → -0.05
            vec![rep(0.70), rep(0.10), rep(0.20)], // max 0.20 → 0.50
        ];
        let d = s9_replicates(&reps, 0, 1, 2);
        let want = [0.10, 0.05, -0.05, 0.50];
        for (a, b) in d.iter().zip(want) {
            assert!((a - b).abs() < 1e-12, "{d:?}");
        }
        // 반복마다 최댓값이 다른 쪽에서 나온다: 최댓값을 구간 뒤에 잡으면(각 열의 평균끼리 max) 값이 달라진다
        let mean = |c: usize| reps.iter().map(|r| r[c].m).sum::<f64>() / 4.0;
        let wrong = mean(0) - mean(1).max(mean(2));
        let right = d.iter().sum::<f64>() / 4.0;
        assert!(
            (wrong - right).abs() > 1e-3,
            "test data cannot tell the orders apart"
        );
        // 점 추정과 구간(NaN 은 구간에서 빠진다)
        let v = s9_json(0.5, 0.2, 0.3, &reps, (0, 1, 2));
        assert!((v["difference"].as_f64().unwrap() - 0.2).abs() < 1e-12);
        assert_eq!(v["comparator_at_point_estimate"], "B0-clutter");
        assert_eq!(v["decision_power"], "none");
        let lo = v["ci95"][0].as_f64().unwrap();
        let hi = v["ci95"][1].as_f64().unwrap();
        assert!(lo >= -0.05 - 1e-12 && hi <= 0.50 + 1e-12 && lo < hi);
        // 한쪽 M 이 NaN 이면 그 반복은 NaN 이다
        let nan_reps = vec![vec![rep(0.5), rep(f64::NAN), rep(0.2)]];
        assert!(s9_replicates(&nan_reps, 0, 1, 2)[0].is_nan());
    }

    #[test]
    fn tertiles_are_one_channel_each_when_j_is_three() {
        let v = [5.0, 1.0, 3.0];
        let c = tertile_cuts(&v).unwrap();
        assert_eq!(c, (1.0, 3.0));
        assert_eq!(
            v.iter().map(|&x| tertile_class(x, c)).collect::<Vec<_>>(),
            vec![2, 0, 1]
        );
        // 값이 모두 같으면 전부 하 등급이고 나머지 등급은 비는 것이 정의다
        let same = tertile_cuts(&[2.0, 2.0, 2.0]).unwrap();
        assert!([2.0, 2.0, 2.0].iter().all(|&x| tertile_class(x, same) == 0));
        // J = 32: 11 / 11 / 10 개
        let v32: Vec<f64> = (0..32).map(f64::from).collect();
        let c32 = tertile_cuts(&v32).unwrap();
        let mut n = [0usize; 3];
        for &x in &v32 {
            n[tertile_class(x, c32)] += 1;
        }
        assert_eq!(n, [11, 11, 10]);
    }

    #[test]
    fn ratio_bins_follow_the_db_edges() {
        assert_eq!(ratio_bin(-10.0), 0);
        assert_eq!(ratio_bin(-3.0), 1);
        assert_eq!(ratio_bin(-0.1), 1);
        assert_eq!(ratio_bin(0.0), 2);
        assert_eq!(ratio_bin(2.9), 2);
        assert_eq!(ratio_bin(3.0), 3);
        assert_eq!(ratio_bin(f64::NEG_INFINITY), 0);
    }

    /// 채널형 시험 격자: `days` 일(2020-10-30 시작, 서머타임 변화 없음), 10 s 간격, 3 채널.
    /// 채널 j 의 값은 `level(day, j)` dB 에 표준편차 `std[j]` 의 잡음을 더한 것이다.
    fn channel_grid(days: usize, std: [f64; 3], level: impl Fn(usize, usize) -> f64) -> Grid {
        use crate::delta::rng::Rng;
        use crate::delta::series::{MS_PER_DAY, PsdSeries, days_from_civil};
        let t0 = days_from_civil(2020, 10, 30) * MS_PER_DAY + 6 * 3_600_000;
        let per_day = 8_640usize;
        let n = days * per_day;
        let mut rng = Rng::new(11);
        let mut db = Vec::with_capacity(n * 3);
        for r in 0..n {
            for (j, &sd) in std.iter().enumerate() {
                let noise = if sd > 0.0 { sd * rng.normal() } else { 0.0 };
                db.push((level(r / per_day, j) + noise) as f32);
            }
        }
        let s = PsdSeries {
            n_bins: 3,
            freq_start_hz: 2412e6,
            freq_step_hz: 25e6,
            tz_offset_minutes: -360,
            quantity: None,
            source: serde_json::json!({"kind": "channelized", "tz": "America/Denver"}),
            timestamps_ms: (0..n as i64).map(|k| t0 + k * 10_000).collect(),
            db,
        };
        Grid::build(&s).unwrap()
    }

    #[test]
    fn channelized_tertiles_are_one_channel_each_and_hour_is_the_local_start_hour() {
        use crate::delta::gate::baselines::Fit;
        // 수준은 채널 번호가 클수록 높고(0, 3, 6 dB), 잡음은 채널 번호가 클수록 작다(2, 1, 0.5 dB).
        let g = channel_grid(2, [2.0, 1.0, 0.5], |_, j| 3.0 * j as f64);
        assert!(g.channelized && g.j_count == 3);
        let nref = g.n_ref(g.day_frames(0)).unwrap();
        let fit = Fit::new(&g, 0..1).unwrap();
        let sigma = &fit.sig_b0[0];
        assert!(nref[0] < nref[1] && nref[1] < nref[2]);
        assert!(sigma[0] > sigma[1] && sigma[1] > sigma[2], "{sigma:?}");
        let cuts = ClassCuts {
            nref: tertile_cuts(&nref).unwrap(),
            sigma: tertile_cuts(sigma).unwrap(),
        };
        let sch = Schedule::build(&g, 1..2, 5, &nref).unwrap();
        assert!(sch.events.len() > 10);
        let mut seen = [false; 3];
        for e in &sch.events {
            let j = e.core_valid[0] % 3;
            let c = classify_event(&g, e, &nref, sigma, &cuts);
            assert_eq!(c.nref, j, "N_ref tertile is the channel");
            assert_eq!(c.sigma, 2 - j, "sigma tertile is the channel's rank");
            // 하루 전체가 서머타임 변화 없는 날이라 현지 시 = 자정부터 경과한 시간
            let h = ((e.t0_ms - g.day_start_ms(1)) / 3_600_000) as usize;
            assert_eq!(c.hour, h);
            seen[j] = true;
        }
        assert!(seen.iter().all(|&b| b), "every channel should hold events");
    }

    #[test]
    fn s6_failure_is_reported_as_undefined_and_does_not_stop_the_evaluation() {
        use crate::delta::gate::baselines::Fit;
        let g = channel_grid(2, [1.0; 3], |_, j| 3.0 * j as f64);
        let nref = g.n_ref(g.day_frames(0)).unwrap();
        let sigma = Fit::new(&g, 0..1).unwrap().sig_b0[0].clone();
        let sch = Schedule::build(&g, 1..2, 5, &nref).unwrap();
        assert!(!sch.events.is_empty());
        // 채점 결과에 사건이 없어 일정과 맞지 않는다: 오류로 끝나지 않고 미정의 보고가 나온다
        let empty = Scored::new(Vec::new(), Vec::new(), 1).unwrap();
        let arms = [Arm {
            name: "B0-static",
            method: "fixture".into(),
            scored: &empty,
            tau: 0.0,
        }];
        let v = s6_or_undefined(&g, &[sch], &arms, &nref, &sigma, "mad", &[0.0], 1e-3);
        assert_eq!(v["defined"], false);
        let err = v["error"].as_str().unwrap();
        assert!(err.contains("does not match the schedule order"), "{err}");
    }

    #[test]
    fn ratio_class_uses_the_pre_injection_power_against_n_ref() {
        use crate::delta::gate::baselines::Fit;
        // 학습 날(0)은 채널마다 상수, 채점 날(1)은 모든 채널이 5 dB 높다 → 비율 +5 dB(구간 3).
        // 같은 데이터에서 날 0 안의 일정은 비율 0 dB(구간 2).
        let g = channel_grid(2, [0.0; 3], |d, j| {
            3.0 * j as f64 + if d == 1 { 5.0 } else { 0.0 }
        });
        let nref = g.n_ref(g.day_frames(0)).unwrap();
        let sigma = Fit::new(&g, 0..1).unwrap().sig_b0[0].clone();
        let cuts = ClassCuts {
            nref: tertile_cuts(&nref).unwrap(),
            sigma: tertile_cuts(&sigma).unwrap(),
        };
        let high = Schedule::build(&g, 1..2, 5, &nref).unwrap();
        assert!(!high.events.is_empty());
        for e in &high.events {
            assert_eq!(classify_event(&g, e, &nref, &sigma, &cuts).ratio, 3);
        }
        let flat = Schedule::build(&g, 0..1, 5, &nref).unwrap();
        assert!(!flat.events.is_empty());
        for e in &flat.events {
            assert_eq!(classify_event(&g, e, &nref, &sigma, &cuts).ratio, 2);
        }
    }

    #[test]
    fn class_recall_hand_computed_with_an_empty_class() {
        // 깨끗한 값 0..99, α = 0.1 → τ = 90. 사건 네 개(SNR 0 두 개, SNR 1 두 개).
        let clean = one_day((0..100).map(f64::from).collect());
        let half = vec![85.0, 86.0, 87.0, 88.0, 89.0, 90.0, 91.0, 92.0, 93.0, 94.0]; // r = 0.5
        let full = vec![100.0; 4]; // r = 1
        let none = vec![10.0; 2]; // r = 0
        let s = Scored::new(
            vec![(0, clean)],
            vec![
                (0, 0, half.clone()), // 등급 0
                (0, 0, full.clone()), // 등급 1
                (0, 1, half),         // 등급 0
                (0, 1, none),         // 등급 1
            ],
            2,
        )
        .unwrap();
        let tau = s.point(&[1], 0.1).tau;
        assert_eq!(tau, 90.0);
        // 등급 2 는 사건이 없다
        let (n, r) = class_recall(&s, tau, &[0, 1, 0, 1], 3);
        assert_eq!(n, vec![1, 1, 0]);
        assert!((r[0][0] - 0.5).abs() < 1e-12 && (r[0][1] - 0.5).abs() < 1e-12);
        assert!((r[1][0] - 1.0).abs() < 1e-12 && r[1][1].abs() < 1e-12);
        assert!(r[2].iter().all(|x| x.is_nan()));
    }
}
