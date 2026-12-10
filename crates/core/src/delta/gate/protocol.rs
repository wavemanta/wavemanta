//! 사전등록 0.4 전체 흐름: §3 분할 → §6.3 SNR 격자 점검 → §5.5 내부 폴드 튜닝과 선택 →
//! §6 평가 주입·채점 → §7.1 M → §8.1 부트스트랩 → §8.2 판정. 보고서는 JSON 으로 낸다.
//!
//! 이 구현은 합성 데이터 검증용이다: 동결(§0)·매니페스트·시드 파일 해시·블라인드(P5)는 다루지 않는다.
//! 구현하지 않은 항목(§8.3 복제 실행 등)은 보고서의 `not_implemented` 에 적는다.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use serde_json::{Value, json};

use super::baselines::{
    FallbackCounts, Fit, Method, RecentStats, SIGMA_MIN_DB, Scale, literal_clutter, run_z_stats,
};
use super::bootstrap::{self, Rep};
use super::grid::Grid;
use super::schedule::{DropCounts, Schedule, inject};
use super::scoring::{Point, Scored, day_clean, event_core, point};
use super::secondary;
use super::window::{self, Allocation, InnerFold};
use crate::delta::series::PsdSeries;

/// 보고서와 기록에 찍는 사전등록 문서 버전. 일정 난수 흐름 이름(`schedule::STREAM_NAME`)과는 별개다.
pub const PROTOCOL_VERSION: &str = "0.4";
/// §7.1: 고정 타일 오경보율.
pub const ALPHA: f64 = 1e-3;
/// §8.2: 최소 효과 크기(재현율 5 %p).
pub const DELTA_MIN: f64 = 0.05;
/// §8.1: 부트스트랩 반복 수.
pub const BOOT_REPS: usize = 10_000;
pub const BOOT_SEED: u64 = 20_261_205;
/// §6.2: 내부 검증 시드(모든 폴드 공통).
pub const INNER_SEEDS: [u64; 5] = [101, 102, 103, 104, 105];
/// §6.2: 평가 시드.
pub const EVAL_SEEDS: [u64; 5] = [
    202_612_051,
    202_612_052,
    202_612_053,
    202_612_054,
    202_612_055,
];
/// §6.3: 기본 SNR 격자(dB).
pub const SNR_BASE_DB: [f64; 7] = [-10.0, -5.0, 0.0, 5.0, 10.0, 15.0, 20.0];
/// §6.3: 격자 이동 간격과 방향별 최대 횟수.
pub const SNR_SHIFT_DB: f64 = 5.0;
pub const SNR_MAX_SHIFTS: u32 = 3;

pub const NOT_IMPLEMENTED: [&str; 7] = [
    "Section 8.3 replication after INCONCLUSIVE",
    "Section 0 freeze procedure, sha256 records, harness blinding (P5)",
    "Section 4 time groups with n_t > 1 (frame period below 1 s)",
    "Section 2.1 real dataset eligibility checks (metadata, receiver configuration changes)",
    "Section 2.3 band and site selection (single synthetic site)",
    "Time zones other than America/Denver and fixed offsets; US daylight-saving rules are used for 2007 onwards only",
    "Section 0.2 freeze step inside the gate: evaluation values are not withheld by the gate; only the adapter's value cutoff applies",
];

#[derive(Debug, Clone)]
pub struct GateOptions {
    pub alpha: f64,
    pub reps: usize,
    pub threads: usize,
    /// §5.0 양자화 간격 q (dB). σ_min = max(q, 0.1 dB). 저장값이 양자화되지 않았으면 0.
    pub quant_step_db: f64,
    /// §2.2 공휴일의 현지 날짜 번호(1970-01-01 = 0), 정렬·유일. 주말과 같은 날 유형으로 쓴다.
    pub holidays: Vec<i64>,
}

impl Default for GateOptions {
    fn default() -> Self {
        Self {
            alpha: ALPHA,
            reps: BOOT_REPS,
            threads: std::thread::available_parallelism().map_or(1, |n| n.get()),
            quant_step_db: 0.0,
            holidays: Vec::new(),
        }
    }
}

/// 병렬 map(순서 보존). 작업 항목마다 원자 카운터로 나눠 가진다.
fn par_map<T: Sync, R: Send>(items: &[T], threads: usize, f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let f = &f;
    let next = &next;
    let mut out: Vec<(usize, R)> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..threads.max(1))
            .map(|_| {
                s.spawn(move || {
                    let mut local = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= items.len() {
                            break;
                        }
                        local.push((i, f(&items[i])));
                    }
                    local
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().expect("worker panicked"))
            .collect()
    });
    out.sort_unstable_by_key(|p| p.0);
    out.into_iter().map(|p| p.1).collect()
}

/// 한 설정(맞춤 날짜, 채점 날짜, 시드, SNR)의 준비물.
pub struct Prepared {
    pub fit: Fit,
    pub nref: Vec<f64>,
    pub valid_days: Vec<usize>,
    pub schedules: Vec<Schedule>,
    pub run_end: usize,
    pub snr: Vec<f64>,
}

impl Prepared {
    pub fn drops(&self) -> DropCounts {
        let mut t = DropCounts::default();
        for s in &self.schedules {
            t.no_room += s.drops.no_room;
            t.overlap += s.drops.overlap;
            t.past_end += s.drops.past_end;
            t.invalid_day += s.drops.invalid_day;
            t.invalid_core += s.drops.invalid_core;
            t.kept += s.drops.kept;
        }
        t
    }
}

pub fn prepare(
    g: &Grid,
    fit_days: std::ops::Range<usize>,
    scored: std::ops::Range<usize>,
    seeds: &[u64],
    snr: &[f64],
) -> Result<Prepared, String> {
    let fit = Fit::new(g, fit_days.clone())?;
    let nref = g.n_ref(g.day_frame0[fit_days.start]..g.day_frame0[fit_days.end])?;
    let valid_days: Vec<usize> = scored.clone().filter(|&d| g.day_ok[d]).collect();
    let schedules = seeds
        .iter()
        .map(|&s| Schedule::build(g, scored.clone(), s, &nref))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Prepared {
        fit,
        nref,
        valid_days,
        schedules,
        run_end: g.day_frame0[scored.end],
        snr: snr.to_vec(),
    })
}

/// 한 기준선 설정의 채점 결과.
pub struct MethodOut {
    pub method: Method,
    pub scored: Scored,
    pub point: Point,
    /// 클린 실행의 T2·T3 진단(그 밖은 0).
    pub recent: RecentStats,
    /// 클린 실행에서 B0-clutter 가 마스크한 유효 타일 비율(B0-clutter 만 의미가 있다).
    pub masked_share: f64,
}

/// 설정 하나를 클린 실행과 모든 (시드, SNR) 주입 실행으로 채점한다.
pub fn score_method(g: &Grid, prep: &Prepared, m: &Method, alpha: f64) -> MethodOut {
    let (clean, recent) = run_z_stats(g, &g.x, &prep.fit, m, prep.run_end);
    let days: Vec<(usize, _)> = prep
        .valid_days
        .iter()
        .map(|&d| (d, day_clean(g, &clean, d)))
        .collect();
    let mut total = 0usize;
    let mut masked = 0usize;
    for &d in &prep.valid_days {
        for k in g.day_frames(d) {
            for j in 0..g.j_count {
                let i = g.idx(k, j);
                if g.valid[i] {
                    total += 1;
                    if clean[i] == f64::NEG_INFINITY {
                        masked += 1;
                    }
                }
            }
        }
    }
    let masked_share = if total > 0 {
        masked as f64 / total as f64
    } else {
        0.0
    };
    let mut events = Vec::new();
    for sched in &prep.schedules {
        for (si, &snr) in prep.snr.iter().enumerate() {
            let x_inj = inject(g, &sched.events, snr);
            let (z, _) = run_z_stats(g, &x_inj, &prep.fit, m, prep.run_end);
            for ev in &sched.events {
                events.push((ev.day, si, event_core(ev, &z)));
            }
        }
    }
    let scored =
        Scored::new(days, events, prep.snr.len()).expect("scored days consistent by construction");
    let point = point(&scored, alpha);
    MethodOut {
        method: *m,
        scored,
        point,
        recent,
        masked_share,
    }
}

/// §5.5 격자(순서가 곧 동점 규칙이다).
pub fn grid_b0() -> Vec<Method> {
    [Scale::Mad, Scale::Q90, Scale::Q95]
        .iter()
        .map(|&scale| Method::B0 { scale })
        .collect()
}

pub fn grid_t1() -> Vec<Method> {
    [Scale::Mad, Scale::Q90, Scale::Q95, Scale::Floor]
        .iter()
        .map(|&scale| Method::T1 { scale })
        .collect()
}

const T_HALF_LIFE_H: [f64; 5] = [0.25, 1.0, 4.0, 12.0, 48.0];
const T_EXCL: [f64; 3] = [3.0, 5.0, f64::INFINITY];
const T_SCALES: [Scale; 4] = [Scale::Mad, Scale::Q90, Scale::Q95, Scale::Floor];

/// T2 격자: `H` 가 가장 느리게, 그다음 `τ_excl`, 퍼짐이 가장 빠르게 바뀐다.
pub fn grid_t2() -> Vec<Method> {
    let mut v = Vec::new();
    for &h in &T_HALF_LIFE_H {
        for &e in &T_EXCL {
            for &scale in &T_SCALES {
                v.push(Method::T2 {
                    half_life_h: h,
                    excl: e,
                    scale,
                });
            }
        }
    }
    v
}

pub fn grid_t3() -> Vec<Method> {
    let mut v = Vec::new();
    for &h in &T_HALF_LIFE_H {
        for &e in &T_EXCL {
            for &scale in &T_SCALES {
                v.push(Method::T3 {
                    half_life_h: h,
                    excl: e,
                    scale,
                });
            }
        }
    }
    v
}

/// B0-clutter 격자: `P_time` 가 가장 느리게, 그다음 `τ_learn`, `L` 순. 퍼짐은 선택된 B0 의 것.
pub fn grid_clutter(base: Scale) -> Vec<Method> {
    let mut v = Vec::new();
    for &p in &[30.0, 300.0, 1800.0, 7200.0, 43_200.0] {
        for &t in &[3.0, 4.5, 6.0] {
            for &l in &[4u32, 16, 64] {
                v.push(Method::Clutter {
                    base,
                    p_time_s: p,
                    tau_learn: t,
                    leak: l,
                });
            }
        }
    }
    v
}

/// 평균 M̄ 이 가장 큰 후보(동점은 먼저 나온 것). NaN 은 가장 낮게 친다.
fn best_index(mbar: &[f64]) -> Option<usize> {
    let mut best: Option<usize> = None;
    for (i, &v) in mbar.iter().enumerate() {
        let v = if v.is_nan() { f64::NEG_INFINITY } else { v };
        match best {
            None => best = Some(i),
            Some(b) => {
                let bv = if mbar[b].is_nan() {
                    f64::NEG_INFINITY
                } else {
                    mbar[b]
                };
                if v > bv {
                    best = Some(i);
                }
            }
        }
    }
    best
}

/// 내부 폴드 점수: `[방법][폴드]` 의 M, 그리고 폴드별 진단.
struct InnerRun {
    scores: Vec<Vec<f64>>,
    fold_diag: Vec<Value>,
    /// 폴드별 유효 검증 날짜 수.
    valid_val_days: Vec<usize>,
}

/// 내부 폴드에 유효 검증 날짜가 없거나 M 이 NaN 이면 선택을 하지 않는다(NOT EVALUABLE 사유를 돌려준다).
fn inner_failure(run: &InnerRun) -> Option<String> {
    if let Some(fi) = run.valid_val_days.iter().position(|&n| n == 0) {
        return Some(format!(
            "inner fold {fi} has no valid validation day; tuning cannot choose a configuration"
        ));
    }
    for (mi, row) in run.scores.iter().enumerate() {
        if let Some(fi) = row.iter().position(|v| v.is_nan()) {
            return Some(format!(
                "inner fold {fi}: configuration {mi} has no finite M; tuning cannot choose a configuration"
            ));
        }
    }
    None
}

fn inner_run(
    g: &Grid,
    folds: &[InnerFold],
    methods: &[Method],
    snr: &[f64],
    alpha: f64,
    threads: usize,
) -> Result<InnerRun, String> {
    let mut scores = vec![vec![f64::NAN; folds.len()]; methods.len()];
    let mut fold_diag = Vec::new();
    let mut valid_val_days = Vec::new();
    for (fi, f) in folds.iter().enumerate() {
        let prep = prepare(
            g,
            f.fit_start as usize..f.fit_end as usize,
            f.val_start as usize..f.val_end as usize,
            &INNER_SEEDS,
            snr,
        )?;
        let res = par_map(methods, threads, |m| {
            score_method(g, &prep, m, alpha).point.m
        });
        for (mi, v) in res.into_iter().enumerate() {
            scores[mi][fi] = v;
        }
        valid_val_days.push(prep.valid_days.len());
        let fb = prep.fit.fallback;
        fold_diag.push(json!({
            "fold": f.m,
            "fit_days": [f.fit_start, f.fit_end],
            "validation_days": [f.val_start, f.val_end],
            "valid_validation_days": prep.valid_days.len(),
            "t1_fallback": fallback_json(fb),
            "events": drops_json(&prep.drops()),
        }));
    }
    Ok(InnerRun {
        scores,
        fold_diag,
        valid_val_days,
    })
}

fn fallback_json(fb: FallbackCounts) -> Value {
    json!({"cells": fb.cells, "pooled": fb.pooled, "b0": fb.b0})
}

fn drops_json(d: &DropCounts) -> Value {
    json!({
        "kept": d.kept,
        "no_room": d.no_room,
        "overlap": d.overlap,
        "past_end": d.past_end,
        "invalid_day": d.invalid_day,
        "invalid_core": d.invalid_core,
    })
}

/// §6.3 SNR 격자 점검: B0-static·T1 의 mad 형식만, 내부 폴드에서 M̄ 가 둘 다 > 0.9 이면 5 dB 내리고,
/// 둘 다 < 0.1 이면 5 dB 올린다. 방향마다 최대 3 번. 결과는 모두 기록한다.
fn snr_grid_check(
    g: &Grid,
    folds: &[InnerFold],
    alpha: f64,
    threads: usize,
) -> Result<(Vec<f64>, Vec<Value>), String> {
    let methods = [
        Method::B0 { scale: Scale::Mad },
        Method::T1 { scale: Scale::Mad },
    ];
    let mut shift = 0.0f64;
    let (mut downs, mut ups) = (0u32, 0u32);
    let mut log = Vec::new();
    loop {
        let grid: Vec<f64> = SNR_BASE_DB.iter().map(|s| s + shift).collect();
        let run = inner_run(g, folds, &methods, &grid, alpha, threads)?;
        let mb0 = mean_over_folds(&run.scores[0]);
        let mt1 = mean_over_folds(&run.scores[1]);
        log.push(json!({"grid_db": grid, "M_bar_b0_mad": mb0, "M_bar_t1_mad": mt1}));
        if mb0 > 0.9 && mt1 > 0.9 && downs < SNR_MAX_SHIFTS {
            shift -= SNR_SHIFT_DB;
            downs += 1;
        } else if mb0 < 0.1 && mt1 < 0.1 && ups < SNR_MAX_SHIFTS {
            shift += SNR_SHIFT_DB;
            ups += 1;
        } else {
            break;
        }
    }
    Ok((SNR_BASE_DB.iter().map(|s| s + shift).collect(), log))
}

fn mean_over_folds(v: &[f64]) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    v.iter().sum::<f64>() / v.len() as f64
}

/// 판정(§8.2)과 평가 결과를 담은 보고서.
pub struct GateReport {
    pub json: Value,
    pub outcome: String,
}

/// 전체 실행. `series` 는 PSD 시계열(합성 또는 승인된 데이터).
/// 한 번에 실행(튜닝 + 평가). 합성 입력에서만 허용한다. 실제 데이터는 `tune` → 동결 → `evaluate` 를 쓴다.
pub fn run(series: &PsdSeries, opts: &GateOptions) -> Result<GateReport, String> {
    if !is_synthetic(series) {
        return Err("one-shot run is allowed for synthetic input only; use the tuning stage, freeze and evaluation for other inputs".into());
    }
    let p = match prologue(series, opts) {
        Ok(p) => p,
        Err(r) => return Ok(r),
    };
    let tuned = tune_core(&p, opts, false)?;
    eval_core(&p, opts, &tuned)
}

/// 입력이 합성(`delta-synth`)인지. 출처가 적히지 않은 입력은 합성이 아니다.
pub fn is_synthetic(series: &PsdSeries) -> bool {
    series
        .source
        .get("generator")
        .and_then(|v| v.as_str())
        .is_some_and(|g| g.contains("delta-synth"))
        || series.source.get("kind").and_then(|v| v.as_str()) == Some("synthetic")
}

/// 튜닝과 평가가 함께 쓰는 준비 단계: 격자, 범위 문구, §3 할당, 내부 폴드.
/// 할당이 안 되면 NOT EVALUABLE 보고서를 `Err` 로 돌려준다.
pub struct Prologue {
    g: Grid,
    alloc: Allocation,
    windows: Value,
    folds: Vec<InnerFold>,
    scope: Value,
    grid_info: Value,
    deviations: Vec<String>,
    timings: Vec<Value>,
    t_all: Instant,
}

fn prologue(series: &PsdSeries, opts: &GateOptions) -> Result<Prologue, GateReport> {
    let t_all = Instant::now();
    let mut timings: Vec<Value> = Vec::new();
    let t = Instant::now();
    let mut g = Grid::build_with(series, &opts.holidays).map_err(|e| GateReport {
        json: json!({"outcome": "NOT EVALUABLE", "reason": e}),
        outcome: "NOT EVALUABLE".into(),
    })?;
    g.sigma_floor_db = opts.quant_step_db.max(SIGMA_MIN_DB);
    timings.push(json!({"stage": "grid", "seconds": t.elapsed().as_secs_f64()}));
    // 범위 문구는 입력 출처(`source.kind`)에 따라 다르다. 출처가 적히지 않은 입력을 합성이라고 쓰지 않는다.
    let origin = series
        .source
        .get("kind")
        .and_then(|v| v.as_str())
        .unwrap_or("undeclared");
    let scope = if g.channelized {
        json!([
            "channelized visits from the NIST mds2-2553 adapter (draft 0.4 Section 4.1); see its sidecar for the value cutoff",
            "injections are channel-wide, constant-envelope additions (Section 4.1 limitation)",
            "not frozen; no freeze record, sha256 manifest or blinding (Section 0, P5)",
        ])
    } else if origin == "synthetic"
        || series
            .source
            .get("generator")
            .and_then(|v| v.as_str())
            .is_some_and(|g| g.contains("delta-synth"))
    {
        json!([
            "synthetic series from the harness generator (not real RF data)",
            "constant-envelope injections; no drone ground truth",
            "single synthetic site, UTC clock, weekends and listed holidays only",
            "not frozen; no freeze record, sha256 manifest or blinding (Section 0, P5)",
        ])
    } else {
        json!([
            format!(
                "input source.kind = \"{origin}\": origin not declared as synthetic; treat the result as unverified"
            ),
            "not frozen; no freeze record, sha256 manifest or blinding (Section 0, P5)",
        ])
    };
    // 어댑터 출력이면 값 읽기 상한(freeze 전 평가 값 미독취)을 보고서에 남긴다.
    let value_cutoff = series
        .source
        .get("value_cutoff_local_date")
        .cloned()
        .unwrap_or(json!(null));
    let mut deviations: Vec<String> = Vec::new();
    if opts.alpha != ALPHA {
        deviations.push(format!("alpha = {} (preregistered {})", opts.alpha, ALPHA));
    }
    if opts.reps != BOOT_REPS {
        deviations.push(format!(
            "bootstrap replicates = {} (preregistered {})",
            opts.reps, BOOT_REPS
        ));
    }
    let mut grid_info = json!({
        "n_bins": g.n_bins,
        "bins_per_tile": g.n_f,
        "frequency_tiles": g.j_count,
        "frame_period_s": g.dt_ms as f64 / 1000.0,
        "available_whole_days_A": g.n_days,
        "anchor_local_day": g.day_local[0],
        "time_zone": g.tz.name(),
        "channelized": g.channelized,
        "value_cutoff_local_date": value_cutoff,
    });
    grid_info["holidays"] = holiday_report(&g, &opts.holidays);

    // §3 할당
    let alloc: Allocation = match window::allocate(g.n_days as u32) {
        Ok(a) => a,
        Err(reason) => {
            return Err(not_evaluable(scope, grid_info, reason, timings, t_all));
        }
    };
    let windows = json!({
        "A": alloc.available,
        "train_days": alloc.train,
        "gap_days": alloc.gap,
        "eval_days": alloc.eval,
        "train_range": [0, alloc.train],
        "gap_day": alloc.gap_day(),
        "eval_range": [alloc.eval_start(), alloc.eval_end()],
    });
    let folds = match window::inner_folds(alloc.train) {
        Ok(f) => f,
        Err(reason) => return Err(not_evaluable(scope, grid_info, reason, timings, t_all)),
    };

    Ok(Prologue {
        g,
        alloc,
        windows,
        folds,
        scope,
        grid_info,
        deviations,
        timings,
        t_all,
    })
}

/// 공휴일 목록 보고: 날짜, 목록의 sha256(날짜를 `YYYY-MM-DD` 줄로 적은 본문), 데이터 범위 밖 날짜.
/// 범위 밖 날짜는 어느 칸에도 영향을 주지 않으므로 오류가 아니라 표시다.
fn holiday_report(g: &Grid, holidays: &[i64]) -> Value {
    let fmt = |d: i64| {
        let (y, m, dd) = crate::delta::series::civil_from_days(d);
        format!("{y:04}-{m:02}-{dd:02}")
    };
    let mut body = String::new();
    for &d in holidays {
        body.push_str(&fmt(d));
        body.push('\n');
    }
    // day_local 은 온전한 날의 시작 n_days + 1 개(마지막 값은 끝 경계)다. 마지막 온전한 날은 n_days - 1 번째다.
    let first = g.day_local.first().copied().unwrap_or(0);
    let last = g
        .day_local
        .get(g.n_days.saturating_sub(1))
        .copied()
        .unwrap_or(0);
    let outside: Vec<String> = holidays
        .iter()
        .filter(|&&d| d < first || d > last)
        .map(|&d| fmt(d))
        .collect();
    json!({
        "count": holidays.len(),
        "dates": holidays.iter().map(|&d| fmt(d)).collect::<Vec<_>>(),
        "sha256_of_list": crate::delta::sha256::sha256_hex(body.as_bytes()),
        "data_first_local_day": fmt(first),
        "data_last_local_day": fmt(last),
        "outside_data_range": outside,
    })
}

/// §5.5 튜닝 결과와 튜닝 기록에 들어가는 값. 평가 단계는 이것만 받아 채점한다.
#[derive(Clone)]
pub struct Tuned {
    pub sel_b0: Method,
    pub sel_t1: Method,
    pub sel_t2: Method,
    pub sel_t3: Method,
    pub sel_cl: Method,
    pub t_star: Method,
    pub s_star: Method,
    pub per_family_scale: Vec<(Method, f64)>,
    pub candidates_json: Vec<Value>,
    pub fold_diag: Vec<Value>,
    pub snr: Vec<f64>,
    pub snr_log: Vec<Value>,
    pub nref_train: Vec<f64>,
    pub timings: Vec<Value>,
}

/// 튜닝 단계. `guard` 이면 평가 구간에 유효 값이 하나라도 있으면 거부한다(사전등록 0절 7항).
fn tune_core(p: &Prologue, opts: &GateOptions, guard: bool) -> Result<Tuned, String> {
    let g = &p.g;
    let folds = p.folds.clone();
    let alloc = &p.alloc;
    let mut timings = p.timings.clone();
    if guard {
        let jn = g.j_count;
        let f0 = g.day_frame0[alloc.eval_start() as usize];
        let f1 = g.day_frame0[alloc.eval_end() as usize];
        if let Some(k) = (f0..f1).find(|&k| (0..jn).any(|j| g.valid[k * jn + j])) {
            return Err(format!(
                "REJECT: tuning stage found a valid evaluation value at frame {k}; evaluation-window values must not be loaded before the freeze"
            ));
        }
    }
    let nref_train = g.n_ref(g.day_frame0[0]..g.day_frame0[alloc.train as usize])?;
    // §6.3 SNR 격자 점검(내부 폴드, 튜닝 전)
    let t = Instant::now();
    let (snr, snr_log) = snr_grid_check(g, &folds, opts.alpha, opts.threads)?;
    timings.push(json!({"stage": "snr_grid_check", "seconds": t.elapsed().as_secs_f64()}));

    // §5.5 튜닝: B0, T1, T2, T3 를 한 번에, 그다음 B0-clutter(선택된 B0 퍼짐)
    let t = Instant::now();
    let b0_grid = grid_b0();
    let t1_grid = grid_t1();
    let t2_grid = grid_t2();
    let t3_grid = grid_t3();
    let mut tune_methods: Vec<Method> = Vec::new();
    tune_methods.extend(&b0_grid);
    tune_methods.extend(&t1_grid);
    tune_methods.extend(&t2_grid);
    tune_methods.extend(&t3_grid);
    let inner = inner_run(g, &folds, &tune_methods, &snr, opts.alpha, opts.threads)?;
    if let Some(reason) = inner_failure(&inner) {
        return Err(format!("NOT EVALUABLE: {reason}"));
    }
    let mbar_main: Vec<f64> = inner.scores.iter().map(|v| mean_over_folds(v)).collect();
    let nb0 = b0_grid.len();
    let nt1 = t1_grid.len();
    let nt2 = t2_grid.len();
    let i_b0 = best_index(&mbar_main[..nb0]).expect("grid not empty");
    let i_t1 = nb0 + best_index(&mbar_main[nb0..nb0 + nt1]).expect("grid not empty");
    let i_t2 =
        nb0 + nt1 + best_index(&mbar_main[nb0 + nt1..nb0 + nt1 + nt2]).expect("grid not empty");
    let i_t3 = nb0 + nt1 + nt2 + best_index(&mbar_main[nb0 + nt1 + nt2..]).expect("grid not empty");
    let base_scale = b0_grid[i_b0].scale();
    let clutter_grid = grid_clutter(base_scale);
    let clutter_inner = inner_run(g, &folds, &clutter_grid, &snr, opts.alpha, opts.threads)?;
    if let Some(reason) = inner_failure(&clutter_inner) {
        return Err(format!("NOT EVALUABLE: {reason}"));
    }
    let mbar_clutter: Vec<f64> = clutter_inner
        .scores
        .iter()
        .map(|v| mean_over_folds(v))
        .collect();
    let i_cl = best_index(&mbar_clutter).expect("grid not empty");
    timings.push(json!({"stage": "tuning", "seconds": t.elapsed().as_secs_f64(), "configs": tune_methods.len() + clutter_grid.len()}));

    let sel_b0 = b0_grid[i_b0];
    let sel_t1 = tune_methods[i_t1];
    let sel_t2 = tune_methods[i_t2];
    let sel_t3 = tune_methods[i_t3];
    let sel_cl = clutter_grid[i_cl];
    // T*: T1, T2, T3 중 M̄ 최대(동점은 이 순서). S*: B0, B0-clutter 중 M̄ 최대(동점은 B0-clutter)
    let m_t1 = mbar_main[i_t1];
    let m_t2 = mbar_main[i_t2];
    let m_t3 = mbar_main[i_t3];
    let t_star = {
        let mut best = (sel_t1, m_t1);
        if nan_low(m_t2) > nan_low(best.1) {
            best = (sel_t2, m_t2);
        }
        if nan_low(m_t3) > nan_low(best.1) {
            best = (sel_t3, m_t3);
        }
        best.0
    };
    let m_b0_bar = mbar_main[i_b0];
    let m_cl_bar = mbar_clutter[i_cl];
    let s_star = if nan_low(m_cl_bar) >= nan_low(m_b0_bar) {
        sel_cl
    } else {
        sel_b0
    };

    // 기준선·퍼짐 방식별 최적(내부 M̄ 기준)
    let mut per_family_scale: Vec<(Method, f64)> = Vec::new();
    let mut tune_all: Vec<(Method, f64)> = tune_methods
        .iter()
        .copied()
        .zip(mbar_main.iter().copied())
        .collect();
    tune_all.extend(
        clutter_grid
            .iter()
            .copied()
            .zip(mbar_clutter.iter().copied()),
    );
    for fam in [
        "B0-static",
        "T1-diurnal",
        "T2-recent",
        "T3-hybrid",
        "B0-clutter",
    ] {
        for sc in [Scale::Mad, Scale::Q90, Scale::Q95, Scale::Floor] {
            let cand: Vec<(Method, f64)> = tune_all
                .iter()
                .copied()
                .filter(|(m, _)| m.family() == fam && m.scale() == sc)
                .collect();
            if cand.is_empty() {
                continue;
            }
            let vals: Vec<f64> = cand.iter().map(|c| c.1).collect();
            let bi = best_index(&vals).expect("non-empty");
            per_family_scale.push(cand[bi]);
        }
    }

    let candidates_json: Vec<Value> = tune_all
        .iter()
        .enumerate()
        .map(|(i, (m, mb))| {
            let per_fold: Vec<f64> = if i < tune_methods.len() {
                inner.scores[i].clone()
            } else {
                clutter_inner.scores[i - tune_methods.len()].clone()
            };
            json!({"method": m.describe(), "M_bar": mb, "M_fold": per_fold})
        })
        .collect();

    Ok(Tuned {
        sel_b0,
        sel_t1,
        sel_t2,
        sel_t3,
        sel_cl,
        t_star,
        s_star,
        per_family_scale,
        candidates_json,
        fold_diag: inner.fold_diag,
        snr,
        snr_log,
        nref_train,
        timings,
    })
}

/// 평가 단계: 튜닝 결과(`Tuned`)를 받아 평가 구간을 채점하고 보고서를 만든다.
fn eval_core(p: &Prologue, opts: &GateOptions, tuned: &Tuned) -> Result<GateReport, String> {
    let g = &p.g;
    let alloc = &p.alloc;
    let folds = p.folds.clone();
    let scope = p.scope.clone();
    let grid_info = p.grid_info.clone();
    let windows = p.windows.clone();
    let deviations = p.deviations.clone();
    let t_all = p.t_all;
    let mut timings = tuned.timings.clone();
    let Tuned {
        sel_b0,
        sel_t1,
        sel_t2,
        sel_t3,
        sel_cl,
        t_star,
        s_star,
        per_family_scale,
        candidates_json,
        fold_diag,
        snr,
        snr_log,
        nref_train,
        ..
    } = tuned.clone();
    let nref_now = g.n_ref(g.day_frame0[0]..g.day_frame0[alloc.train as usize])?;
    if nref_now != nref_train {
        return Err(
            "REJECT: N_ref recomputed from the training window differs from the tuning record"
                .into(),
        );
    }
    // §3 평가 구간 유효성(날짜 기준)
    let eval_days: Vec<usize> = (alloc.eval_start()..alloc.eval_end())
        .map(|d| d as usize)
        .collect();
    let valid_eval: Vec<usize> = eval_days.iter().copied().filter(|&d| g.day_ok[d]).collect();
    let vwk = valid_eval.iter().filter(|&&d| !g.day_is_weekend(d)).count();
    let vwe = valid_eval.len() - vwk;
    if !window::evaluation_is_evaluable(vwk, vwe) {
        let reason = format!(
            "evaluation window has {} valid days ({} weekdays, {} weekend days); Section 3 requires at least 10, 7 and 3",
            valid_eval.len(),
            vwk,
            vwe
        );
        return Ok(not_evaluable(scope, grid_info, reason, timings, t_all));
    }

    // §6 평가: 정적 부분은 전체 학습 구간, 온라인 기준선은 학습 0 일부터
    let t = Instant::now();
    let eval_prep = prepare(
        g,
        0..alloc.train as usize,
        alloc.eval_start() as usize..alloc.eval_end() as usize,
        &EVAL_SEEDS,
        &snr,
    )?;
    let selected: [(&str, Method); 5] = [
        ("B0-static", sel_b0),
        ("T1-diurnal", sel_t1),
        ("T2-recent", sel_t2),
        ("T3-hybrid", sel_t3),
        ("B0-clutter", sel_cl),
    ];
    let mut eval_methods: Vec<Method> = selected.iter().map(|(_, m)| *m).collect();
    for (m, _) in &per_family_scale {
        if !eval_methods.contains(m) {
            eval_methods.push(*m);
        }
    }
    // §7.2 S8: 선택된 B0-clutter 의 퍼짐·τ_learn 에 P = 60 타일-프레임, L = 4 를 넣은 설정(같은 평가 실행)
    let lit_method = match sel_cl {
        Method::Clutter {
            base, tau_learn, ..
        } => literal_clutter(base, tau_learn, g.dt_ms),
        _ => return Err("selected B0-clutter is not a clutter configuration".into()),
    };
    if !eval_methods.contains(&lit_method) {
        eval_methods.push(lit_method);
    }
    let outs = par_map(&eval_methods, opts.threads, |m| {
        score_method(g, &eval_prep, m, opts.alpha)
    });
    let find = |m: &Method| outs.iter().position(|o| o.method == *m).expect("evaluated");
    let sel_out: Vec<usize> = selected.iter().map(|(_, m)| find(m)).collect();
    let lit_out = find(&lit_method);
    let t_idx = selected
        .iter()
        .position(|(_, m)| *m == t_star)
        .expect("T* among selected");
    let s_idx = selected
        .iter()
        .position(|(_, m)| *m == s_star)
        .expect("S* among selected");
    timings.push(json!({"stage": "evaluation_scoring", "seconds": t.elapsed().as_secs_f64(), "methods": eval_methods.len()}));

    // §8.1 부트스트랩(선택된 다섯 기준선, 같은 재표본)
    let t = Instant::now();
    let boot_scored: Vec<&Scored> = sel_out.iter().map(|&i| &outs[i].scored).collect();
    // 여섯째 열은 S8(문자 그대로의 상수). 재표본은 기준선과 무관하게 뽑히므로 앞 다섯 열의 값은 같다.
    let mut boot_scored_s8 = boot_scored.clone();
    boot_scored_s8.push(&outs[lit_out].scored);
    let reps = bootstrap::run(
        &boot_scored_s8,
        opts.reps,
        BOOT_SEED,
        opts.alpha,
        opts.threads,
    );
    timings.push(
        json!({"stage": "bootstrap", "seconds": t.elapsed().as_secs_f64(), "reps": opts.reps}),
    );

    let col =
        |b: usize, f: &dyn Fn(&Rep) -> f64| -> Vec<f64> { reps.iter().map(|r| f(&r[b])).collect() };
    let iv_m: Vec<_> = (0..5)
        .map(|b| bootstrap::interval(&col(b, &|r| r.m), 0.95))
        .collect();
    let delta_rep: Vec<f64> = reps.iter().map(|r| r[t_idx].m - r[s_idx].m).collect();
    let delta_iv = bootstrap::interval(&delta_rep, 0.95);
    let delta_hat = outs[sel_out[t_idx]].point.m - outs[sel_out[s_idx]].point.m;

    // §8.2 판정
    let outcome = decide(delta_hat, delta_iv.lo, delta_iv.hi, DELTA_MIN);

    // S3: 학습 캘리브레이션(§7.2 S3). 폴드 1 맞춤으로 정적 부분, 온라인은 학습 0 일부터,
    // τ 는 폴드 1 검증 날짜의 깨끗한 실행에서 정하고 평가 창에 그대로 적용한다.
    let f1 = folds[0].clone();
    let s3_prep = prepare(
        g,
        f1.fit_start as usize..f1.fit_end as usize,
        alloc.eval_start() as usize..alloc.eval_end() as usize,
        &EVAL_SEEDS,
        &snr,
    )?;
    let s3_val_days: Vec<usize> = (f1.val_start..f1.val_end)
        .map(|d| d as usize)
        .filter(|&d| g.day_ok[d])
        .collect();
    let mut s3_rows = Vec::new();
    for (name, m) in selected.iter() {
        let (z_val, _) = run_z_stats(g, &g.x, &s3_prep.fit, m, g.day_frame0[f1.val_end as usize]);
        let vdays: Vec<(usize, _)> = s3_val_days
            .iter()
            .map(|&d| (d, day_clean(g, &z_val, d)))
            .collect();
        let vs = Scored::new(vdays, vec![], snr.len())?;
        let tau = vs.tau(&vec![1u32; s3_val_days.len()], opts.alpha);
        let o = score_method(g, &s3_prep, m, opts.alpha);
        let p = o.scored.point_at(&vec![1u32; o.scored.days.len()], tau);
        s3_rows.push(json!({
            "baseline": name,
            "method": m.describe(),
            "tau_from_fold1_validation": tau,
            "far_realised_eval": p.far_realised,
            "far_within_alpha": p.far_realised <= opts.alpha,
            "M_eval": p.m,
        }));
    }

    // S10: 이동 블록 부트스트랩 민감도(3 일, 평가 ≥ 28 일이면 7 일 추가). 판정이 바뀌면 표시한다.
    let mut s10_rows = Vec::new();
    let mut s10_blocks = vec![3usize];
    if alloc.eval >= 28 {
        s10_blocks.push(7);
    }
    for b in s10_blocks {
        let reps_b = bootstrap::run_scheme(
            &boot_scored,
            opts.reps,
            BOOT_SEED,
            opts.alpha,
            opts.threads,
            bootstrap::Scheme::MovingBlock(b),
        );
        let dl: Vec<f64> = reps_b.iter().map(|r| r[t_idx].m - r[s_idx].m).collect();
        let iv = bootstrap::interval(&dl, 0.95);
        let out_b = decide(delta_hat, iv.lo, iv.hi, DELTA_MIN);
        s10_rows.push(json!({
            "block_days": b,
            "delta_ci95": [iv.lo, iv.hi],
            "outcome": out_b,
            "outcome_changed_from_primary": out_b != outcome,
        }));
    }

    // §7.2 S4, S6, S8, S9(판정에 쓰지 않는다). 평가 구간에서 이미 채점한 값만 읽는다.
    let arms: Vec<secondary::Arm> = selected
        .iter()
        .enumerate()
        .map(|(b, (name, _))| {
            let o = &outs[sel_out[b]];
            secondary::Arm {
                name,
                method: o.method.describe(),
                scored: &o.scored,
                tau: o.point.tau,
            }
        })
        .collect();
    let s4_json = secondary::s4_json(&arms);
    let sigma_idx = match sel_b0.scale() {
        Scale::Q90 => 1,
        Scale::Q95 => 2,
        Scale::Mad | Scale::Floor => 0,
    };
    let s6_json = secondary::s6_or_undefined(
        g,
        &eval_prep.schedules,
        &arms,
        &eval_prep.nref,
        &eval_prep.fit.sig_b0[sigma_idx],
        sel_b0.scale().name(),
        &snr,
        opts.alpha,
    );
    let s8_json = secondary::s8_json(&outs[lit_out], &outs[sel_out[4]], &reps, 5, 4, g.dt_ms);
    let s9_json = secondary::s9_json(
        outs[sel_out[t_idx]].point.m,
        outs[sel_out[0]].point.m,
        outs[sel_out[4]].point.m,
        &reps,
        (t_idx, 0, 4),
    );

    let eval_json = {
        let mut per_base = Vec::new();
        for (b, (name, _)) in selected.iter().enumerate() {
            let o = &outs[sel_out[b]];
            let rec_iv: Vec<Value> = (0..7)
                .map(|s| {
                    let iv = bootstrap::interval(&col(b, &|r| r.recall_s[s]), 0.95);
                    json!({"snr_db": snr[s], "R": o.point.recall[s], "ci95": [iv.lo, iv.hi]})
                })
                .collect();
            let v_iv = bootstrap::interval(&col(b, &|r| r.hour_var), 0.95);
            per_base.push(json!({
                "baseline": name,
                "method": o.method.describe(),
                "M": o.point.m,
                "M_ci95": [iv_m[b].lo, iv_m[b].hi],
                "tau": o.point.tau,
                "far_realised": o.point.far_realised,
                "far_realised_flag": if o.point.far_realised < 0.5 * opts.alpha { "below 0.5 alpha" } else { "" },
                "recall_by_snr": rec_iv,
                "hour_dispersion_V": o.point.hour_var,
                "hour_dispersion_V_ci95": [v_iv.lo, v_iv.hi],
                "alarm_hours": o.point.alarm_hours,
                "diagnostics": {
                    "t2_t3_tiles": o.recent.tiles,
                    "t2_t3_warm_up_share": if o.recent.tiles > 0 { o.recent.warm_up as f64 / o.recent.tiles as f64 } else { f64::NAN },
                    "t2_t3_excluded_share": if o.recent.tiles > 0 { o.recent.excluded as f64 / o.recent.tiles as f64 } else { f64::NAN },
                    "b0_clutter_masked_share": o.masked_share,
                    "t1_fallback": fallback_json(eval_prep.fit.fallback),
                },
            }));
        }
        // §8.1: T* 와 B0-static, T* 와 B0-clutter 의 차이와 구간(선택된 다섯 기준선, 같은 재표본)
        let pair = |b: usize, name: &str| -> Value {
            let rep: Vec<f64> = reps.iter().map(|r| r[t_idx].m - r[b].m).collect();
            let iv = bootstrap::interval(&rep, 0.95);
            let hat = outs[sel_out[t_idx]].point.m - outs[sel_out[b]].point.m;
            json!({"comparison": format!("T* - {name}"), "difference": hat, "ci95": [iv.lo, iv.hi], "n_used": iv.n_used})
        };
        let pairwise_t_star = vec![pair(0, "B0-static"), pair(4, "B0-clutter")];
        let mut s5 = Vec::new();
        for (name, idx) in [("T1-diurnal", 1usize), ("T2-recent", 2), ("T3-hybrid", 3)] {
            let d_hat = outs[sel_out[idx]].point.m - outs[sel_out[s_idx]].point.m;
            let rep: Vec<f64> = reps.iter().map(|r| r[idx].m - r[s_idx].m).collect();
            let iv = bootstrap::interval(&rep, 0.95);
            s5.push(json!({"comparison": format!("{name} - S*"), "difference": d_hat, "ci95": [iv.lo, iv.hi]}));
        }
        let v_ratio_hat = match (
            outs[sel_out[t_idx]].point.hour_var,
            outs[sel_out[s_idx]].point.hour_var,
        ) {
            (Some(a), Some(b)) if b > 0.0 => Some(a / b),
            _ => None,
        };
        let v_rep: Vec<f64> = reps
            .iter()
            .map(|r| r[t_idx].hour_var / r[s_idx].hour_var)
            .collect();
        let v_iv = bootstrap::interval(&v_rep, 0.95);
        let per_family: Vec<Value> = per_family_scale
            .iter()
            .map(|(m, mb)| {
                let oi = find(m);
                json!({
                    "method": m.describe(),
                    "family": m.family(),
                    "scale": m.scale().name(),
                    "M_bar_inner": mb,
                    "M_eval": outs[oi].point.m,
                })
            })
            .collect();
        json!({
            "eval_range": [alloc.eval_start(), alloc.eval_end()],
            "valid_eval_days": valid_eval.len(),
            "valid_eval_weekdays": vwk,
            "valid_eval_weekend_days": vwe,
            "stratified_bootstrap": bootstrap::stratification_ok(&valid_eval.iter().map(|&d| g.day_is_weekend(d)).collect::<Vec<_>>()),
            "baselines": per_base,
            "T_star": t_star.describe(),
            "S_star": s_star.describe(),
            "delta_T_minus_S": {"point": delta_hat, "ci95": [delta_iv.lo, delta_iv.hi], "n_used": delta_iv.n_used},
            "S5_differences_to_S_star": s5,
            "pairwise_T_star": pairwise_t_star,
            "S2_ratio_V_T_over_V_S": {"point": v_ratio_hat, "ci95": [v_iv.lo, v_iv.hi], "n_used": v_iv.n_used},
            "per_family_scale_evaluation": per_family,
            "drops_eval": drops_json(&eval_prep.drops()),
            "S3_training_calibrated": s3_rows,
            "S10_block_sensitivity": s10_rows,
            "S4_M_at_other_alpha": s4_json,
            "S6_exploratory_breakdowns": s6_json,
            "S8_b0_clutter_literal_constants": s8_json,
            "S9_evaluation_window_maximum": s9_json,
            "missing_share_eval": missing_share(g, alloc.eval_start() as usize, alloc.eval_end() as usize),
            "outcome": outcome,
        })
    };

    let selections = json!({
        "B0-static": sel_b0.describe(),
        "T1-diurnal": sel_t1.describe(),
        "T2-recent": sel_t2.describe(),
        "T3-hybrid": sel_t3.describe(),
        "B0-clutter": sel_cl.describe(),
        "T_star": t_star.describe(),
        "S_star": s_star.describe(),
    });
    timings.push(json!({"stage": "total", "seconds": t_all.elapsed().as_secs_f64()}));
    let json = json!({
        "protocol_version": PROTOCOL_VERSION,
        "scope": scope,
        "outcome": outcome,
        "decision_rule": {"delta_min": DELTA_MIN, "alpha": opts.alpha, "bootstrap_reps": opts.reps, "bootstrap_seed": BOOT_SEED},
        "deviations": deviations,
        "confirmatory": deviations.is_empty(),
        "grid": grid_info,
        "windows": windows,
        "inner_folds": folds.iter().map(|f| json!({"m": f.m, "fit": [f.fit_start, f.fit_end], "gap_day": f.gap_day, "validation": [f.val_start, f.val_end]})).collect::<Vec<_>>(),
        "snr_grid_db": snr,
        "snr_grid_check": snr_log,
        "inner_folds_diagnostics": fold_diag,
        "candidates": candidates_json,
        "selections": selections,
        "evaluation": eval_json,
        "timings": timings,
        "not_implemented": NOT_IMPLEMENTED,
    });
    Ok(GateReport { json, outcome })
}

/// 튜닝 단계 산출물: 튜닝 기록과 일정 파일(둘 다 JSON 값).
pub struct TuneOutput {
    pub record: Value,
    pub schedules: Value,
}

/// 일정 파일의 내용(제안 일정). 평가 값을 읽지 않고 만든다.
fn schedule_value(p: &Prologue) -> Result<Value, String> {
    let g = &p.g;
    let mut inner = Vec::new();
    for f in &p.folds {
        let days = (f.val_start as usize)..(f.val_end as usize);
        let mut per_seed = Vec::new();
        for &seed in &INNER_SEEDS {
            per_seed.push(Schedule::propose(g, days.clone(), seed)?);
        }
        inner.push(json!({"fold": f.m, "days": [days.start, days.end], "proposals": per_seed}));
    }
    let ev = (p.alloc.eval_start() as usize)..(p.alloc.eval_end() as usize);
    let mut eval = Vec::new();
    for &seed in &EVAL_SEEDS {
        eval.push(Schedule::propose(g, ev.clone(), seed)?);
    }
    Ok(json!({
        "record": "schedules",
        "inner": inner,
        "eval": {"days": [ev.start, ev.end], "proposals": eval},
    }))
}

/// 평가 구간의 첫 프레임 시각(UTC ms).
fn eval_start_ms(p: &Prologue) -> i64 {
    p.g.frame_ts[p.g.day_frame0[p.alloc.eval_start() as usize]]
}

/// 입력 지문. 동결 시점에는 평가 값이 든 파일이 있을 수 없으므로 파일 해시로는 두 단계의 입력을 묶지 못한다.
/// 대신 평가 구간 이전 행(시각·값)의 해시와 전체 행 시각의 해시를 튜닝 기록에 남기고, 평가 단계가 자기
/// 입력에서 다시 계산해 비교한다. 평가 구간의 값은 지문에 들어가지 않는다.
pub fn input_fingerprint(series: &PsdSeries, eval_start_ms: i64) -> Value {
    use crate::delta::sha256::sha256_hex;
    let nb = series.n_bins;
    let rows = series.timestamps_ms.partition_point(|&t| t < eval_start_ms);
    let mut buf = Vec::with_capacity(16 + rows * (8 + 4 * nb));
    buf.extend_from_slice(&(nb as u64).to_le_bytes());
    buf.extend_from_slice(&(rows as u64).to_le_bytes());
    for r in 0..rows {
        buf.extend_from_slice(&series.timestamps_ms[r].to_le_bytes());
        for &v in &series.db[r * nb..(r + 1) * nb] {
            // 결측(NaN)은 비트 표현이 여러 가지라 하나로 맞춘다
            let bits = if v.is_nan() {
                0x7fc0_0000u32
            } else {
                v.to_bits()
            };
            buf.extend_from_slice(&bits.to_le_bytes());
        }
    }
    let mut ts = Vec::with_capacity(8 * series.timestamps_ms.len());
    for &t in &series.timestamps_ms {
        ts.extend_from_slice(&t.to_le_bytes());
    }
    // 값 말고도 격자를 정하는 머리글 항목을 묶는다. 변환 상한처럼 두 단계에서 달라야 하는 출처 항목은 넣지 않는다.
    let header = json!({
        "n_bins": nb,
        "freq_start_hz": series.freq_start_hz,
        "freq_step_hz": series.freq_step_hz,
        "tz_offset_minutes": series.tz_offset_minutes,
        "source_kind": series.source.get("kind"),
        "source_tz": series.source.get("tz"),
    });
    json!({
        "header": header,
        "eval_start_utc_ms": eval_start_ms,
        "pre_eval_rows": rows,
        "pre_eval_sha256": sha256_hex(&buf),
        "all_rows": series.timestamps_ms.len(),
        "all_timestamps_sha256": sha256_hex(&ts),
    })
}

/// 튜닝 단계. 학습·간격 구간만 읽는다. 평가 구간에 유효 값이 있으면 거부한다.
pub fn tune(series: &PsdSeries, opts: &GateOptions) -> Result<TuneOutput, String> {
    let p = match prologue(series, opts) {
        Ok(p) => p,
        Err(r) => {
            return Err(format!(
                "NOT EVALUABLE: {}",
                r.json.get("reason").and_then(|v| v.as_str()).unwrap_or("")
            ));
        }
    };
    let tuned = tune_core(&p, opts, true)?;
    let schedules = schedule_value(&p)?;
    let name = |m: &Method| m.describe();
    let per_family: Vec<Value> = tuned
        .per_family_scale
        .iter()
        .map(|(m, mb)| json!({"method": name(m), "M_bar_inner": mb}))
        .collect();
    let record = json!({
        "record": "tuning",
        "stage": "tuning",
        "eval_values_loaded": false,
        "protocol_version": PROTOCOL_VERSION,
        "options": {
            "alpha": opts.alpha,
            "bootstrap_reps": opts.reps,
            "quant_step_db": opts.quant_step_db,
            "holiday_days": opts.holidays.len(),
        },
        "windows": p.windows,
        "grid": p.grid_info,
        "scope": p.scope,
        "snr_grid_db": tuned.snr,
        "snr_grid_check": tuned.snr_log,
        "inner_folds": p.folds.iter().map(|f| json!({"m": f.m, "fit": [f.fit_start, f.fit_end], "gap_day": f.gap_day, "validation": [f.val_start, f.val_end]})).collect::<Vec<_>>(),
        "inner_folds_diagnostics": tuned.fold_diag,
        "candidates": tuned.candidates_json,
        "selections": {
            "B0-static": name(&tuned.sel_b0),
            "T1-diurnal": name(&tuned.sel_t1),
            "T2-recent": name(&tuned.sel_t2),
            "T3-hybrid": name(&tuned.sel_t3),
            "B0-clutter": name(&tuned.sel_cl),
            "T_star": name(&tuned.t_star),
            "S_star": name(&tuned.s_star),
        },
        "per_family_scale": per_family,
        "nref_train": tuned.nref_train,
        "input_fingerprint": input_fingerprint(series, eval_start_ms(&p)),
        "timings": tuned.timings,
    });
    Ok(TuneOutput { record, schedules })
}

/// 설명 문자열로 기준선 설정을 찾는다(모든 후보 중 정확히 하나여야 한다).
fn method_by_describe(all: &[Method], s: &str) -> Result<Method, String> {
    let hits: Vec<&Method> = all.iter().filter(|m| m.describe() == s).collect();
    match hits.as_slice() {
        [m] => Ok(**m),
        [] => Err(format!("REJECT: method {s:?} is not in the candidate grid")),
        _ => Err(format!(
            "REJECT: method {s:?} is ambiguous in the candidate grid"
        )),
    }
}

/// 튜닝 기록에서 선택 결과를 읽는다. 후보 격자는 상수 정의에서 다시 만든다.
fn tuned_from_record(p: &Prologue, rec: &Value) -> Result<Tuned, String> {
    let sel = rec
        .get("selections")
        .ok_or("REJECT: tuning record has no selections")?;
    let txt = |k: &str| -> Result<String, String> {
        sel.get(k)
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .ok_or_else(|| format!("REJECT: selection {k} missing"))
    };
    let b0 = grid_b0();
    let t1 = grid_t1();
    let t2 = grid_t2();
    let t3 = grid_t3();
    let sel_b0 = method_by_describe(&b0, &txt("B0-static")?)?;
    let clutter = grid_clutter(sel_b0.scale());
    let mut all: Vec<Method> = Vec::new();
    all.extend(&b0);
    all.extend(&t1);
    all.extend(&t2);
    all.extend(&t3);
    all.extend(&clutter);
    let mut per_family_scale = Vec::new();
    for e in rec
        .get("per_family_scale")
        .and_then(|v| v.as_array())
        .ok_or("REJECT: per_family_scale missing")?
    {
        let d = e
            .get("method")
            .and_then(|v| v.as_str())
            .ok_or("REJECT: per_family method missing")?;
        let mb = e
            .get("M_bar_inner")
            .and_then(|v| v.as_f64())
            .unwrap_or(f64::NAN);
        per_family_scale.push((method_by_describe(&all, d)?, mb));
    }
    let f64s = |k: &str| -> Result<Vec<f64>, String> {
        rec.get(k)
            .and_then(|v| v.as_array())
            .ok_or_else(|| format!("REJECT: {k} missing"))?
            .iter()
            .map(|x| {
                x.as_f64()
                    .ok_or_else(|| format!("REJECT: {k} is not numeric"))
            })
            .collect()
    };
    let _ = p;
    Ok(Tuned {
        sel_b0,
        sel_t1: method_by_describe(&t1, &txt("T1-diurnal")?)?,
        sel_t2: method_by_describe(&t2, &txt("T2-recent")?)?,
        sel_t3: method_by_describe(&t3, &txt("T3-hybrid")?)?,
        sel_cl: method_by_describe(&clutter, &txt("B0-clutter")?)?,
        t_star: method_by_describe(&all, &txt("T_star")?)?,
        s_star: method_by_describe(&all, &txt("S_star")?)?,
        per_family_scale,
        candidates_json: rec
            .get("candidates")
            .and_then(|v| v.as_array())
            .cloned()
            .ok_or("REJECT: candidates missing")?,
        fold_diag: rec
            .get("inner_folds_diagnostics")
            .and_then(|v| v.as_array())
            .cloned()
            .ok_or("REJECT: fold diagnostics missing")?,
        snr: f64s("snr_grid_db")?,
        snr_log: rec
            .get("snr_grid_check")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default(),
        nref_train: f64s("nref_train")?,
        timings: rec
            .get("timings")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default(),
    })
}

/// 평가 단계. 튜닝하지 않는다. 튜닝 기록과 일정 파일이 재계산 결과와 같고 옵션이 같을 때만 채점한다.
/// 파일 해시 검사는 `freeze::verify` 가 먼저 한다.
pub fn evaluate(
    series: &PsdSeries,
    opts: &GateOptions,
    record: &Value,
    schedules: &Value,
) -> Result<GateReport, String> {
    if record.get("stage").and_then(|v| v.as_str()) != Some("tuning")
        || record.get("eval_values_loaded").and_then(|v| v.as_bool()) != Some(false)
    {
        return Err("REJECT: not a tuning record made without evaluation values".into());
    }
    let p = match prologue(series, opts) {
        Ok(p) => p,
        Err(r) => return Ok(r),
    };
    let opt = record
        .get("options")
        .ok_or("REJECT: tuning record has no options")?;
    if opt.get("alpha").and_then(|v| v.as_f64()) != Some(opts.alpha)
        || opt.get("bootstrap_reps").and_then(|v| v.as_u64()) != Some(opts.reps as u64)
        || opt.get("quant_step_db").and_then(|v| v.as_f64()) != Some(opts.quant_step_db)
        || opt.get("holiday_days").and_then(|v| v.as_u64()) != Some(opts.holidays.len() as u64)
    {
        return Err("REJECT: evaluation options differ from the tuning record".into());
    }
    // 휴일 목록은 날 유형(T1 칸, §3 유효성, 부트스트랩 층)을 정한다. 개수만이 아니라 목록이 튜닝 때와 같아야 한다.
    let holiday_hash = |v: &Value| {
        v.get("holidays")
            .and_then(|h| h.get("sha256_of_list"))
            .cloned()
    };
    let rec_holidays = record.get("grid").and_then(holiday_hash);
    if rec_holidays.is_none() || rec_holidays != holiday_hash(&p.grid_info) {
        return Err("REJECT: holiday list differs from the tuning record".into());
    }
    // 평가 입력의 평가 구간 이전 부분과 프레임 격자가 튜닝 입력과 같아야 한다
    let fp = input_fingerprint(series, eval_start_ms(&p));
    let rec_fp = record
        .get("input_fingerprint")
        .ok_or("REJECT: tuning record has no input fingerprint")?;
    for key in [
        "header",
        "eval_start_utc_ms",
        "pre_eval_rows",
        "pre_eval_sha256",
        "all_rows",
        "all_timestamps_sha256",
    ] {
        if rec_fp.get(key) != Some(&fp[key]) {
            return Err(format!(
                "REJECT: input differs from the tuning input outside the evaluation values ({key})"
            ));
        }
    }
    if schedule_value(&p)? != *schedules {
        return Err(
            "REJECT: schedule file differs from the schedules regenerated from the input geometry"
                .into(),
        );
    }
    let tuned = tuned_from_record(&p, record)?;
    let mut rep = eval_core(&p, opts, &tuned)?;
    // 단계 분리 실행에는 "동결 안 됨" 문구와 0절 미구현 항목이 맞지 않는다. 동결 기록 대조는 호출자가 한다.
    let starts = |v: &Value, prefix: &str| v.as_str().is_some_and(|s| s.starts_with(prefix));
    if let Some(a) = rep.json.get_mut("scope").and_then(|v| v.as_array_mut()) {
        a.retain(|v| !starts(v, "not frozen"));
        a.insert(
            0,
            json!(
                "evaluation stage: no tuning; selections come from the tuning record, and the input equals the tuning input outside the evaluation values"
            ),
        );
    }
    if let Some(a) = rep
        .json
        .get_mut("not_implemented")
        .and_then(|v| v.as_array_mut())
    {
        a.retain(|v| !starts(v, "Section 0"));
    }
    Ok(rep)
}

fn nan_low(v: f64) -> f64 {
    if v.is_nan() { f64::NEG_INFINITY } else { v }
}

/// 평가 구간의 결측 비율(메타데이터만).
fn missing_share(g: &Grid, d0: usize, d1: usize) -> f64 {
    let mut tot = 0usize;
    let mut miss = 0usize;
    for d in d0..d1 {
        for k in g.day_frames(d) {
            for j in 0..g.j_count {
                tot += 1;
                if !g.valid[g.idx(k, j)] {
                    miss += 1;
                }
            }
        }
    }
    if tot == 0 {
        f64::NAN
    } else {
        miss as f64 / tot as f64
    }
}

/// §8.2 판정. PASS 와 KILL 이 동시에 맞으면 INCONCLUSIVE.
pub fn decide(delta_hat: f64, lo: f64, hi: f64, delta_min: f64) -> String {
    let pass = lo > 0.0 && delta_hat >= delta_min;
    let kill = hi < delta_min;
    match (pass, kill) {
        (true, true) => "INCONCLUSIVE".into(),
        (true, false) => "PASS".into(),
        (false, true) => "KILL".into(),
        (false, false) => "INCONCLUSIVE".into(),
    }
}

fn not_evaluable(
    scope: Value,
    grid_info: Value,
    reason: String,
    mut timings: Vec<Value>,
    t_all: Instant,
) -> GateReport {
    timings.push(json!({"stage": "total", "seconds": t_all.elapsed().as_secs_f64()}));
    let outcome = "NOT EVALUABLE".to_string();
    GateReport {
        json: json!({
            "protocol_version": PROTOCOL_VERSION,
            "scope": scope,
            "outcome": outcome,
            "reason": reason,
            "grid": grid_info,
            "timings": timings,
            "not_implemented": NOT_IMPLEMENTED,
        }),
        outcome,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decision_rule_table() {
        // PASS: L > 0 and Δ̂ ≥ δ_min
        assert_eq!(decide(0.10, 0.06, 0.14, DELTA_MIN), "PASS");
        // 구간이 0 을 포함하면 PASS 가 아니다
        assert_eq!(decide(0.10, -0.01, 0.14, DELTA_MIN), "INCONCLUSIVE");
        // KILL: U < δ_min
        assert_eq!(decide(-0.02, -0.08, 0.01, DELTA_MIN), "KILL");
        // PASS 는 U 를 요구하지 않는다(§8.2 표): L > 0 이고 Δ̂ ≥ δ_min 이면 PASS
        assert_eq!(decide(0.06, 0.02, 0.09, DELTA_MIN), "PASS");
        // 구간이 0 을 가로지르면 Δ̂ 가 커도 PASS 가 아니다
        assert_eq!(decide(0.06, -0.01, 0.09, DELTA_MIN), "INCONCLUSIVE");
        // 점 추정이 δ_min 미만이고 구간이 0 위: PASS 아님, KILL 아님
        assert_eq!(decide(0.03, 0.01, 0.06, DELTA_MIN), "INCONCLUSIVE");
    }

    #[test]
    fn grids_have_pre_registered_sizes_and_order() {
        assert_eq!(grid_b0().len(), 3);
        assert_eq!(grid_t1().len(), 4);
        assert_eq!(grid_t2().len(), 60);
        assert_eq!(grid_t3().len(), 60);
        assert_eq!(grid_clutter(Scale::Mad).len(), 45);
        // 첫 항목은 가장 느린 H, 가장 앞 τ_excl, 가장 앞 퍼짐
        match grid_t2()[0] {
            Method::T2 {
                half_life_h,
                excl,
                scale,
            } => {
                assert_eq!(half_life_h, 0.25);
                assert_eq!(excl, 3.0);
                assert_eq!(scale, Scale::Mad);
            }
            _ => panic!("wrong method"),
        }
    }

    #[test]
    fn best_index_takes_first_maximum_and_treats_nan_as_lowest() {
        assert_eq!(best_index(&[0.5, 0.7, 0.7, 0.1]), Some(1));
        assert_eq!(best_index(&[f64::NAN, 0.2]), Some(1));
        assert_eq!(best_index(&[]), None);
    }

    #[test]
    fn par_map_keeps_order() {
        let items: Vec<u32> = (0..100).collect();
        let out = par_map(&items, 4, |x| x * 2);
        assert_eq!(out, items.iter().map(|x| x * 2).collect::<Vec<_>>());
    }

    #[test]
    fn q_step_is_the_documented_resolution() {
        // §5.4: 0.05 dB 격자
        assert_eq!(crate::delta::gate::quant::Q_STEP, 0.05);
    }
}

#[cfg(test)]
mod review_fixes {
    use super::*;

    #[test]
    fn inner_failure_flags_an_empty_validation_fold_and_nan_scores() {
        let ok = InnerRun {
            scores: vec![vec![0.5, 0.6]],
            fold_diag: vec![],
            valid_val_days: vec![7, 7],
        };
        assert!(inner_failure(&ok).is_none());
        let empty = InnerRun {
            scores: vec![vec![0.5, f64::NAN]],
            fold_diag: vec![],
            valid_val_days: vec![7, 0],
        };
        assert!(
            inner_failure(&empty)
                .unwrap()
                .contains("no valid validation day")
        );
        let nan = InnerRun {
            scores: vec![vec![0.5, f64::NAN]],
            fold_diag: vec![],
            valid_val_days: vec![7, 7],
        };
        assert!(inner_failure(&nan).unwrap().contains("no finite M"));
    }
}
