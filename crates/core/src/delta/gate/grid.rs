//! 사전등록 §2.4·§2.5·§4: 원시 PSD 행렬을 타일 격자로 바꾸고, 유효성·일 번호·N_ref 를 계산한다.
//!
//! 구현 범위: Δt ≥ 1 s 이고 행 간격이 일정한 데이터(n_t = 1). 한 행의 빈들이 모두 결측이면 그 행은
//! 결측이다(합성 데이터의 결측 표시 방식). Δt < 1 s 의 시간 묶음(n_t > 1)은 미구현이라 오류를 낸다.
//! 시간 칸 정렬은 입력 행 시각이 현지 자정에서 시작하는 것을 요구한다(앵커).

use super::quant::lower_quantile;
use super::window::day_is_valid;
use crate::delta::series::{MS_PER_DAY, PsdSeries, TimeCtx, day_start_ms};

/// §4: 주파수 묶음 크기. N_bins ≥ 512 이면 16 (V0.1 관례), 아니면 floor(N_bins/32) (최소 1).
pub fn bins_per_tile(n_bins: usize) -> usize {
    if n_bins >= 512 {
        16
    } else {
        (n_bins / 32).max(1)
    }
}

#[derive(Debug, Clone)]
pub struct Grid {
    pub n_bins: usize,
    /// 묶음당 빈 수 `n_f`.
    pub n_f: usize,
    /// 주파수 타일 수 `J`(끝 부분 불완전 묶음은 버린다).
    pub j_count: usize,
    /// 빈 b 의 하한 주파수 `freq_start + b·bin_hz` (빈은 반개구간 `[lo, lo + bin_hz)`).
    pub freq_start_hz: f64,
    pub bin_hz: f64,
    /// 타일 시간 간격(= 행 간격, n_t = 1).
    pub dt_ms: i64,
    /// 하루의 프레임 수.
    pub per_day: usize,
    /// 앵커(첫 현지 자정)부터 온전한 날 수 A.
    pub n_days: usize,
    pub n_frames: usize,
    pub tz_offset_minutes: i32,
    /// 날 0 의 현지 날짜 번호(1970-01-01 = 0).
    pub anchor_day: i64,
    /// 프레임 시작 시각(UTC ms). 길이 n_frames.
    pub frame_ts: Vec<i64>,
    /// 프레임의 현지 시각(0–23).
    pub hour: Vec<u8>,
    /// 프레임이 주말(토·일)인지. 공휴일 달력은 없다.
    pub weekend: Vec<bool>,
    /// 빈 단위 유효성, 길이 n_frames·n_bins (행 우선).
    pub bin_valid: Vec<bool>,
    /// 타일 유효성(§2.4: 빈의 50 % 이상이 유효), 길이 n_frames·J.
    pub valid: Vec<bool>,
    /// 타일 선형 전력 `y = mean(10^(S/10))` over 유효 빈. 무효 타일은 NaN. 길이 n_frames·J.
    pub y: Vec<f64>,
    /// 타일 dB `x = 10·log10(y)`. 무효 타일은 NaN.
    pub x: Vec<f64>,
    /// §2.4 날짜 유효성(유효 타일 ≥ 80 %).
    pub day_ok: Vec<bool>,
}

impl Grid {
    pub fn idx(&self, k: usize, j: usize) -> usize {
        k * self.j_count + j
    }

    /// 날 d 의 프레임 범위.
    pub fn day_frames(&self, d: usize) -> std::ops::Range<usize> {
        d * self.per_day..(d + 1) * self.per_day
    }

    /// 날 d 의 현지 날짜 번호.
    pub fn local_day(&self, d: usize) -> i64 {
        self.anchor_day + d as i64
    }

    /// 날 d 가 주말(토·일)인지.
    pub fn day_is_weekend(&self, d: usize) -> bool {
        self.weekend[d * self.per_day]
    }

    /// 날 d 의 현지 자정(UTC ms).
    pub fn day_start_ms(&self, d: usize) -> i64 {
        day_start_ms(self.local_day(d), self.tz_offset_minutes)
    }

    /// 빈 b 의 상한 주파수.
    pub fn bin_hi_hz(&self, b: usize) -> f64 {
        self.freq_start_hz + (b as f64 + 1.0) * self.bin_hz
    }

    /// 사용하는 주파수 범위 `[lo, hi)` (끝 불완전 묶음은 제외).
    pub fn band_hz(&self) -> (f64, f64) {
        (
            self.freq_start_hz,
            self.freq_start_hz + (self.j_count * self.n_f) as f64 * self.bin_hz,
        )
    }

    /// `frames` 의 유효 타일을 주파수 타일 j 별로 모아 `N_ref(j)` (§6.1: 하위 중앙값 of y) 를 계산한다.
    pub fn n_ref(&self, frames: std::ops::Range<usize>) -> Result<Vec<f64>, String> {
        let mut out = Vec::with_capacity(self.j_count);
        for j in 0..self.j_count {
            let mut v: Vec<f64> = frames
                .clone()
                .filter_map(|k| {
                    let i = self.idx(k, j);
                    self.valid[i].then_some(self.y[i])
                })
                .collect();
            let q = lower_quantile(&mut v, 0.5)
                .ok_or_else(|| format!("no valid training tiles for frequency tile {j}"))?;
            out.push(q);
        }
        Ok(out)
    }

    /// 날짜 d 의 유효 타일 수(§2.4 날짜 유효성 계산용).
    pub fn day_valid_tiles(&self, d: usize) -> usize {
        self.day_frames(d)
            .map(|k| {
                (0..self.j_count)
                    .filter(|&j| self.valid[self.idx(k, j)])
                    .count()
            })
            .sum()
    }

    /// 빌드: PSD 시계열 → 타일 격자. 앵커는 첫 현지 자정, 날짜는 온전한 날만 쓴다.
    pub fn build(s: &PsdSeries) -> Result<Grid, String> {
        s.validate()?;
        let n_bins = s.n_bins;
        let n_f = bins_per_tile(n_bins);
        let j_count = n_bins / n_f;
        if j_count == 0 {
            return Err("no complete frequency tile".into());
        }
        let ts = &s.timestamps_ms;
        if ts.len() < 2 {
            return Err("need at least two frames".into());
        }
        let dt_ms = ts[1] - ts[0];
        if dt_ms <= 0 || MS_PER_DAY % dt_ms != 0 {
            return Err(format!(
                "frame period {dt_ms} ms must be positive and divide one day (Δt ≥ 1 s, n_t = 1; Δt < 1 s is not implemented)"
            ));
        }
        if dt_ms < 1000 {
            return Err("frame period below 1 s (n_t > 1) is not implemented".into());
        }
        if ts.windows(2).any(|w| w[1] - w[0] != dt_ms) {
            return Err("irregular frame timestamps are not supported (missing rows must be present as NaN)".into());
        }
        let per_day = (MS_PER_DAY / dt_ms) as usize;
        // 앵커: 현지 자정(분 0)에서 시작하는 첫 프레임
        let tz = s.tz_offset_minutes;
        let f0 = ts
            .iter()
            .position(|&t| {
                let c = TimeCtx::new(t, tz);
                c.minute_of_day == 0
            })
            .ok_or("no frame starts at a local midnight")?;
        let n_days = (ts.len() - f0) / per_day;
        if n_days == 0 {
            return Err("less than one whole local day from the anchor".into());
        }
        let n_frames = n_days * per_day;
        let anchor_day = TimeCtx::new(ts[f0], tz).day;

        let mut g = Grid {
            n_bins,
            n_f,
            j_count,
            freq_start_hz: s.freq_start_hz,
            bin_hz: s.freq_step_hz,
            dt_ms,
            per_day,
            n_days,
            n_frames,
            tz_offset_minutes: tz,
            anchor_day,
            frame_ts: Vec::with_capacity(n_frames),
            hour: Vec::with_capacity(n_frames),
            weekend: Vec::with_capacity(n_frames),
            bin_valid: vec![false; n_frames * n_bins],
            valid: vec![false; n_frames * j_count],
            y: vec![f64::NAN; n_frames * j_count],
            x: vec![f64::NAN; n_frames * j_count],
            day_ok: vec![false; n_days],
        };
        for k in 0..n_frames {
            let t = ts[f0 + k];
            let c = TimeCtx::new(t, tz);
            g.frame_ts.push(t);
            g.hour.push(c.hour);
            g.weekend.push(c.weekend());
            let row = s.row(f0 + k);
            for (b, v) in row.iter().enumerate() {
                g.bin_valid[k * n_bins + b] = v.is_finite();
            }
            for j in 0..j_count {
                let mut sum = 0.0f64;
                let mut nv = 0usize;
                for &v in &row[j * n_f..(j + 1) * n_f] {
                    if v.is_finite() {
                        sum += 10f64.powf(f64::from(v) / 10.0);
                        nv += 1;
                    }
                }
                // §2.4: 타일 유효 = 유효 셀 ≥ 50 %, 전력은 유효 셀의 평균
                if 2 * nv >= n_f && nv > 0 {
                    let i = g.idx(k, j);
                    g.valid[i] = true;
                    let y = sum / nv as f64;
                    g.y[i] = y;
                    g.x[i] = 10.0 * y.log10();
                }
            }
        }
        for d in 0..n_days {
            let vt = g.day_valid_tiles(d);
            g.day_ok[d] = day_is_valid(vt, j_count * per_day);
        }
        Ok(g)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::delta::series::PsdSeries;

    /// 2 일, 하루 6 프레임(4 시간 간격), 빈 8 개(n_f = 1 → J = 8) 의 작은 격자.
    fn small(db: impl Fn(usize, usize) -> f32) -> PsdSeries {
        let per_day = 6usize;
        let n_rows = 2 * per_day;
        let n_bins = 8usize;
        let step = MS_PER_DAY / per_day as i64;
        let timestamps_ms: Vec<i64> = (0..n_rows as i64)
            .map(|r| 1_700_000_000_000 - (1_700_000_000_000 % MS_PER_DAY) + r * step)
            .collect();
        let mut dbv = Vec::new();
        for r in 0..n_rows {
            for b in 0..n_bins {
                dbv.push(db(r, b));
            }
        }
        PsdSeries {
            n_bins,
            freq_start_hz: 1e9,
            freq_step_hz: 1e6,
            tz_offset_minutes: 0,
            quantity: None,
            source: serde_json::Value::Null,
            timestamps_ms,
            db: dbv,
        }
    }

    #[test]
    fn tile_power_is_linear_mean_and_db_is_its_log() {
        // 모든 셀 10 dB → y = 10, x = 10 dB
        let s = small(|_, _| 10.0);
        let g = Grid::build(&s).unwrap();
        assert_eq!((g.n_f, g.j_count, g.n_frames, g.n_days), (1, 8, 12, 2));
        assert!((g.y[0] - 10.0).abs() < 1e-12);
        assert!((g.x[0] - 10.0).abs() < 1e-12);
        assert!(g.valid.iter().all(|&v| v));
        assert!(g.day_ok.iter().all(|&v| v));
    }

    #[test]
    fn missing_row_invalidates_its_tiles_and_day_fraction() {
        // 첫 날 첫 행 결측(NaN): 그 날 타일의 1/6 이 무효 → 날짜는 유효(5/6 ≥ 80 %)
        let s = small(|r, _| if r == 0 { f32::NAN } else { 0.0 });
        let g = Grid::build(&s).unwrap();
        assert!(g.valid[..8].iter().all(|&v| !v));
        assert!(g.y[0].is_nan());
        assert!(g.day_ok[0]);
        // 날 전체 결측이면 날짜 무효
        let s = small(|r, _| if r < 6 { f32::NAN } else { 0.0 });
        let g = Grid::build(&s).unwrap();
        assert!(!g.day_ok[0]);
        assert!(g.day_ok[1]);
    }

    #[test]
    fn half_valid_group_is_valid_and_mean_uses_valid_cells() {
        // n_f = 2 로 만들기 위해 16 빈 격자를 쓴다: 한 묶음의 빈 하나만 결측이면 50 % → 유효.
        let per_day = 6usize;
        let n_bins = 64usize; // n_f = 2
        let step = MS_PER_DAY / per_day as i64;
        let base = 1_700_000_000_000 - (1_700_000_000_000 % MS_PER_DAY);
        let mut db = vec![0f32; 12 * n_bins];
        // 행 0, 묶음 0 의 빈 0 결측, 빈 1 은 20 dB → y = 100 (유효 셀만 평균)
        db[0] = f32::NAN;
        db[1] = 20.0;
        let s = PsdSeries {
            n_bins,
            freq_start_hz: 1e9,
            freq_step_hz: 1e6,
            tz_offset_minutes: 0,
            quantity: None,
            source: serde_json::Value::Null,
            timestamps_ms: (0..12).map(|r| base + r * step).collect(),
            db,
        };
        let g = Grid::build(&s).unwrap();
        assert_eq!(g.n_f, 2);
        assert!(g.valid[0]);
        assert!((g.y[0] - 100.0).abs() < 1e-9);
    }

    #[test]
    fn n_ref_is_lower_median_of_valid_linear_tiles() {
        // 날 0 의 여섯 프레임 값: 10, 20, 30, 40, 50, 60 dB → 선형 평균 대신 y 의 하위 중앙값
        let s = small(|r, _| (10 * (r + 1)) as f32 * if r < 6 { 1.0 } else { 0.0 });
        let g = Grid::build(&s).unwrap();
        let nref = g.n_ref(g.day_frames(0)).unwrap();
        // 날 0 의 y 값(dB→선형) 정렬 순서는 dB 순서와 같다 → 셋째 값(30 dB)
        assert!((nref[0] - 1000.0).abs() < 1e-6, "{}", nref[0]);
    }
}
