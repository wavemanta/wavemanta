# Roadmap (provisional)

One-week cycles (ADR-0004). Order changes with evidence. Nothing here is
complete until a cycle report says so with measurements.

| Version | Goal | Exit evidence |
|---|---|---|
| V0.1 | Recorded-RF benchmark on RFUAV, end to end (ADR-0002) | CLI runs on a manifest clip; spectra match the SciPy reference within tolerance; synthetic-fixture tests in CI; benchmark report per contract |
| V0.2 | Fair native comparison | Same STFT workload measured in GNU Radio and in RFUAV's pipeline; detection metrics on RFUAV with SNR sweep and recording-level splits |
| V0.3 | **RF Delta feasibility gate** | On long-term public environment data (NIST `mds2-2553`, 2.4 GHz, suburban residential), a temporal baseline is compared with a static baseline. Pass or kill per `ASSUMPTIONS.md` H1, under the pre-registration in `docs/v0.3/preregistration.md` |
| V0.4 | **Decision: primary sensing approach** | New ADR based on V0.2–V0.3 results, ground-truth availability (D4) and competitive position vs. VectorWarp (H5) |
| later | Multi-stream scaling, GPU backends, urban environment model, stability, API/UI, V1.0 | Each gated by its own measured need |

Status 2026-12-10: V0.1–V0.3 are closed (`docs/cycles/`). V0.3 ended
INCONCLUSIVE; H1 is dropped as unresolved and is not a basis for V0.4.

V0.4 (ADR-0007, accepted 2026-12-10): collect the comparison and data
evidence in `docs/v0.4/landscape.md`, then decide in a new ADR. First check
done 2026-12-11: on the V0.1 workload, FutureSDR and a tuned GNU Radio
flowgraph are faster than WaveManta (`docs/benchmarks/results/2026-12-11-v0.4-futuresdr-and-tuned-gnuradio-stft.md`).

Drone-related data is used from V0.1, not deferred to the end.
