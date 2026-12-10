"""GNU Radio implementation of the V0.1 STFT/PSD workload, for comparison only.

GNU Radio (GPL-3.0) is used as an external, separately installed dependency.
No GNU Radio code is copied into this repository (ADR-0003).

Workload (docs/benchmarks/CONTRACT.md): nfft 1024, periodic Hann, hop 512,
density scaling 1/(fs*sum(w^2)), two-sided, fftshifted, 10*log10.
50 % overlap is built from two non-overlapping paths: even frames from the
input, odd frames from the input delayed by hop samples, interleaved per frame.

Tuning options (all off by default, so the default run is the V0.2 flowgraph):
  --max-noutput N   scheduler max_noutput_items
  --buf N           minimum output buffer, in items, for every block
  --fuse-db         fold the density scale into the nlog10 offset (one block less)
  --fft-threads N   FFTW threads per FFT block

Usage:
  python comparisons/gnuradio/stft_psd.py --input x.iq --fs 100e6 [--out psd.f32] [--runs 5]
Prints one JSON line per run with wall time; --out writes the PSD for the
correctness check (reference/psd_reference.py --rust-psd <out>).
"""

# GNU Radio 비교 하네스(외부 실행). 저장소 코드와 섞지 않는다(ADR-0003).
import argparse
import json
import math
import os
import time

from gnuradio import blocks, fft, gr


def periodic_hann(n):
    return [0.5 - 0.5 * math.cos(2.0 * math.pi * k / n) for k in range(n)]


class StftPsd(gr.top_block):
    def __init__(self, path, fs, nfft, hop, out, tune):
        gr.top_block.__init__(self, "wavemanta-stft-psd")
        assert hop * 2 == nfft, "this flowgraph implements exactly 50 % overlap"
        n_samples = os.path.getsize(path) // 8
        frames = (n_samples - nfft) // hop + 1 if n_samples >= nfft else 0
        self.frames = frames
        win = periodic_hann(nfft)
        scale = 1.0 / (fs * sum(w * w for w in win))

        src = blocks.file_source(gr.sizeof_gr_complex, path, False)
        even_n = (frames + 1) // 2  # 프레임 0, 2, 4, ...
        odd_n = frames // 2  # 프레임 1, 3, 5, ... (hop 만큼 건너뛴 입력)

        def branch(skip, count):
            chain = [blocks.skiphead(gr.sizeof_gr_complex, skip)] if skip else []
            chain += [
                blocks.head(gr.sizeof_gr_complex, count * nfft),
                blocks.stream_to_vector(gr.sizeof_gr_complex, nfft),
                fft.fft_vcc(nfft, True, win, True, tune.fft_threads),  # forward, window, shift
            ]
            return chain

        even = branch(0, even_n)
        odd = branch(hop, odd_n)
        self.connect(src, *even)
        self.connect(src, *odd)
        inter = blocks.interleave(gr.sizeof_gr_complex * nfft, 1)
        self.connect(even[-1], (inter, 0))
        self.connect(odd[-1], (inter, 1))
        mag = blocks.complex_to_mag_squared(nfft)
        if tune.fuse_db:
            # 10*log10(s*|X|^2) = 10*log10(|X|^2) + 10*log10(s). 입력이 0 인 bin 의 바닥값만 달라진다.
            db = blocks.nlog10_ff(10, nfft, 10.0 * math.log10(scale))
            tail = [mag, db]
        else:
            scl = blocks.multiply_const_vff([scale] * nfft)
            db = blocks.nlog10_ff(10, nfft, 0)
            tail = [mag, scl, db]
        self.connect(inter, *tail)
        sink = blocks.file_sink(gr.sizeof_float * nfft, out, False) if out else blocks.null_sink(gr.sizeof_float * nfft)
        self.connect(db, sink)
        if tune.buf:
            for blk in [src, *even, *odd, inter, *tail]:
                blk.set_min_output_buffer(tune.buf)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--input", required=True)
    p.add_argument("--fs", type=float, required=True)
    p.add_argument("--nfft", type=int, default=1024)
    p.add_argument("--out")
    p.add_argument("--runs", type=int, default=1)
    p.add_argument("--max-noutput", type=int, default=0)
    p.add_argument("--buf", type=int, default=0)
    p.add_argument("--fuse-db", action="store_true")
    p.add_argument("--fft-threads", type=int, default=1)
    a = p.parse_args()
    hop = a.nfft // 2
    n_samples = os.path.getsize(a.input) // 8
    for r in range(a.runs):
        tb = StftPsd(a.input, a.fs, a.nfft, hop, a.out if r == 0 else None, a)
        t0 = time.perf_counter()
        tb.run(a.max_noutput) if a.max_noutput else tb.run()
        wall = time.perf_counter() - t0
        # 짝수·홀수 경로가 서로 다른 프레임 수를 가지면 interleave 가 짧은 쪽에서 멈춘다 → 마지막 프레임 하나가 빠질 수 있다.
        print(json.dumps({
            "engine": f"gnuradio {gr.version()}",
            "run": r,
            "wall_s": wall,
            "samples": n_samples,
            "frames_expected": tb.frames,
            "samples_per_s": n_samples / wall,
            "real_time_factor": (n_samples / a.fs) / wall,
            "wrote_psd": bool(a.out and r == 0),
        }))


if __name__ == "__main__":
    main()
