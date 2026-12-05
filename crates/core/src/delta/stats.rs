//! 강건 통계: 중앙값, MAD, 가중 중앙값, 분위수.

/// 정규분포에서 MAD → 표준편차 환산 계수.
pub const MAD_TO_SIGMA: f32 = 1.4826;

/// 중앙값(짝수 개면 가운데 두 값의 평균). 빈 입력이면 None. 입력 순서를 바꾼다.
pub fn median(v: &mut [f32]) -> Option<f32> {
    if v.is_empty() {
        return None;
    }
    v.sort_unstable_by(f32::total_cmp);
    let n = v.len();
    Some(if n % 2 == 1 {
        v[n / 2]
    } else {
        ((v[n / 2 - 1] as f64 + v[n / 2] as f64) / 2.0) as f32
    })
}

/// (중앙값, MAD). MAD = median(|x − median|). 입력을 바꾼다.
pub fn median_mad(v: &mut [f32]) -> Option<(f32, f32)> {
    let m = median(v)?;
    for x in v.iter_mut() {
        *x = (*x - m).abs();
    }
    let mad = median(v)?;
    Some((m, mad))
}

/// 강건 척도: 1.4826·MAD, 단 `min_scale` 아래로는 내려가지 않는다(0 나눗셈 방지용 하한).
pub fn robust_scale(mad: f32, min_scale: f32) -> f32 {
    (MAD_TO_SIGMA * mad).max(min_scale)
}

/// 가중 중앙값(하위): 값 오름차순으로 누적 가중치가 전체의 절반 이상이 되는 첫 값.
/// 빈 입력이거나 가중치 합이 0 이면 None. 입력 순서를 바꾼다.
pub fn weighted_median(pairs: &mut [(f32, f64)]) -> Option<f32> {
    if pairs.is_empty() {
        return None;
    }
    pairs.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    let total: f64 = pairs.iter().map(|p| p.1).sum();
    if total.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
        return None;
    }
    let half = total / 2.0;
    let mut acc = 0.0;
    for &(v, w) in pairs.iter() {
        acc += w;
        if acc >= half {
            return Some(v);
        }
    }
    pairs.last().map(|p| p.0)
}

/// 정렬된 값의 분위수(선형 보간, R type 7). 빈 입력이면 NaN.
pub fn quantile_sorted(sorted: &[f64], q: f64) -> f64 {
    match sorted.len() {
        0 => f64::NAN,
        1 => sorted[0],
        n => {
            let h = (n - 1) as f64 * q.clamp(0.0, 1.0);
            let lo = h.floor() as usize;
            let hi = h.ceil() as usize;
            sorted[lo] + (h - lo as f64) * (sorted[hi] - sorted[lo])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn median_odd_even_and_mad() {
        assert_eq!(median(&mut []), None);
        assert_eq!(median(&mut [3.0, 1.0, 2.0]), Some(2.0));
        assert_eq!(median(&mut [4.0, 1.0, 3.0, 2.0]), Some(2.5));
        // |x − 3| = [2, 1, 0, 1, 7] → MAD 1
        assert_eq!(
            median_mad(&mut [1.0, 2.0, 3.0, 4.0, 10.0]),
            Some((3.0, 1.0))
        );
        assert_eq!(robust_scale(0.0, 0.1), 0.1);
        assert!((robust_scale(1.0, 0.1) - 1.4826).abs() < 1e-6);
    }

    #[test]
    fn weighted_median_follows_weights() {
        // 같은 가중치 → 하위 중앙값
        assert_eq!(
            weighted_median(&mut [(1.0, 1.0), (2.0, 1.0), (3.0, 1.0), (4.0, 1.0)]),
            Some(2.0)
        );
        // 큰 가중치가 한 값에 몰리면 그 값
        assert_eq!(
            weighted_median(&mut [(1.0, 1.0), (5.0, 10.0), (9.0, 1.0)]),
            Some(5.0)
        );
        assert_eq!(weighted_median(&mut [(1.0, 0.0)]), None);
    }

    #[test]
    fn quantile_type7() {
        let s = [1.0, 2.0, 3.0, 4.0, 5.0];
        assert_eq!(quantile_sorted(&s, 0.5), 3.0);
        assert_eq!(quantile_sorted(&s, 0.0), 1.0);
        assert_eq!(quantile_sorted(&s, 1.0), 5.0);
        assert!((quantile_sorted(&s, 0.125) - 1.5).abs() < 1e-12);
        assert!(quantile_sorted(&[], 0.5).is_nan());
    }
}
