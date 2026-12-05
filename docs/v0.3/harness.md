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
