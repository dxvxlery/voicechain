"""Renders one module of a chain preset with changed values and compares it with a reference.

    python tune.py <reference.wav> <module> <in_gain> <out_gain> [key=json ...] [--gain-b=dB] [--only=section,...]

Keys are paths into the preset values, e.g. mb.out=14 mb.bands.0.rel=35 deess.range=-24.
The base is docs/research/audition-vox.chain-preset.json; the render runs in the voicechain-dev
Docker image, the comparison is analyze.py.
"""

import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def put(d, path, v):
    keys = path.split(".")
    for k in keys[:-1]:
        d = d[int(k)] if isinstance(d, list) else d[k]
    last = keys[-1]
    if isinstance(d, list):
        d[int(last)] = v
    else:
        d[last] = v


def main():
    flags = [a for a in sys.argv[1:] if a.startswith("--")]
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    ref, module, gin, gout = args[:4]
    preset = json.loads((ROOT / "docs/research/audition-vox.chain-preset.json").read_text(encoding="utf-8"))
    for kv in args[4:]:
        k, v = kv.split("=", 1)
        if k.startswith("mb.bands.*."):
            for i in range(4):
                put(preset["values"], k.replace("*", str(i)), json.loads(v))
        else:
            put(preset["values"], k, json.loads(v))
    (ROOT / "samples/tune.json").write_text(json.dumps(preset, ensure_ascii=False), encoding="utf-8")
    cmd = ["docker", "run", "--rm", "--memory", "2g", "-v", f"{ROOT.as_posix()}:/work", "-v", "voicechain-target:/target",
           "-w", "/work", "voicechain-dev", "/target/release/examples/render", "samples/measure_in.wav",
           "samples/tune_out.wav", "samples/tune.json", gin, gout, module]
    subprocess.run(cmd, check=True, capture_output=True)
    out = subprocess.run([sys.executable, "-I", str(ROOT / "tools/measure/analyze.py"), str(ROOT / "samples/measure_in.wav"),
                          ref, str(ROOT / "samples/tune_out.wav")] + [f for f in flags if f.startswith("--gain-b")],
                         check=True, capture_output=True, text=True).stdout
    only = next((f.split("=", 1)[1].split(",") for f in flags if f.startswith("--only=")), None)
    show, total, n = True, 0.0, 0
    for line in out.splitlines():
        if line.startswith("## "):
            show = only is None or any(line[3:].startswith(o) for o in only)
        if show and line.strip():
            print(line)
            parts = line.split()
            if not line.startswith("#") and len(parts) >= 4:
                try:
                    d = float(parts[-1])
                    if abs(d) < 60:
                        total += d * d
                        n += 1
                except ValueError:
                    pass
    if n:
        print(f"RMS diff over shown rows: {(total / n) ** 0.5:.2f} dB ({n} rows)")


if __name__ == "__main__":
    main()
