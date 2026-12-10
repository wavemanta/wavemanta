//! V0.1 STFT/PSD 작업의 FutureSDR 구현(비교 전용).
//!
//! 작업(docs/benchmarks/CONTRACT.md): nfft 1024, periodic Hann, hop 512, density 스케일
//! 1/(fs·Σw²), 양측, fftshift, 10·log10(max(psd, 1e-30)).
//!
//! 흐름: FileSource → OverlapWindow(자체 블록) → Fft(내장) → 후처리 → NullSink/FileSink.
//! - stock: Fft 의 fft_shift 옵션과 내장 Apply, 표준 `log10`.
//! - tuned: Fft 는 shift 없이, ApplyNM 하나에서 shift·전력·dB 를 합치고 WaveManta 의 `db10` 사용.

use anyhow::{Result, bail};
use futuresdr::blocks::{Apply, ApplyNM, Fft, FftDirection, FileSink, FileSource, NullSink};
use futuresdr::runtime::dev::prelude::*;
use futuresdr::runtime::scheduler::SmolScheduler;
use std::time::Instant;
use wavemanta_core::stft::{PSD_FLOOR, db10, hann_periodic};

const NFFT: usize = 1024;
const HOP: usize = 512;

/// 겹치는 프레임을 만들고 창을 곱한다. FutureSDR 에는 겹침 블록이 없어 직접 만든다.
#[derive(Block)]
struct OverlapWindow {
    #[input]
    input: DefaultCpuReader<Complex32>,
    #[output]
    output: DefaultCpuWriter<Complex32>,
    window: Vec<f32>,
}

impl OverlapWindow {
    fn new() -> Self {
        let mut input = DefaultCpuReader::<Complex32>::default();
        input.set_min_items(NFFT);
        let mut output = DefaultCpuWriter::<Complex32>::default();
        output.set_min_items(NFFT);
        Self {
            input,
            output,
            window: hann_periodic(NFFT),
        }
    }
}

impl Kernel for OverlapWindow {
    async fn work(
        &mut self,
        io: &mut WorkIo,
        _mo: &mut MessageOutputs,
        _meta: &BlockMeta,
    ) -> Result<()> {
        let finished = self.input.finished();
        let i = self.input.slice();
        let o = self.output.slice();
        let in_frames = if i.len() >= NFFT {
            (i.len() - NFFT) / HOP + 1
        } else {
            0
        };
        let out_frames = o.len() / NFFT;
        let m = in_frames.min(out_frames);
        for f in 0..m {
            let src = &i[f * HOP..f * HOP + NFFT];
            for ((d, s), w) in o[f * NFFT..(f + 1) * NFFT]
                .iter_mut()
                .zip(src)
                .zip(&self.window)
            {
                *d = s * *w;
            }
        }
        if m > 0 {
            self.input.consume(m * HOP);
            self.output.produce(m * NFFT);
        }
        // m = min(입력, 출력)이라 한 번에 처리할 수 있는 만큼은 이미 처리했다. 공간이나 입력이 생기면
        // 런타임이 다시 깨우므로 call_again 을 세우지 않는다(세우면 출력이 찼을 때 빈 반복을 돈다).
        if finished && m == in_frames {
            io.finished = true;
        }
        Ok(())
    }
}

struct Args {
    input: String,
    fs: f64,
    out: Option<String>,
    runs: usize,
    tuned: bool,
    /// 스케줄러 작업 스레드 수. 없으면 기본값(코어 수).
    workers: Option<usize>,
}

fn parse() -> Result<Args> {
    let mut a = Args {
        input: String::new(),
        fs: 0.0,
        out: None,
        runs: 1,
        tuned: false,
        workers: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        let mut v = || {
            it.next()
                .ok_or_else(|| anyhow::anyhow!("missing value for {k}"))
        };
        match k.as_str() {
            "--input" => a.input = v()?,
            "--fs" => a.fs = v()?.parse()?,
            "--out" => a.out = Some(v()?),
            "--runs" => a.runs = v()?.parse()?,
            "--workers" => a.workers = Some(v()?.parse()?),
            "--variant" => {
                a.tuned = match v()?.as_str() {
                    "stock" => false,
                    "tuned" => true,
                    other => bail!("unknown variant {other}"),
                }
            }
            other => bail!("unknown argument {other}"),
        }
    }
    if a.input.is_empty() || a.fs <= 0.0 {
        bail!(
            "usage: --input FILE --fs HZ [--variant stock|tuned] [--out FILE] [--runs N] [--workers N]"
        );
    }
    Ok(a)
}

fn build(a: &Args, out: Option<&str>) -> Result<Flowgraph> {
    let scale = (1.0
        / (a.fs
            * hann_periodic(NFFT)
                .iter()
                .map(|&w| (w as f64) * (w as f64))
                .sum::<f64>())) as f32;
    let mut fg = Flowgraph::new();
    let src = FileSource::<Complex32>::new(&a.input, false);
    let win = OverlapWindow::new();
    macro_rules! finish {
        ($fft:ident, $post:ident) => {
            match out {
                Some(path) => {
                    let snk = FileSink::<f32>::new(path);
                    connect!(fg, src > win > $fft > $post > snk);
                }
                None => {
                    let snk = NullSink::<f32>::new();
                    connect!(fg, src > win > $fft > $post > snk);
                }
            }
        };
    }
    if a.tuned {
        let fft = Fft::new(NFFT);
        let post = ApplyNM::<_, _, _, NFFT, NFFT>::new(move |x: &[Complex32], y: &mut [f32]| {
            let (lo, hi) = x.split_at(NFFT / 2);
            let (ylo, yhi) = y.split_at_mut(NFFT / 2);
            for (d, v) in ylo.iter_mut().zip(hi) {
                *d = db10((v.norm_sqr() * scale).max(PSD_FLOOR));
            }
            for (d, v) in yhi.iter_mut().zip(lo) {
                *d = db10((v.norm_sqr() * scale).max(PSD_FLOOR));
            }
        });
        finish!(fft, post);
    } else {
        let fft: Fft = Fft::with_options(NFFT, FftDirection::Forward, true, None);
        let post =
            Apply::new(move |v: &Complex32| 10.0 * (v.norm_sqr() * scale).max(PSD_FLOOR).log10());
        finish!(fft, post);
    }
    Ok(fg)
}

fn main() -> Result<()> {
    let a = parse()?;
    let samples = std::fs::metadata(&a.input)?.len() / 8;
    let rt = match a.workers {
        Some(n) => Runtime::with_scheduler(SmolScheduler::with_config(n, false)),
        None => Runtime::new(),
    };
    for r in 0..a.runs {
        let out = if r == 0 { a.out.as_deref() } else { None };
        let fg = build(&a, out)?;
        let t0 = Instant::now();
        rt.run(fg)?;
        let wall = t0.elapsed().as_secs_f64();
        println!(
            "{{\"engine\":\"futuresdr 0.10.0 {}\",\"run\":{r},\"wall_s\":{wall},\"samples\":{samples},\"real_time_factor\":{},\"wrote_psd\":{}}}",
            if a.tuned { "tuned" } else { "stock" },
            (samples as f64 / a.fs) / wall,
            out.is_some()
        );
    }
    Ok(())
}
