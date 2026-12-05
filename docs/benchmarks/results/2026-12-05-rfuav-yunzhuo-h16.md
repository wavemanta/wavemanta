# 2026-12-05 — RFUAV YUNZHUO H16 (first real-data run, CPU, single thread)

First run on a manifest clip. Labels that apply to every number here:
**recorded, high SNR (reference level 22), single emitter, ground-side
controller, no drone-absent background**. Not representative of urban conditions.

## Input

| Field | Value |
|---|---|
| Dataset | RFUAV, revision `d91868143eb148bb5d87aa078e15ed3f8e1e7ed3` |
| Archive | `YUNZHUO H16.rar`, 1,215,588,647 bytes, sha256 matches `datasets/manifests/rfuav.toml` |
| Extraction | macOS `bsdtar` 3.5.3 (libarchive 3.7.4), 39 s |
| Contents | `pack1.xml`, `pack2.xml`, four 1-second IQ files of 800,000,000 bytes each |
| Metadata | USRP X310, centre 2.44 GHz, 100 MS/s, IF bandwidth 100 MHz, units Hz, serials 00047 / 00048 |
| Sample values | finite, within ±0.071, multiples of 2⁻¹⁵ (likely 16-bit ADC values scaled to float; unverified) |

Metadata caveats: `SampleCount` is 100,000,000 (one second), while each pack
ships as two one-second files; `ScaleFactor` (80) is not interpreted.

## Correctness vs. SciPy (all four files)

Workload per CONTRACT.md V0.1 (nfft 1024, periodic Hann, hop 512, density,
two-sided, fftshifted, dB). Reference: scipy 1.18.1 / numpy 2.5.5, float64.

| File | Frames (both) | Gated max abs error (dB) | All-bins p99 (dB) | All-bins max (dB) | Pass |
|---|---|---|---|---|---|
| pack1_0-1s | 195,311 | 0.00048 | 2.8e-5 | 0.080 | yes |
| pack1_1-2s | 195,311 | 0.00007 | 1.4e-5 | 0.043 | yes |
| pack2_0-1s | 195,311 | 0.00053 | 5.1e-5 | 0.107 | yes |
| pack2_1-2s | 195,311 | 0.00051 | 5.1e-5 | 0.065 | yes |

About 200 M bins per file, about 98.5 % of them inside the gated range (within
20 dB of the frame median). As with synthetic data, the larger errors sit in
deep spectral nulls.

## Detection (descriptive only)

| File | Detection tiles | Frames with ≥ 1 tile | Median excess over floor |
|---|---|---|---|
| pack1_0-1s | 1,213,548 | 66 % | 17.4 dB |
| pack1_1-2s | 90,436 | 17 % | 11.1 dB |
| pack2_0-1s | 1,798,799 | 84 % | 23.6 dB |
| pack2_1-2s | 1,758,815 | 83 % | 23.7 dB |

Detections spread across roughly 20 MHz around the centre frequency, not
concentrated at DC. **Precision, recall and false-positive rate are
unmeasured**: RFUAV has no labels at this granularity and no background
recordings (ADR-0002). Negative cases remain synthetic.

## Performance (pack2_0-1s.iq)

| Field | Value |
|---|---|
| Code | commit `083716f`, clean worktree |
| Hardware / OS | Apple M4 Pro, 24 GB RAM / Darwin 25.6.0 |
| Compiler | rustc 1.91.1 (pinned in `rust-toolchain.toml`), release, `codegen-units=1`, `lto=thin` |
| Libraries | rustfft 6.4.1 |
| Runs | 1 warm-up + 5 measured, input in page cache, chunk 1,048,576 samples, 1 thread |

| Metric | Value |
|---|---|
| Throughput (median) | 77.9 M samples/s, 623 MB/s |
| Real-time factor (median) | 0.78 at 100 MS/s (**slower than real time**) |
| Chunk latency p50 / p99 (per run, 96 chunks) | 13.4–13.5 ms / 14.2–14.6 ms |
| Chunk latency p99.9 | not reported (< 1000 samples) |
| Correctness | pass (gated max 0.00053 dB) |
| Peak RSS | 69.6 MB |
| CPU utilization | 1.00 (one core) |
| GPU memory / cost efficiency | not applicable |

Slower than the synthetic baseline (0.82) on the same workload; the real clip
produces far more detection tiles. Not profiled yet.

## Reproduce

```bash
mkdir -p datasets/raw datasets/extracted
curl -fL -o "datasets/raw/YUNZHUO H16.rar" \
  "https://huggingface.co/datasets/kitofrank/RFUAV/resolve/d91868143eb148bb5d87aa078e15ed3f8e1e7ed3/YUNZHUO%20H16.rar"
shasum -a 256 "datasets/raw/YUNZHUO H16.rar"
bsdtar -xf "datasets/raw/YUNZHUO H16.rar" -C datasets/extracted
D="datasets/extracted/YUNZHUO H16"
cargo build --release
./target/release/wavemanta psd --input "$D/pack2_0-1s.iq" --meta "$D/pack2.xml" --psd-out p.psd --tiles-out p.tiles
uv run --with numpy --with scipy python reference/psd_reference.py --input "$D/pack2_0-1s.iq" --fs 100e6 \
  --rust-psd p.psd --tolerance-db 0.01 --tolerance-p99-db 0.001 > p.correct.json
./target/release/wavemanta-bench --input "$D/pack2_0-1s.iq" --fs 100e6 --runs 5 --correctness p.correct.json
```
