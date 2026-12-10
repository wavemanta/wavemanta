# ADR-0007: Primary sensing approach — collect the evidence before choosing

- Status: Accepted
- Date: 2026-12-10
- Decided by: the project owner, 2026-12-10: option D. The text was written by
  the coding agent and applies the changes asked for in the external V0.3–V0.4
  review.
- Relates to ADR-0001 (the approach stays open until after the RF Delta gate)
  and ADR-0006 (gate protocol).

## Context

1. The RF Delta gate was run once
   (`docs/benchmarks/results/2026-12-10-v0.3-h1-gate-nist-site00.md`). Outcome
   INCONCLUSIVE: `Δ̂` = −0.005, 95 % interval [−0.061, +0.071], `δ_min` = 0.05.
   No data remain for the one allowed replication, so H1 is **dropped
   (unresolved)**: not verified, not refuted, and not a basis for choosing an
   approach.
2. The gate asked a narrow question: on a suburban Wi-Fi power series with
   synthetic injections, does a temporal baseline beat a static one? It says
   nothing about RF Delta in general, urban sites or passive sensing.
3. V0.1–V0.2 results stand within their stated scope: verified numerics and a
   measured throughput and memory advantage over an untuned GNU Radio flowgraph
   and an RFUAV STFT replica.
4. The differentiation criterion set by the project owner stays: the approach is
   chosen by what sets it apart from existing open source, not by ease.

## Options

| Option | Assessment on 2026-12-10 |
|---|---|
| A. Emission detection | Supporting research area. Cannot see non-transmitting aircraft. Only speed shown so far; accuracy unmeasured |
| B. Passive radar | Long-term candidate. Matches the vision; no public data found; hardware needed |
| C. RF Delta as the primary method | Not enough basis: no demonstrated advantage; hypothesis unresolved |
| D. Collect the evidence, then choose | **Chosen** |

## Decision

Choose no primary sensing approach now. V0.4 collects the material for that
choice, in `docs/v0.4/landscape.md`:

1. a factual feature, license and maintenance comparison of existing projects,
   each compared only for what it does;
2. WaveManta's assets and the claims that are not verified;
3. differentiation candidates that can actually be checked;
4. cost, data constraints and value of each;
5. reasons for holding or excluding the others;
6. a roadmap proposal.

Differentiation is not limited to performance. Resource use, ease of use and
installation, data-format compatibility, reproducibility, modularity,
licensing and stability all count, but only with evidence.

## Rules for V0.4 and after

- Check data suitability in a small step before building any large harness.
- Keep research hypotheses and product value separate.
- Do not turn unverified items into new requirements.
- Use public or properly authorized material only (`docs/responsible-use.md`).
- No hardware purchase and no large development without a separate decision.
- The product purpose does not change during a survey.

## Consequences

- The primary approach is decided later, in a new ADR, from the evidence above.
- No single benchmark result decides whether the project continues.
- A comparator is chosen per approach. VectorWarp is the comparator for passive
  radar, not for every approach.
- H1 stays dropped (unresolved). Approach C can return only with a new
  hypothesis test: new data, new pre-registration, new ADR.
- No claim of ground-truth-based detection, position or velocity without
  suitable ground truth (ASSUMPTIONS D4).
