//! 사전등록 §8.1: 평가 날짜 블록 부트스트랩(주중·주말 층화, 같은 재표본을 모든 기준선에 공유).
//!
//! 재표본 단위는 유효한 평가 날짜다. 날짜의 타일과 그 날에 시작한 사건이 함께 움직인다.
//! 층화: 주중은 주중에서, 주말은 주말에서 같은 개수로 뽑는다. 어느 층이든 5일 미만이면 층화하지 않는다.
//! 반복마다 `τ`, `r_e`, `M`, `R(s)`, `V` 를 다시 계산한다. 반복 r 의 난수는 (시드, r) 로 정해져 스레드 수와 무관하다.

use super::scoring::Scored;
use crate::delta::rng::Rng;
use crate::delta::stats::quantile_sorted;

/// §8.1: 층이 이 날 수 미만이면 층화하지 않는다.
pub const MIN_STRATUM_DAYS: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rep {
    pub m: f64,
    pub recall_s: [f64; 7],
    pub hour_var: f64,
    pub far_realised: f64,
}

/// 반복 한 번의 날짜별 가중치(정수, 합 = 날짜 수).
pub fn draw_weights(weekend: &[bool], stratified: bool, rng: &mut Rng) -> Vec<u32> {
    let n = weekend.len();
    let mut w = vec![0u32; n];
    if stratified {
        for flag in [false, true] {
            let idx: Vec<usize> = (0..n).filter(|&i| weekend[i] == flag).collect();
            for _ in 0..idx.len() {
                w[idx[rng.below(idx.len())]] += 1;
            }
        }
    } else {
        for _ in 0..n {
            w[rng.below(n)] += 1;
        }
    }
    w
}

/// 층화 가능 여부(§8.1): 두 층 모두 최소 날 수 이상.
pub fn stratification_ok(weekend: &[bool]) -> bool {
    let we = weekend.iter().filter(|&&b| b).count();
    let wd = weekend.len() - we;
    we >= MIN_STRATUM_DAYS && wd >= MIN_STRATUM_DAYS
}

/// S10 블록 길이 b 일의 이동 블록 재표본: 시작 위치를 균일하게 고르고 연속 b 일을 이어 붙인다(D 일에서 잘라낸다).
pub fn draw_block_weights(n: usize, block: usize, rng: &mut Rng) -> Vec<u32> {
    let mut w = vec![0u32; n];
    let b = block.clamp(1, n);
    let starts = n - b + 1;
    let mut taken = 0usize;
    while taken < n {
        let s = rng.below(starts);
        for slot in w[s..s + b].iter_mut() {
            if taken == n {
                break;
            }
            *slot += 1;
            taken += 1;
        }
    }
    w
}

/// 재표본 방식: §8.1 층화 날짜 블록(기본), 또는 S10 이동 블록(블록 길이 일).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    Stratified,
    MovingBlock(usize),
}

/// 기준선 여럿에 대해 같은 재표본으로 `B` 번 반복한다. 반환: `[반복][기준선]`.
pub fn run(
    baselines: &[&Scored],
    reps: usize,
    seed: u64,
    alpha: f64,
    threads: usize,
) -> Vec<Vec<Rep>> {
    run_scheme(baselines, reps, seed, alpha, threads, Scheme::Stratified)
}

pub fn run_scheme(
    baselines: &[&Scored],
    reps: usize,
    seed: u64,
    alpha: f64,
    threads: usize,
    scheme: Scheme,
) -> Vec<Vec<Rep>> {
    let weekend: Vec<bool> = baselines[0].days.iter().map(|d| d.weekend).collect();
    let stratified = stratification_ok(&weekend) && scheme == Scheme::Stratified;
    let block = match scheme {
        Scheme::MovingBlock(b) => Some(b),
        Scheme::Stratified => None,
    };
    let threads = threads.max(1).min(reps.max(1));
    let chunk = reps.div_ceil(threads);
    let mut out: Vec<Vec<Rep>> = Vec::with_capacity(reps);
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .map(|t| {
                let weekend = &weekend;
                scope.spawn(move || {
                    let lo = (t * chunk).min(reps);
                    let hi = ((t + 1) * chunk).min(reps);
                    (lo..hi)
                        .map(|r| {
                            let mut rng =
                                Rng::new(seed ^ (r as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
                            let w = match block {
                                Some(b) => draw_block_weights(weekend.len(), b, &mut rng),
                                None => draw_weights(weekend, stratified, &mut rng),
                            };
                            baselines
                                .iter()
                                .map(|s| {
                                    let p = s.point(&w, alpha);
                                    Rep {
                                        m: p.m,
                                        recall_s: std::array::from_fn(|i| {
                                            p.recall.get(i).copied().unwrap_or(f64::NAN)
                                        }),
                                        hour_var: p.hour_var.unwrap_or(f64::NAN),
                                        far_realised: p.far_realised,
                                    }
                                })
                                .collect::<Vec<Rep>>()
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        for h in handles {
            out.extend(h.join().expect("bootstrap worker panicked"));
        }
    });
    out
}

/// 백분위 구간(95 % 이면 2.5 %, 97.5 %). NaN 은 제외하고 남은 개수를 함께 준다.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Interval {
    pub lo: f64,
    pub hi: f64,
    pub n_used: usize,
}

pub fn interval(values: &[f64], level: f64) -> Interval {
    let mut v: Vec<f64> = values.iter().copied().filter(|x| x.is_finite()).collect();
    v.sort_unstable_by(f64::total_cmp);
    if v.is_empty() {
        return Interval {
            lo: f64::NAN,
            hi: f64::NAN,
            n_used: 0,
        };
    }
    let a = (1.0 - level) / 2.0;
    Interval {
        lo: quantile_sorted(&v, a),
        hi: quantile_sorted(&v, 1.0 - a),
        n_used: v.len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stratified_draws_keep_day_type_counts() {
        let weekend = [
            false, false, false, false, false, false, false, true, true, true, true, true,
        ];
        assert!(stratification_ok(&weekend));
        let mut rng = Rng::new(7);
        for _ in 0..50 {
            let w = draw_weights(&weekend, true, &mut rng);
            let wd: u32 = w[..7].iter().sum();
            let we: u32 = w[7..].iter().sum();
            assert_eq!((wd, we), (7, 5));
        }
    }

    #[test]
    fn small_stratum_disables_stratification() {
        let weekend = [
            false, false, false, false, false, false, true, true, true, true,
        ];
        assert!(!stratification_ok(&weekend));
        let mut rng = Rng::new(3);
        let w = draw_weights(&weekend, false, &mut rng);
        assert_eq!(w.iter().sum::<u32>(), 10);
    }

    #[test]
    fn percentile_interval_known_answer() {
        // 0..=100 → 2.5 % 분위 = 2.5, 97.5 % 분위 = 97.5 (type 7)
        let v: Vec<f64> = (0..=100).map(f64::from).collect();
        let iv = interval(&v, 0.95);
        assert!((iv.lo - 2.5).abs() < 1e-9);
        assert!((iv.hi - 97.5).abs() < 1e-9);
        assert_eq!(iv.n_used, 101);
        let nan = interval(&[f64::NAN], 0.95);
        assert_eq!(nan.n_used, 0);
    }

    #[test]
    fn moving_block_weights_known_answers() {
        // b = n: 시작점이 하나뿐이므로 모든 날이 정확히 한 번씩 뽑힌다.
        let mut rng = Rng::new(20261205);
        assert_eq!(draw_block_weights(10, 10, &mut rng), vec![1u32; 10]);
        // 일반: 가중치 합은 항상 n 이다(마지막 블록은 D 일에서 잘린다).
        for b in [1usize, 3, 7] {
            for r in 0..50u64 {
                let mut rng = Rng::new(r);
                let w = draw_block_weights(28, b, &mut rng);
                assert_eq!(
                    w.iter().map(|&x| x as usize).sum::<usize>(),
                    28,
                    "b={b} r={r}"
                );
            }
        }
        // 블록 길이 0 은 1 로 올린다.
        let mut rng = Rng::new(1);
        assert_eq!(draw_block_weights(5, 0, &mut rng).iter().sum::<u32>(), 5);
    }
}
