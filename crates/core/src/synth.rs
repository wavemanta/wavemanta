//! 결정적 합성 신호: 톤 + 복소 백색 가우시안 잡음.
//!
//! CI 에서 다운로드 데이터 없이 정합성을 검사하고(CONTRACT.md), 탐지의 음성 사례를 만드는 데 쓴다.
//! 전력은 선형 전력(평균 |x|²)의 dB 값이다(0 dB = 전력 1).

use num_complex::Complex32;
use serde::Serialize;

#[derive(Debug, Clone, Copy, Serialize)]
pub struct ToneSpec {
    pub freq_hz: f64,
    pub power_db: f64,
}

/// xorshift64* 기반 결정적 난수. 외부 의존성을 늘리지 않으려고 직접 둔다.
pub struct Synth {
    state: u64,
}

impl Synth {
    pub fn new(seed: u64) -> Self {
        Self {
            state: seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1,
        }
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// (0, 1] 균등분포.
    fn uniform(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64 + 1.0) / (1u64 << 53) as f64
    }

    /// 표준정규 쌍(Box–Muller).
    fn gauss_pair(&mut self) -> (f64, f64) {
        let r = (-2.0 * self.uniform().ln()).sqrt();
        let t = 2.0 * std::f64::consts::PI * self.uniform();
        (r * t.cos(), r * t.sin())
    }

    /// `n` 샘플 생성. 잡음 전력 `noise_db` 는 복소 잡음 전체(I+Q) 전력 기준이다.
    pub fn generate(
        &mut self,
        n: usize,
        fs: f64,
        tones: &[ToneSpec],
        noise_db: f64,
    ) -> Vec<Complex32> {
        let sigma = (10f64.powf(noise_db / 10.0) / 2.0).sqrt();
        let amps: Vec<(f64, f64)> = tones
            .iter()
            .map(|t| {
                (
                    10f64.powf(t.power_db / 20.0),
                    2.0 * std::f64::consts::PI * t.freq_hz / fs,
                )
            })
            .collect();
        (0..n)
            .map(|k| {
                let (gi, gq) = self.gauss_pair();
                let (mut re, mut im) = (gi * sigma, gq * sigma);
                for &(a, w) in &amps {
                    let ph = w * k as f64;
                    re += a * ph.cos();
                    im += a * ph.sin();
                }
                Complex32::new(re as f32, im as f32)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_and_correct_power() {
        let a = Synth::new(42).generate(200_000, 1e6, &[], -10.0);
        let b = Synth::new(42).generate(200_000, 1e6, &[], -10.0);
        assert_eq!(a, b);
        let p: f64 = a.iter().map(|x| x.norm_sqr() as f64).sum::<f64>() / a.len() as f64;
        assert!((10.0 * p.log10() + 10.0).abs() < 0.05);
    }
}
