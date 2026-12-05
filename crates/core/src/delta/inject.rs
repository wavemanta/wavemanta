//! 합성 송신원 주입(정답).
//!
//! 평가 구간의 날마다 `per_day` 개 송신원을 하루를 같은 길이의 칸으로 나눠 칸마다 하나씩
//! 시작 시각을 고르게 뽑는다(하루 전 시간대에 고르게). SNR 은 목록을 (칸 + 날짜 순번) 으로
//! 돌려 써서 SNR 마다 시간대가 고르게 섞이게 한다. 같은 날 송신원끼리는 시간·주파수가 겹치지 않는다.
//!
//! 송신원은 시간·주파수 직사각형(평평한 전력)이다. 국소 배경 = 발자국 안 깨끗한 값(dB)의 중앙값,
//! bin 당 주입 전력 = 국소 배경 + SNR(dB). 주입은 선형 전력 합: S' = 10·log10(10^(S/10) + P).
//! 결측 칸에는 주입하지 않는다. 결측이 `max_missing_frac` 을 넘는 송신원은 버린다.

use super::rng::Rng;
use super::series::{MS_PER_DAY, MS_PER_MINUTE, PsdSeries, TimeCtx, day_start_ms};
use super::stats::median;
use serde::Serialize;
use std::ops::Range;

pub const NO_EMITTER: u32 = u32::MAX;
/// 겹치지 않는 주파수 위치를 찾는 최대 시도 횟수.
const MAX_TRIES: usize = 50;

#[derive(Debug, Clone, Serialize)]
pub struct InjectConfig {
    /// 평가 하루당 송신원 수(하루를 이 수만큼 칸으로 나눈다).
    pub per_day: usize,
    /// bin 당 SNR(dB, 국소 배경 대비) 목록.
    pub snr_db: Vec<f32>,
    /// 대역폭(bin 수) 범위, 양 끝 포함.
    pub bw_bins: (usize, usize),
    /// 지속시간(분) 범위, 양 끝 포함. 현지 자정에서 자른다.
    pub duration_minutes: (u32, u32),
    pub max_missing_frac: f64,
    pub seed: u64,
}

impl InjectConfig {
    pub fn validate(&self) -> Result<(), String> {
        if self.per_day == 0 || self.per_day > 1440 {
            return Err("inject per_day must be in 1..=1440".into());
        }
        if self.snr_db.is_empty() || self.snr_db.iter().any(|v| !v.is_finite()) {
            return Err("inject snr_db must be a non-empty list of finite values".into());
        }
        if self.bw_bins.0 == 0 || self.bw_bins.0 > self.bw_bins.1 {
            return Err("inject bandwidth range must satisfy 1 <= min <= max".into());
        }
        if self.duration_minutes.0 == 0 || self.duration_minutes.0 > self.duration_minutes.1 {
            return Err("inject duration range must satisfy 1 <= min <= max".into());
        }
        if !(0.0..1.0).contains(&self.max_missing_frac) {
            return Err("inject max_missing_frac must be in [0, 1)".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Emitter {
    pub id: u32,
    pub day: i64,
    pub start_ms: i64,
    pub end_ms: i64,
    pub bin_lo: usize,
    pub bin_hi: usize,
    pub snr_db: f32,
    pub snr_index: usize,
    /// 국소 배경(dB): 발자국 안 깨끗한 값의 중앙값.
    pub background_db: f32,
    /// bin 당 주입 전력(dB) = background_db + snr_db.
    pub power_db: f32,
    /// 주입한(유효) 칸 수.
    pub cells: usize,
}

#[derive(Debug, Clone)]
pub struct Injection {
    pub emitters: Vec<Emitter>,
    pub dropped_overlap: usize,
    pub dropped_missing: usize,
    pub rows: Range<usize>,
    pub n_bins: usize,
    /// 평가 행 범위 기준 행 우선 [행 × bin] 칸별 송신원 id(없으면 NO_EMITTER).
    pub truth: Vec<u32>,
}

impl Injection {
    pub fn truth_at(&self, r: usize, b: usize) -> u32 {
        if self.rows.contains(&r) {
            self.truth[(r - self.rows.start) * self.n_bins + b]
        } else {
            NO_EMITTER
        }
    }
}

struct Plan {
    day: i64,
    start_ms: i64,
    end_ms: i64,
    bin_lo: usize,
    bin_hi: usize,
    snr_index: usize,
}

fn overlaps(a: &Plan, b: &Plan) -> bool {
    a.start_ms < b.end_ms && b.start_ms < a.end_ms && a.bin_lo < b.bin_hi && b.bin_lo < a.bin_hi
}

/// `rows`(평가 구간)에 송신원을 계획해 `s` 에 주입한다. `s` 는 주입본이 된다(깨끗한 원본은 호출자가 보관).
/// 계획은 시드와 날짜 목록에만 의존한다(데이터 값과 무관). 결측에 따른 제외는 계획 뒤에 한다.
pub fn inject(
    s: &mut PsdSeries,
    ctx: &[TimeCtx],
    rows: Range<usize>,
    cfg: &InjectConfig,
) -> Result<Injection, String> {
    cfg.validate()?;
    if rows.end > s.n_rows() || ctx.len() != s.n_rows() {
        return Err("injection rows out of bounds".into());
    }
    let n = s.n_bins;
    let mut days: Vec<i64> = ctx[rows.clone()].iter().map(|c| c.day).collect();
    days.dedup();

    let mut rng = Rng::stream(cfg.seed, "inject");
    let slot_ms = MS_PER_DAY as f64 / cfg.per_day as f64;
    let mut plans: Vec<Plan> = Vec::new();
    let mut dropped_overlap = 0;
    for (di, &day) in days.iter().enumerate() {
        let d0 = day_start_ms(day, s.tz_offset_minutes);
        let first_today = plans.len();
        for k in 0..cfg.per_day {
            let start_ms = d0 + ((k as f64 + rng.uniform()) * slot_ms) as i64;
            let dur = rng.range_usize(
                cfg.duration_minutes.0 as usize,
                cfg.duration_minutes.1 as usize,
            ) as i64;
            let end_ms = (start_ms + dur * MS_PER_MINUTE).min(d0 + MS_PER_DAY);
            let bw = rng.range_usize(cfg.bw_bins.0.min(n), cfg.bw_bins.1.min(n));
            let mut placed = None;
            for _ in 0..MAX_TRIES {
                let lo = rng.range_usize(0, n - bw);
                let p = Plan {
                    day,
                    start_ms,
                    end_ms,
                    bin_lo: lo,
                    bin_hi: lo + bw,
                    snr_index: (k + di) % cfg.snr_db.len(),
                };
                if !plans[first_today..].iter().any(|q| overlaps(q, &p)) {
                    placed = Some(p);
                    break;
                }
            }
            match placed {
                Some(p) => plans.push(p),
                None => dropped_overlap += 1,
            }
        }
    }

    let ts = s.timestamps_ms[rows.clone()].to_vec();
    let mut truth = vec![NO_EMITTER; rows.len() * n];
    let mut emitters = Vec::new();
    let mut dropped_missing = 0;
    let mut vals = Vec::new();
    for p in plans {
        let r0 = rows.start + ts.partition_point(|&t| t < p.start_ms);
        let r1 = rows.start + ts.partition_point(|&t| t < p.end_ms);
        let total = (r1 - r0) * (p.bin_hi - p.bin_lo);
        vals.clear();
        for r in r0..r1 {
            vals.extend(
                s.row(r)[p.bin_lo..p.bin_hi]
                    .iter()
                    .copied()
                    .filter(|v| !v.is_nan()),
            );
        }
        if total == 0 || (vals.len() as f64) < (1.0 - cfg.max_missing_frac) * total as f64 {
            dropped_missing += 1;
            continue;
        }
        let cells = vals.len();
        let background_db = median(&mut vals).expect("non-empty");
        let snr_db = cfg.snr_db[p.snr_index];
        let power_db = background_db + snr_db;
        let power_lin = 10f64.powf(power_db as f64 / 10.0);
        let id = emitters.len() as u32;
        for r in r0..r1 {
            let tr = &mut truth[(r - rows.start) * n..(r - rows.start + 1) * n];
            for (b, x) in s
                .row_mut(r)
                .iter_mut()
                .enumerate()
                .take(p.bin_hi)
                .skip(p.bin_lo)
            {
                if x.is_nan() {
                    continue;
                }
                *x = (10.0 * (10f64.powf(*x as f64 / 10.0) + power_lin).log10()) as f32;
                tr[b] = id;
            }
        }
        emitters.push(Emitter {
            id,
            day: p.day,
            start_ms: p.start_ms,
            end_ms: p.end_ms,
            bin_lo: p.bin_lo,
            bin_hi: p.bin_hi,
            snr_db,
            snr_index: p.snr_index,
            background_db,
            power_db,
            cells,
        });
    }
    Ok(Injection {
        emitters,
        dropped_overlap,
        dropped_missing,
        rows,
        n_bins: n,
        truth,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 5분 간격 `days` 일, bin `n` 개, 값 −100 dB.
    fn flat(days: i64, n: usize) -> (PsdSeries, Vec<TimeCtx>) {
        let ts: Vec<i64> = (0..days * 288)
            .map(|k| day_start_ms(20_458, 0) + k * 5 * MS_PER_MINUTE)
            .collect();
        let s = PsdSeries {
            n_bins: n,
            freq_start_hz: 0.0,
            freq_step_hz: 1.0,
            tz_offset_minutes: 0,
            quantity: None,
            source: serde_json::Value::Null,
            db: vec![-100.0; ts.len() * n],
            timestamps_ms: ts,
        };
        let ctx = s.time_ctx();
        (s, ctx)
    }

    fn cfg() -> InjectConfig {
        InjectConfig {
            per_day: 24,
            snr_db: vec![-6.0, 0.0, 6.0],
            bw_bins: (4, 8),
            duration_minutes: (20, 60),
            max_missing_frac: 0.5,
            seed: 3,
        }
    }

    #[test]
    fn linear_power_sum_and_truth_mask() {
        let (clean, ctx) = flat(3, 64);
        let mut s = clean.clone();
        let rows = 288..s.n_rows();
        let inj = inject(&mut s, &ctx, rows.clone(), &cfg()).unwrap();
        // 자정 직전에 시작해 잘린 송신원은 행이 없어 버려질 수 있다(결측 제외로 센다)
        assert_eq!(
            inj.emitters.len() + inj.dropped_overlap + inj.dropped_missing,
            48
        );
        assert!(inj.dropped_missing <= 2);
        for (r, c) in ctx.iter().enumerate() {
            for b in 0..64 {
                let id = inj.truth_at(r, b);
                let (x, x0) = (s.row(r)[b], clean.row(r)[b]);
                if id == NO_EMITTER {
                    assert_eq!(x, x0, "untouched outside footprints");
                    continue;
                }
                let e = &inj.emitters[id as usize];
                assert!(rows.contains(&r));
                assert!(e.start_ms <= c.t_ms && c.t_ms < e.end_ms);
                assert!(e.bin_lo <= b && b < e.bin_hi);
                assert_eq!(e.background_db, -100.0);
                // −100 dB + (−100 + snr) dB 의 선형 합
                let expect =
                    10.0 * (1e-10f64 + 10f64.powf((-100.0 + e.snr_db as f64) / 10.0)).log10();
                assert!((x as f64 - expect).abs() < 1e-4, "{x} vs {expect}");
            }
        }
        // SNR 0 dB → +3.01 dB
        let e0 = inj.emitters.iter().find(|e| e.snr_db == 0.0).unwrap();
        let r = rows.start + s.timestamps_ms[rows.clone()].partition_point(|&t| t < e0.start_ms);
        assert!((s.row(r)[e0.bin_lo] + 96.9897).abs() < 1e-3);
    }

    #[test]
    fn spread_over_all_hours_and_snr_levels_without_overlap() {
        let (mut s, ctx) = flat(6, 128);
        let n_rows = s.n_rows();
        let inj = inject(&mut s, &ctx, 0..n_rows, &cfg()).unwrap();
        let mut by_hour = [0usize; 24];
        let mut snr_hours = [[false; 24]; 3];
        for e in &inj.emitters {
            let h = TimeCtx::new(e.start_ms, 0).hour as usize;
            by_hour[h] += 1;
            snr_hours[e.snr_index][h] = true;
        }
        // 칸 하나에 하나씩: 겹침으로 버린 것이 없으면 시각마다 하루 하나
        assert_eq!(inj.dropped_overlap, 0);
        assert!(by_hour.iter().all(|&c| c == 6), "{by_hour:?}");
        // 6일 동안 SNR 마다 모든 시각을 한 번 이상 덮는다
        assert!(snr_hours.iter().all(|h| h.iter().all(|&x| x)));
        for (i, a) in inj.emitters.iter().enumerate() {
            assert!(a.end_ms - a.start_ms <= 60 * MS_PER_MINUTE);
            assert!((4..=8).contains(&(a.bin_hi - a.bin_lo)));
            for b in &inj.emitters[i + 1..] {
                let ov = a.start_ms < b.end_ms
                    && b.start_ms < a.end_ms
                    && a.bin_lo < b.bin_hi
                    && b.bin_lo < a.bin_hi;
                assert!(!ov, "emitters {} and {} overlap", a.id, b.id);
            }
        }
    }

    #[test]
    fn background_is_local_median_and_missing_is_respected() {
        let (mut s, ctx) = flat(1, 32);
        // 시간대마다 배경을 다르게: −100 + hour
        for (r, c) in ctx.iter().enumerate() {
            let h = c.hour as f32;
            s.row_mut(r).iter_mut().for_each(|v| *v = -100.0 + h);
        }
        // 05~06시 전체 결측
        for (r, c) in ctx.iter().enumerate() {
            if (5..7).contains(&c.hour) {
                s.row_mut(r).iter_mut().for_each(|v| *v = f32::NAN);
            }
        }
        let n_rows = s.n_rows();
        let c = InjectConfig {
            duration_minutes: (20, 20),
            ..cfg()
        };
        let inj = inject(&mut s, &ctx, 0..n_rows, &c).unwrap();
        for e in &inj.emitters {
            let h0 = TimeCtx::new(e.start_ms, 0).hour as f32;
            let h1 = TimeCtx::new(e.end_ms - 1, 0).hour as f32;
            // 배경 = 발자국 안 유효 값의 중앙값 → 걸친 시간대 값 사이
            assert!(-100.0 + h0 <= e.background_db && e.background_db <= -100.0 + h1);
            assert!(!(5.0..7.0).contains(&h0) || h1 >= 7.0);
        }
        // 05시 칸의 송신원(05:00~06:20)은 전부 결측이라 버려진다
        assert!(inj.dropped_missing >= 1);
        assert_eq!(s.db.iter().filter(|v| v.is_nan()).count(), 24 * 32);
    }
}
