//! 사전등록 §7.1 주지표 M 과 §7.2 S1·S2·S7 의 계산.
//!
//! 표본 가중치 `w_d`(날짜별 정수)를 받아 부트스트랩과 점 추정이 같은 코드를 쓴다. 점 추정은 `w_d = 1`.
//! - `τ_b(α)`: 깨끗한 실행의 유효 타일 중 `z ≥ τ` 비율이 α 이하가 되는 가장 작은 *관측된* 값.
//! - `r_e`: 사건 e 의 유효 핵심 타일 중 `z ≥ τ` 비율. `R(s)`: 같은 SNR 의 사건 평균(시드 합침). `M = mean_s R(s)`.
//! - 시간대별 오경보율 `FAR(h)` 와 분산 `V = mean_h (FAR(h) − FAR̄)² / FAR̄²`.

use super::grid::Grid;
use super::schedule::Event;

/// 한 날짜의 깨끗한 실행 점수(유효 타일만). 정렬된 값.
#[derive(Debug, Clone)]
pub struct DayClean {
    pub weekend: bool,
    /// 날짜 전체 유효 타일의 `z` (정렬, −∞ 포함).
    pub all: Vec<f64>,
    /// 시각별 `z` (각각 정렬).
    pub hours: Vec<Vec<f64>>,
}

/// 한 사건의 주입 실행 점수: 유효 핵심 타일의 `z` (정렬).
#[derive(Debug, Clone)]
pub struct EventScored {
    /// `Scored::days` 안의 날짜 자리.
    pub day_slot: usize,
    /// SNR 격자 번호.
    pub snr: usize,
    pub core: Vec<f64>,
}

#[derive(Debug, Clone)]
pub struct Scored {
    pub days: Vec<DayClean>,
    pub events: Vec<EventScored>,
    pub n_snr: usize,
    /// 모든 날짜의 깨끗한 `z` 를 합쳐 정렬한 값(τ 탐색용).
    global: Vec<f64>,
}

/// 한 가중치 설정의 점 추정 결과.
#[derive(Debug, Clone, PartialEq)]
pub struct Point {
    pub tau: f64,
    /// 실현 타일 오경보율(깨끗한 실행).
    pub far_realised: f64,
    /// §7.1 M.
    pub m: f64,
    /// SNR 별 재현율 `R(s)` (사건이 없으면 NaN).
    pub recall: Vec<f64>,
    /// 시각별 오경보율(표본이 없으면 NaN).
    pub far_hour: Vec<f64>,
    /// §7.2 S2 분산 `V`(FAR̄ = 0 이면 None).
    pub hour_var: Option<f64>,
    /// 경보가 있었던 시각 수(S2 정의 보고용).
    pub alarm_hours: usize,
}

/// 날짜 d 의 `g.valid` 타일을 모아 `DayClean` 을 만든다. `z` 는 `end·J` 길이의 실행 결과.
pub fn day_clean(g: &Grid, z: &[f64], d: usize) -> DayClean {
    let jn = g.j_count;
    let mut all = Vec::new();
    let mut hours: Vec<Vec<f64>> = vec![Vec::new(); 24];
    for k in g.day_frames(d) {
        let h = g.hour[k] as usize;
        for j in 0..jn {
            let i = k * jn + j;
            if g.valid[i] {
                all.push(z[i]);
                hours[h].push(z[i]);
            }
        }
    }
    all.sort_unstable_by(f64::total_cmp);
    for hv in hours.iter_mut() {
        hv.sort_unstable_by(f64::total_cmp);
    }
    DayClean {
        weekend: g.day_is_weekend(d),
        all,
        hours,
    }
}

/// 사건 e 의 주입 실행에서 유효 핵심 타일의 `z` 를 모은다.
pub fn event_core(ev: &Event, z_inj: &[f64]) -> Vec<f64> {
    let mut v: Vec<f64> = ev.core_valid.iter().map(|&i| z_inj[i]).collect();
    v.sort_unstable_by(f64::total_cmp);
    v
}

fn count_ge(sorted: &[f64], v: f64) -> usize {
    sorted.len() - sorted.partition_point(|&x| x < v)
}

impl Scored {
    /// 날짜 목록(§2.4 유효 날짜만)과 사건들로 채점 구조를 만든다.
    /// `events` 의 `(day, snr, core)`: `day` 는 격자 날 번호이며 `days` 에 있어야 한다.
    pub fn new(
        days: Vec<(usize, DayClean)>,
        events: Vec<(usize, usize, Vec<f64>)>,
        n_snr: usize,
    ) -> Result<Scored, String> {
        let mut global: Vec<f64> = days
            .iter()
            .flat_map(|(_, d)| d.all.iter().copied())
            .collect();
        global.sort_unstable_by(f64::total_cmp);
        let mut slot_of = std::collections::HashMap::new();
        for (slot, (d, _)) in days.iter().enumerate() {
            slot_of.insert(*d, slot);
        }
        let mut ev = Vec::with_capacity(events.len());
        for (day, snr, core) in events {
            let day_slot = *slot_of
                .get(&day)
                .ok_or_else(|| format!("event on day {day} that is not a scored valid day"))?;
            if snr >= n_snr {
                return Err("SNR index out of range".into());
            }
            ev.push(EventScored {
                day_slot,
                snr,
                core,
            });
        }
        Ok(Scored {
            days: days.into_iter().map(|(_, d)| d).collect(),
            events: ev,
            n_snr,
            global,
        })
    }

    /// 날짜 목록의 가중 표본 수 `Σ w_d·n_d`.
    fn weight_total(&self, w: &[u32]) -> f64 {
        self.days
            .iter()
            .zip(w)
            .map(|(d, &wd)| wd as f64 * d.all.len() as f64)
            .sum()
    }

    /// `Σ_d w_d · #{z ≥ v}` (날짜 전체).
    fn weighted_ge(&self, w: &[u32], v: f64) -> f64 {
        self.days
            .iter()
            .zip(w)
            .map(|(d, &wd)| wd as f64 * count_ge(&d.all, v) as f64)
            .sum()
    }

    /// §7.1 `τ_b(α)`: 가중 표본에서 `#{z ≥ τ} ≤ α·W` 를 만족하는 가장 작은 관측 값. 없으면 +∞.
    pub fn tau(&self, w: &[u32], alpha: f64) -> f64 {
        let total = self.weight_total(w);
        if total <= 0.0 || self.global.is_empty() {
            return f64::INFINITY;
        }
        let limit = alpha * total;
        // 조건 `count(z ≥ v) ≤ limit` 은 v 에 대해 단조(비증가)이므로 이분 탐색
        let (mut lo, mut hi) = (0usize, self.global.len());
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.weighted_ge(w, self.global[mid]) <= limit {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        if lo == self.global.len() {
            f64::INFINITY
        } else {
            self.global[lo]
        }
    }

    /// 주어진 가중치와 α 에서 모든 지표의 점 추정.
    pub fn point(&self, w: &[u32], alpha: f64) -> Point {
        let tau = self.tau(w, alpha);
        self.point_at(w, tau)
    }

    /// 임계값을 외부에서 고정한 점 추정(S3: 학습 폴드에서 정한 τ 를 평가 창에 그대로 적용).
    pub fn point_at(&self, w: &[u32], tau: f64) -> Point {
        let total = self.weight_total(w);
        let far_realised = if total > 0.0 {
            self.weighted_ge(w, tau) / total
        } else {
            f64::NAN
        };

        // S7·S2: 시각별 오경보율
        let mut far_hour = vec![f64::NAN; 24];
        for (h, slot) in far_hour.iter_mut().enumerate() {
            let (mut a, mut n) = (0.0f64, 0.0f64);
            for (d, &wd) in self.days.iter().zip(w) {
                a += wd as f64 * count_ge(&d.hours[h], tau) as f64;
                n += wd as f64 * d.hours[h].len() as f64;
            }
            if n > 0.0 {
                *slot = a / n;
            }
        }
        let valid_hours: Vec<f64> = far_hour.iter().copied().filter(|x| x.is_finite()).collect();
        let alarm_hours = valid_hours.iter().filter(|&&x| x > 0.0).count();
        let hour_var = if valid_hours.is_empty() {
            None
        } else {
            let mean = valid_hours.iter().sum::<f64>() / valid_hours.len() as f64;
            if mean == 0.0 {
                None
            } else {
                let var = valid_hours.iter().map(|x| (x - mean).powi(2)).sum::<f64>()
                    / valid_hours.len() as f64;
                Some(var / (mean * mean))
            }
        };

        // §7.1: R(s) = 같은 SNR 사건의 r_e 가중 평균, M = 격자 평균
        let mut num = vec![0.0f64; self.n_snr];
        let mut den = vec![0.0f64; self.n_snr];
        for e in &self.events {
            let wd = w[self.events_day_index(e)] as f64;
            if wd == 0.0 || e.core.is_empty() {
                continue;
            }
            let r = count_ge(&e.core, tau) as f64 / e.core.len() as f64;
            num[e.snr] += wd * r;
            den[e.snr] += wd;
        }
        let recall: Vec<f64> = (0..self.n_snr)
            .map(|s| {
                if den[s] > 0.0 {
                    num[s] / den[s]
                } else {
                    f64::NAN
                }
            })
            .collect();
        let m = if recall.iter().all(|r| r.is_finite()) {
            recall.iter().sum::<f64>() / self.n_snr as f64
        } else {
            f64::NAN
        };
        Point {
            tau,
            far_realised,
            m,
            recall,
            far_hour,
            hour_var,
            alarm_hours,
        }
    }

    /// 사건 i 의 `r_e`: 유효 핵심 타일 중 `z ≥ τ` 비율(§7.1). 핵심 타일이 없으면 NaN.
    pub fn event_recall(&self, i: usize, tau: f64) -> f64 {
        let e = &self.events[i];
        if e.core.is_empty() {
            f64::NAN
        } else {
            count_ge(&e.core, tau) as f64 / e.core.len() as f64
        }
    }

    /// 사건의 날짜 자리. 날짜 자리는 `days` 순서이므로 `day_slot` 을 그대로 쓴다.
    fn events_day_index(&self, e: &EventScored) -> usize {
        e.day_slot
    }
}

/// §7.1 주지표 M 의 짧은 함수형 입구(점 추정, w = 1).
pub fn point(s: &Scored, alpha: f64) -> Point {
    let w = vec![1u32; s.days.len()];
    s.point(&w, alpha)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(weekend: bool, all: Vec<f64>, hours: Vec<Vec<f64>>) -> DayClean {
        let mut all = all;
        all.sort_unstable_by(f64::total_cmp);
        DayClean {
            weekend,
            all,
            hours: hours
                .into_iter()
                .map(|mut h| {
                    h.sort_unstable_by(f64::total_cmp);
                    h
                })
                .collect(),
        }
    }

    fn one_day(values: Vec<f64>) -> DayClean {
        let mut hours = vec![Vec::new(); 24];
        hours[0] = values.clone();
        day(false, values, hours)
    }

    #[test]
    fn tau_is_smallest_observed_value_within_alpha() {
        // 0..=999, α = 0.01 → 허용 경보 10 개 → τ = 990
        let s = Scored::new(
            vec![(0, one_day((0..1000).map(f64::from).collect()))],
            vec![],
            1,
        )
        .unwrap();
        let t = s.tau(&[1], 0.01);
        assert_eq!(t, 990.0);
        let p = s.point(&[1], 0.01);
        assert!((p.far_realised - 0.01).abs() < 1e-12);
    }

    #[test]
    fn tau_with_ties_uses_observed_values_only() {
        // [1,1,1,2], α = 0.25 → 허용 1 → count(z ≥ 1) = 4 > 1, count(z ≥ 2) = 1 → τ = 2
        let s = Scored::new(vec![(0, one_day(vec![1.0, 1.0, 1.0, 2.0]))], vec![], 1).unwrap();
        assert_eq!(s.tau(&[1], 0.25), 2.0);
        // α 가 너무 작아 허용 0 이면 +∞ (관측 값 위)
        assert_eq!(s.tau(&[1], 0.1), f64::INFINITY);
    }

    #[test]
    fn weights_select_days_and_change_the_threshold() {
        let a = one_day((0..100).map(f64::from).collect());
        let b = one_day((100..200).map(f64::from).collect());
        let s = Scored::new(vec![(0, a), (1, b)], vec![], 1).unwrap();
        // 날 A 만(w = [1, 0]), α = 0.1 → 허용 10 → τ = 90
        assert_eq!(s.tau(&[1, 0], 0.1), 90.0);
        // 날 B 를 두 번(w = [0, 2]) → 표본 200, 허용 20; z ≥ 190 이 2×10 = 20 → τ = 190
        assert_eq!(s.tau(&[0, 2], 0.1), 190.0);
    }

    #[test]
    fn event_recall_and_m_known_answer() {
        // 깨끗한 날: 0..=99 → α = 0.1 에서 τ = 90
        let clean = one_day((0..100).map(f64::from).collect());
        // 두 SNR 격자, 사건 두 개씩(같은 날): SNR 0 은 core 0..=9 (r = 0.5 at τ=90? 아니다) 설계:
        // core [85, 86, 87, 88, 89, 90, 91, 92, 93, 94] → τ=90 이상 5 개 → r = 0.5
        // SNR 1 은 core 전부 100 → r = 1
        let core_half = vec![85.0, 86.0, 87.0, 88.0, 89.0, 90.0, 91.0, 92.0, 93.0, 94.0];
        let core_all = vec![100.0; 4];
        let s = Scored::new(
            vec![(0, clean)],
            vec![
                (0, 0, core_half.clone()),
                (0, 1, core_all.clone()),
                (0, 0, core_half),
                (0, 1, core_all),
            ],
            2,
        )
        .unwrap();
        let p = s.point(&[1], 0.1);
        assert_eq!(p.tau, 90.0);
        assert!((p.recall[0] - 0.5).abs() < 1e-12);
        assert!((p.recall[1] - 1.0).abs() < 1e-12);
        assert!((p.m - 0.75).abs() < 1e-12);
    }

    #[test]
    fn hourly_far_and_dispersion_known_answer() {
        // 시각 0 에 z 가 100 개(0..99), 시각 1 에 100 개(0..99): α = 0.1 → τ = 90 (전체 200 개, 허용 20)
        // 전체 경보는 시각 0·1 각각 10 개 → FAR(0) = FAR(1) = 0.1, 나머지 시각 표본 없음 → 분산 0
        let mut hours = vec![Vec::new(); 24];
        hours[0] = (0..100).map(f64::from).collect();
        hours[1] = (0..100).map(f64::from).collect();
        let mut all: Vec<f64> = hours[0].iter().chain(hours[1].iter()).copied().collect();
        all.sort_unstable_by(f64::total_cmp);
        let d = DayClean {
            weekend: false,
            all,
            hours: hours
                .into_iter()
                .map(|mut h| {
                    h.sort_unstable_by(f64::total_cmp);
                    h
                })
                .collect(),
        };
        let s = Scored::new(vec![(0, d)], vec![], 1).unwrap();
        let p = s.point(&[1], 0.1);
        assert_eq!(p.tau, 90.0);
        assert!((p.far_hour[0] - 0.1).abs() < 1e-12);
        assert!((p.far_hour[1] - 0.1).abs() < 1e-12);
        assert_eq!(p.alarm_hours, 2);
        // 시각 22 개는 표본이 없어 NaN, V 는 유효 시각 두 개(둘 다 0.1)에서 0
        assert!(p.far_hour[2].is_nan());
        assert!(p.hour_var.unwrap().abs() < 1e-12);
    }

    #[test]
    fn events_on_unknown_days_are_rejected() {
        let s = Scored::new(vec![(3, one_day(vec![1.0]))], vec![(4, 0, vec![1.0])], 1);
        assert!(s.is_err());
    }

    #[test]
    fn point_at_uses_the_fixed_threshold() {
        // 깨끗한 값 0,1,2,3,4 (하루), 가중치 1: τ=2.5 이면 z≥τ 인 값은 3,4 두 개 → 0.4.
        let s = Scored::new(vec![(0, one_day(vec![0.0, 1.0, 2.0, 3.0, 4.0]))], vec![], 1).unwrap();
        let p = s.point_at(&[1], 2.5);
        assert!((p.tau - 2.5).abs() < 1e-12);
        assert!(
            (p.far_realised - 0.4).abs() < 1e-12,
            "far {}",
            p.far_realised
        );
        // point() 는 τ(α) 를 정한 뒤 point_at 과 같은 계산을 한다.
        let a = s.point(&[1], 0.4);
        let b = s.point_at(&[1], a.tau);
        assert!((a.far_realised - b.far_realised).abs() < 1e-12);
    }
}
