# Scope

Decisions behind this file: `docs/adr/`.

## In scope

| Area | Note |
|---|---|
| Dense urban environments (urban canyon) | The only target environment |
| Recorded RF analysis on public / authorized data | Starting with RFUAV (ADR-0002) |
| RF Delta research hypothesis | Temporal baseline vs. observation, with uncertainty (ADR-0001) |
| Fair benchmarks against existing native engines | `docs/benchmarks/CONTRACT.md` |
| Multi-stream throughput | Measured, not assumed |

## Deferred (backlog)

| Item | Revisit when |
|---|---|
| Choice of primary sensing approach (A / B / C) | After the RF Delta feasibility gate (ROADMAP V0.3) |
| CUDA and Metal backends | A CPU baseline and a fair comparison exist |
| 3D urban environment / digital twin | RF Delta shows value worth modelling |
| Starlink / LEO, GNSS, FM, DTV | Usable recorded data is confirmed |
| Acoustic sensing | Separate project decision |
| FPGA | CPU/GPU benchmarks show a need |
| Patents | Concrete, measured, original results exist |
| API and web UI | Results worth exposing exist |

## Out of scope

- Mountain, coastal and open-terrain specific features.
- A general "RF Earth" integration platform.
- Porting an existing radar engine wholesale; writing our own SDR drivers or ray tracer.
- Active RF or acoustic transmission, covert sensing, jamming, disabling aircraft.
- National-scale networks or private / military infrastructure integration.
- Real-time operational tracking or trajectory prediction of real aircraft.
- Demodulating or storing the content of private communications.
- LLM control agents.
