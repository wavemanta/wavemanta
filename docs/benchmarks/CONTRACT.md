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
- History: the first gate (bins within 20 dB of the frame median) left only
  1.7× margin on DAUTEL EVO NANO because float32 FFT error scales with frame
  energy; it was replaced by ADR-0005.
- Gate (ADR-0005): max abs error ≤ 0.01 dB on bins within 40 dB below the
  frame mean power, and p99 abs error ≤ 0.001 dB over all compared bins.
  Bins outside the gated range are still reported. Applies to synthetic
  fixtures and RFUAV data. Re-run 2026-12-05 on 2 synthetic fixtures and 17
  RFUAV files: gated max 0.00030–0.00165 dB, all pass.
- Synthetic fixtures (tones, chirps, white noise at known power) are checked in
  CI without any downloaded data.

## Report must record

Hardware (CPU, GPU, RAM), OS, compiler and flags, library versions, dataset id
and revision, workload parameters, and commit hash.

## Reference environment

Apple M4 Pro (10 performance + 4 efficiency cores, 20-core GPU, Metal 4),
24 GB RAM, macOS (Darwin 25.6), rustc 1.91.1.
