//! 지표와 일 단위 블록 부트스트랩.
//!
//! 탐지 규칙: 타일 점수 > 문턱. 목표 FAR α 의 문턱 = 음성 점수를 내림차순으로 보며
//! 오경보 비율이 α 를 넘기 직전 점수(같은 점수 묶음은 한꺼번에) → 실현 FAR ≤ α.
//! - 고정 FAR 재현율: 위 문턱에서 양성 타일 탐지 비율
//! - 부분 AUC: ROC(같은 점수 묶음은 대각선) 아래 넓이, FAR 0 ~ `pauc_max_far`. 정규화 = 넓이 / max_far
//! - 시간대별 오경보율 분산: 위 문턱에서 hour-of-day 24개 FAR 의 모분산(음성이 없는 시간대는 뺀다)
//! - SNR 별 재현율: 위 문턱에서 SNR 수준별 재현율
//!
//! 모든 지표는 타일 가중치로 계산한다(점 추정은 전부 1). 부트스트랩은 재표본을 가중치(중복 횟수)로
//! 표현해, 기준선마다 한 번 정렬한 순서를 재표본마다 O(N) 으로 다시 훑는다.
//! 일 단위 블록: 평가일을 (길이 `block_days` 인 원형 블록으로) 복원 추출한다. 같은 날 타일은 함께
//! 움직이므로 STFT 중첩·공통 바닥값·하루 안 상관이 구간에 반영된다. 기준선들은 같은 재표본을 써서
//! 차이의 구간을 짝지어 계산한다.

use super::rng::Rng;
use super::stats::quantile_sorted;
use serde::Serialize;
use std::str::FromStr;

#[derive(Debug, Clone, Serialize)]
pub struct MetricConfig {
    pub fars: Vec<f64>,
    pub pauc_max_far: f64,
    pub snr_levels: Vec<f32>,
}

impl MetricConfig {
    pub fn validate(&self) -> Result<(), String> {
        if self.fars.is_empty() || self.fars.iter().any(|&f| !(f > 0.0 && f < 1.0)) {
            return Err("FAR targets must be a non-empty list in (0, 1)".into());
        }
        if !(self.pauc_max_far > 0.0 && self.pauc_max_far <= 1.0) {
            return Err("pauc_max_far must be in (0, 1]".into());
        }
        Ok(())
    }
}

/// 기준선과 무관한 타일 속성.
#[derive(Debug, Clone, Default)]
pub struct TileLabels {
    /// 음성 타일의 평가일 순번과 hour-of-day.
    pub neg_day: Vec<u32>,
    pub neg_hour: Vec<u8>,
    /// 양성 타일의 평가일 순번과 SNR 수준 순번.
    pub pos_day: Vec<u32>,
    pub pos_snr: Vec<u32>,
    pub n_days: usize,
}

/// 한 기준선의 음성·양성 점수를 내림차순으로 정렬한 것: (점수, 양성 여부, 원래 순번).
pub struct Ranked {
    items: Vec<(f32, bool, u32)>,
    n_neg: usize,
    n_pos: usize,
}

impl Ranked {
    pub fn new(neg: &[f32], pos: &[f32]) -> Result<Self, String> {
        if neg.iter().chain(pos).any(|v| !v.is_finite()) {
            return Err("tile scores must be finite".into());
        }
        let mut items: Vec<(f32, bool, u32)> = neg
            .iter()
            .enumerate()
            .map(|(i, &s)| (s, false, i as u32))
            .chain(pos.iter().enumerate().map(|(i, &s)| (s, true, i as u32)))
            .collect();
        items.sort_by(|a, b| b.0.total_cmp(&a.0));
        Ok(Self {
            items,
            n_neg: neg.len(),
            n_pos: pos.len(),
        })
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SnrRecall {
    pub snr_db: f32,
    pub positives: f64,
    pub recall: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct AtFar {
    pub far_target: f64,
    /// 탐지 문턱(점수 > 문턱). 모든 타일을 탐지하는 경우 −∞(JSON null).
    pub threshold: f64,
    pub far: f64,
    pub recall: f64,
    /// hour-of-day 0..23 의 FAR(그 시간대 음성이 없으면 null).
    pub hourly_far: Vec<Option<f64>>,
    pub hourly_far_var: f64,
    pub recall_by_snr: Vec<SnrRecall>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Metrics {
    pub negatives: f64,
    pub positives: f64,
    pub pauc: f64,
    pub pauc_norm: f64,
    pub at_far: Vec<AtFar>,
}

impl Metrics {
    /// 부트스트랩·비교용 스칼라 목록(이름, 값).
    pub fn scalars(&self) -> Vec<(String, f64)> {
        let mut v = vec![("pauc_norm".to_string(), self.pauc_norm)];
        for a in &self.at_far {
            let f = a.far_target;
            v.push((format!("recall@far={f}"), a.recall));
            v.push((format!("hourly_far_var@far={f}"), a.hourly_far_var));
            for s in &a.recall_by_snr {
                v.push((format!("recall@far={f},snr_db={}", s.snr_db), s.recall));
            }
        }
        v
    }
}

/// ROC 선분 (x0,y0)→(x1,y1) 아래 넓이 중 x ≤ xmax 부분.
fn segment_area(x0: f64, y0: f64, x1: f64, y1: f64, xmax: f64) -> f64 {
    if x1 <= x0 || x0 >= xmax {
        return 0.0;
    }
    if x1 <= xmax {
        return (x1 - x0) * (y0 + y1) / 2.0;
    }
    let ym = y0 + (y1 - y0) * (xmax - x0) / (x1 - x0);
    (xmax - x0) * (y0 + ym) / 2.0
}

fn div(a: f64, b: f64) -> f64 {
    if b > 0.0 { a / b } else { f64::NAN }
}

#[derive(Clone)]
struct Snap {
    thr: f64,
    fp: f64,
    tp: f64,
    hour_fp: [f64; 24],
    snr_tp: Vec<f64>,
}

/// 가중치 `w_neg`·`w_pos`(타일별 중복 횟수)로 지표를 계산한다.
pub fn evaluate(
    r: &Ranked,
    lab: &TileLabels,
    w_neg: &[f64],
    w_pos: &[f64],
    cfg: &MetricConfig,
) -> Metrics {
    assert_eq!(w_neg.len(), r.n_neg);
    assert_eq!(w_pos.len(), r.n_pos);
    let n_snr = cfg.snr_levels.len();
    let wn: f64 = w_neg.iter().sum();
    let wp: f64 = w_pos.iter().sum();
    let mut hour_tot = [0f64; 24];
    for (&w, &h) in w_neg.iter().zip(&lab.neg_hour) {
        hour_tot[h as usize] += w;
    }
    let mut snr_tot = vec![0f64; n_snr];
    for (&w, &k) in w_pos.iter().zip(&lab.pos_snr) {
        snr_tot[k as usize] += w;
    }
    let mut order: Vec<usize> = (0..cfg.fars.len()).collect();
    order.sort_by(|&a, &b| cfg.fars[a].total_cmp(&cfg.fars[b]));
    let mut snaps: Vec<Option<Snap>> = vec![None; cfg.fars.len()];
    let mut next = 0;
    let (mut fp, mut tp) = (0f64, 0f64);
    let mut hour_fp = [0f64; 24];
    let mut snr_tp = vec![0f64; n_snr];
    let (mut x0, mut y0, mut area) = (0f64, 0f64, 0f64);
    let items = &r.items;
    let mut i = 0;
    while i < items.len() {
        let s = items[i].0;
        let mut j = i;
        let (mut gfp, mut gtp) = (0f64, 0f64);
        while j < items.len() && items[j].0 == s {
            let (_, pos, idx) = items[j];
            if pos {
                gtp += w_pos[idx as usize];
            } else {
                gfp += w_neg[idx as usize];
            }
            j += 1;
        }
        // 이 묶음을 더하면 목표 FAR 를 넘는가 → 문턱은 이 점수(탐지는 점수 > 문턱)
        while next < order.len() && fp + gfp > cfg.fars[order[next]] * wn {
            snaps[order[next]] = Some(Snap {
                thr: s as f64,
                fp,
                tp,
                hour_fp,
                snr_tp: snr_tp.clone(),
            });
            next += 1;
        }
        for &(_, pos, idx) in &items[i..j] {
            let idx = idx as usize;
            if pos {
                snr_tp[lab.pos_snr[idx] as usize] += w_pos[idx];
            } else {
                hour_fp[lab.neg_hour[idx] as usize] += w_neg[idx];
            }
        }
        fp += gfp;
        tp += gtp;
        if wn > 0.0 && wp > 0.0 {
            let (x1, y1) = (fp / wn, tp / wp);
            area += segment_area(x0, y0, x1, y1, cfg.pauc_max_far);
            (x0, y0) = (x1, y1);
        }
        i = j;
    }
    let all = Snap {
        thr: f64::NEG_INFINITY,
        fp,
        tp,
        hour_fp,
        snr_tp,
    };
    let at_far = cfg
        .fars
        .iter()
        .zip(snaps)
        .map(|(&far_target, snap)| {
            let sn = snap.unwrap_or_else(|| all.clone());
            let hourly_far: Vec<Option<f64>> = (0..24)
                .map(|h| (hour_tot[h] > 0.0).then(|| sn.hour_fp[h] / hour_tot[h]))
                .collect();
            let defined: Vec<f64> = hourly_far.iter().flatten().copied().collect();
            let hourly_far_var = if defined.is_empty() {
                f64::NAN
            } else {
                let m = defined.iter().sum::<f64>() / defined.len() as f64;
                defined.iter().map(|x| (x - m) * (x - m)).sum::<f64>() / defined.len() as f64
            };
            AtFar {
                far_target,
                threshold: sn.thr,
                far: div(sn.fp, wn),
                recall: div(sn.tp, wp),
                hourly_far,
                hourly_far_var,
                recall_by_snr: cfg
                    .snr_levels
                    .iter()
                    .enumerate()
                    .map(|(k, &snr_db)| SnrRecall {
                        snr_db,
                        positives: snr_tot[k],
                        recall: div(sn.snr_tp[k], snr_tot[k]),
                    })
                    .collect(),
            }
        })
        .collect();
    let pauc = if wn > 0.0 && wp > 0.0 { area } else { f64::NAN };
    Metrics {
        negatives: wn,
        positives: wp,
        pauc,
        pauc_norm: pauc / cfg.pauc_max_far,
        at_far,
    }
}

/// 가중치 1 로 점 추정.
pub fn point(r: &Ranked, lab: &TileLabels, cfg: &MetricConfig) -> Metrics {
    evaluate(r, lab, &vec![1.0; r.n_neg], &vec![1.0; r.n_pos], cfg)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum BootstrapUnit {
    /// 평가일(또는 `block_days` 일 블록) 단위 재표본(기본, 의존성 반영).
    Day,
    /// 타일 독립 가정 재표본(음성·양성 따로). 의존성을 무시하므로 비교 진단용이다.
    Tile,
}

impl FromStr for BootstrapUnit {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "day" => Ok(Self::Day),
            "tile" => Ok(Self::Tile),
            _ => Err(format!(
                "unknown bootstrap unit {s:?} (expected day or tile)"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct BootstrapConfig {
    pub replicates: usize,
    pub block_days: usize,
    pub unit: BootstrapUnit,
    /// 신뢰수준(예: 0.95). 백분위 구간.
    pub level: f64,
    pub seed: u64,
}

impl BootstrapConfig {
    pub fn validate(&self) -> Result<(), String> {
        if self.replicates == 0 {
            return Err("bootstrap replicates must be >= 1".into());
        }
        if self.block_days == 0 {
            return Err("block_days must be >= 1".into());
        }
        if !(self.level > 0.0 && self.level < 1.0) {
            return Err("confidence level must be in (0, 1)".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Interval {
    pub metric: String,
    pub estimate: f64,
    pub lo: f64,
    pub hi: f64,
    /// 값이 정의된(NaN 이 아닌) 재표본 수.
    pub n_valid: usize,
    /// 차이 구간에만: 구간이 0 을 포함하는가.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contains_zero: Option<bool>,
}

#[derive(Debug, Clone)]
pub struct BootstrapResult {
    pub point: Vec<Metrics>,
    pub per_baseline: Vec<Vec<Interval>>,
    /// 기준선 k(≥1) − 기준선 0 의 차이 구간. 인덱스 k−1.
    pub diff_vs_first: Vec<Vec<Interval>>,
}

fn interval(metric: &str, estimate: f64, reps: &mut Vec<f64>, level: f64, diff: bool) -> Interval {
    reps.retain(|v| !v.is_nan());
    reps.sort_by(f64::total_cmp);
    let a = (1.0 - level) / 2.0;
    let (lo, hi) = (quantile_sorted(reps, a), quantile_sorted(reps, 1.0 - a));
    Interval {
        metric: metric.to_string(),
        estimate,
        lo,
        hi,
        n_valid: reps.len(),
        contains_zero: diff.then_some(lo <= 0.0 && 0.0 <= hi),
    }
}

/// 기준선 여러 개를 같은 재표본으로 부트스트랩한다(점 추정 포함).
pub fn bootstrap(
    ranked: &[Ranked],
    lab: &TileLabels,
    mcfg: &MetricConfig,
    bcfg: &BootstrapConfig,
) -> Result<BootstrapResult, String> {
    mcfg.validate()?;
    bcfg.validate()?;
    if ranked.is_empty() {
        return Err("no baselines to bootstrap".into());
    }
    let (n_neg, n_pos) = (lab.neg_day.len(), lab.pos_day.len());
    if ranked.iter().any(|r| r.n_neg != n_neg || r.n_pos != n_pos) {
        return Err("baselines must be scored on the same tiles".into());
    }
    if bcfg.unit == BootstrapUnit::Day && lab.n_days == 0 {
        return Err("no evaluation days".into());
    }
    let point: Vec<Metrics> = ranked.iter().map(|r| self::point(r, lab, mcfg)).collect();
    let names: Vec<String> = point[0].scalars().into_iter().map(|p| p.0).collect();
    // reps[기준선][지표][재표본]
    let mut reps = vec![vec![Vec::with_capacity(bcfg.replicates); names.len()]; ranked.len()];
    let mut rng = Rng::stream(bcfg.seed, "bootstrap");
    let mut day_w = vec![0f64; lab.n_days];
    let mut w_neg = vec![0f64; n_neg];
    let mut w_pos = vec![0f64; n_pos];
    for _ in 0..bcfg.replicates {
        match bcfg.unit {
            BootstrapUnit::Day => {
                day_w.fill(0.0);
                let mut drawn = 0;
                while drawn < lab.n_days {
                    let start = rng.below(lab.n_days);
                    for k in 0..bcfg.block_days.min(lab.n_days - drawn) {
                        day_w[(start + k) % lab.n_days] += 1.0;
                    }
                    drawn += bcfg.block_days;
                }
                for (w, &d) in w_neg.iter_mut().zip(&lab.neg_day) {
                    *w = day_w[d as usize];
                }
                for (w, &d) in w_pos.iter_mut().zip(&lab.pos_day) {
                    *w = day_w[d as usize];
                }
            }
            BootstrapUnit::Tile => {
                w_neg.fill(0.0);
                w_pos.fill(0.0);
                for _ in 0..n_neg {
                    w_neg[rng.below(n_neg)] += 1.0;
                }
                for _ in 0..n_pos {
                    w_pos[rng.below(n_pos)] += 1.0;
                }
            }
        }
        for (k, r) in ranked.iter().enumerate() {
            for (m, (_, v)) in evaluate(r, lab, &w_neg, &w_pos, mcfg)
                .scalars()
                .into_iter()
                .enumerate()
            {
                reps[k][m].push(v);
            }
        }
    }
    let point_vals: Vec<Vec<f64>> = point
        .iter()
        .map(|p| p.scalars().into_iter().map(|x| x.1).collect())
        .collect();
    let mut diff_vs_first = Vec::new();
    for k in 1..ranked.len() {
        let mut row = Vec::new();
        for (m, name) in names.iter().enumerate() {
            let mut d: Vec<f64> = reps[k][m]
                .iter()
                .zip(&reps[0][m])
                .map(|(a, b)| a - b)
                .collect();
            let est = point_vals[k][m] - point_vals[0][m];
            row.push(interval(name, est, &mut d, bcfg.level, true));
        }
        diff_vs_first.push(row);
    }
    let per_baseline = reps
        .iter_mut()
        .zip(&point_vals)
        .map(|(rk, pv)| {
            rk.iter_mut()
                .zip(&names)
                .zip(pv)
                .map(|((r, name), &est)| interval(name, est, r, bcfg.level, false))
                .collect()
        })
        .collect();
    Ok(BootstrapResult {
        point,
        per_baseline,
        diff_vs_first,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(fars: Vec<f64>) -> MetricConfig {
        MetricConfig {
            fars,
            pauc_max_far: 0.5,
            snr_levels: vec![0.0, 10.0],
        }
    }

    fn labels(n_neg: usize, n_pos: usize) -> TileLabels {
        TileLabels {
            neg_day: vec![0; n_neg],
            neg_hour: (0..n_neg).map(|i| (i % 24) as u8).collect(),
            pos_day: vec![0; n_pos],
            pos_snr: (0..n_pos).map(|i| (i % 2) as u32).collect(),
            n_days: 1,
        }
    }

    #[test]
    fn threshold_recall_and_pauc_by_hand() {
        // 음성 10개 점수 0..9, 양성 4개 [9.5, 8.5, 5.5, 1.5]
        let neg: Vec<f32> = (0..10).map(|i| i as f32).collect();
        let pos = [9.5f32, 8.5, 5.5, 1.5];
        let r = Ranked::new(&neg, &pos).unwrap();
        let m = point(&r, &labels(10, 4), &cfg(vec![0.1, 0.3]));
        // FAR 0.1: 음성 1개(9)까지 허용 → 문턱 8 → 양성 9.5, 8.5 탐지 → 재현율 0.5
        let a = &m.at_far[0];
        assert_eq!((a.threshold, a.far, a.recall), (8.0, 0.1, 0.5));
        // FAR 0.3: 음성 9,8,7 → 문턱 6 → 재현율 0.5
        let b = &m.at_far[1];
        assert_eq!((b.threshold, b.far, b.recall), (6.0, 0.3, 0.5));
        // ROC: (0,.25) (.1,.25) (.1,.5) (.2,.5) … (.4,.5) (.4,.75) (.5,.75) …
        // 넓이(0~0.5) = .1·.25 + .3·.5 + .1·.75 = 0.25 → 정규화 0.5
        assert!((m.pauc - 0.25).abs() < 1e-12, "{}", m.pauc);
        assert!((m.pauc_norm - 0.5).abs() < 1e-12);
        // SNR 별(양성 순번 짝수 = 0 dB: 9.5, 5.5 / 홀수 = 10 dB: 8.5, 1.5)
        assert_eq!(a.recall_by_snr[0].recall, 0.5);
        assert_eq!(a.recall_by_snr[1].recall, 0.5);
    }

    #[test]
    fn ties_are_handled_as_groups() {
        // 모든 점수가 같음 → 문턱을 넘는 타일이 없다(FAR 0, 재현율 0), ROC 는 대각선
        let r = Ranked::new(&[1.0; 4], &[1.0; 4]).unwrap();
        let m = point(&r, &labels(4, 4), &cfg(vec![0.25]));
        assert_eq!((m.at_far[0].far, m.at_far[0].recall), (0.0, 0.0));
        // 대각선 아래 0~0.5 넓이 = 0.125
        assert!((m.pauc - 0.125).abs() < 1e-12);
        // 완전 분리 → 정규화 pAUC 1, 고정 FAR 재현율 1
        let r = Ranked::new(&[0.0, 1.0, 2.0, 3.0], &[5.0, 6.0]).unwrap();
        let m = point(&r, &labels(4, 2), &cfg(vec![0.25]));
        assert!((m.pauc_norm - 1.0).abs() < 1e-12);
        assert_eq!(m.at_far[0].recall, 1.0);
    }

    #[test]
    fn hourly_far_variance() {
        // 시간대 0: 음성 [10, 0], 시간대 1: [0, 0] → FAR 0.25 문턱에서 시간대 0 만 오경보
        let neg = [10.0f32, 0.0, 0.0, 0.0];
        let lab = TileLabels {
            neg_day: vec![0; 4],
            neg_hour: vec![0, 0, 1, 1],
            pos_day: vec![0],
            pos_snr: vec![0],
            n_days: 1,
        };
        let r = Ranked::new(&neg, &[20.0]).unwrap();
        let m = point(&r, &lab, &cfg(vec![0.25]));
        let a = &m.at_far[0];
        assert_eq!(a.hourly_far[0], Some(0.5));
        assert_eq!(a.hourly_far[1], Some(0.0));
        assert_eq!(a.hourly_far[2], None);
        // 모분산 of [0.5, 0] = 0.0625
        assert!((a.hourly_far_var - 0.0625).abs() < 1e-12);
    }

    /// 날마다 공통 이동(하루 안 상관)이 있는 음성·양성 점수.
    fn correlated(
        days: usize,
        per_day: usize,
        shift_sd: f64,
        seed: u64,
    ) -> (Vec<f32>, Vec<f32>, TileLabels) {
        let mut rng = Rng::new(seed);
        let (mut neg, mut pos) = (Vec::new(), Vec::new());
        let mut lab = TileLabels {
            n_days: days,
            ..Default::default()
        };
        for d in 0..days {
            let shift = shift_sd * rng.normal();
            for i in 0..per_day {
                neg.push((shift + rng.normal()) as f32);
                lab.neg_day.push(d as u32);
                lab.neg_hour.push((i % 24) as u8);
            }
            for i in 0..per_day / 10 {
                pos.push((shift + 2.0 + rng.normal()) as f32);
                lab.pos_day.push(d as u32);
                lab.pos_snr.push((i % 2) as u32);
            }
        }
        (neg, pos, lab)
    }

    #[test]
    fn bootstrap_is_deterministic_and_pairs_identical_baselines() {
        let (neg, pos, lab) = correlated(10, 200, 0.5, 1);
        let ranked = vec![
            Ranked::new(&neg, &pos).unwrap(),
            Ranked::new(&neg, &pos).unwrap(),
        ];
        let mc = MetricConfig {
            fars: vec![0.01],
            pauc_max_far: 0.01,
            snr_levels: vec![0.0, 10.0],
        };
        let bc = BootstrapConfig {
            replicates: 200,
            block_days: 1,
            unit: BootstrapUnit::Day,
            level: 0.95,
            seed: 9,
        };
        let a = bootstrap(&ranked, &lab, &mc, &bc).unwrap();
        let b = bootstrap(&ranked, &lab, &mc, &bc).unwrap();
        assert_eq!(a.per_baseline[0][1].lo, b.per_baseline[0][1].lo);
        // 같은 점수 → 차이 구간은 정확히 0
        for iv in &a.diff_vs_first[0] {
            assert_eq!(
                (iv.lo, iv.hi, iv.estimate),
                (0.0, 0.0, 0.0),
                "{}",
                iv.metric
            );
            assert_eq!(iv.contains_zero, Some(true));
        }
        // 점 추정은 구간 안에 있다(이 데이터에서)
        for iv in &a.per_baseline[0] {
            assert!(iv.lo <= iv.estimate && iv.estimate <= iv.hi, "{iv:?}");
        }
    }

    #[test]
    fn day_blocks_widen_intervals_under_within_day_correlation() {
        // 하루 안 공통 이동이 크면 일 단위 블록 구간이 타일 독립 구간보다 넓어야 한다
        let (neg, pos, lab) = correlated(20, 300, 1.0, 2);
        let ranked = vec![Ranked::new(&neg, &pos).unwrap()];
        let mc = MetricConfig {
            fars: vec![0.05],
            pauc_max_far: 0.05,
            snr_levels: vec![0.0, 10.0],
        };
        let width = |unit| {
            let bc = BootstrapConfig {
                replicates: 400,
                block_days: 1,
                unit,
                level: 0.95,
                seed: 4,
            };
            let r = bootstrap(&ranked, &lab, &mc, &bc).unwrap();
            let iv = r.per_baseline[0]
                .iter()
                .find(|i| i.metric == "recall@far=0.05")
                .unwrap()
                .clone();
            iv.hi - iv.lo
        };
        let (wd, wt) = (width(BootstrapUnit::Day), width(BootstrapUnit::Tile));
        assert!(wd > 1.5 * wt, "day-block width {wd} vs tile-iid width {wt}");
    }
}
