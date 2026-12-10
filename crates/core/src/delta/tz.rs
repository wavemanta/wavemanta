//! 현지 시각 ↔ UTC 변환. 사전등록 draft 0.4 §2.2: `America/Denver`, 서머타임 종료의 반복 시간은 무효.
//!
//! `America/Denver` 는 미국 규칙(2007 년 이후)만 구현한다: 표준시 UTC−7, 서머타임 UTC−6.
//! 서머타임은 3월 둘째 일요일 02:00 MST(= 09:00 UTC)에 시작하고, 11월 첫째 일요일 02:00 MDT(= 08:00 UTC)에 끝난다.
//! 다른 시간대는 고정 오프셋으로만 다룬다. 이 모듈이 2020–2021 밖의 규칙 변경을 알지 못한다는 점은 제한이다.

use super::series::{MS_PER_DAY, MS_PER_MINUTE, civil_from_days, days_from_civil};

const MST_MIN: i32 = -420;
const MDT_MIN: i32 = -360;
const MS_PER_HOUR: i64 = 3_600_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tz {
    /// 고정 오프셋(분). 예: 0 = UTC.
    Fixed(i32),
    /// America/Denver (미국 서머타임 규칙).
    AmericaDenver,
}

/// 현지 시각 하나가 UTC 시각에 어떻게 대응하는가.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalTime {
    /// 한 개의 UTC 시각(ms).
    Unique(i64),
    /// 서머타임 종료로 두 번 나오는 현지 시각. 무효로 다룬다(§2.2).
    Ambiguous,
    /// 서머타임 시작으로 존재하지 않는 현지 시각.
    Nonexistent,
}

impl Tz {
    /// 사람이 읽는 이름(출력·출처 기록용).
    pub fn name(&self) -> String {
        match self {
            Tz::Fixed(m) => format!("fixed:{m}min"),
            Tz::AmericaDenver => "America/Denver".into(),
        }
    }

    /// `name()` 이 쓰는 표기를 되읽는다: `"America/Denver"`, `"fixed:<분>min"`(예: `fixed:0min`).
    pub fn parse(name: &str) -> Result<Tz, String> {
        if name == "America/Denver" {
            return Ok(Tz::AmericaDenver);
        }
        if let Some(m) = name
            .strip_prefix("fixed:")
            .and_then(|r| r.strip_suffix("min"))
            .and_then(|n| n.parse::<i32>().ok())
        {
            return Ok(Tz::Fixed(m));
        }
        Err(format!("unsupported time zone name: {name:?}"))
    }

    /// 시각 `t_ms`(UTC)에서의 UTC 오프셋(분).
    pub fn offset_at(&self, t_ms: i64) -> i32 {
        match *self {
            Tz::Fixed(m) => m,
            Tz::AmericaDenver => {
                if denver_dst(t_ms) {
                    MDT_MIN
                } else {
                    MST_MIN
                }
            }
        }
    }

    /// 현지 시각(현지 기준 ms, 1970-01-01 00:00 현지 = 0)을 UTC 로 바꾼다.
    pub fn local_to_utc(&self, local_ms: i64) -> LocalTime {
        match *self {
            Tz::Fixed(m) => LocalTime::Unique(local_ms - m as i64 * MS_PER_MINUTE),
            Tz::AmericaDenver => {
                let mut found: Vec<i64> = Vec::with_capacity(2);
                for off in [MDT_MIN, MST_MIN] {
                    let t = local_ms - off as i64 * MS_PER_MINUTE;
                    if self.offset_at(t) == off {
                        found.push(t);
                    }
                }
                match found.len() {
                    0 => LocalTime::Nonexistent,
                    1 => LocalTime::Unique(found[0]),
                    _ => LocalTime::Ambiguous,
                }
            }
        }
    }

    /// 현지 시각 필드를 얻는다(요일·시각·날짜 번호). 오프셋은 `t_ms` 에서의 값이다.
    pub fn local_fields(&self, t_ms: i64) -> crate::delta::series::TimeCtx {
        crate::delta::series::TimeCtx::new(t_ms, self.offset_at(t_ms))
    }
}

fn denver_dst(t_ms: i64) -> bool {
    let (y, _, _) = civil_from_days(t_ms.div_euclid(MS_PER_DAY));
    let start = nth_sunday(y, 3, 2) * MS_PER_DAY + 9 * MS_PER_HOUR;
    let end = nth_sunday(y, 11, 1) * MS_PER_DAY + 8 * MS_PER_HOUR;
    t_ms >= start && t_ms < end
}

/// 해당 달의 `n` 번째 일요일의 날짜 번호(1970-01-01 = 0).
fn nth_sunday(y: i64, m: u32, n: i64) -> i64 {
    let first = days_from_civil(y, m, 1);
    // 1970-01-01 은 목요일(3). 일요일 = 6.
    let wd = (first + 3).rem_euclid(7);
    let first_sun = first + (6 - wd).rem_euclid(7);
    first_sun + 7 * (n - 1)
}

/// 날짜·시각을 UTC ms 로(테스트 기준값용).
#[cfg(test)]
fn utc(y: i64, m: u32, d: u32, h: i64, min: i64) -> i64 {
    days_from_civil(y, m, d) * MS_PER_DAY + h * MS_PER_HOUR + min * MS_PER_MINUTE
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local(y: i64, m: u32, d: u32, h: i64, min: i64) -> i64 {
        // 현지 시각 기준 ms: 날짜 번호 × 하루 + 시각
        days_from_civil(y, m, d) * MS_PER_DAY + h * MS_PER_HOUR + min * MS_PER_MINUTE
    }

    #[test]
    fn second_sunday_march_and_first_sunday_november() {
        assert_eq!(nth_sunday(2020, 3, 2), days_from_civil(2020, 3, 8));
        assert_eq!(nth_sunday(2020, 11, 1), days_from_civil(2020, 11, 1));
        assert_eq!(nth_sunday(2021, 3, 2), days_from_civil(2021, 3, 14));
        assert_eq!(nth_sunday(2021, 11, 1), days_from_civil(2021, 11, 7));
    }

    #[test]
    fn denver_offsets_in_summer_and_winter() {
        // 2020-10-25 는 서머타임 중(MDT, UTC−6)
        assert_eq!(Tz::AmericaDenver.offset_at(utc(2020, 10, 25, 12, 0)), -360);
        // 2020-12-01 은 표준시(MST, UTC−7)
        assert_eq!(Tz::AmericaDenver.offset_at(utc(2020, 12, 1, 12, 0)), -420);
        // 전환 직전·직후: 2020-03-08 09:00 UTC 가 시작 순간
        assert_eq!(Tz::AmericaDenver.offset_at(utc(2020, 3, 8, 8, 59)), -420);
        assert_eq!(Tz::AmericaDenver.offset_at(utc(2020, 3, 8, 9, 0)), -360);
        // 2020-11-01 08:00 UTC 가 종료 순간
        assert_eq!(Tz::AmericaDenver.offset_at(utc(2020, 11, 1, 7, 59)), -360);
        assert_eq!(Tz::AmericaDenver.offset_at(utc(2020, 11, 1, 8, 0)), -420);
    }

    #[test]
    fn spring_forward_gap_is_nonexistent() {
        // 2020-03-08 02:30 현지는 존재하지 않는다
        assert_eq!(
            Tz::AmericaDenver.local_to_utc(local(2020, 3, 8, 2, 30)),
            LocalTime::Nonexistent
        );
        // 01:30 은 표준시, 03:30 은 서머타임
        assert_eq!(
            Tz::AmericaDenver.local_to_utc(local(2020, 3, 8, 1, 30)),
            LocalTime::Unique(utc(2020, 3, 8, 8, 30))
        );
        assert_eq!(
            Tz::AmericaDenver.local_to_utc(local(2020, 3, 8, 3, 30)),
            LocalTime::Unique(utc(2020, 3, 8, 9, 30))
        );
    }

    #[test]
    fn fall_back_repeated_hour_is_ambiguous() {
        // 2020-11-01 01:30 현지는 두 번 나온다(MDT 와 MST)
        assert_eq!(
            Tz::AmericaDenver.local_to_utc(local(2020, 11, 1, 1, 30)),
            LocalTime::Ambiguous
        );
        // 00:30 은 MDT 한 번, 02:30 은 MST 한 번
        assert_eq!(
            Tz::AmericaDenver.local_to_utc(local(2020, 11, 1, 0, 30)),
            LocalTime::Unique(utc(2020, 11, 1, 6, 30))
        );
        assert_eq!(
            Tz::AmericaDenver.local_to_utc(local(2020, 11, 1, 2, 30)),
            LocalTime::Unique(utc(2020, 11, 1, 9, 30))
        );
    }

    #[test]
    fn ordinary_days_round_trip() {
        // 2020-10-25 (서머타임 중) 12:00 현지 = 18:00 UTC
        assert_eq!(
            Tz::AmericaDenver.local_to_utc(local(2020, 10, 25, 12, 0)),
            LocalTime::Unique(utc(2020, 10, 25, 18, 0))
        );
    }

    #[test]
    fn fixed_offsets_are_plain() {
        assert_eq!(
            Tz::Fixed(0).local_to_utc(local(2020, 1, 1, 5, 0)),
            LocalTime::Unique(utc(2020, 1, 1, 5, 0))
        );
        assert_eq!(Tz::Fixed(-60).offset_at(0), -60);
    }
}
