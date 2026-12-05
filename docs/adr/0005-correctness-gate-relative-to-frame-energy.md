# ADR-0005: Correctness gate relative to frame energy

- Status: Accepted
- Date: 2026-12-05
- Decided by: project owner chose option (a) from the options listed in
  `docs/benchmarks/results/2026-12-05-profiling-and-dautel-evo-nano.md`;
  the 40 dB range below was set by the agent from the measured error model.

## Context

The first correctness gate compared bins within 20 dB of the **frame median**.
On DAUTEL EVO NANO the gated maximum error reached 0.00581 dB against a
0.01 dB tolerance (1.7× margin), and across 17 RFUAV files it correlated with
the strongest signal's excess over the floor (r = 0.84). float32 FFT rounding
error scales with total frame energy, which a median-relative gate does not
track, so a correct implementation could fail on a stronger clip.

Measured error by bin power relative to the **frame mean power** (linear mean
of the reference PSD, proportional to frame energy by Parseval), maximum over
DAUTEL pack1_8-9s and pack1_9-10s, YUNZHUO pack2_0-1s and the 100 MS/s
synthetic fixture:

| Bin power vs. frame mean | Max abs error |
|---|---|
| ≥ −20 dB | ≤ 0.0005 dB |
| −40 to −35 dB | ≤ 0.0016 dB |
| −50 to −40 dB | ≤ 0.0036 dB |
| −60 to −50 dB | ≤ 0.0084 dB |

The curve is the same for synthetic and both real clips, i.e. independent of
signal content.

## Decision

- Gated bins: reference PSD within **40 dB below the frame mean power**.
- Tolerances unchanged: gated max abs error ≤ 0.01 dB; p99 abs error over all
  compared bins ≤ 0.001 dB.
- Bins outside the gated range are still compared and reported (all-bins max,
  mean, p99).
- Applies to synthetic fixtures (CI) and RFUAV data alike.

## Consequences

- Re-run on 2 synthetic fixtures and all 17 RFUAV files: all pass; gated max
  0.00030–0.00165 dB (≥ 6× margin); gated share of bins 99.0–99.97 %.
- The margin no longer depends on how strong the emitter is.
- If a float64 or other higher-precision path is added later, the range can be
  widened under a new ADR; the tolerance values stay comparable.
- The lower gated errors after this change come from redefining **which bins
  are gated**, not from a change in the computation. The gate was derived and
  re-applied on the **same** data, so this is not an independent validation;
  it must be re-checked on data not used here (first new dataset in V0.3 or
  later).
