//! 장기 PSD 시계열 S[t, f] 와 파일 형식(.wmpsd).
//!
//! 메모리 표현: dB(f32), 행 우선 [행 × bin], 결측 칸은 NaN.
//! 파일 형식(docs/v0.3/harness.md):
//!   magic `WMPSDSv1`(8) · 헤더 길이 u64 LE · 헤더 JSON · 0 패딩(8바이트 정렬)
//!   · 타임스탬프 i64 LE [행] (UTC Unix ms) · 값 f32 LE [행 × bin] · 결측 마스크 u8 [행 × bin]
//! 값만으로 결측을 추측하지 않도록 마스크를 따로 둔다. 실제 데이터 어댑터는 이 형식으로 변환만 한다.

use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

pub const MAGIC: [u8; 8] = *b"WMPSDSv1";
pub const FORMAT_NAME: &str = "wavemanta-psd-series";
pub const FORMAT_VERSION: u32 = 1;
pub const MS_PER_MINUTE: i64 = 60_000;
pub const MS_PER_HOUR: i64 = 3_600_000;
pub const MS_PER_DAY: i64 = 86_400_000;
/// 선형 → dB 변환 하한(V0.1 PSD 와 같은 값).
const LIN_FLOOR: f64 = 1e-30;
/// 헤더 길이 상한: 손상된 파일에서 거대한 할당을 막는다.
const MAX_HEADER_LEN: u64 = 16 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Unit {
    /// 10·log10(전력). 기준(dBm/Hz 등)은 `quantity` 에 적는다.
    Db,
    /// 선형 전력(음이 아님).
    Linear,
}

/// 파일 헤더(JSON). 모르는 필드는 무시한다(앞으로 필드를 더해도 옛 리더가 읽을 수 있게).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Header {
    pub format: String,
    pub version: u32,
    pub n_rows: usize,
    pub n_bins: usize,
    /// bin 0 의 중심 주파수(Hz). bin 간격은 균일하다.
    pub freq_start_hz: f64,
    pub freq_step_hz: f64,
    pub unit: Unit,
    /// 시간대 특성(hour-of-day, 요일, 날짜 경계)에 쓰는 고정 현지 시차(분). DST 는 다루지 않는다.
    #[serde(default)]
    pub tz_offset_minutes: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quantity: Option<String>,
    /// 출처 메타데이터(자유 형식).
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub source: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PsdSeries {
    pub n_bins: usize,
    pub freq_start_hz: f64,
    pub freq_step_hz: f64,
    pub tz_offset_minutes: i32,
    pub quantity: Option<String>,
    pub source: serde_json::Value,
    /// UTC Unix 밀리초, 엄격히 증가.
    pub timestamps_ms: Vec<i64>,
    /// dB, 행 우선. 결측 = NaN.
    pub db: Vec<f32>,
}

/// 한 행의 시간 특성(현지 시각 기준).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeCtx {
    pub t_ms: i64,
    /// 현지 날짜 번호(1970-01-01 = 0).
    pub day: i64,
    pub minute_of_day: u32,
    pub hour: u8,
    /// 0 = 월요일 … 6 = 일요일.
    pub weekday: u8,
}

impl TimeCtx {
    pub fn new(t_ms: i64, tz_offset_minutes: i32) -> Self {
        let local = t_ms + tz_offset_minutes as i64 * MS_PER_MINUTE;
        let day = local.div_euclid(MS_PER_DAY);
        let minute_of_day = (local.rem_euclid(MS_PER_DAY) / MS_PER_MINUTE) as u32;
        Self {
            t_ms,
            day,
            minute_of_day,
            hour: (minute_of_day / 60) as u8,
            // 1970-01-01 은 목요일(3)
            weekday: (day + 3).rem_euclid(7) as u8,
        }
    }

    pub fn weekend(&self) -> bool {
        self.weekday >= 5
    }
}

/// 현지 날짜 `day` 가 시작하는 UTC 시각(ms).
pub fn day_start_ms(day: i64, tz_offset_minutes: i32) -> i64 {
    day * MS_PER_DAY - tz_offset_minutes as i64 * MS_PER_MINUTE
}

/// 그레고리력 날짜 → 날짜 번호(1970-01-01 = 0). H. Hinnant 의 days_from_civil.
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = m as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// 날짜 번호 → (연, 월, 일).
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    (y, m, d)
}

/// "YYYY-MM-DD" → 날짜 번호.
pub fn parse_date(s: &str) -> Result<i64, String> {
    let bad = || format!("invalid date {s:?} (expected YYYY-MM-DD)");
    let mut it = s.split('-');
    let (y, m, d) = match (it.next(), it.next(), it.next(), it.next()) {
        (Some(y), Some(m), Some(d), None) => (y, m, d),
        _ => return Err(bad()),
    };
    let y: i64 = y.parse().map_err(|_| bad())?;
    let m: u32 = m.parse().map_err(|_| bad())?;
    let d: u32 = d.parse().map_err(|_| bad())?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return Err(bad());
    }
    let day = days_from_civil(y, m, d);
    if civil_from_days(day) != (y, m, d) {
        return Err(bad());
    }
    Ok(day)
}

pub fn format_day(day: i64) -> String {
    let (y, m, d) = civil_from_days(day);
    format!("{y:04}-{m:02}-{d:02}")
}

fn io_err(e: std::io::Error) -> String {
    format!("I/O error: {e}")
}

fn pad_len(n: usize) -> usize {
    (8 - n % 8) % 8
}

impl PsdSeries {
    pub fn n_rows(&self) -> usize {
        self.timestamps_ms.len()
    }

    pub fn row(&self, r: usize) -> &[f32] {
        &self.db[r * self.n_bins..(r + 1) * self.n_bins]
    }

    pub fn row_mut(&mut self, r: usize) -> &mut [f32] {
        let n = self.n_bins;
        &mut self.db[r * n..(r + 1) * n]
    }

    pub fn bin_frequency_hz(&self, b: usize) -> f64 {
        self.freq_start_hz + b as f64 * self.freq_step_hz
    }

    pub fn time_ctx(&self) -> Vec<TimeCtx> {
        self.timestamps_ms
            .iter()
            .map(|&t| TimeCtx::new(t, self.tz_offset_minutes))
            .collect()
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.n_bins == 0 {
            return Err("n_bins must be > 0".into());
        }
        let grid_ok = self.freq_start_hz.is_finite()
            && self.freq_step_hz.is_finite()
            && self.freq_step_hz > 0.0;
        if !grid_ok {
            return Err("frequency grid must be finite with a positive step".into());
        }
        if self.tz_offset_minutes.abs() > 18 * 60 {
            return Err(format!(
                "tz_offset_minutes out of range: {}",
                self.tz_offset_minutes
            ));
        }
        if self.db.len() != self.n_rows() * self.n_bins {
            return Err(format!(
                "value count {} != rows {} x bins {}",
                self.db.len(),
                self.n_rows(),
                self.n_bins
            ));
        }
        if let Some(i) = self.timestamps_ms.windows(2).position(|w| w[1] <= w[0]) {
            return Err(format!(
                "timestamps must be strictly increasing (row {})",
                i + 1
            ));
        }
        if let Some(i) = self.db.iter().position(|v| v.is_infinite()) {
            return Err(format!(
                "infinite value at row {}, bin {}",
                i / self.n_bins,
                i % self.n_bins
            ));
        }
        Ok(())
    }

    pub fn header(&self, unit: Unit) -> Header {
        Header {
            format: FORMAT_NAME.into(),
            version: FORMAT_VERSION,
            n_rows: self.n_rows(),
            n_bins: self.n_bins,
            freq_start_hz: self.freq_start_hz,
            freq_step_hz: self.freq_step_hz,
            unit,
            tz_offset_minutes: self.tz_offset_minutes,
            quantity: self.quantity.clone(),
            source: self.source.clone(),
        }
    }

    pub fn write_to<W: Write>(&self, mut w: W, unit: Unit) -> Result<(), String> {
        self.validate()?;
        let h = serde_json::to_vec(&self.header(unit)).map_err(|e| e.to_string())?;
        w.write_all(&MAGIC).map_err(io_err)?;
        w.write_all(&(h.len() as u64).to_le_bytes())
            .map_err(io_err)?;
        w.write_all(&h).map_err(io_err)?;
        w.write_all(&[0u8; 8][..pad_len(MAGIC.len() + 8 + h.len())])
            .map_err(io_err)?;
        let ts: Vec<u8> = self
            .timestamps_ms
            .iter()
            .flat_map(|t| t.to_le_bytes())
            .collect();
        w.write_all(&ts).map_err(io_err)?;
        let mut buf = Vec::with_capacity(self.n_bins * 4);
        for r in 0..self.n_rows() {
            buf.clear();
            for &v in self.row(r) {
                let out = match (v.is_nan(), unit) {
                    (true, _) => f32::NAN,
                    (false, Unit::Db) => v,
                    (false, Unit::Linear) => 10f64.powf(v as f64 / 10.0) as f32,
                };
                buf.extend_from_slice(&out.to_le_bytes());
            }
            w.write_all(&buf).map_err(io_err)?;
        }
        for r in 0..self.n_rows() {
            let mask: Vec<u8> = self.row(r).iter().map(|v| v.is_nan() as u8).collect();
            w.write_all(&mask).map_err(io_err)?;
        }
        w.flush().map_err(io_err)
    }

    pub fn read_from<R: Read>(r: R) -> Result<Self, String> {
        Self::read_impl(r, None)
    }

    pub fn save(&self, path: &Path, unit: Unit) -> Result<(), String> {
        let f = File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
        self.write_to(BufWriter::new(f), unit)
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let f = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let len = f.metadata().map_err(io_err)?.len();
        Self::read_impl(BufReader::new(f), Some(len))
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    /// `file_len` 을 알면 본문을 할당하기 전에 크기를 검사한다.
    fn read_impl<R: Read>(mut r: R, file_len: Option<u64>) -> Result<Self, String> {
        let mut magic = [0u8; 8];
        r.read_exact(&mut magic).map_err(io_err)?;
        if magic != MAGIC {
            return Err("not a WaveManta PSD series file (bad magic)".into());
        }
        let mut lb = [0u8; 8];
        r.read_exact(&mut lb).map_err(io_err)?;
        let hlen = u64::from_le_bytes(lb);
        if hlen > MAX_HEADER_LEN {
            return Err(format!("header length {hlen} exceeds limit"));
        }
        let mut hb = vec![0u8; hlen as usize];
        r.read_exact(&mut hb).map_err(io_err)?;
        let h: Header = serde_json::from_slice(&hb).map_err(|e| format!("bad header JSON: {e}"))?;
        if h.format != FORMAT_NAME {
            return Err(format!("unexpected format {:?}", h.format));
        }
        if h.version != FORMAT_VERSION {
            return Err(format!("unsupported format version {}", h.version));
        }
        let pad = pad_len(16 + hb.len());
        let cells = h
            .n_rows
            .checked_mul(h.n_bins)
            .ok_or("n_rows x n_bins overflows")?;
        let body = (h.n_rows as u64)
            .checked_mul(8)
            .and_then(|t| t.checked_add(cells as u64 * 5))
            .ok_or("body size overflows")?;
        if let Some(len) = file_len {
            let expect = 16 + hlen + pad as u64 + body;
            if len != expect {
                return Err(format!(
                    "file size {len} does not match header (expected {expect} bytes)"
                ));
            }
        }
        let mut pb = [0u8; 8];
        r.read_exact(&mut pb[..pad]).map_err(io_err)?;
        let mut tb = vec![0u8; h.n_rows * 8];
        r.read_exact(&mut tb).map_err(io_err)?;
        let mut vb = vec![0u8; cells * 4];
        r.read_exact(&mut vb).map_err(io_err)?;
        let mut mb = vec![0u8; cells];
        r.read_exact(&mut mb).map_err(io_err)?;
        let mut extra = [0u8; 1];
        match r.read(&mut extra) {
            Ok(0) => {}
            Ok(_) => return Err("trailing bytes after the missing-value mask".into()),
            Err(e) => return Err(io_err(e)),
        }

        let timestamps_ms: Vec<i64> = tb
            .as_chunks::<8>()
            .0
            .iter()
            .map(|c| i64::from_le_bytes(*c))
            .collect();
        let mut db = Vec::with_capacity(cells);
        for (i, (c, &m)) in vb.as_chunks::<4>().0.iter().zip(&mb).enumerate() {
            let v = f32::from_le_bytes(*c);
            let at = || format!("row {}, bin {}", i / h.n_bins, i % h.n_bins);
            db.push(match m {
                1 => f32::NAN,
                0 => match h.unit {
                    Unit::Db if v.is_finite() => v,
                    Unit::Linear if v.is_finite() && v >= 0.0 => {
                        (10.0 * (v as f64).max(LIN_FLOOR).log10()) as f32
                    }
                    _ => {
                        return Err(format!("invalid value {v} not marked missing at {}", at()));
                    }
                },
                _ => return Err(format!("mask byte must be 0 or 1 at {}", at())),
            });
        }
        let s = Self {
            n_bins: h.n_bins,
            freq_start_hz: h.freq_start_hz,
            freq_step_hz: h.freq_step_hz,
            tz_offset_minutes: h.tz_offset_minutes,
            quantity: h.quantity,
            source: h.source,
            timestamps_ms,
            db,
        };
        s.validate()?;
        Ok(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> PsdSeries {
        PsdSeries {
            n_bins: 3,
            freq_start_hz: 1e9,
            freq_step_hz: 1e6,
            tz_offset_minutes: 60,
            quantity: Some("PSD, dBm/Hz".into()),
            source: serde_json::json!({"k": 1}),
            timestamps_ms: vec![0, 60_000, 120_000],
            db: vec![
                -100.0,
                -90.5,
                f32::NAN,
                -80.0,
                -70.0,
                -60.0,
                f32::NAN,
                f32::NAN,
                -55.25,
            ],
        }
    }

    fn same(a: &PsdSeries, b: &PsdSeries, tol: f32) {
        assert_eq!(a.timestamps_ms, b.timestamps_ms);
        assert_eq!(a.n_bins, b.n_bins);
        assert_eq!(a.tz_offset_minutes, b.tz_offset_minutes);
        assert_eq!(a.quantity, b.quantity);
        assert_eq!(a.source, b.source);
        for (x, y) in a.db.iter().zip(&b.db) {
            assert_eq!(x.is_nan(), y.is_nan());
            if !x.is_nan() {
                assert!((x - y).abs() <= tol, "{x} vs {y}");
            }
        }
    }

    #[test]
    fn roundtrip_db_and_linear() {
        let s = sample();
        for (unit, tol) in [(Unit::Db, 0.0), (Unit::Linear, 1e-4)] {
            let mut buf = Vec::new();
            s.write_to(&mut buf, unit).unwrap();
            // 헤더 뒤 본문은 8바이트 정렬
            let hlen = u64::from_le_bytes(buf[8..16].try_into().unwrap()) as usize;
            let body = 16 + hlen + pad_len(16 + hlen);
            assert_eq!(body % 8, 0);
            assert_eq!(buf.len(), body + 3 * 8 + 9 * 5);
            let r = PsdSeries::read_from(&buf[..]).unwrap();
            same(&s, &r, tol);
        }
    }

    #[test]
    fn rejects_corrupt_files() {
        let s = sample();
        let mut buf = Vec::new();
        s.write_to(&mut buf, Unit::Db).unwrap();
        let mut bad = buf.clone();
        bad[0] = b'X';
        assert!(
            PsdSeries::read_from(&bad[..])
                .unwrap_err()
                .contains("magic")
        );
        let mut extra = buf.clone();
        extra.push(0);
        assert!(
            PsdSeries::read_from(&extra[..])
                .unwrap_err()
                .contains("trailing")
        );
        assert!(PsdSeries::read_from(&buf[..buf.len() - 1]).is_err());
        // 마스크 0 인데 NaN → 오류
        let mut nan = buf.clone();
        let n = nan.len();
        nan[n - 7] = 0; // 첫 행의 마지막 칸(원래 결측)
        assert!(
            PsdSeries::read_from(&nan[..])
                .unwrap_err()
                .contains("not marked missing")
        );
    }

    #[test]
    fn validate_rejects_bad_series() {
        let mut s = sample();
        s.timestamps_ms[2] = 60_000;
        assert!(s.validate().unwrap_err().contains("strictly increasing"));
        let mut s = sample();
        s.db[0] = f32::NEG_INFINITY;
        assert!(s.validate().unwrap_err().contains("infinite"));
    }

    #[test]
    fn calendar() {
        // 2026-01-05 는 월요일
        let d = parse_date("2026-01-05").unwrap();
        assert_eq!(d, 20_458);
        assert_eq!(format_day(d), "2026-01-05");
        let c = TimeCtx::new(day_start_ms(d, 0) + 13 * MS_PER_HOUR + 5 * MS_PER_MINUTE, 0);
        assert_eq!((c.day, c.hour, c.minute_of_day, c.weekday), (d, 13, 785, 0));
        // 시차 +9h: UTC 2026-01-04 20:00 = 현지 2026-01-05 05:00
        let c = TimeCtx::new(day_start_ms(d, 0) - 4 * MS_PER_HOUR, 540);
        assert_eq!((c.day, c.hour, c.weekday), (d, 5, 0));
        // 1970 이전과 윤년
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
        assert_eq!(TimeCtx::new(-1, 0).weekday, 2); // 1969-12-31 수요일
        assert!(parse_date("2024-02-29").is_ok());
        assert!(parse_date("2026-02-29").is_err());
        assert!(parse_date("2026-1-5x").is_err());
        let sat = TimeCtx::new(day_start_ms(d + 5, 0), 0);
        assert!(sat.weekend() && !c.weekend());
    }
}
