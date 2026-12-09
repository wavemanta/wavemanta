//! 사전등록 draft 0.3(`docs/v0.3/preregistration.md`)의 H1 판정 프로토콜 구현.
//!
//! 기존 `delta` 하네스(0.2 탐색용: 시간대 기준선 두 개 · 고정 FAR 부분 AUC)와 별도다.
//! 흐름: `grid`(타일·유효성) → `window`(§3 분할) → `baselines`(§5 점수) → `schedule`(§6 주입) →
//! `scoring`(§7.1 M) → `bootstrap`(§8.1) → `protocol`(§6.3·§5.5 튜닝, §8.2 판정, 보고서).
//! 이 모듈이 정의하는 값은 0.3-draft 문서의 번호를 따른다(주석의 § 번호 참조).

pub mod baselines;
pub mod bootstrap;
pub mod freeze;
pub mod grid;
pub mod protocol;
pub mod quant;
pub mod schedule;
pub mod scoring;
pub mod secondary;
pub mod window;
