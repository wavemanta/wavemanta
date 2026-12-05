"""Replica of the compute part of RFUAV's spectrogram pipeline, for comparison.

Source replicated (Apache-2.0): https://github.com/kitoweeknd/RFUAV
`graphic/RawDataProcessor.py`, functions `generate_images` and `STFT`, at commit
df72beaef99928ed79b8f49163a8be569741c417. RFUAV code is not executed or copied;
the same NumPy/SciPy calls are reproduced. Image rendering (matplotlib) is
excluded because it is not part of the STFT workload.

Per file: np.fromfile → complex conversion → for each 0.1 s slice:
scipy.signal.stft(return_onesided=False, window=hamming(nfft), nperseg=nfft)
(default noverlap = nfft/2, zero boundary padding) → fftshift → 10*log10(|Zxx|).

Usage:
  uv run --with numpy --with scipy python comparisons/rfuav/stft_replica.py --input x.iq --fs 100e6 --nfft 2048 --runs 5
"""

# RFUAV 파이프라인 계산부 재현(비교 전용). 원 코드는 실행·복사하지 않는다.
import argparse
import json
import os
import resource
import time

import numpy as np
import scipy
from scipy.signal import stft, windows


def run_once(path, fs, nfft, duration):
    slice_point = int(fs * duration)
    data = np.fromfile(path, dtype=np.float32)
    data = data[::2] + data[1::2] * 1j
    i, frames, checksum = 0, 0, 0.0
    while (i + 1) * slice_point <= len(data):
        _, _, zxx = stft(
            data[i * slice_point : (i + 1) * slice_point],
            fs,
            return_onesided=False,
            window=windows.hamming(nfft),
            nperseg=nfft,
        )
        zxx = np.fft.fftshift(zxx, axes=0)
        aug = 10 * np.log10(np.abs(zxx))
        frames += aug.shape[1]
        checksum += float(aug[nfft // 2, 0])
        i += 1
    return len(data), i * slice_point, frames, checksum


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--input", required=True)
    p.add_argument("--fs", type=float, required=True)
    p.add_argument("--nfft", type=int, default=2048)
    p.add_argument("--duration", type=float, default=0.1)
    p.add_argument("--runs", type=int, default=5)
    a = p.parse_args()
    walls = []
    run_once(a.input, a.fs, a.nfft, a.duration)  # 워밍업, 버린다
    r0 = resource.getrusage(resource.RUSAGE_SELF)
    t_all = time.perf_counter()
    for _ in range(a.runs):
        t0 = time.perf_counter()
        n, processed, frames, _ = run_once(a.input, a.fs, a.nfft, a.duration)
        walls.append(time.perf_counter() - t0)
    t_all = time.perf_counter() - t_all
    r1 = resource.getrusage(resource.RUSAGE_SELF)
    cpu = (r1.ru_utime - r0.ru_utime) + (r1.ru_stime - r0.ru_stime)
    walls.sort()
    med = walls[len(walls) // 2]
    print(json.dumps({
        "engine": f"RFUAV replica (scipy {scipy.__version__}, numpy {np.__version__})",
        "input": a.input,
        "nfft": a.nfft,
        "samples": n,
        "samples_processed": processed,  # 0.1 s 단위로 나누어떨어지는 부분만 처리한다
        "frames": frames,
        "median_wall_s": med,
        "walls_s": walls,
        "median_samples_per_s": processed / med,
        "median_real_time_factor": (processed / a.fs) / med,
        "cpu_utilization": cpu / t_all,
        "peak_rss_bytes": r1.ru_maxrss,  # macOS: bytes
        "input_bytes": os.path.getsize(a.input),
    }))


if __name__ == "__main__":
    main()
