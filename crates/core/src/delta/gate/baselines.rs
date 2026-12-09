//! 사전등록 §5: 기준선 B0-static, T1-diurnal, T2-recent, T3-hybrid, B0-clutter 와 퍼짐 추정 방식(§5.0).
//!
//! 모든 기준선은 같은 형태의 `z = (x − μ)/max(σ, σ_min)` 점수를 낸다(한쪽 검정, 증가만 경보).
//! 온라인 기준선(T2, T3, B0-clutter)은 `t_k` 이전 표본만으로 `μ, σ` 를 정한다. T2·T3 는 UTC 정렬 재평가 시점(§5.4)에서만 갱신한다.
//! 무효 타일은 갱신하지 않는다(§2.4). B0-clutter 의 프레임 카운터는 무효 프레임에도 진행한다.

use super::grid::Grid;
use super::quant::{Q_STEP, WHist, lower_quantile_sorted, q_index, q_value};

/// §5.0: σ_min = max(q, 0.1 dB). 합성 데이터는 양자화 없는 부동소수점이라 q = 0.
pub const SIGMA_MIN_DB: f64 = 0.1;
/// §5.4: 가중 표본 30 개 전까지는 B0-static 값을 쓴다.
pub const WARMUP_SAMPLES: u32 = 30;
/// 시간 칸 수: 시각 24 × (평일, 주말·공휴일).
pub const CELLS: usize = 48;
/// §5.3: 칸 표본을 쓰려면 서로 다른 날 4 개 이상이 필요하다.
pub const MIN_CELL_DAYS: usize = 4;
/// §5.4: 시간 칸 안에서 날짜별 유효 비율 기준.
pub const CELL_HOUR_VALID_FRACTION: f64 = 0.5;
/// §5.4: 지수 가중 기록을 다시 기준점으로 옮기는 지수 한계(2^400 은 f64 안에 든다).
const REBASE_EXPONENT: f64 = 400.0;
/// §5.4: 재평가 시점의 최소 간격(초 단위 60 s, ms).
const REEVAL_MIN_MS: i64 = 60_000;

const MAD_TO_SIGMA: f64 = 1.4826;
const Z90: f64 = 1.2816;
const Z95: f64 = 1.6449;

/// §5.0 퍼짐 추정 방식.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scale {
    Mad,
    Q90,
    Q95,
    /// 시간 국소 기준선만(T1, T2, T3): max(자기 MAD, B0-static MAD).
    Floor,
}

impl Scale {
    pub fn name(self) -> &'static str {
        match self {
            Scale::Mad => "mad",
            Scale::Q90 => "q90",
            Scale::Q95 => "q95",
            Scale::Floor => "floor",
        }
    }

    /// 배열 인덱스(0 mad, 1 q90, 2 q95, 3 floor).
    pub fn index(self) -> usize {
        match self {
            Scale::Mad => 0,
            Scale::Q90 => 1,
            Scale::Q95 => 2,
            Scale::Floor => 3,
        }
    }
}

/// 튜닝 격자와 평가에서 쓰는 기준선 설정.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Method {
    /// B0-static: 퍼짐 추정 mad / q90 / q95.
    B0 { scale: Scale },
    /// T1-diurnal: 시간 칸(시각 × 평일/주말). 퍼짐은 네 가지 모두.
    T1 { scale: Scale },
    /// T2-recent: 반감기 `half_life_h`(시간), 제외 문턱 `excl`(∞ = 제외 없음).
    T2 {
        half_life_h: f64,
        excl: f64,
        scale: Scale,
    },
    /// T3-hybrid: T1 의 시간 프로파일 + 최근 잔차 중앙값 δ_j.
    /// 퍼짐 σ 는 T1 의 σ 를 그대로 쓴다(scale 은 그 T1 적합의 추정 방식).
    T3 {
        half_life_h: f64,
        excl: f64,
        scale: Scale,
    },
    /// B0-clutter: B0-static 점수 위에 지속 마스크. `base` 는 B0 의 퍼짐 방식.
    Clutter {
        base: Scale,
        p_time_s: f64,
        tau_learn: f64,
        leak: u32,
    },
}

impl Method {
    pub fn family(&self) -> &'static str {
        match self {
            Method::B0 { .. } => "B0-static",
            Method::T1 { .. } => "T1-diurnal",
            Method::T2 { .. } => "T2-recent",
            Method::T3 { .. } => "T3-hybrid",
            Method::Clutter { .. } => "B0-clutter",
        }
    }

    /// 보고용 설명(영어, 공개 출력).
    pub fn describe(&self) -> String {
        match *self {
            Method::B0 { scale } => format!("B0-static scale={}", scale.name()),
            Method::T1 { scale } => format!("T1-diurnal scale={}", scale.name()),
            Method::T2 {
                half_life_h,
                excl,
                scale,
            } => format!(
                "T2-recent H={}h tau_excl={} scale={}",
                half_life_h,
                fmt_excl(excl),
                scale.name()
            ),
            Method::T3 {
                half_life_h,
                excl,
                scale,
            } => format!(
                "T3-hybrid H={}h tau_excl={} scale={}",
                half_life_h,
                fmt_excl(excl),
                scale.name()
            ),
            Method::Clutter {
                base,
                p_time_s,
                tau_learn,
                leak,
            } => format!(
                "B0-clutter base={} P_time={}s tau_learn={} L={}",
                base.name(),
                p_time_s,
                tau_learn,
                leak
            ),
        }
    }

    /// 퍼짐 방식(보고용 묶음). Clutter 는 base 를 쓴다.
    pub fn scale(&self) -> Scale {
        match *self {
            Method::B0 { scale }
            | Method::T1 { scale }
            | Method::T2 { scale, .. }
            | Method::T3 { scale, .. } => scale,
            Method::Clutter { base, .. } => base,
        }
    }
}

fn fmt_excl(e: f64) -> String {
    if e.is_infinite() {
        "none".into()
    } else {
        format!("{e}")
    }
}

/// 맞춤 구간에서 적합한 정적 부분. B0-static, T1 칸(폴백 포함).
#[derive(Debug, Clone)]
pub struct Fit {
    /// B0 위치 μ_j.
    pub mu_b0: Vec<f64>,
    /// B0 퍼짐 σ_j: [mad, q90, q95].
    pub sig_b0: [Vec<f64>; 3],
    /// T1 위치 μ_{j,c}.
    pub t1_mu: Vec<[f64; CELLS]>,
    /// T1 퍼짐 σ_{j,c}: [mad, q90, q95, floor].
    pub t1_sig: [Vec<[f64; CELLS]>; 4],
    /// §5.3 폴백 횟수(이 적합의 칸 기준).
    pub fallback: FallbackCounts,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FallbackCounts {
    /// 전체 (타일, 칸) 수.
    pub cells: usize,
    /// 같은 시각 양쪽 날짜 합친 칸으로 대체된 수.
    pub pooled: usize,
    /// B0-static 으로 대체된 수.
    pub b0: usize,
}

/// 표본 한 묶음의 위치와 세 가지 퍼짐(§5.0). `v` 는 정렬한다.
fn sample_stats(v: &mut [f64]) -> Option<(f64, [f64; 3])> {
    v.sort_unstable_by(f64::total_cmp);
    let mu = lower_quantile_sorted(v, 0.5)?;
    let mut dev: Vec<f64> = v.iter().map(|x| (x - mu).abs()).collect();
    dev.sort_unstable_by(f64::total_cmp);
    let mad = lower_quantile_sorted(&dev, 0.5)?;
    let q90 = lower_quantile_sorted(v, 0.9)?;
    let q95 = lower_quantile_sorted(v, 0.95)?;
    Some((
        mu,
        [
            MAD_TO_SIGMA * mad,
            ((q90 - mu) / Z90).max(0.0),
            ((q95 - mu) / Z95).max(0.0),
        ],
    ))
}

pub fn cell_of(hour: u8, weekend: bool) -> usize {
    hour as usize * 2 + weekend as usize
}

impl Fit {
    /// `fit_days` 의 유효 타일로 B0-static 과 T1 칸을 적합한다(§5.1, §5.3).
    pub fn new(g: &Grid, fit_days: std::ops::Range<usize>) -> Result<Fit, String> {
        if fit_days.end > g.n_days || fit_days.start >= fit_days.end {
            return Err("fit days outside the grid".into());
        }
        let jn = g.j_count;
        let nd = fit_days.len();
        // 날짜·시각별 유효 프레임 수(§5.3 "50 % 이상 유효")
        let mut cell_samples: Vec<Vec<Vec<f64>>> = vec![vec![Vec::new(); CELLS]; jn];
        let mut hour_pool: Vec<Vec<Vec<f64>>> = vec![vec![Vec::new(); 24]; jn];
        let mut all: Vec<Vec<f64>> = vec![Vec::new(); jn];
        let mut valid_cnt = vec![0u32; jn * nd * 24];
        let mut total_cnt = vec![0u32; nd * 24];
        for (di, d) in fit_days.clone().enumerate() {
            let weekend = g.day_is_weekend(d);
            for k in g.day_frames(d) {
                let h = g.hour[k] as usize;
                total_cnt[di * 24 + h] += 1;
                let c = cell_of(h as u8, weekend);
                for j in 0..jn {
                    let i = g.idx(k, j);
                    if g.valid[i] {
                        let x = g.x[i];
                        all[j].push(x);
                        cell_samples[j][c].push(x);
                        hour_pool[j][h].push(x);
                        valid_cnt[(j * nd + di) * 24 + h] += 1;
                    }
                }
            }
        }
        // 칸별 자격 날짜 수
        let qualifies = |j: usize, di: usize, h: usize| -> bool {
            let tot = total_cnt[di * 24 + h];
            tot > 0
                && (valid_cnt[(j * nd + di) * 24 + h] as f64)
                    >= CELL_HOUR_VALID_FRACTION * tot as f64
        };
        let mut mu_b0 = vec![0.0; jn];
        let mut sig_b0 = [vec![0.0; jn], vec![0.0; jn], vec![0.0; jn]];
        let mut t1_mu = vec![[0.0; CELLS]; jn];
        let mut t1_sig = [
            vec![[0.0; CELLS]; jn],
            vec![[0.0; CELLS]; jn],
            vec![[0.0; CELLS]; jn],
            vec![[0.0; CELLS]; jn],
        ];
        let mut fallback = FallbackCounts::default();
        for j in 0..jn {
            let (mu0, s0) = sample_stats(&mut all[j])
                .ok_or_else(|| format!("no valid fit tiles for frequency tile {j}"))?;
            mu_b0[j] = mu0;
            for s in 0..3 {
                sig_b0[s][j] = s0[s];
            }
            // 칸 자격: 같은 날짜 유형에서 자격 날짜 ≥ 4
            let mut q_cell = [0usize; CELLS];
            let mut q_pool = [0usize; 24];
            for (di, d) in fit_days.clone().enumerate() {
                let wk = g.day_is_weekend(d) as usize;
                for h in 0..24 {
                    if qualifies(j, di, h) {
                        q_cell[h * 2 + wk] += 1;
                        q_pool[h] += 1;
                    }
                }
            }
            for c in 0..CELLS {
                let h = c / 2;
                fallback.cells += 1;
                let stats = if q_cell[c] >= MIN_CELL_DAYS {
                    let mut v = std::mem::take(&mut cell_samples[j][c]);
                    sample_stats(&mut v)
                } else if q_pool[h] >= MIN_CELL_DAYS {
                    fallback.pooled += 1;
                    // 시각 풀은 평일·주말 두 칸이 함께 쓰므로 비우지 않고 복사한다.
                    let mut v = hour_pool[j][h].clone();
                    sample_stats(&mut v)
                } else {
                    fallback.b0 += 1;
                    Some((mu0, s0))
                };
                let (mu, sig) = stats.ok_or_else(|| "empty cell sample".to_string())?;
                t1_mu[j][c] = mu;
                for s in 0..3 {
                    t1_sig[s][j][c] = sig[s];
                }
                t1_sig[3][j][c] = sig[0].max(s0[0]);
            }
        }
        Ok(Fit {
            mu_b0,
            sig_b0,
            t1_mu,
            t1_sig,
            fallback,
        })
    }

    /// B0 의 (μ, σ) — 퍼짐 방식 floor 는 mad 로 대체(폴백 규칙과 같다).
    fn b0_at(&self, j: usize, scale: Scale) -> (f64, f64) {
        let s = match scale {
            Scale::Mad | Scale::Floor => 0,
            Scale::Q90 => 1,
            Scale::Q95 => 2,
        };
        (self.mu_b0[j], self.sig_b0[s][j])
    }
}

/// §5.0: `max(σ, σ_min)`. `floor` 는 `g.sigma_floor_db` (= max(q, 0.1 dB)).
fn sigma_eff(sig: f64, floor: f64) -> f64 {
    sig.max(floor)
}

/// 기준선 점수. 반환 길이는 `end·J`, 무효 타일은 NaN, B0-clutter 마스크 타일은 −∞.
pub fn run_z(g: &Grid, x: &[f64], fit: &Fit, m: &Method, end: usize) -> Vec<f64> {
    assert!(end <= g.n_frames);
    match *m {
        Method::B0 { scale } => run_static(g, x, fit, scale, end),
        Method::T1 { scale } => run_t1(g, x, fit, scale, end),
        Method::T2 {
            half_life_h,
            excl,
            scale,
        } => run_recent(g, x, fit, half_life_h, excl, scale, false, end).0,
        Method::T3 {
            half_life_h,
            excl,
            scale,
        } => run_recent(g, x, fit, half_life_h, excl, scale, true, end).0,
        Method::Clutter {
            base,
            p_time_s,
            tau_learn,
            leak,
        } => {
            let z0 = run_static(g, x, fit, base, end);
            let p = clutter_p(p_time_s, g.dt_ms);
            clutter_mask(
                &z0,
                &g.valid[..end * g.j_count],
                g.j_count,
                p,
                tau_learn,
                leak,
                g.channelized,
            )
        }
    }
}

fn run_static(g: &Grid, x: &[f64], fit: &Fit, scale: Scale, end: usize) -> Vec<f64> {
    let jn = g.j_count;
    let mut z = vec![f64::NAN; end * jn];
    for k in 0..end {
        for j in 0..jn {
            let i = g.idx(k, j);
            if g.valid[i] {
                let (mu, sig) = fit.b0_at(j, scale);
                z[i] = (x[i] - mu) / sigma_eff(sig, g.sigma_floor_db);
            }
        }
    }
    z
}

fn run_t1(g: &Grid, x: &[f64], fit: &Fit, scale: Scale, end: usize) -> Vec<f64> {
    let jn = g.j_count;
    let s = scale.index();
    let mut z = vec![f64::NAN; end * jn];
    for k in 0..end {
        let c = cell_of(g.hour[k], g.weekend[k]);
        for j in 0..jn {
            let i = g.idx(k, j);
            if g.valid[i] {
                z[i] = (x[i] - fit.t1_mu[j][c]) / sigma_eff(fit.t1_sig[s][j][c], g.sigma_floor_db);
            }
        }
    }
    z
}

/// §5.2 기준 지속 파라미터 `P = clamp(round(P_time/Δt_tile), 2, 65535)`.
pub fn clutter_p(p_time_s: f64, dt_ms: i64) -> u32 {
    let dt_s = dt_ms as f64 / 1000.0;
    let p = (p_time_s / dt_s).round();
    p.clamp(2.0, 65535.0) as u32
}

/// §7.2 S8: VectorWarp 문자 그대로의 지속 파라미터 `P`(타일-프레임 수)와 누출 나눗수 `L`(§5.2).
pub const LITERAL_P_FRAMES: u32 = 60;
pub const LITERAL_LEAK: u32 = 4;

/// §7.2 S8 의 B0-clutter: `P = 60` 타일-프레임, `L = 4`, 퍼짐 방식 `base` 와 `τ_learn` 은 선택된 설정을 따른다.
/// `P` 는 `clutter_p` 를 거쳐 정해지므로 `p_time_s = 60 · Δt_tile` 로 두어 반올림 뒤 정확히 60 이 되게 한다.
pub fn literal_clutter(base: Scale, tau_learn: f64, dt_ms: i64) -> Method {
    Method::Clutter {
        base,
        p_time_s: LITERAL_P_FRAMES as f64 * dt_ms as f64 / 1000.0,
        tau_learn,
        leak: LITERAL_LEAK,
    }
}

/// §5.2 지속 마스크. `z0` 는 B0-static 점수(무효는 NaN), `valid` 는 같은 길이 마스크.
/// 반환: 마스크된 타일은 −∞, 나머지는 `z0`.
///
/// `channelized` 이면 이웃은 자기 타일뿐이다(§4.1: 채널은 주파수상 인접하지 않으므로 N(j) = {j}).
pub fn clutter_mask(
    z0: &[f64],
    valid: &[bool],
    jn: usize,
    p: u32,
    tau_learn: f64,
    leak: u32,
    channelized: bool,
) -> Vec<f64> {
    let end = z0.len() / jn;
    let leak = leak.max(1) as i64;
    let mut streak = vec![0u32; jn];
    let mut last = vec![0i64; jn];
    let mut out = z0.to_vec();
    // E(s, ℓ, k) = 0 if s = 0, else max(0, s − floor(max(k − ℓ − 1, 0)/L))
    let evidence = |s: u32, l: i64, k: i64| -> i64 {
        if s == 0 {
            0
        } else {
            let lost = ((k - l - 1).max(0)) / leak;
            (s as i64 - lost).max(0)
        }
    };
    for k in 0..end {
        let ki = k as i64;
        // 학습: 이 프레임에서 B0-static 초과 타일의 이웃을 한 번씩 갱신
        for j in 0..jn {
            let i = k * jn + j;
            if !valid[i] || z0[i].is_nan() || z0[i] < tau_learn {
                continue;
            }
            for jp in neighbour_set(j, jn, channelized) {
                if streak[jp] == 0 || last[jp] != ki {
                    let e = evidence(streak[jp], last[jp], ki);
                    streak[jp] = (e + 1).min(65535) as u32;
                    last[jp] = ki;
                }
            }
        }
        // 마스크
        for j in 0..jn {
            let i = k * jn + j;
            if !valid[i] {
                continue;
            }
            let best = neighbour_set(j, jn, channelized)
                .into_iter()
                .map(|jp| evidence(streak[jp], last[jp], ki))
                .max()
                .unwrap_or(0);
            if best >= p as i64 {
                out[i] = f64::NEG_INFINITY;
            }
        }
    }
    out
}

fn neighbours(j: usize, jn: usize) -> impl Iterator<Item = usize> {
    let lo = j.saturating_sub(1);
    let hi = (j + 1).min(jn - 1);
    lo..=hi
}

/// B0-clutter 이웃 집합: 주파수 인접 타일 `j−1, j, j+1`(격자 모드), 채널형이면 `{j}`(§4.1).
fn neighbour_set(j: usize, jn: usize, channelized: bool) -> Vec<usize> {
    if channelized {
        vec![j]
    } else {
        neighbours(j, jn).collect()
    }
}

/// 시간 국소 기준선의 이력 한 타일: 가중 히스토그램과 제외 통계.
struct TileHist {
    h: WHist,
    n_adm: u32,
    w_all: f64,
    w_exc: f64,
}

impl TileHist {
    fn new() -> Self {
        Self {
            h: WHist::new(),
            n_adm: 0,
            w_all: 0.0,
            w_exc: 0.0,
        }
    }

    /// 이력 위치(하위 중앙값, 격자 칸)와 퍼짐 σ(§5.0 방식).
    fn sigma(&self, scale: Scale, mi: usize, b0_mad: f64) -> f64 {
        let mu = q_value(mi);
        let mad = || MAD_TO_SIGMA * self.h.abs_dev_lower_median(mi).unwrap_or(0) as f64 * Q_STEP;
        match scale {
            Scale::Mad => mad(),
            Scale::Q90 => {
                let q = q_value(self.h.lower_quantile(0.9).unwrap_or(mi));
                ((q - mu) / Z90).max(0.0)
            }
            Scale::Q95 => {
                let q = q_value(self.h.lower_quantile(0.95).unwrap_or(mi));
                ((q - mu) / Z95).max(0.0)
            }
            Scale::Floor => mad().max(b0_mad),
        }
    }
}

/// T2·T3 실행 진단(S7): 유효 타일 수, 워밍업 중 타일 수, 제외된 타일 수.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RecentStats {
    pub tiles: usize,
    pub warm_up: usize,
    pub excluded: usize,
}

/// `run_z` 와 같되 T2·T3 진단을 함께 준다(그 밖의 기준선에는 0).
pub fn run_z_stats(
    g: &Grid,
    x: &[f64],
    fit: &Fit,
    m: &Method,
    end: usize,
) -> (Vec<f64>, RecentStats) {
    match *m {
        Method::T2 {
            half_life_h,
            excl,
            scale,
        } => run_recent(g, x, fit, half_life_h, excl, scale, false, end),
        Method::T3 {
            half_life_h,
            excl,
            scale,
        } => run_recent(g, x, fit, half_life_h, excl, scale, true, end),
        _ => (run_z(g, x, fit, m, end), RecentStats::default()),
    }
}

/// §5.4 재평가 시점: 프레임 k 가 새 재평가 구간(`floor(t_k / period)` 가 바뀐 첫 프레임)이면 true.
/// 그 프레임 직전에 받아들인 표본만으로 스냅샷을 찍는다. 프레임 시각이 period 의 배수가 아니어도 구간마다 정확히 한 번 찍힌다.
pub fn reeval_snapshot_frames(frame_ts: &[i64], period_ms: i64) -> Vec<bool> {
    let mut out = Vec::with_capacity(frame_ts.len());
    let mut last = i64::MIN;
    for &t in frame_ts {
        let idx = t.div_euclid(period_ms);
        out.push(idx != last);
        last = idx;
    }
    out
}

/// T2 (`hybrid = false`) 와 T3 (`hybrid = true`) 의 순차 갱신.
#[allow(clippy::too_many_arguments, clippy::needless_range_loop)]
fn run_recent(
    g: &Grid,
    x: &[f64],
    fit: &Fit,
    half_life_h: f64,
    excl: f64,
    scale: Scale,
    hybrid: bool,
    end: usize,
) -> (Vec<f64>, RecentStats) {
    let jn = g.j_count;
    let h_sec = half_life_h * 3600.0;
    let mut hist: Vec<TileHist> = (0..jn).map(|_| TileHist::new()).collect();
    let mut t_ref = g.frame_ts[0] as f64 / 1000.0;
    let s_idx = scale.index();
    let mut z = vec![f64::NAN; end * jn];
    let mut stats = RecentStats::default();
    // §5.4: 재평가 시점 t_r = UTC 정렬 배수 max(Δt_tile, 60 s). 시점 사이의 프레임은 가장 최근 시점의 값을 쓴다.
    // 시점 값은 t_r 이전에 받아들인 표본으로만 정한다(시점 프레임의 표본은 아직 들어가지 않았다).
    let period_ms = g.dt_ms.max(REEVAL_MIN_MS);
    let snap_at = reeval_snapshot_frames(&g.frame_ts[..end], period_ms);
    let mut warm_snap = vec![false; jn];
    let mut mu_snap = vec![0.0f64; jn];
    let mut sig_snap = vec![0.0f64; jn];
    let mut delta_snap = vec![0.0f64; jn];
    for k in 0..end {
        let t_ms = g.frame_ts[k];
        let t = t_ms as f64 / 1000.0;
        let mut expo = (t - t_ref) / h_sec;
        if expo > REBASE_EXPONENT {
            // 기준점 이동: 모든 가중치에 2^(−expo) 를 곱한다(상대 가중은 그대로)
            let f = (-expo).exp2();
            for st in hist.iter_mut() {
                st.h.rescale(f);
                st.w_all *= f;
                st.w_exc *= f;
            }
            t_ref = t;
            expo = 0.0;
        }
        if snap_at[k] {
            for j in 0..jn {
                let st = &hist[j];
                warm_snap[j] = st.n_adm >= WARMUP_SAMPLES;
                if warm_snap[j] {
                    let mi = st.h.lower_quantile(0.5).unwrap_or(q_index(0.0));
                    mu_snap[j] = q_value(mi);
                    sig_snap[j] = st.sigma(scale, mi, fit.sig_b0[0][j]);
                    delta_snap[j] = q_value(mi);
                }
            }
        }
        let wgt = expo.exp2();
        let c = cell_of(g.hour[k], g.weekend[k]);
        for j in 0..jn {
            let i = g.idx(k, j);
            if !g.valid[i] {
                continue;
            }
            let xv = x[i];
            let (b0_mu, b0_sig) = fit.b0_at(j, scale);
            let st = &mut hist[j];
            let warm = warm_snap[j];
            let (mu, sig) = if hybrid {
                let delta = if warm { delta_snap[j] } else { 0.0 };
                (fit.t1_mu[j][c] + delta, fit.t1_sig[s_idx][j][c])
            } else if warm {
                (mu_snap[j], sig_snap[j])
            } else {
                (b0_mu, b0_sig)
            };
            let zi = (xv - mu) / sigma_eff(sig, g.sigma_floor_db);
            z[i] = zi;
            stats.tiles += 1;
            if !warm {
                stats.warm_up += 1;
            }
            // §5.4 제외: 제외된 표본은 이력에 들어가지 않는다(잠금 방지: 제외 가중 < 1/2 이면 다시 받아들인다)
            let f_ex = if st.w_all > 0.0 {
                st.w_exc / st.w_all
            } else {
                0.0
            };
            let excluded = zi >= excl && f_ex < 0.5;
            st.w_all += wgt;
            if excluded {
                st.w_exc += wgt;
                stats.excluded += 1;
            } else {
                // 이력에는 T3 에서 μ_T1 을 뺀 잔차, T2 에서는 원값을 넣는다(μ_T1 은 칸마다 다르다).
                let v = if hybrid { xv - fit.t1_mu[j][c] } else { xv };
                st.h.add(q_index(v), wgt);
                st.n_adm += 1;
            }
        }
    }
    (z, stats)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_estimators_match_hand_computed_values() {
        // 1..=10: 하위 중앙값 5, |x−5| 의 하위 중앙값 2, q90 = 9, q95 = 10
        let mut v: Vec<f64> = (1..=10).map(f64::from).collect();
        let (mu, s) = sample_stats(&mut v).unwrap();
        assert_eq!(mu, 5.0);
        assert!((s[0] - 1.4826 * 2.0).abs() < 1e-12);
        assert!((s[1] - 4.0 / 1.2816).abs() < 1e-12);
        assert!((s[2] - 5.0 / 1.6449).abs() < 1e-12);
    }

    #[test]
    fn clutter_mask_learns_then_decays_with_known_frames() {
        // 한 주파수 타일, B0 점수가 처음 네 프레임 5(≥ τ=3), 나머지 0. P=3, L=4.
        let mut z0 = vec![0.0; 13];
        z0[..4].iter_mut().for_each(|v| *v = 5.0);
        let valid = vec![true; 13];
        let out = clutter_mask(&z0, &valid, 1, 3, 3.0, 4, false);
        // 학습 후 증거: k=0→1, k=1→2, k=2→3(마스크 시작), k=3→4, 감쇠 후 k=11 까지 3, k=12 에서 2
        assert!(out[0].is_finite() && out[1].is_finite());
        assert!(out[2] == f64::NEG_INFINITY && out[3] == f64::NEG_INFINITY);
        assert!((4..=11).all(|k| out[k] == f64::NEG_INFINITY), "{out:?}");
        assert_eq!(out[12], 0.0);
    }

    #[test]
    fn channelized_clutter_uses_only_the_own_channel_as_neighbour() {
        // 2 채널, 모든 프레임에서 채널 0 만 기준선 초과(z0 = 5 ≥ τ_learn = 3). 누수 없음(L = 100).
        let jn = 2usize;
        let frames = 10usize;
        let mut z0 = vec![0.0f64; frames * jn];
        for k in 0..frames {
            z0[k * jn] = 5.0;
        }
        let valid = vec![true; frames * jn];
        // 격자 모드: 채널 1 은 채널 0 의 이웃이므로 증거가 쌓여 마스크된다
        let grid = clutter_mask(&z0, &valid, jn, 2, 3.0, 100, false);
        assert!(
            grid.iter().skip(jn).step_by(jn).any(|v| v.is_infinite()),
            "grid mode should mask the neighbour"
        );
        // 채널형: 이웃은 자기 자신뿐 → 채널 1 은 절대 마스크되지 않는다
        let chan = clutter_mask(&z0, &valid, jn, 2, 3.0, 100, true);
        for k in 0..frames {
            assert!(
                chan[k * jn + 1].is_finite(),
                "channel 1 masked at frame {k}"
            );
        }
        assert!(
            chan.iter().step_by(jn).any(|v| v.is_infinite()),
            "own channel should be masked once it persists"
        );
    }

    #[test]
    fn clutter_p_clamps_and_rounds() {
        assert_eq!(clutter_p(30.0, 300_000), 2); // 0.1 → 2
        assert_eq!(clutter_p(1800.0, 300_000), 6);
        assert_eq!(clutter_p(12.0 * 3600.0, 300_000), 144);
        assert_eq!(clutter_p(1e9, 1000), 65535);
    }

    #[test]
    fn literal_clutter_gives_p_60_frames_and_l_4_for_any_frame_period() {
        // S8: P = 60 타일-프레임, L = 4. clutter_p 의 반올림을 거쳐도 어떤 Δt_tile 에서든 정확히 60 이 된다.
        for dt_ms in [
            500i64, 1000, 10_000, 12_000, 20_000, 70_000, 300_000, 777_777,
        ] {
            match literal_clutter(Scale::Q90, 4.5, dt_ms) {
                Method::Clutter {
                    base,
                    p_time_s,
                    tau_learn,
                    leak,
                } => {
                    assert_eq!(clutter_p(p_time_s, dt_ms), 60, "dt_ms {dt_ms}");
                    assert_eq!(leak, 4);
                    assert_eq!(tau_learn, 4.5);
                    assert_eq!(base, Scale::Q90);
                }
                other => panic!("not a clutter method: {other:?}"),
            }
        }
        assert_eq!((LITERAL_P_FRAMES, LITERAL_LEAK), (60, 4));
    }

    #[test]
    fn neighbourhood_is_three_tiles_clipped_at_edges() {
        assert_eq!(neighbours(0, 4).collect::<Vec<_>>(), vec![0, 1]);
        assert_eq!(neighbours(2, 4).collect::<Vec<_>>(), vec![1, 2, 3]);
        assert_eq!(neighbours(3, 4).collect::<Vec<_>>(), vec![2, 3]);
    }

    #[test]
    fn cell_index_separates_hour_and_day_type() {
        assert_eq!(cell_of(0, false), 0);
        assert_eq!(cell_of(0, true), 1);
        assert_eq!(cell_of(23, true), 47);
    }

    #[test]
    fn method_descriptions_are_stable() {
        let m = Method::T2 {
            half_life_h: 4.0,
            excl: f64::INFINITY,
            scale: Scale::Q90,
        };
        assert_eq!(m.describe(), "T2-recent H=4h tau_excl=none scale=q90");
        assert_eq!(m.family(), "T2-recent");
    }
}

#[cfg(test)]
mod review_fixes {
    use super::*;
    use crate::delta::series::{MS_PER_DAY, PsdSeries, days_from_civil};

    /// `days` 일, 프레임 주기 `dt_s` 초, 빈 `n_bins` 개. 값 함수 `f(행)` 는 모든 빈에 같은 dB 를 준다.
    fn series(
        days: i64,
        dt_s: i64,
        n_bins: usize,
        start_day: i64,
        f: impl Fn(usize) -> f64,
    ) -> PsdSeries {
        let step = dt_s * 1000;
        let n_rows = (days * MS_PER_DAY / step) as usize;
        let base = start_day * MS_PER_DAY;
        let mut db = Vec::with_capacity(n_rows * n_bins);
        for r in 0..n_rows {
            db.extend(std::iter::repeat_n(f(r) as f32, n_bins));
        }
        PsdSeries {
            n_bins,
            freq_start_hz: 1e9,
            freq_step_hz: 1e6,
            tz_offset_minutes: 0,
            quantity: None,
            source: serde_json::Value::Null,
            timestamps_ms: (0..n_rows as i64).map(|r| base + r * step).collect(),
            db,
        }
    }

    #[test]
    fn shared_hour_pool_is_not_emptied_by_the_first_of_two_cells() {
        // 2020-10-30 금요일 시작 5 일(완전한 날 4 개: 금·토·일·월). 평일 2 일, 주말 2 일이라
        // 두 칸 모두 자격 날짜가 4 미만이므로 시각 풀로 내려간다. 예전 코드는 두 번째 칸에서 실패했다.
        let start = days_from_civil(2020, 10, 30);
        let s = series(5, 300, 64, start, |_| 0.0);
        let g = Grid::build(&s).unwrap();
        assert_eq!(g.n_days, 5);
        let fit = Fit::new(&g, 0..4).expect("pooled fallback must not fail");
        assert_eq!(fit.fallback.pooled, CELLS * g.j_count);
        assert_eq!(fit.fallback.b0, 0);
    }

    #[test]
    fn sigma_floor_is_max_of_quantization_step_and_0_1_db() {
        assert_eq!(sigma_eff(0.05, 0.1), 0.1);
        assert_eq!(sigma_eff(0.05, 0.3), 0.3);
        assert_eq!(sigma_eff(0.5, 0.3), 0.5);
    }

    #[test]
    fn t2_scores_change_only_at_utc_reevaluation_instants() {
        // Δt = 20 s, 재평가 주기 max(20 s, 60 s) = 60 s. 이력 가중치는 나중 표본일수록 크다.
        // 프레임 0..29 = 0 dB, 30..59 = 10 dB, 60 = 0 dB, 61.. = 10 dB.
        // 시점 프레임 60 의 이력(0..59)은 10 쪽 가중이 커서 μ = 10 이다. 프레임 60 은 z < 0,
        // 프레임 61·62 는 같은 시점 값(μ = 10)을 써서 z = 0 이어야 한다.
        // 프레임마다 갱신하면 프레임 61 의 이력에 0 이 하나 더 들어가 μ = 0 이 되고 z > 0 이 된다.
        let start = days_from_civil(2020, 10, 30);
        let s = series(2, 20, 64, start, |r| {
            if (30..60).contains(&r) || r >= 61 {
                10.0
            } else {
                0.0
            }
        });
        let g = Grid::build(&s).unwrap();
        let fit = Fit::new(&g, 0..1).unwrap();
        let jn = g.j_count;
        let (z, _) = run_recent(&g, &g.x, &fit, 48.0, f64::INFINITY, Scale::Mad, false, 64);
        assert!(
            z[60 * jn] < -1.0,
            "frame 60 is scored against the snapshot mu = 10, got {}",
            z[60 * jn]
        );
        assert!(
            z[61 * jn].abs() < 1e-9,
            "frame 61 must keep the instant-60 snapshot, got {}",
            z[61 * jn]
        );
        assert!(
            z[62 * jn].abs() < 1e-9,
            "frame 62 must keep the instant-60 snapshot, got {}",
            z[62 * jn]
        );
    }

    #[test]
    fn reeval_snapshot_fires_once_per_period_even_when_dt_does_not_divide_period() {
        // Δt = 40 s, 재평가 구간 60 s: 프레임 시각 0,40,80,120,160,200,240 s.
        // 구간 인덱스 0,0,1,2,2,3,4 → 스냅샷은 0 s, 80 s, 120 s, 200 s, 240 s 프레임에서 찍는다.
        let frames: Vec<i64> = (0..7).map(|k| k * 40_000).collect();
        let snap = reeval_snapshot_frames(&frames, 60_000);
        assert_eq!(snap, vec![true, false, true, true, false, true, true]);
        // Δt = 20 s 와 구간 60 s 는 배수 관계: 구간마다 한 번
        let frames: Vec<i64> = (0..10).map(|k| k * 20_000).collect();
        let snap = reeval_snapshot_frames(&frames, 60_000);
        let hits: Vec<usize> = snap
            .iter()
            .enumerate()
            .filter(|(_, b)| **b)
            .map(|(k, _)| k)
            .collect();
        assert_eq!(hits, vec![0, 3, 6, 9]);
    }
}
