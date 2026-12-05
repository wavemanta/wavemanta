//! WaveManta core: 녹음된 RF(IQ) 수집, STFT/PSD, 에너지 기반 신호 존재 탐지.
//!
//! V0.1 범위(ADR-0002): CPU 전용, 단일 채널, float32 인터리브 IQ.
//! V0.3: `delta` 는 장기 PSD 시계열에서 RF Delta 가설(H1)을 시험하는 평가 하네스다.

pub mod delta;
pub mod detect;
pub mod iq;
pub mod meta;
pub mod stft;
pub mod synth;

pub use num_complex::Complex32;
