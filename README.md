# WaveManta

High-performance urban RF sensing research engine.

> **Status: V0.1–V0.2 done, V0.3 (RF Delta gate) in progress.**
> Ingest → STFT/PSD → energy detection matches a SciPy reference on synthetic
> IQ and on two RFUAV clips. **Recorded-data real-time throughput verified**:
> one thread processes 100 MS/s recordings at about 1.14–1.25× real time with
> detection (input in page cache; varies between sessions). Sustained live
> input, multi-stream operation, end-to-end I/O latency and long-run stability
> are **not verified**.
> Same STFT workload: about 1.4× faster than an untuned GNU Radio 3.10 flowgraph
> (1 core vs. ~7; GNU Radio uses less memory), and about 2.7× faster with about
> 1/44 of the memory than a replica of RFUAV's STFT processing.
> V0.3 so far: an evaluation harness (checked on synthetic data), a survey of
> long-term datasets and a draft pre-registration; the harness does not yet
> implement the draft, and no real long-term data has been evaluated.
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
| [docs/v0.3/](docs/v0.3/) | RF Delta gate: pre-registration (draft) and harness |
| [docs/responsible-use.md](docs/responsible-use.md) | Intended use and limits |
| [docs/cycle-report-template.md](docs/cycle-report-template.md) | Weekly cycle report format |

License: [Apache-2.0](LICENSE) (ADR-0003).
