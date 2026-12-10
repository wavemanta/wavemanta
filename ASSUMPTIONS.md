# Assumptions and hypotheses register

Every unverified claim lives here with how it will be checked. Status values:
`open`, `verified`, `refuted`, `dropped`.

## Research hypotheses

| ID | Hypothesis | How it is tested | Kill criterion | Status |
|---|---|---|---|---|
| H1 | A temporal RF baseline (time of day, persistence) separates meaningful change from routine variation better than a static baseline | V0.3 on long-term public environment data, same detector, same data | No improvement over a static baseline (including a VectorWarp-style stationary-clutter map) under a pre-registered metric | dropped (unresolved), 2026-12-10. Tested once under the frozen pre-registration (`docs/v0.3/preregistration.md`, ADR-0006) on NIST `mds2-2553`, site 00 (suburban residential), 2.4 GHz: outcome INCONCLUSIVE (`Δ̂` = −0.005, 95 % interval [−0.061, +0.071], `δ_min` = 0.05). Neither verified nor refuted. The site has no later data for the one allowed replication, so H1 is not used for the V0.4 decision. Result: `docs/benchmarks/results/2026-12-10-v0.3-h1-gate-nist-site00.md` |
| H2 | RF Delta helps sense aircraft that do not transmit | Requires reflection-type recordings with ground truth (see D4) | No public or authorized data exists to test it within the gate → reported as "untestable", not as success | open |
| H3 | A native implementation gives a measurable advantage over existing native engines on the chosen workload | Benchmark contract vs. GNU Radio / VectorWarp on identical workloads | No advantage on throughput, latency, resource use or correctness → re-examine the reason to build a new engine | open — first evidence 2026-12-05: on the V0.1 STFT/PSD workload WaveManta (1 core) is ~1.4× faster than an untuned GNU Radio 3.10 flowgraph using ~7 cores, same correctness (`docs/benchmarks/results/2026-12-05-v0.2-gnuradio-stft.md`). Comparators are the engines that actually perform the chosen workload. Second evidence 2026-12-11 (`docs/benchmarks/results/2026-12-11-v0.4-futuresdr-and-tuned-gnuradio-stft.md`): on the same workload a tuned GNU Radio flowgraph (~1.2×) and FutureSDR 0.10.0 (~1.3× with built-in post-processing, ~1.9× with merged post-processing) are faster than WaveManta on one stream; the tuned FutureSDR flowgraph also uses less CPU time and memory, at equal correctness. No throughput or resource advantage over it. Latency unmeasured; VectorWarp not measured |

## Data and environment assumptions

| ID | Assumption | Check | Status |
|---|---|---|---|
| D1 | RFUAV raw clips are usable for V0.1 | Download one clip, verify sha256, extract `.rar`, parse `.xml` | verified 2026-12-05 on YUNZHUO H16 (sha256 match, `bsdtar` extracts RAR, XML parsed, units Hz). `ScaleFactor` meaning still open |
| D2 | RFUAV results do not generalize to dense urban conditions | Stated in every report (high SNR, single emitter, mostly controllers, no background recordings) | verified (by dataset description) |
| D3 | Python reference code may already run in native/GPU libraries | Profile RFUAV's pipeline before claiming porting gains | verified 2026-12-05: RFUAV's STFT step already runs in SciPy's native FFT, single core, 0.60× real time at 100 MS/s with ~3 GB RSS; WaveManta is ~2.7× faster with 70 MB on a comparable (not identical) workload. Porting gain is real but moderate, not orders of magnitude |
| D4 | Ground-truth sources for position/velocity/heading exist | Candidates: ADS-B/MLAT logs bundled with passive-radar recordings (aircraft as proxy targets), Remote ID broadcasts from authorized flights | open — partly checked 2026-12-10 (`docs/v0.4/landscape.md`, Section 3): one dataset (DroneRFc-MM) states flight-log position truth for a drone's own emissions, not downloaded, license not stated; no public reflection data with truth was found |
| D5 | NIST SEA-DATA covers long-term urban-relevant bands | Confirm bands, duration, sites, terms | open — partly checked 2026-12-05 (`docs/data/nist-sea-data.md`): long-term fixed-site power statistics yes; 3.5 GHz CBRS only, no drone bands, no raw IQ, no event labels. Other candidates: `docs/data/long-term-rf-candidates.md`. Not selected: on 2026-12-09 the project owner chose NIST `mds2-2553` (2.4 GHz) for H1 |
| D6 | Disk budget allows the working set | 172 GB free; RFUAV is 70.3 GB compressed, larger extracted. Download per clip only | verified (2026-12-04). On 2026-12-09 free space was 56 GiB (cause of the drop not checked) |

## Competitive position

| ID | Claim | Status |
|---|---|---|
| H5 | VectorWarp already provides native GPU passive radar on macOS/Linux, 2–8 channels, hardware-independent replay, tracking, a 3D airspace map, ADS-B/MLAT fusion, Remote ID integration, and a learned stationary-clutter map. Development build, single maintainer | verified from README 2026-12-04; code not built or measured. Source read 2026-12-05: the stationary-clutter map is a leaky detection-persistence counter without time-of-day structure (`docs/v0.3/preregistration.md`, Appendix A) |

## Closed

| Item | Result |
|---|---|
| Development hardware | Apple M4 Pro, 24 GB RAM, 20-core GPU (Metal 4), rustc 1.91.1 |
| pyAPRiL location | `pyapril/pyapril`, GPL-3.0, last push 2023-12 |
| OpenWorld Radio Twin | No accessible source repository → removed as dependency |
| Sionna RT license | Apache-2.0 per LICENSE file |
