//! wavemanta CLI.
//!
//! - `synth`: 결정적 합성 IQ 파일 생성(정합성 fixture, 탐지 음성 사례)
//! - `psd`  : IQ 파일 → PSD(dB) 프레임 + 탐지 타일, 요약은 stdout JSON
//!
//! 출력 문구는 영어(공개 CLI), 주석은 한국어.

use clap::{Args, Parser, Subcommand};
use serde::Serialize;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use wavemanta_core::detect::{Detector, DetectorConfig, Tile};
use wavemanta_core::iq::{IqReader, write_interleaved};
use wavemanta_core::meta::ClipMeta;
use wavemanta_core::stft::{PsdStft, StftConfig};
use wavemanta_core::synth::{Synth, ToneSpec};

#[derive(Parser)]
#[command(name = "wavemanta", version, about = "WaveManta recorded-RF analysis")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Generate a deterministic synthetic IQ file (float32 interleaved).
    Synth(SynthArgs),
    /// Compute PSD frames (dB) and energy detections from an IQ file.
    Psd(PsdArgs),
}

#[derive(Args)]
struct SynthArgs {
    #[arg(long)]
    out: PathBuf,
    /// Sample rate in Hz.
    #[arg(long)]
    fs: f64,
    #[arg(long)]
    samples: usize,
    /// Tone as FREQ_HZ:POWER_DB (repeatable). Use --tone=-1000:-20 for negative frequencies.
    #[arg(long = "tone", value_parser = parse_tone)]
    tones: Vec<ToneSpec>,
    /// Complex noise power in dB (0 dB = unit power).
    #[arg(long, default_value_t = -40.0)]
    noise_db: f64,
    #[arg(long, default_value_t = 1)]
    seed: u64,
}

#[derive(Args)]
struct PsdArgs {
    /// Raw IQ file (float32 interleaved, little-endian).
    #[arg(long)]
    input: PathBuf,
    /// Sample rate in Hz. Required unless --meta provides SampleRate.
    #[arg(long)]
    fs: Option<f64>,
    /// RFUAV per-clip XML metadata.
    #[arg(long)]
    meta: Option<PathBuf>,
    #[arg(long, default_value_t = 1024)]
    nfft: usize,
    /// Samples between frame starts (default: nfft/2).
    #[arg(long)]
    hop: Option<usize>,
    /// Samples read per chunk.
    #[arg(long, default_value_t = 1 << 20)]
    chunk: usize,
    /// Write PSD frames as float32 little-endian, row-major [frames x nfft], fftshifted.
    #[arg(long)]
    psd_out: Option<PathBuf>,
    /// Write detection tiles as JSON lines.
    #[arg(long)]
    tiles_out: Option<PathBuf>,
    #[arg(long, default_value_t = 16)]
    group_bins: usize,
    #[arg(long, default_value_t = 10.0)]
    threshold_db: f32,
}

fn parse_tone(s: &str) -> Result<ToneSpec, String> {
    let (f, p) = s.split_once(':').ok_or("expected FREQ_HZ:POWER_DB")?;
    Ok(ToneSpec {
        freq_hz: f.parse().map_err(|_| format!("bad frequency {f:?}"))?,
        power_db: p.parse().map_err(|_| format!("bad power {p:?}"))?,
    })
}

#[derive(Serialize)]
struct PsdSummary {
    input: String,
    samples: u64,
    frames: u64,
    nfft: usize,
    hop: usize,
    fs: f64,
    window: &'static str,
    scaling: &'static str,
    sides: &'static str,
    detector: DetectorConfig,
    detections: u64,
    frames_with_detection: u64,
    meta: Option<ClipMeta>,
}

type Res<T> = Result<T, Box<dyn std::error::Error>>;

fn synth(a: SynthArgs) -> Res<()> {
    let x = Synth::new(a.seed).generate(a.samples, a.fs, &a.tones, a.noise_db);
    let mut w = BufWriter::new(File::create(&a.out)?);
    write_interleaved(&mut w, &x)?;
    w.flush()?;
    let summary = serde_json::json!({
        "out": a.out, "fs": a.fs, "samples": a.samples, "tones": a.tones,
        "noise_db": a.noise_db, "seed": a.seed,
    });
    println!("{summary}");
    Ok(())
}

fn psd(a: PsdArgs) -> Res<()> {
    let meta = match &a.meta {
        Some(p) => {
            let m = ClipMeta::parse(&std::fs::read_to_string(p)?)?;
            m.validate()?;
            Some(m)
        }
        None => None,
    };
    let fs = match (a.fs, meta.as_ref().and_then(|m| m.sample_rate)) {
        (Some(fs), _) => fs,
        (None, Some(fs)) => {
            // RFUAV 는 Hz 로 확인했다(meta.rs). 다른 출처가 MHz 등으로 적었을 경우를 대비해 알린다.
            if fs < 1e5 {
                eprintln!(
                    "warning: metadata SampleRate={fs} looks too small for Hz; pass --fs to override"
                );
            }
            fs
        }
        (None, None) => return Err("sample rate unknown: pass --fs or --meta".into()),
    };
    let cfg = StftConfig {
        nfft: a.nfft,
        hop: a.hop.unwrap_or(a.nfft / 2),
        fs,
    };
    let mut stft = PsdStft::new(cfg)?;
    let det_cfg = DetectorConfig {
        group_bins: a.group_bins,
        threshold_db: a.threshold_db,
    };
    let mut det = Detector::new(det_cfg)?;

    let mut psd_w = a
        .psd_out
        .as_ref()
        .map(File::create)
        .transpose()?
        .map(BufWriter::new);
    let mut tiles_w = a
        .tiles_out
        .as_ref()
        .map(File::create)
        .transpose()?
        .map(BufWriter::new);
    let mut reader = IqReader::new(File::open(&a.input)?, a.chunk);
    let mut chunk = Vec::new();
    let (mut detections, mut frames_hit) = (0u64, 0u64);
    let mut io_err: Option<std::io::Error> = None;

    while reader.read_chunk(&mut chunk)? > 0 {
        stft.push(&chunk, |i, frame| {
            if io_err.is_some() {
                return;
            }
            if let Some(w) = psd_w.as_mut() {
                let bytes: Vec<u8> = frame.db.iter().flat_map(|v| v.to_le_bytes()).collect();
                if let Err(e) = w.write_all(&bytes) {
                    io_err = Some(e);
                    return;
                }
            }
            let mut hit = false;
            det.process(i, frame.lin, |t: Tile| {
                hit = true;
                detections += 1;
                if let Some(w) = tiles_w.as_mut()
                    && io_err.is_none()
                    && let Err(e) = serde_json::to_writer(&mut *w, &t)
                        .map_err(std::io::Error::other)
                        .and_then(|_| w.write_all(b"\n"))
                {
                    io_err = Some(e);
                }
            });
            frames_hit += hit as u64;
        });
        if let Some(e) = io_err.take() {
            return Err(e.into());
        }
    }
    if let Some(mut w) = psd_w {
        w.flush()?;
    }
    if let Some(mut w) = tiles_w {
        w.flush()?;
    }

    let summary = PsdSummary {
        input: a.input.display().to_string(),
        samples: reader.total_samples(),
        frames: stft.frames_emitted(),
        nfft: cfg.nfft,
        hop: cfg.hop,
        fs,
        window: "hann (periodic)",
        scaling: "density (V^2/Hz), dB",
        sides: "two-sided, fftshifted",
        detector: det_cfg,
        detections,
        frames_with_detection: frames_hit,
        meta,
    };
    println!("{}", serde_json::to_string(&summary)?);
    Ok(())
}

fn main() -> ExitCode {
    let r = match Cli::parse().cmd {
        Cmd::Synth(a) => synth(a),
        Cmd::Psd(a) => psd(a),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
