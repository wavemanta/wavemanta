//! NIST `mds2-2553` 채널형 시간 열 → `.wmpsd` 어댑터(사전등록 draft 0.4 §2.2, §4.1, §0 2.2항).
//!
//! 입력: `time series/00.tar.gz` 안의 일별 CSV 를 이어 붙인 표준 입력 스트림(한 파일마다 머리글 한 줄).
//! 머리글: `Local time, Frequency MHz, Sweep number, <시간 구간별 평균 전력 mW …>`(README 형식, 아래 가정 참조).
//!
//! 처리:
//! - 현지 시각 → UTC(`America/Denver`). 서머타임 종료의 반복 시간과 존재하지 않는 시각은 버린다(§2.2).
//! - 대상 채널의 방문 하나 = 한 행. 방문 전력 = 그 행의 유효한 선형 샘플(mW)의 평균.
//! - Δt_tile: 채널별 연속 방문 간격 중 5 분 이하인 것의 99 % 분위수(최근접 순위)를 10 s 단위로 올림.
//! - 타일 프레임 = UTC 정렬 고정 창(길이 Δt_tile). `y[k, j]` = 창 안 방문 전력의 평균, 방문이 없으면 결측.
//! - **값 읽기 상한(`value_cutoff_day`, 필수)**: 그 현지 날짜부터의 행은 시각·주파수 열만 파싱하고
//!   전력 열은 읽지도 파싱하지도 않는다. 그 구간의 타일은 결측이다. 사전등록 0절 freeze 전에 평가 값을 읽지 않기 위한 장치다.
//!
//! 출력 `.wmpsd` 의 `source.kind = "channelized"`, `source.tz = "America/Denver"`.

use std::collections::HashMap;
use std::io::BufRead;

use crate::delta::series::{MS_PER_DAY, MS_PER_MINUTE, PsdSeries, days_from_civil};
use crate::delta::tz::{LocalTime, Tz};

pub const ADAPTER_NAME: &str = "wavemanta delta-adapt-nist (draft 0.4 §4.1)";
const MS_PER_SECOND: i64 = 1000;
const MS_PER_HOUR: i64 = 3_600_000;
/// §4.1: 방문 간격 중 이 값보다 긴 것은 무시한다.
pub const MAX_VISIT_INTERVAL_MS: i64 = 300_000;
/// §4.1: 간격 분위수 확률.
pub const DT_QUANTILE: f64 = 0.99;
/// §4.1: Δt_tile 은 이 단위의 배수로 올림한다.
pub const DT_ROUND_MS: i64 = 10_000;

#[derive(Debug, Clone)]
pub struct AdapterOptions {
    /// 대상 채널 중심 주파수(MHz). 오름차순이고 간격이 일정해야 한다(격자 요구).
    pub channels_mhz: Vec<f64>,
    /// 값 읽기 상한의 현지 날짜 번호(1970-01-01 = 0). 이 날짜부터 전력을 읽지 않는다.
    pub value_cutoff_day: i64,
    /// 출처 기록용 날짜 문자열(`YYYY-MM-DD`).
    pub value_cutoff_label: String,
    pub tz: Tz,
    /// 기간 창(현지 날짜 번호, 양끝 포함). 밖의 행은 시각만 보고 버린다(전력 미독취). `None` 이면 제한 없음.
    pub window: Option<(i64, i64)>,
}

/// 변환 요약. 사이드카 JSON 으로 기록한다.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct AdapterReport {
    pub blocks: usize,
    pub data_rows: usize,
    pub rows_other_frequency: usize,
    pub rows_ambiguous_local: usize,
    pub rows_nonexistent_local: usize,
    pub visits_before_cutoff: usize,
    pub visits_after_cutoff: usize,
    /// 상한 이전 행에서 파싱한 전력 필드 수.
    pub power_fields_parsed_before_cutoff: usize,
    /// 상한 이후 행에서 건너뛴 전력 필드 수(읽지 않음).
    pub power_fields_skipped_after_cutoff: usize,
    /// 상한 이전 행에서 빈 칸·0 이하·비유한 샘플 수.
    pub samples_ignored: usize,
    /// 유효한 샘플이 없는 방문(결측 취급).
    pub visits_without_power: usize,
    pub intervals_used: usize,
    pub dt_p99_raw_ms: i64,
    pub dt_tile_ms: i64,
    pub frames: usize,
    pub frames_with_value: usize,
    pub after_cutoff_visits_per_channel: Vec<usize>,
    /// 채널별 방문 수(상한 이전·이후 모두, 시각이 유효한 행만).
    pub visits_per_channel: Vec<usize>,
    /// 기간 창 밖의 행 수(전력 열을 읽지 않는다).
    pub rows_outside_window: usize,
    /// 채널별 방문 간격 중앙값(5 분 이하 간격만, 하위 중앙값). 시각 검사용.
    pub interval_median_ms: i64,
}

#[derive(Clone, Copy)]
struct Visit {
    t_ms: i64,
    j: usize,
    /// 방문 전력(선형 mW). 상한 이후이거나 유효 샘플이 없으면 `None`.
    p_mw: Option<f64>,
}

/// 현지 자정(날 번호 `day`)의 프레임 번호. 자정이 Δt 격자 위에 없으면 오류다.
fn frame_at_local_midnight(tz: &Tz, day: i64, dt: i64) -> Result<i64, String> {
    match tz.local_to_utc(day * MS_PER_DAY) {
        LocalTime::Unique(t) if t.rem_euclid(dt) == 0 => Ok(t.div_euclid(dt)),
        LocalTime::Unique(t) => Err(format!(
            "local midnight {t} ms is not on the Δt grid of {dt} ms"
        )),
        other => Err(format!("local midnight of day {day} is {other:?}")),
    }
}

/// 그레고리력 달의 날 수(윤년 포함).
fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
            if leap { 29 } else { 28 }
        }
    }
}

/// `YYYY-MM-DD[ T]HH:MM:SS[.fff…]` → (현지 기준 ms, 현지 날짜 번호).
pub fn parse_local_time(s: &str) -> Result<(i64, i64), String> {
    let s = s.trim();
    let (date, time) = s
        .split_once(' ')
        .or_else(|| s.split_once('T'))
        .ok_or_else(|| format!("local time without date and time: {s:?}"))?;
    let mut dp = date.split('-');
    let (y, m, d) = (
        parse_num::<i64>(dp.next(), "year")?,
        parse_num::<u32>(dp.next(), "month")?,
        parse_num::<u32>(dp.next(), "day")?,
    );
    if dp.next().is_some() || !(1..=12).contains(&m) || d < 1 || d > days_in_month(y, m) {
        return Err(format!("bad date {date:?}"));
    }
    let (hms, frac) = match time.split_once('.') {
        Some((a, b)) => (a, Some(b)),
        None => (time, None),
    };
    let mut tp = hms.split(':');
    let h = parse_num::<i64>(tp.next(), "hour")?;
    let mi = parse_num::<i64>(tp.next(), "minute")?;
    let sec = parse_num::<i64>(tp.next(), "second")?;
    if tp.next().is_some()
        || !(0..=23).contains(&h)
        || !(0..=59).contains(&mi)
        || !(0..=59).contains(&sec)
    {
        return Err(format!("bad time {time:?}"));
    }
    let ms_frac = match frac {
        None => 0,
        Some(f) => {
            if f.is_empty() || !f.bytes().all(|b| b.is_ascii_digit()) {
                return Err(format!("bad fractional seconds {f:?}"));
            }
            let mut v = 0i64;
            for (i, b) in f.bytes().take(3).enumerate() {
                v += i64::from(b - b'0') * [100, 10, 1][i];
            }
            v
        }
    };
    let day = days_from_civil(y, m, d);
    let local =
        day * MS_PER_DAY + h * MS_PER_HOUR + mi * MS_PER_MINUTE + sec * MS_PER_SECOND + ms_frac;
    Ok((local, day))
}

fn parse_num<T: std::str::FromStr>(s: Option<&str>, what: &str) -> Result<T, String> {
    let s = s.ok_or_else(|| format!("missing {what}"))?;
    s.trim()
        .parse::<T>()
        .map_err(|_| format!("bad {what} {s:?}"))
}

/// 채널 찾기. 파일의 주파수는 유효숫자 3 자리로 적혀 있을 수 있다(예: 2412 → "2.41e+03" = 2410).
/// 그래서 중심 주파수 ±0.5 MHz 또는 중심 주파수를 유효숫자 3 자리로 반올림한 값 ±0.5 MHz 이면 그 채널이다.
fn channel_index(freq_mhz: f64, channels: &[f64]) -> Option<usize> {
    channels.iter().position(|&c| {
        let rounded: f64 = format!("{c:.2e}").parse().unwrap_or(c);
        (freq_mhz - c).abs() <= 0.5 || (freq_mhz - rounded).abs() <= 0.5
    })
}

/// 머리글의 첫 세 열 이름. README 형식(`Local time, Frequency MHz, Sweep number`)과
/// 실제 파일 형식(`Time, Frequency, Sweep`)을 모두 받는다.
fn is_header_line(cols: &[&str]) -> bool {
    cols.len() >= 4
        && matches!(cols[0], "Local time" | "Time")
        && matches!(cols[1], "Frequency MHz" | "Frequency")
        && matches!(cols[2], "Sweep number" | "Sweep")
}

/// 어댑터 본체. 스트림의 모든 머리글은 같아야 한다.
pub fn adapt<R: BufRead>(
    reader: R,
    opts: &AdapterOptions,
) -> Result<(PsdSeries, AdapterReport), String> {
    let nch = opts.channels_mhz.len();
    if nch == 0 {
        return Err("no channels given".into());
    }
    let step = if nch >= 2 {
        opts.channels_mhz[1] - opts.channels_mhz[0]
    } else {
        1.0
    };
    if opts
        .channels_mhz
        .windows(2)
        .any(|w| ((w[1] - w[0]) - step).abs() > 1e-6)
        || step <= 0.0
    {
        return Err("channels must be ascending with a uniform positive spacing".into());
    }
    let mut report = AdapterReport {
        after_cutoff_visits_per_channel: vec![0; nch],
        visits_per_channel: vec![0; nch],
        ..Default::default()
    };
    let mut header_cols: Option<usize> = None;
    let mut visits: Vec<Visit> = Vec::new();

    for (i, line) in reader.lines().enumerate() {
        let ln = i + 1;
        let line = line.map_err(|e| format!("read error at line {ln}: {e}"))?;
        let line = line.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        let first_cols: Vec<&str> = line.split(',').map(str::trim).collect();
        if matches!(first_cols[0], "Local time" | "Time") {
            if !is_header_line(&first_cols) {
                return Err(format!("line {ln}: unexpected header {line:?}"));
            }
            let cols = first_cols;
            if let Some(prev) = header_cols
                && prev != cols.len()
            {
                return Err(format!(
                    "line {ln}: header column count changed from {prev} to {}",
                    cols.len()
                ));
            }
            header_cols = Some(cols.len());
            report.blocks += 1;
            continue;
        }
        let Some(ncols) = header_cols else {
            return Err(format!("line {ln}: data before the first header"));
        };
        let fields: Vec<&str> = line.split(',').collect();
        if fields.len() != ncols {
            return Err(format!(
                "line {ln}: {} fields, header has {ncols}",
                fields.len()
            ));
        }
        report.data_rows += 1;
        let (local_ms, local_day) =
            parse_local_time(fields[0]).map_err(|e| format!("line {ln}: {e}"))?;
        let freq: f64 =
            parse_num(Some(fields[1]), "frequency").map_err(|e| format!("line {ln}: {e}"))?;
        let Some(j) = channel_index(freq, &opts.channels_mhz) else {
            report.rows_other_frequency += 1;
            continue;
        };
        let t_ms = match opts.tz.local_to_utc(local_ms) {
            LocalTime::Unique(t) => t,
            LocalTime::Ambiguous => {
                report.rows_ambiguous_local += 1;
                continue;
            }
            LocalTime::Nonexistent => {
                report.rows_nonexistent_local += 1;
                continue;
            }
        };
        if let Some((lo, hi)) = opts.window
            && (local_day < lo || local_day > hi)
        {
            report.rows_outside_window += 1;
            continue;
        }
        report.visits_per_channel[j] += 1;
        if local_day >= opts.value_cutoff_day {
            // 값 읽기 상한 이후: 전력 열은 읽지도 파싱하지도 않는다.
            report.visits_after_cutoff += 1;
            report.after_cutoff_visits_per_channel[j] += 1;
            report.power_fields_skipped_after_cutoff += fields.len() - 3;
            visits.push(Visit {
                t_ms,
                j,
                p_mw: None,
            });
            continue;
        }
        report.visits_before_cutoff += 1;
        let mut sum = 0.0f64;
        let mut n = 0usize;
        for f in &fields[3..] {
            let f = f.trim();
            if f.is_empty() {
                report.samples_ignored += 1;
                continue;
            }
            let v: f64 = f
                .parse()
                .map_err(|_| format!("line {ln}: bad power value {f:?}"))?;
            report.power_fields_parsed_before_cutoff += 1;
            if v.is_finite() && v > 0.0 {
                sum += v;
                n += 1;
            } else {
                report.samples_ignored += 1;
            }
        }
        if n == 0 {
            report.visits_without_power += 1;
            visits.push(Visit {
                t_ms,
                j,
                p_mw: None,
            });
        } else {
            visits.push(Visit {
                t_ms,
                j,
                p_mw: Some(sum / n as f64),
            });
        }
    }
    if header_cols.is_none() {
        return Err("no header found in the input".into());
    }
    if visits.is_empty() {
        return Err("no visits on the target channels".into());
    }

    // Δt_tile (§4.1): 채널별 연속 방문 간격 중 5 분 이하의 99 % 분위수, 10 s 단위로 올림.
    let mut per_ch: Vec<Vec<i64>> = vec![Vec::new(); nch];
    for v in &visits {
        per_ch[v.j].push(v.t_ms);
    }
    let mut intervals: Vec<i64> = Vec::new();
    for ts in per_ch.iter_mut() {
        ts.sort_unstable();
        for w in ts.windows(2) {
            let d = w[1] - w[0];
            if d > 0 && d <= MAX_VISIT_INTERVAL_MS {
                intervals.push(d);
            }
        }
    }
    if intervals.is_empty() {
        return Err("no usable visit intervals (need consecutive visits on one channel)".into());
    }
    intervals.sort_unstable();
    report.interval_median_ms =
        intervals[((intervals.len() as f64 * 0.5).ceil() as usize).clamp(1, intervals.len()) - 1];
    let rank = ((DT_QUANTILE * intervals.len() as f64).ceil() as usize).clamp(1, intervals.len());
    let p99 = intervals[rank - 1];
    let dt = (p99 + DT_ROUND_MS - 1) / DT_ROUND_MS * DT_ROUND_MS;
    if MS_PER_DAY % dt != 0 {
        return Err(format!("Δt_tile {dt} ms does not divide one day"));
    }
    report.intervals_used = intervals.len();
    report.dt_p99_raw_ms = p99;
    report.dt_tile_ms = dt;

    // 프레임별 채널 평균(선형) → dB
    let mut acc: HashMap<(i64, usize), (f64, u32)> = HashMap::new();
    let mut kmin = i64::MAX;
    let mut kmax = i64::MIN;
    for v in &visits {
        let k = v.t_ms.div_euclid(dt);
        kmin = kmin.min(k);
        kmax = kmax.max(k);
        if let Some(p) = v.p_mw {
            let e = acc.entry((k, v.j)).or_insert((0.0, 0));
            e.0 += p;
            e.1 += 1;
        }
    }
    // 창이 있으면 프레임 범위는 창의 첫 현지 자정부터 끝 다음 자정 직전까지다.
    // 방문이 없는 가장자리 날도 결측 프레임으로 남아 A 가 창 길이와 같게 된다(명세 3절).
    let (kmin, kmax) = match opts.window {
        Some((lo, hi)) => {
            let lo_k = if lo == i64::MIN {
                kmin
            } else {
                frame_at_local_midnight(&opts.tz, lo, dt)?
            };
            let hi_k = if hi == i64::MAX {
                kmax
            } else {
                frame_at_local_midnight(&opts.tz, hi + 1, dt)? - 1
            };
            (lo_k, hi_k)
        }
        None => (kmin, kmax),
    };
    if kmax < kmin {
        return Err("window contains no frames".into());
    }
    let n_frames = (kmax - kmin + 1) as usize;
    let mut timestamps_ms = Vec::with_capacity(n_frames);
    let mut db = Vec::with_capacity(n_frames * nch);
    for k in kmin..=kmax {
        timestamps_ms.push(k * dt);
        let mut any = false;
        for j in 0..nch {
            match acc.get(&(k, j)) {
                Some(&(sum, n)) if n > 0 => {
                    any = true;
                    let y = sum / f64::from(n);
                    db.push((10.0 * y.log10()) as f32);
                }
                _ => db.push(f32::NAN),
            }
        }
        if any {
            report.frames_with_value += 1;
        }
    }
    report.frames = n_frames;

    let source = serde_json::json!({
        "kind": "channelized",
        "adapter": ADAPTER_NAME,
        "dataset": "NIST mds2-2553 time series",
        "site": "00",
        "tz": opts.tz.name(),
        "value_cutoff_local_date": opts.value_cutoff_label,
        "dt_tile_ms": dt,
        "channels_mhz": opts.channels_mhz,
        "unit": "dBm (visit mean, linear mW averaged per frame, then 10*log10)",
    });
    let series = PsdSeries {
        n_bins: nch,
        freq_start_hz: opts.channels_mhz[0] * 1e6,
        freq_step_hz: step * 1e6,
        // 고정 오프셋 칸은 표준시 값으로 둔다. 실제 시간대는 source.tz 가 정한다.
        tz_offset_minutes: match opts.tz {
            Tz::Fixed(m) => m,
            Tz::AmericaDenver => -420,
        },
        quantity: Some("channel visit power, dBm".into()),
        source,
        timestamps_ms,
        db,
    };
    series.validate()?;
    Ok((series, report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    const CH: [f64; 3] = [2412.0, 2437.0, 2462.0];

    fn opts(cutoff: &str) -> AdapterOptions {
        let (_, day) = parse_local_time(&format!("{cutoff} 00:00:00")).unwrap();
        AdapterOptions {
            channels_mhz: CH.to_vec(),
            value_cutoff_day: day,
            value_cutoff_label: cutoff.into(),
            tz: Tz::AmericaDenver,
            window: None,
        }
    }

    fn run(text: &str, o: &AdapterOptions) -> Result<(PsdSeries, AdapterReport), String> {
        adapt(Cursor::new(text.as_bytes().to_vec()), o)
    }

    const HDR: &str = "Local time,Frequency MHz,Sweep number,s1,s2";
    /// Δt 를 정하려고 2462 MHz 채널에 6 s 간격 방문 3 개를 더한다(2020-08-24, 상한 이전).
    const FILL: &str = "2020-08-24 12:00:00,2462,1,1.0,1.0\n2020-08-24 12:00:06,2462,1,1.0,1.0\n2020-08-24 12:00:12,2462,1,1.0,1.0\n";

    fn fmt_hms_ms(total_ms: i64) -> String {
        let h = total_ms / 3_600_000;
        let m = (total_ms / 60_000) % 60;
        let s = (total_ms / 1000) % 60;
        let ms = total_ms % 1000;
        format!("2020-08-24 {h:02}:{m:02}:{s:02}.{ms:03}")
    }

    #[test]
    fn real_header_and_three_digit_frequency_labels_are_accepted() {
        // 실제 파일: 머리글 "Time,Frequency,Sweep,…", 주파수는 "2.41e+03" 같은 유효숫자 3 자리 표기.
        let text = "Time,Frequency,Sweep,s1\n\
            2020-08-24 00:00:00.020999,2.41e+03,0,1e-9\n\
            2020-08-24 00:00:06.020999,2.41e+03,0,1e-9\n\
            2020-08-24 00:00:00.020999,2.44e+03,0,1e-9\n\
            2020-08-24 00:00:06.020999,2.44e+03,0,1e-9\n\
            2020-08-24 00:00:00.020999,2.46e+03,0,1e-9\n\
            2020-08-24 00:00:06.020999,2.46e+03,0,1e-9\n\
            2020-08-24 00:00:18.020999,2.40e+03,0,1e-9\n";
        let o = opts("2020-09-29");
        let (s, r) = run(text, &o).unwrap();
        assert_eq!(r.visits_per_channel, vec![2, 2, 2]);
        assert_eq!(r.rows_other_frequency, 1);
        assert_eq!(s.n_bins, 3);
    }

    #[test]
    fn unsorted_rows_give_the_same_series_and_report() {
        let sorted = format!(
            "{HDR}\n{}\n{}\n{}\n",
            "2020-08-24 00:00:00,2462,0,1e-9,1e-9",
            "2020-08-24 00:00:06,2462,0,1e-9,1e-9",
            "2020-08-24 00:00:12,2462,0,1e-9,1e-9"
        );
        let shuffled = format!(
            "{HDR}\n{}\n{}\n{}\n",
            "2020-08-24 00:00:12,2462,0,1e-9,1e-9",
            "2020-08-24 00:00:00,2462,0,1e-9,1e-9",
            "2020-08-24 00:00:06,2462,0,1e-9,1e-9"
        );
        let (a, ra) = run(&sorted, &opts("2020-09-29")).unwrap();
        let (b, rb) = run(&shuffled, &opts("2020-09-29")).unwrap();
        assert_eq!(ra, rb);
        assert_eq!(a.db.len(), b.db.len());
        assert!(
            a.db.iter()
                .zip(&b.db)
                .all(|(x, y)| x.to_bits() == y.to_bits() || (x.is_nan() && y.is_nan()))
        );
    }

    #[test]
    fn rows_outside_the_window_are_dropped_without_reading_power() {
        let text = format!(
            "{HDR}\n{}\n{}\n{}\n",
            "2020-08-23 23:59:54,2462,0,1e-9,1e-9",
            "2020-08-24 00:00:00,2462,0,1e-9,1e-9",
            "2020-08-24 00:00:06,2462,0,1e-9,1e-9"
        );
        let day = |s: &str| parse_local_time(&format!("{s} 00:00:00")).unwrap().1;
        let mut o = opts("2020-09-29");
        o.window = Some((day("2020-08-24"), day("2020-10-25")));
        let (_, r) = run(&text, &o).unwrap();
        assert_eq!(r.rows_outside_window, 1);
        assert_eq!(r.visits_per_channel, vec![0, 0, 2]);
    }

    #[test]
    fn six_digit_fraction_is_read_to_milliseconds() {
        let (ms, _) = parse_local_time("2020-08-13 19:52:24.020999").unwrap();
        let (base, _) = parse_local_time("2020-08-13 19:52:24").unwrap();
        assert_eq!(ms - base, 20);
    }

    #[test]
    fn parse_local_time_known_answers() {
        // 1970-01-01 00:00:00 = 0
        assert_eq!(parse_local_time("1970-01-01 00:00:00").unwrap(), (0, 0));
        // 2020-08-24 00:00:00.500
        let (ms, day) = parse_local_time("2020-08-24 00:00:00.500").unwrap();
        assert_eq!(day, days_from_civil(2020, 8, 24));
        assert_eq!(ms, day * MS_PER_DAY + 500);
        assert!(parse_local_time("2020-13-01 00:00:00").is_err());
        assert!(parse_local_time("2020-08-24 25:00:00").is_err());
        assert!(parse_local_time("2020-08-24").is_err());
    }

    #[test]
    fn visit_means_and_missing_frames_known_answer() {
        // 채널 0 의 두 방문(5 s 간격)은 같은 10 s 프레임에 있다. 평균은 (2 + 4) / 2 = 3 mW.
        let text = format!(
            "{HDR}\n\
             2020-08-24 00:00:00,2412,1,1.0,3.0\n\
             2020-08-24 00:00:05,2412,1,4.0,\n\
             2020-08-24 00:00:30,2437,1,10.0,\n"
        );
        let (s, r) = run(&text, &opts("2020-10-30")).unwrap();
        assert_eq!(r.dt_tile_ms, 10_000);
        assert_eq!(r.blocks, 1);
        assert_eq!(s.n_bins, 3);
        assert!((s.freq_step_hz - 25e6).abs() < 1.0);
        // 프레임 0: 채널 0 = 10·log10(3), 채널 1 결측, 채널 2 결측
        let t0 = s.timestamps_ms[0];
        assert_eq!(t0 % 10_000, 0);
        let row0 = s.row(0);
        assert!(
            (f64::from(row0[0]) - 10.0 * 3f64.log10()).abs() < 1e-5,
            "{row0:?}"
        );
        assert!(row0[1].is_nan() && row0[2].is_nan());
        // 프레임 3 = 00:00:30: 채널 1 = 10 dBm
        let row3 = s.row(3);
        assert!((f64::from(row3[1]) - 10.0).abs() < 1e-5, "{row3:?}");
        // 바로 앞 프레임 1, 2 는 방문이 없다
        assert!(s.row(1).iter().all(|v| v.is_nan()));
        assert_eq!(s.timestamps_ms.len(), 4);
    }

    #[test]
    fn cutoff_does_not_parse_power_fields_and_blanks_those_tiles() {
        // 상한 2020-10-30 이후 행의 전력 칸은 파싱하지 않는다(읽지 않음): 잘못된 텍스트여도 오류가 없다.
        let text = format!(
            "{HDR}\n{FILL}\
             2020-10-29 00:00:00,2412,1,1.0,1.0\n\
             2020-10-30 00:00:00,2412,1,nope,???\n\
             2020-10-30 00:00:05,2437,1,garbage,\n"
        );
        let (s, r) = run(&text, &opts("2020-10-30")).unwrap();
        assert_eq!(r.visits_after_cutoff, 2);
        assert_eq!(r.power_fields_skipped_after_cutoff, 4);
        assert_eq!(r.after_cutoff_visits_per_channel, vec![1, 1, 0]);
        // 상한 이전 행만 파싱: 2 칸 + 채움 행 6 칸
        assert_eq!(r.power_fields_parsed_before_cutoff, 8);
        // 상한 이후 프레임(마지막 행)은 모두 결측
        let last = s.n_rows() - 1;
        assert!(s.row(last).iter().all(|v| v.is_nan()), "{:?}", s.row(last));
        // 상한 날짜의 자정(UTC) 이후 행은 모두 결측이어야 한다
        let cut = match Tz::AmericaDenver.local_to_utc(days_from_civil(2020, 10, 30) * MS_PER_DAY) {
            LocalTime::Unique(t) => t,
            other => panic!("{other:?}"),
        };
        for (r, &t) in s.timestamps_ms.iter().enumerate() {
            if t >= cut {
                assert!(
                    s.row(r).iter().all(|v| v.is_nan()),
                    "row {r} after cutoff has a value"
                );
            }
        }
    }

    #[test]
    fn bad_power_before_cutoff_is_an_error_with_line_number() {
        let text = format!("{HDR}\n2020-10-29 00:00:00,2412,1,nope,1.0\n");
        let e = run(&text, &opts("2020-10-30")).unwrap_err();
        assert!(e.contains("line 2") && e.contains("nope"), "{e}");
    }

    #[test]
    fn dst_repeated_hour_and_spring_gap_are_dropped() {
        let text = format!(
            "{HDR}\n{FILL}\
             2020-03-08 02:30:00,2412,1,1.0,1.0\n\
             2020-03-08 01:30:00,2412,1,1.0,1.0\n\
             2020-11-01 01:30:00,2437,1,1.0,1.0\n\
             2020-11-01 00:30:00,2437,1,1.0,1.0\n"
        );
        let (_, r) = run(&text, &opts("2020-12-31")).unwrap();
        assert_eq!(r.rows_nonexistent_local, 1);
        assert_eq!(r.rows_ambiguous_local, 1);
        // 유효 방문 2 개 + 채움 3 개
        assert_eq!(r.visits_before_cutoff, 5);
    }

    #[test]
    fn other_frequencies_are_skipped_and_counted() {
        let text = format!(
            "{HDR}\n{FILL}\
             2020-08-24 00:00:00,2450,1,1.0,1.0\n\
             2020-08-24 00:00:10,2412,1,1.0,1.0\n"
        );
        let (_, r) = run(&text, &opts("2020-12-31")).unwrap();
        assert_eq!(r.rows_other_frequency, 1);
        assert_eq!(r.visits_before_cutoff, 3 + 1);
    }

    #[test]
    fn dt_tile_rounds_the_p99_interval_up_to_ten_seconds() {
        // 채널 0 의 간격 12.5 s 만 있다: p99 = 12.5 s → 올림 20 s
        let mut text = String::from(HDR);
        text.push('\n');
        for i in 0..10 {
            text.push_str(&format!("{},2412,1,1.0,1.0\n", fmt_hms_ms(i * 12_500)));
        }
        text.push_str(FILL);
        let (_, r) = run(&text, &opts("2020-12-31")).unwrap();
        assert_eq!(r.dt_p99_raw_ms, 12_500);
        assert_eq!(r.dt_tile_ms, 20_000);
    }

    #[test]
    fn intervals_above_five_minutes_do_not_move_the_quantile() {
        // 6 s 간격 방문 99 개(간격 98 개) + 50 분 뒤 한 개: 5 분 초과 간격은 버린다 → p99 = 6 s, Δt = 10 s
        let mut text = String::from(HDR);
        text.push('\n');
        let mut secs: Vec<i64> = (0..99).map(|i| i * 6).collect();
        secs.push(3_000 + 588);
        for s in secs {
            text.push_str(&format!(
                "2020-08-24 {:02}:{:02}:{:02},2412,1,1.0,1.0\n",
                s / 3600,
                (s / 60) % 60,
                s % 60
            ));
        }
        let (_, r) = run(&text, &opts("2020-12-31")).unwrap();
        assert_eq!(r.dt_p99_raw_ms, 6_000);
        assert_eq!(r.dt_tile_ms, 10_000);
        assert_eq!(r.intervals_used, 98);
    }

    #[test]
    fn window_frames_cover_whole_local_days_even_without_visits_at_the_edges() {
        // 창 2020-08-24..2020-08-26 (3 일). 방문은 가운데 날 낮에만 있다. 프레임은 3 일 전체(결측 포함)여야 한다.
        let text = format!(
            "{HDR}\n2020-08-25 12:00:00,2462,0,1.0,1.0\n2020-08-25 12:00:06,2462,0,1.0,1.0\n2020-08-25 12:00:12,2462,0,1.0,1.0\n"
        );
        let day = |s: &str| parse_local_time(&format!("{s} 00:00:00")).unwrap().1;
        let mut o = opts("2020-09-29");
        o.window = Some((day("2020-08-24"), day("2020-08-26")));
        let (series, _) = run(&text, &o).unwrap();
        let dt = series.timestamps_ms[1] - series.timestamps_ms[0];
        let per_day = MS_PER_DAY / dt;
        assert_eq!(series.timestamps_ms.len() as i64, 3 * per_day);
        let (first_ms, _) = parse_local_time("2020-08-24 00:00:00").unwrap();
        // 자정은 UTC 06:00 (MDT). 첫 프레임은 창 시작 자정이다.
        assert_eq!(series.timestamps_ms[0], first_ms + 6 * 3_600_000);
        // 방문이 없는 첫 날의 칸은 전부 결측이다.
        let nch = 3usize;
        assert!(
            series.db[..per_day as usize * nch]
                .iter()
                .all(|x| x.is_nan())
        );
    }

    #[test]
    fn local_time_rejects_negative_fields_and_impossible_days() {
        assert!(parse_local_time("2020-08-24 -1:00:00").is_err());
        assert!(parse_local_time("2020-08-24 00:-1:00").is_err());
        assert!(parse_local_time("2020-08-24 00:00:-1").is_err());
        assert!(parse_local_time("2020-02-31 00:00:00").is_err());
        assert!(parse_local_time("2021-02-29 00:00:00").is_err());
        assert!(parse_local_time("2020-02-29 00:00:00").is_ok());
        assert!(parse_local_time("2020-04-31 00:00:00").is_err());
    }
}
