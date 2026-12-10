//! RF Delta 평가 하네스(V0.3, ASSUMPTIONS.md H1).
//!
//! 고정 사이트 장기 PSD 시계열에서 시간 인지 기준선(T1·T2)과 고정 기준선(B0)을
//! 같은 점수·타일·지표로 비교한다. 정답은 평가 구간에 선형 전력 합으로 주입한 합성 송신원이다.
//! 형식·정의·지표·재현 명령은 `docs/v0.3/harness.md` 에 있다.
//!
//! 흐름: `series`(입력) → `eval`(분할 → `baseline` 적합 → `inject` → `tiles` 점수 → `metrics` 지표·부트스트랩).
//! `synth` 는 데이터 없이 하네스를 검증하기 위한 합성 장기 시계열 생성기다.

pub mod adapt_nist;
pub mod baseline;
pub mod eval;
pub mod gate;
pub mod inject;
pub mod metrics;
pub mod rng;
pub mod series;
pub mod sha256;
pub mod stats;
pub mod synth;
pub mod tiles;
pub mod tz;
