# Performance Benchmark Contract

Every backend and every competing implementation is measured against the same
contract. A result missing any required field is reported as "unmeasured".

## Fixed conditions

Same input · same workload · same correctness tolerance · same hardware.

## Required metrics

| Metric | Definition |
|---|---|
| Throughput | Samples/s and bytes/s over the full pipeline |
| Real-time factor | Signal duration processed ÷ wall-clock time, per channel |
| Latency | End-to-end, between declared input and output boundaries |
| Tail latency | p99 and, with enough samples, p99.9 |
| Correctness | Error vs. reference output under the stated tolerance |
| Resource use | Peak RSS, CPU utilization, GPU memory where applicable |
| Cost efficiency | Resource-hours for the same workload (when comparing hosts) |

Kernel-only timings may be reported in addition, never instead of, the
full-pipeline numbers.

## Workload definition (V0.1)

| Field | Value |
|---|---|
| Input | RFUAV clip listed in `datasets/manifests/rfuav.toml` |
| Sample format | float32 interleaved IQ |
| Sample rate | From the clip's `.xml` metadata |
| Transform | STFT, FFT size 1024, periodic Hann, hop 512 (50 % overlap), no detrend, no padding |
| Scaling | PSD density (V²/Hz), two-sided, fftshifted, `10·log10(max(psd, 1e-30))` |
| Detector | Per-frame median floor; 16-bin tiles; detection if tile mean ≥ floor + 10 dB |
| Output | PSD frames (dB) + detection tiles |

## Correctness rules

- PSD conventions must match the reference exactly: density vs. spectrum,
  one-sided vs. two-sided, window power correction, FFT shift.
- The tolerance is stated in dB (absolute) per bin and as a summary statistic.
- RFUAV tolerance (set 2026-12-05 after the first reference run on YUNZHUO H16,
  `docs/benchmarks/results/2026-12-05-rfuav-yunzhuo-h16.md`): the same gate as
  synthetic fixtures. On YUNZHUO H16 the worst case was 0.00053 dB gated max
  (19× margin); on DAUTEL EVO NANO it was 0.00581 dB (1.7× margin). The gated
  error grows with the frame's signal dynamic range (float32 FFT rounding),
  so the median-relative gate is under review
  (`docs/benchmarks/results/2026-12-05-profiling-and-dautel-evo-nano.md`).
- Provisional gate for synthetic fixtures (from the first reference runs,
  `docs/benchmarks/results/2026-12-05-synthetic-baseline.md`): max abs error
  ≤ 0.01 dB on bins within 20 dB of the frame median, and p99 abs error
  ≤ 0.001 dB over all compared bins. Bins deeper than 20 dB below the median are
  still reported; float32 FFT rounding dominates there (observed up to 0.12 dB
  at 88 dB below the median).
- Synthetic fixtures (tones, chirps, white noise at known power) are checked in
  CI without any downloaded data.

## Report must record

Hardware (CPU, GPU, RAM), OS, compiler and flags, library versions, dataset id
and revision, workload parameters, and commit hash.

## Reference environment

Apple M4 Pro (10 performance + 4 efficiency cores, 20-core GPU, Metal 4),
24 GB RAM, macOS (Darwin 25.6), rustc 1.91.1.
