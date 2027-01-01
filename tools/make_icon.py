#!/usr/bin/env python3
"""生成暗幕 WindowTinter 多分辨率 app.ico（方案 A2 钢灰蓝弯月星夜，纯标准库无外部依赖）。

图标几何在 256 坐标系下定义，16/24/32/48 写无损 32bpp BMP 条目，64/128/256 写 PNG 压缩条目，
与 Windows LoadIconW / LoadImageW / 托盘 Shell_NotifyIconW 全部兼容。
"""
import math
from pathlib import Path
import struct
import zlib

ROOT = Path(__file__).resolve().parent.parent
ICO_PATH = ROOT / "assets" / "app.ico"


def hex_rgb(h):
    h = h.lstrip('#')
    return (int(h[0:2], 16), int(h[2:4], 16), int(h[4:6], 16), 255)


def lerp_color(c1, c2, t):
    return (
        c1[0] + (c2[0] - c1[0]) * t,
        c1[1] + (c2[1] - c1[1]) * t,
        c1[2] + (c2[2] - c1[2]) * t,
        255,
    )


def sd_round_box(px, py, cx, cy, hw, hh, r):
    r = min(r, hw, hh)
    qx = abs(px - cx) - (hw - r)
    qy = abs(py - cy) - (hh - r)
    return math.hypot(max(qx, 0.0), max(qy, 0.0)) + min(max(qx, qy), 0.0) - r


def eval_cov(kind, p, x, y):
    if kind == 'rbox':
        return sd_round_box(x, y, *p)
    if kind == 'circle':
        cx, cy, rad = p
        return math.hypot(x - cx, y - cy) - rad
    if kind == 'crescent':
        ox, oy, orad, ix, iy, irad = p
        return max(math.hypot(x - ox, y - oy) - orad, -(math.hypot(x - ix, y - iy) - irad))
    return 100.0


SUBS = [(-0.25, -0.25), (0.25, -0.25), (-0.25, 0.25), (0.25, 0.25)]
WHITE = hex_rgb('#F6F8FC')
# A2 钢灰蓝参数
BORDER = '#5F7699'
DOT = '#8198BC'
BG_TOP = '#262D3B'
BG_BOT = '#161B25'

LAYERS = [
    ('rbox', (128, 128, 121, 121, 31), ('solid', hex_rgb(BORDER))),
    ('rbox', (128, 128, 115, 115, 26), ('grad', hex_rgb(BG_TOP), hex_rgb(BG_BOT), 12, 244)),
    ('crescent', (122, 134, 72, 152, 106, 65), ('solid', WHITE)),
    ('circle', (184, 70, 14), ('solid', hex_rgb(DOT))),
]


def render_premul(size):
    # 返回预乘像素 (r,g,b,a)，alpha 0..255
    buf = []
    s = size / 256.0
    inv_aa = 1.0 / (0.8 * s)
    for y in range(size):
        yy0 = y + 0.5
        for x in range(size):
            xx0 = x + 0.5
            pr = pg = pb = pa = 0.0
            for sx, sy in SUBS:
                px, py = xx0 + sx, yy0 + sy
                sr = sg = sb = sa = 0.0
                for kind, p0, col in LAYERS:
                    p = tuple(v * s for v in p0)
                    cov = max(0.0, min(1.0, 0.5 - eval_cov(kind, p, px, py) * inv_aa))
                    if cov <= 0.0:
                        continue
                    if col[0] == 'solid':
                        c = col[1]
                    else:
                        _, c1, c2, y0n, y1n = col
                        t = max(0.0, min(1.0, (py - y0n * s) / max(1.0, (y1n - y0n) * s)))
                        c = lerp_color(c1, c2, t)
                    alpha = cov * (c[3] / 255.0)
                    sr = c[0] * alpha + sr * (1 - alpha)
                    sg = c[1] * alpha + sg * (1 - alpha)
                    sb = c[2] * alpha + sb * (1 - alpha)
                    sa = alpha + sa * (1 - alpha)
                pr += sr; pg += sg; pb += sb; pa += sa
            n = 0.25
            buf.append((pr * n, pg * n, pb * n, pa * n * 255.0))
    return buf


def downsample(pix, size, new_size):
    # 从 256 母图做面积盒式平均（在预乘空间中线性正确）
    out = []
    for y in range(new_size):
        fy0, fy1 = y * size / new_size, (y + 1) * size / new_size
        for x in range(new_size):
            fx0, fx1 = x * size / new_size, (x + 1) * size / new_size
            sr = sg = sb = sa = wsum = 0.0
            yy = int(fy0)
            while yy < int(fy1) + 1:
                wy = min(yy + 1, fy1) - max(yy, fy0)
                if wy > 0 and 0 <= yy < size:
                    xx = int(fx0)
                    while xx < int(fx1) + 1:
                        wx = min(xx + 1, fx1) - max(xx, fx0)
                        if wx > 0 and 0 <= xx < size:
                            w = wx * wy
                            r, g, b, a = pix[yy * size + xx]
                            sr += r * w; sg += g * w; sb += b * w; sa += a * w; wsum += w
                        xx += 1
                yy += 1
            if wsum > 0:
                out.append((sr / wsum, sg / wsum, sb / wsum, sa / wsum))
            else:
                out.append((0, 0, 0, 0))
    return out


def to_bgra_bytes(pix, w, h):
    # ICO BMP 数据为自下而上 BGRA
    out = bytearray()
    for y in range(h - 1, -1, -1):
        for x in range(w):
            r, g, b, a = pix[y * w + x]
            af = max(0.0, min(1.0, a / 255.0))
            # 非预乘 BGRA 写入；预乘转回非预乘避免半透明边缘偏色
            if af < 1e-6:
                out += bytes((0, 0, 0, 0))
            else:
                out += bytes((
                    min(255, int(round(b / af))),
                    min(255, int(round(g / af))),
                    min(255, int(round(r / af))),
                    int(round(a)),
                ))
    return bytes(out)


def png_chunk(t, d):
    return struct.pack('>I', len(d)) + t + d + struct.pack('>I', zlib.crc32(t + d) & 0xffffffff)


def to_png_bytes(pix, w, h):
    bgra = to_bgra_bytes(pix, w, h)
    # 转成自上而下 RGBA 行
    rows = []
    for y in range(h):
        row = bytearray()
        base = y * w * 4
        for x in range(w):
            b, g, r, a = bgra[base + x * 4: base + x * 4 + 4]
            row += bytes((r, g, b, a))
        rows.append(b'\x00' + bytes(row))
    ihdr = struct.pack('>IIBBBBB', w, h, 8, 6, 0, 0, 0)
    return b'\x89PNG\r\n\x1a\n' + png_chunk(b'IHDR', ihdr) + png_chunk(b'IDAT', zlib.compress(b''.join(rows), 9)) + png_chunk(b'IEND', b'')


def bmp_ico_entry(pix, w, h):
    xor = to_bgra_bytes(pix, w, h)
    # AND 掩码全 0（完全由 alpha 通道决定透明度），每行 32 位对齐
    mask_stride = ((w + 31) // 32) * 4
    and_mask = bytes(mask_stride * h)
    bih = struct.pack('<IiiHHIIiiII', 40, w, h * 2, 1, 32, 0, len(xor), 0, 0, 0, 0)
    return bih + xor + and_mask


def main():
    master = render_premul(256)
    entries = []
    for sz in (16, 24, 32, 48, 64, 128, 256):
        pix = master if sz == 256 else downsample(master, 256, sz)
        blob = bmp_ico_entry(pix, sz, sz) if sz <= 48 else to_png_bytes(pix, sz, sz)
        entries.append((sz, blob))

    header = struct.pack('<HHH', 0, 1, len(entries))
    offset = 6 + 16 * len(entries)
    directory = bytearray()
    body = bytearray()
    for sz, blob in entries:
        bw = 0 if sz == 256 else sz
        directory += struct.pack('<BBBBHHII', bw, bw, 0, 0, 1, 32, len(blob), offset)
        body += blob
        offset += len(blob)

    ICO_PATH.parent.mkdir(parents=True, exist_ok=True)
    ICO_PATH.write_bytes(header + bytes(directory) + bytes(body))
    (ICO_PATH.parent / 'app_icon_preview_256.png').write_bytes(to_png_bytes(master, 256, 256))
    print(f"Wrote {ICO_PATH} ({ICO_PATH.stat().st_size} bytes) with sizes {[e[0] for e in entries]}")


if __name__ == '__main__':
    main()
