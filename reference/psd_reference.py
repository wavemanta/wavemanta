"""SciPy reference PSD and comparison against WaveManta output.

Usage:
  uv run --with numpy --with scipy python reference/psd_reference.py \
      --input x.iq --fs 1e6 --nfft 1024 --hop 512 --rust-psd psd.f32 [--tolerance-db 0.01]

Prints a JSON correctness record (consumed by wavemanta-bench --correctness).
Exit code 1 if a given tolerance is exceeded (see --help).
"""

# 참조 결과 계산 전용(AGENTS.md: 파이썬은 참조 계산·일회성 검증에만 쓴다).
import argparse
import json
import sys

import numpy as np
import scipy
from scipy import signal

PSD_FLOOR = 1e-30  # crates/core/src/stft.rs 의 PSD_FLOOR 와 같아야 한다


def reference_psd_db(x: np.ndarray, fs: float, nfft: int, hop: int) -> np.ndarray:
    _, _, sxx = signal.spectrogram(
        x,
        fs=fs,
        window="hann",
        nperseg=nfft,
        noverlap=nfft - hop,
        detrend=False,
        return_onesided=False,
        scaling="density",
        mode="psd",
    )
    # sxx: [freq, time] → [time, freq], 주파수축 fftshift
    sxx = np.fft.fftshift(sxx, axes=0).T
    return 10.0 * np.log10(np.maximum(sxx, PSD_FLOOR))


def main() -> int:
    p = argparse.ArgumentParser()
    p.add_argument("--input", required=True)
    p.add_argument("--fs", type=float, required=True)
    p.add_argument("--nfft", type=int, default=1024)
    p.add_argument("--hop", type=int)
    p.add_argument("--rust-psd", required=True)
    p.add_argument("--tolerance-db", type=float, default=None,
                   help="max abs error (dB) allowed on bins within --gate-below-mean-db of the frame mean power")
    p.add_argument("--tolerance-p99-db", type=float, default=None,
                   help="p99 abs error (dB) allowed over all compared bins")
    p.add_argument("--allow-missing-tail-frames", type=int, default=0,
                   help="accept an implementation that emits up to N fewer trailing frames; "
                        "compare the common prefix and report the deficit")
    p.add_argument("--gate-below-mean-db", type=float, default=40.0,
                   help="bins more than this far below the frame mean power are reported but not gated; "
                        "float32 FFT rounding error scales with frame energy (ADR-0005)")
    a = p.parse_args()
    hop = a.hop or a.nfft // 2

    raw = np.fromfile(a.input, dtype="<f4")
    x = raw[0::2] + 1j * raw[1::2]  # RFUAV RawDataProcessor 와 같은 해석
    # 참조는 float64 로 계산한다(구현의 float32 오차를 드러내기 위해).
    ref = reference_psd_db(x.astype(np.complex128), a.fs, a.nfft, hop)
    got = np.fromfile(a.rust_psd, dtype="<f4").reshape(-1, a.nfft)

    rec = {
        "reference": f"scipy {scipy.__version__} / numpy {np.__version__}, float64",
        "frames_reference": int(ref.shape[0]),
        "frames_rust": int(got.shape[0]),
        "nfft": a.nfft,
        "hop": hop,
    }
    deficit = ref.shape[0] - got.shape[0]
    if got.shape[1:] != ref.shape[1:] or deficit < 0 or deficit > a.allow_missing_tail_frames:
        rec["error"] = "shape mismatch"
        print(json.dumps(rec))
        return 1
    rec["missing_tail_frames"] = int(deficit)
    ref = ref[: got.shape[0]]
    # 바닥값(PSD_FLOOR)에 걸린 bin 은 dB 오차가 의미 없으므로 양쪽 모두 바닥이 아닌 bin 만 비교한다.
    floor_db = 10.0 * np.log10(PSD_FLOOR)
    mask = (ref > floor_db + 1.0) & (got > floor_db + 1.0)
    err = np.abs(got.astype(np.float64) - ref)[mask]
    # 게이트 범위: 프레임 평균 전력(선형 평균, Parseval 상 프레임 에너지에 비례) 대비 상대 전력(ADR-0005).
    # float32 FFT 의 반올림 오차는 프레임 에너지에 비례하므로, 이 기준이면 오차 여유가 신호 세기와 무관하다.
    mean_db = 10.0 * np.log10(np.mean(10.0 ** (ref / 10.0), axis=1, keepdims=True))
    in_range = (ref - mean_db) >= -a.gate_below_mean_db
    err_g = np.abs(got.astype(np.float64) - ref)[mask & in_range]
    rec.update(
        {
            "compared_bins": int(mask.sum()),
            "abs_error_db_max": float(err.max()),
            "abs_error_db_mean": float(err.mean()),
            "abs_error_db_p99": float(np.percentile(err, 99)),
            "gate": "bins within gate_below_mean_db of frame mean power (ADR-0005)",
            "gate_below_mean_db": a.gate_below_mean_db,
            "gated_bins": int(err_g.size),
            "gated_abs_error_db_max": float(err_g.max()),
            "tolerance_db": a.tolerance_db,
            "tolerance_p99_db": a.tolerance_p99_db,
        }
    )
    checks = []
    if a.tolerance_db is not None:
        checks.append(rec["gated_abs_error_db_max"] <= a.tolerance_db)
    if a.tolerance_p99_db is not None:
        checks.append(rec["abs_error_db_p99"] <= a.tolerance_p99_db)
    ok = all(checks)
    rec["pass"] = ok if checks else None
    print(json.dumps(rec))
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
