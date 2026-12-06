"""Measures what an effect did to measure_in.wav (see make_test_signal.py).

    python analyze.py measure_in.wav A.wav [B.wav] [--gain-b=dB]

With one output it prints its measurements; with two it prints them side by side and B - A,
so A is the reference (the processor being copied) and B the copy. --gain-b scales B first,
for a copy that runs at a different level. Needs numpy and scipy.
"""

import json
import sys
from pathlib import Path

import numpy as np
from scipy.signal import correlate

THIRDS = [25, 31.5, 40, 50, 63, 80, 100, 125, 160, 200, 250, 315, 400, 500, 630, 800, 1000, 1250, 1600,
          2000, 2500, 3150, 4000, 5000, 6300, 8000, 10000, 12500, 16000, 18000]


def read_wav(path):
    data = Path(path).read_bytes()
    pos, fmt, raw = 12, None, None
    while pos + 8 <= len(data):
        cid, size = data[pos:pos + 4], int.from_bytes(data[pos + 4:pos + 8], "little")
        body = data[pos + 8:pos + 8 + size]
        if cid == b"fmt ":
            tag, ch, sr = int.from_bytes(body[0:2], "little"), int.from_bytes(body[2:4], "little"), int.from_bytes(body[4:8], "little")
            bits = int.from_bytes(body[14:16], "little")
            if tag == 0xFFFE:
                tag = int.from_bytes(body[24:26], "little")
            fmt = (tag, ch, sr, bits)
        elif cid == b"data":
            raw = body
        pos += 8 + size + (size & 1)
    tag, ch, sr, bits = fmt
    if tag == 3 and bits == 32:
        x = np.frombuffer(raw[:len(raw) // 4 * 4], "<f4").astype(np.float64)
    elif tag == 1 and bits == 16:
        x = np.frombuffer(raw[:len(raw) // 2 * 2], "<i2") / 32768.0
    elif tag == 1 and bits == 24:
        b = np.frombuffer(raw[:len(raw) // 3 * 3], np.uint8).reshape(-1, 3).astype(np.int32)
        x = ((b[:, 0] | (b[:, 1] << 8) | (b[:, 2] << 16)) << 8 >> 8) / 8388608.0
    else:
        raise SystemExit(f"{path}: unsupported format {tag}/{bits}")
    return sr, x.reshape(-1, ch)[:, 0]


def db(v):
    return 20 * np.log10(np.maximum(np.abs(v), 1e-12))


def amp_at(x, f, sr):
    """Amplitude of the sine at f (Hann-weighted projection)."""
    if len(x) < 8:
        return 0.0
    w = np.hanning(len(x))
    t = np.arange(len(x)) / sr
    return 2 * abs(np.sum(w * x * np.exp(-2j * np.pi * f * t))) / np.sum(w)


def rms(x):
    return float(np.sqrt(np.mean(x * x))) if len(x) else 0.0


def band_rms(x, sr, lo, hi):
    spec = np.fft.rfft(x * np.hanning(len(x)))
    fr = np.fft.rfftfreq(len(x), 1 / sr)
    return float(np.sqrt(np.sum(np.abs(spec[(fr >= lo) & (fr < hi)]) ** 2)))


def align(x, y):
    n = min(len(x), len(y), 30 * 48000)
    c = correlate(y[:n], x[:n], mode="full", method="fft")
    lags = np.arange(-n + 1, n)
    keep = (lags >= 0) & (lags < 9600)
    lag = int(lags[keep][np.argmax(np.abs(c[keep]))])
    return lag, np.concatenate([y[lag:], np.zeros(lag)])


def measure(x, y, segs, sr):
    s = {g["name"]: g for g in segs}
    out = {}
    lag, y = align(x, y)
    out["delay_ms"] = {"": lag / sr * 1000}

    for name in ("sweep_lo", "sweep_hi"):
        g = s[name]
        f0, f1, sec = g["f0"], g["f1"], g["sec"]
        k = np.log(f1 / f0)
        res = {}
        for fc in THIRDS:
            tc = sec * np.log(fc / f0) / k
            dt = sec * np.log(2 ** (1 / 6)) / k
            a, b = g["start"] + int(max(tc - dt, 0.03) * sr), g["start"] + int(min(tc + dt, sec - 0.03) * sr)
            if b - a < 256:
                continue
            lo, hi = fc / 2 ** 0.25, fc * 2 ** 0.25
            res[fc] = db(band_rms(y[a:b], sr, lo, hi) / max(band_rms(x[a:b], sr, lo, hi), 1e-12))
        out[f"fr {name} (gain dB)"] = res

    for f in (50, 400, 1000, 5000, 14000):
        g = s[f"stairs_{f}"]
        step = int(g["step_sec"] * sr)
        res = {}
        for i, lv in enumerate(g["levels_db"]):
            a = g["start"] + i * step + int(0.3 * sr)
            b = g["start"] + i * step + int(0.55 * sr)
            res[lv] = db(amp_at(y[a:b], f, sr))
        out[f"stairs {f} Hz (out dB vs in dB)"] = res
        if f <= 1000:
            res = {}
            for i, lv in enumerate(g["levels_db"]):
                if lv < -30:
                    continue
                a = g["start"] + i * step + int(0.15 * sr)
                b = g["start"] + i * step + int(0.55 * sr)
                fund = amp_at(y[a:b], f, sr)
                res[f"{lv} H2/H3"] = max(db(amp_at(y[a:b], 2 * f, sr) / fund), db(amp_at(y[a:b], 3 * f, sr) / fund))
            out[f"distortion {f} Hz (worst of H2/H3, dBc)"] = res

    for f in (400, 5000):
        g = s[f"env_{f}"]
        win = int(0.005 * sr) if f >= 400 else int(0.02 * sr)
        res = {}
        for edge, label in ((1.0, "up"), (2.0, "down")):
            for ms in (0, 1, 2, 3, 5, 10, 20, 50, 100, 200, 400, 900):
                c = g["start"] + int((edge + ms / 1000) * sr)
                a, b = c - win // 2, c + win // 2
                res[f"{label}+{ms}ms"] = db(amp_at(y[a:b], f, sr) / max(amp_at(x[a:b], f, sr), 1e-12))
        out[f"env {f} Hz (gain dB)"] = res

    res = {}
    for name in ("det_sine", "det_noise"):
        g = s[name]
        a, b = g["start"] + int(0.5 * sr), g["end"] - int(0.3 * sr)
        res[name] = db(rms(y[a:b]) / rms(x[a:b]))
    out["detector (gain dB)"] = res

    g = s["room"]
    res = {}
    for i in range(8):
        a, b = g["start"] + int(i * 0.5 * sr), g["start"] + int((i + 1) * 0.5 * sr)
        res[f"noise {i * 0.5:.1f}s"] = db(rms(y[a:b]) / rms(x[a:b]))
    g = s["room_voice"]
    a, b = g["start"] + int(1.0 * sr), g["end"] - int(0.3 * sr)
    res["voice 220Hz"] = db(amp_at(y[a:b], 220, sr) / amp_at(x[a:b], 220, sr))
    res["noise 2-8k under voice"] = db(band_rms(y[a:b], sr, 2000, 8000) / band_rms(x[a:b], sr, 2000, 8000))
    out["noise reduction (gain dB)"] = res

    g = s["sib"]
    res = {}
    for i, lv in enumerate(g["levels_db"]):
        a = g["start"] + int((i * 0.5 + 0.06) * sr)
        b = g["start"] + int((i * 0.5 + 0.22) * sr)
        res[f"burst {lv} dB"] = db(band_rms(y[a:b], sr, 4000, 9000) / band_rms(x[a:b], sr, 4000, 9000))
    out["de-ess 4-9k (gain dB)"] = res

    for name in ("harm_2k", "harm_6k"):
        g = s[name]
        f = g["freq"]
        a, b = g["start"] + int(0.4 * sr), g["end"] - int(0.2 * sr)
        seg = y[a:b]
        res = {"fundamental gain": db(amp_at(seg, f, sr) / amp_at(x[a:b], f, sr))}
        fund = amp_at(seg, f, sr)
        for h in range(2, 9):
            if h * f < sr / 2 - 500:
                res[f"H{h} dBc"] = db(amp_at(seg, h * f, sr) / fund)
        out[f"harmonics {name}"] = res

    g = s["peaks"]
    res = {}
    cyc = int(0.62 * sr)
    for i in range(4):
        a = g["start"] + i * cyc + int(0.29 * sr)
        b = g["start"] + i * cyc + int(0.36 * sr)
        res[f"burst {i} peak dBFS"] = db(np.max(np.abs(y[a:b])))
    a, b = g["start"] + int(0.05 * sr), g["start"] + int(0.25 * sr)
    res["quiet gain"] = db(amp_at(y[a:b], 1000, sr) / amp_at(x[a:b], 1000, sr))
    out["limiter"] = res
    return out


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    gain_b = next((float(a.split("=")[1]) for a in sys.argv[1:] if a.startswith("--gain-b=")), 0.0)
    inp = args[0]
    sr, x = read_wav(inp)
    segs = json.loads(Path(inp).with_suffix(".json").read_text(encoding="utf-8"))["segments"]
    ys = [read_wav(p)[1] for p in args[1:]]
    if len(ys) > 1:
        ys[1] = ys[1] * 10 ** (gain_b / 20)
    outs = [measure(x, y, segs, sr) for y in ys]
    names = [Path(p).stem[:14] for p in args[1:]]
    for sect in outs[0]:
        print(f"\n## {sect}")
        if len(outs) == 1:
            print("   " + "  ".join(f"{k}:{v:.1f}" for k, v in outs[0][sect].items()))
            continue
        print(f"   {'':>24} {names[0]:>14} {names[1]:>14} {'B-A':>7}")
        for k, a in outs[0][sect].items():
            b = outs[1][sect].get(k, float("nan"))
            print(f"   {str(k):>24} {a:14.1f} {b:14.1f} {b - a:7.1f}")


if __name__ == "__main__":
    main()
