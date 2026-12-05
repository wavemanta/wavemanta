# 2026-12-05 — Profiling, optimization, and RFUAV DAUTEL EVO NANO

Labels for every RFUAV number here: **recorded, high SNR, single emitter, no
drone-absent background**. Not representative of urban conditions.

## 1. Profiling (YUNZHUO H16 pack2_0-1s, commit `b5bcc54`)

macOS `sample`, 8 s, release build with debug symbols, about 6,770 samples.

| Stage | Share |
|---|---|
| `log10f` (PSD → dB) | 23.6 % |
| `exp10f` (detector converting dB back to linear) | 17.5 % |
| FFT (rustfft NEON) | 17.5 % |
| Median selection | 16.6 % |
| Inlined loops (window, power, decode) | 19.4 % |
| File read and copy | 5.4 % |

The FFT was not the bottleneck; dB/linear conversions and the median were.

## 2. Changes (commit `08530cb`)

| Change | Output effect | Real-time factor (YUNZHUO pack2_0-1s) |
|---|---|---|
| Baseline (`083716f`) | — | 0.78 |
| Detector works on linear PSD (no `exp10f`); median on f32 bit patterns | PSD bytes identical; same 1,798,799 tiles; tile power differs ≤ 2e-5 dB | 0.985 |
| Vectorizable `db10` (atanh series + FMA) instead of libm `log10f` | max abs error ≈ 2e-5 dB vs. exact (libm f32: 1.55e-5 dB); SciPy comparison unchanged | 1.20 |
| fftshift without per-element modulo | PSD and tiles byte-identical | +1.8 % (3 alternating A/B pairs, quiet system) |

The detection definition is unchanged: the median of linear values selects the
same bin as the median of dB values (monotone transform), and the threshold is
applied as `mean ≥ floor · 10^(threshold/10)`.

After the changes the FFT is about 27 % of samples and file read/copy about 11 %.

## 3. DAUTEL EVO NANO

| Field | Value |
|---|---|
| Archive | `DAUTEL EVO NANO.rar`, 3,365,041,319 bytes, sha256 matches manifest, download 379 s |
| Extraction | `bsdtar`, 118 s, 9,624,588,874 bytes: `pack1.xml`, twelve 1-second files and one 0.03-second tail |
| Metadata | USRP X310, centre 5.77 GHz, 100 MS/s, IF bandwidth 100 MHz, reference SNR level 34, ScaleFactor 90 (not interpreted), serial 00001 |

### Correctness vs. SciPy (all 13 files, commit `08530cb`)

| File | Samples | Frames (both) | Gated max (dB) | All-bins p99 (dB) | All-bins max (dB) | Pass | Detection tiles | Frames with ≥ 1 tile |
|---|---|---|---|---|---|---|---|---|
| pack1_0-1s | 100,000,000 | 195,311 | 0.00086 | 1.6e-05 | 0.025 | yes | 36,426 | 8 % |
| pack1_1-2s | 100,000,000 | 195,311 | 0.00287 | 4.1e-05 | 0.163 | yes | 110,225 | 17 % |
| pack1_2-3s | 100,000,000 | 195,311 | 0.00306 | 3.9e-05 | 0.134 | yes | 115,956 | 26 % |
| pack1_3-4s | 100,000,000 | 195,311 | 0.00291 | 4.3e-05 | 0.198 | yes | 140,143 | 29 % |
| pack1_4-5s | 100,000,000 | 195,311 | 0.00359 | 5.0e-05 | 0.356 | yes | 154,023 | 29 % |
| pack1_5-6s | 100,000,000 | 195,311 | 0.00294 | 5.4e-05 | 0.085 | yes | 162,753 | 32 % |
| pack1_6-7s | 100,000,000 | 195,311 | 0.00135 | 3.5e-05 | 0.071 | yes | 128,592 | 30 % |
| pack1_7-8s | 100,000,000 | 195,311 | 0.00286 | 5.2e-05 | 0.048 | yes | 149,733 | 32 % |
| pack1_8-9s | 100,000,000 | 195,311 | 0.00390 | 5.5e-05 | 0.261 | yes | 156,873 | 33 % |
| pack1_9-10s | 100,000,000 | 195,311 | 0.00581 | 5.1e-05 | 0.299 | yes | 139,930 | 31 % |
| pack1_10-11s | 100,000,000 | 195,311 | 0.00247 | 4.0e-05 | 0.067 | yes | 131,631 | 30 % |
| pack1_11-12s | 100,000,000 | 195,311 | 0.00244 | 4.5e-05 | 0.050 | yes | 147,794 | 31 % |
| pack1_12-13s | 3,073,542 | 6,002 | 0.00088 | 3.4e-05 | 0.008 | yes | 2,512 | 26 % |
All 1,303,073,542 samples pass the CONTRACT gate. Detection precision and
false-positive rate remain **unmeasured** (no labels, no background recordings).

### Finding: the correctness margin depends on signal dynamic range

The gated maximum error is about 10× larger than on YUNZHUO (worst 0.00581 dB
vs. 0.00053 dB), leaving a 1.7× margin to the 0.01 dB gate rather than the
19× recorded after the first clip. Across the 17 RFUAV files the gated maximum
error correlates with the strongest tile's excess over the frame floor
(Pearson r = 0.84): about 0.0005 dB at 35 dB excess, about 0.005 dB at 57 dB.

This matches float32 FFT rounding, whose error scales with total frame energy,
while the gate is defined relative to the frame median. Extrapolating the trend
(unverified), a clip with roughly 65 dB excess could exceed the gate with a
correct implementation. The gate is **not** changed after seeing these data;
options are listed under "Next".

## 4. Performance (commit `08530cb`, clean worktree)

Apple M4 Pro, 24 GB, Darwin 25.6.0, rustc 1.91.1 (pinned), release
(`codegen-units=1`, `lto=thin`), rustfft 6.4.1, 1 thread, chunk 1,048,576
samples, 1 warm-up + 5 runs, input in page cache.

| Input | Throughput (median) | Real-time factor @100 MS/s | Chunk p50 | Chunk p99 (per run) | Peak RSS | CPU | Correctness |
|---|---|---|---|---|---|---|---|
| YUNZHUO H16 pack2_0-1s | 122.5 M samples/s, 980 MB/s | **1.23** | 8.46–8.49 ms | 9.38–9.59 ms | 69.6 MB | 1.00 | pass (0.00053 dB) |
| DAUTEL EVO NANO pack1_8-9s | 124.2 M samples/s, 994 MB/s | **1.24** | 8.33–8.36 ms | 9.00–9.45 ms | 69.7 MB | 1.00 | pass (0.00390 dB) |

DAUTEL was measured three times. The first run gave RTF 1.165 with one run's
p99 at 37.2 ms and CPU 0.96, immediately after a SciPy reference run that had
used about 10 GB; the two repeats gave RTF 1.242 and 1.249 with p99 ≤ 9.45 ms
and did not reproduce the outlier. The table shows the first repeat. Cause of
the outlier is unconfirmed.

p99.9 is not reported (96 chunks per run). GPU memory and cost efficiency do not
apply.

## Next

- Correctness gate: decide between (a) gating relative to frame peak or total
  energy, matching the float32 error model, (b) keeping the median-relative gate
  and adding a float64-accumulating FFT path for reference-grade output, or
  (c) keeping both as they are and recording margin per clip.
- Performance: FFT is now about 27 %; the remaining inlined loops (window,
  power, decode) are unprofiled at line level. Multi-threading has not been
  attempted.

## Reproduce

```bash
curl -fL -o "datasets/raw/DAUTEL EVO NANO.rar" \
  "https://huggingface.co/datasets/kitofrank/RFUAV/resolve/d91868143eb148bb5d87aa078e15ed3f8e1e7ed3/DAUTEL%20EVO%20NANO.rar"
bsdtar -xf "datasets/raw/DAUTEL EVO NANO.rar" -C datasets/extracted
D="datasets/extracted/DAUTEL EVO NANO"
./target/release/wavemanta psd --input "$D/pack1_8-9s.iq" --meta "$D/pack1.xml" --psd-out p.psd --tiles-out p.tiles
uv run --with numpy --with scipy python reference/psd_reference.py --input "$D/pack1_8-9s.iq" --fs 100e6 \
  --rust-psd p.psd --tolerance-db 0.01 --tolerance-p99-db 0.001 > p.correct.json
./target/release/wavemanta-bench --input "$D/pack1_8-9s.iq" --fs 100e6 --runs 5 --correctness p.correct.json
```
