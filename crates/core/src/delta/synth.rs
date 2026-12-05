//! 합성 장기 PSD 시계열(`wavemanta delta-synth`).
//!
//! 실제 데이터 없이 하네스를 검증하려는 것이다. 실제 환경을 흉내 낸다고 주장하지 않는다.
//! 구성 요소(각각 끌 수 있다):
//! - 잡음 바닥: floor + bin 별 고정 굴곡 + 느린 선형 드리프트 + 날짜 흔들림 + 행 흔들림(모든 bin 공통)
//! - 고정 반송파: 항상 켜진 좁은 신호(고정 기준선이 다룰 수 있는 정적 구조)
//! - 혼잡 대역: 활동도 a(t) 에 따라 (1) 대역 바닥이 부드럽게 올라가고 (2) 점유 확률이 바뀌는 대역.
//!   점유는 평균 체류 시간이 있는 2상태 마르코프 과정이며 정상 확률이 p(t) 다.
//!   활동도 a(t) = ((1−s)·m_k + s·a_d(h)^k) × (주말이면 weekend_factor),
//!   a_d(h) = 0.5 − 0.5·cos(2π(h − peak + 12)/24) (peak 시각 1, 그 12시간 전후 0),
//!   k = diurnal_sharpness(클수록 봉우리가 좁다), m_k = a_d^k 의 하루 평균 = C(2k, k) / 4^k.
//!   s = diurnal_strength. s = 0 이면 하루 주기 없음(평균 활동도는 같다), weekend_factor = 1 이면 주간 패턴 없음.
//! - 간헐 송신원: 고정 채널에서 포아송 도착, 하루 시각과 무관(일상 변동, 정답 아님)
//! - 결측: 임의 위치의 행 전체 결측 구간
//! - 측정 잡음: 칸마다 dB 가우시안
//!
//! 구성 요소마다 독립 난수 스트림을 쓰므로, 같은 시드에서 한 구성 요소만 바꾸면 나머지 실현은 같다.

use super::rng::Rng;
use super::series::{MS_PER_MINUTE, PsdSeries, TimeCtx, day_start_ms};
use serde::Serialize;

#[derive(Debug, Clone, Copy, Serialize)]
pub struct SynthConfig {
    pub seed: u64,
    /// 첫 현지 날짜 번호(1970-01-01 = 0).
    pub start_day: i64,
    pub days: u32,
    /// 행 간격(분). 1440 의 약수.
    pub step_minutes: u32,
    pub n_bins: usize,
    pub freq_start_hz: f64,
    pub freq_step_hz: f64,
    pub tz_offset_minutes: i32,
    pub floor_db: f32,
    /// bin 별 고정 굴곡: [−ripple, +ripple] 균등.
    pub ripple_db: f32,
    /// 칸마다 측정 잡음 표준편차(dB).
    pub noise_sd_db: f32,
    /// 행 공통 흔들림 표준편차(dB): 같은 행 bin 끼리 상관(공통 바닥값).
    pub row_jitter_db: f32,
    /// 날짜 공통 흔들림 표준편차(dB): 같은 날 행끼리 상관.
    pub day_jitter_db: f32,
    pub carriers: usize,
    pub carrier_db: (f32, f32),
    pub carrier_bw_bins: (usize, usize),
    pub busy_bands: usize,
    pub busy_bw_bins: (usize, usize),
    /// 점유 시 바닥 대비 전력(dB) 범위(대역마다 고정).
    pub busy_level_db: (f32, f32),
    /// 점유 확률 (활동도 0, 활동도 1).
    pub busy_p: (f64, f64),
    pub busy_dwell_minutes: f64,
    pub diurnal_strength: f64,
    /// 하루 주기 봉우리 날카로움 k ≥ 1(1 = 코사인).
    pub diurnal_sharpness: u32,
    /// 활동도 1 에서 혼잡 대역 바닥 상승(dB).
    pub diurnal_rise_db: f32,
    pub peak_hour: f64,
    pub weekend_factor: f64,
    pub drift_db_per_day: f32,
    pub intermittent_channels: usize,
    pub intermittent_rate_per_day: f64,
    pub intermittent_db: (f32, f32),
    pub intermittent_minutes: (u32, u32),
    pub intermittent_bw_bins: (usize, usize),
    pub missing_segments: usize,
    pub missing_hours: (f64, f64),
}

impl SynthConfig {
    /// 기본값: 28일, 5분 간격, 256 bin, 하루 주기·주간 패턴·드리프트·간헐 송신원·결측 모두 켬.
    pub const DEFAULT: SynthConfig = SynthConfig {
        seed: 1,
        start_day: 20_458, // 2026-01-05(월)
        days: 28,
        step_minutes: 5,
        n_bins: 256,
        freq_start_hz: 3.55e9,
        freq_step_hz: 150e6 / 256.0,
        tz_offset_minutes: 0,
        floor_db: -100.0,
        ripple_db: 2.0,
        noise_sd_db: 1.0,
        row_jitter_db: 0.3,
        day_jitter_db: 0.3,
        carriers: 4,
        carrier_db: (15.0, 30.0),
        carrier_bw_bins: (1, 4),
        busy_bands: 5,
        busy_bw_bins: (12, 24),
        busy_level_db: (6.0, 15.0),
        busy_p: (0.05, 0.7),
        busy_dwell_minutes: 30.0,
        diurnal_strength: 1.0,
        diurnal_sharpness: 1,
        diurnal_rise_db: 8.0,
        peak_hour: 14.0,
        weekend_factor: 0.5,
        drift_db_per_day: 0.03,
        intermittent_channels: 8,
        intermittent_rate_per_day: 6.0,
        intermittent_db: (6.0, 20.0),
        intermittent_minutes: (5, 20),
        intermittent_bw_bins: (1, 4),
        missing_segments: 4,
        missing_hours: (1.0, 6.0),
    };

    pub fn validate(&self) -> Result<(), String> {
        let range_ok = |lo: usize, hi: usize| lo >= 1 && lo <= hi && hi <= self.n_bins;
        if self.days == 0 {
            return Err("days must be >= 1".into());
        }
        if self.step_minutes == 0 || 1440 % self.step_minutes != 0 {
            return Err("step_minutes must divide 1440".into());
        }
        if self.n_bins == 0 {
            return Err("n_bins must be >= 1".into());
        }
        if !(self.freq_step_hz.is_finite() && self.freq_step_hz > 0.0) {
            return Err("freq_step_hz must be > 0".into());
        }
        for (name, (lo, hi)) in [
            ("carrier_bw_bins", self.carrier_bw_bins),
            ("busy_bw_bins", self.busy_bw_bins),
            ("intermittent_bw_bins", self.intermittent_bw_bins),
        ] {
            if !range_ok(lo, hi) {
                return Err(format!("{name} must satisfy 1 <= min <= max <= n_bins"));
            }
        }
        for (name, (lo, hi)) in [
            ("carrier_db", self.carrier_db),
            ("busy_level_db", self.busy_level_db),
            ("intermittent_db", self.intermittent_db),
        ] {
            if !(lo.is_finite() && hi.is_finite() && lo <= hi) {
                return Err(format!("{name} must satisfy min <= max"));
            }
        }
        let (p0, p1) = self.busy_p;
        if !((0.0..=1.0).contains(&p0) && (0.0..=1.0).contains(&p1)) {
            return Err("busy_p values must be in [0, 1]".into());
        }
        if !(0.0..=1.0).contains(&self.diurnal_strength) {
            return Err("diurnal_strength must be in [0, 1]".into());
        }
        if !(1..=32).contains(&self.diurnal_sharpness) {
            return Err("diurnal_sharpness must be in 1..=32".into());
        }
        if !(self.weekend_factor >= 0.0 && self.weekend_factor.is_finite()) {
            return Err("weekend_factor must be >= 0".into());
        }
        if self.busy_dwell_minutes.is_nan() || self.busy_dwell_minutes <= 0.0 {
            return Err("busy_dwell_minutes must be > 0".into());
        }
        if self.intermittent_rate_per_day.is_nan() || self.intermittent_rate_per_day < 0.0 {
            return Err("intermittent_rate_per_day must be >= 0".into());
        }
        let (m0, m1) = self.intermittent_minutes;
        if m0 == 0 || m0 > m1 {
            return Err("intermittent_minutes must satisfy 1 <= min <= max".into());
        }
        let (h0, h1) = self.missing_hours;
        if !(h0 > 0.0 && h0 <= h1) {
            return Err("missing_hours must satisfy 0 < min <= max".into());
        }
        for (name, v) in [
            ("noise_sd_db", self.noise_sd_db),
            ("row_jitter_db", self.row_jitter_db),
            ("day_jitter_db", self.day_jitter_db),
            ("ripple_db", self.ripple_db),
        ] {
            if !(v >= 0.0 && v.is_finite()) {
                return Err(format!("{name} must be >= 0"));
            }
        }
        Ok(())
    }
}

impl Default for SynthConfig {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// 활동도 a(t) ∈ [0, weekend_factor 배]. 모듈 설명 참고.
pub fn activity(c: &SynthConfig, cx: &TimeCtx) -> f64 {
    let h = cx.minute_of_day as f64 / 60.0;
    let a = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * (h - c.peak_hour + 12.0) / 24.0).cos();
    let k = c.diurnal_sharpness as i32;
    // a_d^k 의 하루 평균 = C(2k, k) / 4^k
    let mean_k = (1..=k).fold(1.0, |m, i| m * (k + i) as f64 / i as f64) / 4f64.powi(k);
    let s = c.diurnal_strength;
    let base = (1.0 - s) * mean_k + s * a.powi(k);
    if cx.weekend() {
        base * c.weekend_factor
    } else {
        base
    }
}

fn db_to_lin(db: f64) -> f64 {
    10f64.powf(db / 10.0)
}

pub fn generate(c: &SynthConfig) -> Result<PsdSeries, String> {
    c.validate()?;
    let n = c.n_bins;
    let rows_per_day = (1440 / c.step_minutes) as usize;
    let n_rows = c.days as usize * rows_per_day;
    let t0 = day_start_ms(c.start_day, c.tz_offset_minutes);
    let step_ms = c.step_minutes as i64 * MS_PER_MINUTE;
    let timestamps_ms: Vec<i64> = (0..n_rows as i64).map(|r| t0 + r * step_ms).collect();
    let ctx: Vec<TimeCtx> = timestamps_ms
        .iter()
        .map(|&t| TimeCtx::new(t, c.tz_offset_minutes))
        .collect();

    // 고정 구조
    let mut rng = Rng::stream(c.seed, "ripple");
    let ripple: Vec<f64> = (0..n)
        .map(|_| rng.range_f64(-c.ripple_db as f64, c.ripple_db as f64))
        .collect();
    let mut rng = Rng::stream(c.seed, "carriers");
    let mut carrier_lin = vec![0f64; n];
    let mut carrier_pos = Vec::new();
    for _ in 0..c.carriers {
        let bw = rng.range_usize(c.carrier_bw_bins.0, c.carrier_bw_bins.1);
        let lo = rng.range_usize(0, n - bw);
        let lvl = db_to_lin(rng.range_f64(c.carrier_db.0 as f64, c.carrier_db.1 as f64));
        carrier_lin[lo..lo + bw].iter_mut().for_each(|v| *v += lvl);
        carrier_pos.push([lo, lo + bw]);
    }
    let mut rng = Rng::stream(c.seed, "busy_layout");
    let bands: Vec<(usize, usize, f64)> = (0..c.busy_bands)
        .map(|_| {
            let bw = rng.range_usize(c.busy_bw_bins.0, c.busy_bw_bins.1);
            let lo = rng.range_usize(0, n - bw);
            let lvl = rng.range_f64(c.busy_level_db.0 as f64, c.busy_level_db.1 as f64);
            (lo, lo + bw, db_to_lin(lvl))
        })
        .collect();
    let mut busy_bin = vec![false; n];
    for &(lo, hi, _) in &bands {
        busy_bin[lo..hi].iter_mut().for_each(|v| *v = true);
    }
    let mut rng = Rng::stream(c.seed, "intermittent_layout");
    let channels: Vec<(usize, usize)> = (0..c.intermittent_channels)
        .map(|_| {
            let bw = rng.range_usize(c.intermittent_bw_bins.0, c.intermittent_bw_bins.1);
            let lo = rng.range_usize(0, n - bw);
            (lo, lo + bw)
        })
        .collect();
    let mut rng = Rng::stream(c.seed, "day_jitter");
    let day_jit: Vec<f64> = (0..c.days)
        .map(|_| c.day_jitter_db as f64 * rng.normal())
        .collect();
    let mut rng = Rng::stream(c.seed, "row_jitter");
    let row_jit: Vec<f64> = (0..n_rows)
        .map(|_| c.row_jitter_db as f64 * rng.normal())
        .collect();

    let mut occ_rng = Rng::stream(c.seed, "busy_occupancy");
    let mut burst_rng = Rng::stream(c.seed, "intermittent_bursts");
    let mut noise_rng = Rng::stream(c.seed, "noise");
    let redraw_p = (c.step_minutes as f64 / c.busy_dwell_minutes).min(1.0);
    let start_p = c.intermittent_rate_per_day * c.step_minutes as f64 / 1440.0;
    let mut occ = vec![false; bands.len()];
    let mut burst_left = vec![0usize; channels.len()];
    let mut burst_lin = vec![0f64; channels.len()];
    let mut rel = vec![0f64; n];
    let mut db = vec![0f32; n_rows * n];
    for (r, cx) in ctx.iter().enumerate() {
        let act = activity(c, cx);
        let p = (c.busy_p.0 + (c.busy_p.1 - c.busy_p.0) * act).clamp(0.0, 1.0);
        // 난수 소비를 상태와 무관하게 고정한다(스트림 정렬 유지)
        for o in occ.iter_mut() {
            let (u_redraw, u_state) = (occ_rng.uniform(), occ_rng.uniform());
            if r == 0 || u_redraw < redraw_p {
                *o = u_state < p;
            }
        }
        for (left, lin) in burst_left.iter_mut().zip(burst_lin.iter_mut()) {
            let (u_start, u_len, u_lvl) = (
                burst_rng.uniform(),
                burst_rng.uniform(),
                burst_rng.uniform(),
            );
            if *left == 0 && u_start < start_p {
                let (m0, m1) = c.intermittent_minutes;
                let minutes = (m0 + (u_len * (m1 - m0 + 1) as f64) as u32).min(m1);
                *left = minutes.div_ceil(c.step_minutes).max(1) as usize;
                let (d0, d1) = c.intermittent_db;
                *lin = db_to_lin(d0 as f64 + u_lvl * (d1 - d0) as f64);
            }
        }
        rel.iter_mut()
            .zip(&carrier_lin)
            .for_each(|(v, &cl)| *v = 1.0 + cl);
        for (&(lo, hi, lin), &on) in bands.iter().zip(&occ) {
            if on {
                rel[lo..hi].iter_mut().for_each(|v| *v += lin);
            }
        }
        for (&(lo, hi), (&left, &lin)) in channels.iter().zip(burst_left.iter().zip(&burst_lin)) {
            if left > 0 {
                rel[lo..hi].iter_mut().for_each(|v| *v += lin);
            }
        }
        let days_elapsed = (cx.t_ms - t0) as f64 / (1440.0 * MS_PER_MINUTE as f64);
        let base = c.floor_db as f64
            + c.drift_db_per_day as f64 * days_elapsed
            + day_jit[(cx.day - c.start_day) as usize]
            + row_jit[r];
        let rise = c.diurnal_rise_db as f64 * act;
        for (b, out) in db[r * n..(r + 1) * n].iter_mut().enumerate() {
            let noise_db = base + ripple[b] + if busy_bin[b] { rise } else { 0.0 };
            let v = noise_db + 10.0 * rel[b].log10() + c.noise_sd_db as f64 * noise_rng.normal();
            *out = v as f32;
        }
        burst_left.iter_mut().for_each(|l| *l = l.saturating_sub(1));
    }

    let mut rng = Rng::stream(c.seed, "missing");
    for _ in 0..c.missing_segments {
        let start = rng.below(n_rows);
        let hours = rng.range_f64(c.missing_hours.0, c.missing_hours.1);
        let len = ((hours * 60.0 / c.step_minutes as f64).round() as usize).max(1);
        db[start * n..(start + len).min(n_rows) * n]
            .iter_mut()
            .for_each(|v| *v = f32::NAN);
    }

    let s = PsdSeries {
        n_bins: n,
        freq_start_hz: c.freq_start_hz,
        freq_step_hz: c.freq_step_hz,
        tz_offset_minutes: c.tz_offset_minutes,
        quantity: Some("synthetic PSD, dB (arbitrary reference)".into()),
        source: serde_json::json!({
            "generator": "wavemanta delta-synth",
            "busy_bands": bands.iter().map(|b| [b.0, b.1]).collect::<Vec<_>>(),
            "intermittent_channels": channels.iter().map(|c| [c.0, c.1]).collect::<Vec<_>>(),
            "carriers": carrier_pos,
            "config": c,
        }),
        timestamps_ms,
        db,
    };
    s.validate()?;
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn small() -> SynthConfig {
        SynthConfig {
            days: 14,
            step_minutes: 15,
            n_bins: 64,
            busy_bands: 2,
            busy_bw_bins: (8, 12),
            carriers: 2,
            intermittent_channels: 3,
            ..SynthConfig::DEFAULT
        }
    }

    /// 혼잡 대역 bin 들의 hour-of-day 별 평균(평일만).
    fn hourly_busy_mean(s: &PsdSeries) -> [f64; 24] {
        let bands = s.source["busy_bands"].as_array().unwrap();
        let (lo, hi) = (
            bands[0][0].as_u64().unwrap() as usize,
            bands[0][1].as_u64().unwrap() as usize,
        );
        let (mut sum, mut cnt) = ([0f64; 24], [0usize; 24]);
        for (r, cx) in s.time_ctx().iter().enumerate() {
            if cx.weekend() {
                continue;
            }
            for &v in s.row(r)[lo..hi].iter().filter(|v| !v.is_nan()) {
                sum[cx.hour as usize] += v as f64;
                cnt[cx.hour as usize] += 1;
            }
        }
        std::array::from_fn(|h| sum[h] / cnt[h] as f64)
    }

    #[test]
    fn deterministic_with_shape_and_missing_rows() {
        let c = small();
        let a = generate(&c).unwrap();
        let b = generate(&c).unwrap();
        assert_eq!(a.n_rows(), 14 * 96);
        assert!(
            a.db.iter()
                .zip(&b.db)
                .all(|(x, y)| x.to_bits() == y.to_bits())
        );
        // 결측은 행 전체 단위
        let missing_rows = (0..a.n_rows())
            .filter(|&r| a.row(r).iter().all(|v| v.is_nan()))
            .count();
        let partial = (0..a.n_rows()).filter(|&r| {
            let k = a.row(r).iter().filter(|v| v.is_nan()).count();
            k > 0 && k < a.n_bins
        });
        assert!(missing_rows > 0);
        assert_eq!(partial.count(), 0);
        let none = generate(&SynthConfig {
            missing_segments: 0,
            ..c
        })
        .unwrap();
        assert!(none.db.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn diurnal_switch_controls_hour_of_day_structure() {
        let c = SynthConfig {
            missing_segments: 0,
            ..small()
        };
        let strong = hourly_busy_mean(&generate(&c).unwrap());
        let flat = hourly_busy_mean(
            &generate(&SynthConfig {
                diurnal_strength: 0.0,
                ..c
            })
            .unwrap(),
        );
        // 시간대별 평균의 하루 1주기 푸리에 진폭. 점유 표본 변동만으로도 시간대 평균이 ±1~2 dB 흔들린다.
        let amp = |m: &[f64; 24]| {
            let (mut re, mut im) = (0.0, 0.0);
            for (h, v) in m.iter().enumerate() {
                let w = 2.0 * std::f64::consts::PI * h as f64 / 24.0;
                re += v * w.cos();
                im += v * w.sin();
            }
            2.0 / 24.0 * (re * re + im * im).sqrt()
        };
        // 하루 주기 강함: 바닥 상승(8 dB × 0.5 진폭)과 점유 확률 변화 → 진폭 4 dB 이상
        assert!(amp(&strong) > 4.0, "{} {strong:?}", amp(&strong));
        // 하루 주기 없음: 진폭은 잡음 수준
        assert!(amp(&flat) < 1.5, "{} {flat:?}", amp(&flat));
    }

    #[test]
    fn activity_profile_and_weekend() {
        let c = SynthConfig::DEFAULT;
        let at = |day_off: i64, h: u32| {
            activity(
                &c,
                &TimeCtx::new(
                    day_start_ms(c.start_day + day_off, 0) + h as i64 * 3_600_000,
                    0,
                ),
            )
        };
        assert!((at(0, 14) - 1.0).abs() < 1e-12);
        assert!(at(0, 2).abs() < 1e-12);
        assert!((at(5, 14) - 0.5).abs() < 1e-12); // 토요일 × 0.5
        // 봉우리를 좁혀도 하루 평균 활동도는 하루 주기 없음과 같다
        let sharp = SynthConfig {
            diurnal_sharpness: 4,
            ..c
        };
        let mean: f64 = (0..1440)
            .map(|m| {
                activity(
                    &sharp,
                    &TimeCtx::new(day_start_ms(c.start_day, 0) + m * 60_000, 0),
                )
            })
            .sum::<f64>()
            / 1440.0;
        let flat4 = SynthConfig {
            diurnal_strength: 0.0,
            ..sharp
        };
        let a0 = activity(&flat4, &TimeCtx::new(day_start_ms(c.start_day, 0), 0));
        assert!((mean - 70.0 / 256.0).abs() < 1e-6 && (a0 - 70.0 / 256.0).abs() < 1e-12);
        let flat = SynthConfig {
            diurnal_strength: 0.0,
            weekend_factor: 1.0,
            ..c
        };
        let a = activity(&flat, &TimeCtx::new(day_start_ms(c.start_day + 5, 0), 0));
        assert!((a - 0.5).abs() < 1e-12);
    }
}
