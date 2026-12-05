//! 스트리밍 STFT → PSD(dB) 프레임.
//!
//! 규약은 SciPy 참조와 정확히 같게 맞춘다(docs/benchmarks/CONTRACT.md):
//! `scipy.signal.spectrogram(x, fs, window="hann", nperseg=nfft, noverlap=nfft-hop,
//!  detrend=False, return_onesided=False, scaling="density", mode="psd")` 후 주파수축 fftshift.
//! - 창: periodic Hann (scipy.signal.get_window("hann") 기본값)
//! - 스케일: density, 1 / (fs · Σw²), 양측이라 2배 보정 없음
//! - 프레임: 0 부터 hop 간격, 패딩 없음 → 프레임 수 = (N - nfft) / hop + 1
//! - 출력: 10·log10(max(psd, PSD_FLOOR)), DC 가 가운데 오도록 fftshift

use num_complex::Complex32;
use rustfft::{Fft, FftPlanner};
use std::sync::Arc;

/// log10(0) 을 피하기 위한 하한. 참조 스크립트도 같은 값을 쓴다.
pub const PSD_FLOOR: f32 = 1e-30;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StftConfig {
    pub nfft: usize,
    pub hop: usize,
    pub fs: f64,
}

impl StftConfig {
    pub fn validate(&self) -> Result<(), String> {
        if self.nfft < 2 {
            return Err(format!("nfft must be >= 2, got {}", self.nfft));
        }
        if self.hop == 0 || self.hop > self.nfft {
            return Err(format!(
                "hop must be in 1..={}, got {}",
                self.nfft, self.hop
            ));
        }
        if !(self.fs.is_finite() && self.fs > 0.0) {
            return Err(format!(
                "sample rate must be a positive finite number, got {}",
                self.fs
            ));
        }
        Ok(())
    }

    /// 길이 n 인 신호에서 나오는 프레임 수(SciPy 와 같은 규칙).
    pub fn frames_for(&self, n: u64) -> u64 {
        if n < self.nfft as u64 {
            0
        } else {
            (n - self.nfft as u64) / self.hop as u64 + 1
        }
    }

    /// fftshift 된 출력의 bin 별 주파수(Hz, 기저대역 기준).
    pub fn bin_frequencies(&self) -> Vec<f64> {
        let n = self.nfft as i64;
        (0..n)
            .map(|k| (k - n / 2) as f64 * self.fs / n as f64)
            .collect()
    }
}

/// periodic Hann: w[k] = 0.5 - 0.5·cos(2πk/N).
pub fn hann_periodic(n: usize) -> Vec<f32> {
    (0..n)
        .map(|k| (0.5 - 0.5 * (2.0 * std::f64::consts::PI * k as f64 / n as f64).cos()) as f32)
        .collect()
}

pub struct PsdStft {
    cfg: StftConfig,
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    scale: f32,
    pending: Vec<Complex32>,
    work: Vec<Complex32>,
    scratch: Vec<Complex32>,
    frame_db: Vec<f32>,
    frames: u64,
}

impl PsdStft {
    pub fn new(cfg: StftConfig) -> Result<Self, String> {
        cfg.validate()?;
        let fft = FftPlanner::<f32>::new().plan_fft_forward(cfg.nfft);
        let window = hann_periodic(cfg.nfft);
        let win_pow: f64 = window.iter().map(|&w| (w as f64) * (w as f64)).sum();
        let scale = (1.0 / (cfg.fs * win_pow)) as f32;
        let scratch = vec![Complex32::default(); fft.get_inplace_scratch_len()];
        Ok(Self {
            cfg,
            fft,
            window,
            scale,
            pending: Vec::with_capacity(cfg.nfft * 2),
            work: vec![Complex32::default(); cfg.nfft],
            scratch,
            frame_db: vec![0.0; cfg.nfft],
            frames: 0,
        })
    }

    pub fn config(&self) -> StftConfig {
        self.cfg
    }

    pub fn frames_emitted(&self) -> u64 {
        self.frames
    }

    /// 샘플을 밀어 넣고, 완성되는 프레임마다 `emit(frame_index, psd_db)` 를 부른다.
    /// 청크 경계와 무관하게 같은 입력이면 같은 프레임이 나온다.
    pub fn push(&mut self, samples: &[Complex32], mut emit: impl FnMut(u64, &[f32])) {
        let (nfft, hop) = (self.cfg.nfft, self.cfg.hop);
        self.pending.extend_from_slice(samples);
        let mut start = 0;
        while self.pending.len() - start >= nfft {
            let seg = &self.pending[start..start + nfft];
            for ((w, &x), &h) in self.work.iter_mut().zip(seg).zip(&self.window) {
                *w = x * h;
            }
            self.fft
                .process_with_scratch(&mut self.work, &mut self.scratch);
            // fftshift: 출력 j 는 FFT bin (j + nfft/2) mod nfft (짝수·홀수 nfft 모두 SciPy 와 같다)
            let half = nfft / 2;
            for (j, out) in self.frame_db.iter_mut().enumerate() {
                let p = self.work[(j + nfft - half) % nfft].norm_sqr() * self.scale;
                *out = 10.0 * p.max(PSD_FLOOR).log10();
            }
            emit(self.frames, &self.frame_db);
            self.frames += 1;
            start += hop;
        }
        self.pending.drain(..start);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synth::{Synth, ToneSpec};

    fn collect(cfg: StftConfig, x: &[Complex32], chunk: usize) -> Vec<Vec<f32>> {
        let mut s = PsdStft::new(cfg).unwrap();
        let mut out = Vec::new();
        for c in x.chunks(chunk) {
            s.push(c, |_, f| out.push(f.to_vec()));
        }
        out
    }

    #[test]
    fn frame_count_matches_scipy_rule() {
        let cfg = StftConfig {
            nfft: 64,
            hop: 16,
            fs: 1.0,
        };
        let x = vec![Complex32::new(1.0, 0.0); 1000];
        let frames = collect(cfg, &x, 1000);
        assert_eq!(frames.len() as u64, cfg.frames_for(1000));
        assert_eq!(cfg.frames_for(1000), (1000 - 64) / 16 + 1);
        assert_eq!(cfg.frames_for(63), 0);
    }

    #[test]
    fn chunking_does_not_change_output() {
        let cfg = StftConfig {
            nfft: 256,
            hop: 96,
            fs: 1e6,
        };
        let x = Synth::new(7).generate(
            20_000,
            cfg.fs,
            &[ToneSpec {
                freq_hz: 123_000.0,
                power_db: -10.0,
            }],
            -40.0,
        );
        let a = collect(cfg, &x, 20_000);
        for chunk in [1, 17, 255, 256, 4097] {
            assert_eq!(collect(cfg, &x, chunk), a, "chunk={chunk}");
        }
    }

    #[test]
    fn tone_lands_in_expected_bin() {
        let cfg = StftConfig {
            nfft: 1024,
            hop: 512,
            fs: 1e6,
        };
        // bin 중심 주파수에 정확히 맞춘 톤(-250 kHz)
        let f = -256.0 * cfg.fs / 1024.0;
        let x = Synth::new(1).generate(
            1024 * 8,
            cfg.fs,
            &[ToneSpec {
                freq_hz: f,
                power_db: 0.0,
            }],
            -80.0,
        );
        let frames = collect(cfg, &x, 4096);
        let freqs = cfg.bin_frequencies();
        for fr in &frames {
            let (k, _) = fr
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .unwrap();
            assert!((freqs[k] - f).abs() < 1e-6, "peak at {} Hz", freqs[k]);
        }
    }

    #[test]
    fn white_noise_density_level() {
        // 복소 백색잡음 전력 P(선형) → 양측 PSD 기댓값 P/fs
        let cfg = StftConfig {
            nfft: 512,
            hop: 256,
            fs: 2e6,
        };
        let noise_db = -20.0;
        let x = Synth::new(3).generate(512 * 400, cfg.fs, &[], noise_db);
        let mut s = PsdStft::new(cfg).unwrap();
        let (mut sum, mut n) = (0f64, 0u64);
        s.push(&x, |_, f| {
            for &d in f {
                sum += 10f64.powf(d as f64 / 10.0);
                n += 1;
            }
        });
        let mean_db = 10.0 * (sum / n as f64).log10();
        let expected_db = noise_db - 10.0 * cfg.fs.log10();
        assert!(
            (mean_db - expected_db).abs() < 0.1,
            "mean {mean_db:.3} dB vs expected {expected_db:.3} dB"
        );
    }

    #[test]
    fn rejects_bad_config() {
        assert!(
            PsdStft::new(StftConfig {
                nfft: 1,
                hop: 1,
                fs: 1.0
            })
            .is_err()
        );
        assert!(
            PsdStft::new(StftConfig {
                nfft: 8,
                hop: 9,
                fs: 1.0
            })
            .is_err()
        );
        assert!(
            PsdStft::new(StftConfig {
                nfft: 8,
                hop: 4,
                fs: 0.0
            })
            .is_err()
        );
    }
}
