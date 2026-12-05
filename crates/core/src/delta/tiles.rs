//! 점수와 타일 집계.
//!
//! 칸 점수 z = (S − 위치) / 척도 (dB, 강건 척도). 한쪽(전력 증가) 방향이다.
//! 타일 = 연속 `bins` 개 bin × 현지 자정에 맞춘 `minutes` 분 시간 칸. 타일은 날짜를 넘지 않는다
//! (일 단위 블록 부트스트랩의 단위와 맞추려고). 타일 점수 = 유효 칸 z 의 평균(또는 최댓값).
//!
//! 유효 칸 = 결측이 아니고 학습 표본이 충분한 bin(`bin_ok`). 유효 칸이
//! `min_valid_frac` 미만인 타일은 평가하지 않는다. 양성 타일 = 한 송신원이 유효 칸의
//! `pos_cover` 이상을 덮는 타일(주입본에서 점수), 음성 = 주입하지 않은 평가 데이터의 모든 타일.

use super::inject::{Injection, NO_EMITTER};
use super::series::{PsdSeries, TimeCtx};
use serde::Serialize;
use std::ops::Range;
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TileScore {
    Mean,
    Max,
}

impl FromStr for TileScore {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "mean" => Ok(Self::Mean),
            "max" => Ok(Self::Max),
            _ => Err(format!("unknown tile score {s:?} (expected mean or max)")),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct TileConfig {
    pub bins: usize,
    pub minutes: u32,
    pub min_valid_frac: f64,
    pub pos_cover: f64,
    pub score: TileScore,
}

impl TileConfig {
    pub fn validate(&self) -> Result<(), String> {
        if self.bins == 0 {
            return Err("tile bins must be >= 1".into());
        }
        if self.minutes == 0 || 1440 % self.minutes != 0 {
            return Err("tile minutes must divide 1440".into());
        }
        for (name, v) in [
            ("min_valid_frac", self.min_valid_frac),
            ("pos_cover", self.pos_cover),
        ] {
            if !(v > 0.0 && v <= 1.0) {
                return Err(format!("{name} must be in (0, 1]"));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct Tile {
    pub day: i64,
    /// 하루 안 시간 칸 번호.
    pub slot: u32,
    /// 시간 칸 시작 시각의 현지 hour-of-day.
    pub hour: u8,
    /// 절대 행 범위.
    pub rows: Range<usize>,
    pub bins: Range<usize>,
    /// 평가 bin(`bin_ok`) 칸 수와 그중 유효 칸 수.
    pub n_cells: usize,
    pub n_valid: usize,
    /// 가장 많이 덮은 송신원과 그 송신원이 덮은 유효 칸 수.
    pub emitter: u32,
    pub covered: usize,
}

impl Tile {
    /// 주된 송신원이 덮은 유효 칸 비율.
    pub fn coverage(&self) -> f64 {
        self.covered as f64 / self.n_valid as f64
    }
}

#[derive(Debug, Clone)]
pub struct TileGrid {
    pub tiles: Vec<Tile>,
    pub skipped_low_valid: usize,
}

/// 평가 행 범위의 타일 격자. 결측 칸은 깨끗한 원본 `s` 로 판정한다(주입은 결측 칸을 건드리지 않는다).
pub fn build_tiles(
    s: &PsdSeries,
    ctx: &[TimeCtx],
    rows: Range<usize>,
    bin_ok: &[bool],
    inj: Option<&Injection>,
    cfg: &TileConfig,
) -> Result<TileGrid, String> {
    cfg.validate()?;
    let n = s.n_bins;
    if bin_ok.len() != n || rows.end > s.n_rows() || ctx.len() != s.n_rows() {
        return Err("tile grid inputs do not match the series".into());
    }
    let key = |r: usize| (ctx[r].day, ctx[r].minute_of_day / cfg.minutes);
    let mut tiles = Vec::new();
    let mut skipped = 0;
    let mut counts: Vec<(u32, usize)> = Vec::new();
    let mut r = rows.start;
    while r < rows.end {
        let k = key(r);
        let mut e = r + 1;
        while e < rows.end && key(e) == k {
            e += 1;
        }
        for b0 in (0..n).step_by(cfg.bins) {
            let b1 = (b0 + cfg.bins).min(n);
            let ok_bins = bin_ok[b0..b1].iter().filter(|&&x| x).count();
            if ok_bins == 0 {
                continue;
            }
            let n_cells = (e - r) * ok_bins;
            let mut n_valid = 0;
            counts.clear();
            for rr in r..e {
                let row = s.row(rr);
                for b in (b0..b1).filter(|&b| bin_ok[b] && !row[b].is_nan()) {
                    n_valid += 1;
                    let id = inj.map_or(NO_EMITTER, |i| i.truth_at(rr, b));
                    if id != NO_EMITTER {
                        match counts.iter_mut().find(|c| c.0 == id) {
                            Some(c) => c.1 += 1,
                            None => counts.push((id, 1)),
                        }
                    }
                }
            }
            if n_valid == 0 || (n_valid as f64) < cfg.min_valid_frac * n_cells as f64 {
                skipped += 1;
                continue;
            }
            // 가장 많이 덮은 송신원(동률이면 id 가 작은 쪽)
            let (emitter, covered) = counts
                .iter()
                .copied()
                .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))
                .unwrap_or((NO_EMITTER, 0));
            tiles.push(Tile {
                day: k.0,
                slot: k.1,
                hour: (k.1 * cfg.minutes / 60) as u8,
                rows: r..e,
                bins: b0..b1,
                n_cells,
                n_valid,
                emitter,
                covered,
            });
        }
        r = e;
    }
    Ok(TileGrid {
        tiles,
        skipped_low_valid: skipped,
    })
}

/// 행 하나의 z 점수: 유효 칸이고 위치·척도가 유한하면 (x − loc) / scale, 아니면 NaN.
pub fn z_row(row: &[f32], loc: &[f32], scale: &[f32], bin_ok: &[bool], out: &mut [f32]) {
    for (b, o) in out.iter_mut().enumerate() {
        let (x, l, s) = (row[b], loc[b], scale[b]);
        *o = if bin_ok[b] && !x.is_nan() && l.is_finite() && s.is_finite() && s > 0.0 {
            (x - l) / s
        } else {
            f32::NAN
        };
    }
}

/// 타일 점수. `z` 는 행 `z_row0` 부터의 행 우선 [행 × n_bins] z 점수.
/// 기준선이 유효 칸의 위치·척도를 내지 못하면(칸 수 불일치) 오류다: 기준선끼리 같은 타일 집합을 쓰게 하려는 것.
pub fn score_tiles<'a>(
    z: &[f32],
    z_row0: usize,
    n_bins: usize,
    tiles: impl IntoIterator<Item = &'a Tile>,
    score: TileScore,
) -> Result<Vec<f32>, String> {
    let mut out = Vec::new();
    for t in tiles {
        let (mut sum, mut max, mut cnt) = (0f64, f32::NEG_INFINITY, 0usize);
        for r in t.rows.clone() {
            let zr = &z[(r - z_row0) * n_bins..(r - z_row0 + 1) * n_bins];
            for &v in zr[t.bins.clone()].iter().filter(|v| !v.is_nan()) {
                sum += v as f64;
                max = max.max(v);
                cnt += 1;
            }
        }
        if cnt != t.n_valid {
            return Err(format!(
                "baseline produced estimates for {cnt} of {} valid cells in a tile (day {}, slot {}, bins {:?})",
                t.n_valid, t.day, t.slot, t.bins
            ));
        }
        out.push(match score {
            TileScore::Mean => (sum / cnt as f64) as f32,
            TileScore::Max => max,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::delta::series::{MS_PER_MINUTE, day_start_ms};

    fn series(rows: usize, n: usize) -> (PsdSeries, Vec<TimeCtx>) {
        // 5분 간격, 현지 자정 23:30 부터 시작해 날짜를 넘긴다
        let t0 = day_start_ms(20_458, 0) - 30 * MS_PER_MINUTE;
        let ts: Vec<i64> = (0..rows as i64)
            .map(|k| t0 + k * 5 * MS_PER_MINUTE)
            .collect();
        let s = PsdSeries {
            n_bins: n,
            freq_start_hz: 0.0,
            freq_step_hz: 1.0,
            tz_offset_minutes: 0,
            quantity: None,
            source: serde_json::Value::Null,
            db: (0..rows * n).map(|i| i as f32).collect(),
            timestamps_ms: ts,
        };
        let ctx = s.time_ctx();
        (s, ctx)
    }

    fn cfg() -> TileConfig {
        TileConfig {
            bins: 4,
            minutes: 15,
            min_valid_frac: 0.5,
            pos_cover: 0.5,
            score: TileScore::Mean,
        }
    }

    #[test]
    fn grid_aligns_to_local_slots_and_day_boundary() {
        let (s, ctx) = series(12, 10); // 23:30 ~ 00:25
        let ok = vec![true; 10];
        let g = build_tiles(&s, &ctx, 0..12, &ok, None, &cfg()).unwrap();
        // 시간 칸: 23:30, 23:45, 00:00, 00:15(각 3행) → 4개 × 주파수 [0..4, 4..8, 8..10] 3개
        assert_eq!(g.tiles.len(), 12);
        let t = &g.tiles[0];
        assert_eq!(
            (t.rows.clone(), t.bins.clone(), t.hour, t.slot),
            (0..3, 0..4, 23, 94)
        );
        let last = g.tiles.last().unwrap();
        assert_eq!(
            (last.rows.clone(), last.bins.clone(), last.hour),
            (9..12, 8..10, 0)
        );
        assert_eq!(g.tiles[6].day, ctx[0].day + 1);
        assert!(
            g.tiles
                .iter()
                .all(|t| t.emitter == NO_EMITTER && t.n_valid == t.n_cells)
        );
    }

    #[test]
    fn invalid_bins_and_missing_cells() {
        let (mut s, ctx) = series(3, 8);
        let mut ok = vec![true; 8];
        ok[4..8].iter_mut().for_each(|x| *x = false); // 둘째 주파수 타일 전체 제외
        // 첫 타일 12칸 중 7칸 결측 → 5/12 < 0.5 → 건너뜀
        for i in [0, 1, 2, 3, 8, 9, 10] {
            s.db[i] = f32::NAN;
        }
        let g = build_tiles(&s, &ctx, 0..3, &ok, None, &cfg()).unwrap();
        assert_eq!(g.tiles.len(), 0);
        assert_eq!(g.skipped_low_valid, 1);
    }

    #[test]
    fn mean_and_max_scores_and_count_check() {
        let (s, ctx) = series(3, 4);
        let ok = vec![true; 4];
        let g = build_tiles(&s, &ctx, 0..3, &ok, None, &cfg()).unwrap();
        // z = 값 그대로(0..12) → 평균 5.5, 최댓값 11
        let z: Vec<f32> = s.db.clone();
        assert_eq!(
            score_tiles(&z, 0, 4, &g.tiles, TileScore::Mean).unwrap(),
            vec![5.5]
        );
        assert_eq!(
            score_tiles(&z, 0, 4, &g.tiles, TileScore::Max).unwrap(),
            vec![11.0]
        );
        let mut zbad = z.clone();
        zbad[0] = f32::NAN;
        assert!(score_tiles(&zbad, 0, 4, &g.tiles, TileScore::Mean).is_err());
        // z_row
        let mut out = [0f32; 3];
        z_row(
            &[1.0, f32::NAN, 3.0],
            &[0.0, 0.0, f32::NAN],
            &[2.0, 1.0, 1.0],
            &[true; 3],
            &mut out,
        );
        assert_eq!(out[0], 0.5);
        assert!(out[1].is_nan() && out[2].is_nan());
    }
}
