#!/usr/bin/env python3
"""Generate PNG and Windows ICO application icons for Open Skydive."""

import math
import os
import struct
import zlib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT_DIR = os.path.join(ROOT, "src-tauri", "icons")
os.makedirs(OUT_DIR, exist_ok=True)


def clamp(v: float, lo: float = 0.0, hi: float = 1.0) -> float:
    return lo if v < lo else (hi if v > hi else v)


def lerp(a: float, b: float, t: float) -> float:
    return a + (b - a) * t


def smoothstep(edge0: float, edge1: float, x: float) -> float:
    t = clamp((x - edge0) / (edge1 - edge0))
    return t * t * (3.0 - 2.0 * t)


def dist_seg(px: float, py: float, ax: float, ay: float, bx: float, by: float) -> float:
    vx, vy = bx - ax, by - ay
    wx, wy = px - ax, py - ay
    c1 = vx * wx + vy * wy
    if c1 <= 0:
        return math.hypot(px - ax, py - ay)
    c2 = vx * vx + vy * vy
    if c2 <= c1:
        return math.hypot(px - bx, py - by)
    b = c1 / c2
    return math.hypot(px - (ax + b * vx), py - (ay + b * vy))


def point_in_poly(x: float, y: float, poly: list[tuple[float, float]]) -> bool:
    inside = False
    n = len(poly)
    j = n - 1
    for i in range(n):
        xi, yi = poly[i]
        xj, yj = poly[j]
        if ((yi > y) != (yj > y)) and (x < (xj - xi) * (y - yi) / (yj - yi + 1e-12) + xi):
            inside = not inside
        j = i
    return inside


def dist_poly(x: float, y: float, poly: list[tuple[float, float]]) -> float:
    d = min(
        dist_seg(x, y, poly[i][0], poly[i][1], poly[(i + 1) % len(poly)][0], poly[(i + 1) % len(poly)][1])
        for i in range(len(poly))
    )
    return -d if point_in_poly(x, y, poly) else d


def sd_round_rect(x: float, y: float, cx: float, cy: float, hw: float, hh: float, r: float) -> float:
    qx = abs(x - cx) - hw + r
    qy = abs(y - cy) - hh + r
    return math.hypot(max(qx, 0.0), max(qy, 0.0)) + min(max(qx, qy), 0.0) - r


def blend(dst: tuple[float, float, float, float], src: tuple[float, float, float], a: float) -> tuple[float, float, float, float]:
    a = clamp(a)
    return (
        lerp(dst[0], src[0], a),
        lerp(dst[1], src[1], a),
        lerp(dst[2], src[2], a),
        clamp(dst[3] + a * (1.0 - dst[3])),
    )


CHEVRON = [(0.50, 0.52), (0.64, 0.79), (0.50, 0.72), (0.36, 0.79)]


def sample(u: float, v: float) -> tuple[float, float, float, float]:
    d_bg = sd_round_rect(u, v, 0.5, 0.5, 0.453, 0.453, 0.21)
    aa = 0.008
    bg_alpha = 1.0 - smoothstep(-aa, aa, d_bg)
    if bg_alpha <= 0.001:
        return (0.0, 0.0, 0.0, 0.0)
    t = clamp(u * 0.45 + v * 0.55)
    if t < 0.52:
        k = t / 0.52
        col = (lerp(14, 37, k), lerp(165, 99, k), lerp(233, 235, k), bg_alpha)
    else:
        k = (t - 0.52) / 0.48
        col = (lerp(37, 30, k), lerp(99, 27, k), lerp(235, 75, k), bg_alpha)

    border_a = (1.0 - smoothstep(0.0, 0.014, abs(d_bg + 0.012))) * 0.25 * bg_alpha
    col = blend(col, (255, 255, 255), border_a)

    if 0.18 <= u <= 0.82 and 0.16 <= v <= 0.46:
        dx = (u - 0.5) / 0.30
        top_y = 0.19 + 0.23 * (dx * dx)
        bot_y = 0.36 + 0.06 * (dx * dx)
        if dx * dx <= 1.04:
            d_wing = max(top_y - v, v - bot_y)
            wa = 1.0 - smoothstep(-0.008, 0.008, d_wing)
            if wa > 0:
                wcol = (lerp(255, 186, u), lerp(255, 230, u), lerp(255, 253, u))
                col = blend(col, wcol, wa * bg_alpha)

    for ax, ay, bx, by in [
        (0.29, 0.40, 0.48, 0.60),
        (0.71, 0.40, 0.52, 0.60),
        (0.50, 0.37, 0.50, 0.57),
    ]:
        dl = dist_seg(u, v, ax, ay, bx, by)
        la = (1.0 - smoothstep(0.006, 0.013, dl)) * 0.68
        if la > 0:
            col = blend(col, (255, 255, 255), la * bg_alpha)

    dd = math.hypot(u - 0.50, v - 0.453)
    da = 1.0 - smoothstep(0.022, 0.032, dd)
    if da > 0:
        col = blend(col, (255, 255, 255), da * bg_alpha)

    dc = dist_poly(u, v, CHEVRON)
    ca = 1.0 - smoothstep(-0.007, 0.007, dc)
    if ca > 0:
        ct = clamp((v - 0.52) / 0.27)
        ccol = (lerp(56, 129, ct), lerp(189, 140, ct), lerp(248, 248, ct))
        col = blend(col, ccol, ca * bg_alpha)
    stroke_a = 1.0 - smoothstep(0.008, 0.016, abs(dc))
    if stroke_a > 0:
        col = blend(col, (255, 255, 255), stroke_a * bg_alpha)

    return (col[0], col[1], col[2], bg_alpha)


def render_rgba(size: int) -> bytes:
    out = bytearray(size * size * 4)
    offsets = [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)]
    idx = 0
    for y in range(size):
        for x in range(size):
            r = g = b = a = 0.0
            for ox, oy in offsets:
                sr, sg, sb, sa = sample((x + ox) / size, (y + oy) / size)
                r += sr * sa
                g += sg * sa
                b += sb * sa
                a += sa
            a /= 4.0
            if a > 1e-6:
                r /= 4.0 * a
                g /= 4.0 * a
                b /= 4.0 * a
            out[idx] = int(clamp(r, 0, 255))
            out[idx + 1] = int(clamp(g, 0, 255))
            out[idx + 2] = int(clamp(b, 0, 255))
            out[idx + 3] = int(clamp(a * 255.0, 0, 255))
            idx += 4
    return bytes(out)


def encode_png(w: int, h: int, rgba: bytes) -> bytes:
    def chunk(tag: bytes, data: bytes) -> bytes:
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

    raw = bytearray()
    stride = w * 4
    for y in range(h):
        raw.append(0)
        raw.extend(rgba[y * stride : (y + 1) * stride])
    ihdr = struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(bytes(raw), 9)) + chunk(b"IEND", b"")


def write_ico(path: str, images: list[tuple[int, bytes]]) -> None:
    header = struct.pack("<HHH", 0, 1, len(images))
    offset = 6 + 16 * len(images)
    entries = bytearray()
    blobs = bytearray()
    for sz, png in images:
        dim = 0 if sz >= 256 else sz
        entries.extend(struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(png), offset))
        blobs.extend(png)
        offset += len(png)
    with open(path, "wb") as f:
        f.write(header + bytes(entries) + bytes(blobs))


def main() -> None:
    rendered = {}
    for sz in (16, 32, 48, 64, 128, 256):
        rendered[sz] = encode_png(sz, sz, render_rgba(sz))

    for name, sz in [
        ("32x32.png", 32),
        ("128x128.png", 128),
        ("128x128@2x.png", 256),
        ("icon.png", 256),
    ]:
        with open(os.path.join(OUT_DIR, name), "wb") as f:
            f.write(rendered[sz])

    write_ico(os.path.join(OUT_DIR, "icon.ico"), [(sz, rendered[sz]) for sz in (16, 32, 48, 64, 128, 256)])
    print(f"Generated icons in {OUT_DIR}")


if __name__ == "__main__":
    main()
