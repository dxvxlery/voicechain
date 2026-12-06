"""Test signal for measuring an effect chain from the outside (black-box).

Writes measure_in.wav (48 kHz, mono, 32-bit float) and measure_in.json with the
segment map. Run the WAV through the chain under test, keep the length and the
sample rate, and the analysis script compares what came out segment by segment.

Segments (all levels are dBFS peak of the sine, or RMS for noise):
  sync      two 1 ms clicks, 1 s apart: alignment and latency
  sweep_lo  log sweep 20 Hz-20 kHz at -50 dB: frequency response below the thresholds
  sweep_hi  the same sweep at -20 dB: frequency response while compressing
  stairs_F  sine at F stepping -70...-6 dB in 4 dB steps, for one F per multiband band:
            static compression curve and knee
  env_F     sine at F jumping -40 -> -10 -> -40 dB: attack and release
  det       1 kHz sine and noise at the same RMS: peak or RMS detector
  room      pink noise at -50 dB alone, then with a voice-like tone on top: noise reduction
  sib       4-9 kHz noise bursts at rising levels: de-esser
  harm      2 kHz and 6 kHz sines at -12 dB: harmonics (exciter, saturation)
  peaks     short full-scale bursts: limiter ceiling and look-ahead
"""

import json
import math
import random
import struct
import sys
from pathlib import Path

SR = 48_000
GAP = 0.5


def db(x):
    return 10 ** (x / 20)


class Track:
    def __init__(self):
        self.x = []
        self.map = []

    def silence(self, sec):
        self.x.extend([0.0] * int(sec * SR))

    def add(self, name, samples, **info):
        start = len(self.x)
        self.x.extend(samples)
        self.map.append({"name": name, "start": start, "end": len(self.x), **info})
        self.silence(GAP)


def sine(f, level_db, sec, phase=0.0):
    a, n = db(level_db), int(sec * SR)
    fade = int(0.005 * SR)
    out = []
    for i in range(n):
        g = min(1.0, i / fade, (n - 1 - i) / fade)
        out.append(a * g * math.sin(2 * math.pi * f * i / SR + phase))
    return out


def log_sweep(f0, f1, level_db, sec):
    n, a, k = int(sec * SR), db(level_db), math.log(f1 / f0)
    fade = int(0.02 * SR)
    out = []
    for i in range(n):
        t = i / SR
        ph = 2 * math.pi * f0 * sec / k * (math.exp(t / sec * k) - 1)
        g = min(1.0, i / fade, (n - 1 - i) / fade)
        out.append(a * g * math.sin(ph))
    return out


def pink(sec, rms_db, seed):
    rnd = random.Random(seed)
    b = [0.0] * 7
    raw = []
    for _ in range(int(sec * SR)):
        w = rnd.uniform(-1, 1)
        b[0] = 0.99886 * b[0] + w * 0.0555179
        b[1] = 0.99332 * b[1] + w * 0.0750759
        b[2] = 0.96900 * b[2] + w * 0.1538520
        b[3] = 0.86650 * b[3] + w * 0.3104856
        b[4] = 0.55000 * b[4] + w * 0.5329522
        b[5] = -0.7616 * b[5] - w * 0.0168980
        raw.append(b[0] + b[1] + b[2] + b[3] + b[4] + b[5] + b[6] + w * 0.5362)
        b[6] = w * 0.115926
    rms = math.sqrt(sum(v * v for v in raw) / len(raw))
    g = db(rms_db) / rms
    return [v * g for v in raw]


def band_noise(sec, lo, hi, rms_db, seed):
    """White noise through a 4th-order band-pass (two RBJ biquads)."""
    rnd = random.Random(seed)
    x = [rnd.uniform(-1, 1) for _ in range(int(sec * SR))]
    for kind, f in (("hp", lo), ("hp", lo), ("lp", hi), ("lp", hi)):
        w = 2 * math.pi * f / SR
        c, al = math.cos(w), math.sin(w) / (2 * 0.7071)
        if kind == "lp":
            b0, b1, b2 = (1 - c) / 2, 1 - c, (1 - c) / 2
        else:
            b0, b1, b2 = (1 + c) / 2, -(1 + c), (1 + c) / 2
        a0, a1, a2 = 1 + al, -2 * c, 1 - al
        y, x1, x2, y1, y2 = [], 0.0, 0.0, 0.0, 0.0
        for v in x:
            o = (b0 * v + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2) / a0
            x2, x1, y2, y1 = x1, v, y1, o
            y.append(o)
        x = y
    rms = math.sqrt(sum(v * v for v in x) / len(x))
    fade = int(0.005 * SR)
    g = db(rms_db) / rms
    return [v * g * min(1.0, i / fade, (len(x) - 1 - i) / fade) for i, v in enumerate(x)]


def build():
    t = Track()
    t.silence(1.0)
    click = [0.0] * SR
    for k in (0, SR // 2):
        for j in range(48):
            click[k + j] = 0.5
    t.add("sync", click)
    t.add("sweep_lo", log_sweep(20, 20_000, -50, 10), f0=20, f1=20_000, level_db=-50, sec=10)
    t.add("sweep_hi", log_sweep(20, 20_000, -20, 10), f0=20, f1=20_000, level_db=-20, sec=10)
    levels = list(range(-70, -5, 4))
    for f in (50, 400, 1000, 5000, 14_000):
        seg = []
        for lv in levels:
            seg += sine(f, lv, 0.6)
        t.add(f"stairs_{f}", seg, freq=f, levels_db=levels, step_sec=0.6)
    for f in (400, 5000):
        t.add(f"env_{f}", sine(f, -40, 1.0) + sine(f, -10, 1.0) + sine(f, -40, 1.5), freq=f,
              levels_db=[-40, -10, -40], lengths_sec=[1.0, 1.0, 1.5])
    t.add("det_sine", sine(1000, -20 + 3.01, 2.0), freq=1000, rms_db=-20)
    t.add("det_noise", band_noise(2.0, 700, 1400, -20, 3), lo=700, hi=1400, rms_db=-20)
    t.add("room", pink(4.0, -50, 7), rms_db=-50, what="noise alone; the noise reducer learns it")
    voice = sine(220, -18, 3.0)
    t.add("room_voice", [a + b for a, b in zip(pink(3.0, -50, 8), voice)], rms_db=-50, tone_hz=220, tone_db=-18)
    seg, sib_levels = [], [-45, -35, -25, -15]
    for k, lv in enumerate(sib_levels):
        seg += band_noise(0.25, 4000, 9000, lv, 20 + k) + [0.0] * int(0.25 * SR)
    t.add("sib", seg, lo=4000, hi=9000, levels_db=sib_levels, burst_sec=0.25, pause_sec=0.25)
    t.add("harm_2k", sine(2000, -12, 2.0), freq=2000, level_db=-12)
    t.add("harm_6k", sine(6000, -12, 2.0), freq=6000, level_db=-12)
    seg = []
    for _ in range(4):
        seg += sine(1000, -40, 0.3) + sine(1000, -1, 0.02) + sine(1000, -40, 0.3)
    t.add("peaks", seg, freq=1000, quiet_db=-40, burst_db=-1, burst_sec=0.02)
    t.silence(1.0)
    return t


def write_float_wav(path, x):
    data = b"".join(struct.pack("<f", v) for v in x)
    fmt = struct.pack("<HHIIHH", 3, 1, SR, SR * 4, 4, 32)
    with open(path, "wb") as f:
        f.write(b"RIFF" + struct.pack("<I", 4 + 8 + len(fmt) + 8 + len(data)) + b"WAVE")
        f.write(b"fmt " + struct.pack("<I", len(fmt)) + fmt)
        f.write(b"data" + struct.pack("<I", len(data)) + data)


if __name__ == "__main__":
    out = Path(sys.argv[1] if len(sys.argv) > 1 else ".")
    out.mkdir(parents=True, exist_ok=True)
    t = build()
    write_float_wav(out / "measure_in.wav", t.x)
    (out / "measure_in.json").write_text(json.dumps({"sample_rate": SR, "segments": t.map}, indent=1), encoding="utf-8")
    print(f"{len(t.x) / SR:.1f} s -> {out / 'measure_in.wav'}")
