# V0.3 RF Delta gate: H1 pre-registration

> **Status: FROZEN on 2026-12-10** (amendment log, `Frozen` entry). Changes
> after this point follow Section 0, item 5. Values once marked **DATA-FILL**
> were filled before the freeze. Anything marked **unverified** has not been
> checked.

| Field | Value |
|---|---|
| Protocol version | 0.4, frozen 2026-12-10 |
| Hypothesis | `ASSUMPTIONS.md` H1 |
| Decision record | `docs/adr/0006-rf-delta-gate-protocol.md` (Status: Accepted, 2026-12-10) |
| Frozen | Yes, 2026-12-10. Freeze record: `docs/v0.3/records/freeze.json` |
| Dataset | NIST `mds2-2553`, raw `time series`, site 00, 2.4 GHz (chosen by the project owner, 2026-12-09). sha256 verified 2026-12-09. Before the freeze, power values were read only for local dates before 2020-09-29 (pre-freeze inspection log below); from 2020-09-29 on, only timestamps and frequencies |
| Author | Agent draft (Claude Code), from a task delegated by the coordinating V0.3 session. Accepted by the project owner on 2026-12-10 through ADR-0006 |

## 0. Pre-registration principles

1. The protocol is frozen **before any value from the evaluation window is
   loaded**. The evaluation is then run once.
2. Freeze procedure, in this order:
   1. Fill every DATA-FILL field (Section 2) using only dataset metadata and
      values from the training and gap windows.
   2. Generate all injection schedules (inner-validation and evaluation,
      Section 6) and record their sha256.
   3. Run the SNR-grid check (Section 6.3), then the tuning and comparator
      selection on the training window (Section 5.5), and record the results.
   4. The project owner accepts ADR-0006.
   5. Commit, and add a `Frozen` entry to the amendment log with the commit
      hash and the sha256 of this file and of the schedule files.
   6. Only then load evaluation-window values.
3. Before the freeze, the following may be inspected: dataset documentation
   and metadata (file index, timestamps, missing-data markers, receiver
   configuration, file sizes and sha256) for the whole dataset, and all values
   in the training and gap windows. Evaluation-window values may not be
   loaded, plotted or summarised.
4. The only pre-freeze change that may depend on training-window results is
   the SNR-grid shift of Section 6.3, made before tuning. Any other pre-freeze
   change is recorded in the amendment log with date and reason, and states
   whether training-window results motivated it.
5. Changes after the freeze are recorded in the amendment log with date,
   reason, author, and whether evaluation values had been loaded. Once
   evaluation values have been loaded, any change is a **deviation**: the
   result under the frozen protocol is still computed, reported first, and
   used for the decision.
6. No claim about H1 is made from analyses outside this protocol.
7. The harness enforces this order (Section 11.2 P5):
   - The data converter takes a mandatory value cutoff date and does not parse
     power values on or after it. Before the freeze the cutoff is the first
     day of the evaluation window.
   - A **tuning stage** reads the training and gap windows only. It writes
     the schedule files and a tuning record: window dates, `N_ref`, the
     SNR-grid check, every inner-fold score, the selected configurations,
     `T*`, `S*`, the sha256 of this file as it was at tuning time and of the
     input series, and an **input fingerprint** (the header fields that
     define the grid, sha256 over the timestamps and values of all rows before
     the evaluation window, and sha256 over all row timestamps). After tuning
     this file changes only by DATA-FILL values and log entries; the `Frozen`
     entry names the tuning-time commit so that the difference can be checked.
   - The freeze record (step 2.5) lists the sha256 of this file, of the tuning
     record and of the schedule files, and the commit hash.
   - An **evaluation stage** refuses to run without a freeze record whose
     hashes match the files it is given, or when the input fingerprint
     recomputed from its own input, or the holiday list, differs from the
     tuning record. The series
     with evaluation values is therefore never hashed, or made, before the
     freeze. It takes the selections from the tuning record and does not tune.

## 1. Question and outcomes

H1 (`ASSUMPTIONS.md`): a temporal RF baseline separates meaningful change from
routine variation better than a static baseline, including a VectorWarp-style
stationary-clutter map.

Operational definitions used here:

- **Meaningful change**: a transient emitter that is not part of the recorded
  environment. It is represented by synthetic injections with known start,
  duration (1 to 30 minutes by default, Section 6.2), centre frequency,
  bandwidth and SNR.
- **Routine variation**: everything in the recorded, non-injected evaluation
  data. Every alarm on non-injected data is a false alarm. This includes
  permanent changes (for example a carrier that appears and stays), which a
  good baseline should absorb, and any real transient events in the recording
  (limitation, Section 11.2 P3).
- **Same detector, same data**: all baselines are scored by the same robust z
  rule (Section 5.0) on the same tiles with the same injections, and are
  compared at the same false-alarm rate.

Possible outcomes: **PASS**, **KILL**, **INCONCLUSIVE** (Section 8.2), and
**NOT EVALUABLE** when the data turn out not to meet Section 2.1 or 3 after the
freeze (not a pass).

## 2. Data

### 2.1 Eligibility (from the protocol skeleton)

- One fixed site; a long-term PSD time series `S[t, f]` on fixed frequency
  bins, in linear power or in dB that converts to linear power.
- Absolute UTC timestamp per frame; explicit missing-data markers, or gaps
  that can be derived from the timestamps.
- Receiver configuration (gain, resolution bandwidth, detector type) constant
  within the fold. Changes must be logged so that the fold can be placed
  between them (Section 3).
- Enough contiguous calendar time for one fold: at least 50 days
  (Section 3).
- Public or authorized data; source, revision, terms and sha256 recorded in
  `datasets/manifests/`. Raw data is not committed.

### 2.2 DATA-FILL fields

| Field | Value |
|---|---|
| Dataset id, revision, manifest path | NIST `mds2-2553` 1.0.0, `time series/00.tar.gz` (not noise-subtracted), `datasets/manifests/nist-covid-occupancy.toml` |
| Site id and environment class (dense urban / urban / suburban / other) | 00; suburban residential (dataset description) |
| Local time zone (IANA) | `America/Denver`. Timestamps are local; they are converted to UTC and the repeated hour at the end of daylight saving time is marked invalid |
| Weekend days and public-holiday calendar used for T1 | Saturday, Sunday and US federal holidays (2020-09-07, 2020-10-12 inside the span) |
| Band `[f_lo, f_hi]`, bin width, number of bins `N_bins` | 2.4 GHz: three separate 4 MHz channels at 2412, 2437 and 2462 MHz (Section 4.1) |
| Native frame period `Δt` | Irregular sweep; interval between visits to a channel: median 9.65 s, 99th percentile 18.26 s (Section 4.1) |
| Detector type of the stored values (linear average, dB average, max-hold, peak) | Linear average (dataset README) |
| Units; quantization step `q` of stored values | Linear mW, average per 0.5 ms (dataset README). Samples are stored as decimal text with 3 significant digits, so `q` ≤ 0.0432 dB per sample (this value is passed to the harness); a visit averages 210 samples. `q` < 0.1 dB, so `σ_min` = 0.1 dB |
| Receiver configuration changes inside the candidate span | None documented; **unverified** |
| Available span `A` (Section 3) and fold dates, local and UTC: train, gap, evaluation; each inner fold's fit, gap and validation | No data remain after the evaluation window, so the replication of Section 8.3 is not possible on this site: INCONCLUSIVE would end as `dropped`. `A` = 63 (2020-08-24 to 2020-10-25). Train 2020-08-24 to 09-27 (35 days), gap 09-28, evaluation 09-29 to 10-25 (27 days). `K` = 1: fit 08-24 to 09-19, gap 09-20, validation 09-21 to 09-27. Local days start at 06:00 UTC (no daylight saving change in the span) |
| Missing-data share per window (evaluation window: from metadata only) | Tiles without a visit: train 0.08 %, gap 0.00 %, evaluation 0.01 %. All 63 days valid (evaluation: 19 weekdays, 8 weekend days, before the holiday rule) |
| Tile parameters `n_f`, `n_t`, `Δt_tile`, number of frequency tiles `J` (Section 4) | `Δt_tile` = 20 s, `J` = 3 (Section 4.1) |
| `N_ref(j)` file and sha256 (Section 6.1) | In the tuning record `docs/v0.3/records/tuning.json` (sha256 `22078c7bcc4d94a5eca4b2d0ea5a604500a21bf34fb6fa0373e685429ad82c53`), field `nref_train`. 2412 / 2437 / 2462 MHz: 2.345e-8, 2.627e-8, 3.630e-8 mW (−76.30, −75.81, −74.40 dBm) |
| Injection schedule files and sha256 (Section 6.2) | `schedules.json` written by the tuning stage: inner-validation and evaluation proposals, geometry only. sha256 `719e572840e6657584feb69b35353e19ef22729e09fd832250af1fc18cbd5fc0`. Not committed (0.8 MB); the evaluation stage regenerates the schedules and compares them with the file |
| SNR-grid check result and grid shift, if any (Section 6.3) | Grid −10…20 dB: `M̄` = 0.053 (B0-static, `mad`) and 0.085 (T1-diurnal, `mad`), both below 0.1, so the grid was shifted up by 5 dB. Grid −5…25 dB: 0.103 and 0.163, no further shift. **Grid used: −5, 0, 5, 10, 15, 20, 25 dB** |
| Tuning results, selected configurations, `T*` and `S*` (Section 5.5) | One inner fold (fit 2020-08-24 to 09-19, validation 09-21 to 09-27, 7 valid days, 839 events per seed and SNR level, no T1 fallback), 172 configurations. Selected, with `M̄`: B0-static `q90` 0.1898; B0-clutter base `q90`, `P_time` 7200 s, `τ_learn` 3, `L` 4, 0.1898; T1-diurnal `mad` 0.1632; T2-recent `H` 4 h, `τ_excl` 3, `mad` 0.1853; T3-hybrid `H` 48 h, `τ_excl` 3, `mad` 0.1585. **`T*` = T2-recent** (highest temporal `M̄`). **`S*` = B0-clutter** (exact tie with B0-static; ties go to B0-clutter). All scores are in the tuning record. The record is from the run at commit `cd8116f` on the series with sha256 `fcbb869908450391c21ccfd270cdf3e044e5858f82e6d06e7ad519b71e660caa` (value cutoff 2020-09-29); this file then had sha256 `f6d4a721502b378f6cc55364429d48dd0af4b0fc71f5c4778d004b7352847a6b`. A first run at commit `22322db` gave the same scores, selections and schedules; it was repeated only because the harness printed an old version label |

### 2.3 Band and site selection

If several bands or sites qualify, exactly one (band, site) pair is primary.
It is chosen before the freeze by external relevance, never by a statistic of
the data:

1. Band priority: 2.400–2.4835 GHz ISM; 5.725–5.850 GHz; 902–928 MHz or
   863–870 MHz ISM; 433 MHz ISM; then any other band, largest overlap with
   these first.
2. Ties: longest valid span by metadata, then lexical site id. A valid span is
   a run of consecutive valid days (Section 2.4), estimated from timestamps.

Applied on 2026-12-09 to `mds2-2553`: site 00 (63 consecutive days at 80 % or
more of the expected rows, 2020-08-24 to 2020-10-25; next is site 07 with 56),
and re-checked on the raw series (same 63 days).

Selecting by observed temporal variability, occupancy or any baseline result
would bias the comparison toward one baseline family, so it is not allowed.
Other qualifying pairs may be analysed as secondary under this same protocol,
without decision power.

### 2.4 Missing data

- Native frames marked missing are excluded.
- A tile is valid if at least 50 % of its native (bin, frame) cells are
  valid; its power is the mean over the valid cells.
- Static fits use valid tiles only. Online baselines do not update on
  invalid tiles (B0-clutter's frame counter still advances, Section 5.2).
- A local day is valid if at least 80 % of its tiles are valid. Only
  valid days are scored and resampled.
- An injection event is dropped if fewer than 50 % of its core tiles
  (Section 6.5) are valid. This is decided from the validity mask, before any
  score is computed.

### 2.5 Units and detector type

- Tile power is computed from linear power; dB values are converted with
  `y = 10^(x/10)`.
- Injections are added in linear power. This is exact for linear-average
  values. For max-hold, peak or dB-averaged values it is an approximation;
  the gate still runs and the report states this limitation.

## 3. Chronological split

All boundaries are local midnights (site time zone).

```text
| train: L_tr days | gap: 1 day | evaluation: L_ev days |
```

- Anchor: the first local midnight of the earliest span with constant
  receiver configuration that is at least 50 days long (metadata only).
  `A` = number of whole local days from the anchor to the end of that span.
- Allocation, in this order:
  `L_ev = min(28, A − 36)`, then `L_tr = min(56, A − 1 − L_ev)`.
  So `A = 50` gives 35 + 1 + 14 days, `A = 64` gives 35 + 1 + 28, and
  `A ≥ 85` gives 56 + 1 + 28.
- Gap: exactly 1 day.
- The evaluation window must have at least 10 valid days, of which at least
  7 weekdays and at least 3 weekend or holiday days; otherwise NOT EVALUABLE.
- An inner fold without any valid validation day, or without a defined
  primary metric, also gives NOT EVALUABLE: no configuration is selected from
  undefined scores.
- Days after the evaluation window are reserved for the single replication
  allowed after INCONCLUSIVE (Section 8.3) and are not inspected before then.

Inner folds, for tuning and comparator selection only, inside the training
window (rolling origin). Number of folds `K = min(3, floor((L_tr − 28) / 7))`,
so `K ≥ 1`. Training days are numbered `0 … L_tr − 1`. For fold
`m = 1 … K`:

```text
validation: days [L_tr − 7m, L_tr − 7m + 7)      (7 days)
gap:        day   L_tr − 7m − 1
fit:        days [0, L_tr − 7m − 1)              (at least 27 days)
```

Use of the gaps: never scored. Static fits (B0-static, the static part of
B0-clutter, T1 and the T3 profile, `N_ref`) use only the training window (the fold's fit days
for inner validation). Online baselines (T2-recent, T3-hybrid and the B0-clutter map)
start empty at training day 0 and run causally through the fit days, gap and
scored window, so their state carries into the scored window as it would in
deployment.

## 4. Tiling

- Frequency group: `n_f` contiguous native bins. `n_f = 16` (the V0.1 detector
  convention, `docs/benchmarks/CONTRACT.md`) if `N_bins ≥ 512`, otherwise
  `n_f = max(1, floor(N_bins / 32))`. A partial group at the upper band edge is
  dropped. `J` is the number of frequency tiles.
- Time group: `n_t` native frames, the smallest integer with `n_t · Δt ≥ 1 s`
  (`n_t = 1` if `Δt ≥ 1 s`), aligned to UTC. `Δt_tile = n_t · Δt`.
- Tile power: `y[k, j]` = mean of linear `S` over the valid native cells of
  tile-frame `k` and frequency tile `j`; `x[k, j] = 10 · log10(y[k, j])`.
- Terms: a **tile-frame** is the time index `k` (length `Δt_tile`); a
  **tile** is one cell `(k, j)`. False-alarm rates are per tile.
- All baselines, scores, injections and metrics operate on this tile grid.
  The skeleton's `(t, f)` is `(k, j)` here (Section 11.1 I1).

### 4.1 Channelized data (separate channels, swept receiver)

Applies when the stored frequencies are separate channels instead of contiguous
bins. It replaces the frequency and time grouping above and the cell-share rule
of Section 2.4.

- Each channel of the selected band is one frequency tile; `J` is the number of
  channels. The power of one visit (dwell) is the mean of its linear samples.
- Visits are irregular in time, so tile-frames are fixed UTC-aligned windows of
  length `Δt_tile`: the smallest multiple of 10 s that is at least the 99th
  percentile of the interval between consecutive visits to a channel, ignoring
  intervals above 5 minutes. It is computed from timestamps only.
- `y[k, j]` = mean of the visit powers of channel `j` in window `k`. A tile is
  valid if it has at least one visit.
- Injection (Sections 6.1 and 6.2): an event occupies one channel, drawn
  uniformly. Its power is added to the tile powers of that channel, weighted
  by the share of each tile-frame that `[t0_e, t0_e + D_e)` covers, with
  `N_ref,e = N_ref(j)`. This equals adding the power to every visit inside the
  event when visits are evenly spread in time; it differs only in tile-frames
  that the event covers partly. There is no bandwidth draw
  and no guard band; the no-overlap rule applies within a channel, enlarged by
  one tile-frame in time.
- B0-clutter (Section 5.2): the channels are not adjacent in frequency, so
  `N(j) = {j}`.
- Limitations: with `J = 3` the comparison rests on three channels, and events
  are channel-wide, constant-envelope additions.

## 5. Baselines

### 5.0 Common score

For baseline `b` with location `μ_b[k, j]` and scale `σ_b[k, j]` in dB:

```text
z_b[k, j] = (x[k, j] − μ_b[k, j]) / max(σ_b[k, j], σ_min)
σ_min     = max(q, 0.1 dB)          # same floor for every baseline
σ_b:        scale estimator chosen per baseline (below)
```

- One-sided: an alarm is `z_b ≥ τ_b`. Injections only add power; power drops
  are not alarms.
- Online baselines use only samples strictly before tile-frame `k` for
  `μ_b[k, j]` and `σ_b[k, j]`.
- Every median in this protocol, weighted or not, is the **lower median**:
  the smallest sample value `v` whose cumulative (weight) share of samples
  `≤ v` is at least 0.5. MAD is the lower median of absolute deviations from
  that median.
- The scale estimator is a tuned choice per baseline (Section 5.5). With `μ`
  the lower median and `Q(p)` the lower `p`-quantile (same cumulative-share
  rule) of the samples that define the scale:

```text
mad   : σ = 1.4826 · lower median of |x − μ|
q90   : σ = (Q(0.90) − μ) / 1.2816
q95   : σ = (Q(0.95) − μ) / 1.6449
floor : σ = max(σ_mad of the baseline, σ_mad of B0-static for tile j)
        # time-local baselines only (T1, T2, T3)
```

  The constants make `mad`, `q90` and `q95` equal to the standard deviation for
  Gaussian data. Reason for not fixing `mad`: in synthetic data with bursty
  occupancy, an hour-local or short-window MAD describes only the idle state,
  and the resulting false alarms raise the threshold for all tiles
  (`docs/v0.3/harness.md`, Section 5.3). Whether real data behaves this way is
  unverified, so the estimator is selected on training data.

### 5.1 B0-static

```text
μ_j = median{ x[k, j] : k in train, valid }
σ_j = scale estimator (Section 5.0: mad, q90 or q95) over the same samples
```

Constant over time. One tuned choice: the scale estimator.

### 5.2 B0-clutter (VectorWarp-style persistence map)

#### What VectorWarp does (verified from source, Appendix A)

VectorWarp (`mickeyslaven/blah2-VectorWarp`, MIT, read at commit
`417bd4f2179421ee1e2c7c73905b228f81347d4d`) has three clutter mechanisms:

1. **Automatic clutter suppression**: a Wiener–Hopf least-squares filter
   recomputed every CPI from the reference channel
   (`WienerHopf::PreparedReference::prepare`) removes direct path and static
   multipath from the surveillance channel. No cross-CPI averaging was found
   in `prepare()`.
2. **Near-zero Doppler exclusion**: an optional fixed detection notch
   (`process.detection.minDoppler`).
3. **Learned stationary-clutter map**: a tracker-level map over the native
   delay–Doppler grid. What it learns, how it updates, and what it removes:
   - *Learns from* the detections of each CPI (`Tracker::learnStationary`;
     GPU `persistenceBody`). For each detection, every cell in a 9 delay ×
     3 Doppler neighbourhood (±4 delay columns, ±1 Doppler row) gets at most
     one update per CPI: `streak ← min(65535, E + 1)`, `last ← now`.
   - *Forgets* through a leak (`persistentEvidence`): evidence
     `E = streak − floor((now − last − 1) / 4)`, floored at 0; one unit is lost
     for every four CPIs without a hit. Cells with `E = 0` are evicted
     (`Tracker::pruneStationary`).
   - *Removes nothing from the data.* A detection is "stationary" when any
     cell in its 9 × 3 neighbourhood has `E ≥ persistence_cpis`
     (`Tracker::stationary`); such detections cannot start a track, and
     tracks that stay within a small delay–Doppler span for a full history
     while on a learned cell are retired (`Tracker::quarantine`). Raw
     detection output is unchanged.
   - Ordering: births see the current CPI's map update ("births see the
     current accepted endpoint's occupancy update as well", `Tracker.cpp`).
   - Defaults: `persistenceCpis = 60` in `TrackerRecoveryConfig`; the GPU
     documentation states 60 CPIs, 30 s at a 500 ms CPI, enabled for
     GPU-resident tracking; the shipped `config/config.yml` has
     `enable: false`, `persistence_cpis: 12`. Which default applies in a given
     build is **unverified**.
   - The map is online and starts empty whenever the processor restarts
     (configuration change). It has no time-of-day structure.

#### PSD definition

B0-clutter is the B0-static score plus a learned persistence mask that
suppresses alarms in frequency tiles that are detected persistently. Nothing
is subtracted. The base score uses the scale estimator selected for
B0-static.

State per frequency tile `j`: integer streak `s_j` (initially 0) and last
update index `ℓ_j`.

```text
E(s, ℓ, k) = 0                                         if s = 0
           = max(0, s − floor(max(k − ℓ − 1, 0) / L))  otherwise

N(j) = {j−1, j, j+1} ∩ [0, J)

for each tile-frame k in time order (valid or not; k advances every Δt_tile):
    D_k = { j : (k, j) valid and z_B0static[k, j] ≥ τ_learn }
    for j in D_k:
        for j' in N(j):
            if s_j' = 0 or ℓ_j' ≠ k:              # one update per tile per frame
                s_j' ← min(65535, E(s_j', ℓ_j', k) + 1)
                ℓ_j' ← k
    mask[k, j] = 1  iff  max over j' in N(j) of E(s_j', ℓ_j', k) ≥ P
    z_B0clutter[k, j] = −∞ if mask[k, j] = 1, else z_B0static[k, j]
```

- Copied from VectorWarp: the leak form, saturation at 65535, one update per
  cell per frame, learn-then-mask ordering, and a ±1 neighbourhood on the
  frequency-like axis.
- Tuned on training data (Section 5.5): persistence `P`, learning threshold
  `τ_learn`, leak divisor `L` (VectorWarp: `L = 4`). `P` comes from a
  wall-clock grid: `P = clamp(round(P_time / Δt_tile), 2, 65535)` (VectorWarp
  validates 2 to 65535).
- Reading of the rule: a hit `g` tile-frames after the tile's previous hit
  sets its streak to `max(0, s − floor((g − 1) / L)) + 1`. A tile accumulates
  while hits recur at gaps of at most `L` frames, decays otherwise, and is
  masked once its evidence reaches `P`.
- The map starts empty at training day 0 (also for every inner fold) and runs
  through the fit days or training window, the gap and the scored window. The
  static part (`z_B0static`) is fitted on the training window only (the
  fold's fit days for inner validation).
- A secondary arm with VectorWarp's literal constants (`P = 60` tile-frames,
  `L = 4`, `τ_learn` as selected) is reported for reference (Section 7.2 S8).

#### Differences from VectorWarp and limitations of the PSD analogue

1. **Domain.** VectorWarp's map lives on the delay–Doppler grid of a
   multi-channel passive radar, after per-CPI Wiener–Hopf cancellation. A
   single-channel PSD has no reference channel, so cancellation has no
   analogue; the B0-static location plays the role of static-background
   removal.
2. **Separation principle.** In the CAF, a moving aircraft leaves a cell within
   a few CPIs while stationary reflectors stay, so the map separates by
   motion. An emitter does not move in frequency, so in a PSD the map can only
   separate by duration and recurrence. A drone link lasting minutes can be
   learned and masked. This weakness of the persistence approach in the PSD
   domain is measured by the gate, not corrected.
3. **What is suppressed.** VectorWarp suppresses track births and retires
   stationary tracks; raw detections are unchanged. The gate has no tracker,
   so the analogue suppresses alarms.
4. **Neighbourhood.** VectorWarp uses ±4 delay × ±1 Doppler cells in code
   (its documentation says only "immediately adjacent Doppler rows"). Delay
   has no PSD analogue; the ±1 Doppler row becomes ±1 frequency tile.
5. **Learning detections.** VectorWarp learns from CFAR detections on the
   clutter-cancelled CAF; here from B0-static exceedances at `τ_learn`. A
   per-frame cross-frequency floor (the V0.1 detector, CFAR-like) was
   considered as the base; it would change the score family, so "same
   detector" would no longer hold (ADR-0006, alternatives).
6. **Time base.** One tile-frame plays the role of one CPI (one detection
   opportunity). VectorWarp's constants assume CPIs of about 0.5 s and target
   dwell of a few CPIs; PSD frame periods can differ by orders of magnitude.
   `P` and `L` are therefore tuned on training data rather than copied, which
   gives the comparator its best training-data configuration (conservative
   for H1).
7. **Not static.** The map is online and forgets; it is not a static
   background. It is in the comparator group because H1 names it
   (Section 11.2 P1).
8. **Reset.** VectorWarp restarts with an empty map on configuration change;
   here the map runs continuously from the start of the training window.

### 5.3 T1-diurnal

Cells `c = (h, d)`: `h` is the local civil hour 0–23 of the tile-frame's start
(IANA zone, DST-aware), `d` is weekday or weekend/holiday (Section 2.2).

```text
μ_{j,c} = median{ x[k, j] : k in train, valid, cell(k) = c }
σ_{j,c} = scale estimator (Section 5.0) over the same samples
```

Fallback: if a cell has fewer than 4 distinct local days with at least 50 %
valid tiles in that hour, use the pooled-hour cell `(h, both d)`; if
that still has fewer than 4 days, use B0-static. Fallback counts are reported.
One tuned choice: the scale estimator. A B0-static fallback uses the same
estimator (`floor` falls back to `mad`).

### 5.4 T2-recent

Exponentially weighted moving median and scale per frequency tile, causal,
with optional exclusion of detected samples.

```text
at re-evaluation instant t_r (below), over admitted samples k' with t_k' < t_r:
w(k')   = 2^(−(t_r − t_k') / H)
μ_T2(r) = weighted lower median of { x[k', j] }                     with weights w
σ_T2(r) = scale estimator of Section 5.0 over { x[k', j] } with weights w
          (weighted lower median or quantile)
μ_T2[k, j], σ_T2[k, j] = values from the latest instant t_r ≤ t_k
```

- Admission: sample `(k, j)` enters the history unless it is invalid, or
  `z_T2[k, j] ≥ τ_excl` and `f_excl[k, j] < 0.5`. `f_excl[k, j]` is the
  exponentially weighted mean (same `H`) of the exclusion indicator over the
  earlier valid samples of tile `j`. The 0.5 rule prevents lock-in: when half
  of the recent weight would be excluded, samples are admitted again and a
  permanent level change is absorbed. `τ_excl = ∞` means no exclusion.
- Resolution: values enter the weighted medians quantized to 0.05 dB
  (rounded to the nearest multiple). Re-evaluation instants are UTC-aligned
  multiples of `max(Δt_tile, 60 s)`. (A decayed histogram gives exact results
  at this resolution with constant-time updates.)
- Warm-up: until a tile has 30 admitted samples, B0-static values are used.
  Counts are reported.

### 5.4a T3-hybrid (time-of-day profile plus recent offset)

```text
μ_T1[k, j], σ_T1[k, j]: as in Section 5.3 (training fit, same fallback)
res[k, j] = x[k, j] − μ_T1[k, j]
at re-evaluation instant t_r, over admitted samples k' with t_k' < t_r:
δ_j(r)     = weighted lower median of { res[k', j] } with the weights of Section 5.4
μ_T3[k, j] = μ_T1[k, j] + δ_j(latest instant t_r ≤ t_k)
σ_T3[k, j] = σ_T1[k, j]
```

Admission, resolution and re-evaluation instants are as in Section 5.4, with
`z_T3` in place of `z_T2`. Warm-up: `δ_j = 0` until the tile has 30 admitted
samples.

### 5.5 Tuning and selection (training window only)

Pre-registered grids:

| Baseline | Parameter | Grid (in this order) |
|---|---|---|
| B0-static | scale estimator | mad, q90, q95 |
| T1-diurnal | scale estimator | mad, q90, q95, floor |
| T2-recent | `H` | 15 min, 1 h, 4 h, 12 h, 48 h |
| T2-recent | `τ_excl` | 3, 5, ∞ |
| T2-recent | scale estimator | mad, q90, q95, floor |
| T3-hybrid | `H`, `τ_excl`, scale estimator | as T2-recent |
| B0-clutter | `P_time` | 30 s, 5 min, 30 min, 2 h, 12 h |
| B0-clutter | `τ_learn` | 3, 4.5, 6 |
| B0-clutter | `L` | 4 (VectorWarp), 16, 64 |
| B0-clutter | scale estimator | the one selected for B0-static (not tuned again) |

`P_time = 30 s` corresponds to VectorWarp's documented default (60 CPIs at
500 ms).

Procedure (after the SNR-grid check of Section 6.3):

1. For each inner fold `m` (Section 3): fit static parts on the fold's fit
   days; run online baselines from training day 0 through the fold's gap and
   validation days.
2. Inject the inner-validation schedules (seeds 101–105, Section 6) into each
   fold's validation days and compute the primary metric `M` (Section 7.1) for
   every configuration. `M̄` = mean of `M` over the `K` folds.
3. Per baseline, select the configuration with the highest `M̄`; ties go to
   the first configuration in grid order (lexicographic: the parameter listed
   first varies slowest, values in the listed order). B0-static is selected
   before B0-clutter, which uses its scale estimator.
4. Temporal candidate `T*` = the one of the selected T1-diurnal, T2-recent
   and T3-hybrid with the highest `M̄`; ties go in that order.
5. Static comparator `S*` = whichever of B0-static and the selected
   B0-clutter has the higher `M̄`; ties go to B0-clutter (the comparator H1
   names explicitly).
6. Record all fold results, T1 fallback counts per fold, and the selections
   in the freeze commit.
7. For the evaluation, refit static parts on the full training window and
   restart online baselines at training day 0. Hyperparameters, `T*` and `S*`
   do not change after this point.

Both sides are selected the same way, on training data only, so the
evaluation-window comparison is between two pre-specified baselines. The
evaluation-window maximum over both static baselines is reported as a
sensitivity analysis (S9).

## 6. Ground truth: synthetic injection

### 6.1 Signal model

Event `e`: start `t0_e`, duration `D_e`, centre frequency `fc_e`, bandwidth
`B_e`, SNR `s`. The injected native PSD is a constant power spectral density
over `[fc_e − B_e/2, fc_e + B_e/2] × [t0_e, t0_e + D_e)`, with fractional
overlap weights for partially covered native bins and frames:

```text
S'[t, f] = S[t, f] + Σ_e I_e[t, f]      (linear power, valid native cells only)
```

then tiled as in Section 4.

Amplitude: chosen so that a fully covered tile receives mean injected power
`10^(s/10) · N_ref,e`, where

```text
N_ref(j)  = lower median of y[k, j] over valid training tiles   (the fold's fit days for inner validation)
N_ref,e   = lower median of N_ref(j) over the frequency tiles that hold core tiles of e
```

Within one event the injected spectral density is flat, so a core frequency
tile whose own `N_ref(j)` differs from `N_ref,e` sees a different effective
SNR; this is recorded per event.

`N_ref(j)` is the tile's typical power over the training window. It is
constant in time, so the ground truth carries no time-of-day or recency
model, and it scales injections to the occupancy of each band segment, so
occupied segments are not trivially undetectable. Constant envelope: no
hopping, bursts or fading (limitation, Section 11.2 P4).

### 6.2 Schedule (per seed)

- One event per local clock hour of every day of the scored window (23 or 25
  on DST days), start uniform within its hour. Events are drawn for every
  hour in chronological order, valid or not, so validity never changes the
  random stream; invalid events are dropped afterwards (Section 2.4).
- An event that would extend past the end of the scored window is dropped.
  An event that crosses midnight belongs to the day it starts in.
- Duration: log-uniform on `[D_min, D_max]` with
  `D_min = max(1 min, 3 · Δt_tile)` and `D_max = max(30 min, 10 · D_min)`.
- Bandwidth: uniform over {1, 2, 4, 8} tile widths (`n_f` × bin width).
- Centre frequency: uniform (continuous, not tile-aligned) on
  `[f_lo + B_e/2 + w, f_hi − B_e/2 − w]`, `w` = one tile width.
- No overlap: if an event's time–frequency rectangle, enlarged by one tile in
  frequency and one tile-frame in time, overlaps an earlier event of the same
  schedule, redraw `fc_e` (up to 100 tries), otherwise drop the event. Drops
  are reported.
- The same schedule is used for every SNR level within a seed; only the
  amplitude changes.
- Seeds: evaluation 202612051–202612055; inner validation 101–105 (the same
  seeds in every inner fold). The harness records its PRNG and version.
  Schedules are written to files and their sha256 recorded at the freeze;
  **the frozen schedule files are normative**, so any ambiguity in the draw
  order above is settled by them.
- Schedules depend only on window dates, band metadata, tile geometry and the
  training-window `N_ref`, never on evaluation values.

### 6.3 SNR grid

`s` ∈ {−10, −5, 0, 5, 10, 15, 20} dB. In a fully covered tile whose
background equals its typical power, these raise the tile power by about
0.4, 1.2, 3.0, 6.2, 10.4, 15.1 and 20.0 dB.

SNR-grid check, run once before tuning, with B0-static and T1-diurnal in
their `mad` form only, on the inner folds: if both have
`M̄ > 0.9`, the whole grid is shifted down by 5 dB; if both have
`M̄ < 0.1`, it is shifted up by 5 dB; the check is repeated, at most three
shifts in one direction. Only shifts are allowed: the grid keeps 7 levels
5 dB apart, so the meaning of `δ_min` (Section 8.2) does not change. The
result and any shift are logged before tuning starts.

### 6.4 Runs

Per baseline: one clean run (no injection) and one injected run per
(seed, SNR), i.e. 35 injected runs. Each run covers train, gap and the scored
window; injections are placed in the scored window only. Online baselines
update on whatever they observe, injected samples included, as in deployment.

### 6.5 Core tiles

The core tiles of event `e` are the tiles `(k, j)` whose time–frequency
area is at least 50 % covered by `e`. Only valid core tiles are scored. With
bandwidth of at least one tile width and duration of at least three
tile-frames, every event has core tiles. A core tile covered between 50 % and
100 % receives up to 3 dB less injected power than the nominal SNR; it counts
the same in `r_e`, for every baseline alike.

## 7. Metrics

### 7.1 Primary metric: SNR-averaged recall at a fixed tile false-alarm rate

```text
τ_b(α) = smallest τ such that the fraction of valid tiles in the scored
         window of the clean run with z_b ≥ τ is at most α
r_e    = (number of valid core tiles of e with z_b ≥ τ_b(α), injected run)
         / (number of valid core tiles of e)
R_b(s) = mean of r_e over all events at SNR s (seeds pooled)
M_b    = (1/7) · Σ_s R_b(s)
```

`α = 1e-3` per tile, the same value for the SNR-grid check, tuning, selection
and evaluation.

- `τ_b(α)` is searched over the finite observed scores. Masked B0-clutter
  tiles (`z = −∞`) stay in the denominator and never exceed `τ`.
- Ties can make the realised false-alarm rate lower than `α`; it is reported
  per baseline, and any baseline below `0.5 · α` is flagged in the report.

Reasons for this choice over a partial AUC for FAR ≤ 1e-2:

- **Operating region.** Routine variation shows up in the tail of the
  negative score distribution, which is what a low fixed false-alarm rate
  tests. A partial AUC over FAR in [0, 1e-2] gives 90 % of its integration
  range to FAR between 1e-3 and 1e-2, i.e. up to ten times more false alarms
  than the primary operating point, so the high-FAR end dominates it. At 1 s
  tiles, `α = 1e-3` still means about 3.6 false alarms per hour per frequency
  tile; it is a research comparison point, not an operational setting.
- **Interpretable effect size.** Averaging recall over a 5 dB-spaced SNR grid
  approximates the area under the recall-versus-SNR curve, so a difference in
  `M` maps to a sensitivity gain in dB (Section 8.2).
- **Events weigh equally.** Each event counts once, so long or wide events do
  not dominate. Using the fraction of an event's tiles (rather than "any tile
  detected") penalises baselines that absorb or mask an emitter part-way
  through the event (T2 adaptation, B0-clutter persistence), which an
  any-tile rule would hide.
- **Same procedure for all.** The threshold is each baseline's own
  `(1 − α)`-quantile on the same clean data, so every baseline is read off its
  ROC at the same false-alarm rate. The threshold is re-estimated inside every
  bootstrap replicate (Section 8.1).

Drawback: a single `α`. Secondary S4 reports other values.

### 7.2 Secondary metrics (reported, no decision power)

| Id | Metric |
|---|---|
| S1 | Recall by SNR, `R_b(s)`, per baseline, with bootstrap CIs |
| S2 | Hourly false-alarm dispersion: `FAR_b(h)` at `τ_b(α)` per local hour `h` of the clean run; `V_b = mean_h (FAR_b(h) − FAR̄_b)² / FAR̄_b²`; per baseline and the ratio `V_T* / V_S*` with CI. If `FAR̄_b = 0`, `V_b` is reported as undefined with the number of hours that had alarms |
| S3 | Deployable calibration, **required in every report**: selected hyperparameters, static parts fitted on inner fold 1's fit days (no refit), online baselines from training day 0, threshold `τ_b` from the clean run on fold 1's validation days at `α`, all applied unchanged to the evaluation window; realised false-alarm rate and `M` there. Shows whether a training-time threshold survives drift (Section 9.3) |
| S4 | `M_b` at `α` = 1e-4 and 1e-2 |
| S5 | `M_T1 − M_S*`, `M_T2 − M_S*` and `M_T3 − M_S*`, separating time-of-day structure from recency (Section 11.2 P1) |
| S6 | Exploratory breakdowns of `R_b(s)`: by training-period tile class (tertiles of `N_ref(j)` and of B0-static `σ_j`), by local hour of the event, and by the ratio of the pre-injection tile power to `N_ref(j)` (Section 9.2) |
| S7 | Diagnostics: T1 fallbacks, T2 warm-up and excluded share, B0-clutter masked share, dropped events, missing-data share, realised false-alarm rate per baseline |
| S8 | B0-clutter with VectorWarp's literal constants (`P = 60` tile-frames, `L = 4`) |
| S9 | Evaluation-window maximum as comparator: `M_T* − max(M_B0static, M_B0clutter)`, with the maximum taken inside each replicate. Biased against H1 (the maximum of two noisy values is biased upward); reported, not used for the decision |
| S10 | Interval sensitivity: moving-block bootstrap with 3-day blocks, and with 7-day blocks when `L_ev ≥ 28` |

The table leaves some details of S4, S6, S8 and S9 open: the settings S8
inherits, the two arms of S9, the event classes and bin edges of S6, and that
S4 and S6 are point estimates. They are fixed in `docs/v0.3/harness.md`,
Section 9.10, at the frozen commit. None of them has decision power.

## 8. Analysis

### 8.1 Effect and confidence interval

```text
Δ = M_T* − M_S*
```

`T*` and `S*` are fixed on training data (Section 5.5); no selection happens
on the evaluation window.

- Resampling unit: one evaluation local day, with all its tiles and
  all events that start on it, across all seeds. Tiles and events
  belong to the day in which they start.
- Stratified by day type: weekdays are resampled from weekdays and
  weekend/holiday days from weekend/holiday days, keeping their counts. If
  either stratum has fewer than 5 valid days, days are resampled without
  stratification.
- Paired: the same resampled days are used for every baseline.
- In every replicate: recompute `τ_b(α)` from the resampled days' clean-run
  tiles, then `r_e`, `R_b`, `M_b` and `Δ`.
- `B = 10,000` replicates; percentile 95 % interval `[L, U]`; bootstrap seed
  20261205. The point estimate `Δ̂` uses the full evaluation window.
- Sensitivity (S10): moving-block bootstrap with 3-day blocks always, and
  with 7-day blocks when `L_ev ≥ 28`. If a sensitivity interval would change
  the outcome, the report says so next to the outcome.
- All four baselines' `M_b` and the pairwise differences of `T*` against
  B0-static and against B0-clutter are reported with their intervals.
- Informational pre-freeze check: `Δ` (with the fold's own selections) on
  each inner fold, next to that fold's bootstrap interval, recorded in the
  freeze commit. It gives a rough view of whether the interval width matches
  fold-to-fold spread; it does not change the rule.

### 8.2 Decision rule

`δ_min = 0.05`, i.e. 5 percentage points of SNR-averaged recall. With seven
equally weighted levels 5 dB apart and a recall curve that rises from about 0
to about 1 inside the grid, shifting the curve by `d` dB changes `M` by about
`d / 35`, so `δ_min` corresponds to a sensitivity gain of about 1.75 dB at the
same false-alarm rate.

| Outcome | Rule |
|---|---|
| PASS | `L > 0` and `Δ̂ ≥ δ_min` |
| KILL | `U < δ_min` (a meaningful improvement is ruled out; includes a worse temporal baseline) |
| INCONCLUSIVE | neither |
| NOT EVALUABLE | after the freeze the data fail Section 2.1 or 3 (for example fewer than 10 valid evaluation days) |

If PASS and KILL both hold (possible only when `Δ̂` lies outside the
percentile interval), the outcome is INCONCLUSIVE.

Mapping to `ASSUMPTIONS.md` status values: PASS → `verified` (within the scope
labels of Section 10); KILL → `refuted`; INCONCLUSIVE → stays `open` pending
the replication of Section 8.3; NOT EVALUABLE → stays `open`, reported as
untestable on this dataset.

### 8.3 After INCONCLUSIVE

- Status: "pending replication". Until a replication result exists, H1 is
  not used as a basis for the V0.4 decision.
- One replication is allowed, on a new fold:
  - Gap: the first day after the primary evaluation window.
  - Evaluation window: the `L_ev' = min(28, available)` days after that gap,
    at least 14 and meeting the Section 3 validity rule, with constant
    receiver configuration.
  - Training window: the `min(56, available)` days before that gap, at least
    35; it includes the primary evaluation days, which are in the past by
    then.
  - The whole procedure is re-run on the new training window: SNR-grid check,
    tuning, selection of `T*` and `S*`, `N_ref`, schedules (same seeds), and a
    new freeze record logged before the new evaluation values are loaded.
    Nothing else in the protocol changes.
  - Analysed on its own with the rules of Section 8.2.
- Replication outcome: PASS → `verified (on replication)`; KILL → `refuted`;
  INCONCLUSIVE or NOT EVALUABLE → `dropped` (unresolved; not used for V0.4).
  If no data remain for a replication, H1 is `dropped` (unresolved).
- Multiplicity: under no true improvement and a calibrated interval, each
  fold gives PASS with probability at most 2.5 % (one-sided lower bound
  above 0), so the two chances together give at most 5 %. No further
  extensions.

## 9. Independence safeguards (external review)

The external review of V0.1–V0.2 raised three issues. Each is handled as
follows.

### 9.1 Tiles are not independent trials

STFT frames overlap (50 % in the V0.1 workload), tiles share a
frequency-domain floor, and the environment changes slowly, so neighbouring
tiles in time and frequency are correlated, and so are days within a week.

- All uncertainty comes from the day-block bootstrap (Section 8.1). The
  effective sample size is the number of valid evaluation days, and it is
  reported.
- No interval or bound treats tiles or events as independent Bernoulli
  trials. No "0 alarms in N tiles, so the rate is below 3/N" statement is
  made. Where zero counts occur (for example in S3), they are reported per
  day ("0 of n days"); a bound of 3/n days is given only together with the
  stated assumption that days are independent.
- Day-of-week structure is preserved by stratified resampling; the 3-day
  and 7-day block sensitivities (S10) indicate dependence across days.
- Remaining limitations: dependence across several days (weather, traffic
  regimes) is not fully captured by day blocks, and with 14–28 blocks the
  interval's coverage is not guaranteed (**unverified**; Section 12). The
  decision rests on this interval, so the report shows S10 next to the
  outcome.

### 9.2 Ground truth does not come from the evaluated score

V0.2 used pseudo-labels from the clean recording's own tile metric, which is
not an independent check. Here:

- Positives are defined by injection geometry (known parameters, core-tile
  rule); negatives by the absence of injection. No label depends on any
  baseline's score or on a detector threshold.
- Schedules are generated from fixed seeds and metadata before any
  evaluation value is loaded, and frozen with their sha256.
- Injection power is referenced to `N_ref(j)`, a per-tile constant from the
  training window, so the labels and the injected power carry no
  time-of-day or recency model.
- What this does **not** remove:
  - `N_ref(j)` equals the B0-static location in linear units by
    construction, so the injection depth in B0-static's own z units is fixed
    by that anchor.
  - Because the injected power is constant while the background varies, the
    rise in dB is larger in quiet hours than in busy hours. A baseline with a
    tight, time-local scale gains from this. This is the mechanism H1 is
    about, and it is also how a real emitter of fixed power behaves, but it
    means the ground truth is not neutral to that property.
  - S6 reports recall by local hour and by the ratio of pre-injection power
    to `N_ref(j)`, so the size of both effects is visible. Whether they
    matter for the outcome is **unverified**.
- Limitation: real transient events in the recording are counted as false
  alarms (Section 11.2 P3).

### 9.3 Baselines are not fitted and judged on the same data

- Strict chronological split with a 1-day gap. Static fits, hyperparameter
  tuning (grids fixed in Section 5.5), the choice of `T*` and `S*`, any SNR
  grid shift, `N_ref` and the schedules use only the training window and its
  inner folds.
- Evaluation values are not loaded before the freeze (Section 0). The
  evaluation runs once; a rerun is allowed only to fix a bug, is logged as a
  deviation, and both results are reported.
- Band and site are chosen by an external rule (Section 2.3), not by data
  properties.
- What does touch evaluation data, and why it is allowed:
  1. T2-recent, T3-hybrid and the B0-clutter map update online on evaluation data, each
     step using only earlier samples. This is the method as it would run in
     deployment, not fitting to the future.
  2. The fixed false-alarm threshold `τ_b(α)` is fitted per baseline on
     evaluation negatives, by the same rule for every baseline, and its
     sampling variability is included by recomputing it in every bootstrap
     replicate. It reads each baseline's ROC at the same false-alarm rate.
- **Concern 3 is not fully met for the threshold.** Because `τ_b(α)` is
  fitted on evaluation data, it absorbs any shift of a baseline's score
  distribution between training and evaluation. That shift (calibration
  drift) is one of the main ways a static baseline fails, so the primary
  metric is a pure ranking measure and is biased against the temporal side on
  this point. The training-calibrated result (S3) is therefore required in
  every report and shown next to the outcome, and a change that would give it
  decision power is proposed in Section 11.2 P7.

## 10. Report

The result is written to `docs/benchmarks/results/` and summarised in the V0.3
cycle report. It records:

- Commit hash, freeze record, sha256 of this file, of the schedules and of
  `N_ref`; dataset id, revision and manifest; all DATA-FILL values.
- Hardware, OS, compiler and library versions (as in
  `docs/benchmarks/CONTRACT.md`).
- SNR-grid check, tuning grids, per-fold inner-validation table (with T1
  fallback counts), selected configurations, `T*` and `S*`.
- `M_b`, `R_b(s)`, `Δ̂`, `[L, U]`, the outcome, pairwise differences, all
  secondary metrics, diagnostics. S3 (training-calibrated) and S10
  (block-length sensitivity) are shown next to the outcome.
- Amendments and deviations.
- Scope labels: site, band, period, single site; synthetic constant-envelope
  injections; no drone ground truth; whether the site is urban. A PASS
  supports H1 only under these conditions and says nothing about H2.

## 11. Interpretations and change proposals

### 11.1 Interpretations of the skeleton (applied, structure unchanged)

| Id | Skeleton wording | Interpretation used |
|---|---|---|
| I1 | Location and scale "for each (t, f)"; tiles are bin × time groups | Baselines are estimated on the tile grid (tile-level power series), not per native bin then aggregated |
| I2 | "Best temporal vs best static" | `T*` and `S*` are both chosen on the training window's inner folds by the same rule; the evaluation compares these two pre-specified baselines. The evaluation-window maximum is reported only as a sensitivity (S9), because it is biased against H1 |
| I3 | Train → gap ≥ 1 day → evaluation | Gap of exactly 1 day; online baselines run causally through it; static fits use the training window only |
| I4 | B0-clutter "corresponding to VectorWarp's map" | Base score = B0-static; the map masks alarms (Section 5.2) |
| I5 | `z = (S − location) / scale` | One-sided (alarms on increases only) |
| I6 | Pass and kill numbers | A third outcome, INCONCLUSIVE, with one replication (Section 8.3) |
| I7 | T2 "exponentially weighted moving median/quantile; detected points may be excluded" | Weighted median and a tuned scale estimator, with exclusion as a tuned option and an anti-lock rule |

### 11.2 Change proposals (not applied; need a project-owner decision)

- **P1. B0-clutter is not a static baseline.** VectorWarp's map is online,
  leaky and recency-based, and it suppresses rather than subtracts. Grouping
  it as "static" is inaccurate. If `T* = T2-recent`, a PASS shows that an
  adaptive level model beats a static level model and an adaptive persistence
  mask; it does not show that time-of-day structure helps. Proposal: call the
  comparator group "baselines without time-of-day structure" in H1 and in the
  report, and word any time-of-day claim only from S5 (`T1` vs `S*`).
  Group membership stays as is (conservative).
- **P2. Add a hybrid temporal baseline.** Applied in draft 0.3 as T3-hybrid
  (Section 5.4a) by the coordinating agent: a method choice that adds no pass
  condition and no evaluation-time selection. The project owner can revert it
  when reviewing ADR-0006.
- **P3. Real events counted as false alarms.** If the dataset or an external
  source (for example a licence database) provides independent annotations of
  real transient emitters, add a sensitivity analysis that excludes them.
  Otherwise this stays a stated limitation.
- **P4. Injection realism.** Add a secondary injection family with bursty or
  frequency-hopping emitters (duty cycle 10–50 %), closer to drone control
  links. Kept out of the primary metric to keep the gate simple.
- **P5. Harness blinding.** Applied in draft 0.4 (Section 0, item 7) by the
  coordinating agent: it enforces an existing rule and adds no pass
  condition. The project owner can revert it when reviewing ADR-0006.
- **P6. Link H1 to this protocol.** Once ADR-0006 is accepted, the H1 row in
  `ASSUMPTIONS.md` should point to this file and state `δ_min` and the
  outcome rules (this session does not edit `ASSUMPTIONS.md`).
- **P7. Give calibration drift decision power.** The primary threshold is
  fitted on evaluation negatives (Section 9.3), which hides drift between
  training and evaluation. Options: (a) add a PASS condition that, with
  training-calibrated thresholds (S3), `T*`'s realised false-alarm rate on the
  evaluation window is at most `3 · α` and its `M` is not below `S*`'s;
  (b) make S3 a co-primary metric with its own interval. Either changes the
  skeleton's single-primary-metric structure or adds a pass condition, so it
  needs the project owner.
- **P8. Name the VectorWarp-style comparator in the PASS rule.** H1's kill
  criterion names the VectorWarp-style map. If `S*` is B0-static, a PASS is
  possible while B0-clutter beats `T*` on the evaluation window (visible in
  the pairwise results and S9). Option: require the pairwise point estimate
  `M_T* − M_B0clutter ≥ 0` for PASS. This adds a pass condition, so it needs
  the project owner.

## 12. Unverified items

- VectorWarp behaviour is taken from reading its source at `417bd4f`; the code
  was not built or run. The documentation and code disagree on the map
  neighbourhood (adjacent Doppler rows vs 9 × 3 cells); this protocol follows
  the code.
- Which VectorWarp stationary-clutter default is active in a given build
  (`config.yml`: disabled, 12 CPIs; `TrackerRecoveryConfig` and GPU
  documentation: 60 CPIs).
- Dataset properties (D5): bands, sites, frame period, detector type,
  quantization, length, missing data. Whether any candidate dataset meets the
  50-day minimum.
- The 1.75 dB reading of `δ_min` assumes a recall curve that rises fully
  inside the SNR grid. Checked only on logistic curves (10–90 % rise over
  5–20 dB, centre 0–10 dB): a 1.75 dB shift changes `M` by 0.046–0.054. Not
  checked on data.
- Coverage of the stratified day-block bootstrap with 10–28 blocks; no
  simulation has been run (the inner-fold check of Section 8.1 is only a
  rough view).
- Stability of `τ_b(α)` at the tile counts the data will provide, in
  particular for coarse frame periods.
- Whether `N_ref` equal to the B0-static location, and the larger dB rise of
  a fixed-power emitter in quiet hours, affect the outcome (Section 9.2).
- How often the T1 fallback triggers in the inner folds (at least 27 fit
  days) compared with the final fit; reported, not bounded.
- Compute cost: 36 runs per baseline and configuration, with 3 (B0-static),
  4 (T1), 60 (T2), 60 (T3) and 45 (B0-clutter) configurations; unmeasured.

## Appendix A. VectorWarp source evidence

Repository: <https://github.com/mickeyslaven/blah2-VectorWarp> (MIT, fork of
blah2), read at commit `417bd4f2179421ee1e2c7c73905b228f81347d4d` (main,
2026-12-05T02:36:14Z). Last commits touching the cited files:
`src/process/tracker/{Tracker.cpp, Tracker.h, AssociationContract.h}`
`754dc3dccda0` (2026-12-03); `core/GpuTracker.private.h` `387638efd5dd`
(2026-12-04); `docs/GPU_ACCELERATION.md` `df9479749f2e` (2026-11-26);
`config/config.yml` `7f7cbaeb14fb` (2026-12-03);
`src/process/clutter/WienerHopf.cpp` `f7b407a11f8a` (2026-12-04). Read only;
no code copied.

| Behaviour | Location (at `417bd4f`) |
|---|---|
| Config: `stationaryClutter = false`, `persistenceCpis = 60`, `maximumDopplerHz = 0` (full span), `maximumStationaryCells = 65536` | `src/process/tracker/Tracker.h:32–37`, `TrackerRecoveryConfig` |
| Cell state `{last, streak}` keyed by (delay column, Doppler row) | `Tracker.h:239–240`, `StationaryCell` |
| Leak: `leaked = (now − last − 1) / 4`, evidence `streak − leaked` floored at 0; advance `min(65535, evidence + 1)`, once per frame | `src/process/tracker/AssociationContract.h:235–241`, `persistentEvidence`, `advancePersistentStreak` |
| Learn: every detection updates its 9 × 3 (±4 delay, ±1 Doppler) neighbourhood | `src/process/tracker/Tracker.cpp:370–397`, `Tracker::learnStationary` |
| Evict cells with zero evidence before association and birth | `Tracker.cpp:361–368`, `Tracker::pruneStationary` |
| Lookup: stationary if any cell in the 9 × 3 neighbourhood has evidence ≥ `persistenceCpis` | `Tracker.cpp:317–332`, `Tracker::stationary` |
| Retire tracks that stay within a small span on a learned cell | `Tracker.cpp:334–350`, `Tracker::quarantine` |
| Ordering: learn current detections, then initiate | `Tracker.cpp:550–553` |
| Births rejected on stationary cells | `Tracker.cpp:870–872`, in `Tracker::initiate` |
| GPU learn and prune, same 9 × 3 rule | `core/GpuTracker.private.h:472–495`, `persistencePruneBody`, `persistenceBody` |
| GPU lookup: maximum evidence over the 9 × 3 neighbourhood; births rejected when it reaches the persistence | `core/GpuTracker.private.h:210–219` (`clutterRidgeStreak`), `:264` |
| Description and defaults: 60 CPIs, 30 s at 500 ms, no global Doppler notch, raw detections unchanged, fresh map on restart | `docs/GPU_ACCELERATION.md:402–432` |
| Shipped config: `stationary_clutter: {enable: false, persistence_cpis: 12, max_doppler_hz: 0}` | `config/config.yml:104–107` |
| Automatic clutter suppression: Wiener–Hopf weights from the current CPI's reference autocorrelation (Toeplitz, Cholesky) | `src/process/clutter/WienerHopf.cpp:512–550`, `PreparedReference::prepare` |
| Near-zero Doppler exclusion setting | `html/js/config_ui.js:214–216`, `process.detection.minDoppler` |

## Amendment log

| Date | Version | Change | Reason | Evaluation values loaded? | By |
|---|---|---|---|---|---|
| 2026-12-05 | 0.1-draft | Initial draft | — | No (no dataset selected) | Agent (Claude Code), delegated task; not approved |
| 2026-12-05 | 0.2-draft | Static comparator `S*` selected on training data like `T*` (evaluation maximum moved to S9); rolling inner folds; training minimum 35 days and explicit length allocation; single `α`; SNR grid only shifted, before tuning; replication rules and multiplicity; lower-median, tie, schedule and T2 timing rules; Section 9.2 and 9.3 limitations stated; P7, P8 added | Independent review of 0.1-draft by a separate agent | No (no dataset selected) | Agent (Claude Code); not approved |
| 2026-12-09 | 0.3-draft | Scale estimator becomes a tuned choice (`mad`, `q90`, `q95`; `floor` for time-local baselines), B0-static included so both sides are tuned alike; T3-hybrid added (P2); SNR-grid check uses the `mad` forms; S5 extended | Synthetic harness results (`docs/v0.3/harness.md` Section 5.3): an hour-local MAD loses to B0 under bursty occupancy, with and without a daily cycle. No training-window or evaluation data involved | No (no dataset selected) | Agent (Claude Code, coordinating session); not approved |
| 2026-12-09 | 0.4-draft | Rules for channelized data (Section 4.1); "valid span" defined (Section 2.3); DATA-FILL filled for `mds2-2553` site 00 where known | Dataset chosen by the project owner. Based on the dataset README and histogram timestamps; no power values read | No | Agent (Claude Code, coordinating session); rules not approved |
| 2026-12-09 | 0.4-draft | DATA-FILL from raw timestamps. Section 3 "span" read as consecutive calendar days with data (Section 2.1, contiguous calendar time), partial first and last days excluded; US federal holidays chosen for T1 | Raw series downloaded; only time and frequency columns parsed | No | Agent (Claude Code, coordinating session); not approved |
| 2026-12-09 | 0.4-draft | Inner folds without a defined metric give NOT EVALUABLE (Section 3) | Independent code review: the harness selected the first grid entry when every inner score was undefined | No | Agent (Claude Code, coordinating session); not approved |
| 2026-12-09 | 0.4-draft | Channelized injection is defined on tile powers, not on single visits (Section 4.1) | The series format stores tile powers. Not motivated by any result; made after the discarded run below was known | No | Agent (Claude Code, coordinating session); not approved |
| 2026-12-09 | 0.4-draft | Harness-enforced order with tuning record and freeze record (Section 0, item 7; P5 applied) | An unplanned gate run happened without it (inspection log below) | No | Agent (Claude Code, coordinating session); not approved |
| 2026-12-09 | 0.4-draft | Section 0, item 7: the evaluation input is tied to the tuning input by an input fingerprint; schedules are separate files hashed in the freeze record | A hash of the whole input cannot be recorded at the freeze, because the file with evaluation values must not exist yet. Found while checking the stage split; no result motivated it | No | Agent (Claude Code, coordinating session); not approved |
| 2026-12-09 | 0.4-draft | Section 7.2: open details of S4, S6, S8 and S9 are fixed by reference to the harness document | These metrics were not implemented yet; they were written before any tuning on the real data and tested on synthetic input only | No | Agent (Claude Code, coordinating session); not approved |
| 2026-12-10 | 0.4-draft | DATA-FILL: `q` from the number format of the stored samples | Format of 20,000 training-window rows (digits, not levels) | No | Agent (Claude Code, coordinating session); not approved |
| 2026-12-10 | 0.4-draft | Section 0, item 7: the holiday list and the grid header are tied to the tuning record; the `Frozen` entry names the tuning-time commit | Independent review of the stage split: a holiday list with the same number of other dates was not refused. Made before any tuning on the real data | No | Agent (Claude Code, coordinating session); not approved |
| 2026-12-10 | 0.4-draft | DATA-FILL from the tuning stage: `N_ref`, schedules, SNR-grid check (grid shifted up by 5 dB), selected configurations, `T*`, `S*` | Tuning stage run once on the training and gap windows at commit `22322db`. The SNR shift is the rule of Section 6.3. No other change was made after these results were seen | No | Agent (Claude Code, coordinating session); not approved |
| 2026-12-10 | 0.4-draft | Tuning record replaced by a second run of the tuning stage | The harness labelled its records `0.3-draft`; the label was corrected to `0.4` (commit `cd8116f`) and tuning re-run. Scores, selections, `N_ref` and schedules are identical to the first run; only the label, the hash of this file and the timings differ | No | Agent (Claude Code, coordinating session); not approved |
| 2026-12-10 | 0.4 | **Frozen.** The project owner accepted ADR-0006 as written (P1, P3, P4 and P6–P8 not applied). Tuning-time commit: `cd8116f`; since then this file changed only by the tuning-record hashes, log entries and the status header. The freeze record `docs/v0.3/records/freeze.json` holds the hash of the commit that contains this entry and the sha256 of this file, of the tuning record, of the schedule file and of the holiday list (this file cannot contain its own hash) | Freeze procedure, Section 0, step 2.5 | No | Project owner (acceptance); agent (Claude Code, coordinating session) wrote the entry |

## Pre-freeze inspection log

What has been read from the selected dataset before the freeze, beyond
timestamps and frequencies.

| Date | What | Values read | Result seen | Use |
|---|---|---|---|---|
| 2026-12-09 | Conversion of site 00 by the harness session with value cutoff 2020-09-29 (full archive, then the 63-day window) | Power for local dates 2020-06-09 to 2020-09-28. Checked independently on both converted files: no value is stored at or after 2020-09-29 00:00 local | Visit counts and intervals only | Input for the tuning stage |
| 2026-12-09 | **Unplanned gate run** by the harness session on the full-archive file, before the converter had a window option. The automatic allocation used training 2020-06-10 to 08-04 and "evaluation" 2020-08-06 to 09-02 (days with data: 08-23 to 09-02, all inside the designated training window) | Same values as above; none from the designated evaluation window (2020-09-29 to 10-25) | Outcome PASS under draft 0.3 code that had not been independently reviewed. Details were not inspected by the coordinating session | **Discarded.** Not a result, not reported, not used for any choice. Later amendments state whether they were made with this knowledge |
| 2026-12-10 | Conversion on `main` (commit `c678fb8`) with value cutoff 2020-09-29 and window 2020-08-24 to 2020-10-25; number-format check on 20,000 training-window rows of the raw file | Power for local dates 2020-08-24 to 2020-09-28 | Visit counts and intervals (same as before); 3 significant digits per sample | Input for the tuning stage; `q` |
| 2026-12-10 | Tuning stage (`delta-tune`) at commit `22322db`. The harness refuses an input that holds evaluation values | Power for local dates 2020-08-24 to 2020-09-28 | Inner-fold scores of all 172 configurations, the selections, `N_ref` | Selections and SNR grid of the protocol to be frozen |
| 2026-12-10 | Tuning stage repeated at commit `cd8116f` after a version-label fix | Same as the row above | Same scores and selections as the first run | Tuning record of the protocol to be frozen |
