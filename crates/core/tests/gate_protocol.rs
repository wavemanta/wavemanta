//! 사전등록 draft 0.3 파이프라인의 정답 있는 통합 시험(작은 격자, 빠른 실행).
//!
//! 전체 튜닝(172 설정)은 릴리스 빌드에서 수십 초가 걸리므로 여기서는 하지 않는다. 대신:
//! - 30 일 시계열은 §3 에 따라 NOT EVALUABLE 이어야 한다(튜닝 전에 끝난다).
//! - 64 일, 독립 잡음(표준편차 1 dB) 격자에 B0-static 하나를 넣어 채점 전체를 돌린다. 주입 전력이 클수록
//!   재현율이 커야 하고, 깨끗한 실행의 실현 오경보율은 α 를 넘지 않아야 한다.

use wavemanta_core::delta::gate::baselines::{Method, Scale};
use wavemanta_core::delta::gate::grid::Grid;
use wavemanta_core::delta::gate::protocol::{
    self, ALPHA, DELTA_MIN, EVAL_SEEDS, GateOptions, SNR_BASE_DB,
};
use wavemanta_core::delta::gate::window;
use wavemanta_core::delta::rng::Rng;
use wavemanta_core::delta::series::{MS_PER_DAY, PsdSeries};

/// 2026-01-05 00:00 UTC (월요일, 현지 시간 UTC).
const BASE_MS: i64 = 1_767_571_200_000;

/// 15 분 간격, 빈 64 개(n_f = 2, J = 32), 잡음 N(0, 1) dB.
fn noisy_series(days: usize, seed: u64) -> PsdSeries {
    let per_day = 96usize;
    let n_bins = 64usize;
    let step = MS_PER_DAY / per_day as i64;
    let n_rows = days * per_day;
    let mut rng = Rng::new(seed);
    let db: Vec<f32> = (0..n_rows * n_bins).map(|_| rng.normal() as f32).collect();
    PsdSeries {
        n_bins,
        freq_start_hz: 2.4e9,
        freq_step_hz: 1e6,
        tz_offset_minutes: 0,
        quantity: None,
        source: serde_json::Value::Null,
        timestamps_ms: (0..n_rows as i64).map(|r| BASE_MS + r * step).collect(),
        db,
    }
}

#[test]
fn short_span_is_not_evaluable_before_any_tuning() {
    let s = noisy_series(30, 1);
    let opts = GateOptions {
        alpha: ALPHA,
        reps: 10,
        threads: 1,
        ..Default::default()
    };
    let r = protocol::run(&s, &opts).expect("run returns a report");
    assert_eq!(r.outcome, "NOT EVALUABLE");
    let reason = r.json["reason"].as_str().unwrap();
    assert!(reason.contains("whole local days"), "{reason}");
}

#[test]
fn allocation_and_inner_folds_for_64_days() {
    let s = noisy_series(64, 2);
    let g = Grid::build(&s).unwrap();
    assert_eq!(g.n_days, 64);
    let a = window::allocate(g.n_days as u32).unwrap();
    assert_eq!((a.train, a.eval), (35, 28));
    let folds = window::inner_folds(a.train).unwrap();
    assert_eq!(folds.len(), 1);
    assert_eq!((folds[0].val_start, folds[0].val_end), (28, 35));
}

#[test]
fn b0_static_pipeline_on_noise_has_known_properties() {
    let s = noisy_series(64, 3);
    let g = Grid::build(&s).unwrap();
    let a = window::allocate(g.n_days as u32).unwrap();
    let prep = protocol::prepare(
        &g,
        0..a.train as usize,
        a.eval_start() as usize..a.eval_end() as usize,
        &EVAL_SEEDS,
        &SNR_BASE_DB,
    )
    .unwrap();
    // 날짜 전부 유효(무결측), 사건 수는 날짜당 약 24 시간 × 5 시드
    assert_eq!(prep.valid_days.len(), 28);
    let drops = prep.drops();
    assert!(drops.kept > 28 * 24 * 5 / 2, "{drops:?}");

    let out = protocol::score_method(&g, &prep, &Method::B0 { scale: Scale::Mad }, ALPHA);
    let p = &out.point;
    // 실현 오경보율은 α 를 넘지 않는다(τ 는 α 이하가 되도록 고른 관측 값)
    assert!(p.far_realised <= ALPHA + 1e-12, "{}", p.far_realised);
    assert!(p.tau.is_finite());
    // 재현율은 SNR 에 따라 단조 증가(잡음이 같으므로 큰 주입이 더 잘 잡힌다)
    assert!(p.recall[6] > 0.9, "20 dB recall {:?}", p.recall);
    assert!(p.recall[0] < 0.3, "-10 dB recall {:?}", p.recall);
    for w in p.recall.windows(2) {
        assert!(w[1] + 1e-12 >= w[0], "recall not monotone: {:?}", p.recall);
    }
    let m: f64 = p.recall.iter().sum::<f64>() / 7.0;
    assert!((p.m - m).abs() < 1e-12);
}

// ---- 대조 시험(양성·귀무): 전체 튜닝을 돌리므로 릴리스 빌드에서만 실행한다 ----
//   cargo test --release -p wavemanta-core --test gate_protocol -- --ignored

use wavemanta_core::delta::synth::{SynthConfig, generate};

fn control_series(cfg: SynthConfig) -> PsdSeries {
    generate(&cfg).expect("generator config valid")
}

/// 작은 격자: 64 일, 15 분, 빈 128 개(J = 32).
fn small_control(seed: u64) -> SynthConfig {
    SynthConfig {
        seed,
        days: 64,
        step_minutes: 15,
        n_bins: 128,
        ..SynthConfig::DEFAULT
    }
}

/// 귀무: 일주기·주간·점유·간헐 송신기·drift 없음. 결측과 행·날짜 공통 흔들림은 둔다.
/// 기대(실행 전에 적음): |Δ̂| 가 δ_min 보다 훨씬 작다. §8.2 규칙상 U < δ_min 이면 KILL 이므로 KILL 일 수 있다.
#[test]
#[ignore = "full tuning; release only (about a minute)"]
fn null_control_difference_is_small_and_not_pass() {
    let cfg = SynthConfig {
        busy_bands: 0,
        diurnal_strength: 0.0,
        weekend_factor: 1.0,
        intermittent_channels: 0,
        drift_db_per_day: 0.0,
        ..small_control(7)
    };
    let s = control_series(cfg);
    let r = protocol::run(
        &s,
        &GateOptions {
            alpha: ALPHA,
            reps: 2000,
            threads: 8,
            ..Default::default()
        },
    )
    .unwrap();
    let e = &r.json["evaluation"];
    let d = e["delta_T_minus_S"]["point"].as_f64().unwrap();
    let lo = e["delta_T_minus_S"]["ci95"][0].as_f64().unwrap();
    let hi = e["delta_T_minus_S"]["ci95"][1].as_f64().unwrap();
    println!(
        "NULL delta={d:.4} ci=[{lo:.4}, {hi:.4}] outcome={}",
        r.outcome
    );
    // 단언: |Δ̂| 가 δ_min 보다 훨씬 작고 PASS 가 아니다. 구간이 0 을 반드시 포함해야 한다는 조건은 두지 않는다
    // (처음 세운 기대에 없던 조건이며, 작은 격자에서 구간이 0 을 살짝 벗어날 수 있다).
    assert!(
        d.abs() < DELTA_MIN / 5.0,
        "null |Δ̂| = {} is not far below δ_min",
        d.abs()
    );
    assert_ne!(r.outcome, "PASS");
}

/// 양성: 뾰족한 일주기 레벨 변화(혼잡 대역 바닥 +10 dB, 날카로움 4)만 있고 점유·간헐·drift·주말 효과는 없다.
/// 기대: PASS (L > 0 이고 Δ̂ ≥ 0.05).
#[test]
#[ignore = "full tuning; release only (about a minute)"]
fn positive_control_daily_level_change_passes() {
    let cfg = SynthConfig {
        busy_p: (0.0, 0.0),
        diurnal_rise_db: 10.0,
        diurnal_sharpness: 4,
        intermittent_channels: 0,
        drift_db_per_day: 0.0,
        weekend_factor: 1.0,
        ..small_control(7)
    };
    let s = control_series(cfg);
    let r = protocol::run(
        &s,
        &GateOptions {
            alpha: ALPHA,
            reps: 2000,
            threads: 8,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        r.outcome, "PASS",
        "{}",
        r.json["evaluation"]["delta_T_minus_S"]
    );
}
