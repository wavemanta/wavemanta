//! V0.3 하네스 합성 시나리오(정답을 아는 구성).
//!
//! 하네스가 시간 인지 기준선의 이점을 "있을 때 잡고, 없을 때 만들어 내지 않는지" 확인한다.
//! - 봉우리형 하루 주기(혼잡 대역 바닥이 낮 시간에 좁게 솟음, 점유 없음): T1 이 B0 보다
//!   고정 FAR 재현율·부분 AUC 가 높고 시간대별 오경보 분산이 작아야 한다(차이 구간이 0 을 배제).
//! - 같은 생성기에서 하루 주기·주간 패턴만 끔: 차이 구간이 0 을 포함해야 한다.
//!
//! 기본 생성기 설정(점유가 있는 혼잡 대역)에서는 기대와 다른 결과가 나온다. 그 결과와 원인은
//! docs/v0.3/harness.md 에 그대로 적었다. 여기서는 하네스 자체의 회귀만 막는다.
//! 시드는 결과를 보기 전에 1 로 정했다.

use wavemanta_core::delta::baseline::{BaselineParams, BaselineSpec};
use wavemanta_core::delta::eval::{EvalConfig, EvalReport, run};
use wavemanta_core::delta::inject::InjectConfig;
use wavemanta_core::delta::metrics::{BootstrapConfig, BootstrapUnit, Interval};
use wavemanta_core::delta::synth::{SynthConfig, generate};
use wavemanta_core::delta::tiles::{TileConfig, TileScore};

fn synth(diurnal: bool) -> SynthConfig {
    SynthConfig {
        seed: 1,
        days: 28,
        step_minutes: 15,
        n_bins: 128,
        busy_bands: 4,
        busy_p: (0.0, 0.0),
        diurnal_rise_db: 10.0,
        diurnal_sharpness: 4,
        diurnal_strength: if diurnal { 1.0 } else { 0.0 },
        weekend_factor: if diurnal { 0.5 } else { 1.0 },
        ..SynthConfig::DEFAULT
    }
}

fn eval_cfg() -> EvalConfig {
    EvalConfig {
        train_days: 14,
        gap_days: 1,
        eval_days: None,
        baselines: vec![BaselineSpec::B0Static, BaselineSpec::T1Diurnal],
        baseline_params: BaselineParams::default(),
        tiles: TileConfig {
            bins: 8,
            minutes: 30,
            min_valid_frac: 0.5,
            pos_cover: 0.5,
            score: TileScore::Mean,
        },
        inject: InjectConfig {
            per_day: 24,
            snr_db: vec![-9.0, -6.0, -3.0, 0.0, 3.0, 6.0],
            bw_bins: (8, 16),
            duration_minutes: (30, 90),
            max_missing_frac: 0.5,
            seed: 1,
        },
        fars: vec![0.01],
        pauc_max_far: 0.01,
        bootstrap: BootstrapConfig {
            replicates: 300,
            block_days: 1,
            unit: BootstrapUnit::Day,
            level: 0.95,
            seed: 1,
        },
    }
}

fn diff<'a>(r: &'a EvalReport, metric: &str) -> &'a Interval {
    assert_eq!(r.differences[0].baseline, "t1-diurnal");
    r.differences[0]
        .intervals
        .iter()
        .find(|i| i.metric == metric)
        .unwrap_or_else(|| panic!("metric {metric} missing"))
}

#[test]
fn peaky_diurnal_t1_beats_static() {
    let r = run(&generate(&synth(true)).unwrap(), &eval_cfg()).unwrap();
    let rec = diff(&r, "recall@far=0.01");
    let var = diff(&r, "hourly_far_var@far=0.01");
    let pauc = diff(&r, "pauc_norm");
    assert!(rec.lo > 0.0, "recall difference {rec:?}");
    assert!(pauc.lo > 0.0, "pAUC difference {pauc:?}");
    assert!(var.hi < 0.0, "hourly FAR variance difference {var:?}");
}

#[test]
fn no_diurnal_no_difference() {
    let r = run(&generate(&synth(false)).unwrap(), &eval_cfg()).unwrap();
    for m in ["recall@far=0.01", "hourly_far_var@far=0.01", "pauc_norm"] {
        let d = diff(&r, m);
        assert_eq!(d.contains_zero, Some(true), "{m}: {d:?}");
    }
}
