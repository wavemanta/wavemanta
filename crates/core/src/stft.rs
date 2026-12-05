//! 스트리밍 STFT → PSD(dB) 프레임.
//!
//! 규약은 SciPy 참조와 정확히 같게 맞춘다(docs/benchmarks/CONTRACT.md):
//! `scipy.signal.spectrogram(x, fs, window="hann", nperseg=nfft, noverlap=nfft-hop,
//!  detrend=False, return_onesided=False, scaling="density", mode="psd")` 후 주파수축 fftshift.
//! - 창: periodic Hann (scipy.signal.get_window("hann") 기본값)
//! - 스케일: density, 1 / (fs · Σw²), 양측이라 2배 보정 없음
//! - 프레임: 0 부터 hop 간격, 패딩 없음 → 프레임 수 = (N - nfft) / hop + 1
//! - 출력: 10·log10(max(psd, PSD_FLOOR)), DC 가 가운데 오도록 fftshift
//!   (log10 은 벡터화 가능한 근사 `db10`, 최대 절대 오차 약 2e-5 dB)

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

/// 프레임 하나의 출력. 두 슬라이스 모두 fftshift 된 순서다.
#[derive(Clone, Copy)]
pub struct Frame<'a> {
    /// 10·log10(max(psd, PSD_FLOOR)).
    pub db: &'a [f32],
    /// 선형 PSD(V²/Hz), PSD_FLOOR 로 하한 처리. 탐지기는 이 값을 써서 dB→선형 역변환을 피한다.
    pub lin: &'a [f32],
}

/// 10·log10(x), x 는 정규(normal) 양수 f32 여야 한다(PSD_FLOOR 하한이 보장한다).
///
/// libm log10f 는 원소마다 함수 호출이라 벡터화되지 않는다(프로파일상 전체의 24 %).
/// 지수·가수로 나누고 가수를 [√½, √2) 로 옮긴 뒤 ln(m) = 2·atanh(s), s = (m-1)/(m+1) 급수로 계산한다.
/// |s| ≤ 0.1716 이라 s⁹ 항까지면 f32 정밀도에 충분하다. 분기 없는 산술이라 컴파일러가 NEON 으로 벡터화한다.
/// 출력이 f32 라 |dB| 가 클수록 표현 간격(ulp)이 커진다(300 dB 에서 3e-5 dB).
/// 오차 한계: 출력 ulp 의 1.5 배 + 1e-6 dB 이하(테스트 `db10_error_within_ulps`).
/// 실측 최대 절대 오차 1.9e-5 dB(1e-30..1e30 구간), libm f32 는 1.55e-5 dB.
#[inline(always)]
pub fn db10(x: f32) -> f32 {
    const LN2: f32 = std::f32::consts::LN_2;
    // 10/ln(10)
    const DB_PER_NEPER: f32 = 4.342_944_8;
    let bits = x.to_bits();
    // 가수에 √2 의 가수 비트를 더해 반올림 경계를 [√½, √2) 로 옮긴다.
    let adj = bits.wrapping_add(0x3f80_0000 - 0x3f35_04f3);
    let e = ((adj >> 23) as i32 - 127) as f32;
    let m = f32::from_bits((adj & 0x007f_ffff) + 0x3f35_04f3);
    let s = (m - 1.0) / (m + 1.0);
    let s2 = s * s;
    let poly = 1.0 + s2 * (1.0 / 3.0 + s2 * (1.0 / 5.0 + s2 * (1.0 / 7.0 + s2 * (1.0 / 9.0))));
    // dB = e·(10·log10 2) + (10/ln10)·2s·poly, 마지막 합산을 FMA 한 번으로 반올림한다.
    e.mul_add(LN2 * DB_PER_NEPER, DB_PER_NEPER * 2.0 * s * poly)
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
    frame_lin: Vec<f32>,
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
            frame_lin: vec![0.0; cfg.nfft],
            frames: 0,
        })
    }

    pub fn config(&self) -> StftConfig {
        self.cfg
    }

    pub fn frames_emitted(&self) -> u64 {
        self.frames
    }

    /// 샘플을 밀어 넣고, 완성되는 프레임마다 `emit(frame_index, frame)` 를 부른다.
    /// 청크 경계와 무관하게 같은 입력이면 같은 프레임이 나온다.
    pub fn push(&mut self, samples: &[Complex32], mut emit: impl FnMut(u64, Frame<'_>)) {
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
            // fftshift: 출력 j 는 FFT bin (j + nfft/2) mod nfft (짝수·홀수 nfft 모두 SciPy 와 같다).
            // 나머지 연산 없이 [k0..] 와 [..k0] 두 구간을 이어 붙인다(원소별 나눗셈은 벡터화를 막는다).
            let k0 = nfft - nfft / 2;
            let (lo, hi) = self.work.split_at(k0);
            for (lin, x) in self.frame_lin.iter_mut().zip(hi.iter().chain(lo)) {
                *lin = (x.norm_sqr() * self.scale).max(PSD_FLOOR);
            }
            for (db, &lin) in self.frame_db.iter_mut().zip(&self.frame_lin) {
                *db = db10(lin);
            }
            emit(
                self.frames,
                Frame {
                    db: &self.frame_db,
                    lin: &self.frame_lin,
                },
            );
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
            s.push(c, |_, f| out.push(f.db.to_vec()));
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
            for &d in f.db {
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
    fn db10_error_within_ulps() {
        // PSD_FLOOR(1e-30) 부터 1e30 까지 로그 간격 + 2의 거듭제곱·√2 경계 주변을 촘촘히 본다.
        let mut worst = 0f64;
        let mut check = |x: f32| {
            let want = 10.0 * (x as f64).log10();
            let ulp = {
                let w = (want as f32).abs();
                (f32::from_bits(w.to_bits() + 1) - w) as f64
            };
            // 0 dB 근처는 ulp 가 극히 작아 비율이 과장되므로 1e-6 dB 의 절대 여유를 둔다.
            let err = (db10(x) as f64 - want).abs() / (1.5 * ulp + 1e-6);
            worst = worst.max(err);
        };
        for k in 0..=2_000_000 {
            check(10f32.powf(-30.0 + 60.0 * k as f32 / 2_000_000.0));
        }
        for e in -99..=99 {
            let b = 2f32.powi(e);
            for x in [b, b * std::f32::consts::SQRT_2] {
                for d in -4i32..=4 {
                    check(f32::from_bits((x.to_bits() as i32 + d) as u32));
                }
            }
        }
        assert!(
            worst <= 1.0,
            "error exceeds 1.5 ulp + 1e-6 dB by factor {worst:.3}"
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
