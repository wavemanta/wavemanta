//! wavemanta CLI.
//!
//! - `synth`: 결정적 합성 IQ 파일 생성(정합성 fixture, 탐지 음성 사례)
//! - `psd`  : IQ 파일 → PSD(dB) 프레임 + 탐지 타일, 요약은 stdout JSON
//! - `delta-synth`: 결정적 합성 장기 PSD 시계열(.wmpsd) 생성(V0.3 하네스 검증용)
//! - `delta-eval` : 장기 PSD 시계열에서 기준선 비교(RF Delta H1 프로토콜), 보고는 stdout JSON
//! - `delta-gate` : 사전등록 draft 0.3 판정 프로토콜 전체(튜닝·SNR 점검·부트스트랩·판정), 보고는 stdout JSON
//!
//! 출력 문구는 영어(공개 CLI), 주석은 한국어.

use clap::{Args, Parser, Subcommand};
use serde::Serialize;
use std::fmt::Display;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::str::FromStr;
use wavemanta_core::delta::baseline::{BaselineParams, BaselineSpec};
use wavemanta_core::delta::eval::{self, EvalConfig};
use wavemanta_core::delta::inject::InjectConfig;
use wavemanta_core::delta::metrics::{BootstrapConfig, BootstrapUnit};
use wavemanta_core::delta::series::{PsdSeries, Unit, parse_date};
use wavemanta_core::delta::synth::{self as dsynth, SynthConfig};
use wavemanta_core::delta::tiles::{TileConfig, TileScore};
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
    /// Detection recall / false-positive rate when a recording is degraded with added white noise.
    SnrSweep(SnrArgs),
    /// Generate a deterministic synthetic long-term PSD time series (.wmpsd).
    DeltaSynth(Box<DeltaSynthArgs>),
    /// Compare RF baselines on a long-term PSD time series with injected synthetic emitters.
    DeltaEval(Box<DeltaEvalArgs>),
    /// Run the pre-registered H1 gate protocol (docs/v0.3/preregistration.md) on a long-term PSD series.
    DeltaGate(Box<DeltaGateArgs>),
    /// Tuning stage (pre-registration 0.7): training and gap windows only. Refuses evaluation values.
    DeltaTune(Box<DeltaTuneArgs>),
    /// Freeze record: hashes of the pre-registration, tuning record and schedules, plus the commit.
    DeltaFreeze(Box<DeltaFreezeArgs>),
    /// Evaluation stage: refuses without a matching freeze record; takes selections from the tuning record.
    DeltaEvaluate(Box<DeltaEvaluateArgs>),
    /// NIST mds2-2553 channel visit series (tar.gz CSV stream on stdin) -> .wmpsd (draft 0.4 §4.1).
    DeltaAdaptNist(Box<DeltaAdaptNistArgs>),
}

/// MIN:MAX 쌍 인자.
#[derive(Clone, Copy, Debug)]
struct Pair<T>(T, T);

impl<T: FromStr> FromStr for Pair<T> {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let (a, b) = s.split_once(':').ok_or("expected MIN:MAX")?;
        let p = |x: &str| x.parse::<T>().map_err(|_| format!("bad value {x:?}"));
        Ok(Pair(p(a)?, p(b)?))
    }
}

impl<T: Display> Display for Pair<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.0, self.1)
    }
}

const SD: SynthConfig = SynthConfig::DEFAULT;

/// Components are disabled by setting their size or rate to 0 (see docs/v0.3/harness.md).
#[derive(Args)]
struct DeltaSynthArgs {
    #[arg(long)]
    out: PathBuf,
    #[arg(long, default_value_t = SD.seed)]
    seed: u64,
    /// First local day (YYYY-MM-DD). The default is a Monday.
    #[arg(long, default_value = "2026-01-05")]
    start_date: String,
    #[arg(long, default_value_t = SD.days)]
    days: u32,
    /// Minutes between rows (must divide 1440).
    #[arg(long, default_value_t = SD.step_minutes)]
    step_minutes: u32,
    #[arg(long, default_value_t = SD.n_bins)]
    bins: usize,
    #[arg(long, default_value_t = SD.freq_start_hz)]
    freq_start_hz: f64,
    #[arg(long, default_value_t = SD.freq_step_hz)]
    freq_step_hz: f64,
    /// Fixed local time offset used for hour-of-day and day boundaries.
    #[arg(long, default_value_t = SD.tz_offset_minutes, allow_hyphen_values = true)]
    tz_offset_minutes: i32,
    #[arg(long, default_value_t = SD.floor_db, allow_hyphen_values = true)]
    floor_db: f32,
    #[arg(long, default_value_t = SD.ripple_db)]
    ripple_db: f32,
    /// Per-cell measurement noise (dB, Gaussian).
    #[arg(long, default_value_t = SD.noise_sd_db)]
    noise_sd_db: f32,
    /// Per-row offset shared by all bins (dB standard deviation).
    #[arg(long, default_value_t = SD.row_jitter_db)]
    row_jitter_db: f32,
    /// Per-day offset shared by all rows of a day (dB standard deviation).
    #[arg(long, default_value_t = SD.day_jitter_db)]
    day_jitter_db: f32,
    /// Number of always-on carriers.
    #[arg(long, default_value_t = SD.carriers)]
    carriers: usize,
    #[arg(long, default_value_t = Pair(SD.carrier_db.0, SD.carrier_db.1))]
    carrier_db: Pair<f32>,
    /// Number of busy bands whose floor and occupancy follow the activity profile.
    #[arg(long, default_value_t = SD.busy_bands)]
    busy_bands: usize,
    #[arg(long, default_value_t = Pair(SD.busy_bw_bins.0, SD.busy_bw_bins.1))]
    busy_bw_bins: Pair<usize>,
    #[arg(long, default_value_t = Pair(SD.busy_level_db.0, SD.busy_level_db.1))]
    busy_level_db: Pair<f32>,
    /// Occupancy probability at activity 0 and at activity 1.
    #[arg(long, default_value_t = Pair(SD.busy_p.0, SD.busy_p.1))]
    busy_p: Pair<f64>,
    #[arg(long, default_value_t = SD.busy_dwell_minutes)]
    busy_dwell_minutes: f64,
    /// Daily-cycle strength in [0, 1]; 0 disables the daily cycle (same mean activity).
    #[arg(long, default_value_t = SD.diurnal_strength)]
    diurnal_strength: f64,
    /// Daily peak sharpness k >= 1 (activity profile raised to the power k; 1 = cosine).
    #[arg(long, default_value_t = SD.diurnal_sharpness)]
    diurnal_sharpness: u32,
    /// Busy-band floor rise at activity 1 (dB).
    #[arg(long, default_value_t = SD.diurnal_rise_db)]
    diurnal_rise_db: f32,
    #[arg(long, default_value_t = SD.peak_hour)]
    peak_hour: f64,
    /// Activity multiplier on Saturday and Sunday; 1 disables the weekly pattern.
    #[arg(long, default_value_t = SD.weekend_factor)]
    weekend_factor: f64,
    /// Linear floor drift (dB per day); 0 disables it.
    #[arg(long, default_value_t = SD.drift_db_per_day, allow_hyphen_values = true)]
    drift_db_per_day: f32,
    /// Number of intermittent-transmitter channels; 0 disables them.
    #[arg(long, default_value_t = SD.intermittent_channels)]
    intermittent_channels: usize,
    #[arg(long, default_value_t = SD.intermittent_rate_per_day)]
    intermittent_rate_per_day: f64,
    #[arg(long, default_value_t = Pair(SD.intermittent_db.0, SD.intermittent_db.1))]
    intermittent_db: Pair<f32>,
    #[arg(long, default_value_t = Pair(SD.intermittent_minutes.0, SD.intermittent_minutes.1))]
    intermittent_minutes: Pair<u32>,
    /// Number of whole-row missing segments; 0 disables them.
    #[arg(long, default_value_t = SD.missing_segments)]
    missing_segments: usize,
    #[arg(long, default_value_t = Pair(SD.missing_hours.0, SD.missing_hours.1))]
    missing_hours: Pair<f64>,
    /// Store linear power instead of dB.
    #[arg(long)]
    linear: bool,
}

#[derive(Args)]
struct DeltaGateArgs {
    /// Long-term PSD series (.wmpsd, docs/v0.3/harness.md).
    #[arg(long)]
    input: PathBuf,
    /// Also write the full report as pretty-printed JSON.
    #[arg(long)]
    out: Option<PathBuf>,
    /// Per-tile false-alarm rate of the primary metric (Section 7.1).
    #[arg(long, default_value_t = wavemanta_core::delta::gate::protocol::ALPHA)]
    alpha: f64,
    /// Day-block bootstrap replicates (Section 8.1).
    #[arg(long, default_value_t = wavemanta_core::delta::gate::protocol::BOOT_REPS)]
    bootstrap: usize,
    /// Worker threads (default: available parallelism).
    #[arg(long)]
    threads: Option<usize>,
    /// Quantization step q of the stored values, in dB (§5.0: σ_min = max(q, 0.1 dB)). 0 if unquantized.
    #[arg(long, default_value_t = 0.0)]
    quant_step_db: f64,
    /// Public holidays, one YYYY-MM-DD per line (`#` starts a comment). They count as weekend days
    /// for T1 cells, the validity rule and the bootstrap strata (§2.2).
    #[arg(long)]
    holidays: Option<PathBuf>,
}

#[derive(Args)]
struct GateCommonArgs {
    /// Long-term PSD series (.wmpsd).
    #[arg(long)]
    input: PathBuf,
    /// Pre-registration file (hashed into the records).
    #[arg(long)]
    prereg: PathBuf,
    /// Public holidays, one YYYY-MM-DD per line (`#` comments).
    #[arg(long)]
    holidays: Option<PathBuf>,
    /// Quantization step of the stored values, dB (Section 5.0).
    #[arg(long, default_value_t = 0.0)]
    quant_step_db: f64,
    /// Per-tile false-alarm rate (Section 7.1). Must match the tuning record at evaluation.
    #[arg(long, default_value_t = wavemanta_core::delta::gate::protocol::ALPHA)]
    alpha: f64,
    /// Day-block bootstrap replicates (Section 8.1). Must match the tuning record at evaluation.
    #[arg(long, default_value_t = wavemanta_core::delta::gate::protocol::BOOT_REPS)]
    bootstrap: usize,
    /// Worker threads (default: available parallelism).
    #[arg(long)]
    threads: Option<usize>,
}

#[derive(Args)]
struct DeltaTuneArgs {
    #[command(flatten)]
    common: GateCommonArgs,
    /// Output directory: `tuning.json` and `schedules.json` are written here.
    #[arg(long)]
    out_dir: PathBuf,
}

#[derive(Args)]
struct DeltaFreezeArgs {
    #[arg(long)]
    prereg: PathBuf,
    #[arg(long)]
    tuning: PathBuf,
    #[arg(long)]
    schedules: PathBuf,
    #[arg(long)]
    holidays: Option<PathBuf>,
    /// Commit hash to record. Default: `git rev-parse HEAD` in the current directory.
    #[arg(long)]
    commit: Option<String>,
    #[arg(long)]
    out: PathBuf,
}

#[derive(Args)]
struct DeltaEvaluateArgs {
    #[command(flatten)]
    common: GateCommonArgs,
    #[arg(long)]
    tuning: PathBuf,
    #[arg(long)]
    schedules: PathBuf,
    #[arg(long)]
    freeze: PathBuf,
    /// Full report as JSON.
    #[arg(long)]
    out: Option<PathBuf>,
}

#[derive(Args)]
struct DeltaAdaptNistArgs {
    /// Concatenated daily CSV stream: a file path, or `-` for standard input (for example
    /// `bsdtar -xOzf 00.tar.gz | wavemanta delta-adapt-nist --input - ...`). Never unpacked to disk.
    #[arg(long)]
    input: String,
    /// Output .wmpsd path. A sidecar `<out>.adapter.json` with the counts is written next to it.
    #[arg(long)]
    out: PathBuf,
    /// Values are read only for local dates before this date (YYYY-MM-DD). Rows from this date on
    /// are parsed for time and frequency only (draft 0.4 Section 0, freeze). Required on purpose.
    #[arg(long)]
    value_cutoff_date: String,
    /// Keep only local dates on or after this date (YYYY-MM-DD). Rows before it are dropped before power is read.
    #[arg(long)]
    start_date: Option<String>,
    /// Keep only local dates on or before this date (YYYY-MM-DD). Rows after it are dropped before power is read.
    #[arg(long)]
    end_date: Option<String>,
    /// Channel centre frequencies in MHz (ascending, uniform spacing).
    #[arg(long, value_delimiter = ',', default_values_t = [2412.0f64, 2437.0, 2462.0])]
    channels_mhz: Vec<f64>,
    /// Local time zone: `America/Denver` (default) or `UTC`.
    #[arg(long, default_value = "America/Denver")]
    tz: String,
}

#[derive(Args)]
struct DeltaEvalArgs {
    /// Long-term PSD series (.wmpsd, docs/v0.3/harness.md).
    #[arg(long)]
    input: PathBuf,
    /// Also write the full report as pretty-printed JSON.
    #[arg(long)]
    out: Option<PathBuf>,
    /// Write per-tile scores as JSON lines (negatives from clean data, positives from injected data).
    #[arg(long)]
    tiles_out: Option<PathBuf>,
    #[arg(long, default_value_t = 14)]
    train_days: u32,
    /// Days between training and evaluation (>= 1).
    #[arg(long, default_value_t = 1)]
    gap_days: u32,
    /// Limit the evaluation period (default: all remaining days).
    #[arg(long)]
    eval_days: Option<u32>,
    /// Baselines to compare; differences are reported against the first one.
    #[arg(
        long,
        value_delimiter = ',',
        default_value = "b0-static,t1-diurnal,t2-recent"
    )]
    baselines: Vec<BaselineSpec>,
    /// Lower bound on the robust scale (dB), a numerical guard.
    #[arg(long, default_value_t = 0.1)]
    min_scale_db: f32,
    /// Minimum valid samples for a location/scale estimate.
    #[arg(long, default_value_t = 8)]
    min_samples: usize,
    /// T1: pool weekdays and weekends.
    #[arg(long)]
    t1_no_weekend: bool,
    #[arg(long, default_value_t = 2.0)]
    t2_half_life_hours: f64,
    #[arg(long, default_value_t = 6.0)]
    t2_window_hours: f64,
    /// T2: leave observations with z >= this value out of the update.
    #[arg(long, allow_hyphen_values = true)]
    t2_exclude_z: Option<f32>,
    #[arg(long, default_value_t = 8)]
    tile_bins: usize,
    /// Tile duration in minutes (must divide 1440).
    #[arg(long, default_value_t = 15)]
    tile_minutes: u32,
    /// Tile score: mean or max of the cell z-scores.
    #[arg(long, default_value = "mean")]
    tile_score: TileScore,
    #[arg(long, default_value_t = 0.5)]
    min_valid_frac: f64,
    /// A tile is positive when one emitter covers at least this fraction of its valid cells.
    #[arg(long, default_value_t = 0.5)]
    pos_cover: f64,
    #[arg(long, default_value_t = 24)]
    inject_per_day: usize,
    /// Per-bin SNR levels relative to the local background (dB).
    #[arg(
        long,
        value_delimiter = ',',
        allow_hyphen_values = true,
        default_value = "-9,-6,-3,0,3,6"
    )]
    snr_db: Vec<f32>,
    #[arg(long, default_value = "8:16")]
    inject_bw_bins: Pair<usize>,
    #[arg(long, default_value = "20:60")]
    inject_minutes: Pair<u32>,
    /// Drop an emitter when more than this fraction of its footprint is missing.
    #[arg(long, default_value_t = 0.5)]
    inject_max_missing: f64,
    /// Fixed false-alarm rates at which recall is reported.
    #[arg(long, value_delimiter = ',', default_value = "0.001,0.01")]
    far: Vec<f64>,
    #[arg(long, default_value_t = 0.01)]
    pauc_max_far: f64,
    #[arg(long, default_value_t = 1000)]
    bootstrap: usize,
    #[arg(long, default_value_t = 1)]
    block_days: usize,
    /// Resampling unit: day (blocks of days) or tile (independent tiles, diagnostic only).
    #[arg(long, default_value = "day")]
    bootstrap_unit: BootstrapUnit,
    #[arg(long, default_value_t = 0.95)]
    ci_level: f64,
    #[arg(long, default_value_t = 1)]
    seed: u64,
}

#[derive(Args)]
struct SnrArgs {
    #[arg(long)]
    input: PathBuf,
    #[arg(long)]
    fs: f64,
    /// Noise-floor increases to test, in dB (comma separated).
    #[arg(long, value_delimiter = ',', default_value = "0,5,10,15,20,25,30")]
    deltas: Vec<f64>,
    #[arg(long, default_value_t = 1024)]
    nfft: usize,
    #[arg(long, default_value_t = 1 << 20)]
    chunk: usize,
    #[arg(long, default_value_t = 16)]
    group_bins: usize,
    #[arg(long, default_value_t = 10.0)]
    threshold_db: f32,
    /// Clean-recording tiles at least this far above the frame floor are pseudo-positives.
    #[arg(long, default_value_t = 20.0)]
    pos_db: f32,
    /// Clean-recording tiles at most this far above the frame floor are pseudo-negatives.
    #[arg(long, default_value_t = 3.0)]
    neg_db: f32,
    #[arg(long, default_value_t = 1)]
    seed: u64,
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

/// 의사 정답 기반 SNR 스윕.
/// 1) 원본으로 타일별 의사 정답을 만든다: 바닥 대비 ≥ pos_db → 양성, ≤ neg_db → 음성, 그 사이는 제외.
/// 2) 원본에 결정적 복소 백색잡음을 더해 잡음 밀도를 Δ dB 올리고, 같은 탐지기로 재현율·오탐률을 센다.
///    잡음 밀도 추정: 백색잡음 periodogram bin 은 지수분포라 중앙값 = ln2 · 평균 →
///    밀도 ≈ (프레임 바닥들의 중앙값) / ln2. 추가 전력 = 밀도 · fs · (10^(Δ/10) − 1).
fn snr_sweep(a: SnrArgs) -> Res<()> {
    let cfg = StftConfig {
        nfft: a.nfft,
        hop: a.nfft / 2,
        fs: a.fs,
    };
    let det_cfg = DetectorConfig {
        group_bins: a.group_bins,
        threshold_db: a.threshold_db,
    };
    let pos_ratio = 10f32.powf(a.pos_db / 10.0);
    let neg_ratio = 10f32.powf(a.neg_db / 10.0);

    // 1) 원본 → 의사 정답(1 양성, -1 음성, 0 제외), 프레임 바닥 수집
    let mut labels: Vec<i8> = Vec::new();
    let mut floors: Vec<f32> = Vec::new();
    let mut clean_hits = 0u64;
    {
        let mut stft = PsdStft::new(cfg)?;
        let mut det = Detector::new(det_cfg)?;
        let thr = det.threshold_ratio();
        let mut means = Vec::new();
        let mut reader = IqReader::new(File::open(&a.input)?, a.chunk);
        let mut chunk = Vec::new();
        while reader.read_chunk(&mut chunk)? > 0 {
            stft.push(&chunk, |_, f| {
                let floor = det.tile_means(f.lin, &mut means);
                floors.push(floor);
                for &m in &means {
                    labels.push(if m >= floor * pos_ratio {
                        1
                    } else if m <= floor * neg_ratio {
                        -1
                    } else {
                        0
                    });
                    clean_hits += (m >= floor * thr) as u64;
                }
            });
        }
    }
    let positives = labels.iter().filter(|&&l| l == 1).count() as u64;
    let negatives = labels.iter().filter(|&&l| l == -1).count() as u64;
    let mut sorted = floors.clone();
    sorted.sort_by(f32::total_cmp);
    let median_floor = sorted[sorted.len() / 2] as f64;
    let noise_density = median_floor / std::f64::consts::LN_2;

    for &delta in &a.deltas {
        let add_power = noise_density * a.fs * (10f64.powf(delta / 10.0) - 1.0);
        let mut synth = Synth::new(a.seed);
        let mut stft = PsdStft::new(cfg)?;
        let mut det = Detector::new(det_cfg)?;
        let thr = det.threshold_ratio();
        let mut means = Vec::new();
        let mut reader = IqReader::new(File::open(&a.input)?, a.chunk);
        let mut chunk = Vec::new();
        let (mut tp, mut fp_neg, mut det_all, mut idx) = (0u64, 0u64, 0u64, 0usize);
        while reader.read_chunk(&mut chunk)? > 0 {
            if add_power > 0.0 {
                let noise = synth.generate(chunk.len(), a.fs, &[], 10.0 * add_power.log10());
                for (x, n) in chunk.iter_mut().zip(&noise) {
                    *x += *n;
                }
            }
            stft.push(&chunk, |_, f| {
                let floor = det.tile_means(f.lin, &mut means);
                for &m in &means {
                    let hit = m >= floor * thr;
                    det_all += hit as u64;
                    match labels[idx] {
                        1 => tp += hit as u64,
                        -1 => fp_neg += hit as u64,
                        _ => {}
                    }
                    idx += 1;
                }
            });
        }
        let line = serde_json::json!({
            "input": a.input.display().to_string(),
            "delta_db": delta,
            "added_noise_power": add_power,
            "noise_density_estimate": noise_density,
            "tiles": labels.len(),
            "pseudo_positives": positives,
            "pseudo_negatives": negatives,
            "recall": if positives > 0 { Some(tp as f64 / positives as f64) } else { None },
            "false_positive_rate_on_negatives": if negatives > 0 { Some(fp_neg as f64 / negatives as f64) } else { None },
            "detected_tiles": det_all,
            "clean_detected_tiles": clean_hits,
            "params": { "nfft": a.nfft, "group_bins": a.group_bins, "threshold_db": a.threshold_db,
                        "pos_db": a.pos_db, "neg_db": a.neg_db, "seed": a.seed },
        });
        println!("{line}");
    }
    Ok(())
}

fn delta_synth(a: DeltaSynthArgs) -> Res<()> {
    let c = SynthConfig {
        seed: a.seed,
        start_day: parse_date(&a.start_date)?,
        days: a.days,
        step_minutes: a.step_minutes,
        n_bins: a.bins,
        freq_start_hz: a.freq_start_hz,
        freq_step_hz: a.freq_step_hz,
        tz_offset_minutes: a.tz_offset_minutes,
        floor_db: a.floor_db,
        ripple_db: a.ripple_db,
        noise_sd_db: a.noise_sd_db,
        row_jitter_db: a.row_jitter_db,
        day_jitter_db: a.day_jitter_db,
        carriers: a.carriers,
        carrier_db: (a.carrier_db.0, a.carrier_db.1),
        busy_bands: a.busy_bands,
        busy_bw_bins: (a.busy_bw_bins.0, a.busy_bw_bins.1),
        busy_level_db: (a.busy_level_db.0, a.busy_level_db.1),
        busy_p: (a.busy_p.0, a.busy_p.1),
        busy_dwell_minutes: a.busy_dwell_minutes,
        diurnal_strength: a.diurnal_strength,
        diurnal_sharpness: a.diurnal_sharpness,
        diurnal_rise_db: a.diurnal_rise_db,
        peak_hour: a.peak_hour,
        weekend_factor: a.weekend_factor,
        drift_db_per_day: a.drift_db_per_day,
        intermittent_channels: a.intermittent_channels,
        intermittent_rate_per_day: a.intermittent_rate_per_day,
        intermittent_db: (a.intermittent_db.0, a.intermittent_db.1),
        intermittent_minutes: (a.intermittent_minutes.0, a.intermittent_minutes.1),
        missing_segments: a.missing_segments,
        missing_hours: (a.missing_hours.0, a.missing_hours.1),
        ..SD
    };
    let s = dsynth::generate(&c)?;
    let unit = if a.linear { Unit::Linear } else { Unit::Db };
    s.save(&a.out, unit)?;
    let missing_rows = (0..s.n_rows())
        .filter(|&r| s.row(r).iter().all(|v| v.is_nan()))
        .count();
    let summary = serde_json::json!({
        "out": a.out, "rows": s.n_rows(), "bins": s.n_bins, "missing_rows": missing_rows,
        "unit": unit, "source": s.source,
    });
    println!("{summary}");
    Ok(())
}

fn delta_adapt_nist(a: DeltaAdaptNistArgs) -> Res<()> {
    use wavemanta_core::delta::adapt_nist::{AdapterOptions, adapt};
    use wavemanta_core::delta::tz::Tz;
    let tz = match a.tz.as_str() {
        "America/Denver" => Tz::AmericaDenver,
        "UTC" => Tz::Fixed(0),
        other => {
            return Err(format!("unsupported --tz {other} (use America/Denver or UTC)").into());
        }
    };
    let day = parse_date(&a.value_cutoff_date)?;
    let opts = AdapterOptions {
        channels_mhz: a.channels_mhz.clone(),
        value_cutoff_day: day,
        value_cutoff_label: a.value_cutoff_date.clone(),
        tz,
        window: match (&a.start_date, &a.end_date) {
            (None, None) => None,
            (s, e) => Some((
                match s {
                    Some(s) => parse_date(s)?,
                    None => i64::MIN,
                },
                match e {
                    Some(e) => parse_date(e)?,
                    None => i64::MAX,
                },
            )),
        },
    };
    let (series, report) = if a.input == "-" {
        adapt(std::io::stdin().lock(), &opts)?
    } else {
        let f = std::io::BufReader::new(File::open(&a.input)?);
        adapt(f, &opts)?
    };
    series.save(&a.out, Unit::Db)?;
    let sidecar = serde_json::json!({
        "adapter": wavemanta_core::delta::adapt_nist::ADAPTER_NAME,
        "input": a.input,
        "output": a.out.display().to_string(),
        "value_cutoff_local_date": a.value_cutoff_date,
        "window_start": a.start_date,
        "window_end": a.end_date,
        "channels_mhz": a.channels_mhz,
        "tz": tz.name(),
        "report": report,
    });
    let mut side = a.out.clone().into_os_string();
    side.push(".adapter.json");
    std::fs::write(&side, serde_json::to_string_pretty(&sidecar)?)?;
    println!("{sidecar}");
    Ok(())
}

fn gate_opts(c: &GateCommonArgs) -> Res<wavemanta_core::delta::gate::protocol::GateOptions> {
    use wavemanta_core::delta::gate::protocol::GateOptions;
    let mut opts = GateOptions {
        alpha: c.alpha,
        reps: c.bootstrap,
        quant_step_db: c.quant_step_db,
        holidays: match &c.holidays {
            Some(p) => read_holidays(p)?,
            None => Vec::new(),
        },
        ..GateOptions::default()
    };
    if let Some(t) = c.threads {
        opts.threads = t.max(1);
    }
    Ok(opts)
}

/// 합성이 아닌 입력은 공휴일 목록이 있어야 한다(목록이 평가 유효성 규칙 §3 과 T1 칸에 들어간다).
fn require_holidays_for_real_input(s: &PsdSeries, c: &GateCommonArgs) -> Res<()> {
    if !wavemanta_core::delta::gate::protocol::is_synthetic(s) && c.holidays.is_none() {
        return Err("--holidays is required for non-synthetic input (the holiday list enters the cell map and the §3 validity rule)".into());
    }
    Ok(())
}

fn delta_tune(a: DeltaTuneArgs) -> Res<()> {
    use wavemanta_core::delta::{gate::protocol, sha256::sha256_hex};
    let c = &a.common;
    let s = PsdSeries::load(&c.input)?;
    require_holidays_for_real_input(&s, c)?;
    let opts = gate_opts(c)?;
    let out = protocol::tune(&s, &opts)?;
    let mut record = out.record;
    record["prereg_sha256"] = serde_json::json!(sha256_hex(&std::fs::read(&c.prereg)?));
    record["input_sha256"] = serde_json::json!(sha256_hex(&std::fs::read(&c.input)?));
    if let Some(h) = &c.holidays {
        record["holidays_sha256"] = serde_json::json!(sha256_hex(&std::fs::read(h)?));
    }
    std::fs::create_dir_all(&a.out_dir)?;
    let rec_path = a.out_dir.join("tuning.json");
    let sch_path = a.out_dir.join("schedules.json");
    std::fs::write(&rec_path, serde_json::to_string_pretty(&record)?)?;
    std::fs::write(&sch_path, serde_json::to_string_pretty(&out.schedules)?)?;
    println!(
        "tuning record: {}\nschedules: {}\nselections: {}",
        rec_path.display(),
        sch_path.display(),
        record["selections"]
    );
    Ok(())
}

fn delta_freeze(a: DeltaFreezeArgs) -> Res<()> {
    use wavemanta_core::delta::gate::freeze::{FreezeInputs, freeze_record};
    let commit = match a.commit {
        Some(c) => c,
        None => {
            let out = std::process::Command::new("git")
                .args(["rev-parse", "HEAD"])
                .output()?;
            if !out.status.success() {
                return Err("git rev-parse HEAD failed; pass --commit".into());
            }
            String::from_utf8(out.stdout)?.trim().to_string()
        }
    };
    let hol = match &a.holidays {
        Some(p) => Some(std::fs::read(p)?),
        None => None,
    };
    // 튜닝 때와 다른 휴일 파일로는 동결하지 않는다(평가 단계는 날짜 목록도 따로 대조한다)
    let tuning_bytes = std::fs::read(&a.tuning)?;
    let tuning: serde_json::Value = serde_json::from_slice(&tuning_bytes)?;
    let recorded = tuning.get("holidays_sha256").and_then(|v| v.as_str());
    let given = hol
        .as_deref()
        .map(wavemanta_core::delta::sha256::sha256_hex);
    if recorded != given.as_deref() {
        return Err(
            "REJECT: the holiday file differs from the one hashed in the tuning record".into(),
        );
    }
    let rec = freeze_record(
        &FreezeInputs {
            prereg: &std::fs::read(&a.prereg)?,
            tuning: &tuning_bytes,
            schedules: &std::fs::read(&a.schedules)?,
            holidays: hol.as_deref(),
        },
        &commit,
    );
    std::fs::write(&a.out, serde_json::to_string_pretty(&rec)?)?;
    println!("{rec}");
    Ok(())
}

fn delta_evaluate(a: DeltaEvaluateArgs) -> Res<()> {
    use wavemanta_core::delta::gate::{
        freeze::{FreezeInputs, verify},
        protocol,
    };
    let c = &a.common;
    let opts = gate_opts(c)?;
    let freeze: serde_json::Value = serde_json::from_slice(&std::fs::read(&a.freeze)?)?;
    let tuning_bytes = std::fs::read(&a.tuning)?;
    let sched_bytes = std::fs::read(&a.schedules)?;
    let hol = match &c.holidays {
        Some(p) => Some(std::fs::read(p)?),
        None => None,
    };
    verify(
        &freeze,
        &FreezeInputs {
            prereg: &std::fs::read(&c.prereg)?,
            tuning: &tuning_bytes,
            schedules: &sched_bytes,
            holidays: hol.as_deref(),
        },
    )?;
    let record: serde_json::Value = serde_json::from_slice(&tuning_bytes)?;
    let schedules: serde_json::Value = serde_json::from_slice(&sched_bytes)?;
    let s = PsdSeries::load(&c.input)?;
    require_holidays_for_real_input(&s, c)?;
    let report = protocol::evaluate(&s, &opts, &record, &schedules)?;
    let mut v = report.json;
    if let Some(a) = v.get_mut("scope").and_then(|s| s.as_array_mut()) {
        a.insert(
            0,
            serde_json::json!(
                "freeze record verified: sha256 of the prereg, tuning record, schedules and holiday list match"
            ),
        );
    }
    v["input"] = serde_json::json!(c.input.display().to_string());
    v["input_sha256"] = serde_json::json!(wavemanta_core::delta::sha256::sha256_hex(
        &std::fs::read(&c.input)?
    ));
    v["freeze_record"] = freeze.clone();
    if let Some(p) = &a.out {
        std::fs::write(p, serde_json::to_string_pretty(&v)?)?;
    }
    println!("{v}");
    Ok(())
}

fn read_holidays(path: &std::path::Path) -> Res<Vec<i64>> {
    let text = std::fs::read_to_string(path)?;
    let mut days = Vec::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        days.push(parse_date(line)?);
    }
    days.sort_unstable();
    days.dedup();
    Ok(days)
}

fn delta_gate(a: DeltaGateArgs) -> Res<()> {
    use wavemanta_core::delta::gate::protocol::{self, GateOptions};
    let s = PsdSeries::load(&a.input)?;
    let mut opts = GateOptions {
        alpha: a.alpha,
        reps: a.bootstrap,
        quant_step_db: a.quant_step_db,
        holidays: match &a.holidays {
            Some(p) => read_holidays(p)?,
            None => Vec::new(),
        },
        ..GateOptions::default()
    };
    if let Some(t) = a.threads {
        opts.threads = t.max(1);
    }
    let report = protocol::run(&s, &opts)?;
    let mut v = report.json;
    v["input"] = serde_json::json!(a.input.display().to_string());
    if let Some(p) = &a.out {
        std::fs::write(p, serde_json::to_string_pretty(&v)?)?;
    }
    println!("{v}");
    Ok(())
}

fn delta_eval(a: DeltaEvalArgs) -> Res<()> {
    let s = PsdSeries::load(&a.input)?;
    let cfg = EvalConfig {
        train_days: a.train_days,
        gap_days: a.gap_days,
        eval_days: a.eval_days,
        baselines: a.baselines,
        baseline_params: BaselineParams {
            min_scale_db: a.min_scale_db,
            min_samples: a.min_samples,
            t1_split_weekend: !a.t1_no_weekend,
            t2_half_life_hours: a.t2_half_life_hours,
            t2_window_hours: a.t2_window_hours,
            t2_exclude_z: a.t2_exclude_z,
        },
        tiles: TileConfig {
            bins: a.tile_bins,
            minutes: a.tile_minutes,
            min_valid_frac: a.min_valid_frac,
            pos_cover: a.pos_cover,
            score: a.tile_score,
        },
        inject: InjectConfig {
            per_day: a.inject_per_day,
            snr_db: a.snr_db,
            bw_bins: (a.inject_bw_bins.0, a.inject_bw_bins.1),
            duration_minutes: (a.inject_minutes.0, a.inject_minutes.1),
            max_missing_frac: a.inject_max_missing,
            seed: a.seed,
        },
        fars: a.far,
        pauc_max_far: a.pauc_max_far,
        bootstrap: BootstrapConfig {
            replicates: a.bootstrap,
            block_days: a.block_days,
            unit: a.bootstrap_unit,
            level: a.ci_level,
            seed: a.seed,
        },
    };
    let names: Vec<&str> = cfg.baselines.iter().map(|b| b.name()).collect();
    let (report, tiles) = eval::run_detailed(&s, &cfg, a.tiles_out.is_some())?;
    if let Some(p) = &a.tiles_out {
        let mut w = BufWriter::new(File::create(p)?);
        for t in &tiles {
            let mut v = serde_json::to_value(t)?;
            let scores: serde_json::Map<String, serde_json::Value> = names
                .iter()
                .zip(&t.scores)
                .map(|(n, s)| (n.to_string(), serde_json::json!(s)))
                .collect();
            v["scores"] = serde_json::Value::Object(scores);
            serde_json::to_writer(&mut w, &v)?;
            w.write_all(b"\n")?;
        }
        w.flush()?;
    }
    let mut v = serde_json::to_value(&report)?;
    v["input"] = serde_json::json!(a.input.display().to_string());
    if let Some(p) = &a.out {
        std::fs::write(p, serde_json::to_string_pretty(&v)?)?;
    }
    println!("{v}");
    Ok(())
}

fn main() -> ExitCode {
    let r = match Cli::parse().cmd {
        Cmd::Synth(a) => synth(a),
        Cmd::Psd(a) => psd(a),
        Cmd::SnrSweep(a) => snr_sweep(a),
        Cmd::DeltaSynth(a) => delta_synth(*a),
        Cmd::DeltaEval(a) => delta_eval(*a),
        Cmd::DeltaGate(a) => delta_gate(*a),
        Cmd::DeltaTune(a) => delta_tune(*a),
        Cmd::DeltaFreeze(a) => delta_freeze(*a),
        Cmd::DeltaEvaluate(a) => delta_evaluate(*a),
        Cmd::DeltaAdaptNist(a) => delta_adapt_nist(*a),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
