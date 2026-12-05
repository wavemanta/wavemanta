//! 기준선(위치·척도, dB): B0-static, T1-diurnal, T2-recent. B0-clutter 는 자리만 둔다.
//!
//! 모든 기준선은 같은 인터페이스를 쓴다: 학습 구간으로 `fit` 한 뒤, 학습 끝 이후 행을
//! 시간 순으로 `step` 에 넣는다. `step` 은 그 행을 보기 전 상태로 위치·척도를 낸다(인과적).
//! 고정 기준선은 `step` 에서 상태를 바꾸지 않고, 온라인 기준선(T2)은 그 행을 반영한다.
//!
//! 척도는 1.4826·MAD(강건 표준편차)이며 `min_scale_db` 아래로 내려가지 않는다.
//! 학습 표본이 `min_samples` 보다 적은 bin 은 모든 기준선에서 평가에서 뺀다(`trained_bins`).

use super::series::{PsdSeries, TimeCtx};
use super::stats::{median_mad, robust_scale, weighted_median};
use serde::{Serialize, Serializer};
use std::collections::VecDeque;
use std::ops::Range;
use std::str::FromStr;

pub trait Baseline {
    fn name(&self) -> &'static str;
    /// 학습 행 범위(시간 순)로 적합한다.
    fn fit(&mut self, s: &PsdSeries, ctx: &[TimeCtx], train: Range<usize>) -> Result<(), String>;
    /// 학습 끝 이후 행을 시간 순으로 하나씩 넣는다. 이 행을 반영하기 전 상태로
    /// bin 별 위치·척도(dB)를 `loc`·`scale` 에 쓰고(추정 불가면 NaN), 온라인 기준선이면 이 행을 반영한다.
    /// `row_db` 의 결측 칸은 NaN.
    fn step(&mut self, ctx: &TimeCtx, row_db: &[f32], loc: &mut [f32], scale: &mut [f32]);
    fn clone_box(&self) -> Box<dyn Baseline>;
    /// 보고용 진단 정보(대체 추정 횟수 등).
    fn info(&self) -> serde_json::Value {
        serde_json::Value::Null
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct BaselineParams {
    /// 척도 하한(dB). 수치 보호용이다(0 나눗셈 방지).
    pub min_scale_db: f32,
    /// 위치·척도를 추정하는 데 필요한 최소 유효 표본 수(B0 bin, T1 칸, T2 창 공통).
    pub min_samples: usize,
    /// T1: 평일과 주말(토·일)을 나눈다.
    pub t1_split_weekend: bool,
    /// T2: 지수 가중 반감기(시간).
    pub t2_half_life_hours: f64,
    /// T2: 창 길이(시간). 이보다 오래된 관측은 버린다.
    pub t2_window_hours: f64,
    /// T2: z ≥ 이 값인 관측은 갱신에서 뺀다(None 이면 모두 반영).
    pub t2_exclude_z: Option<f32>,
}

impl Default for BaselineParams {
    fn default() -> Self {
        Self {
            min_scale_db: 0.1,
            min_samples: 8,
            t1_split_weekend: true,
            t2_half_life_hours: 2.0,
            t2_window_hours: 6.0,
            t2_exclude_z: None,
        }
    }
}

impl BaselineParams {
    pub fn validate(&self) -> Result<(), String> {
        if !(self.min_scale_db.is_finite() && self.min_scale_db > 0.0) {
            return Err("min_scale_db must be a positive number".into());
        }
        if self.min_samples == 0 {
            return Err("min_samples must be >= 1".into());
        }
        if !(self.t2_half_life_hours.is_finite() && self.t2_half_life_hours > 0.0) {
            return Err("t2_half_life_hours must be > 0".into());
        }
        if !(self.t2_window_hours.is_finite() && self.t2_window_hours > 0.0) {
            return Err("t2_window_hours must be > 0".into());
        }
        if let Some(z) = self.t2_exclude_z
            && !z.is_finite()
        {
            return Err("t2_exclude_z must be finite".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BaselineSpec {
    B0Static,
    /// VectorWarp 식 고정 클러터 맵. 정의는 V0.3 사전 등록 문서에서 확정한다(아직 미구현).
    B0Clutter,
    T1Diurnal,
    T2Recent,
}

impl BaselineSpec {
    pub fn name(self) -> &'static str {
        match self {
            Self::B0Static => "b0-static",
            Self::B0Clutter => "b0-clutter",
            Self::T1Diurnal => "t1-diurnal",
            Self::T2Recent => "t2-recent",
        }
    }

    pub fn build(self, p: &BaselineParams) -> Result<Box<dyn Baseline>, String> {
        p.validate()?;
        Ok(match self {
            Self::B0Static => Box::new(StaticBaseline::new(*p)),
            Self::T1Diurnal => Box::new(DiurnalBaseline::new(*p)),
            Self::T2Recent => Box::new(RecentBaseline::new(*p)),
            // 정의가 확정되면 `Baseline` 을 구현한 타입을 여기서 만든다.
            Self::B0Clutter => {
                return Err(
                    "b0-clutter is reserved: its definition is pending the V0.3 pre-registration"
                        .into(),
                );
            }
        })
    }
}

impl FromStr for BaselineSpec {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "b0-static" => Ok(Self::B0Static),
            "b0-clutter" => Ok(Self::B0Clutter),
            "t1-diurnal" => Ok(Self::T1Diurnal),
            "t2-recent" => Ok(Self::T2Recent),
            _ => Err(format!(
                "unknown baseline {s:?} (expected b0-static, b0-clutter, t1-diurnal, t2-recent)"
            )),
        }
    }
}

impl Serialize for BaselineSpec {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.name())
    }
}

/// 학습 구간에서 유효 표본이 `min_samples` 이상인 bin.
pub fn trained_bins(s: &PsdSeries, train: Range<usize>, min_samples: usize) -> Vec<bool> {
    let n = s.n_bins;
    let mut count = vec![0usize; n];
    for r in train {
        for (c, v) in count.iter_mut().zip(s.row(r)) {
            *c += !v.is_nan() as usize;
        }
    }
    count.into_iter().map(|c| c >= min_samples).collect()
}

/// 학습 행의 bin `b` 유효 값들을 `out` 에 모은다.
fn column(s: &PsdSeries, train: &Range<usize>, b: usize, out: &mut Vec<f32>) {
    out.clear();
    out.extend(
        train
            .clone()
            .map(|r| s.db[r * s.n_bins + b])
            .filter(|v| !v.is_nan()),
    );
}

/// 표본에서 (위치, 척도). 표본이 부족하면 None. `v` 를 바꾼다.
fn estimate(v: &mut [f32], p: &BaselineParams) -> Option<(f32, f32)> {
    if v.len() < p.min_samples {
        return None;
    }
    median_mad(v).map(|(m, mad)| (m, robust_scale(mad, p.min_scale_db)))
}

/// bin 별 학습 구간 중앙값·척도. 표본이 부족한 bin 은 NaN.
fn fit_static(s: &PsdSeries, train: &Range<usize>, p: &BaselineParams) -> (Vec<f32>, Vec<f32>) {
    let mut loc = vec![f32::NAN; s.n_bins];
    let mut scale = vec![f32::NAN; s.n_bins];
    let mut col = Vec::with_capacity(train.len());
    for b in 0..s.n_bins {
        column(s, train, b, &mut col);
        if let Some((m, sc)) = estimate(&mut col, p) {
            loc[b] = m;
            scale[b] = sc;
        }
    }
    (loc, scale)
}

fn check_train(s: &PsdSeries, ctx: &[TimeCtx], train: &Range<usize>) -> Result<(), String> {
    if ctx.len() != s.n_rows() || train.end > s.n_rows() || train.is_empty() {
        return Err("training range is empty or out of bounds".into());
    }
    Ok(())
}

/// B0-static: 학습 구간 bin 별 중앙값·MAD.
#[derive(Clone)]
pub struct StaticBaseline {
    p: BaselineParams,
    loc: Vec<f32>,
    scale: Vec<f32>,
}

impl StaticBaseline {
    pub fn new(p: BaselineParams) -> Self {
        Self {
            p,
            loc: Vec::new(),
            scale: Vec::new(),
        }
    }
}

impl Baseline for StaticBaseline {
    fn name(&self) -> &'static str {
        BaselineSpec::B0Static.name()
    }

    fn fit(&mut self, s: &PsdSeries, ctx: &[TimeCtx], train: Range<usize>) -> Result<(), String> {
        check_train(s, ctx, &train)?;
        (self.loc, self.scale) = fit_static(s, &train, &self.p);
        Ok(())
    }

    fn step(&mut self, _: &TimeCtx, _: &[f32], loc: &mut [f32], scale: &mut [f32]) {
        loc.copy_from_slice(&self.loc);
        scale.copy_from_slice(&self.scale);
    }

    fn clone_box(&self) -> Box<dyn Baseline> {
        Box::new(self.clone())
    }
}

/// 칸 수: 2(평일/주말) × 24(hour-of-day).
const DIURNAL_CELLS: usize = 48;

/// T1-diurnal: bin × hour-of-day(평일/주말) 칸별 중앙값·MAD.
/// 칸 표본이 부족하면 같은 시간대의 평일+주말 합침 → 그래도 부족하면 B0-static 값으로 대체한다.
#[derive(Clone)]
pub struct DiurnalBaseline {
    p: BaselineParams,
    n_bins: usize,
    /// [칸 × bin]
    loc: Vec<f32>,
    scale: Vec<f32>,
    /// 사용 칸(bin 단위) 출처: [자기 칸, 시간대 합침, 정적 대체]
    sources: [usize; 3],
}

impl DiurnalBaseline {
    pub fn new(p: BaselineParams) -> Self {
        Self {
            p,
            n_bins: 0,
            loc: Vec::new(),
            scale: Vec::new(),
            sources: [0; 3],
        }
    }

    fn cell(&self, c: &TimeCtx) -> usize {
        let daytype = (self.p.t1_split_weekend && c.weekend()) as usize;
        daytype * 24 + c.hour as usize
    }
}

impl Baseline for DiurnalBaseline {
    fn name(&self) -> &'static str {
        BaselineSpec::T1Diurnal.name()
    }

    fn fit(&mut self, s: &PsdSeries, ctx: &[TimeCtx], train: Range<usize>) -> Result<(), String> {
        check_train(s, ctx, &train)?;
        let n = s.n_bins;
        let (sloc, sscale) = fit_static(s, &train, &self.p);
        self.n_bins = n;
        self.loc = vec![f32::NAN; DIURNAL_CELLS * n];
        self.scale = vec![f32::NAN; DIURNAL_CELLS * n];
        self.sources = [0; 3];
        let cells_used = if self.p.t1_split_weekend { 48 } else { 24 };
        let cell_of: Vec<usize> = train.clone().map(|r| self.cell(&ctx[r])).collect();
        let mut buckets: Vec<Vec<f32>> = vec![Vec::new(); DIURNAL_CELLS];
        let mut scratch = Vec::new();
        for b in 0..n {
            buckets.iter_mut().for_each(Vec::clear);
            for (r, &c) in train.clone().zip(&cell_of) {
                let v = s.db[r * n + b];
                if !v.is_nan() {
                    buckets[c].push(v);
                }
            }
            for c in 0..cells_used {
                scratch.clear();
                scratch.extend_from_slice(&buckets[c]);
                let est = if let Some(e) = estimate(&mut scratch, &self.p) {
                    self.sources[0] += 1;
                    e
                } else {
                    let h = c % 24;
                    scratch.clear();
                    scratch.extend_from_slice(&buckets[h]);
                    if self.p.t1_split_weekend {
                        scratch.extend_from_slice(&buckets[24 + h]);
                    }
                    if let Some(e) = estimate(&mut scratch, &self.p) {
                        self.sources[1] += 1;
                        e
                    } else {
                        self.sources[2] += 1;
                        (sloc[b], sscale[b])
                    }
                };
                self.loc[c * n + b] = est.0;
                self.scale[c * n + b] = est.1;
            }
        }
        Ok(())
    }

    fn step(&mut self, ctx: &TimeCtx, _: &[f32], loc: &mut [f32], scale: &mut [f32]) {
        let n = self.n_bins;
        let c = self.cell(ctx);
        loc.copy_from_slice(&self.loc[c * n..(c + 1) * n]);
        scale.copy_from_slice(&self.scale[c * n..(c + 1) * n]);
    }

    fn clone_box(&self) -> Box<dyn Baseline> {
        Box::new(self.clone())
    }

    fn info(&self) -> serde_json::Value {
        serde_json::json!({
            "cells_own": self.sources[0],
            "cells_pooled_hour": self.sources[1],
            "cells_static_fallback": self.sources[2],
        })
    }
}

/// T2-recent: bin 별 지수 가중 이동 중앙값·MAD.
/// 가중치 w = 2^(−Δt / 반감기), Δt 는 현재 행과 관측의 시간 차. 창보다 오래된 관측은 버린다.
/// 창의 표본이 부족하면(학습 직후 결측 구간 등) 학습 구간의 B0-static 값으로 대체한다.
/// 학습 구간을 시간 순으로 훑어 상태를 데운 뒤, 학습 끝 이후의 모든 행(간격·평가)을 반영한다.
#[derive(Clone)]
pub struct RecentBaseline {
    p: BaselineParams,
    half_life_ms: f64,
    window_ms: i64,
    static_loc: Vec<f32>,
    static_scale: Vec<f32>,
    buf: Vec<VecDeque<(i64, f32)>>,
    scratch: Vec<(f32, f64)>,
    n_estimates: u64,
    n_fallback: u64,
    n_excluded: u64,
}

impl RecentBaseline {
    pub fn new(p: BaselineParams) -> Self {
        Self {
            p,
            half_life_ms: p.t2_half_life_hours * 3_600_000.0,
            window_ms: (p.t2_window_hours * 3_600_000.0).round() as i64,
            static_loc: Vec::new(),
            static_scale: Vec::new(),
            buf: Vec::new(),
            scratch: Vec::new(),
            n_estimates: 0,
            n_fallback: 0,
            n_excluded: 0,
        }
    }
}

impl Baseline for RecentBaseline {
    fn name(&self) -> &'static str {
        BaselineSpec::T2Recent.name()
    }

    fn fit(&mut self, s: &PsdSeries, ctx: &[TimeCtx], train: Range<usize>) -> Result<(), String> {
        check_train(s, ctx, &train)?;
        let n = s.n_bins;
        (self.static_loc, self.static_scale) = fit_static(s, &train, &self.p);
        self.buf = vec![VecDeque::new(); n];
        let (mut loc, mut scale) = (vec![0f32; n], vec![0f32; n]);
        for r in train {
            self.step(&ctx[r], s.row(r), &mut loc, &mut scale);
        }
        // 진단 횟수는 학습 이후만 센다.
        (self.n_estimates, self.n_fallback, self.n_excluded) = (0, 0, 0);
        Ok(())
    }

    fn step(&mut self, ctx: &TimeCtx, row: &[f32], loc: &mut [f32], scale: &mut [f32]) {
        let Self {
            p,
            half_life_ms,
            window_ms,
            static_loc,
            static_scale,
            buf,
            scratch,
            n_estimates,
            n_fallback,
            n_excluded,
        } = self;
        let oldest = ctx.t_ms - *window_ms;
        for (b, q) in buf.iter_mut().enumerate() {
            while q.front().is_some_and(|&(t, _)| t < oldest) {
                q.pop_front();
            }
            *n_estimates += 1;
            let (l, sc) = if q.len() >= p.min_samples {
                scratch.clear();
                scratch.extend(
                    q.iter()
                        .map(|&(t, v)| (v, 0.5f64.powf((ctx.t_ms - t) as f64 / *half_life_ms))),
                );
                let m = weighted_median(scratch).expect("non-empty window");
                for e in scratch.iter_mut() {
                    e.0 = (e.0 - m).abs();
                }
                let mad = weighted_median(scratch).expect("non-empty window");
                (m, robust_scale(mad, p.min_scale_db))
            } else {
                *n_fallback += 1;
                (static_loc[b], static_scale[b])
            };
            loc[b] = l;
            scale[b] = sc;
            let x = row[b];
            if x.is_nan() {
                continue;
            }
            if let Some(zc) = p.t2_exclude_z
                && l.is_finite()
                && (x - l) / sc >= zc
            {
                *n_excluded += 1;
                continue;
            }
            q.push_back((ctx.t_ms, x));
        }
    }

    fn clone_box(&self) -> Box<dyn Baseline> {
        Box::new(self.clone())
    }

    fn info(&self) -> serde_json::Value {
        serde_json::json!({
            "estimates": self.n_estimates,
            "static_fallbacks": self.n_fallback,
            "excluded_from_update": self.n_excluded,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::delta::series::{MS_PER_HOUR, day_start_ms};

    /// bin 1개, 시간당 4행, `days` 일. 값은 f(행 번호, 시각).
    fn series(days: i64, f: impl Fn(usize, &TimeCtx) -> f32) -> (PsdSeries, Vec<TimeCtx>) {
        let d0 = 20_458; // 2026-01-05 월요일
        let ts: Vec<i64> = (0..days * 96)
            .map(|k| day_start_ms(d0, 0) + k * MS_PER_HOUR / 4)
            .collect();
        let ctx: Vec<TimeCtx> = ts.iter().map(|&t| TimeCtx::new(t, 0)).collect();
        let db = ctx.iter().enumerate().map(|(r, c)| f(r, c)).collect();
        let s = PsdSeries {
            n_bins: 1,
            freq_start_hz: 0.0,
            freq_step_hz: 1.0,
            tz_offset_minutes: 0,
            quantity: None,
            source: serde_json::Value::Null,
            timestamps_ms: ts,
            db,
        };
        (s, ctx)
    }

    fn predict(b: &mut dyn Baseline, c: &TimeCtx) -> (f32, f32) {
        let (mut l, mut s) = ([0f32], [0f32]);
        b.step(c, &[f32::NAN], &mut l, &mut s);
        (l[0], s[0])
    }

    #[test]
    fn static_median_and_mad() {
        // 값 순환 [0, 1, 2, 3, 10] → 중앙값 2, |x−2| = [2,1,0,1,8] → MAD 1
        let (s, ctx) = series(1, |r, _| [0.0, 1.0, 2.0, 3.0, 10.0][r % 5]);
        let p = BaselineParams::default();
        let mut b = BaselineSpec::B0Static.build(&p).unwrap();
        b.fit(&s, &ctx, 0..95).unwrap(); // 95 = 5의 배수
        let (l, sc) = predict(b.as_mut(), &ctx[0]);
        assert_eq!(l, 2.0);
        assert!((sc - 1.4826).abs() < 1e-6);
        // 표본 부족 bin → 평가에서 제외
        assert_eq!(trained_bins(&s, 0..7, 8), vec![false]);
        assert_eq!(trained_bins(&s, 0..8, 8), vec![true]);
        let mut few = BaselineSpec::B0Static.build(&p).unwrap();
        few.fit(&s, &ctx, 0..7).unwrap();
        assert!(predict(few.as_mut(), &ctx[0]).0.is_nan());
    }

    #[test]
    fn diurnal_per_hour_and_weekend() {
        // 평일: 시각 h 에서 값 h, 주말: 100 + h. 칸 안에서 값이 같으니 척도는 하한.
        let f = |_: usize, c: &TimeCtx| c.hour as f32 + if c.weekend() { 100.0 } else { 0.0 };
        let (s, ctx) = series(14, f);
        let p = BaselineParams::default();
        let mut b = BaselineSpec::T1Diurnal.build(&p).unwrap();
        b.fit(&s, &ctx, 0..s.n_rows()).unwrap();
        for c in [&ctx[7 * 4], &ctx[5 * 96 + 13 * 4]] {
            let (l, sc) = predict(b.as_mut(), c);
            assert_eq!(l, f(0, c));
            assert_eq!(sc, p.min_scale_db);
        }
        assert_eq!(b.info()["cells_own"], 48);
        // 평일/주말을 나누지 않으면 같은 시각의 평일 10일 + 주말 4일 → 중앙값은 평일 값
        let mut nb = BaselineSpec::T1Diurnal
            .build(&BaselineParams {
                t1_split_weekend: false,
                ..p
            })
            .unwrap();
        nb.fit(&s, &ctx, 0..s.n_rows()).unwrap();
        assert_eq!(predict(nb.as_mut(), &ctx[5 * 96 + 13 * 4]).0, 13.0);
    }

    #[test]
    fn diurnal_falls_back_when_sparse() {
        // 하루치(시간당 4표본) → 칸 표본 4 < 8 → 합침도 부족(주말 없음) → 정적 대체
        let (s, ctx) = series(1, |r, _| r as f32);
        let mut b = BaselineSpec::T1Diurnal
            .build(&BaselineParams::default())
            .unwrap();
        b.fit(&s, &ctx, 0..96).unwrap();
        assert_eq!(b.info()["cells_static_fallback"], 48);
        assert_eq!(predict(b.as_mut(), &ctx[0]).0, 47.5);
    }

    #[test]
    fn recent_tracks_level_shift_causally() {
        // 앞 하루 0 dB, 이후 10 dB 로 계단. 반감기 1h, 창 6h.
        let (s, ctx) = series(2, |r, _| if r < 96 { 0.0 } else { 10.0 });
        let p = BaselineParams {
            t2_half_life_hours: 1.0,
            ..BaselineParams::default()
        };
        let mut b = BaselineSpec::T2Recent.build(&p).unwrap();
        b.fit(&s, &ctx, 0..96).unwrap();
        let (mut l, mut sc) = ([0f32], [0f32]);
        // 계단 첫 행: 아직 보지 않았으므로 위치 0(인과적)
        b.step(&ctx[96], s.row(96), &mut l, &mut sc);
        assert_eq!(l[0], 0.0);
        // 창 24행. 새 값 3개: 가중치 합 2.14 < 0 dB 값들의 3.06 → 아직 0
        for (r, c) in ctx.iter().enumerate().take(100).skip(97) {
            b.step(c, s.row(r), &mut l, &mut sc);
        }
        assert_eq!(l[0], 0.0);
        // 새 값 4개: 2.64 > 2.56 → 가중 중앙값이 10 으로 넘어간다
        b.step(&ctx[100], s.row(100), &mut l, &mut sc);
        assert_eq!(l[0], 10.0);
        assert_eq!(b.info()["static_fallbacks"], 0);
    }

    #[test]
    fn recent_exclusion_blocks_update_and_falls_back_after_gap() {
        let (s, ctx) = series(2, |r, _| if r < 96 { (r % 3) as f32 } else { 30.0 });
        let p = BaselineParams {
            t2_exclude_z: Some(4.0),
            ..BaselineParams::default()
        };
        let mut b = BaselineSpec::T2Recent.build(&p).unwrap();
        b.fit(&s, &ctx, 0..96).unwrap();
        let (mut l, mut sc) = ([0f32], [0f32]);
        for (r, c) in ctx.iter().enumerate().take(140).skip(96) {
            b.step(c, s.row(r), &mut l, &mut sc);
        }
        // 30 dB 는 계속 제외되고, 창이 비면 정적 값(중앙값 1)으로 대체
        assert_eq!(l[0], 1.0);
        assert_eq!(b.info()["excluded_from_update"], 44);
        assert!(b.info()["static_fallbacks"].as_u64().unwrap() > 0);
    }

    #[test]
    fn clutter_is_reserved() {
        assert!(
            BaselineSpec::B0Clutter
                .build(&BaselineParams::default())
                .is_err()
        );
        assert_eq!(
            "t2-recent".parse::<BaselineSpec>(),
            Ok(BaselineSpec::T2Recent)
        );
        assert!("t3".parse::<BaselineSpec>().is_err());
    }
}
