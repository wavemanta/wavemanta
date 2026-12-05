# AEROPULSE — Vision

**A performance-first, open-source research engine for sensing small aircraft in
dense urban airspace, evaluated only on public or authorized recordings.**

## Why

Dense cities combine high-rise multipath, heavy commercial RF traffic, and
constant change. Existing open-source tools either classify a drone's own
emissions (which says nothing about aircraft that do not transmit) or implement
general passive radar without an urban-specific model of how the RF environment
changes over time.

## What makes it different (to be proven)

1. **RF Delta** — the research hypothesis that a *time-aware* baseline of the
   urban RF environment (daily cycles, persistent vs. transient change, explicit
   uncertainty) reveals information a static baseline does not.
2. **Measured performance** — every claim backed by the benchmark contract
   (`docs/benchmarks/CONTRACT.md`) against existing native implementations, not
   only against Python.
3. **Honest evaluation** — results state the data, conditions, and ground truth
   they rest on. No detection, localization, velocity or heading claim without
   suitable ground truth.

Language choice (Rust, C++, GPU) is a means, not a differentiator.

## Long-term research goals (not current capabilities)

Detection, then position, velocity and heading estimation on recorded data that
carries suitable ground truth.

## Non-goals

See `SCOPE.md`. In short: no general RF-earth platform, no active transmission,
no jamming or countermeasures, no covert sensing, no military integration, no
real-time operational tracking system.
