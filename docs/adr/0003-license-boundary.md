# ADR-0003: License boundary

- Status: Accepted (project license itself: proposed, see below)
- Date: 2026-12-04

## Decision

- Project code is intended to be **Apache-2.0**. Final confirmation happens
  before the first public release.
- Apache-2.0 code may be combined into a GPL-3.0 work, but a derivative that
  contains GPL code cannot be distributed under Apache-2.0 alone. Therefore
  GPL-3.0 and AGPL-3.0 projects are treated as **independent comparison
  targets**: run them as external programs, compare outputs, do not copy or
  port their code into this repository (including `reference/`).
- Dataset terms are checked separately from code licenses and recorded per
  dataset in `datasets/manifests/`.

## Verified licenses (2026-12-04)

| Project | License | Use here |
|---|---|---|
| RFUAV (code and Hugging Face dataset) | Apache-2.0 | First validation dataset and reference pipeline |
| blah2 / VectorWarp | MIT | Competitive reference (passive radar) |
| RustFFT | Apache-2.0 / MIT | Candidate dependency |
| FutureSDR | Apache-2.0 | Reference only |
| Sionna RT | Apache-2.0 (per LICENSE file; GitHub API reports NOASSERTION) | Later environment-model research |
| IQEngine | MIT | Reference only |
| pyapril (`pyapril/pyapril`) | GPL-3.0 | External comparison only |
| GNU Radio | GPL-3.0 | External comparison only |
| JoulesSpace/acoustic-drone-detection | AGPL-3.0 | Out of scope (acoustic) |

Removed as a dependency: OpenWorld Radio Twin (no accessible source repository).
