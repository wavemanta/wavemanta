# 2026-12-05 — Synthetic baseline (CPU, single thread)

First full-pipeline measurement. **Synthetic input only**: says nothing about
RFUAV or real RF conditions.

## Conditions

| Field | Value |
|---|---|
| Input | `wavemanta synth --fs 100e6 --samples 50000000 --tone=12000000:-20 --noise-db=-40 --seed 3` (400 MB, 0.5 s of signal) |
| Workload | CONTRACT.md V0.1: nfft 1024, periodic Hann, hop 512, density, two-sided, dB; detector 16 bins / 10 dB |
| Chunk | 1,048,576 samples |
| Runs | 1 warm-up (discarded) + 5 measured, input in page cache |
| Hardware | Apple M4 Pro, 24 GB RAM |
| OS | Darwin 25.6.0 |
| Compiler | rustc 1.91.1, release, `codegen-units=1`, `lto=thin`, no `target-cpu` |
| Libraries | rustfft 6.4.1; reference scipy 1.18.1 / numpy 2.5.5 (float64) |
| Code | uncommitted worktree on top of `e7bd69d` (V0.1 scaffold, before its first commit) |
| Threads | 1 |

## Results

| Metric | Value |
|---|---|
| Throughput (median of 5) | 81.7 M samples/s, 654 MB/s |
| Real-time factor (median) | 0.82 at 100 MS/s (**slower than real time**) |
| Chunk latency p50 / p99 (per run, 48 chunks) | 12.8 ms / 13.3–16.0 ms |
| Chunk latency p99.9 | not reported (< 1000 samples) |
| Correctness, gated bins (99.3 %) | max abs error 0.0018 dB (gate 0.01 dB) — pass |
| Correctness, all 99,998,720 bins | max 0.124 dB, mean 7.9e-6 dB, p99 5.9e-5 dB (gate 0.001 dB) — pass |
| Peak RSS | 69.6 MB |
| CPU utilization | 1.00 (one core) |
| GPU memory | not applicable |
| Cost efficiency | not applicable (single host) |

## Notes

- Errors above 0.01 dB occur only in 46 bins lying 40–88 dB below the frame
  median (spectral nulls of the noise), consistent with float32 FFT rounding.
  Within 20 dB of the median the maximum error is 0.0018 dB.
- No profiling yet. Next step is to locate where the 12.8 ms per chunk goes
  (FFT vs. dB conversion vs. detector) before any optimization.

## Reproduce

```bash
cargo build --release
./target/release/wavemanta synth --out big.iq --fs 100e6 --samples 50000000 --tone=12000000:-20 --noise-db=-40 --seed 3
./target/release/wavemanta psd --input big.iq --fs 100e6 --psd-out big.psd
uv run --with numpy --with scipy python reference/psd_reference.py --input big.iq --fs 100e6 \
    --rust-psd big.psd --tolerance-db 0.01 --tolerance-p99-db 0.001 > big.correct.json
./target/release/wavemanta-bench --input big.iq --fs 100e6 --runs 5 --correctness big.correct.json
```
