//! 사전등록 §6: 합성 송신원 주입 일정, 진폭(N_ref), 핵심 타일(§6.5), 주입 적용.
//!
//! 일정은 날짜 창·대역·타일 기하·시드만으로 정하고(검증 값에 의존하지 않는다), 유효성 탈락은 나중에 적용한다.
//! 주입은 타일 수준에서 한다: 행 유효성은 묶음 안의 빈이 모두 공유하므로, 타일의 유효 셀 평균에 대한
//! 선형 전력 합은 `P · ovt · mean_valid(ovf)` 와 같다(`Cell::contrib`).

use super::grid::Grid;
use super::quant::lower_quantile_sorted;
use crate::delta::rng::Rng;

/// §6.2: 한 시드 일정의 난수 스트림 이름(고정).
// 이 이름은 일정 난수의 씨앗에 들어간다. 바꾸면 모든 일정이 바뀌므로 문서 버전이 올라가도 그대로 둔다.
const STREAM_NAME: &str = "gate-schedule-v0.3-draft";
/// §6.2: fc 재추첨 최대 횟수.
pub const MAX_FC_TRIES: usize = 100;
/// §6.2: 대역폭 단위 배수(타일 폭의 배수).
pub const BW_TILE_MULTIPLES: [usize; 4] = [1, 2, 4, 8];

/// 한 타일이 사건과 맺는 관계.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cell {
    /// 타일 인덱스 `k·J + j`.
    pub idx: usize,
    /// 타일 면적 중 사건이 덮은 비율(§6.5 핵심 판정).
    pub cover: f64,
    /// 타일 평균 전력에 더해질 사건 전력의 배율(P 곱하기 전). 무효 타일은 0.
    pub contrib: f64,
}

#[derive(Debug, Clone)]
pub struct Event {
    /// 시작하는 날(격자 날 번호).
    pub day: usize,
    /// 시작 시각(UTC ms)과 길이.
    pub t0_ms: i64,
    pub dur_ms: i64,
    /// 대역 `[f_lo, f_hi)` (Hz).
    pub f_lo_hz: f64,
    pub f_hi_hz: f64,
    /// §6.1: 사건 기준 잡음 N_ref,e (선형).
    pub nref_e: f64,
    /// 사건이 덮는 타일 전체(무효 포함).
    pub cells: Vec<Cell>,
    /// 핵심 타일 중 유효한 것의 인덱스 목록(채점 대상).
    pub core_valid: Vec<usize>,
    /// 핵심 타일 전체 수(유효 여부 무관).
    pub core_total: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DropCounts {
    /// 주파수 대역이 좁아 fc 를 둘 수 없었다.
    pub no_room: usize,
    /// 100 번 재추첨해도 겹침을 피하지 못했다.
    pub overlap: usize,
    /// 평가 창 끝을 넘는다.
    pub past_end: usize,
    /// 시작 날이 §2.4 무효 날이다.
    pub invalid_day: usize,
    /// 핵심 타일의 50 % 미만이 유효하다.
    pub invalid_core: usize,
    /// 최종적으로 남은 사건 수.
    pub kept: usize,
}

#[derive(Debug, Clone)]
pub struct Schedule {
    pub seed: u64,
    /// 채점에 쓰는 사건(유효성 통과).
    pub events: Vec<Event>,
    pub drops: DropCounts,
}

/// 사건의 기하(시각·대역·날)만. 값 유효성에 의존하지 않으므로 평가 값을 읽기 전에 동결할 수 있다.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Proposal {
    pub day: usize,
    pub t0_ms: i64,
    pub dur_ms: i64,
    pub f_lo_hz: f64,
    pub f_hi_hz: f64,
}

/// 한 시드의 제안 일정. 유효성 드롭(`invalid_*`)은 값이 있을 때 `Schedule::from_proposals` 에서 센다.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Proposals {
    pub seed: u64,
    pub items: Vec<Proposal>,
    /// 기하 단계에서 센 드롭(`no_room`, `overlap`, `past_end`)만 채운다.
    pub drops: DropCounts,
}

#[derive(Clone, Copy)]
struct Placed {
    t0: i64,
    t1: i64,
    f0: f64,
    f1: f64,
}

fn overlap(a0: f64, a1: f64, b0: f64, b1: f64) -> f64 {
    (a1.min(b1) - a0.max(b0)).max(0.0)
}

impl Schedule {
    /// 기하 제안 일정(값을 읽지 않는다). `days` 는 채점 날짜 범위(격자 날 번호).
    pub fn propose(g: &Grid, days: std::ops::Range<usize>, seed: u64) -> Result<Proposals, String> {
        if g.channelized {
            return Self::propose_channels(g, days, seed);
        }
        Self::propose_bins(g, days, seed)
    }

    /// 제안 일정에 유효성 규칙을 적용해 채점용 사건을 만든다(§2.4, §6.5). N_ref 는 맞춤 구간의 값이다.
    pub fn from_proposals(g: &Grid, props: &Proposals, nref: &[f64]) -> Result<Schedule, String> {
        if nref.len() != g.j_count {
            return Err("N_ref length does not match the frequency tiles".into());
        }
        let mut drops = props.drops;
        let mut out = Vec::new();
        for p in &props.items {
            match build_event(g, p.day, p.t0_ms, p.dur_ms, p.f_lo_hz, p.f_hi_hz, nref) {
                Ok(ev) => out.push(ev),
                Err(Drop::InvalidDay) => drops.invalid_day += 1,
                Err(Drop::InvalidCore) => drops.invalid_core += 1,
            }
        }
        drops.kept = out.len();
        Ok(Schedule {
            seed: props.seed,
            events: out,
            drops,
        })
    }

    /// §6.2 일정(제안 + 유효성 적용). 기존 호출자와 시험이 쓴다.
    pub fn build(
        g: &Grid,
        days: std::ops::Range<usize>,
        seed: u64,
        nref: &[f64],
    ) -> Result<Schedule, String> {
        let props = Self::propose(g, days, seed)?;
        Self::from_proposals(g, &props, nref)
    }

    /// §6.2 일정. `days` 는 채점 날짜 범위(격자 날 번호), `nref` 는 맞춤 구간의 N_ref(j).
    /// 채널형 격자(§4.1)면 채널 하나에 주입하는 일정을 만든다.
    fn propose_bins(
        g: &Grid,
        days: std::ops::Range<usize>,
        seed: u64,
    ) -> Result<Proposals, String> {
        if days.end > g.n_days || days.start >= days.end {
            return Err("scored days outside the grid".into());
        }
        let mut rng = Rng::stream(seed, STREAM_NAME);
        let (band_lo, band_hi) = g.band_hz();
        let w_hz = (g.n_f as f64) * g.bin_hz; // 타일 폭
        let dt = g.dt_ms;
        let d_min = (60_000i64).max(3 * dt) as f64;
        let d_max = (1_800_000f64).max(10.0 * d_min);
        let end_ms = g.day_start_ms(days.end);

        let mut placed: Vec<Placed> = Vec::new();
        let mut items: Vec<Proposal> = Vec::new();
        let mut drops = DropCounts::default();
        for d in days.clone() {
            // 사건: 날의 UTC 시각 시간마다 하나(서머타임 날은 23 또는 25 개)
            let n_h = (g.day_start_ms(d + 1) - g.day_start_ms(d)) / 3_600_000;
            for i in 0..n_h {
                let u_start = rng.uniform();
                let u_dur = rng.uniform();
                let bw_idx = rng.below(BW_TILE_MULTIPLES.len());
                let bw = BW_TILE_MULTIPLES[bw_idx] as f64 * w_hz;
                let t0 = g.day_start_ms(d) + i * 3_600_000 + (u_start * 3_600_000.0).floor() as i64;
                let dur = (d_min * (d_max / d_min).powf(u_dur)).round() as i64;
                let lo = band_lo + bw / 2.0 + w_hz;
                let hi = band_hi - bw / 2.0 - w_hz;
                if lo > hi {
                    drops.no_room += 1;
                    continue;
                }
                if t0 + dur > end_ms {
                    drops.past_end += 1;
                    // 창 밖 사건은 겹침에도 참여하지 않는다(일정에 들어가지 않음)
                    continue;
                }
                // fc 추첨: 겹침 규칙 — 확장 사각형(시간 ±1 프레임, 주파수 ±1 타일)이 앞선 사건과 겹치면 재추첨
                let mut fc = None;
                for _ in 0..MAX_FC_TRIES {
                    let cand = lo + rng.uniform() * (hi - lo);
                    let c0 = cand - bw / 2.0 - w_hz;
                    let c1 = cand + bw / 2.0 + w_hz;
                    let tt0 = t0 - dt;
                    let tt1 = t0 + dur + dt;
                    let clash = placed
                        .iter()
                        .any(|p| tt0 < p.t1 && p.t0 < tt1 && c0 < p.f1 && p.f0 < c1);
                    if !clash {
                        fc = Some(cand);
                        break;
                    }
                }
                let Some(fc) = fc else {
                    drops.overlap += 1;
                    continue;
                };
                let f_lo = fc - bw / 2.0;
                let f_hi = fc + bw / 2.0;
                placed.push(Placed {
                    t0,
                    t1: t0 + dur,
                    f0: f_lo,
                    f1: f_hi,
                });
                items.push(Proposal {
                    day: d,
                    t0_ms: t0,
                    dur_ms: dur,
                    f_lo_hz: f_lo,
                    f_hi_hz: f_hi,
                });
            }
        }
        Ok(Proposals { seed, items, drops })
    }

    /// §4.1 채널형: 사건은 채널 하나(주파수 타일 하나 전체)에 주입한다. 대역폭 추첨·가드 없음.
    /// 겹침 규칙은 같은 채널 안에서만, 시간으로 한 프레임 넓혀 적용한다. 겹치면 채널을 다시 뽑는다(최대 100 회).
    fn propose_channels(
        g: &Grid,
        days: std::ops::Range<usize>,
        seed: u64,
    ) -> Result<Proposals, String> {
        if days.end > g.n_days || days.start >= days.end {
            return Err("scored days outside the grid".into());
        }
        let mut rng = Rng::stream(seed, STREAM_NAME);
        let dt = g.dt_ms;
        let d_min = (60_000i64).max(3 * dt) as f64;
        let d_max = (1_800_000f64).max(10.0 * d_min);
        let end_ms = g.day_start_ms(days.end);
        let mut placed: Vec<(usize, i64, i64)> = Vec::new();
        let mut items: Vec<Proposal> = Vec::new();
        let mut drops = DropCounts::default();
        for d in days.clone() {
            let n_h = (g.day_start_ms(d + 1) - g.day_start_ms(d)) / 3_600_000;
            for i in 0..n_h {
                let u_start = rng.uniform();
                let u_dur = rng.uniform();
                let t0 = g.day_start_ms(d) + i * 3_600_000 + (u_start * 3_600_000.0).floor() as i64;
                let dur = (d_min * (d_max / d_min).powf(u_dur)).round() as i64;
                if t0 + dur > end_ms {
                    drops.past_end += 1;
                    continue;
                }
                let tt0 = t0 - dt;
                let tt1 = t0 + dur + dt;
                let mut chosen = None;
                for _ in 0..MAX_FC_TRIES {
                    let j = rng.below(g.j_count);
                    let clash = placed
                        .iter()
                        .any(|&(pj, p0, p1)| pj == j && tt0 < p1 && p0 < tt1);
                    if !clash {
                        chosen = Some(j);
                        break;
                    }
                }
                let Some(j) = chosen else {
                    drops.overlap += 1;
                    continue;
                };
                placed.push((j, t0, t0 + dur));
                let f_lo = g.freq_start_hz + j as f64 * g.bin_hz;
                let f_hi = f_lo + g.bin_hz;
                items.push(Proposal {
                    day: d,
                    t0_ms: t0,
                    dur_ms: dur,
                    f_lo_hz: f_lo,
                    f_hi_hz: f_hi,
                });
            }
        }
        Ok(Proposals { seed, items, drops })
    }
}

enum Drop {
    InvalidDay,
    InvalidCore,
}

fn build_event(
    g: &Grid,
    day: usize,
    t0: i64,
    dur: i64,
    f_lo: f64,
    f_hi: f64,
    nref: &[f64],
) -> Result<Event, Drop> {
    if !g.day_ok[day] {
        return Err(Drop::InvalidDay);
    }
    let dt = g.dt_ms;
    let jn = g.j_count;
    let nf = g.n_f;
    let t_base = g.frame_ts[0];
    let k_lo = ((t0 - t_base).div_euclid(dt)).max(0) as usize;
    let k_hi_f = ((t0 + dur - t_base) as f64 / dt as f64).ceil() as i64;
    let k_hi = (k_hi_f.max(0) as usize).min(g.n_frames);
    let b_lo = (((f_lo - g.freq_start_hz) / g.bin_hz).floor().max(0.0)) as usize;
    let b_hi = ((((f_hi - g.freq_start_hz) / g.bin_hz).ceil()).max(0.0) as usize).min(g.n_bins);
    let j_lo = b_lo / nf;
    let j_hi = (b_hi.div_ceil(nf)).min(jn);

    let mut cells = Vec::new();
    let mut core_valid = Vec::new();
    let mut core_total = 0usize;
    let mut core_js: Vec<usize> = Vec::new();
    for k in k_lo..k_hi {
        let fs = g.frame_ts[k];
        let ovt = (((fs + dt).min(t0 + dur)) - fs.max(t0)).max(0) as f64 / dt as f64;
        if ovt <= 0.0 {
            continue;
        }
        for j in j_lo..j_hi {
            let mut sum_all = 0.0;
            let mut sum_valid = 0.0;
            // §6.1: 분모는 타일의 전체 유효 빈 수다(사건과 겹친 빈만 세면 1/16 덮음이 기여 1 이 된다).
            let mut n_valid = 0usize;
            for b in j * nf..(j + 1) * nf {
                let is_valid_bin = g.bin_valid[k * g.n_bins + b];
                if is_valid_bin {
                    n_valid += 1;
                }
                let lo = g.freq_start_hz + b as f64 * g.bin_hz;
                let ovf = overlap(lo, lo + g.bin_hz, f_lo, f_hi) / g.bin_hz;
                if ovf <= 0.0 {
                    continue;
                }
                sum_all += ovf;
                if is_valid_bin {
                    sum_valid += ovf;
                }
            }
            if sum_all <= 0.0 {
                continue;
            }
            let idx = g.idx(k, j);
            let cover = ovt * sum_all / nf as f64;
            let valid = g.valid[idx];
            // 무효 타일은 주입 전력을 받지 않는다(평균에서 빠진다)
            let contrib = if valid && n_valid > 0 {
                ovt * sum_valid / n_valid as f64
            } else {
                0.0
            };
            cells.push(Cell {
                idx,
                cover,
                contrib,
            });
            if cover >= 0.5 - 1e-12 {
                core_total += 1;
                core_js.push(j);
                if valid {
                    core_valid.push(idx);
                }
            }
        }
    }
    if core_total == 0 || 2 * core_valid.len() < core_total {
        return Err(Drop::InvalidCore);
    }
    // §6.1: N_ref,e = 핵심 타일이 있는 주파수 타일들의 N_ref(j) 하위 중앙값
    core_js.sort_unstable();
    core_js.dedup();
    let mut vals: Vec<f64> = core_js.iter().map(|&j| nref[j]).collect();
    vals.sort_unstable_by(f64::total_cmp);
    let nref_e = lower_quantile_sorted(&vals, 0.5).ok_or(Drop::InvalidCore)?;
    Ok(Event {
        day,
        t0_ms: t0,
        dur_ms: dur,
        f_lo_hz: f_lo,
        f_hi_hz: f_hi,
        nref_e,
        cells,
        core_valid,
        core_total,
    })
}

/// 사건들을 `snr_db` 로 주입한 타일 dB 배열(길이 n_frames·J). 무효 타일은 NaN 그대로.
/// 사건 전력 `P = 10^(s/10) · N_ref,e` 를 `contrib` 배율로 타일 평균 선형 전력에 더한다.
pub fn inject(g: &Grid, events: &[Event], snr_db: f64) -> Vec<f64> {
    let mut y = g.y.clone();
    let scale = 10f64.powf(snr_db / 10.0);
    let mut touched: Vec<usize> = Vec::new();
    for e in events {
        let p = scale * e.nref_e;
        for c in &e.cells {
            if c.contrib > 0.0 {
                y[c.idx] += p * c.contrib;
                touched.push(c.idx);
            }
        }
    }
    let mut x = g.x.clone();
    touched.sort_unstable();
    touched.dedup();
    for i in touched {
        x[i] = 10.0 * y[i].log10();
    }
    x
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 채널형 시험 격자: `days` 일(2020-10-30 시작, 서머타임 없는 날), 10 s 간격, 3 채널, 값 0 dB.
    fn channel_series(days: i64) -> PsdSeries {
        use crate::delta::series::{MS_PER_DAY, days_from_civil};
        let t0 = days_from_civil(2020, 10, 30) * MS_PER_DAY + 6 * 3_600_000; // 2020-10-30 00:00 MDT = 06:00 UTC
        let n = (days * 8_640) as usize;
        PsdSeries {
            n_bins: 3,
            freq_start_hz: 2412e6,
            freq_step_hz: 25e6,
            tz_offset_minutes: -360,
            quantity: None,
            source: serde_json::json!({"kind": "channelized", "tz": "America/Denver"}),
            timestamps_ms: (0..n as i64).map(|k| t0 + k * 10_000).collect(),
            db: vec![0.0f32; n * 3],
        }
    }
    use crate::delta::gate::grid::Grid;
    use crate::delta::series::{MS_PER_DAY, PsdSeries};

    /// 3 일, 하루 288 프레임(5 분), 빈 64 개(n_f = 2, J = 32), 모든 셀 0 dB(선형 1).
    fn flat(days: usize) -> PsdSeries {
        let per_day = 288usize;
        let n_bins = 64usize;
        let step = MS_PER_DAY / per_day as i64;
        let base = 1_767_571_200_000i64; // 2026-01-05 00:00 UTC
        let n_rows = days * per_day;
        PsdSeries {
            n_bins,
            freq_start_hz: 1e9,
            freq_step_hz: 1e6,
            tz_offset_minutes: 0,
            quantity: None,
            source: serde_json::Value::Null,
            timestamps_ms: (0..n_rows as i64).map(|r| base + r * step).collect(),
            db: vec![0.0; n_rows * n_bins],
        }
    }

    #[test]
    fn injected_tile_gets_exactly_snr_times_nref_when_fully_covered() {
        // 빈 64 개 중 전 대역 사건을 한 개만 만들기는 어려우므로, 사건 하나를 직접 구성한다.
        let s = flat(2);
        let g = Grid::build(&s).unwrap();
        let nref = g.n_ref(g.day_frames(0)).unwrap();
        // 날 1 의 정오 근처, 대역 중앙, 길이 1 시간 — 완전 덮인 타일이 존재한다
        let t0 = g.day_start_ms(1) + 12 * 3_600_000;
        let (lo, _hi) = g.band_hz();
        let f_lo = lo + 10.0 * g.bin_hz;
        let f_hi = lo + 42.0 * g.bin_hz; // 32 빈 = 16 타일
        let ev = build_event(&g, 1, t0, 3_600_000, f_lo, f_hi, &nref)
            .ok()
            .expect("event kept");
        // 완전 덮인 타일(cover = 1)에는 contrib = 1 이 있어야 한다.
        let full: Vec<&Cell> = ev
            .cells
            .iter()
            .filter(|c| (c.cover - 1.0).abs() < 1e-12)
            .collect();
        assert!(!full.is_empty());
        assert!(full.iter().all(|c| (c.contrib - 1.0).abs() < 1e-12));
        // SNR 10 dB 주입 → 완전 덮인 타일의 선형 전력은 y0 + 10·N_ref,e
        let x = inject(&g, std::slice::from_ref(&ev), 10.0);
        let i = full[0].idx;
        // 빈 전력 0 dB → 선형 1. 주입 후 선형 = 1 + 10^(10/10)·N_ref,e
        let expect = 10.0 * (1.0 + 10.0 * ev.nref_e).log10();
        assert!((x[i] - expect).abs() < 1e-9, "{} vs {}", x[i], expect);
    }

    /// 512 빈(n_f = 16, J = 32) 짜리 평탄 시리즈.
    fn flat_512(days: usize) -> PsdSeries {
        let per_day = 288usize;
        let n_bins = 512usize;
        let step = MS_PER_DAY / per_day as i64;
        let base = 1_767_571_200_000i64;
        let n_rows = days * per_day;
        PsdSeries {
            n_bins,
            freq_start_hz: 1e9,
            freq_step_hz: 1e6,
            tz_offset_minutes: 0,
            quantity: None,
            source: serde_json::Value::Null,
            timestamps_ms: (0..n_rows as i64).map(|r| base + r * step).collect(),
            db: vec![0.0; n_rows * n_bins],
        }
    }

    #[test]
    fn partial_tile_coverage_is_diluted_by_all_valid_bins_of_the_tile() {
        // 타일 = 16 빈. 빈 15 한 개(1/16) 와 빈 16..31(완전 덮음 타일 1) 을 덮는 사건.
        // 타일 0 의 기여는 ovt·(1/16) 이어야 한다(예전 코드는 1 을 줬다).
        let s = flat_512(2);
        let g = Grid::build(&s).unwrap();
        let nref = g.n_ref(g.day_frames(0)).unwrap();
        let t0 = g.day_start_ms(1) + 12 * 3_600_000;
        let f_at = |b: usize| g.freq_start_hz + b as f64 * g.bin_hz;
        let ev = build_event(&g, 1, t0, 3_600_000, f_at(15), f_at(32), &nref)
            .ok()
            .expect("event kept");
        let jn = g.j_count;
        // 타일 0 은 1/16, 타일 1 은 완전 덮음인 프레임 하나를 고른다.
        let k = ev
            .cells
            .iter()
            .find(|c| c.idx % jn == 1 && (c.cover - 1.0).abs() < 1e-12)
            .expect("full tile")
            .idx
            / jn;
        let part = ev
            .cells
            .iter()
            .find(|c| c.idx == k * jn)
            .expect("partial tile");
        assert!(
            (part.cover - 1.0 / 16.0).abs() < 1e-9,
            "cover {}",
            part.cover
        );
        assert!(
            (part.contrib - 1.0 / 16.0).abs() < 1e-9,
            "contrib {} should be 1/16 (ovt = 1)",
            part.contrib
        );
        // 1/2 덮음: 빈 8..24 → 타일 0 과 1 모두 8/16.
        let ev2 = build_event(&g, 1, t0, 3_600_000, f_at(8), f_at(24), &nref)
            .ok()
            .expect("event kept");
        for j in 0..2usize {
            let c = ev2.cells.iter().find(|c| c.idx % jn == j).unwrap();
            assert!((c.cover - 0.5).abs() < 1e-9);
            assert!(
                (c.contrib - 0.5).abs() < 1e-9,
                "j {j}: contrib {}",
                c.contrib
            );
        }
    }

    #[test]
    fn core_rule_and_no_overlap_on_a_dense_schedule() {
        let s = flat(3);
        let g = Grid::build(&s).unwrap();
        let nref = g.n_ref(g.day_frames(0)).unwrap();
        let sch = Schedule::build(&g, 1..3, 101, &nref).unwrap();
        // 날짜 두 개 × 24 시간 = 48 개의 시도 중 대부분이 남아야 한다(무효 날 없음)
        assert!(sch.drops.kept >= 40, "{:?}", sch.drops);
        assert_eq!(sch.drops.invalid_day, 0);
        // 모든 사건은 핵심 타일이 있고, 핵심 타일 중 무효는 없다(전부 유효)
        for e in &sch.events {
            assert!(e.core_total >= 1);
            assert_eq!(e.core_valid.len(), e.core_total);
            assert!(e.nref_e > 0.0);
            assert!(e.dur_ms >= 900_000 && e.dur_ms <= 9_000_000);
        }
        // 같은 시드는 같은 일정, 다른 시드는 다른 일정
        let again = Schedule::build(&g, 1..3, 101, &nref).unwrap();
        assert_eq!(again.events.len(), sch.events.len());
        assert!(
            again
                .events
                .iter()
                .zip(&sch.events)
                .all(|(a, b)| a.t0_ms == b.t0_ms && a.f_lo_hz == b.f_lo_hz)
        );
        let other = Schedule::build(&g, 1..3, 102, &nref).unwrap();
        assert!(
            other
                .events
                .iter()
                .zip(&sch.events)
                .any(|(a, b)| a.t0_ms != b.t0_ms)
        );
    }

    #[test]
    fn invalid_core_events_are_dropped_before_scoring() {
        // 날 1 전체 결측 → 날짜 무효 → 그 날의 사건은 모두 invalid_day 로 빠진다
        let mut s = flat(3);
        let per_day = 288usize;
        let n_bins = 64usize;
        for r in per_day..2 * per_day {
            for b in 0..n_bins {
                s.db[r * n_bins + b] = f32::NAN;
            }
        }
        let g = Grid::build(&s).unwrap();
        assert!(!g.day_ok[1]);
        let nref = g.n_ref(g.day_frames(0)).unwrap();
        let sch = Schedule::build(&g, 0..3, 101, &nref).unwrap();
        assert!(sch.drops.invalid_day >= 20);
        assert!(sch.events.iter().all(|e| e.day != 1));
    }

    /// 채널형 격자(§4.1): 사건마다 채널 하나, 같은 채널 안에서 시간 겹침 없음, 사건 수는 날짜 × 시간.
    #[test]
    fn channelized_events_occupy_one_channel_and_do_not_overlap_within_it() {
        let s = channel_series(2);
        let g = Grid::build(&s).unwrap();
        let nref = vec![1.0; g.j_count];
        let sch = Schedule::build(&g, 0..g.n_days, 1, &nref).unwrap();
        assert!(!sch.events.is_empty());
        assert!(sch.events.len() <= 48);
        let mut seen = std::collections::BTreeSet::new();
        for e in &sch.events {
            let js: std::collections::BTreeSet<usize> =
                e.cells.iter().map(|c| c.idx % g.j_count).collect();
            assert_eq!(js.len(), 1, "event spans channels {js:?}");
            seen.insert(*js.iter().next().unwrap());
        }
        assert!(seen.len() > 1, "all events on one channel");
        // 같은 채널 안 시간 겹침(프레임 1 개 넓힘) 없음
        for (i, a) in sch.events.iter().enumerate() {
            for b in &sch.events[i + 1..] {
                let ja = a.cells[0].idx % g.j_count;
                let jb = b.cells[0].idx % g.j_count;
                if ja == jb {
                    let dt = g.dt_ms;
                    let overlap = a.t0_ms - dt < b.t0_ms + b.dur_ms + dt
                        && b.t0_ms - dt < a.t0_ms + a.dur_ms + dt;
                    assert!(!overlap, "events {i} and another overlap on channel {ja}");
                }
            }
        }
    }

    /// 채널형 사건은 핵심 타일 하나(채널)에만 덮이고, 주입은 그 채널의 타일에만 닿는다.
    #[test]
    fn channelized_injection_touches_only_the_event_channel() {
        let s = channel_series(2);
        let g = Grid::build(&s).unwrap();
        let sch = Schedule::build(&g, 0..g.n_days, 2, &vec![1.0; g.j_count]).unwrap();
        let e = &sch.events[0];
        let y = inject(&g, std::slice::from_ref(e), 10.0);
        let ch = e.cells[0].idx % g.j_count;
        // inject 는 dB 배열을 돌려준다(g.x 와 같은 단위)
        for (i, (&a, &b)) in g.x.iter().zip(&y).enumerate() {
            if i % g.j_count != ch {
                assert_eq!(a, b, "tile {i} off the event channel changed");
            }
        }
    }
}
