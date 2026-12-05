# WaveManta

High-performance urban RF sensing research engine.

> **Status: V0.1 in progress.** Ingest → STFT/PSD → energy detection matches a
> SciPy reference on synthetic IQ and on two RFUAV clips (YUNZHUO H16,
> DAUTEL EVO NANO); a single thread runs at about 1.24× real time at 100 MS/s.
> No field measurements.
> Results: [docs/benchmarks/results/](docs/benchmarks/results/).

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
| [docs/responsible-use.md](docs/responsible-use.md) | Intended use and limits |
| [docs/cycle-report-template.md](docs/cycle-report-template.md) | Weekly cycle report format |

License: [Apache-2.0](LICENSE) (ADR-0003).
