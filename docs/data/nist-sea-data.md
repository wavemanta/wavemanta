# NIST SEA-DATA assessment

Assessment of `ASSUMPTIONS.md` **D5** ("NIST SEA-DATA covers long-term urban-relevant bands")
for the V0.3 RF Delta feasibility gate (hypothesis **H1**).

- Assessed: 2026-12-05.
- Method: public web pages, the NIST Public Data Repository (PDR) metadata API, and
  documents only. **No data file was downloaded.** Four PDF documents (the manual, the
  README and two test plans) were downloaded for reading; the manual and the README were
  hashed. Data file URLs were probed with `HEAD` only.
- Manifest with candidate files, sizes and NIST-published SHA-256 values:
  `datasets/manifests/nist-sea-data.toml`.

## Verdict: conditional

SEA-DATA can serve as a **long-term, fixed-site, minute-scale test bed for the H1
mechanism** (time-aware baseline vs. static baseline on RF power statistics). It cannot
say anything about drone bands, waveforms, or aircraft.

| | Finding |
|---|---|
| Fits | Up to 274 consecutive daily files at one fixed stream (CBBT-Directional) and 229 at Midway; nominal channel revisit about 90–100 s; fixed sites with published coordinates and antenna heights; public, no registration, open NIST license |
| Does not fit | One band only (CBRS 3530–3710 MHz): none of 2.4 GHz, 5.8 GHz, 900 MHz, 1.2 GHz. No raw IQ (discarded at the sensor; only edge-computed power statistics are published). No event labels. Sites were chosen for CBRS/DPA monitoring, mostly on towers, bridges, islands or hills near the coast; at most one is a dense downtown site |
| Therefore | D5 is **partly verified**: long-term yes; "urban-relevant" only in the sense of urban cellular-type traffic at 3.5 GHz; drone-relevant bands no. An H1 result on this data does not transfer to ISM bands without separate evidence |

Conditions for use are in [Conditions for use](#conditions-for-use). They are proposals
for the experiment design, not additional pass criteria for H1.

## 1. Facts by checklist item

All sources were read on 2026-12-05. "Unverified" means not found in a source and not
checked against a data file.

| # | Item | Finding | Source |
|---|---|---|---|
| 1 | Name | NASCTN CBRS SEA DATA, short name SEA-DATA. Product of the NASCTN CBRS Sharing Ecosystem Assessment (SEA) project | S1, S2 |
| 1 | Operator | NIST Communications Technology Laboratory (NASCTN). Collaboration with NTIA/ITS, NASA and MITRE. Sponsor: DISA. Contact for data requests: `nasctn@nist.gov` | S1, S3 |
| 1 | Official URLs | Landing page https://pages.nist.gov/SEA-DATA/ · PDR record https://data.nist.gov/od/id/mds2-4214 · DOI `10.18434/mds2-4214` · PDR version 1.0.0, record modified 2026-05-20 (annotated/revised 2026-08-03) | S1, S2 |
| 1 | Papers and manuals | NIST TN 2359 (Sensor Data Manual, Jan 2026, https://doi.org/10.6028/NIST.TN.2359) — read. Draft test plans Task 1 (Sep 2024) and Task 2 (Dec 2023) — searched. NIST TN 2391 (noise-based power calibration) and TN 2392 (SEA modelling methodology) — listed on the landing page, **not read**. | S3–S5 |
| 2 | License | PDR record: `license = https://www.nist.gov/open/license`. Works of NIST employees are not copyrighted in the US (17 U.S.C. §105) and may be copyrighted abroad. NIST grants a worldwide, royalty-free right to use, modify and distribute. Acknowledge NIST as the source; modified works should state that they were changed, with date and nature. Data is provided "AS IS". | S2, S6 |
| 2 | Research use / redistribution | Allowed under the terms above. This repository does not commit raw data anyway (`AGENTS.md`). | S6 |
| 2 | Citation | NIST asks for author, year, title, version, publisher, DOI, access date. Suggested form (year from the PDR `firstIssued` date): *Sanders, A.W. (2026), NASCTN CBRS SEA DATA, Version 1.0.0, National Institute of Standards and Technology, https://doi.org/10.18434/mds2-4214 (Accessed December 5, 2026).* Also cite TN 2359 for the data products. | S2, S6 |
| 3 | Public sites | 10 sensor streams at 8 sites (table below). Fixed installations with published latitude, longitude, height AGL/AMSL. | S3 Table 1, S2 |
| 3 | Character | Chosen to observe CBRS emissions near Dynamic Protection Areas (DPAs): inside a CBSD cluster in a metro area, or outside it looking in. Not chosen for urban-canyon representativeness. | S4 §2.1, S3 §1 |
| 3 | Not public | TN 2359 Table 1 also lists Oceana and Pendleton; they are absent from the public file list. TN 2359 says sensors at "privileged locations" are Tier 2 with stricter access. Reason for absence: unverified. | S3 §2.2, S2 |
| 4 | Band | **3530–3710 MHz only**: 18 contiguous 10 MHz channels, centers 3535, 3545, …, 3705 MHz (CBRS is 3550–3700 MHz; the sweep adds 3530–3550 and 3700–3710 MHz). | S1, S3 §3.4, §4.3 |
| 4 | Drone bands | **None.** No 2.4 GHz, 5.8 GHz, 900 MHz or 1.2 GHz data. | S1, S3 |
| 5 | Period | Public files span 2024-07-15 to 2026-05-17, differing per sensor (table below). The record says collection runs "from summer 2024 to summer of 2026"; later additions: unverified. | S1, S2 |
| 5 | Continuity | File level: one zip per sensor per UTC day. Coverage 0.89–0.96 of each sensor's span; longest consecutive daily runs 57–274 days. Gaps **within** a day: unverified (needs a sample file). | S2 (computed) |
| 5 | Time resolution | Each 10 MHz channel is recorded for 4 s, once per sweep. Full-band sweep about 90 s (TN 2359, Task 2 plan) or about 100 s (Task 1 plan, after the band was widened). So each channel is revisited every ~90–100 s and observed about 4 % of the time. Design values; actual timestamps unverified. Streams of dual-antenna sites (CBBT, Catalina, PtLoma) have daily files about half the size of single-antenna sites (average PSD CSV 5.8–6.2 MB vs. 11.4–12.6 MB), which is consistent with the sensor alternating antenna ports, i.e. a revisit about twice as long per stream. That reading is an inference. Inside a capture: 10 ms power-vs-time points and a 17.86 µs periodic-frame resolution. | S3 §4.2, S4, S5 |
| 5 | Frequency resolution | PSD bin 80 kHz (125 bins per 10 MHz channel, 2,250 bins over 180 MHz). | S3 Table 6 |
| 6 | Data form | **Not raw IQ.** The sensor records 14 MS/s IQ for 4 s per channel, computes power statistics on the sensor, and discards the IQ. Published: PSD statistics, power vs. time, periodic frame power (PFP), amplitude probability distribution (APD), plus metadata. | S3 §4, S4 §0.1.2 |
| 6 | Statistics | SigMF holds max, mean, median and several percentile PSDs (25th, 75th, 90th, 95th, 99.9th, 99.99th in TN 2359 Table 4). The CSV set has mean, median, max, 95th and 99th percentile. Values are IEEE half-precision floats (about 0.06 dB step near −100 dBm; derived from the format, not from the docs). | S3 §3.4, S2 |
| 6 | Files | `Raw Data/` daily zips of SigMF (`.sigmf` = tar of LZMA float16 array + JSON). `PSD/`, `PFP Aligned/`, `Summaries/` are CSV. `Day Plots/` are PNG. | S3 §2, §3 |
| 6 | Size | 54,138 files, **1.218 TB** in total. `PFP Aligned` 771 GB, `Raw Data` 227 GB, `PSD` 210 GB, `Summaries` 8.6 GB (24 monthly CSVs), `Day Plots` 1.1 GB. Per-stream average of a daily raw zip: 28–71 MB (single files 0.08–87 MB). Per-stream average of a daily PSD CSV: 5.8–12.6 MB (single files 0.05–15.7 MB). | S2 (computed) |
| 6 | Access | PDR download by file URL (`https://data.nist.gov/od/ds/mds2-4214/<path>`), by API, or by bulk-download page; landing page says "without any restrictions". NIST BOX mirror needs an emailed request ("almost all requests are granted"). TN 2359 (Jan 2026) still describes the BOX request as the way in; the PDR record and landing page are the newer statement. Two data URLs returned HTTP 200 to `HEAD` without credentials. | S1, S2 |
| 6 | Timestamps | UTC. `Summaries` rows carry a per-channel acquisition timestamp and the sweep start timestamp, both with microsecond digits; SigMF capture timestamps are ISO 8601 UTC. Sensors are not time-synchronized with each other by design (NTP was optional); absolute clock accuracy: unverified. | S3 §2.2.5, S5, SigMF ns-ntia |
| 6 | Tools | `nasctn-sea-ingest` (pandas loader), `nasctn-sea-visualization`, ATLAS-Spectrum viewer with a compressed DuckDB subset (`mds2-4289`, 6 DuckDB files, ≈ 24.5 GB). | S1, S7 |
| 7 | Calibration | Y-factor calibration with an on-board noise diode, applied as one gain value per 10 MHz channel (frequency-averaged); results are referenced to the antenna terminal. Planned interval 60 min initially, possibly reduced later; interval actually used: unverified. Noise-diode ENR uncertainty 0.05 dB. | S3 §4.3.2, S4, S5 |
| 7 | Per-capture metadata | `sensor_calibration` (datetime, gain, noise figure, reference plane, temperature) and `sigan_settings` (reference level, attenuation, preamp) for each capture; overload flag per 4 s capture; sensor diagnostics (temperatures, power, humidity). | S3 Figs. 16–17, SigMF ns-ntia |
| 7 | Noise figure | Figure labels of example captures in TN 2359 show calibrated noise figures of 15.0–15.3 dB (prototype-era captures; two captions give 4.1 dB, which conflicts with their own figure labels). Design sensitivity about −100 dBm per 10 MHz. Values for each sensor and period: unverified. | S3 §4.4, S4 §2 |
| 7 | Antenna | Typical omnidirectional antenna: L-Comm HG3509U-PRO, 9 dBi, vertical polarization, 11° vertical 3 dB beamwidth, 3400–3700 MHz. Dual-antenna sites add a 15° beamwidth directional panel. GMM uses a 120° sector antenna. Gain of the panel and sector antennas and the per-site antenna record inside the metadata: unverified. | S3 Table 1, S4 App. A, S5 |

Source key (all read 2026-12-05):

- **S1** https://pages.nist.gov/SEA-DATA/
- **S2** https://data.nist.gov/od/id/mds2-4214 (NERDm JSON incl. file list) and https://data.nist.gov/rmm/records/mds2-4214
- **S3** NIST TN 2359, https://nvlpubs.nist.gov/nistpubs/TechnicalNotes/NIST.TN.2359.pdf (sha256 `ec5521ee…38d39`, identical to the PDR copy)
- **S4** NASCTN CBRS SEA Task 1 draft test plan, Sep 2024, https://www.nist.gov/system/files/documents/2024/09/04/NASCTN_CBRS_SEA_Draft_Task1_Testplan%20-%20September%202024.pdf
- **S5** NASCTN CBRS SEA Task 2 draft test plan, Dec 2023, https://www.nist.gov/system/files/documents/2023/12/19/NASCTN%20CBRS%20SEA%20Task%202%20Draft%20Test%20Plan%20-%20December%202023.pdf
- **S6** https://www.nist.gov/open/license (page: https://www.nist.gov/director/copyright-fair-use-and-licensing-statements-srd-data-and-software)
- **S7** https://data.nist.gov/od/id/mds2-4289 (ATLAS-Spectra example data)
- **SigMF ns-ntia** https://github.com/NTIA/sigmf-ns-ntia (`ntia-sensor`, `ntia-scos` extension specs)

### Sites (TN 2359 Table 1) and public streams (computed from the PDR file list)

"Longest run" counts consecutive calendar days that have a daily file. It says nothing
about gaps inside a day.

| Stream | Location | Lat, Lon | AGL / AMSL (m) | Antenna | First day | Last day | Files | Coverage | Longest run (days, span) | Raw zip total |
|---|---|---|---|---|---|---|---|---|---|---|
| `Midway` | USS Midway Museum, San Diego CA | 32.71398, −117.17525 | 50.0 / 50.0 | omni | 2024-08-15 | 2026-05-17 | 607 | 0.95 | **229** (2025-03-01 … 2025-10-15) | 39.6 GB |
| `HU` | Hampton University Tower, Hampton VA | 37.02578, −76.34120 | 68.6 / 70.4 | omni | 2024-08-29 | 2026-05-17 | 604 | 0.96 | 125 (2025-02-21 … 2025-06-25) | 42.7 GB |
| `NIT` | Norfolk International Terminal, Norfolk VA | 36.91552, −76.32245 | 45.9 / 48.5 | omni | 2024-08-29 | 2025-10-29 | 380 | 0.89 | 57 (2024-11-13 … 2025-01-08) | 26.4 GB |
| `CBBT-Directional` | Island 4, Chesapeake Bay Bridge Tunnel, Norfolk VA | 36.82511, −76.02953 | 40.4 / 40.4 | 15° panel | 2024-12-23 | 2026-05-17 | 483 | 0.95 | **274** (2025-03-01 … 2025-11-29) | 13.6 GB |
| `CBBT-Omni` | same | same | same | omni | 2024-12-24 | 2026-05-17 | 482 | 0.95 | 156 (2025-06-27 … 2025-11-29) | 13.7 GB |
| `Catalina-Directional` | US Coast Guard tower site (Mt Orizaba), Catalina Island CA | 33.37956, −118.41641 | 4.5 / 604.5 | 15° panel | 2024-08-01 | 2026-03-26 | 560 | 0.93 | 152 (2025-01-23 … 2025-06-23) | 18.3 GB |
| `Catalina-Omni` | same | same | same | omni | 2024-08-01 | 2026-03-26 | 560 | 0.93 | 152 (2025-01-23 … 2025-06-23) | 17.8 GB |
| `PtLoma-Directional` | Point Loma, San Diego CA | 32.67026, −117.24047 | 3.0 / 129.3 | 15° panel | 2025-07-16 | 2026-04-08 | 248 | 0.93 | 61 (2025-07-16 … 2025-09-14) | 8.2 GB |
| `PtLoma-Omni` | same | same | same | omni | 2025-07-16 | 2026-04-08 | 248 | 0.93 | 61 (2025-07-16 … 2025-09-14) | 8.6 GB |
| `GMM` | Green Mountain Mesa, Boulder CO (control and prototyping sensor, outside any DPA) | 39.99180, −105.27450 | 5.4 / 1783.4 | 120° sector | 2024-07-15 | 2026-05-17 | 595 | 0.89 | 104 (2025-02-15 … 2025-05-29) | 38.3 GB |

Total daily files: 4,767. Midway is missing 34 of the 641 days between its first and
last file.

## 2. Suitability for H1

Criteria are those given for the V0.3 gate.

| Criterion | Finding | Met? |
|---|---|---|
| At least several weeks, continuous | Midway 229 consecutive daily files, CBBT-Directional 274, HU 125. Daily-file level only. | Yes (file level) |
| Time resolution that shows a daily cycle, minutes or finer | Nominal channel revisit 90–100 s, so minute scale. Not confirmed from timestamps. | Yes (nominal) |
| Fixed location | Fixed sites, published coordinates and heights | Yes |
| D5: urban-relevant bands | Only 3.5 GHz CBRS (LTE-type base-station and device traffic plus federal radar incumbents). No ISM or drone bands. | Partly |
| Same detector, same data (H1 test design) | Time × frequency tables of power statistics support both a static baseline (one map over a training window) and a time-aware baseline (conditioned on time of day, weekday) | Yes |
| Meaningful change vs. routine variation | No event labels. The project could not obtain ESC activation logs (Task 1 plan, §2). Events must be defined by the experiment. | No (not in data) |
| Raw IQ for the V0.1 STFT/PSD pipeline | None. The V0.1 engine does not apply; only a CSV/SigMF reader is needed. | No |

## Conditions for use

These are proposals. The experiment owner decides them in the pre-registration.

1. **Scope of the claim.** A result describes power statistics at 3.5 GHz from elevated
   fixed sensors. It does not show that a temporal baseline helps in 2.4 GHz or 5.8 GHz
   bands or for aircraft. H2 stays untestable here.
2. **Event definition.** The data carry no labels. Options: events injected into the
   power statistics at known times and levels, or unlabeled natural events (for example
   the pulsed radar signature of 1 ms spacing that TN 2359 shows in PFP data). The
   metric is not chosen here.
3. **Sensor settings as covariates.** Attenuation is set per site and channel, gain is
   recalibrated periodically, and an overload flag is recorded per capture. A change in
   these can look like a baseline shift.
4. **Clock and local time.** Timestamps are UTC. US daylight saving time began on
   2025-03-09, inside the proposed window, so local time of day shifts by one hour
   within it.
5. **Sparse sampling.** Each channel is observed for 4 s of every 90–100 s. Short
   transients between captures are not seen.

## 3. Proposed minimum subset for the first experiment

> **Superseded (2026-12-09): do not download this subset as written.** It was
> drafted in parallel with `docs/v0.3/preregistration.md` and does not fit it:
> the protocol needs at least 50 contiguous days (this window has 42), and when
> bands tie its Section 2.3 picks the longest valid span (`CBBT-Directional`,
> 274 days of daily files), not `Midway`. A 2.4 GHz candidate that qualifies
> would also rank ahead of this 3.5 GHz dataset.

Window: **2025-03-01 to 2025-04-11** (42 UTC days, Saturday to Friday, 6 full weeks).

| Part | Sensor | Files | Size |
|---|---|---|---|
| Primary | `Midway` — `PSD/{date}_Midway_mean.csv`, `PSD/{date}_Midway_max.csv` | 84 | 1.080 GB |
| Second site | `HU` — `PSD/{date}_HU_mean.csv`, `PSD/{date}_HU_max.csv` | 84 | 1.088 GB |
| **Total** | | **168** | **2.17 GB** |

Why this choice:

- The window sits inside Midway's 229-day run and HU's 125-day run. All 168 files exist;
  no daily file is missing; no daily raw file is under 60 % of its median size (a rough
  proxy for completeness, not a check).
- Midway is the only public site in a dense downtown setting (inference from its name
  and location; the sources give no urban/suburban classification). HU is an East-Coast
  site in a different environment, for a second look.
- Six weeks cover the daily and the weekly cycle and leave room for a baseline period
  and a test period. The split is the experiment's decision.
- Each PSD CSV is time × 2,250 frequency bins, one row per sweep, ready to read without
  a SigMF parser.

Options if PSD is not enough (all listed in the manifest):

| Option | Size | Gives |
|---|---|---|
| Midway raw daily zips, same 42 days | 2.84 GB | Power vs. time, PFP, APD, calibration metadata. Needs a zip → tar → LZMA → float16 reader |
| `Summaries/2025_03.csv`, `2025_04.csv` | 0.94 GB | Per-sweep, per-channel max, median, mean power for **all** sensors, overload flag |

Disk budget: the 2.17 GB subset is about 1.3 % of the 172 GB free noted in D6.

## 4. Unverified

1. Real sweep timestamps, their spacing, and gaps inside a day, and whether dual-antenna
   streams alternate ports (revisit about twice as long per stream). A sample would settle it:
   `PSD/2025-03-01_Midway_mean.csv` (12,848,696 B; the first rows are enough) or
   `Day Plots/Day_Activity_inspect_Midway_doi_2025-03-01.png` (139,257 B). Not downloaded
   (V0.3 brief).
2. Whether the PSD "mean" is a linear-power or a dB-domain mean (TN 2359 does not say).
3. Calibration interval actually used, and gain drift or step changes in the published
   production data. TN 2391 was not read.
4. Per-site antenna records and noise figures in the metadata; gain of the 15° panel and
   120° sector antennas.
5. Absolute clock accuracy and any cross-sensor offset.
6. Why Oceana and Pendleton are absent (Tier 2 is an inference). TN 2359 Table 1 lists
   the same coordinates for CBBT and Oceana, probably a typo.
7. Whether files will be added after 2026-05-17.
8. Whether any non-NIST partner restriction applies to parts of the data. The PDR record
   states one NIST license for the whole record; no exception was found.
9. The SHA-256 values in the manifest are those published by NIST. They were not
   recomputed except for the two PDFs.
10. NIST BOX mirror and bulk-download page: not tested beyond the page loading.

## 5. How this was checked

```bash
# Dataset record and full file list (about 43 MB of JSON metadata, not data files)
curl -sL https://data.nist.gov/od/id/mds2-4214 -o mds2-4214.json
# Existence probe of a data file, headers only
curl -sIL "https://data.nist.gov/od/ds/mds2-4214/Raw%20Data/2025-06-28_CBBT-Omni.zip"
```

The record's `components` array holds, for each file, `filepath`, `size`, `checksum`
(SHA-256) and `downloadURL`. The counts, sizes, per-sensor date ranges, consecutive-day
runs and the subset sizes above were computed from file names in that array
(`Raw Data/YYYY-MM-DD_<sensor>.zip`, `PSD/YYYY-MM-DD_<sensor>_<statistic>.csv`). The
manual, the readme and the two test plans were read as text.
