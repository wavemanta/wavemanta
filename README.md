# WaveManta

High-performance urban RF sensing research engine.

> **Status: V0.1–V0.3 done. Next: V0.4, the decision on the primary sensing approach.**
> Ingest → STFT/PSD → energy detection matches a SciPy reference on synthetic
> IQ and on two RFUAV clips. **Recorded-data real-time throughput verified**:
> one thread processes 100 MS/s recordings at about 1.14–1.25× real time with
> detection (input in page cache; varies between sessions). Sustained live
> input, multi-stream operation, end-to-end I/O latency and long-run stability
> are **not verified**.
> Same STFT workload: about 1.4× faster than an untuned GNU Radio 3.10 flowgraph
> (1 core vs. ~7; GNU Radio uses less memory), and about 2.7× faster with about
> 1/44 of the memory than a replica of RFUAV's STFT processing. It is **not**
> faster than a tuned GNU Radio flowgraph or than FutureSDR on this workload.
> V0.3: the RF Delta gate was run once, under a pre-registration frozen before
> the evaluation data were read, on NIST `mds2-2553` (one suburban residential
> site, 2.4 GHz, 63 days). Outcome **INCONCLUSIVE**: a temporal baseline was
> neither shown to beat a static one nor shown not to. The hypothesis is
> dropped as unresolved and is not a basis for the next decision.
> **Drone detection accuracy, drone-vs-other discrimination and urban
> false-positive rate are not verified**; detection results so far measure
> energy detection and its robustness to added noise only.
> Results: [docs/benchmarks/results/](docs/benchmarks/results/),
> cycle reports: [docs/cycles/](docs/cycles/).

```bash
cargo build --release
./target/release/wavemanta synth --out fx.iq --fs 1e6 --samples 2000000 --tone=200000:-20 --noise-db=-40
./target/release/wavemanta psd --input fx.iq --fs 1e6 --psd-out fx.psd --tiles-out fx.tiles
uv run --with numpy --with scipy python reference/psd_reference.py \
    --input fx.iq --fs 1e6 --rust-psd fx.psd --tolerance-db 0.01 --tolerance-p99-db 0.001
./target/release/wavemanta-bench --input fx.iq --fs 1e6
```

| Read | For |
|---|---|
| [VISION.md](VISION.md) | Why the project exists and what must be proven |
| [SCOPE.md](SCOPE.md) | In scope, deferred, out of scope |
| [ROADMAP.md](ROADMAP.md) | Cycles and exit evidence |
| [ASSUMPTIONS.md](ASSUMPTIONS.md) | Open hypotheses and kill criteria |
| [docs/adr/](docs/adr/) | Architecture decisions |
| [docs/benchmarks/CONTRACT.md](docs/benchmarks/CONTRACT.md) | How performance is measured |
| [docs/v0.3/](docs/v0.3/) | RF Delta gate: frozen pre-registration, harness, run records |
| [docs/v0.4/landscape.md](docs/v0.4/landscape.md) | Existing projects, assets, data terms, differentiation candidates |
| [docs/responsible-use.md](docs/responsible-use.md) | Intended use and limits |
| [docs/cycle-report-template.md](docs/cycle-report-template.md) | Weekly cycle report format |

License: [Apache-2.0](LICENSE) (ADR-0003).
