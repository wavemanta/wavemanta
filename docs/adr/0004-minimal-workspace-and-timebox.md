# ADR-0004: Minimal workspace and one-week timebox

- Status: Accepted
- Date: 2026-12-04

## Decision

- Start with three crates: `core` (library), `cli`, `bench`. Other modules are
  created only when a working feature needs them.
- A compute-backend trait is extracted when a second backend actually exists,
  not before. Interfaces that are cheap to keep open (e.g. buffer types) may be
  designed with a second backend in mind.
- Memory layout (mmap vs. buffered reads, interleaved vs. split complex,
  per-channel layout) is decided by measurement, not fixed in advance.
- Development cycles are timeboxed to **one week** (provisional). Each cycle ends
  with a report in the format of `docs/cycle-report-template.md` and a
  go / adjust / stop decision. The timebox limits open-ended optimization; it is
  not a delivery promise.
