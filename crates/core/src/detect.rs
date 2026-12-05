//! 단순 에너지 기반 신호 존재 탐지(ADR-0002).
//!
//! 프레임마다 잡음 바닥을 bin dB 값의 중앙값으로 추정하고, 인접 bin 묶음(타일)의
//! 평균 전력이 바닥보다 `threshold_db` 이상 높으면 탐지로 본다.
//! 학습·임계값 튜닝은 V0.1 범위 밖이다.

use serde::Serialize;

#[derive(Debug, Clone, Copy, Serialize)]
pub struct DetectorConfig {
    /// 타일 하나에 묶는 bin 수.
    pub group_bins: usize,
    /// 잡음 바닥 대비 문턱값(dB).
    pub threshold_db: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Tile {
    pub frame: u64,
    /// fftshift 된 bin 기준 타일 시작 bin.
    pub bin_start: usize,
    pub bin_end: usize,
    pub power_db: f32,
    pub floor_db: f32,
}

pub struct Detector {
    cfg: DetectorConfig,
    sorted: Vec<u32>,
}

impl Detector {
    pub fn new(cfg: DetectorConfig) -> Result<Self, String> {
        if cfg.group_bins == 0 {
            return Err("group_bins must be > 0".into());
        }
        if !cfg.threshold_db.is_finite() {
            return Err("threshold_db must be finite".into());
        }
        Ok(Self {
            cfg,
            sorted: Vec::new(),
        })
    }

    /// `psd_lin` 은 선형 PSD(음이 아님, fftshift 순서). 바닥·타일 전력은 dB 로 보고한다.
    /// 중앙값은 단조 변환과 순서가 같으므로 dB 중앙값과 같은 bin 을 고른다.
    pub fn process(&mut self, frame: u64, psd_lin: &[f32], mut emit: impl FnMut(Tile)) {
        if psd_lin.is_empty() {
            return;
        }
        // 음이 아닌 f32 는 비트 패턴(u32)의 대소가 값의 대소와 같다 → 정수 비교로 중앙값을 고른다.
        self.sorted.clear();
        self.sorted.extend(psd_lin.iter().map(|v| v.to_bits()));
        let mid = self.sorted.len() / 2;
        let (_, &mut floor_bits, _) = self.sorted.select_nth_unstable(mid);
        let floor_lin = f32::from_bits(floor_bits);
        // 비교를 선형 영역에서 한다: mean ≥ floor · 10^(threshold/10)
        let ratio = 10f32.powf(self.cfg.threshold_db / 10.0);
        let limit = floor_lin * ratio;
        let g = self.cfg.group_bins;
        let mut floor_db = None;
        for (t, chunk) in psd_lin.chunks(g).enumerate() {
            let mean = chunk.iter().sum::<f32>() / chunk.len() as f32;
            if mean >= limit {
                let floor_db = *floor_db.get_or_insert_with(|| 10.0 * floor_lin.log10());
                emit(Tile {
                    frame,
                    bin_start: t * g,
                    bin_end: t * g + chunk.len(),
                    power_db: 10.0 * mean.log10(),
                    floor_db,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stft::{PsdStft, StftConfig};
    use crate::synth::{Synth, ToneSpec};

    fn run(x: &[num_complex::Complex32], cfg: StftConfig, det: DetectorConfig) -> (u64, Vec<Tile>) {
        let mut s = PsdStft::new(cfg).unwrap();
        let mut d = Detector::new(det).unwrap();
        let mut tiles = Vec::new();
        s.push(x, |i, f| d.process(i, f.lin, |t| tiles.push(t)));
        (s.frames_emitted(), tiles)
    }

    #[test]
    fn detects_tone_in_every_frame_at_right_place() {
        let cfg = StftConfig {
            nfft: 1024,
            hop: 512,
            fs: 1e6,
        };
        let f = 200_000.0;
        let x = Synth::new(5).generate(
            1024 * 50,
            cfg.fs,
            &[ToneSpec {
                freq_hz: f,
                power_db: -20.0,
            }],
            -30.0,
        );
        let (frames, tiles) = run(
            &x,
            cfg,
            DetectorConfig {
                group_bins: 16,
                threshold_db: 10.0,
            },
        );
        let freqs = cfg.bin_frequencies();
        for fr in 0..frames {
            let hit = tiles
                .iter()
                .filter(|t| t.frame == fr)
                .any(|t| freqs[t.bin_start] <= f && f <= freqs[t.bin_end - 1]);
            assert!(hit, "frame {fr} missed the tone");
        }
    }

    #[test]
    fn pure_noise_has_no_detections_at_10db() {
        // 16-bin 평균은 분산이 작아서 10 dB 초과가 사실상 나오지 않아야 한다(음성 사례).
        let cfg = StftConfig {
            nfft: 1024,
            hop: 512,
            fs: 1e6,
        };
        let x = Synth::new(9).generate(1024 * 200, cfg.fs, &[], -30.0);
        let (_, tiles) = run(
            &x,
            cfg,
            DetectorConfig {
                group_bins: 16,
                threshold_db: 10.0,
            },
        );
        assert!(tiles.is_empty(), "{} false detections", tiles.len());
    }
}
