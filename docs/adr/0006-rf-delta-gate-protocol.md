# ADR-0006: Pre-registered protocol for the RF Delta gate (V0.3, H1)

- Status: Accepted
- Date: 2026-12-05 (updated 2026-12-10: protocol draft 0.4 with all data-dependent fields filled)
- Decided by: the project owner, 2026-12-10. Accepted as written; the open
  change proposals (P1, P3, P4, P6–P8) are not applied.
- Drafted by: an agent (Claude Code session on branch
  `claude/v03-preregistration-8459ac`), on a task delegated by the
  coordinating V0.3 session. The protocol skeleton came from that task brief,
  which also relayed the external review's three independence concerns. The
  values and definitions under "Decision" were filled in by the agent and
  are proposals (see "Decision ownership"). Draft 0.2 includes changes from
  an independent review of draft 0.1 by a separate agent.

## Context

- `ASSUMPTIONS.md` H1: a temporal RF baseline separates meaningful change from
  routine variation better than a static baseline, including a
  VectorWarp-style stationary-clutter map. Kill criterion: no improvement
  under a pre-registered metric. `ROADMAP.md` V0.3 makes this a pass-or-kill
  gate, and its result feeds the V0.4 decision on the primary sensing
  approach.
- ADR-0001 requires RF Delta to be distinguished from VectorWarp's learned
  stationary-clutter map.
- The external review of V0.1–V0.2 pointed out that (1) STFT overlap and a
  shared floor make tiles dependent, so "0 events → 3/N" bounds are invalid;
  (2) pseudo-labels taken from the same metric are not an independent check;
  (3) fitting and judging a baseline on the same data is not independent
  validation.
- Reading VectorWarp's source (commit `417bd4f`, MIT) showed that its learned
  stationary-clutter map is a leaky detection-persistence counter on the
  delay–Doppler grid that blocks track births and retires stationary tracks.
  It does not subtract a background, it is online rather than static, and it
  has no time-of-day structure.
- At drafting time no dataset had been selected, so data-dependent values stay
  open while everything else is fixed in advance. On 2026-12-09 the project
  owner chose NIST `mds2-2553` (2.4 GHz, site 00), whose three separate
  channels need the rules of protocol Section 4.1.

## Decision

Adopt `docs/v0.3/preregistration.md` (version 0.4, frozen 2026-12-10) as the protocol for H1,
frozen before any evaluation-window value is loaded. If this ADR and the
protocol differ, the protocol text applies. Main elements:

1. **Split.** Chronological, at least 50 days: training 35–56 days, a 1-day
   gap, evaluation 14–28 days with at least 10 valid days, allocated by a
   fixed rule from the available span. Tuning and selection only on 1–3
   rolling inner folds inside the training window (7-day validation blocks,
   at least 27 fit days each).
2. **Baselines** on a tile grid (16 native bins × ≥ 1 s by default), one-sided
   robust z score shared by all, with the scale estimator (`mad`, `q90`,
   `q95`, and a static floor for time-local baselines) selected on training
   data: B0-static (training median per tile); B0-clutter (B0-static plus a
   VectorWarp-style persistence mask with VectorWarp's leak form, saturation,
   update rule and ordering; persistence, learning threshold and leak divisor
   tuned on training data); T1-diurnal (median per tile, local hour and
   weekday/weekend); T2-recent (exponentially weighted median with optional
   exclusion of detected samples and an anti-lock rule); T3-hybrid (T1 profile
   plus a recent offset).
3. **Ground truth.** Synthetic constant-envelope emitters added in linear
   power to the real evaluation data: one per local hour per day, 5 seeds,
   duration log-uniform 1–30 min (longer when frames are coarse), bandwidth
   1–8 tiles, SNR grid −10 to 20 dB in 5 dB steps relative to the
   training-window median power of the event's tiles (the grid may only be
   shifted in 5 dB steps, before tuning, by a pre-registered check).
   Schedules frozen with sha256 before the evaluation and normative. Every
   alarm on non-injected data is a false alarm.
4. **Primary metric.** Recall averaged over the SNR grid at a fixed tile
   false-alarm rate `α = 1e-3` (one value throughout), with recall per event
   as the fraction of its core tiles detected.
5. **Effect and interval.** `Δ = M_T* − M_S*`. The temporal candidate `T*`
   (T1, T2 or T3) and the static comparator `S*` (B0-static or B0-clutter) are
   both selected on the training window's inner folds by the same rule, so no
   selection happens on the evaluation window. 95 % percentile interval from
   a paired, day-type-stratified day-block bootstrap with 10,000 replicates,
   thresholds recomputed per replicate.
6. **Outcomes.** PASS if the lower bound is above 0 and `Δ̂ ≥ 0.05`
   (about 1.75 dB of sensitivity); KILL if the upper bound is below 0.05;
   otherwise (or if both hold) INCONCLUSIVE; NOT EVALUABLE if the data fail
   the eligibility or length rules after the freeze. Mapped to
   `ASSUMPTIONS.md` status: PASS → verified (within scope), KILL → refuted.
   INCONCLUSIVE keeps H1 open and out of V0.4 until one replication on the
   next fold, re-running the full procedure; a replication that is not PASS
   or KILL marks H1 dropped (unresolved). The false-PASS probability under no
   improvement is at most 2.5 % per fold, 5 % over both.
7. **Change control.** Amendment log with date and reason; after evaluation
   values are loaded, changes are deviations and the frozen-protocol result is
   reported first and decides.

Known limitations, stated in the protocol (Section 9): the false-alarm
threshold is fitted on evaluation negatives, which hides calibration drift
and is biased against the temporal side, so the training-calibrated result
(S3) is required in every report. The injection reference equals the
B0-static location. Fixed-power injections rise more in quiet hours, which
helps baselines with a tight time-local scale. Site 00 has no data after
the evaluation window, so the replication after INCONCLUSIVE is not possible
there: an INCONCLUSIVE outcome ends as "dropped (unresolved)".

## Decision ownership

| Item | Source | Status |
|---|---|---|
| Skeleton: input, split with ≥ 1-day gap, four baseline types, robust z, injected ground truth, primary plus secondary metric types, best-temporal vs best-static verdict with dependence-aware 95 % interval, tuning inside the training window | Task brief from the coordinating session | Given |
| B0-clutter definition from VectorWarp source | Agent | Proposal |
| Selection of both `T*` and `S*` on training data | Agent, after independent review | Proposal |
| Primary metric (recall at fixed `α` averaged over SNR) over partial AUC; `α = 1e-3` | Agent | Proposal |
| `δ_min = 0.05`, outcome rules, status mapping, replication rules | Agent | Proposal |
| Tile size, SNR grid and shift rule, injection distribution, seeds | Agent | Proposal |
| Bootstrap design, replicate count, sensitivity analyses | Agent | Proposal |
| Window lengths and allocation, inner folds | Agent | Proposal |
| Hyperparameter grids and selection rules | Agent | Proposal |
| Band and site selection rule | Agent | Proposal |
| Tuned scale estimator and T3-hybrid (draft 0.3), after synthetic harness results | Agent (coordinating session) | Proposal |
| Change proposals (protocol Section 11.2) | Agent | P2 applied in draft 0.3, P5 in draft 0.4; P1, P3, P4, P6–P8 open, not applied. Accepting this ADR freezes the protocol without them |
| Harness-enforced order: tuning stage, freeze record, evaluation stage, input fingerprint, holiday-list check (protocol Section 0, item 7) | Agent (coordinating session), after three independent code reviews | Proposal |
| Tile-level injection for channelized data (Section 4.1); NOT EVALUABLE when an inner fold has no defined score (Section 3); details of S4, S6, S8, S9 (Section 7.2, harness document 9.10) | Agent (coordinating session and delegated agents) | Proposal |
| Data-dependent values: windows, `Δt_tile` = 20 s, holidays, `q`, SNR grid −5…25 dB after one pre-registered shift, `T*` = T2-recent, `S*` = B0-clutter (tie with B0-static) | Computed by the protocol's rules from timestamps and from training-window values, 2026-12-09 and 2026-12-10 | Filled |
| Dataset: `mds2-2553` raw time series, site 00, 2.4 GHz | Agent recommendation (including the "valid span" reading); chosen by the project owner, 2026-12-09 | Decided |
| Rules for channelized data (protocol Section 4.1) | Agent | Proposal |
| Acceptance of this ADR and freeze | Project owner | Accepted 2026-12-10; frozen the same day |

Items marked "Proposal" were accepted together with this ADR on 2026-12-10.

## Alternatives considered

| Alternative | Why not chosen |
|---|---|
| Partial AUC for FAR ≤ 1e-2 as primary metric | 90 % of its integration range is FAR 1e-3 to 1e-2, so the high-FAR end dominates; harder to read as a dB gain |
| Event detected if any tile exceeds the threshold | Hides baselines that absorb or mask an emitter part-way through the event |
| Injection SNR relative to the instantaneous background | Makes emitter power follow the background, which no real emitter does |
| Injection SNR relative to a low percentile (noise floor) | Injections in occupied segments become undetectable for every baseline, diluting the comparison |
| Static comparator as the evaluation-window maximum of B0-static and B0-clutter (draft 0.1) | The maximum of two noisy values is biased upward, which makes KILL easier; kept as sensitivity S9 |
| Choosing either side on the evaluation window | Selection on evaluation data (external review item 3) |
| Binomial or rule-of-three bounds over tiles | Tiles are dependent (external review item 1) |
| `α` chosen from the tile count | Treats tiles as sample size, and gave tuning and evaluation different `α` |
| Freely amending the SNR grid after tuning | Changes the metric after selections were made and the meaning of `δ_min` |
| B0-clutter on a per-frame cross-frequency floor (CFAR-like, V0.1 detector) | Changes the score family, so "same detector" no longer holds |
| B0-clutter with VectorWarp's literal constants only | Its CPI-based constants do not transfer to PSD frame periods; the tuned version is primary (conservative for H1) and the literal one is reported |
| Only PASS and KILL outcomes | A CI-based rule needs a region where neither is shown; INCONCLUSIVE makes that explicit and bounded |

## Consequences

- The V0.3 harness implements the protocol as written, including the
  B0-clutter mask, causal online baselines, inner folds, schedule files with
  sha256 and the bootstrap with per-replicate thresholds.
- Data-dependent fields are filled from metadata and training-window values
  only, and the protocol is frozen before evaluation values are loaded.
- A PASS supports H1 only for the selected site, band and period, against
  these baselines, for constant-envelope transient emitters of 1–30 minutes.
  It does not show drone detection (H2) and does not generalize beyond the
  site. A KILL, or a replication that does not pass, drops H1 as the basis for
  V0.4.
- `ASSUMPTIONS.md` H1 changes status only from the frozen protocol's result.
