# ADR-0001: Separate product vision, research hypothesis, and first slice

- Status: Accepted
- Date: 2026-12-04

## Context

"RF drone sensing" covers three technically distinct approaches:

| | A. Emission detection | B. Passive radar | C. RF Delta |
|---|---|---|---|
| Principle | Detect the drone's / controller's own transmissions | Correlate reflections of illuminators of opportunity (reference vs. surveillance channel, CAF) | Compare observed RF environment against a time-aware baseline |
| Works on non-emitting aircraft | No | Conditionally | Unverified |
| Public data | Yes (RFUAV, labelled, Apache-2.0) | No synchronized multi-channel public recordings confirmed | Environment data exists (e.g. NIST SEA-DATA); no drone ground truth |
| Existing open source | RFUAV (detection + classification, parallel processing) | blah2, VectorWarp (GPU, 2–8 ch, replay, tracking, 3D map) | Partially: VectorWarp ships a *learned stationary-clutter map* |
| Urban research value | Medium | High | High |
| Initial difficulty | Low | High | High |

Picking A as the primary approach because it is easy to start would discard the
differentiation the project was created for. Picking B as-is would rebuild an
existing, actively developed engine (VectorWarp) with no clear advantage.

## Decision

1. **Product vision:** a high-performance research engine for urban airspace
   sensing (see `VISION.md`). The vision is not tied to approach A.
2. **Research hypothesis:** RF Delta — a *temporal* baseline (time of day,
   persistent vs. transient change, explicit uncertainty) yields information a
   static baseline does not. It is a hypothesis, not a validated capability.
3. **First vertical slice:** a recorded-RF benchmark on RFUAV data (ADR-0002).
   RFUAV is the first validation dataset, **not** the project's chosen sensing
   approach.
4. The primary sensing approach is **not decided**. It is revisited after the
   RF Delta feasibility gate in `ROADMAP.md`.

## Consequences

- V0.1 proves the data path, correctness, and benchmark harness. It does not
  prove drone detection in urban environments, nor RF Delta.
- RF Delta must be differentiated from VectorWarp's stationary-clutter map: the
  claim is about *time-varying* baselines. If a temporal baseline does not beat a
  static one on the same data, the hypothesis is dropped (kill criterion in
  `ASSUMPTIONS.md`).
- If no measurable advantage over existing native engines is found after the
  feasibility gate, the purpose of building a new engine is re-examined rather
  than continued by default.
