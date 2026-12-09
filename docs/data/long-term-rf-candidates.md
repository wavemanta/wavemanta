# Long-term RF observation datasets for the H1 test (alternatives to NIST SEA-DATA)

- Checked: 2026-12-05 (all URLs below were opened on this date)
- Purpose: find public long-term RF observation data that can host the V0.3 RF
  Delta feasibility gate (`ASSUMPTIONS.md` H1), other than NIST SEA-DATA.
- Status: candidate survey. No dataset has been downloaded, adopted, or given a
  manifest in `datasets/manifests/`. Ranking below is the surveyor's proposal,
  not a project decision.

## 1. What was checked and how

Only web pages, repository/API metadata and small documentation files were
read. No dataset payload was downloaded.

- Read directly (HTTP requests by the surveyor): NIST NERDm metadata and
  `README.txt` of `mds2-2553`, NIST TN 2240 (PDF text, figures not read),
  Zenodo API records, Dryad API record, IEEE DataPort landing pages (Bologna,
  Rome), ElectroSense site responses.
- Read by delegated page readers and not re-read: AERPAW Dryad README
  details, Montréal datasets, BIG-RED paper, Iraq RF dataset, Murcia records,
  Hugging Face dataset card. These rows are marked "delegated".
- Anything not stated on a page I read is written as **unverified**.

H1 requirements used for screening (from the task brief): fixed site; at least
several weeks of continuous observation; time resolution that shows a daily
cycle (minute-scale or finer preferred); urban if possible; drone-related bands
(900 MHz, 1.2 GHz, 2.4 GHz, 5.8 GHz) if possible.

## 2. Comparison of candidates that could host the H1 test

| ID | Dataset | Fixed site / urban | Bands | Duration | Resolution | Form, access, size | Labels |
|---|---|---|---|---|---|---|---|
| C1 | NIST "Distributed Sensing of Radio Spectrum Occupancy Amid COVID-19" (`mds2-2553`) | Fixed; 13 homes around Boulder/Denver, CO, plus a hospital car park; residential, not dense urban | 21 channels of 4 MHz: LTE 700-887 MHz, 2.4 GHz (2412/2437/2462), 5 GHz U-NII (5170-5240, 5775, 5795), 2695 MHz passive band. No 900 MHz ISM, no 1.2 GHz | Campaign Jun 2020 - Aug/Sep 2021; per-site continuous span unverified | Dwell 105 ms per channel, one sweep over all channels > 6 s; 0.5 ms power bins | Band power time series (CSV in tar.gz), per-site histograms and occupancy tables; public, no login; 243.5 GB total (histograms 0.56 GB, occupancy 2.3 GB) | None for events. Protocol-tester traffic logs at the hospital and sites 07, 11 only |
| C2 | AERPAW sub-6 GHz monitoring, fixed nodes CC1, CC2, LW1 (Dryad) | Fixed; CC1 and CC2 labelled "Urban", LW1 "Rural" (delegated) | ~87 MHz - 6 GHz sweeps, 98,868 bins per sweep (all four drone bands lie inside the range; per-band content unverified) | ~1 week continuous (Feb 2022) | Sweep interval and bin width unverified | Received power per sweep in SigMF (float32); CC0; 52.2 GB (CC1 19.1, CC2 20.7, LW1 12.5) | None found |
| C3 | Bologna Urban RF Dataset: 9-Frequency EMF Measurements and IQ Samples (IEEE DataPort) | "Urban deployment in Bologna"; fixed and rooftop status unverified | "9 commercial frequency bands" (list not on public page); IQ on one "selected carrier" | "10-month continuous" per authors; file name suggests 2024-05 to 2025-03; gaps unverified | EMF interval unverified; IQ at 100 MS/s | EMF text file 749 MB plus IQ `.rar` 60 GB (int16 I/Q); **IEEE DataPort subscription required**; CC BY | None found |
| C4 | 3350-3750 MHz PSD from OpenZMS Signal Hound monitors, POWDER testbed (Zenodo `23789378`) | Fixed; Merrill Engineering rooftop plus a ground small cell, Salt Lake City | 3350-3750 MHz only (no drone bands) | 1 week (2026-10-22 to 10-29); full set ~250 GB on request | Median 10 s between PSDs (every 4th kept), 15 kHz RBW | Parquet with SigMF PSD rows; open; CC BY 4.0; 45.9 GB | None found |
| C5 | Long-Term EMF Time-Series Datasets, Rome (IEEE DataPort) | Fixed stations, urban Rome | Broadband total field strength (V/m); per-band values not released | 170, 108 and 355 days | 6 min (device samples every 3 s) | CSV, 0.9-3.1 MB per campaign; subscription required; CC BY | None |
| C6 | ElectroSense (IMDEA) network and PSD dataset | Crowd-sourced fixed sensors; locations unverified | 24 MHz - 1.7 GHz (RTL-SDR) | Zenodo set: 6 h per site, 47 sensors. Live archive: unverified | Zenodo set: unverified. Live archive: unverified | Zenodo PSD set 1.7 GB, custom licence. Live API: not confirmed working | Technology labels for licensed bands (Zenodo set) |
| - | NIST NASCTN CBRS SEA-DATA | - | 3530-3710 MHz | - | - | - | Investigated in a separate session |

Legend for the next table: Yes / Partial / No / Unverified.

| H1 criterion | C1 NIST | C2 AERPAW | C3 Bologna | C4 POWDER | C5 Rome | C6 ElectroSense |
|---|---|---|---|---|---|---|
| Fixed site | Yes | Yes | Unverified | Yes | Yes | Unverified |
| Several weeks or more, continuous | Partial (months overall; per-site span unverified) | No (about 1 week) | Yes by claim (gaps unverified) | No (1 week) | Yes | No (Zenodo) / Unverified (live) |
| Resolution shows daily cycle | Yes | Unverified | Unverified | Yes | Partial (6 min, one broadband value) | No (6 h per site) |
| Urban | No (residential suburbs) | Partial (2 of 3 nodes) | Yes | Yes | Yes | Unverified |
| Drone bands (900 MHz, 1.2, 2.4, 5.8 GHz) | Partial (2.4 and 5.8 GHz channels; no 900 MHz ISM, no 1.2 GHz) | Partial (inside sweep range; unverified) | Unverified | No | No | Partial (range only) |
| Open without payment or login | Yes | Yes (download flow not tested) | No (subscription) | Yes | No (subscription) | Yes (Zenodo) |
| Event or source labels | No (a few traffic logs) | No | No | No | No | Partial |

## 3. Recommendation: top three for H1

This ranking is the surveyor's judgment under the screening criteria above.
No numeric weighting was applied.

### Rank 1 - C1: NIST COVID-era occupancy measurements (`mds2-2553`)

Why it ranks first:

- The only candidate that is multi-month, fixed-site, minute-or-finer, covers
  both the 2.4 GHz and the 5.8 GHz Wi-Fi/drone-link region, and can be fetched
  without any account or payment (`accessLevel: public`).
- Timestamped power in 4 MHz channels is the right kind of quantity for a
  time-of-day baseline. Small derived products exist: per-site histograms
  (0.06 MB for the hospital, 0.55 MB to 89.7 MB for the residential sites) and
  occupancy tables, so a first H1 trial does not need the 109 GB raw series.
- All 79 data files listed in the NIST metadata carry a sha256, which fits the
  `datasets/manifests/` rule (source, revision, sha256).

Risks:

- Residential suburbs, not an urban canyon. Any result must be stated as
  "suburban residential", consistent with the D2-style caveat used for RFUAV.
- Per-site coverage differs. Compressed raw archives range from 0.1 GB (site
  08) to 23.8 GB (site 07, denoised), and the continuous span of each site was
  not verified (TN 2240 Fig. 4.1 shows sample counts per site and was not read).
- Only 21 narrow channels per sweep. No wideband spectrum, no 900 MHz ISM, no
  1.2 GHz.
- Behaviour during 2020-2021 (stay-at-home) may differ from normal patterns.
- No "meaningful change" labels. Traffic logs exist only for the hospital
  (2020-12-07, 2021-09-24) and sites 07 and 11.
- Licence is the NIST open licence (`https://www.nist.gov/open/license`); its
  text was not read in full.

First check once downloading is allowed: histograms of sites 04 or 08 (about
1.5 MB and 0.55 MB), to confirm the time granularity of the "Local time" column.

### Rank 2 - C2: AERPAW fixed monitoring nodes (Dryad, CC0)

Why:

- The only wideband sweep archive with fixed nodes: about 87 MHz - 6 GHz in one
  band-power vector per sweep, so every drone-related band falls inside the
  range, with two nodes labelled "Urban" and one "Rural". A rural node can serve
  as a contrast site.
- CC0 licence per the Dryad API record; SigMF with example Python and MATLAB
  readers.

Risks:

- About one week only. It gives roughly seven daily cycles, which supports a
  time-of-day baseline but not a weekly or seasonal one, and it misses the
  "several weeks" screening threshold.
- Sweep interval, bin width and whether each drone band is populated were not
  stated on the pages read. Roughly 60 kHz per bin is an arithmetic estimate
  (range divided by 98,868 bins), not a published value.
- Not raw IQ: received power per bin. Fine for energy-based detection; not for
  waveform analysis.
- Size 52 GB; no labels.
- Dryad's API download returned "Unauthorized, must have current bearer
  token" when tried for the README, so the web download flow was not confirmed.

### Rank 3 - C3: Bologna Urban RF Dataset (conditional)

Why:

- The longest urban record found (stated 10-month continuous deployment),
  collected by a fixed measurement platform in a European city. It also holds
  raw 100 MS/s IQ on one carrier.

Gate before adoption (any failure moves C4 up to rank 3):

1. **Access.** The page states "This dataset requires an IEEE DataPort
   Subscription to access". Whether that is paid for this user, and its cost,
   was not verified. Paying is the user's decision.
2. **Bands.** The nine bands are not listed on the public page. "Commercial
   frequency bands" suggests cellular, which would not cover drone bands. The
   README and data dictionary sit behind login.
3. **Resolution.** The EMF sampling interval is not stated, and the EMF file
   is only 749 MB for 10 months.

Other risks: field strength may be a band-integrated value rather than PSD; no
labels; fixed and rooftop status unverified.

Fallback: C4 (POWDER OpenZMS). It is open, CC BY 4.0, urban, and has a rooftop
plus a ground sensor at roughly 10 s resolution, but it covers only one week
and 3.35-3.75 GHz. It is therefore a cross-check on whatever SEA-DATA shows,
not a drone-band test.

### Not recommended as the H1 host

- C5 Rome EMF: long and urban, but a single broadband value every 6 minutes
  behind a subscription. It can test only a broadband temporal baseline.
- C6 ElectroSense: the Zenodo set is 6 hours per site. The project page is
  written in the past tense ("The ElectroSense network was a crowd-sourcing
  initiative"), and `https://electrosense.org/` answered with a 114-byte page
  that redirects to `/lander`. The API was not called, so whether historical
  data can still be fetched is unverified.

## 4. Cross-cutting risks for H1

- **No candidate carries event labels.** None provides ground truth for "a
  meaningful change" and none contains drones. H1 will need events that are
  injected or defined by rule. Proposal (not a requirement): mix power-scaled
  RFUAV bursts into the 2.4 GHz and 5.8 GHz channel power series of C1, with
  the metric registered before the run. The metric is the parent session's
  decision under `ASSUMPTIONS.md` H1.
- **D4 and H2 stay open.** These datasets say nothing about position, velocity
  or non-transmitting aircraft; they can only support the H1 comparison of a
  temporal against a static baseline.
- **Band coverage.** No open long-term dataset found covers 900 MHz ISM or
  1.2 GHz with continuity; 2.4 GHz is covered by C1, and C2 only by range.
- **Representativeness.** Results will describe suburban homes (C1), a campus
  (C2) or an unverified urban site (C3), not a dense urban canyon (`SCOPE.md`).

## 5. Unverified items (to resolve before adoption)

| Item | Needed from |
|---|---|
| C1 per-site start/end dates and gap structure | TN 2240 Fig. 4.1, or the first downloaded histogram files |
| C1 time granularity of histogram and occupancy tables | Header and first rows of a small site file |
| C1 licence text details | `https://www.nist.gov/open/license` |
| C2 sweep interval, bin width, antenna, rooftop status, per-band content | README on the Dryad page, `.sigmf-meta` files |
| C2 download flow without login | Browser download test |
| C3 subscription cost, 9-band list, EMF interval, site type | IEEE DataPort login or the authors |
| C3 CC BY version | Page says "Creative Commons Attribution" without a version in the text read |
| C4 how far back POWDER keeps history, and account terms | POWDER / OpenZMS documentation |
| C6 whether the ElectroSense API still serves data; documented 10 kHz / 60 s resolution (secondary source only) | An authenticated API test |
| NTIA ITS two-year 3.5 GHz occupancy summary: any download | `https://its.ntia.gov/data/` lists none; summary report link was not opened |
| Microsoft Spectrum Observatory: existence of any archive | One search returned nothing; not otherwise checked |
| Regulator open data (Ofcom, ANFR, BNetzA, ACMA, IMDA): hourly occupancy downloads | One search found none; portals not browsed |

## 6. Candidates screened out

| Dataset | Reason | Evidence |
|---|---|---|
| Montréal multi-band RF dataset (IEEE DataPort, DOI 10.21227/5cc8-wg20) | Sessions of 31-62 min, about 4.9 h in total over 7 sites; subscription gate unclear (delegated) | https://ieee-dataport.org/documents/multi-environment-real-world-multi-band-rf-dataset-spectrum-sensing-and-occupancy |
| Montréal 2.4 GHz Wi-Fi/ISM occupancy, four indoor sites (DOI 10.21227/2zh7-zk86) | About 90 min per environment, about 6 h in total (delegated) | https://ieee-dataport.org/documents/real-world-24-ghz-wi-fiism-spectrum-occupancy-dataset-four-indoor-environments |
| ElectroSense PSD Spectrum Bands (Zenodo `7521246`) | 6 h per site from 47 sensors; custom licence requiring attribution and onward notice | https://zenodo.org/records/7521246 |
| BIG-RED / Large Spectrum Models, UNL NEXTT rooftop | 37.31 h in total over Jun-Sep 2023, 54-990 MHz; not continuous long-term; release links named in the abstract were not visited (delegated) | https://arxiv.org/abs/2605.10825 |
| Iraq RF Spectrum Dataset (Mendeley) | Handcrafted features, not raw spectrum; 20 measurement days; CC BY 4.0 (delegated) | https://data.mendeley.com/datasets/v2zmysy94r/1 |
| Murcia n78 5G recordings (Zenodo `15966589`, `15966485`, `15966348`) | Single 3.5 GHz recordings, not monitoring (delegated) | https://zenodo.org/records/15966589 |
| Large-Spectrum-Prediction-Dataset (Hugging Face, 82.6 GB) | Empty dataset card; sources, sites, periods undocumented; apache-2.0 tag only (delegated) | https://huggingface.co/datasets/FlowVortex/Large-Spectrum-Prediction-Dataset |
| AERPAW helikite measurements (Dryad) | Airborne and short, not a fixed site | https://datadryad.org/dataset/doi:10.5061/dryad.jm63xsjhw |
| CRAWDAD wisc/airshark | 2.4 GHz device usage, about 640 h over 21 locations in total; not read in detail | https://ieee-dataport.org/open-access/crawdad-wiscairshark |
| NTIA ITS 3.5 GHz occupancy (two years, four sites) | Only a summary was announced; no download found on the pages read | https://www.ntia.gov/blog/ntia-releases-spectrum-occupancy-data-help-enable-successful-sharing-mid-band |
| NIST SEA-DATA | Investigated in a separate session | https://pages.nist.gov/SEA-DATA/ |

Not found: a public long-term passive-radar recording archive with ADS-B truth
(one search; only short or derived sets such as an FM jamming study and ADS-B
trajectory sets), and a COSMOS spectrum-monitoring release (the public
dataset page lists channel and camera data only).

## 7. Sources (all opened 2026-12-05)

- C1: https://data.nist.gov/od/id/mds2-2553 (metadata via
  `https://data.nist.gov/rmm/records/ark:/88434/mds2-2553`; `README.txt` at
  `https://data.nist.gov/od/ds/ark:/88434/mds2-2553/README.txt`);
  TN 2240: https://doi.org/10.6028/NIST.TN.2240
- C2: https://datadryad.org/dataset/doi:10.5061/dryad.hmgqnk9zn (API record
  `https://datadryad.org/api/v2/datasets/doi%3A10.5061%2Fdryad.hmgqnk9zn`);
  related paper https://doi.org/10.1109/COMSNETS56262.2023.10041314
- C3: https://ieee-dataport.org/documents/bologna-urban-rf-dataset-9-frequency-emf-measurements-and-iq-samples
  (DOI 10.21227/yb8v-rh88)
- C4: https://zenodo.org/records/23789378 (DOI 10.5281/zenodo.23789378)
- C5: https://ieee-dataport.org/documents/long-term-emf-time-series-dataset-italy-deep-learning-based-forecasting-applications
  (DOI 10.21227/p71b-dg87)
- C6: https://electrosense.networks.imdea.org/ ,
  https://zenodo.org/records/7521246 (files `README.md`, `DATASET LICENCE`)
- Catalogue of AERPAW datasets, consulted only through a search summary (not
  opened), which reported no multi-month fixed-node set:
  https://arxiv.org/abs/2510.08752

## 8. Follow-up 2026-12-09: C1 histograms downloaded, coverage checked

`histograms/` (14 files, 0.556 GB) was downloaded with the project owner's
approval; sha256 values match NIST's (`datasets/manifests/nist-covid-occupancy.toml`).
Only the frequency and local-time columns were parsed; no power values.
Counts are for 2437 MHz. "≥ 80 %" means at least 80 % of the rows expected from
the site's median spacing.

| Site | First day | Last day | Days with data | Longest run with data | Longest run of days ≥ 80 % | Median row spacing (s) |
|---|---|---|---|---|---|---|
| 00 | 2020-06-18 | 2020-10-26 | 112 | 65 | 63 | 586 |
| 01 | 2020-06-14 | 2021-07-01 | 313 | 85 | 23 | 604 |
| 02 | 2020-06-15 | 2020-08-11 | 42 | 11 | 4 | 614 |
| 03 | 2020-06-12 | 2021-06-28 | 181 | 41 | 32 | 792 |
| 04 | 2020-06-17 | 2020-06-27 | 7 | 4 | 2 | 638 |
| 05 | 2020-06-09 | 2021-06-20 | 256 | 31 | 11 | 593 |
| 06 | 2020-06-09 | 2020-07-26 | 41 | 27 | 12 | 618 |
| 07 | 2020-06-12 | 2021-10-03 | 465 | 114 | 56 | 883 |
| 08 | 2020-06-19 | 2020-08-15 | 22 | 4 | 0 | 609 |
| 09 | 2020-06-16 | 2021-03-29 | 228 | 28 | 18 | 607 |
| 10 | 2020-06-15 | 2021-08-12 | 262 | 104 | 33 | 589 |
| 11 | 2020-06-09 | 2021-09-22 | 188 | 28 | 21 | 592 |
| 12 | 2020-06-12 | 2020-08-01 | 39 | 12 | 9 | 616 |
| hospital | 2020-12-07 | 2021-09-24 | 2 | 1 | 0 | 18 |

What this means for `docs/v0.3/preregistration.md`:

- Sites 00, 01, 07 and 10 have at least 50 consecutive days with data.
- Histogram rows are 10 to 15 minutes apart. The protocol's shortest injected
  event is three tile-frames, so events would last at least 30 to 45 minutes
  instead of the 1 to 30 minutes it targets.
- 2.4 GHz is covered by three separate 4 MHz channels (2412, 2437, 2462 MHz).
  The tiling and injection rules assume contiguous bins: there would be 3
  frequency tiles, and event widths of 4 or 8 tiles cannot be placed.
- The raw `time series` archives have finer timing (one sweep over all
  channels takes more than 6 s) and were not downloaded. Compressed sizes:
  site 00 7.77 GB, site 10 12.45 GB, site 01 16.62 GB, site 07 20.24 GB.
- Section 2.3 breaks ties by "longest valid span". Site 07 is longest by
  consecutive days with data, site 00 by consecutive days at 80 % or more. The
  definition must be fixed before the freeze.
- Timestamps are local time only; conversion to UTC is ambiguous in the
  repeated hour at the end of daylight saving time.
- Whether receiver settings stayed constant is unverified.

