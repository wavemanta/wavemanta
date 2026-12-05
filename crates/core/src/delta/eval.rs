//! 평가 프로토콜 실행(`wavemanta delta-eval`).
//!
//! 1. 분할: 첫 현지 날짜부터 `train_days` 일 학습 → `gap_days`(≥ 1) 일 간격 → 나머지(또는 `eval_days` 일) 평가
//! 2. 평가 bin: 학습 유효 표본이 `min_samples` 이상인 bin(모든 기준선 공통)
//! 3. 주입: 평가 구간 사본에 합성 송신원을 선형 전력 합으로 주입(정답)
//! 4. 기준선마다: 학습 구간으로 적합 → 학습 끝부터 시간 순으로 두 번 돌린다
//!    - 깨끗한 평가 데이터 → 모든 유효 타일이 음성(주입하지 않은 데이터의 탐지 = 오경보)
//!    - 주입본 → 송신원이 `pos_cover` 이상 덮는 타일이 양성
//!    - 온라인 기준선(T2)은 각 실행에서 간격·평가 행을 인과적으로 반영한다(주입본에서는 주입 신호도 반영)
//! 5. 지표 점 추정과 같은 재표본을 쓰는 일 단위 블록 부트스트랩 구간, 첫 기준선 대비 차이 구간

use super::baseline::{Baseline, BaselineParams, BaselineSpec, trained_bins};
use super::inject::{InjectConfig, NO_EMITTER, inject};
use super::metrics::{
    BootstrapConfig, Interval, MetricConfig, Metrics, Ranked, TileLabels, bootstrap,
};
use super::series::{PsdSeries, TimeCtx, format_day};
use super::tiles::{Tile, TileConfig, build_tiles, score_tiles, z_row};
use serde::Serialize;
use std::ops::Range;

pub const PROTOCOL: &str = "wavemanta-delta-eval/1";

#[derive(Debug, Clone, Serialize)]
pub struct EvalConfig {
    pub train_days: u32,
    pub gap_days: u32,
    pub eval_days: Option<u32>,
    pub baselines: Vec<BaselineSpec>,
    pub baseline_params: BaselineParams,
    pub tiles: TileConfig,
    pub inject: InjectConfig,
    pub fars: Vec<f64>,
    pub pauc_max_far: f64,
    pub bootstrap: BootstrapConfig,
}

#[derive(Debug, Clone, Serialize)]
pub struct DayRange {
    pub first: Option<String>,
    pub last: Option<String>,
    /// 데이터가 있는 날짜 수.
    pub days: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct SplitInfo {
    pub train: DayRange,
    pub gap_days: u32,
    pub eval: DayRange,
    pub rows_train: usize,
    pub rows_gap: usize,
    pub rows_eval: usize,
    pub bins_evaluated: usize,
    pub bins_excluded: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct SnrCount {
    pub snr_db: f32,
    pub emitters: usize,
    pub positive_tiles: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct InjectionSummary {
    pub emitters: usize,
    pub dropped_overlap: usize,
    pub dropped_missing: usize,
    /// 송신원 시작 시각의 hour-of-day 분포.
    pub emitters_by_hour: Vec<usize>,
    pub by_snr: Vec<SnrCount>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TileSummary {
    pub negatives: usize,
    pub positives: usize,
    /// 송신원이 일부만 덮어(< pos_cover) 양성에서 뺀 주입본 타일.
    pub partial_injected: usize,
    pub skipped_low_valid: usize,
    pub positives_by_hour: Vec<usize>,
    pub negatives_by_hour: Vec<usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BaselineReport {
    pub name: &'static str,
    pub info: serde_json::Value,
    pub point: Metrics,
    pub intervals: Vec<Interval>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiffReport {
    pub baseline: &'static str,
    pub reference: &'static str,
    pub intervals: Vec<Interval>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EvalReport {
    pub protocol: &'static str,
    pub split: SplitInfo,
    pub injection: InjectionSummary,
    pub tiles: TileSummary,
    pub baselines: Vec<BaselineReport>,
    /// 각 기준선 − 첫 기준선(reference) 지표 차이(같은 재표본, 짝지은 구간).
    pub differences: Vec<DiffReport>,
    pub config: EvalConfig,
}

/// 타일 하나의 점수 기록(진단·외부 검산용). `scores` 는 `EvalConfig::baselines` 순서.
#[derive(Debug, Clone, Serialize)]
pub struct TileRecord {
    pub positive: bool,
    pub day: String,
    pub hour: u8,
    pub slot: u32,
    pub bin_lo: usize,
    pub bin_hi: usize,
    pub n_valid: usize,
    pub emitter: Option<u32>,
    pub snr_db: Option<f32>,
    pub coverage: f64,
    pub scores: Vec<f32>,
}

fn day_range(ctx: &[TimeCtx]) -> DayRange {
    let mut days: Vec<i64> = ctx.iter().map(|c| c.day).collect();
    days.dedup();
    DayRange {
        first: days.first().map(|&d| format_day(d)),
        last: days.last().map(|&d| format_day(d)),
        days: days.len(),
    }
}

/// 기준선 사본을 학습 끝부터 평가 끝까지 시간 순으로 돌려 평가 행의 z 점수를 낸다.
fn z_pass(
    mut b: Box<dyn Baseline>,
    s: &PsdSeries,
    ctx: &[TimeCtx],
    from: usize,
    eval: &Range<usize>,
    bin_ok: &[bool],
) -> (Vec<f32>, serde_json::Value) {
    let n = s.n_bins;
    let (mut loc, mut scale) = (vec![0f32; n], vec![0f32; n]);
    let mut z = vec![f32::NAN; eval.len() * n];
    for (r, c) in ctx.iter().enumerate().take(eval.end).skip(from) {
        let row = s.row(r);
        b.step(c, row, &mut loc, &mut scale);
        if r >= eval.start {
            let k = r - eval.start;
            z_row(row, &loc, &scale, bin_ok, &mut z[k * n..(k + 1) * n]);
        }
    }
    (z, b.info())
}

pub fn run(s: &PsdSeries, cfg: &EvalConfig) -> Result<EvalReport, String> {
    run_detailed(s, cfg, false).map(|(r, _)| r)
}

/// `keep_tiles` 이면 음성·양성 타일별 점수 기록도 돌려준다.
pub fn run_detailed(
    s: &PsdSeries,
    cfg: &EvalConfig,
    keep_tiles: bool,
) -> Result<(EvalReport, Vec<TileRecord>), String> {
    s.validate()?;
    if s.n_rows() == 0 {
        return Err("input series has no rows".into());
    }
    if cfg.train_days == 0 {
        return Err("train_days must be >= 1".into());
    }
    if cfg.gap_days == 0 {
        return Err(
            "gap_days must be >= 1 (protocol: at least one day between training and evaluation)"
                .into(),
        );
    }
    if cfg.baselines.is_empty() {
        return Err("at least one baseline is required".into());
    }
    for (i, b) in cfg.baselines.iter().enumerate() {
        if cfg.baselines[..i].contains(b) {
            return Err(format!("baseline {} listed twice", b.name()));
        }
    }
    let snr_levels = cfg.inject.snr_db.clone();
    let mcfg = MetricConfig {
        fars: cfg.fars.clone(),
        pauc_max_far: cfg.pauc_max_far,
        snr_levels: snr_levels.clone(),
    };
    mcfg.validate()?;
    cfg.bootstrap.validate()?;
    cfg.tiles.validate()?;
    cfg.inject.validate()?;
    cfg.baseline_params.validate()?;

    // 1. 분할(행은 시간 순이므로 날짜도 단조)
    let ctx = s.time_ctx();
    let first_day = ctx[0].day;
    let train_end_day = first_day + cfg.train_days as i64;
    let eval_start_day = train_end_day + cfg.gap_days as i64;
    let eval_end_day = cfg
        .eval_days
        .map_or(i64::MAX, |d| eval_start_day + d as i64);
    let p1 = ctx.partition_point(|c| c.day < train_end_day);
    let p2 = ctx.partition_point(|c| c.day < eval_start_day);
    let p3 = ctx.partition_point(|c| c.day < eval_end_day);
    let (train, eval) = (0..p1, p2..p3);
    if train.is_empty() || eval.is_empty() {
        return Err(format!(
            "split leaves no {} rows (train {} rows, eval {} rows)",
            if train.is_empty() {
                "training"
            } else {
                "evaluation"
            },
            train.len(),
            eval.len()
        ));
    }

    // 2. 평가 bin
    let bin_ok = trained_bins(s, train.clone(), cfg.baseline_params.min_samples);
    let bins_evaluated = bin_ok.iter().filter(|&&x| x).count();
    if bins_evaluated == 0 {
        return Err("no bin has enough valid training samples".into());
    }

    // 3. 주입
    let mut injected = s.clone();
    let inj = inject(&mut injected, &ctx, eval.clone(), &cfg.inject)?;

    // 타일과 정답
    let grid = build_tiles(s, &ctx, eval.clone(), &bin_ok, Some(&inj), &cfg.tiles)?;
    let mut eval_days: Vec<i64> = ctx[eval.clone()].iter().map(|c| c.day).collect();
    eval_days.dedup();
    let day_index = |d: i64| eval_days.binary_search(&d).expect("tile day in eval") as u32;
    let neg_tiles: Vec<&Tile> = grid.tiles.iter().collect();
    let pos_tiles: Vec<&Tile> = grid
        .tiles
        .iter()
        .filter(|t| t.emitter != NO_EMITTER && t.coverage() >= cfg.tiles.pos_cover)
        .collect();
    let partial_injected = grid
        .tiles
        .iter()
        .filter(|t| t.emitter != NO_EMITTER && t.coverage() < cfg.tiles.pos_cover)
        .count();
    let lab = TileLabels {
        neg_day: neg_tiles.iter().map(|t| day_index(t.day)).collect(),
        neg_hour: neg_tiles.iter().map(|t| t.hour).collect(),
        pos_day: pos_tiles.iter().map(|t| day_index(t.day)).collect(),
        pos_snr: pos_tiles
            .iter()
            .map(|t| inj.emitters[t.emitter as usize].snr_index as u32)
            .collect(),
        n_days: eval_days.len(),
    };

    // 4. 기준선별 점수
    let n = s.n_bins;
    let mut ranked = Vec::new();
    let mut infos = Vec::new();
    let mut all_scores: Vec<(Vec<f32>, Vec<f32>)> = Vec::new();
    for spec in &cfg.baselines {
        let mut b = spec.build(&cfg.baseline_params)?;
        b.fit(s, &ctx, train.clone())?;
        let (z_clean, info) = z_pass(b.clone_box(), s, &ctx, train.end, &eval, &bin_ok);
        let (z_inj, _) = z_pass(b, &injected, &ctx, train.end, &eval, &bin_ok);
        let neg = score_tiles(
            &z_clean,
            eval.start,
            n,
            neg_tiles.iter().copied(),
            cfg.tiles.score,
        )
        .map_err(|e| format!("{}: {e}", spec.name()))?;
        let pos = score_tiles(
            &z_inj,
            eval.start,
            n,
            pos_tiles.iter().copied(),
            cfg.tiles.score,
        )
        .map_err(|e| format!("{}: {e}", spec.name()))?;
        ranked.push(Ranked::new(&neg, &pos).map_err(|e| format!("{}: {e}", spec.name()))?);
        infos.push(info);
        if keep_tiles {
            all_scores.push((neg, pos));
        }
    }
    let mut records = Vec::new();
    if keep_tiles {
        let rec = |t: &Tile, positive: bool, k: usize| {
            let e = (t.emitter != NO_EMITTER).then(|| &inj.emitters[t.emitter as usize]);
            TileRecord {
                positive,
                day: format_day(t.day),
                hour: t.hour,
                slot: t.slot,
                bin_lo: t.bins.start,
                bin_hi: t.bins.end,
                n_valid: t.n_valid,
                emitter: e.map(|e| e.id),
                snr_db: e.map(|e| e.snr_db),
                coverage: t.coverage(),
                scores: all_scores
                    .iter()
                    .map(|sc| if positive { sc.1[k] } else { sc.0[k] })
                    .collect(),
            }
        };
        records.extend(neg_tiles.iter().enumerate().map(|(k, t)| rec(t, false, k)));
        records.extend(pos_tiles.iter().enumerate().map(|(k, t)| rec(t, true, k)));
    }

    // 5. 지표와 부트스트랩
    let bs = bootstrap(&ranked, &lab, &mcfg, &cfg.bootstrap)?;

    let mut emitters_by_hour = vec![0usize; 24];
    for e in &inj.emitters {
        emitters_by_hour[TimeCtx::new(e.start_ms, s.tz_offset_minutes).hour as usize] += 1;
    }
    let by_snr = snr_levels
        .iter()
        .enumerate()
        .map(|(k, &snr_db)| SnrCount {
            snr_db,
            emitters: inj.emitters.iter().filter(|e| e.snr_index == k).count(),
            positive_tiles: lab.pos_snr.iter().filter(|&&x| x as usize == k).count(),
        })
        .collect();
    let hist = |tiles: &[&Tile]| {
        let mut h = vec![0usize; 24];
        tiles.iter().for_each(|t| h[t.hour as usize] += 1);
        h
    };
    let reference = cfg.baselines[0].name();
    let differences = cfg.baselines[1..]
        .iter()
        .zip(bs.diff_vs_first)
        .map(|(b, intervals)| DiffReport {
            baseline: b.name(),
            reference,
            intervals,
        })
        .collect();
    let baselines = cfg
        .baselines
        .iter()
        .zip(infos)
        .zip(bs.point.into_iter().zip(bs.per_baseline))
        .map(|((b, info), (point, intervals))| BaselineReport {
            name: b.name(),
            info,
            point,
            intervals,
        })
        .collect();

    let report = EvalReport {
        protocol: PROTOCOL,
        split: SplitInfo {
            train: day_range(&ctx[train.clone()]),
            gap_days: cfg.gap_days,
            eval: day_range(&ctx[eval.clone()]),
            rows_train: train.len(),
            rows_gap: p2 - p1,
            rows_eval: eval.len(),
            bins_evaluated,
            bins_excluded: n - bins_evaluated,
        },
        injection: InjectionSummary {
            emitters: inj.emitters.len(),
            dropped_overlap: inj.dropped_overlap,
            dropped_missing: inj.dropped_missing,
            emitters_by_hour,
            by_snr,
        },
        tiles: TileSummary {
            negatives: neg_tiles.len(),
            positives: pos_tiles.len(),
            partial_injected,
            skipped_low_valid: grid.skipped_low_valid,
            positives_by_hour: hist(&pos_tiles),
            negatives_by_hour: hist(&neg_tiles),
        },
        baselines,
        differences,
        config: cfg.clone(),
    };
    Ok((report, records))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::delta::metrics::BootstrapUnit;
    use crate::delta::synth::{SynthConfig, generate};
    use crate::delta::tiles::TileScore;

    pub(crate) fn small_cfg(baselines: Vec<BaselineSpec>) -> EvalConfig {
        EvalConfig {
            train_days: 7,
            gap_days: 1,
            eval_days: None,
            baselines,
            baseline_params: BaselineParams::default(),
            tiles: TileConfig {
                bins: 4,
                minutes: 30,
                min_valid_frac: 0.5,
                pos_cover: 0.5,
                score: TileScore::Mean,
            },
            inject: InjectConfig {
                per_day: 12,
                snr_db: vec![-3.0, 3.0],
                bw_bins: (4, 8),
                duration_minutes: (30, 90),
                max_missing_frac: 0.5,
                seed: 1,
            },
            fars: vec![0.01],
            pauc_max_far: 0.01,
            bootstrap: BootstrapConfig {
                replicates: 50,
                block_days: 1,
                unit: BootstrapUnit::Day,
                level: 0.95,
                seed: 1,
            },
        }
    }

    fn small_series() -> PsdSeries {
        generate(&SynthConfig {
            days: 11,
            step_minutes: 15,
            n_bins: 32,
            busy_bands: 1,
            busy_bw_bins: (6, 8),
            carriers: 1,
            intermittent_channels: 2,
            missing_segments: 2,
            ..SynthConfig::DEFAULT
        })
        .unwrap()
    }

    #[test]
    fn runs_end_to_end_with_all_baselines() {
        let s = small_series();
        let cfg = small_cfg(vec![
            BaselineSpec::B0Static,
            BaselineSpec::T1Diurnal,
            BaselineSpec::T2Recent,
        ]);
        let r = run(&s, &cfg).unwrap();
        assert_eq!(r.split.train.days, 7);
        assert_eq!(r.split.eval.days, 3);
        assert_eq!(r.split.rows_gap, 96);
        assert!(r.tiles.positives > 0 && r.tiles.negatives > 0);
        assert_eq!(r.baselines.len(), 3);
        assert_eq!(r.differences.len(), 2);
        assert_eq!(r.differences[0].reference, "b0-static");
        for b in &r.baselines {
            let a = &b.point.at_far[0];
            assert!(a.far <= 0.01 + 1e-12, "{}: realized FAR {}", b.name, a.far);
            assert!((0.0..=1.0).contains(&a.recall));
        }
        // 직렬화 가능(NaN → null)
        serde_json::to_string(&r).unwrap();
    }

    #[test]
    fn rejects_bad_protocol_settings() {
        let s = small_series();
        let mut c = small_cfg(vec![BaselineSpec::B0Static]);
        c.gap_days = 0;
        assert!(run(&s, &c).unwrap_err().contains("gap_days"));
        let mut c = small_cfg(vec![BaselineSpec::B0Static, BaselineSpec::B0Static]);
        c.gap_days = 1;
        assert!(run(&s, &c).unwrap_err().contains("twice"));
        let c = small_cfg(vec![BaselineSpec::B0Clutter]);
        assert!(run(&s, &c).unwrap_err().contains("reserved"));
        let mut c = small_cfg(vec![BaselineSpec::B0Static]);
        c.train_days = 30;
        assert!(run(&s, &c).is_err());
    }
}
