$ErrorActionPreference = "Stop"
$out = Join-Path (Split-Path -Parent $PSScriptRoot) "app\src-tauri\icons"
New-Item -ItemType Directory -Force $out | Out-Null

Add-Type -TypeDefinition @"
using System;
using System.IO;
using System.IO.Compression;

public static class IconMaker {
    static double Cover(double x, double y) {
        double r = 4.5, w = 18;
        double cx = Math.Min(Math.Max(x, r), w - r), cy = Math.Min(Math.Max(y, r), w - r);
        return (x - cx) * (x - cx) + (y - cy) * (y - cy) <= r * r ? 1 : 0;
    }
    static bool Bar(double x, double y) {
        double[] xs = { 5, 7.7, 10.3, 13 };
        double[] y0 = { 7.5, 5, 6.5, 8 };
        double[] y1 = { 10.5, 13, 11.5, 10 };
        for (int i = 0; i < 4; i++) {
            double cy = Math.Min(Math.Max(y, y0[i]), y1[i]);
            if ((x - xs[i]) * (x - xs[i]) + (y - cy) * (y - cy) <= 0.8 * 0.8) return true;
        }
        return false;
    }
    public static byte[] Png(int n) {
        var raw = new byte[n * (n * 4 + 1)];
        const int ss = 4;
        for (int py = 0; py < n; py++) {
            int row = py * (n * 4 + 1);
            for (int px = 0; px < n; px++) {
                double a = 0, ink = 0;
                for (int sy = 0; sy < ss; sy++) for (int sx = 0; sx < ss; sx++) {
                    double x = (px + (sx + 0.5) / ss) * 18.0 / n, y = (py + (sy + 0.5) / ss) * 18.0 / n;
                    if (Cover(x, y) > 0) { a += 1; if (Bar(x, y)) ink += 1; }
                }
                a /= ss * ss; ink /= ss * ss;
                double shade = a > 0 ? 1 - ink / a : 1;
                byte c = (byte)Math.Round(237 * shade);
                int o = row + 1 + px * 4;
                raw[o] = c; raw[o + 1] = c; raw[o + 2] = c; raw[o + 3] = (byte)Math.Round(255 * a);
            }
        }
        var ms = new MemoryStream();
        ms.Write(new byte[] { 137, 80, 78, 71, 13, 10, 26, 10 }, 0, 8);
        var ihdr = new byte[13];
        Be(ihdr, 0, n); Be(ihdr, 4, n); ihdr[8] = 8; ihdr[9] = 6;
        Chunk(ms, "IHDR", ihdr);
        var z = new MemoryStream();
        using (var zs = new ZLibStream(z, CompressionLevel.Optimal, true)) zs.Write(raw, 0, raw.Length);
        Chunk(ms, "IDAT", z.ToArray());
        Chunk(ms, "IEND", new byte[0]);
        return ms.ToArray();
    }
    public static byte[] Ico(int[] sizes) {
        var pngs = new byte[sizes.Length][];
        for (int i = 0; i < sizes.Length; i++) pngs[i] = Png(sizes[i]);
        var ms = new MemoryStream();
        var bw = new BinaryWriter(ms);
        bw.Write((short)0); bw.Write((short)1); bw.Write((short)sizes.Length);
        int offset = 6 + 16 * sizes.Length;
        for (int i = 0; i < sizes.Length; i++) {
            bw.Write((byte)(sizes[i] >= 256 ? 0 : sizes[i])); bw.Write((byte)(sizes[i] >= 256 ? 0 : sizes[i]));
            bw.Write((byte)0); bw.Write((byte)0); bw.Write((short)1); bw.Write((short)32);
            bw.Write(pngs[i].Length); bw.Write(offset);
            offset += pngs[i].Length;
        }
        foreach (var p in pngs) bw.Write(p);
        return ms.ToArray();
    }
    static void Be(byte[] b, int o, int v) { b[o] = (byte)(v >> 24); b[o + 1] = (byte)(v >> 16); b[o + 2] = (byte)(v >> 8); b[o + 3] = (byte)v; }
    static void Chunk(Stream s, string type, byte[] data) {
        var len = new byte[4]; Be(len, 0, data.Length); s.Write(len, 0, 4);
        var td = new byte[4 + data.Length];
        for (int i = 0; i < 4; i++) td[i] = (byte)type[i];
        Array.Copy(data, 0, td, 4, data.Length);
        s.Write(td, 0, td.Length);
        var crc = new byte[4]; Be(crc, 0, (int)Crc(td)); s.Write(crc, 0, 4);
    }
    static uint Crc(byte[] d) {
        uint c = 0xFFFFFFFF;
        foreach (var b in d) { c ^= b; for (int k = 0; k < 8; k++) c = (c & 1) != 0 ? 0xEDB88320 ^ (c >> 1) : c >> 1; }
        return c ^ 0xFFFFFFFF;
    }
}
"@

[IO.File]::WriteAllBytes("$out\32x32.png", [IconMaker]::Png(32))
[IO.File]::WriteAllBytes("$out\128x128.png", [IconMaker]::Png(128))
[IO.File]::WriteAllBytes("$out\128x128@2x.png", [IconMaker]::Png(256))
[IO.File]::WriteAllBytes("$out\icon.png", [IconMaker]::Png(512))
[IO.File]::WriteAllBytes("$out\icon.ico", [IconMaker]::Ico(@(16, 24, 32, 48, 64, 256)))
Get-ChildItem $out | Select-Object Name, Length
