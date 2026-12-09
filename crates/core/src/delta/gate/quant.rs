//! 사전등록 §5.0 의 분위수 도구.
//!
//! - 정렬된 표본: 하위 중앙값·하위 분위수는 "값 ≤ v 인 비율이 처음으로 p 이상이 되는 v" 로 정확히 계산한다.
//! - 가중 표본(T2·T3 이력): 0.05 dB 격자 위의 Fenwick 트리. 가중치는 외부에서 지수 감쇠 배율을 곱해 넣는다.
//!   하위 중앙값, 하위 분위수, |x − μ| 의 하위 중앙값을 로그 시간에 구한다.

pub const Q_STEP: f64 = 0.05;
pub const Q_MIN_DB: f64 = -250.0;
/// 격자 칸 수(2의 거듭제곱). −250 dB 부터 약 +159.5 dB 까지 덮는다.
pub const Q_N: usize = 8192;

/// dB 값을 격자 칸으로(가장 가까운 칸, 범위 밖은 끝 칸).
pub fn q_index(db: f64) -> usize {
    let i = ((db - Q_MIN_DB) / Q_STEP).round();
    i.clamp(0.0, (Q_N - 1) as f64) as usize
}

pub fn q_value(i: usize) -> f64 {
    Q_MIN_DB + i as f64 * Q_STEP
}

/// 정렬된 표본의 하위 p-분위수. 빈 입력이면 None.
pub fn lower_quantile_sorted(sorted: &[f64], p: f64) -> Option<f64> {
    if sorted.is_empty() {
        return None;
    }
    // 값 ≤ sorted[k−1] 인 표본은 최소 k 개 → k ≥ p·n 인 가장 작은 k
    let k = ((p * sorted.len() as f64 - 1e-9).ceil() as usize).clamp(1, sorted.len());
    Some(sorted[k - 1])
}

/// 표본을 정렬해 하위 p-분위수를 구한다. 입력 순서를 바꾼다.
pub fn lower_quantile(values: &mut [f64], p: f64) -> Option<f64> {
    values.sort_unstable_by(f64::total_cmp);
    lower_quantile_sorted(values, p)
}

/// 0.05 dB 격자 위의 가중 히스토그램(Fenwick 트리).
#[derive(Clone)]
pub struct WHist {
    /// 1-기반 Fenwick 트리.
    tree: Vec<f64>,
    /// 칸별 가중치(원자료 배열, 재배율 때 트리를 다시 만든다).
    raw: Vec<f64>,
    total: f64,
}

impl Default for WHist {
    fn default() -> Self {
        Self::new()
    }
}

impl WHist {
    pub fn new() -> Self {
        Self {
            tree: vec![0.0; Q_N + 1],
            raw: vec![0.0; Q_N],
            total: 0.0,
        }
    }

    pub fn total(&self) -> f64 {
        self.total
    }

    pub fn add(&mut self, i: usize, w: f64) {
        self.raw[i] += w;
        self.total += w;
        let mut p = i + 1;
        while p <= Q_N {
            self.tree[p] += w;
            p += p & p.wrapping_neg();
        }
    }

    /// 모든 가중치에 `f` 를 곱한다(지수 감쇠 기준점 이동용).
    pub fn rescale(&mut self, f: f64) {
        for r in self.raw.iter_mut() {
            *r *= f;
        }
        self.total *= f;
        self.tree.iter_mut().for_each(|t| *t = 0.0);
        for i in 0..Q_N {
            self.tree[i + 1] = self.raw[i];
        }
        for i in 1..=Q_N {
            let p = i + (i & i.wrapping_neg());
            if p <= Q_N {
                let v = self.tree[i];
                self.tree[p] += v;
            }
        }
    }

    /// raw[0..=i] 의 합.
    fn prefix(&self, i: usize) -> f64 {
        let mut p = i + 1;
        let mut s = 0.0;
        while p > 0 {
            s += self.tree[p];
            p &= p - 1;
        }
        s
    }

    /// raw[lo..=hi] 의 합.
    fn window(&self, lo: usize, hi: usize) -> f64 {
        let upper = self.prefix(hi);
        if lo == 0 {
            upper
        } else {
            upper - self.prefix(lo - 1)
        }
    }

    /// 하위 p-분위수 칸: 누적 가중 비율이 p 이상이 되는 가장 작은 칸. 가중치가 없으면 None.
    pub fn lower_quantile(&self, p: f64) -> Option<usize> {
        if self.total <= 0.0 {
            return None;
        }
        let mut rem = p * self.total;
        let mut pos = 0usize;
        let mut step = Q_N;
        while step > 0 {
            let next = pos + step;
            if next <= Q_N && self.tree[next] < rem {
                pos = next;
                rem -= self.tree[next];
            }
            step >>= 1;
        }
        Some(pos.min(Q_N - 1))
    }

    /// |x − μ| 의 가중 하위 중앙값을 칸 단위 거리로 돌려준다(μ 는 칸 번호).
    /// 가장 작은 d 에서 [μ−d, μ+d] 의 가중 비율이 1/2 이상이다.
    pub fn abs_dev_lower_median(&self, mu: usize) -> Option<usize> {
        if self.total <= 0.0 {
            return None;
        }
        let target = 0.5 * self.total;
        let (mut lo, mut hi) = (0usize, Q_N - 1);
        while lo < hi {
            let mid = (lo + hi) / 2;
            let a = mu.saturating_sub(mid);
            let b = (mu + mid).min(Q_N - 1);
            if self.window(a, b) >= target {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        Some(lo)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 결정적 의사 난수(테스트 전용).
    fn lcg(s: &mut u64) -> f64 {
        *s = s
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (*s >> 11) as f64 / (1u64 << 53) as f64
    }

    #[test]
    fn lower_median_and_quantile_definition() {
        // 짝수 개: 가운데 두 값의 아래쪽
        assert_eq!(lower_quantile_sorted(&[1.0, 2.0, 3.0, 4.0], 0.5), Some(2.0));
        // 홀수 개: 가운데 값
        assert_eq!(
            lower_quantile_sorted(&[1.0, 2.0, 3.0, 4.0, 5.0], 0.5),
            Some(3.0)
        );
        // 10 개의 0.9-분위수는 아홉 번째 값(값 ≤ v 비율 0.9 이상이 처음 되는 곳)
        let v: Vec<f64> = (1..=10).map(f64::from).collect();
        assert_eq!(lower_quantile_sorted(&v, 0.9), Some(9.0));
        assert_eq!(lower_quantile_sorted(&v, 0.95), Some(10.0));
        assert_eq!(lower_quantile_sorted(&[], 0.5), None);
    }

    #[test]
    fn weighted_hist_matches_brute_force() {
        let mut s = 7u64;
        let mut h = WHist::new();
        let mut pts: Vec<(usize, f64)> = Vec::new();
        for _ in 0..500 {
            let i = (lcg(&mut s) * 300.0) as usize + 4000;
            let w = 0.1 + lcg(&mut s);
            h.add(i, w);
            pts.push((i, w));
        }
        let total: f64 = pts.iter().map(|p| p.1).sum();
        assert!((h.total() - total).abs() < 1e-9);
        // 하위 중앙값: 칸 순서대로 누적
        let mut sorted = pts.clone();
        sorted.sort_by_key(|p| p.0);
        let mut acc = 0.0;
        let mut brute = 0;
        for (i, w) in &sorted {
            acc += w;
            if acc >= 0.5 * total {
                brute = *i;
                break;
            }
        }
        assert_eq!(h.lower_quantile(0.5), Some(brute));
        // |x − μ| 의 하위 중앙값
        let mu = brute;
        let mut devs: Vec<(usize, f64)> = pts.iter().map(|(i, w)| (i.abs_diff(mu), *w)).collect();
        devs.sort_by_key(|p| p.0);
        let mut acc = 0.0;
        let mut brute_d = 0;
        for (d, w) in &devs {
            acc += w;
            if acc >= 0.5 * total {
                brute_d = *d;
                break;
            }
        }
        assert_eq!(h.abs_dev_lower_median(mu), Some(brute_d));
    }

    #[test]
    fn rescale_keeps_quantiles() {
        let mut h = WHist::new();
        h.add(100, 3.0);
        h.add(200, 1.0);
        let q = h.lower_quantile(0.5);
        h.rescale(0.001);
        assert!((h.total() - 0.004).abs() < 1e-12);
        assert_eq!(h.lower_quantile(0.5), q);
        assert_eq!(WHist::new().lower_quantile(0.5), None);
    }

    #[test]
    fn grid_index_round_trip() {
        assert_eq!(q_index(-100.0), 3000);
        assert!((q_value(3000) + 100.0).abs() < 1e-9);
        assert_eq!(q_index(-1e9), 0);
        assert_eq!(q_index(1e9), Q_N - 1);
    }
}
