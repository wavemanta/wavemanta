# Responsible Use

AEROPULSE is research software for civil airspace safety.

## Intended use

- Analysis of public datasets and recordings made with proper authorization.
- Benchmarking and reproducible research on passive RF sensing.

## Not supported, and not accepted as contributions

- Jamming, spoofing, taking control of, or disabling aircraft.
- Active RF or acoustic transmission for sensing.
- Covert surveillance of people, or collection of private communications.
  The project analyzes signal energy and structure; it does not demodulate or
  store communication content.
- Integration with military or non-public infrastructure.

## Data

Every dataset has a manifest in `datasets/manifests/` stating source, license
and known limitations. Raw data is not redistributed through this repository.

## Legal

Receiving and recording radio signals, and operating any sensing system, is
regulated differently by jurisdiction. Users are responsible for complying with
local law, including export-control rules that may apply to radar-related
software.
