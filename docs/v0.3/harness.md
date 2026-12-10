# V0.3 RF Delta evaluation harness

Status: implemented and validated on **synthetic data only** (2026-12-05).
Nothing here is evidence for or against hypothesis H1 (`ASSUMPTIONS.md`):
H1 is tested only on long-term public data under the pre-registered protocol.
This document describes the file format, the baselines, the metrics, and what
the harness does on synthetic data, including results that differ from what
was expected.

Code: `crates/core/src/delta/` (module, no new crate, ADR-0004), CLI
subcommands `wavemanta delta-synth` and `wavemanta delta-eval`
(`crates/cli/src/main.rs`), scenario tests in
`crates/core/tests/delta_scenarios.rs`.

## 1. Input format (`.wmpsd`)

A fixed-site long-term PSD series S[t, f] with UTC timestamps and an explicit
missing-value mask. All integers and floats are little-endian.

| Offset | Content |
|---|---|
| 0 | Magic `WMPSDSv1` (8 bytes, ASCII) |
| 8 | Header length `H` (u64) |
| 16 | Header, UTF-8 JSON, `H` bytes |
| 16 + H | Zero padding to the next multiple of 8 bytes |
| … | Timestamps: `n_rows` × i64, Unix epoch **milliseconds, UTC**, strictly increasing |
| … | Values: `n_rows` × `n_bins` × f32, row-major (one row = one time step) |
| … | Missing mask: `n_rows` × `n_bins` × u8, `0` = valid, `1` = missing |

The file must end exactly after the mask. Header fields:

| Field | Type | Meaning |
|---|---|---|
| `format` | string | `"wavemanta-psd-series"` |
| `version` | int | `1` |
| `n_rows`, `n_bins` | int | Shape |
| `freq_start_hz`, `freq_step_hz` | float | Centre of bin 0 and uniform bin spacing |
| `unit` | `"db"` or `"linear"` | Unit of the stored values (power or PSD; reference in `quantity`) |
| `tz_offset_minutes` | int, optional (0) | Fixed local offset used for hour-of-day, weekday and day boundaries. DST is not modelled |
| `quantity` | string, optional | Free text, e.g. `"PSD, dBm/Hz"` |
| `source` | any JSON, optional | Provenance (dataset id, revision, converter version, …) |

Unknown header fields are ignored. Reader rules: masked cells are missing
whatever their stored value (writers store NaN); an unmasked value must be
finite, and in `linear` files non-negative (converted with
`10·log10(max(v, 1e-30))`); mask bytes other than 0/1, trailing bytes, a size
mismatch, or non-increasing timestamps are errors. Whole missing time steps can
be stored as fully masked rows or simply left out (timestamps need not be
regular). Internally the harness works in dB.

No adapter for a real dataset (NIST SEA-DATA or other) is included; a converter
only has to write this format.

## 2. Protocol as implemented

### 2.1 Split

Days are local calendar days (`tz_offset_minutes`). Training = the first
`train_days` days starting at the first row's day; then `gap_days` (≥ 1,
enforced) days that are neither fitted nor scored; evaluation = all remaining
days, or `eval_days` days.

A bin is evaluated only if it has at least `min_samples` valid training values;
the same bins are used for every baseline.

### 2.2 Baselines

All baselines implement one trait (`delta::baseline::Baseline`): `fit` on the
training rows, then `step` once per row from the end of training onwards, in
time order. `step` returns the per-bin location and scale **before** seeing the
row (causal) and, for online baselines, then absorbs the row. Scale is always
`max(1.4826 · MAD, min_scale_db)`; `min_scale_db` (default 0.1 dB) is a
numerical guard against zero MAD.

| Name | Location / scale |
|---|---|
| `b0-static` | Per bin: median and MAD over all valid training values |
| `b0-clutter` | **Reserved, not implemented.** VectorWarp-style stationary-clutter map; its definition is left to the pre-registration. Selecting it returns an error |
| `t1-diurnal` | Per bin × local hour-of-day × day type (weekday / Sat–Sun): median and MAD of the training values in that cell. A cell with fewer than `min_samples` values falls back to the same hour with both day types pooled, then to `b0-static`. `--t1-no-weekend` pools day types |
| `t2-recent` | Per bin: exponentially weighted median and weighted MAD of the observations in the last `t2_window_hours` (default 6 h), weight `2^(−Δt / t2_half_life_hours)` (default 2 h), lower weighted median. Warmed up on the training rows; afterwards it absorbs every row it is stepped over (gap and evaluation rows). Falls back to `b0-static` while the window has fewer than `min_samples` values. Optional `--t2-exclude-z Z`: observations with z ≥ Z are left out of the update (risk: a persistent new emitter is never absorbed) |

### 2.3 Ground truth: injected emitters

On a copy of the evaluation rows, synthetic emitters are added as **linear
power sums**: `S' = 10·log10(10^(S/10) + P)`.

- Schedule: each evaluation day is split into `inject_per_day` equal slots;
  one emitter starts at a uniformly random time inside each slot, so start
  times are spread evenly over the 24 hours. SNR levels are assigned by
  rotating the list with (slot + day index), so every SNR level covers every
  hour over a few days. Duration and bandwidth are uniform in the configured
  ranges; emitters end at local midnight at the latest; emitters on the same
  day never overlap in time and frequency.
- Shape: rectangle in time × frequency, flat power per bin.
- SNR: per bin, relative to the **local background** = median of the clean dB
  values inside the emitter's footprint. `P = background + SNR` (dB).
- Missing cells are not injected. An emitter whose footprint is more than
  `inject_max_missing` (default 0.5) missing, or contains no rows, is dropped
  and counted.
- The schedule depends only on the seed and the list of evaluation days, not on
  data values.

### 2.4 Scores and tiles

Cell score `z = (S − location) / scale` (dB). One-sided: only power increases
count as detections.

Tile = `tile_bins` adjacent bins × a `tile_minutes` time slot aligned to local
midnight (tiles never cross a day boundary, which keeps them inside one
bootstrap block). Valid cells = not missing and in an evaluated bin. Tiles with
fewer than `min_valid_frac` valid cells are skipped. Tile score = mean (default)
or max of the valid cells' z.

- **Negatives**: every valid tile of the evaluation period computed on the
  **clean** (not injected) data. Any detection there is a false alarm
  (this includes routine intermittent transmitters).
- **Positives**: tiles computed on the **injected** data in which a single
  emitter covers at least `pos_cover` (default 0.5) of the valid cells. Tiles
  touched by an emitter below that coverage are reported (`partial_injected`)
  and not used.

Each baseline is run twice from the end of training (clean and injected). For
`t2-recent` this means the injected emitters also enter its recent window, as
they would in practice. A baseline that fails to provide an estimate for a
valid cell is an error, so all baselines are scored on the same tiles.

### 2.5 Metrics

Detection rule: tile score > threshold. For a target false-alarm rate α the
threshold is the score of the first group of equal negative scores (in
descending order) that would push the false-alarm fraction above α, so the
realised FAR is ≤ α.

| Metric | Definition |
|---|---|
| Recall at fixed FAR | Fraction of positive tiles detected at the α threshold (default α ∈ {1e-3, 1e-2}) |
| Partial AUC | Area under the empirical ROC for FAR ∈ [0, `pauc_max_far`] (default 1e-2); ties form diagonal segments. Reported raw and normalised (`pauc_norm` = area / `pauc_max_far`, 1 = perfect) |
| Hourly false-alarm variance | At the α threshold: FAR in each local hour of day (hour of the tile start), then the population variance over the hours that have negatives |
| Recall by SNR | Recall at the α threshold per injected SNR level |

A Python reimplementation of these metrics on exported tile scores
(`--tiles-out`) reproduced every threshold, recall, hourly variance and
normalised pAUC of the Rust implementation exactly (max absolute difference 0)
on the four scenarios of section 5.

### 2.6 Confidence intervals: day-block bootstrap

Tiles are not independent trials (STFT overlap, a shared noise floor,
within-day correlation). Intervals are therefore computed by resampling
**evaluation days** with replacement (circular blocks of `block_days`
consecutive days, default 1), 1000 replicates by default, 95 % percentile
intervals. Every metric, including the FAR threshold, is recomputed in each
replicate. All baselines use the **same** resampled days, and the report gives
paired intervals for every baseline minus the first baseline (`differences`,
with `contains_zero`).

Implementation: a replicate is a weight per tile (how often its day was drawn);
each baseline's tiles are sorted once and every replicate is a single weighted
pass. `--bootstrap-unit tile` resamples tiles independently instead; it ignores
the dependence and exists only as a diagnostic.

Known limitation: the hourly-FAR variance is biased upwards under resampling
(duplicated days add variance), so its percentile interval can lie entirely
above the point estimate (seen in section 5). Paired differences are less
affected because the bias is shared. Multi-day dependence (slow drift) is only
captured with `block_days` > 1.

## 3. CLI

```bash
wavemanta delta-synth --out series.wmpsd [generator options]
```

```bash
wavemanta delta-eval --input series.wmpsd [--out report.json] [--tiles-out tiles.jsonl] [options]
```

`delta-eval` prints the report as one JSON line on stdout (`--out` also writes
it pretty-printed). Report sections: `split`, `injection` (emitters per hour and
per SNR, dropped counts), `tiles` (negatives, positives, partial, skipped, per
hour), `baselines` (point metrics with per-hour FARs and per-SNR recall,
intervals, baseline diagnostics such as T1 fallback counts and T2 fallback and
exclusion counts), `differences`, `config`.

| `delta-eval` option | Default |
|---|---|
| `--train-days`, `--gap-days`, `--eval-days` | 14, 1, all remaining |
| `--baselines` | `b0-static,t1-diurnal,t2-recent` (differences against the first) |
| `--min-scale-db`, `--min-samples` | 0.1, 8 |
| `--t1-no-weekend` | off (weekday/weekend split) |
| `--t2-half-life-hours`, `--t2-window-hours`, `--t2-exclude-z` | 2, 6, off |
| `--tile-bins`, `--tile-minutes`, `--tile-score` | 8, 15, mean |
| `--min-valid-frac`, `--pos-cover` | 0.5, 0.5 |
| `--inject-per-day`, `--snr-db`, `--inject-bw-bins`, `--inject-minutes`, `--inject-max-missing` | 24, `-9,-6,-3,0,3,6`, 8:16, 20:60, 0.5 |
| `--far`, `--pauc-max-far` | `0.001,0.01`, 0.01 |
| `--bootstrap`, `--block-days`, `--bootstrap-unit`, `--ci-level` | 1000, 1, day, 0.95 |
| `--seed` | 1 (injection schedule and bootstrap use separate streams) |

These defaults were chosen by the implementing agent to exercise the harness.
They are not the pre-registered protocol values.

## 4. Synthetic generator (`delta-synth`)

The generator exists to test the harness without real data. It does not claim
to reproduce a real urban spectrum. Each component uses its own random stream,
so changing one component (same seed) leaves the others' realisations unchanged.

| Component | Model | Default | Disable with |
|---|---|---|---|
| Grid | 28 days from 2026-01-05 (Monday), 5-min steps, 256 bins | | |
| Floor | −100 dB + fixed per-bin ripple U(±2 dB) | | `--ripple-db 0` |
| Slow drift | Linear, dB/day | 0.03 | `--drift-db-per-day 0` |
| Shared offsets | Per-row offset common to all bins (σ 0.3 dB), per-day offset (σ 0.3 dB) | | `--row-jitter-db 0`, `--day-jitter-db 0` |
| Measurement noise | Gaussian in dB per cell | σ 1 dB | `--noise-sd-db 0` |
| Fixed carriers | Always on, 1–4 bins, +15–30 dB | 4 | `--carriers 0` |
| Busy bands | 12–24 bins each. Floor rises by `diurnal_rise_db · a(t)`; bursty occupancy (two-state Markov, mean dwell 30 min) with stationary probability `p0 + (p1 − p0)·a(t)`, level +6–15 dB per band | 5 bands, rise 8 dB, p = 0.05 → 0.7 | `--busy-bands 0`; occupancy only: `--busy-p 0:0` |
| Activity a(t) | `((1 − s)·m_k + s·a_d(h)^k) × weekend_factor` on Sat/Sun, `a_d(h) = 0.5 − 0.5·cos(2π(h − peak + 12)/24)`, `m_k` = daily mean of `a_d^k` | s = 1, k = 1, peak 14 h, weekend factor 0.5 | daily cycle: `--diurnal-strength 0` (same mean activity); weekly: `--weekend-factor 1` |
| Intermittent transmitters | Fixed channels (1–4 bins), Poisson arrivals independent of time of day, 5–20 min, +6–20 dB. Not ground truth: they are routine variation | 8 channels, 6 bursts/day each | `--intermittent-channels 0` |
| Missing data | Whole-row gaps of 1–6 h at random positions | 4 gaps | `--missing-segments 0` |

`--diurnal-sharpness k` narrows the daily peak (k = 1 is a cosine). It was added
after the first results (section 5.3) to build a known-answer case.

## 5. Synthetic validation results

Setup (all runs): generator seed 7 (and 8–11 for the seed check), `delta-eval`
defaults, `--seed 1`; train 2026-01-05 … 01-18 (14 days), gap 1 day, evaluate
2026-01-20 … 02-01 (13 days); 256 bins evaluated; 302 emitters injected
(10 dropped: no rows or too much missing data), 38 432 negative tiles,
1 175 positive tiles (1 131 partially covered tiles excluded, 1 504 tiles
skipped for missing data). Code at commit `8dc4a21`.

In the tables: recall and pAUC as point estimate [95 % day-block interval];
hourly FAR variance at FAR 1e-2 in units of 1e-5; a `*` marks a difference
whose interval excludes 0.

### 5.1 Scenario A: strong daily cycle (pre-specified, generator defaults)

Expectation stated before running: T1 has a smaller hourly false-alarm
variance and a higher recall at fixed FAR than B0. **Not met.**

| Baseline | Recall @ FAR 1e-2 | Recall @ FAR 1e-3 | pAUC_norm | Hourly FAR var |
|---|---|---|---|---|
| b0-static | 0.234 [0.194, 0.287] | 0.058 [0.040, 0.078] | 0.157 [0.125, 0.196] | 7.01 [4.06, 11.35] |
| t1-diurnal | 0.058 [0.038, 0.077] | 0.003 [0.000, 0.008] | 0.022 [0.012, 0.035] | 9.43 [7.55, 15.96] |
| t2-recent | 0.041 [0.025, 0.052] | 0.000 [0.000, 0.000] | 0.012 [0.006, 0.018] | 13.01 [9.36, 22.16] |
| T1 − B0 | −0.176 [−0.237, −0.133] * | −0.055 [−0.077, −0.036] * | −0.135 [−0.179, −0.098] * | +2.42 [−1.82, +9.57] |
| T2 − B0 | −0.193 [−0.247, −0.154] * | −0.058 [−0.078, −0.040] * | −0.146 [−0.183, −0.115] * | +6.00 [+1.97, +12.97] * |

Recall @ FAR 1e-2 by SNR (positives per level: 199, 184, 193, 201, 187, 211):

| SNR (dB) | −9 | −6 | −3 | 0 | 3 | 6 |
|---|---|---|---|---|---|---|
| b0-static | 0.01 | 0.03 | 0.08 | 0.16 | 0.48 | 0.62 |
| t1-diurnal | 0.01 | 0.01 | 0.01 | 0.04 | 0.01 | 0.26 |
| t2-recent | 0.01 | 0.00 | 0.02 | 0.00 | 0.01 | 0.19 |

### 5.2 Scenario B: no daily cycle (pre-specified)

Same seed with `--diurnal-strength 0 --weekend-factor 1` (same mean activity,
everything else unchanged). Expectation: the T1 − B0 differences have intervals
that include 0. **Not met**: T1 is worse, and the intervals exclude 0.

| Baseline | Recall @ FAR 1e-2 | Recall @ FAR 1e-3 | pAUC_norm | Hourly FAR var |
|---|---|---|---|---|
| b0-static | 0.163 [0.123, 0.197] | 0.068 [0.045, 0.090] | 0.130 [0.097, 0.159] | 0.70 [0.75, 2.91] |
| t1-diurnal | 0.074 [0.054, 0.090] | 0.001 [0.000, 0.004] | 0.036 [0.025, 0.047] | 10.40 [7.06, 23.69] |
| t2-recent | 0.038 [0.020, 0.059] | 0.003 [0.000, 0.009] | 0.016 [0.006, 0.029] | 0.78 [1.13, 4.23] |
| T1 − B0 | −0.089 [−0.121, −0.061] * | −0.067 [−0.090, −0.044] * | −0.094 [−0.128, −0.059] * | +9.70 [+5.05, +21.37] * |
| T2 − B0 | −0.125 [−0.156, −0.095] * | −0.065 [−0.086, −0.043] * | −0.114 [−0.141, −0.085] * | +0.08 [−0.41, +2.12] |

### 5.3 Why: diagnosis on scenario A

Tile scores were exported with `--tiles-out` and each tile was classified by the
generator layout recorded in the series header (`source.busy_bands`,
`source.intermittent_channels`, `source.carriers`). Negative tiles: 16 814 quiet,
15 613 overlapping busy bands, 6 005 overlapping intermittent channels.

| Baseline | Threshold @ 1e-2 | Top 1 % negatives (384 tiles) | Busy-band z, q99 / q99.9 | Recall: quiet / busy / intermittent |
|---|---|---|---|---|
| b0-static | 3.04 | 316 busy (87 at 20–08 h), 68 intermittent | 3.45 / 6.77 | 0.32 / 0.11 / 0.30 |
| t1-diurnal | 6.89 | 384 busy (254 at 20–08 h) | 8.51 / 13.27 | 0.07 / 0.06 / 0.02 |
| t2-recent | 5.56 | 380 busy (223 at 20–08 h), 4 intermittent | 7.25 / 10.95 | 0.05 / 0.04 / 0.02 |

The busy bands combine a smooth floor rise with **bursty occupancy** whose rate
follows the activity profile. At low-activity hours the occupancy probability
is about 0.05, so T1's hour-specific median and MAD describe the unoccupied
state with a tight scale (about 1 dB: measurement noise plus shared offsets). The occasional night-time occupancy
(+6–15 dB) then produces z of 8–13, which fills the whole false-alarm budget
and raises T1's threshold from 3.0 to 6.9; injected emitters everywhere
are then missed. B0 pools day and night, so its busy-band scale is large and
busy-band activity rarely exceeds its threshold. T2 behaves like T1 for the
same reason (short window, tight scale after quiet periods).

In scenario B the same bursty occupancy is present at a constant rate. T1
estimates each bin × hour × day-type cell from 48–120 values instead of ~4 000;
the scale of a bimodal (occupied/unoccupied) cell is then noisy, the cells with
underestimated scale dominate the upper tail of z, and T1 loses recall and gains
hourly FAR variance. Pooling weekdays and weekends (`--t1-no-weekend`, more
values per cell) reduces but does not remove the gap:

| T1 without weekday/weekend split − B0 | Recall @ 1e-2 | pAUC_norm | Hourly FAR var |
|---|---|---|---|
| Scenario A | −0.154 [−0.196, −0.115] * | −0.110 [−0.148, −0.080] * | +3.37 [−0.56, +9.27] |
| Scenario B | −0.055 [−0.087, −0.030] * | −0.066 [−0.094, −0.040] * | +10.57 [+6.34, +16.86] * |

A second effect, visible in every scenario: with slow drift, the static
baselines' quiet-bin z has a median of +0.41 in the evaluation period
(≈ 0.45 dB drift over ~15 days divided by a ~1.1 dB scale); T2 tracks it (median 0.00).

### 5.4 Known-answer check (added after 5.1–5.3)

To check that the harness finds a time-aware advantage when one exists by
construction, and does not create one when it does not, occupancy was switched
off and the daily peak narrowed (`--busy-p 0:0 --diurnal-rise-db 10
--diurnal-sharpness 4`): busy-band floors rise by up to 10 dB in a few
afternoon hours. Scenario D is the same with `--diurnal-strength 0
--weekend-factor 1`. These configurations were chosen after seeing 5.1–5.3
(an earlier variant without occupancy and with the default cosine profile,
rise 8 dB, gave T1 a recall gain of +0.005 … +0.068 with intervals excluding 0
in 2 of 5 seeds, and hourly-variance differences of at most 3.7e-5. Our reading:
with a cosine profile B0's z at the daily peak stays near 1 by construction, so
B0's false alarms do not concentrate in particular hours).

| Scenario C (peaked daily cycle) | Recall @ FAR 1e-2 | Recall @ FAR 1e-3 | pAUC_norm | Hourly FAR var |
|---|---|---|---|---|
| b0-static | 0.177 [0.146, 0.214] | 0.057 [0.036, 0.077] | 0.129 [0.107, 0.156] | 31.36 [23.18, 44.18] |
| t1-diurnal | 0.431 [0.386, 0.471] | 0.072 [0.039, 0.092] | 0.239 [0.206, 0.277] | 0.43 [0.51, 2.46] |
| t2-recent | 0.304 [0.257, 0.344] | 0.018 [0.007, 0.027] | 0.153 [0.128, 0.184] | 0.76 [0.74, 3.56] |
| T1 − B0 | +0.254 [+0.221, +0.283] * | +0.015 [−0.008, +0.034] | +0.110 [+0.091, +0.132] * | −30.93 [−41.73, −22.13] * |
| T2 − B0 | +0.127 [+0.099, +0.156] * | −0.039 [−0.056, −0.023] * | +0.025 [+0.010, +0.043] * | −30.60 [−41.59, −20.63] * |

| Scenario D (same, no daily or weekly cycle) | Recall @ FAR 1e-2 | Recall @ FAR 1e-3 | pAUC_norm | Hourly FAR var |
|---|---|---|---|---|
| b0-static | 0.432 [0.387, 0.469] | 0.077 [0.056, 0.096] | 0.240 [0.210, 0.276] | 0.43 [0.52, 2.47] |
| t1-diurnal | 0.437 [0.385, 0.474] | 0.072 [0.040, 0.093] | 0.244 [0.211, 0.281] | 0.43 [0.47, 2.41] |
| t2-recent | 0.344 [0.308, 0.384] | 0.026 [0.011, 0.035] | 0.173 [0.150, 0.199] | 0.59 [0.57, 2.49] |
| T1 − B0 | +0.005 [−0.010, +0.017] | −0.005 [−0.018, +0.003] | +0.003 [−0.001, +0.009] | −0.00 [−0.36, +0.19] |
| T2 − B0 | −0.089 [−0.108, −0.060] * | −0.052 [−0.067, −0.040] * | −0.067 [−0.080, −0.055] * | +0.16 [−0.37, +0.46] |

Recall @ FAR 1e-2 by SNR in scenario C: B0 0.00 / 0.02 / 0.03 / 0.08 / 0.26 /
0.64, T1 0.01 / 0.01 / 0.09 / 0.50 / 0.95 / 0.99 (SNR −9 … 6 dB).

T2 is below B0 whenever B0 is the correct model (scenario D): its estimates
come from a few hours of data and pay the variance.

The same two configurations, scaled down (128 bins, 15-min steps, 30-min
tiles, B0 and T1, 300 replicates, seed 1 fixed before running), are the CI
tests in `crates/core/tests/delta_scenarios.rs`: in C the T1 − B0 intervals of
recall, pAUC and hourly variance must exclude 0 in T1's favour; in D they must
include 0.

### 5.5 Seed check (generator seeds 7–11)

Number of seeds (of 5) where the T1 − B0 interval excludes 0, by direction:

| Scenario | Recall @ 1e-2 | pAUC_norm | Hourly FAR var @ 1e-2 |
|---|---|---|---|
| A (defaults, daily cycle) | T1 worse in 5 | T1 worse in 5 | 0 (signs mixed, 3 of 5 positive) |
| B (defaults, no daily cycle) | T1 worse in 5 | T1 worse in 5 | T1 larger in 5 |
| C (peaked, no occupancy) | T1 better in 5 | T1 better in 5 | T1 smaller in 5 |
| D (C without daily cycle) | 0 | T1 worse in 1 (−0.009) | 0 |

The single exclusion in D is in line with 15 interval checks at the 95 % level.

### 5.6 Effect of the dependence-aware intervals

Day-block versus independent-tile (`--bootstrap-unit tile`) interval widths,
recall @ FAR 1e-2:

| | b0-static | t1-diurnal | t2-recent | T1 − B0 | T2 − B0 |
|---|---|---|---|---|---|
| Scenario A | 0.092 vs 0.052 (1.78×) | 0.039 vs 0.032 (1.21×) | 0.027 vs 0.026 (1.01×) | 0.104 vs 0.052 | 0.093 vs 0.050 |
| Scenario C | 0.068 vs 0.047 (1.45×) | 0.085 vs 0.085 (1.00×) | 0.088 vs 0.063 (1.39×) | 0.062 vs 0.078 | 0.057 vs 0.057 |

Treating tiles as independent understates single-baseline intervals by up to
~1.8× here; for paired differences the effect depends on the scenario.

### 5.7 What this says about the harness

- The harness distinguishes the cases it should (C versus D) and reproduces
  its metrics exactly in an independent implementation.
- With bursty occupancy, the T1 definition used here (hour-specific median/MAD)
  is worse than B0, whether or not the data has a daily cycle. Whether real
  long-term data behaves like scenario A/B or like C is an empirical question
  for the real-data run; the harness cannot answer it.
- Because T1 and T2 lost in A and B by the mechanism above, the pre-registration
  needs to fix the baseline definitions (scale estimator, scale floor, cell
  pooling, threshold calibration) before any real data is scored. Section 6
  lists open choices; they are proposals, not decisions.

## 6. Open choices for the pre-registration (proposals)

- Scale estimator: MAD under-represents bimodal (occupied/unoccupied) cells at
  low-activity hours. Alternatives: an upper-quantile spread (e.g. q90 − q50),
  a per-cell scale floor tied to the static scale, or an occupancy-aware model.
- `min_scale_db`, `min_samples`, T1 weekday/weekend split, T2 half-life,
  window and exclusion rule.
- Tile size, tile score (mean or max), `pos_cover`, SNR levels, emitter
  bandwidth and duration ranges, number of emitters per day.
- Primary FAR level and the primary metric (recall at fixed FAR or pAUC), and
  whether the hourly FAR variance is a primary or a secondary metric.
- `block_days` (drift makes adjacent days dependent) and the handling of the
  upward bias of the hourly-variance interval.
- The definition of `b0-clutter`.

## 7. Not implemented / limitations

- `b0-clutter` (reserved name only).
- Adapters for real datasets; DST and time-varying local offsets.
- Non-rectangular or time-varying emitters; emitters crossing midnight.
- Runtime is not a measured benchmark (no claim under
  `docs/benchmarks/CONTRACT.md`).

## 8. Reproduce

Environment: Apple M4 Pro, 24 GB RAM, macOS (Darwin 25.6), rustc 1.91.1
(`rust-toolchain.toml`), commit `8dc4a21`.

```bash
cargo build --release -p wavemanta-cli
```

```bash
B=./target/release/wavemanta
$B delta-synth --out A.wmpsd --seed 7
$B delta-synth --out B.wmpsd --seed 7 --diurnal-strength 0 --weekend-factor 1
$B delta-synth --out C.wmpsd --seed 7 --busy-p 0:0 --diurnal-rise-db 10 --diurnal-sharpness 4
$B delta-synth --out D.wmpsd --seed 7 --busy-p 0:0 --diurnal-rise-db 10 --diurnal-sharpness 4 --diurnal-strength 0 --weekend-factor 1
for s in A B C D; do $B delta-eval --input $s.wmpsd --seed 1 --out $s.json --tiles-out $s.tiles.jsonl > /dev/null; done
```

Diagnostics used above:

```bash
$B delta-eval --input A.wmpsd --seed 1 --bootstrap-unit tile --out A.tile.json > /dev/null
$B delta-eval --input A.wmpsd --seed 1 --baselines b0-static,t1-diurnal --t1-no-weekend --out A.nowk.json > /dev/null
```

Seed check: repeat the generation with `--seed 8` … `--seed 11`.
Scenario tests:

```bash
cargo test -p wavemanta-core --test delta_scenarios
```

## 9. Draft 0.3 gate (`delta-gate`): implementation and first comparison

This section covers the new `crates/core/src/delta/gate/` module, which implements the draft-0.3 pre-registration (`docs/v0.3/preregistration.md`). The 0.2 path in sections 1–8 (`delta-eval`, `delta/eval.rs`) is unchanged. The preregistration document itself was not edited. Thresholds, grids and criteria were not changed in response to any result below.

### 9.1 Scope

Implemented (with known-answer tests, section 9.3):

- Split and allocation (§3): anchor at the first local midnight, `L_ev = min(28, A−36)`, `L_tr = min(56, A−1−L_ev)`, gap of one day, rolling inner folds `K = min(3, floor((L_tr−28)/7))` (needs `L_tr ≥ 35`).
- Scores and σ estimators (§5.0–5.2): `z = (x−μ)/max(σ, 0.1 dB)`; `mad`, `q90`, `q95`, `floor` (`max(σ_mad own, σ_mad B0)`).
- Baselines (§5.3–5.5): B0-static, B0-clutter (leaky streak map per frequency tile, mask if the neighbourhood evidence reaches P), T1 (hour × weekday/weekend cells with ≥4 qualifying days, pooled-hour fallback, then B0), T2 (exponentially weighted lower quantile on a 0.05 dB Fenwick histogram, admission with exclusion when the exclusion fraction is below 0.5, warm-up of 30 admitted samples), T3-hybrid (`μ_T1 + δ`, weighted lower median of residuals).
- Grids and selection: B0 3, T1 4, T2/T3 60, B0-clutter 45 configurations, all scored on inner folds. `T*` is chosen among the temporal baselines, `S*` among B0-static, B0-clutter and the scale grid. Ties go to the first maximum; NaN ranks lowest.
- Injection (§6): one event per local hour per scored day, log-uniform duration, bandwidth in {1, 2, 4, 8} tiles, amplitude `10^(s/10)·N_ref,e`, core tiles where coverage ≥ 0.5, SNR-grid check (±5 dB shifts, at most 3 per direction).
- Primary metric M at α = 1e-3 (§7.1): τ is the smallest observed clean score whose weighted count above it is ≤ αW; M is the mean over SNR of the day-weighted event recall.
- Secondary metrics: S1 (realised FAR), S2 (hourly FAR dispersion V), S3 (training-calibrated τ, section 9.7), S4, S5 (differences to `S*`), S6, S7 (diagnostics), S8, S9, S10 (moving-block bootstrap sensitivity, section 9.7). S4, S6, S8 and S9 are described in section 9.10.
- Day-block bootstrap (§8.1): B = 10,000, stratified weekday/weekend-or-holiday (unstratified if a stratum has fewer than 5 days), same weights for all baselines, percentile 95% intervals. One RNG stream seeded `20261205` (`bootstrap.rs`), not a per-replicate seed.
- Holiday calendar: `--holidays FILE` (one YYYY-MM-DD per line) makes listed days off days, like weekends, for T1 cells, the validity rule and the bootstrap strata (§2.2).
- σ_min = max(q, 0.1 dB) with `--quant-step-db q` (§5.0); default q = 0.
- T2 and T3 re-evaluate at UTC-aligned instants `max(Δt_tile, 60 s)` and keep the value of the latest instant (§5.4, §5.4a). Earlier versions updated every frame; with 300 s frames the two are the same.
- Injection contribution per tile: `ovt · Σ overlap over valid bins / (number of valid bins in the tile)` (§6.1). An earlier version divided by the overlapped valid bins only, so a 1/16 overlap contributed about 1 (fixed; test `partial_tile_coverage_is_diluted_by_all_valid_bins_of_the_tile`).
- Inner-fold failure: a fold with no valid validation day, or a configuration with a NaN M on a fold, gives NOT EVALUABLE instead of a selection (§3).
- Decision (§8.2): PASS if `L > 0` and `Δ̂ ≥ 0.05`; KILL if `U < 0.05`; otherwise INCONCLUSIVE; NOT EVALUABLE on the §2.1/§3 checks.

Not implemented (reported in the JSON `not_implemented` field, 7 entries; S4, S6, S8 and S9 were removed from the list when section 9.10 was added):

- §8.3 replication after INCONCLUSIVE.
- §0 freeze procedure, sha256 records and harness blinding (P5).
- §4 time groups with n_t > 1 (not needed: the frame period here is 300 s).
- §2.1 real-dataset eligibility checks, §2.3 band and site selection (single synthetic site).

### 9.2 Interpretation list

These are my readings where the draft leaves room. Each one can change the numbers.

1. **Inner fold count.** `K = min(3, floor((L_tr−28)/7))`, with `L_tr ≥ 35`. An earlier version used `(L_tr−27)/7` and a threshold of 34; that was an off-by-one error, corrected before any run.
2. **Inner fold windows.** For fold m, the validation window is `[L_tr−7m, L_tr−7m+7)` and the fit window is `[0, L_tr−7m−1)`. Outer evaluation starts after the gap day.
3. **Valid day.** A local day is valid when at least 80% of its tiles are valid (`VALID_DAY_FRACTION = 0.8`, preregistration Section 2.4). A tile is valid when at least 50% of its native cells are finite (Section 2.4). y is the mean of linear power over valid cells, and x = 10·log10(y). An earlier version of this text said "50%" for the day rule; that was wrong and the code and the preregistration both use 80%.
4. **Tile grid.** `n_f = 16` when `N_bins ≥ 512`, else `max(1, floor(N/32))`. The 256-bin scenarios therefore use 32 tiles of 8 bins.
5. **Floor.** `floor = max(σ_mad own, σ_mad B0)`, where σ_mad B0 is the B0-static estimate on the same fit window.
6. **Cell validity for T1.** A cell is an hour × weekday/weekend pair, and a day qualifies for an hour when it has ≥ 50% valid frames in that hour. Cells with fewer than 4 qualifying days fall back to the pooled hour, then to B0.
7. **T2 exclusion.** Samples with z ≥ τ_excl are excluded from the histogram only while the exclusion fraction is below 0.5. Above that, all samples are admitted.
8. **T3 location.** μ = μ_T1 + δ, where δ is the weighted lower median of residuals `x − μ_T1` over the samples admitted before the latest re-evaluation instant (online, like T2; §5.4a). It is not fitted on the fit window. σ is σ_T1 under its own scale.
9. **B0-clutter neighbourhood.** Tile j uses neighbours j−1, j, j+1, the learning threshold is `z0 ≥ τ_learn`, and P = clamp(round(P_time/Δt), 2, 65535). Masked tiles get z = −∞ but stay in the denominator.
10. **Injection tile contribution.** A tile's contribution is `ovt · Σ_{valid bins} ovf / n_valid(tile)`, where `n_valid(tile)` counts all valid bins of the tile. An event is dropped when fewer than 50% of its core tiles are valid or its start day is invalid.
11. **Metric tie handling.** τ is an observed clean score. Weighted counts use the day weights from the bootstrap draw.
12. **S10 block lengths.** Section 8.1 fixes them: 3-day moving blocks always, and 7-day blocks when `L_ev ≥ 28`. Both are reported.
13. **S3 calibration.** S3 takes the configuration selected in inner folds, fits it on the first inner fold's fit window, and sets τ from the clean scores of that fold's validation days at α = 1e-3. The threshold is then applied unchanged to the evaluation window. I read "training calibration" this way; the draft's wording on this point is not explicit.
14. **Null-control tolerance.** The null control asserts |Δ̂| < δ_min/5 and not PASS. The first version also required the CI to contain 0; that was my expectation, not the request, and it failed on the small grid (section 9.5).
15. **Synthetic data.** All numbers in 9.4 to 9.8 use `delta-synth` output with the stated flags. Real data are used only in section 10, in a separate run.

### 9.3 Known-answer tests

Unit tests (`cargo test -p wavemanta-core --lib gate::`, 37 tests) and integration tests (`crates/core/tests/gate_protocol.rs`). Main known-answer cases:

- Estimators on 1..10: μ = 5, mad = 2·1.4826, q90 = 9, q95 = 10 (`baselines`).
- Clutter learn/mask/decay on hand-computed frames: masked for k = 2..11, unmasked at k = 12 with L = 4 (`baselines`).
- Quantile definition against brute force, rescaling and grid round-trip (`quant`).
- Allocation for A = 50, 64, ≥85; inner-fold count and positions for L_tr = 35, 40, 56 (`window`).
- Tile means, a missing row, half-valid groups, N_ref lower median (`grid`).
- Injected tile equals `10·log10(1 + 10^(s/10)·N_ref,e)` for a fully covered tile; invalid-day drop (`schedule`).
- τ = 990 for 0..999 at α = 0.01; ties [1, 1, 1, 2] give 2; weights give 90 and 190; event recall 0.5 and 1.0 give M = 0.75 (`scoring`).
- `point_at` with τ = 2.5 on 0..4 gives FAR = 0.4, and matches `point` at the same threshold (`scoring`).
- Stratified counts (7 weekday, 5 weekend), small-stratum fallback, percentile intervals, moving-block weights (b = n gives all ones; sums equal n) (`bootstrap`).
- Decision table: PASS for (0.06, 0.02, 0.09); INCONCLUSIVE for (0.06, −0.01, 0.09) (`protocol`).
- Integration: 30 days gives NOT EVALUABLE; a 64-day allocation and inner-fold check; B0-static on N(0, 1) dB noise with injections gives FAR ≤ α, recall at 20 dB above 0.9, recall at −10 dB below 0.3, monotone recall (`gate_protocol`).
- Controls (release only, `--ignored`): null and positive, described in section 9.5.

### 9.4 Comparison: scenarios A–D, seeds 7–11 (current code, commit c833aac)

Rerun after the review fixes (contribution denominator, inner-fold NOT EVALUABLE, hour-pool copy, σ floor, T2/T3 re-evaluation instants, pairwise output). Same flags as 9.9, `delta-gate` with α = 1e-3 and 10,000 replicates. Mean M over seeds 7–11, range in parentheses. Δ̂ is listed per seed with its 95% day-block interval.

| scenario | outcome | M B0-static | M T1-diurnal | M T2-recent | M T3-hybrid | M B0-clutter | Δ̂ per seed (T* − S*) |
|---|---|---|---|---|---|---|---|
| A | KILL ×5 | 0.319 (0.282–0.349) | 0.180 (0.142–0.197) | 0.165 (0.145–0.188) | 0.177 (0.141–0.193) | 0.170 (0.132–0.217) | −0.109 [−0.122, −0.094]; −0.182 [−0.192, −0.165]; −0.158 [−0.174, −0.138]; −0.122 [−0.137, −0.104]; −0.128 [−0.137, −0.117] |
| B | KILL ×5 | 0.337 (0.293–0.366) | 0.238 (0.213–0.262) | 0.166 (0.141–0.189) | 0.235 (0.213–0.258) | 0.183 (0.148–0.235) | −0.060 [−0.076, −0.040]; −0.075 [−0.096, −0.056]; −0.116 [−0.144, −0.098]; −0.108 [−0.134, −0.087]; −0.132 [−0.145, −0.109] |
| C | KILL ×5 | 0.324 (0.281–0.345) | 0.288 (0.243–0.317) | 0.165 (0.135–0.204) | 0.282 (0.235–0.307) | 0.172 (0.131–0.226) | −0.010 [−0.025, +0.004]; −0.023 [−0.048, −0.005]; −0.044 [−0.076, −0.022]; −0.013 [−0.051, +0.014]; −0.091 [−0.107, −0.080] |
| D | KILL ×5 | 0.453 (0.422–0.489) | 0.298 (0.248–0.331) | 0.215 (0.195–0.232) | 0.292 (0.243–0.321) | 0.188 (0.169–0.213) | −0.156 [−0.167, −0.142]; −0.165 [−0.206, −0.135]; −0.144 [−0.177, −0.121]; −0.134 [−0.169, −0.108]; −0.175 [−0.186, −0.158] |

T* is T1-diurnal in 19 of 20 runs (T3-hybrid once, A seed 7), and S* is B0-static in all 20. Pairwise T* − B0-clutter (§8.1): positive in A seeds 7 and 9 (+0.027, +0.060) and negative in the other three; mixed in B (+0.083 to −0.022); positive in all five C seeds (+0.017 to +0.170) and all five D seeds (+0.035 to +0.145). The T* − B0-static difference is the Δ̂ shown above. No run reaches PASS.

Changes from the earlier table (§9.4a): D seed 7 gives Δ̂ = −0.156 now against −0.149 before, and the B0-static M values moved as well. The fixed code is the reference; do not compare against §9.4a.

### 9.4a Superseded values (defective code, before the review fixes)

The table below was produced before commit c833aac. It is kept for the record only. Its numbers are wrong: the injection denominator bug inflated partial-tile contributions, and the other fixes change several baselines. Do not cite it.


Settings: `delta-synth --days 64` with the seed, 256 bins, 300 s frames, 32 tiles, `delta-gate` with α = 1e-3 and 10,000 replicates, release build. Scenario flags are given in the reproduce block (9.9). Intervals are the 95% day-block percentile intervals. Mean M over the five seeds, with the range in parentheses.

| scenario | outcome (5 seeds) | M B0-static | M T1-diurnal | M T2-recent | M T3-hybrid | M B0-clutter | Δ̂ range (CI low; CI high) |
|---|---|---|---|---|---|---|---|
| A | KILL ×5 | 0.325 (0.285–0.352) | 0.188 (0.146–0.207) | 0.170 (0.153–0.193) | 0.184 (0.145–0.202) | 0.159 (0.115–0.209) | −0.188 to −0.106 (−0.198; −0.086) |
| B | KILL ×5 | 0.343 (0.298–0.370) | 0.246 (0.218–0.270) | 0.171 (0.153–0.194) | 0.244 (0.218–0.268) | 0.173 (0.132–0.228) | −0.137 to −0.057 (−0.147; −0.033) |
| C | KILL ×5 | 0.331 (0.285–0.347) | 0.299 (0.257–0.327) | 0.178 (0.150–0.214) | 0.294 (0.248–0.316) | 0.159 (0.113–0.213) | −0.095 to −0.003 (−0.113; +0.021) |
| D | KILL ×5 | 0.459 (0.426–0.501) | 0.309 (0.260–0.340) | 0.230 (0.216–0.238) | 0.304 (0.255–0.331) | 0.168 (0.143–0.194) | −0.167 to −0.132 (−0.205; −0.102) |

Configurations selected in inner folds and per-seed `T* − S*`:

| scenario | T* chosen (by seed) | S* chosen | per-seed Δ̂ [CI 95%] |
|---|---|---|---|
| A | T3-hybrid ×2, T1-diurnal ×3 | B0-static q95 ×5 | s7 −0.106 [−0.123, −0.086]; s8 −0.188 [−0.198, −0.168]; s9 −0.154 [−0.173, −0.131]; s10 −0.120 [−0.137, −0.105]; s11 −0.126 [−0.136, −0.116] |
| B | T1-diurnal ×4, T3-hybrid ×1 | B0-static q95 ×5 | s7 −0.057 [−0.075, −0.033]; s8 −0.076 [−0.095, −0.060]; s9 −0.110 [−0.137, −0.095]; s10 −0.111 [−0.138, −0.086]; s11 −0.137 [−0.147, −0.112] |
| C | T1-diurnal ×4, T3-hybrid ×1 | B0-static q95 ×5 | s7 −0.003 [−0.017, +0.010]; s8 −0.028 [−0.046, −0.011]; s9 −0.034 [−0.065, −0.018]; s10 −0.010 [−0.050, +0.021]; s11 −0.095 [−0.113, −0.079] |
| D | T1-diurnal ×5 | B0-static q95 ×5 | s7 −0.149 [−0.160, −0.138]; s8 −0.167 [−0.205, −0.136]; s9 −0.135 [−0.166, −0.117]; s10 −0.132 [−0.170, −0.102]; s11 −0.166 [−0.181, −0.148] |

Result, stated plainly: **none of the 20 scenario runs gives PASS.** Every run is KILL, because the upper interval bound is below δ_min = 0.05. In scenario C, two seeds have intervals that include 0, but the decision rule still returns KILL.

In all four scenarios, `S*` is B0-static with q95 (every seed), and B0 q95 has a higher five-seed mean M than every temporal baseline. That holds even in A and C, which have a daily cycle: at α = 1e-3 in this generator, the temporal baselines do not beat B0 on M. I have not diagnosed the cause. Section 9.5 shows the positive control does reach PASS, so the decision rule is not stuck at KILL; section 9.6 diagnoses the D gap.

S10 (moving-block bootstrap, blocks 3 and 7 days): the outcome is the same as the primary stratified bootstrap in all 20 runs × 2 block lengths (0 changes).

### 9.5 Controls: expectations recorded before the run

Expectations were written down before the runs. Results follow.

| control | expectation (written first) | result | met? |
|---|---|---|---|
| Null N: no diurnal cycle, no intermittent channels, no occupancy, no drift (seed 7, 256 bins, 64 days) | |Δ̂| far below δ_min; not PASS (the CI may or may not contain 0) | Δ̂ = −0.0009, CI [−0.0027, +0.0007], KILL | yes |
| Null N, small grid (128 bins, 15 min, integration test) | same | Δ̂ = −0.0035, CI [−0.0064, −0.0004], KILL | yes, but the CI excludes 0 |
| Positive P: sharp daily level change only (+10 dB, sharpness 4), no intermittent channels, occupancy or drift (seed 7, 256 bins, 64 days) | PASS | Δ̂ = +0.127, CI [+0.121, +0.136], PASS (T* T3-hybrid H = 48 h, S* B0-static mad) | yes |
| Positive P, small grid (integration test) | PASS | PASS | yes |

Notes on the controls:

- My first null assertion required the CI to contain 0. The small-grid run excluded 0 slightly, and the test failed. I did not change the gate. I changed the test to the criterion the request actually specified (|Δ̂| well below δ_min, not PASS), and recorded the failed version here.
- The controls were run on one seed (7). They are not a sweep.
- The positive control shows that the decision path can return PASS with this generator. The scenario results in 9.4 are therefore not a fault in the rule.

### 9.6 Diagnosis of the D gap

Two facts about the generator, both checked in `crates/core/src/delta/synth.rs`:

- **D has no daily cycle at all.** With `diurnal_strength = 0`, `activity()` is constant. The busy-band rise is `diurnal_rise_db · activity`, so it is constant too. D is therefore "constant busy-band offset plus intermittent channels", not "sharp daily rise plus intermittent channels". My earlier description of D as including a daily rise was wrong. I kept the scenario flags as they were in the sweep and did not edit the scenario.
- **D and D0 are a paired comparison.** Each generator component draws from its own RNG stream, and the burst stream is consumed only per channel. Switching `--intermittent-channels` off therefore leaves the noise, occupancy and missing-row draws identical.

Paired comparison on seed 7 (same grid, same flags except the intermittent switch):

| run | intermittent channels | T* | S* | Δ̂ [CI] | M B0-static | M T1-diurnal | gap (B0 − T1) |
|---|---|---|---|---|---|---|---|
| D_s7 | 8 channels, default rate 6/day | T1 q95 | B0 q95 | −0.149 [−0.160, −0.138] | 0.438 | 0.289 | +0.149 |
| D0_s7 | off | T1 floor | B0 q95 | −0.013 [−0.020, +0.0005] | 0.656 | 0.644 | +0.012 |

Removing the intermittent channels removes about 91% of the Δ̂ gap (−0.149 → −0.013). The reading that intermittent channels account for most of D's gap is supported. One caveat: `T*` also changes from T1 q95 to T1 floor between the two runs, so part of the Δ̂ change comes from the selected scale and not only the gap in M.

Dose check (added to test the mechanism, not in the request). Per-channel duty ≈ rate × 12.5 min / 1440 min. Expectation, written before the runs: if the q95 tail is the mechanism, the B0 − T1 gap should be near zero at about 1% duty, largest near the 5% quantile boundary, and smaller again near 21%.

| rate/day per channel | duty | M B0-static | M T1-diurnal | gap (B0 − T1) | Δ̂ [CI] | outcome |
|---|---|---|---|---|---|---|
| 1.5 | ≈ 1.3% | 0.278 | 0.296 | −0.018 | +0.012 [−0.028, +0.023] | KILL |
| 6 (D) | ≈ 5.2% | 0.438 | 0.289 | +0.149 | −0.149 [−0.160, −0.138] | KILL |
| 24 | ≈ 20.8% | 0.502 | 0.477 | +0.025 | −0.003 [−0.012, +0.004] | KILL |

The prediction matched qualitatively: the gap is about zero at 1%, peaks near 5%, and shrinks at 21%. Two cautions:

- B0 itself is not monotone in duty (M 0.278 → 0.438 → 0.502), so the gap reflects both baselines moving.
- Only seed 7 was run for this check.

Status of the hypothesis: the data are consistent with "T1's per-cell q95 is unstable when bursts make up about 5% of samples", but I have not isolated the mechanism. The likely candidate is per-cell sample size combined with a burst share sitting at the q95 boundary. A direct test would need either a per-cell sample-size manipulation or a change to the method, and neither was run here.

### 9.7 S3 and S10

- **S3 (training-calibrated τ).** The τ fixed on the first inner fold's validation days gives an evaluation FAR above α = 1e-3 in 61 of the 100 (baseline, run) pairs. The worst cases: D0 seed 7, B0-static at 0.016; A seed 8, B0-static at 0.0049. Realised FAR under the oracle threshold stays near α (primary metric M). So the deployable calibration does not hold the FAR target at this sample size. I have not verified the cause; the likely one is that a validation window of about 7 days gives too few clean samples to resolve a tail at 1e-3.
- **S10 (moving-block bootstrap).** Block 3 and block 7 give the same decision as the primary stratified bootstrap in all 20 runs (0 changes). The intervals are slightly wider with block 3 in most runs.

### 9.8 Runtime

Measured on this Mac (macOS 25.6, release build, `delta-gate`, 10,000 replicates, internal threads):

- Per run (stage timings from the JSON): grid 0.02 s, SNR-grid check 0.04 s, tuning 19 s (172 configurations), evaluation scoring 6.6 s, bootstrap 1.6 s; total 31–43 s (mean ≈ 38 s).
- Full sweep: 20 scenario runs took 12 min 45 s wall time in the foreground, including `delta-synth`. Three control runs took about 1 min 50 s.
- Debug-build tests: the gate unit tests run in under a second. The release-only control tests take about 20 s.

### 9.9 Reproduce

```bash
cargo build --release -p wavemanta-cli
B=target/release/wavemanta
# scenario flags (section 4):
#   A: none
#   B: --diurnal-strength 0 --weekend-factor 1
#   C: --busy-p 0:0 --diurnal-rise-db 10 --diurnal-sharpness 4
#   D: C flags + --diurnal-strength 0 --weekend-factor 1
$B delta-synth --out D_s7.wmpsd --seed 7 --days 64 --busy-p 0:0 --diurnal-rise-db 10 --diurnal-sharpness 4 --diurnal-strength 0 --weekend-factor 1
$B delta-gate --input D_s7.wmpsd --out D_s7.json
# controls (release only):
cargo test --release -p wavemanta-core --test gate_protocol -- --ignored
```

### 9.10 Secondary metrics S4, S6, S8 and S9

These four metrics are computed in the evaluation stage (`eval_core`, so the one-shot run and `delta-evaluate` produce identical values) by `crates/core/src/delta/gate/secondary.rs`. They read only the evaluation-window scores and bootstrap replicates that the primary metric already uses. They have no decision power: the outcome (Section 8.2), the tuning record, the schedules, the freeze record and `input_fingerprint` are unchanged, and nothing computed here flows back into tuning, selection or threshold learning. The existing keys of `evaluation` keep their values; four keys are added.

Output keys (all under `evaluation`):

- `S4_M_at_other_alpha`: a list with one entry for `alpha = 1e-4` and one for `alpha = 1e-2`, each with `baselines`: `baseline`, `method`, `tau`, `far_realised`, `far_realised_flag`, `M` for the five selected baselines.
- `S6_exploratory_breakdowns`: `snr_db`, `tile_class_cuts` (`N_ref_linear`, `B0_static_sigma_db`, `B0_static_sigma_scale`), `ratio_bin_edges_db`, `events_per_snr_total`, and `dimensions`, a list of four (`N_ref_tertile`, `B0_static_sigma_tertile`, `local_hour_of_event_start`, `pre_injection_power_over_N_ref`). Each dimension lists `classes` with `class`, `n_events_per_snr`, `defined`, `frequency_tiles` (tertile dimensions only) and `baselines`: `baseline`, `R_by_snr` (one value per SNR level), `M_class` (mean of the `R_by_snr`).
- `S8_b0_clutter_literal_constants`: `method`, `P_tile_frames` (60), `P_wall_clock_s`, `L` (4), `tau_learn`, `base_scale`, `M`, `M_ci95`, `tau`, `far_realised`, `b0_clutter_masked_share`, `selected_b0_clutter`, `selected_b0_clutter_M`, `M_minus_selected_b0_clutter` (`point`, `ci95`, `n_used`), `identical_to_selected_configuration`.
- `S9_evaluation_window_maximum`: `difference`, `ci95`, `n_used`, `M_T_star`, `M_B0_static`, `M_B0_clutter`, `comparator_at_point_estimate`, `decision_power` (`"none"`).

Interpretation list (readings where the draft leaves room; each can change the numbers):

1. **S4 thresholds.** For each α, `τ_b(α)` is searched again over the same clean-run scores (the primary-metric rule of Section 7.1), so a larger α gives a threshold that is not higher and an `M` that does not fall. The two α values are fixed and do not follow `--alpha`. Only the five selected baselines are reported, as point estimates on the full evaluation window; the draft asks for no interval for S4. The `far_realised_flag` uses the Section 7.1 rule (below 0.5 α) at the α of the row.
2. **S8 configuration.** The scale estimator and `τ_learn` are those of the selected B0-clutter configuration (the scale is the one selected for B0-static, Section 5.2); `P = 60` tile-frames and `L = 4` replace the tuned `P_time` and `L`. `P` enters through `p_time_s = 60 · Δt_tile`, which `clutter_p` turns back into exactly 60 (test `literal_clutter_gives_p_60_frames_and_l_4_for_any_frame_period`). With a long tile-frame, 60 tile-frames are a long time (`P_wall_clock_s`); the draft says tile-frames, so no conversion to VectorWarp's 30 s is made.
3. **S8 run and interval.** It runs like every evaluated baseline: static part fitted on the full training window, map empty at training day 0, `τ(α)` from its own clean run. Its `M` interval comes from a sixth column of the same bootstrap resamples (the first five columns are unaffected because the resample draw does not depend on the baselines). It takes no part in `T*`, `S*` or the decision.
4. **S9 comparator.** The maximum is over the selected B0-static and the selected B0-clutter (the two candidates of `S*`), not over `S*` itself. It is taken inside each bootstrap replicate; the point estimate uses the full window. If either `M` is undefined in a replicate, that replicate is excluded from the interval.
5. **S6 event tile value.** An event is placed in a class by the lower median of the per-tile value (`N_ref(j)` or B0-static `σ_j`) over the distinct frequency tiles that hold its valid core tiles (the `N_ref,e` rule of Section 6.1, restricted to valid core tiles). In channelized data (J = 3) an event occupies one channel, so the value is that channel's.
6. **S6 tertiles.** Cut points are the lower 1/3 and 2/3 quantiles of the per-tile values over all J frequency tiles from the training window: low is value ≤ first cut, middle is ≤ second cut, high is above. With J = 3 and distinct values each class is one channel. Tied values fall into the lower class and can leave a class empty.
7. **S6 `σ_j`.** The raw B0-static `σ_j` of the selected scale estimator on the full training window, before the `σ_min` floor.
8. **S6 hour.** The local civil hour of the event's start `t0` (zone and DST aware). On a DST day this can differ from the elapsed-hour slot used to draw the event in Section 6.2.
9. **S6 pre-injection ratio.** For each valid core tile the clean tile power `y[k, j]` is divided by `N_ref(j)`; the event value is the lower median of these ratios, in dB. "Pre-injection" is read as the clean series at the event's own tile-frames, not an earlier period. The draft gives no classes, so fixed bins are used: below −3 dB, −3 to 0, 0 to 3, 3 dB and above (`RATIO_EDGES_DB`).
10. **S6 recall.** `r_e` is taken at each baseline's primary threshold `τ_b(α)`; `R_b(s)` of a class is the mean of `r_e` over the class's events at SNR `s`, seeds pooled, weights 1. No intervals (exploratory). A class without events reports `null` values and `defined = false`; `M_class` is `null` if any level is undefined. The class sizes weighted by `R_by_snr` recompose the primary `R_b(s)` (checked in the tests).
11. **S6 event order.** Scored events carry no identifier, so classes are attached by reproducing the order of `score_method` (seed, SNR, schedule event). The code checks SNR index and core-tile count of every event. If they disagree, S6 is reported as `{"defined": false, "error": …}` and the evaluation goes on: an exploratory metric must not block the primary result of a run that is made once (`s6_or_undefined`, test `s6_failure_is_reported_as_undefined_and_does_not_stop_the_evaluation`).

Tests: `secondary::tests` (`s4_hand_computed_values_and_monotone_in_alpha`, `s9_takes_the_maximum_inside_each_replicate`, `tertiles_are_one_channel_each_when_j_is_three`, `ratio_bins_follow_the_db_edges`, `class_recall_hand_computed_with_an_empty_class`, `channelized_tertiles_are_one_channel_each_and_hour_is_the_local_start_hour`, `ratio_class_uses_the_pre_injection_power_against_n_ref`), `baselines::tests::literal_clutter_gives_p_60_frames_and_l_4_for_any_frame_period`, and in `gate_protocol`: `s8_literal_clutter_runs_with_p_60_frames_and_l_4`, `s4_m_does_not_fall_when_alpha_grows_and_matches_the_primary_at_1e_3`, `s6_classes_partition_the_events_and_recompose_the_recall`. The ignored `two_stage_run_reproduces_the_one_shot_evaluation` also checks the four keys against the primary values in both reports.

## 10. Channelized data: NIST `mds2-2553` adapter (draft 0.4, Section 4.1)

Status: the adapter has run on the real archive `datasets/raw/nist-mds2-2553/time-series/00.tar.gz` (sha256 confirmed by the peer session). Only time and frequency were read for values after the cutoff; power was read only before 2020-09-29 (local). The gate has **not** produced a result on real data. Section 10.6 explains why.

### 10.6 Real-file run (site 00), and what it showed

- **Format as observed** (replaces the README assumptions of 10.2): header `Time,Frequency,Sweep,…`; frequency at 3 significant figures (2412 → "2.41e+03" = 2410, 2437 → "2.44e+03", 2462 → "2.46e+03"); time `YYYY-MM-DD HH:MM:SS.ffffff` (microseconds, truncated to ms); 119 members, all CSV, not in date order; the archive covers 2020-06-10 to 2020-10-25 (138 days), not only the 63-day window of DATA-FILL. Channel matching accepts the centre within 0.5 MHz or its 3-significant-figure form within 0.5 MHz.
- **Full archive** (`--value-cutoff-date 2020-09-29`, no window): 20,623,932 data rows; 982,092 visits on each of the three channels (matches the peer's reference); interval median 9.653 s and p99 18.259 s (peer: 9.65 s and 18.26 s); Δt_tile = 20 s; 0 ambiguous, 0 nonexistent local times. Wall time 169 s.
- **63-day window** (`--start-date 2020-08-24 --end-date 2020-10-25`, cutoff 2020-09-29): 1,282,930 rows outside the window dropped without reading power; 554,449 / 554,449 / 554,448 visits per channel; interval median 9.800 s, p99 18.289 s; Δt_tile = 20 s; 272,160 frames.
- **Gate on the 63-day file**: `NOT EVALUABLE`, reason "evaluation window has 0 valid days". The evaluation window 2020-09-29..10-25 is after the cutoff, so its tiles are empty. The gate therefore stops before tuning. Tuning on the training window alone is the step the freeze needs, and the gate has no mode for it. This is a proposal for the project owner (section 10.7).
- **Discarded run (not reported as a result).** Before the window option existed, the gate was run on the full 138-day file with the default allocation. Its automatic windows put the evaluation on 2020-08-06..09-03, which the DATA-FILL does not designate, so the gate read power values there. It returned PASS. That output is kept under `scratchpad/nist/discarded/` and is not a result. The cause was a missing window in the adapter, now fixed.

### 10.7 Open items

- Real-data tuning and freeze are run by the project owner on main after merge (this branch has no real-data run for the stage split).
- Holiday list: `docs/v0.3/calendar/us-federal-holidays-2020.txt` (two dates).
- Items 10.3 (resolved) and the stage split (10.8) are done.


### 10.1 What is implemented

- `delta::tz` (`America/Denver`): local to UTC with the US rule (since 2007). Ambiguous local times (repeated hour at the end of daylight saving time) and nonexistent local times (spring gap) are reported as `Ambiguous` / `Nonexistent`. The adapter drops those rows (Section 2.2).
- `delta::adapt_nist` (CLI `delta-adapt-nist`): reads the daily CSV files as one concatenated stream (`bsdtar -xOzf 00.tar.gz | wavemanta delta-adapt-nist --input - ...`). Nothing is unpacked to disk.
  - Visit = one row on a target channel. Visit power = mean of its valid positive linear samples (mW). Empty, non-positive and non-finite cells are ignored and counted.
  - Δt_tile (Section 4.1): the 99 % quantile of consecutive same-channel visit intervals, ignoring intervals above 5 min, using the nearest-rank rule `ceil(0.99·n)`, rounded up to a multiple of 10 s. Δt_tile must divide one day.
  - Frame k = the UTC-aligned window `[k·Δt, (k+1)·Δt)`. A channel's frame value is the mean of its visit powers in the window, stored as dBm. A frame without a visit is missing. A visit with no valid cell is not counted as a visit, so a tile is valid only when it has at least one visit with a valid power (Section 4.1: "at least one visit" read as a visit with a value).
- **Value read cutoff (Section 0, freeze), required.** `--value-cutoff-date YYYY-MM-DD` is mandatory. A row whose local date is on or after the cutoff is parsed for local time and frequency only. Its power fields are counted as skipped and never read. Tiles from those rows are missing in the output. Test: `cutoff_does_not_parse_power_fields_and_blanks_those_tiles`.
- Output `.wmpsd` has `source.kind = "channelized"` and `source.tz = "America/Denver"`. A sidecar `<out>.adapter.json` records all counts and the cutoff date.
- `delta-gate` reads the channelized flag and the time zone from `source`. Grid changes made for this:
  - Local days are variable-length (23, 24 or 25 hours). A day is a frame range starting at a local midnight, and a day is complete only when its whole span lies inside the data.
  - Channelized grids use one bin per tile (`n_f = 1`).
  - Events for channelized data occupy one channel (Section 4.1): channel drawn uniformly, no bandwidth draw and no guard band. The no-overlap rule applies within a channel, enlarged by one frame in time, and redraws the channel up to 100 times.
  - B0-clutter neighbourhood is `{j}` for channelized grids (`clutter_mask(..., channelized = true)`).
- Regression: for fixed-offset grids the schedule and day structure are unchanged. Re-running `delta-gate` on the stored D_s7 input reproduces the stored report exactly (outcome, T\*, S\*, Δ̂, every M, drop counts).

### 10.2 README format: assumptions (not verified against the real file)

The README of `mds2-2553` was not part of this change. These assumptions follow the request and the dataset description in `docs/data/long-term-rf-candidates.md` (dwell 105 ms per channel, one sweep over all channels longer than 6 s, 0.5 ms power bins, CSV in `tar.gz`). Each one has to be checked against the README before a real run.

1. Each daily CSV starts with a header line whose first three names are exactly `Local time`, `Frequency MHz`, `Sweep number`. Further columns are time-interval mean powers in linear mW. Headers are repeated per file and must have the same column count.
2. `Local time` is `YYYY-MM-DD HH:MM:SS` with an optional fraction of seconds, in local time at site 00 (America/Denver). It is the start of the visit (dwell).
3. Power cells are linear mW. A visit's power is the mean of its valid cells. Zero or negative cells are treated as missing, not as zero.
4. A row is one visit on one channel. A channel is identified by `Frequency MHz` within 0.001 MHz of a centre frequency. The target centres are 2412, 2437 and 2462 MHz, which have uniform spacing (25 MHz), as the grid requires. Each channel is 4 MHz wide, but the grid uses a 25 MHz spacing only to place channels.
5. The concatenated stream contains only the CSV members of the archive, in archive order. `bsdtar -xOzf` produces that stream. A non-CSV member would fail the header check.
6. The `Sweep number` column is not used.

### 10.3 Tile-level injection: resolved

Section 4.1 says an event's power is added to **each visit** that starts inside `[t0, t0+D)`. The adapter writes tile-frame means, so visit times are not in the grid, and the implementation adds `P · overlap_fraction` (share of the tile window covered by the event). The project owner's decision is now recorded in preregistration §4.1, which was revised to a tile-power basis. The implementation matches the revised text. Status: **resolved**.

### 10.4 Tests and sanity runs

- Unit tests (`delta::tz`, 6): nth-Sunday dates, offsets before and after the 2020 transitions, nonexistent 02:30 on 2020-03-08, repeated 01:30 on 2020-11-01.
- Unit tests (`delta::adapt_nist`, 8): time parsing; visit means and missing frames (known answer); cutoff behaviour; bad power before the cutoff is an error with its line number; DST drops; other frequencies skipped; Δt rounding up (12.5 s to 20 s); intervals above 5 min ignored.
- Grid and schedule (`gate::grid`, `gate::schedule`, `gate::baselines`): Denver days of 24/24/25/24 hours over 2020-10-30 to 11-03; day starts on local midnight; channelized events occupy one channel and do not overlap within it; injection touches only the event channel; clutter neighbour is `{j}`.
- Sanity run (synthetic stream from a generator kept outside the repo; 64 days from 2020-10-01, which spans the DST end; four channels, 6.5 s sweeps, 2 % missing visits, 1 % empty cells): 3,334,395 rows, Δt_tile = 20 s (the 99 % interval is 13 s because of the missing visits, so Δt follows the data), 1,626 target rows dropped as repeated-hour times. `delta-gate`: PASS, Δ̂ = +0.104 [+0.098, +0.108]. **This is a synthetic input with a daytime level step. It says nothing about the NIST data.**
- Freeze check (same stream, cutoff 2020-11-14): 781,533 visits after the cutoff, 3,126,132 power fields skipped (4 per visit), and `delta-gate` reports NOT EVALUABLE, because the evaluation days have no values. That result is a side effect of the missing values, not a freeze guard. The protocol's freeze procedure (Section 0.2: tuning record, schedule sha256, freeze entry) is not implemented in this change.

### 10.5 Open items

- The sha256 check of the raw archive and the README comparison (10.2) before any real read.
- The deviation in 10.3 is resolved (preregistration §4.1 revised).
- The adapter keeps all visits in memory (about 3.3 M rows for 64 days on four channels). A full two-year run needs a streaming pass or a per-day flush.
- Freeze procedure: implemented as the stage split in 10.8.
- The synthetic sanity PASS is not evidence for H1.

### 10.8 Stage split: tuning, freeze, evaluation (preregistration §0 item 7)

- `delta-tune --input F --prereg P --out-dir D`: tuning stage. Reads the training and gap windows only. It refuses (`REJECT: tuning stage found a valid evaluation value …`) when any evaluation-window frame has a valid value. It writes `D/tuning.json` (window dates, grid, SNR-grid check, every inner-fold score, candidates, selections, T\*, S\*, N_ref, and sha256 of the prereg, the input and the holiday file) and `D/schedules.json` (inner-validation and evaluation proposals, geometry only).
- `delta-freeze --prereg P --tuning D/tuning.json --schedules D/schedules.json [--holidays H] --out freeze.json`: writes the freeze record with sha256 of the prereg, tuning record and schedules (and holidays when given), plus the commit hash (`git rev-parse HEAD` unless `--commit`). It takes no input series: at the freeze no file with evaluation values may exist, so the series is bound through the tuning record's `input_fingerprint` instead (sha256 over the timestamps and values of all rows before the evaluation window, sha256 over all row timestamps, and the header fields that define the grid). It refuses a holiday file whose sha256 differs from the one in the tuning record. The prereg hash in the tuning record is the file as it was at tuning time; the file then receives the tuning results (DATA-FILL), and the freeze record hashes the final text, so the two hashes differ by design. Tuning and evaluation must use the same binary on the same machine: the N_ref and schedule checks require exact floating-point equality.
- `delta-evaluate --input F --prereg P --tuning … --schedules … --freeze freeze.json [--holidays H] --out R.json`: refuses without a freeze record or if any hash differs. It recomputes `input_fingerprint` from its own input and refuses if the rows before the evaluation window or the frame grid differ from the tuning input. It does not tune: selections come from the tuning record, N_ref is recomputed from the training window and must equal the record, the holiday list must be the one of the tuning record (`grid.holidays.sha256_of_list`; the same number of other dates is refused), and the schedules are regenerated from the input geometry and must equal the schedule file.
- `delta-gate` (one-shot) runs only on synthetic input (`source.generator` contains `delta-synth`, or `source.kind = "synthetic"`). Other inputs get an error and must use the three stages.
- Schedule geometry is validity-free (`Schedule::propose`); validity drops and cell contributions are applied afterwards (`Schedule::from_proposals`). This is what lets the schedule file be written before evaluation values are read.
- Tests: `input_fingerprint_binds_rows_before_the_evaluation_only`, `tuning_stage_refuses_evaluation_values`, `freeze_check_rejects_missing_record_and_changed_files` (no freeze record; changed tuning record; holiday mismatch), `two_stage_run_reproduces_the_one_shot_evaluation` (ignored, release: masked-tune → freeze → evaluate on the full file equals the one-shot evaluation block), `holiday_days_map_to_weekend_cells_and_move_the_day_counts`.
- The evaluation-stage report drops the "not frozen" scope line and the Section 0 entries of `not_implemented`; `delta-evaluate` adds a scope line once the freeze record has been verified. One-shot reports keep them.
- Command-line check on a synthetic NIST-format stream (63 days, three channels, 12 s sweeps; generator kept outside the repo): convert with cutoff 2020-09-29, `delta-tune`, `delta-freeze`, convert again with a later cutoff, `delta-evaluate`. The run completes. Refused as intended: tuning on the file that holds evaluation values; tuning without `--holidays`; one-shot `delta-gate` on this input; evaluation on a file converted from a different stream (`pre_eval_sha256`); evaluation with a changed prereg file. The outcome on this synthetic input says nothing about the NIST data.
- The serde_json `float_roundtrip` feature is on in the workspace. Without it, a regenerated schedule can differ from its parsed copy by one ULP and the evaluation-stage check fails for no real reason.

## 11. What the freeze record covers, run counts, and reproduction

Added 2026-12-10 after the external V0.3 review. The frozen protocol is
unchanged.

### 11.1 What `delta-evaluate` checks

| Item | Checked by the program |
|---|---|
| Pre-registration, tuning record, schedule file, holiday list unchanged | Yes (sha256 in the freeze record) |
| Input equal to the tuning input outside the evaluation values | Yes (input fingerprint) |
| Regenerated schedules and `N_ref` equal to the recorded ones | Yes |
| Evaluation code unchanged since the freeze | **No** |
| Running binary built from the frozen commit | **No** |

The freeze record stores a commit hash, but nothing compares it with the code
that runs. Which code produced a result rests on the written record (the run
used commit `cbd275d`; `git diff 01af9ad cbd275d` shows what changed after the
freeze commit). Binding the binary to the commit is in the backlog.

### 11.2 One confirmatory evaluation, any number of reproductions

The program does not stop a second `delta-evaluate` with the same files.
"Run once" in the protocol is a research rule about choosing results: the first
run after the freeze is the confirmatory one and is the one recorded in
`docs/v0.3/records/evaluation.json`. Later runs are reproductions. They are
allowed, and they cannot replace that record or change the decision.

### 11.3 Artefacts needed to reproduce the 2026-12-10 result

| Artefact | Where |
|---|---|
| Source | git commit `cbd275d` (includes `Cargo.lock`) |
| Toolchain | rustc 1.91.1, release profile |
| Raw data | NIST `mds2-2553`, `time series/00.tar.gz`, 7.8 GB; URL and sha256 in `datasets/manifests/nist-covid-occupancy.toml` (not committed) |
| Converted series | Made by `delta-adapt-nist`; sha256 in the results document (not committed) |
| Protocol, tuning record, freeze record, evaluation report | `docs/v0.3/preregistration.md`, `docs/v0.3/records/` |
| Schedule file | `docs/v0.3/records/schedules.json` (sha256 as in the freeze record) |
| Holiday list | `docs/v0.3/calendar/us-federal-holidays-2020.txt` |
| Commands | Results document, section "Reproduce" |

**Unverified:** reproduction by another person or on another machine, and
whether converting the raw file again gives a byte-identical series. Checks
compare floating-point values exactly, so a different machine type may be
rejected.
