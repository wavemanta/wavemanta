//! 전체 파이프라인 벤치마크(docs/benchmarks/CONTRACT.md).
//!
//! 파이프라인: 파일 읽기 → IQ 디코딩 → STFT/PSD(dB) → 에너지 탐지 → 결과 싱크(체크섬).
//! 지연 경계: 청크 하나를 읽기 시작한 순간부터 그 청크로 완성된 모든 프레임의 탐지가 끝난 순간까지.
//! 정합성은 여기서 재지 않는다. reference/psd_reference.py 결과를 --correctness 로 받아 보고서에 싣는다.

use clap::Parser;
use serde::Serialize;
use std::fs::File;
use std::path::PathBuf;
use std::process::{Command, ExitCode};
use std::time::Instant;
use wavemanta_core::detect::{Detector, DetectorConfig};
use wavemanta_core::iq::{BYTES_PER_SAMPLE, IqReader};
use wavemanta_core::stft::{PsdStft, StftConfig};

#[derive(Parser)]
#[command(
    name = "wavemanta-bench",
    version,
    about = "Full-pipeline benchmark (CONTRACT.md)"
)]
struct Args {
    #[arg(long)]
    input: PathBuf,
    /// Sample rate in Hz.
    #[arg(long)]
    fs: f64,
    #[arg(long, default_value_t = 1024)]
    nfft: usize,
    #[arg(long)]
    hop: Option<usize>,
    #[arg(long, default_value_t = 1 << 20)]
    chunk: usize,
    #[arg(long, default_value_t = 16)]
    group_bins: usize,
    #[arg(long, default_value_t = 10.0)]
    threshold_db: f32,
    /// Skip detection: STFT/PSD (dB) only, for comparisons with engines that have no equivalent detector.
    #[arg(long)]
    no_detect: bool,
    /// Measured runs (one extra warm-up run is discarded).
    #[arg(long, default_value_t = 5)]
    runs: usize,
    /// Dataset id and revision to record, e.g. "RFUAV@d918681".
    #[arg(long)]
    dataset: Option<String>,
    /// JSON file produced by reference/psd_reference.py for the same input and parameters.
    #[arg(long)]
    correctness: Option<PathBuf>,
}

#[derive(Serialize)]
struct Run {
    wall_s: f64,
    samples: u64,
    frames: u64,
    detections: u64,
    samples_per_s: f64,
    bytes_per_s: f64,
    real_time_factor: f64,
    chunk_latency_ms: Latency,
    checksum: f64,
}

#[derive(Serialize)]
struct Latency {
    count: usize,
    p50: f64,
    p99: f64,
    /// 표본이 1000개 미만이면 null(통계적으로 의미 없음).
    p999: Option<f64>,
    max: f64,
}

#[derive(Serialize)]
struct Report {
    contract: &'static str,
    input: String,
    input_bytes: u64,
    dataset: Option<String>,
    workload: serde_json::Value,
    runs: Vec<Run>,
    median_samples_per_s: f64,
    median_real_time_factor: f64,
    resource: Resource,
    correctness: serde_json::Value,
    environment: serde_json::Value,
}

#[derive(Serialize)]
struct Resource {
    peak_rss_bytes: u64,
    /// (user + sys CPU 시간) / 측정 구간 벽시계 시간. 1.0 = 코어 하나를 꽉 씀.
    cpu_utilization: f64,
    gpu_memory: &'static str,
}

fn percentile(sorted: &[f64], q: f64) -> f64 {
    let idx = ((sorted.len() as f64 - 1.0) * q).round() as usize;
    sorted[idx]
}

fn run_once(
    a: &Args,
    cfg: StftConfig,
    det_cfg: DetectorConfig,
) -> Result<Run, Box<dyn std::error::Error>> {
    let mut stft = PsdStft::new(cfg)?;
    let mut det = Detector::new(det_cfg)?;
    let mut reader = IqReader::new(File::open(&a.input)?, a.chunk);
    let mut chunk = Vec::new();
    let mut lat = Vec::new();
    let (mut checksum, mut detections) = (0f64, 0u64);
    // 루프 밖 지역 값으로 둔다(클로저 안에서 a.no_detect 를 매번 읽으면 1.9 % 느려졌다).
    let detect = !a.no_detect;
    let t0 = Instant::now();
    loop {
        let tc = Instant::now();
        if reader.read_chunk(&mut chunk)? == 0 {
            break;
        }
        stft.push(&chunk, |i, frame| {
            // 최적화로 계산이 사라지지 않도록 결과를 싱크에 접는다.
            checksum += frame.db[frame.db.len() / 2] as f64;
            if detect {
                det.process(i, frame.lin, |t| {
                    detections += 1;
                    checksum += t.power_db as f64;
                });
            }
        });
        lat.push(tc.elapsed().as_secs_f64() * 1e3);
    }
    let wall = t0.elapsed().as_secs_f64();
    let samples = reader.total_samples();
    lat.sort_by(f64::total_cmp);
    let chunk_latency_ms = if lat.is_empty() {
        Latency {
            count: 0,
            p50: 0.0,
            p99: 0.0,
            p999: None,
            max: 0.0,
        }
    } else {
        Latency {
            count: lat.len(),
            p50: percentile(&lat, 0.5),
            p99: percentile(&lat, 0.99),
            p999: (lat.len() >= 1000).then(|| percentile(&lat, 0.999)),
            max: *lat.last().unwrap(),
        }
    };
    Ok(Run {
        wall_s: wall,
        samples,
        frames: stft.frames_emitted(),
        detections,
        samples_per_s: samples as f64 / wall,
        bytes_per_s: (samples * BYTES_PER_SAMPLE as u64) as f64 / wall,
        real_time_factor: (samples as f64 / cfg.fs) / wall,
        chunk_latency_ms,
        checksum,
    })
}

fn cmd(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program).args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn rusage() -> (u64, f64) {
    // SAFETY: getrusage 는 넘긴 구조체만 채운다.
    let mut ru: libc::rusage = unsafe { std::mem::zeroed() };
    unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut ru) };
    let cpu = ru.ru_utime.tv_sec as f64
        + ru.ru_utime.tv_usec as f64 * 1e-6
        + ru.ru_stime.tv_sec as f64
        + ru.ru_stime.tv_usec as f64 * 1e-6;
    // macOS 는 바이트, Linux 는 KiB 단위다.
    let rss = if cfg!(target_os = "macos") {
        ru.ru_maxrss as u64
    } else {
        ru.ru_maxrss as u64 * 1024
    };
    (rss, cpu)
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

fn main() -> ExitCode {
    let a = Args::parse();
    match run(&a) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(a: &Args) -> Result<(), Box<dyn std::error::Error>> {
    if a.runs == 0 {
        return Err("--runs must be >= 1".into());
    }
    let cfg = StftConfig {
        nfft: a.nfft,
        hop: a.hop.unwrap_or(a.nfft / 2),
        fs: a.fs,
    };
    let det_cfg = DetectorConfig {
        group_bins: a.group_bins,
        threshold_db: a.threshold_db,
    };
    if cfg!(debug_assertions) {
        eprintln!("warning: debug build; numbers are not representative (use --release)");
    }
    run_once(a, cfg, det_cfg)?; // 워밍업(페이지 캐시·FFT 플랜), 버린다.
    let (_, cpu0) = rusage();
    let t0 = Instant::now();
    let mut runs = Vec::with_capacity(a.runs);
    for _ in 0..a.runs {
        runs.push(run_once(a, cfg, det_cfg)?);
    }
    let wall = t0.elapsed().as_secs_f64();
    let (rss, cpu1) = rusage();

    let correctness = match &a.correctness {
        Some(p) => serde_json::from_str(&std::fs::read_to_string(p)?)?,
        None => serde_json::Value::String("unmeasured".into()),
    };
    let dirty = cmd("git", &["status", "--porcelain"]).is_some_and(|s| !s.is_empty());
    let environment = serde_json::json!({
        "cpu": cmd("sysctl", &["-n", "machdep.cpu.brand_string"]),
        "ram_bytes": cmd("sysctl", &["-n", "hw.memsize"]).and_then(|s| s.parse::<u64>().ok()),
        "os": cmd("uname", &["-sr"]),
        "rustc": cmd("rustc", &["-V"]),
        "profile": if cfg!(debug_assertions) { "debug" } else { "release" },
        "flags": "profile.release: codegen-units=1, lto=thin; no target-cpu",
        "rustfft": "6.x (see Cargo.lock)",
        "commit": cmd("git", &["rev-parse", "HEAD"]),
        "dirty_worktree": dirty,
        "threads": 1,
    });
    let report = Report {
        contract: "docs/benchmarks/CONTRACT.md",
        input: a.input.display().to_string(),
        input_bytes: std::fs::metadata(&a.input)?.len(),
        dataset: a.dataset.clone(),
        workload: serde_json::json!({
            "fs": cfg.fs, "nfft": cfg.nfft, "hop": cfg.hop, "window": "hann (periodic)",
            "scaling": "density, dB", "sides": "two-sided, fftshifted", "chunk_samples": a.chunk,
            "detector": if a.no_detect { serde_json::Value::Null } else { serde_json::to_value(det_cfg)? },
            "latency_boundary": "chunk read start -> all frames completed by that chunk processed (PSD dB, plus detection unless --no-detect)",
        }),
        median_samples_per_s: median(runs.iter().map(|r| r.samples_per_s).collect()),
        median_real_time_factor: median(runs.iter().map(|r| r.real_time_factor).collect()),
        runs,
        resource: Resource {
            peak_rss_bytes: rss,
            cpu_utilization: (cpu1 - cpu0) / wall,
            gpu_memory: "not applicable (CPU only)",
        },
        correctness,
        environment,
    };
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
