# V0.4 — Existing projects, current assets, data, and differentiation candidates

- Checked: 2026-12-10. Evidence material for ADR-0007. It does not choose a
  sensing approach.
- Repository facts come from the GitHub API and README files on that date.
  Dataset facts come from public pages read by delegated page readers and not
  re-read by the author (marked "page claim"). **No project was built or run,
  and no dataset was downloaded, for the 2026-12-10 survey.**
- Updated 2026-12-11 with the K1 check (FutureSDR and a tuned GNU Radio
  flowgraph, measured).

## 1. Existing open-source projects

Each is compared only for the problem it actually solves.

| Project | Problem it solves | Language, license | Maintenance on 2026-12-10 | Overlap with WaveManta | Measured here |
|---|---|---|---|---|---|
| [GNU Radio](https://github.com/gnuradio/gnuradio) | General DSP framework, live and recorded | C++/Python, GPL-3.0 | Active; release 3.10.12.0 (2025-02); 100+ contributors | STFT/PSD processing | Yes: untuned and tuned flowgraph, one workload |
| [FutureSDR](https://github.com/FutureSDR/FutureSDR) | Asynchronous SDR runtime, heterogeneous back ends | Rust, Apache-2.0 | Active; release 0.10.0 (2026-10); 28 contributors, mostly one | **Closest overlap: a native Rust RF processing runtime** | Yes (2026-12-11): one workload |
| [RFUAV](https://github.com/kitoweeknd/RFUAV) | Drone detection and classification research on its own dataset | Python, Apache-2.0 | Last push 2026-10; no releases; 3 contributors, mostly one | Recorded-IQ analysis | Partly: a replica of its STFT step, not its pipeline |
| [IQEngine](https://github.com/IQEngine/IQEngine) | Web tool to browse, analyse and share RF recordings | TypeScript/Python, MIT | Last push 2026-07; release 0.5.0 (2023-09); 26 contributors | Replay and analysis of recordings | No |
| [VectorWarp](https://github.com/mickeyslaven/blah2-VectorWarp) | Real-time passive radar (2–8 channels, GPU, record and replay) | C++, MIT | Very active; release 0.1.49 (2026-12-09); 4 contributors | Only if passive radar is chosen. Its stationary-clutter map was a comparator in V0.3 | No (source read in part) |
| [blah2](https://github.com/30hours/blah2) | Real-time passive radar (VectorWarp's upstream) | C++, MIT | Last push 2026-02; 2 contributors | Same as above | No |
| [passiveradar](https://github.com/steph4n-gh/passiveradar), [passive-radar](https://github.com/jopago/passive-radar) | Experimental passive-radar pipelines | Rust / Python, **no license file** | Small, 2026 | Reference only; code cannot be reused without a license | No |

Comparators depend on the approach: GNU Radio and FutureSDR for processing,
RFUAV for drone-emission analysis, IQEngine for recording analysis tools,
VectorWarp and blah2 for passive radar. No single project is the benchmark for
every approach.

Software architecture, installation effort, stability and extensibility were
**not assessed** in any of these projects.

## 2. WaveManta: assets and unverified claims

### 2.1 Assets with evidence

| Asset | Evidence | Limit |
|---|---|---|
| Native recorded-IQ pipeline (ingest, STFT/PSD, energy detection) | Matches a SciPy reference within the ADR-0005 gate (`docs/cycles/v0.2.md`) | float32 interleaved IQ only; two RFUAV clips and synthetic fixtures |
| Throughput and memory | About 1.4× faster than an untuned GNU Radio 3.10 flowgraph on one core (against about seven); about 2.7× faster and 1/44 of the memory of an RFUAV STFT replica. **Slower than a tuned GNU Radio flowgraph and than FutureSDR** (`docs/benchmarks/results/2026-12-11-v0.4-futuresdr-and-tuned-gnuradio-stft.md`) | One workload, one machine |
| Benchmark contract and reproducible reports | `docs/benchmarks/` | Used by this project only |
| Evaluation toolkit: injection into recorded power series, fixed false-alarm-rate metric, day-block bootstrap, tune / freeze / evaluate stages | `docs/v0.3/`, 141 tests, one real run | One input adapter (NIST `mds2-2553`); freeze scope limits in `docs/v0.3/harness.md`, Section 11 |
| Permissive license (Apache-2.0) with a license boundary | ADR-0003 | A property, not a shown advantage: FutureSDR, RFUAV, IQEngine and VectorWarp are also permissive |

### 2.2 Not verified, and not to be claimed

- Drone detection accuracy, drone-versus-other discrimination, urban false
  alarms.
- Live input, multi-stream operation, long-run stability, end-to-end latency.
- Any speed, CPU-time or memory advantage over a tuned FutureSDR flowgraph on
  the V0.1 workload (measured, none found). Any advantage over IQEngine or
  VectorWarp (not measured).
- Ease of installation or use, extensibility, maintainability.
- A temporal baseline being better than a static one (H1 unresolved).
- Anything about aircraft that do not transmit (H2).

## 3. Data, ground truth and terms

| Data | What it holds | Background without drones | Position truth | Terms (as stated on the page read) |
|---|---|---|---|---|
| [RFUAV](https://huggingface.co/datasets/kitofrank/RFUAV) | Raw IQ, mostly controllers, high SNR | No | No | Apache-2.0 |
| [DRFF-R2](https://arxiv.org/html/2603.00106v1) (page claim) | Raw IQ, 100 MS/s, 8 drone models, outdoor / indoor / absorber | Yes, duration not stated | Scripted distance and altitude only | CC BY 4.0 |
| [DroneRFa](https://jeit.ac.cn/cn/article/doi/10.11999/JEIT230570), [DroneRFb-DIR](https://jeit.ac.cn/cn/article/doi/10.11999/JEIT240804) (page claim) | Raw samples, urban, drone emissions | Yes, short | Distance bins (DroneRFa) | Not stated; access may need a code |
| [DroneRFc-MM](https://jeit.ac.cn/cn/article/doi/10.11999/JEIT260889) (page claim) | RF (50 ms captures), cameras, LiDAR, radar, audio; rooftop, urban; 6 models | Not mentioned | Position, attitude, velocity from flight logs; accuracy not stated | Not stated |
| [CageDroneRF](https://arxiv.org/html/2601.03302v1) (page claim) | Raw IQ, cage and campus | Yes | Distance and altitude | Dataset license not stated; request form |
| [NIST `mds2-2553`](https://data.nist.gov/od/id/mds2-2553) | 2020 power time series, suburban homes | Not applicable (no drones) | No | [NIST open license](https://www.nist.gov/open/license): acknowledge NIST, mark changes and their date, provided as is |
| Passive radar: synchronized reference and surveillance IQ with ADS-B truth | **None found** (two web searches, 2026-12-05 and 2026-12-10) | — | — | — |

Consequences:

- Position truth for a drone's **own emissions** may exist (DroneRFc-MM,
  unverified). It does not support passive radar: the page describes one
  receiver, about 0.3 s time offsets between sensors, and no reference channel.
- No public data was found that can test sensing of non-transmitting aircraft.

## 4. Differentiation candidates

Costs are the author's rough estimates in one-week cycles (ADR-0004), not
measurements. "Value" states who could use the result; no user was asked.

| ID | Candidate | First small check | Cost | Data constraint | Value if it holds | Main doubt |
|---|---|---|---|---|---|---|
| K1 (speed claim not supported, 2026-12-11) | Fast, small, verified batch processing of large recorded-IQ datasets | Done: same V0.1 workload in FutureSDR and a tuned GNU Radio flowgraph | 1 cycle | None (existing clips) | Researchers preprocessing large RF datasets | The advantage may vanish against a tuned or Rust-native engine |
| K2 | Reproducible evaluation of RF detectors on recordings (fixed false-alarm rate, injection, freeze) | Survey existing RF evaluation tools; apply the toolkit to one labelled IQ set without new harness code, or record what is missing | 1 cycle to judge | Needs labelled data with background | Honest comparison of detectors | No demand shown; existing tools not yet surveyed |
| K3 | Background false alarms and drift of drone-emission detection on public data | Check DRFF-R2 terms, size and background duration | 1 cycle for the check | DRFF-R2 (CC BY 4.0) or RFUAV plus separate background | Measured limits of emission detection | Belongs to approach A, which cannot see non-transmitting aircraft |

### Held or excluded

| Direction | Status | Reason | What would reopen it |
|---|---|---|---|
| Passive radar (approach B) | Held, long-term candidate | No public data; own recordings need hardware (no purchase without a separate decision); VectorWarp already covers the engine | Usable reflection data, or an owner decision on hardware |
| RF Delta as the primary method (approach C) | Held | H1 unresolved; no data that allows a replication or has event truth | A fixed urban site with long records and independent event truth |
| Re-implementing an existing engine | Excluded | No advantage by construction (ADR-0001) | — |
| GPU and multicore work | Held | No approach chosen | After the approach decision |

## 5. Proposal for the next slice (author's proposal, not decided)

K1's check first. It uses existing data, needs no new harness, and tests the
only advantage already measured against the closest competitor not yet
measured. A negative result is useful: it would remove performance from the
list of differentiators.

**Result (2026-12-11): negative.** A tuned GNU Radio flowgraph and FutureSDR
are both faster than WaveManta on this workload; FutureSDR with merged
post-processing (which reuses WaveManta's dB approximation) also uses less CPU
time and memory. Details: `docs/benchmarks/results/2026-12-11-v0.4-futuresdr-and-tuned-gnuradio-stft.md`. What to do with K2,
K3 or the engine itself is not decided here.

## 6. Sources

GitHub API and README files of the repositories linked in Section 1; dataset
pages linked in Section 3; `https://www.nist.gov/copyrights-disclaimers`
(updated 2026-06). All read 2026-12-10.
