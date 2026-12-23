import math
import os
import sys
import struct
import tempfile
import zlib
import numpy as np
import bpy
import bmesh
from mathutils import Vector

SCRIPT_DIR = os.path.dirname(os.path.abspath(__file__))
if SCRIPT_DIR not in sys.path:
    sys.path.insert(0, SCRIPT_DIR)

from kit import clear_scene, smoothstep

ROOT_DIR = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
OUT_DIR = os.path.join(ROOT_DIR, "assets", "models", "flora")
WORLD_TEX_DIR = os.path.join(ROOT_DIR, "assets", "textures", "world")


def write_png_rgba(path, arr_u8):
    h, w, _ = arr_u8.shape
    raw = b"".join(b"\x00" + arr_u8[y].tobytes() for y in range(h))

    def chunk(tag, data):
        crc = zlib.crc32(tag + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", crc)

    ihdr = struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)
    png = (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", zlib.compress(raw, 6))
        + chunk(b"IEND", b"")
    )
    with open(path, "wb") as f:
        f.write(png)


def write_jpg_rgb(path, arr_u8, quality=86):
    h, w, _ = arr_u8.shape
    flipped = arr_u8[::-1, :, :3]
    rgba = np.empty((h, w, 4), dtype=np.float32)
    rgba[:, :, :3] = flipped.astype(np.float32) / 255.0
    rgba[:, :, 3] = 1.0
    im = bpy.data.images.new("_tmp_jpg", width=w, height=h, alpha=False)
    im.pixels.foreach_set(rgba.ravel())
    sc = bpy.context.scene
    prev_fmt = sc.render.image_settings.file_format
    prev_q = sc.render.image_settings.quality
    sc.render.image_settings.file_format = "JPEG"
    sc.render.image_settings.quality = quality
    im.filepath_raw = path
    im.file_format = "JPEG"
    im.save()
    sc.render.image_settings.file_format = prev_fmt
    sc.render.image_settings.quality = prev_q
    bpy.data.images.remove(im)


def clamp01(a):
    return np.clip(a, 0.0, 1.0)


def height_to_normal_u8(h_buf, strength=14.0):
    dx = (np.roll(h_buf, -1, axis=1) - np.roll(h_buf, 1, axis=1)) * 0.5
    dy = (np.roll(h_buf, -1, axis=0) - np.roll(h_buf, 1, axis=0)) * 0.5
    nx = -dx * strength
    ny = dy * strength
    nz = np.ones_like(h_buf)
    inv = 1.0 / np.sqrt(nx * nx + ny * ny + nz * nz + 1e-8)
    nrm = np.stack([
        clamp01(nx * inv * 0.5 + 0.5),
        clamp01(ny * inv * 0.5 + 0.5),
        clamp01(nz * inv * 0.5 + 0.5),
        np.ones_like(h_buf),
    ], axis=-1)
    return (nrm * 255.0 + 0.5).astype(np.uint8)


def rough_to_rgba_u8(r_buf):
    r = clamp01(r_buf)
    arr = np.stack([r, r, r, np.ones_like(r)], axis=-1)
    return (arr * 255.0 + 0.5).astype(np.uint8)


def draw_segment(canvas, h_buf, r_buf, p0, p1, w0, w1, color, rough=0.88, h_base=0.35):
    h, w, _ = canvas.shape
    x0, y0 = p0
    x1, y1 = p1
    dist = max(1, int(math.hypot(x1 - x0, y1 - y0) * 1.5))
    for i in range(dist + 1):
        t = i / dist
        cx = x0 + (x1 - x0) * t
        cy = y0 + (y1 - y0) * t
        rad = max(1.0, w0 + (w1 - w0) * t)
        r_i = int(math.ceil(rad))
        ix0 = max(0, int(cx) - r_i)
        ix1 = min(w - 1, int(cx) + r_i)
        iy0 = max(0, int(cy) - r_i)
        iy1 = min(h - 1, int(cy) + r_i)
        if ix0 > ix1 or iy0 > iy1:
            continue
        yy, xx = np.mgrid[iy0:iy1 + 1, ix0:ix1 + 1]
        d2 = (xx - cx) ** 2 + (yy - cy) ** 2
        mask = d2 <= rad * rad
        if not np.any(mask):
            continue
        dome = np.sqrt(np.maximum(0.0, 1.0 - d2 / (rad * rad + 1e-6)))
        canvas[iy0:iy1 + 1, ix0:ix1 + 1][mask] = color
        h_buf[iy0:iy1 + 1, ix0:ix1 + 1][mask] = h_base + 0.22 * dome[mask]
        r_buf[iy0:iy1 + 1, ix0:ix1 + 1][mask] = rough


def draw_leaf_shape(canvas, h_buf, r_buf, cx, cy, angle, length, width, c_base, c_tip, serrate=0.10, lobes=0.0, layer_h=0.50, rough_base=0.62):
    h, w, _ = canvas.shape
    rad = int(math.ceil(max(length, width) * 1.15))
    ix0 = max(0, int(cx) - rad)
    ix1 = min(w - 1, int(cx) + rad)
    iy0 = max(0, int(cy) - rad)
    iy1 = min(h - 1, int(cy) + rad)
    if ix0 > ix1 or iy0 > iy1:
        return
    yy, xx = np.mgrid[iy0:iy1 + 1, ix0:ix1 + 1]
    dx = xx - cx
    dy = yy - cy
    ca = math.cos(-angle)
    sa = math.sin(-angle)
    lx = (dx * ca - dy * sa) / (length + 1e-6)
    ly = (dx * sa + dy * ca) / (width + 1e-6)
    u = lx
    in_u = (u >= 0.0) & (u <= 1.0)
    u_c = np.clip(u, 0.0, 1.0)
    env = np.sin(np.power(u_c, 0.72) * math.pi)
    if serrate > 0.0:
        env = env * (1.0 - serrate * 0.5 + serrate * 0.5 * np.sin(u_c * 22.0 * math.pi))
    if lobes > 0.0:
        env = env * (0.72 + lobes * 0.28 * np.abs(np.sin(u_c * 3.5 * math.pi)))
    ay = np.abs(ly)
    inside = in_u & (ay <= env)
    if not np.any(inside):
        return
    edge_t = ay / (env + 1e-5)
    midrib = np.exp(-((ay * 11.0) ** 2)) * (1.0 - u_c * 0.45)
    vein_p = np.sin((u_c * 10.0 - ay * 3.8) * math.pi)
    vein = (np.maximum(0.0, vein_p) ** 7) * 0.28 * (1.0 - edge_t * 0.85)
    hl = 0.09 * midrib + 0.07 * vein - 0.13 * (edge_t ** 2)
    r = clamp01(c_base[0] * (1.0 - u_c) + c_tip[0] * u_c + hl)
    g = clamp01(c_base[1] * (1.0 - u_c) + c_tip[1] * u_c + hl * 1.1)
    b = clamp01(c_base[2] * (1.0 - u_c) + c_tip[2] * u_c + hl * 0.6)
    sub = canvas[iy0:iy1 + 1, ix0:ix1 + 1]
    sub[inside, 0] = r[inside]
    sub[inside, 1] = g[inside]
    sub[inside, 2] = b[inside]
    sub[inside, 3] = 1.0
    leaf_h = layer_h + 0.14 * (1.0 - edge_t * edge_t) + 0.10 * midrib + 0.06 * vein - 0.05 * u_c
    h_buf[iy0:iy1 + 1, ix0:ix1 + 1][inside] = leaf_h[inside]
    leaf_r = rough_base + 0.14 * midrib + 0.08 * vein + 0.08 * (edge_t ** 2)
    r_buf[iy0:iy1 + 1, ix0:ix1 + 1][inside] = leaf_r[inside]


def _save_pbr_triplet(paths_entry, c, h_buf, r_buf, n_str=12.0):
    solid = c[:,:,3] > .5
    for _ in range(5):
        total = np.zeros_like(c[:,:,:3])
        weight = np.zeros_like(c[:,:,3])
        for axis in [0,1]:
            for delta in [-1,1]:
                nearby = np.roll(solid, delta, axis)
                total += np.roll(c[:,:,:3],delta,axis)*nearby[:,:,None]
                weight += nearby
        fill = (~solid) & (weight>0)
        c[fill,:3] = total[fill] / weight[fill,None]
        solid |= fill
    write_png_rgba(paths_entry[0], (clamp01(c) * 255.0 + 0.5).astype(np.uint8))
    if h_buf.shape[0] > 512:
        h_ds = 0.25 * (h_buf[0::2, 0::2] + h_buf[1::2, 0::2] + h_buf[0::2, 1::2] + h_buf[1::2, 1::2])
        r_ds = 0.25 * (r_buf[0::2, 0::2] + r_buf[1::2, 0::2] + r_buf[0::2, 1::2] + r_buf[1::2, 1::2])
    else:
        h_ds, r_ds = h_buf, r_buf
    write_jpg_rgb(paths_entry[1], height_to_normal_u8(h_ds, strength=n_str))
    write_jpg_rgb(paths_entry[2], rough_to_rgba_u8(r_ds))


def build_bark_tex(alb_path, nrm_path, rgh_path, seed=77):
    n = 768
    n0 = _tnoise(n, 8, seed)
    n1 = _tnoise(n, 24, seed + 3)
    n2 = _tnoise(n, 64, seed + 7)
    u = np.linspace(0, 1, n, endpoint=False, dtype=np.float32)
    gx, gy = np.meshgrid(u, u)
    broad = _tnoise(n, 15, seed+23)
    coarse = _tnoise(n, 42, seed+41)
    grain = _tnoise(n, 175, seed+91)
    fine = _tnoise(n, 330, seed+13)
    phase = gx+.052*(n0-.5)+.012*(n1-.5)+.006*(coarse-.5)+.0018*(grain-.5)
    fissures = np.ones_like(phase)
    for freq, shift in [(27,0),(46,1.5),(77,3.23)]:
        ridges = np.abs(np.sin(np.pi*freq*phase+shift))
        fissures *= .66+.34*np.power(ridges,.53)
    cracks = np.exp(-((np.sin(phase*31*np.pi)+.11*(n2-.5))/.18)**2)
    h_buf = clamp01(.57*fissures+.18*broad+.13*n2+.13*grain+.08*fine-.27*cracks)
    base_dark = np.array([0.105, 0.083, 0.059], dtype=np.float32)
    base_light = np.array([0.42, 0.36, 0.295], dtype=np.float32)
    lichen = np.array([0.42, 0.44, 0.36], dtype=np.float32)
    t_h = clamp01(h_buf * 1.1 - 0.05)
    col = base_dark[None, None, :] * (1.0 - t_h[:, :, None]) + base_light[None, None, :] * t_h[:, :, None]
    l_mask = np.clip((n0*.5+n2*.24+fine*.11+coarse*.15-.70)*6,0,.74)
    col = col * (1.0 - l_mask[:, :, None]) + lichen[None, None, :] * l_mask[:, :, None]
    col = clamp01(col * (0.85 + 0.30 * fine[:, :, None]))
    write_jpg_rgb(alb_path, (col * 255.0 + 0.5).astype(np.uint8))
    write_jpg_rgb(nrm_path, height_to_normal_u8(h_buf, strength=6.2))
    write_jpg_rgb(rgh_path, rough_to_rgba_u8(0.86 - 0.14 * h_buf))


def build_euca_bark_tex(alb_path, nrm_path, rgh_path, seed=177):
    n = 512
    n0 = _tnoise(n, 6, seed)
    n1 = _tnoise(n, 16, seed + 5)
    n2 = _tnoise(n, 48, seed + 11)
    u = np.linspace(0, 1, n, endpoint=False, dtype=np.float32)
    gx, gy = np.meshgrid(u, u)
    patch = clamp01((n0 * 0.62 + n1 * 0.38 - 0.36) * 2.8)
    ribbon = clamp01(np.sin((gx * 8.0 + gy * 2.0 + n1 * 0.8) * math.pi) * 0.5 + 0.5)
    h_buf = clamp01(0.45 + 0.25 * patch + 0.15 * ribbon + 0.15 * n2)
    cream = np.array([0.74, 0.71, 0.65], dtype=np.float32)
    silver = np.array([0.55, 0.54, 0.50], dtype=np.float32)
    tan = np.array([0.64, 0.51, 0.38], dtype=np.float32)
    col = silver[None, None, :] * (1.0 - patch[:, :, None]) + cream[None, None, :] * patch[:, :, None]
    t_mask = np.clip((ribbon - 0.60) * 1.8, 0.0, 0.55)
    col = col * (1.0 - t_mask[:, :, None]) + tan[None, None, :] * t_mask[:, :, None]
    col = clamp01(col * (0.88 + 0.24 * n2[:, :, None]))
    write_jpg_rgb(alb_path, (col * 255.0 + 0.5).astype(np.uint8))
    write_jpg_rgb(nrm_path, height_to_normal_u8(h_buf, strength=8.0))
    write_jpg_rgb(rgh_path, rough_to_rgba_u8(0.76 - 0.14 * patch))


def build_leaf_broad_tex(paths_entry, seed=101, lobed=False):
    n = 1024
    rng = np.random.default_rng(seed)
    c = np.zeros((n, n, 4), dtype=np.float32)
    h_buf = np.full((n, n), 0.25, dtype=np.float32)
    r_buf = np.full((n, n), 0.58, dtype=np.float32)
    twig = np.array([0.14, 0.10, 0.07, 1.0], dtype=np.float32)
    draw_segment(c, h_buf, r_buf, (512, 1004), (512, 160), 8.0, 2.4, twig, rough=0.84)
    branches = [
        ((512, 886), (220, 660)),
        ((512, 858), (804, 626)),
        ((512, 704), (174, 434)),
        ((512, 674), (848, 404)),
        ((512, 504), (242, 214)),
        ((512, 482), (782, 206)),
        ((512, 314), (344, 128)),
        ((512, 298), (682, 124)),
        ((366, 772), (218, 792)),
        ((658, 742), (808, 756)),
        ((342, 568), (176, 566)),
        ((682, 538), (844, 534)),
        ((378, 360), (216, 330)),
        ((646, 344), (806, 318)),
    ]
    for p0, p1 in branches:
        draw_segment(c, h_buf, r_buf, p0, p1, 4.4, 1.5, twig, rough=0.84)
    spots = []
    for p0, p1 in branches[:8]:
        ang = math.atan2(p1[1] - p0[1], p1[0] - p0[0])
        for t in (0.18, 0.36, 0.54, 0.72, 0.88, 1.00):
            px = p0[0] + (p1[0] - p0[0]) * t
            py = p0[1] + (p1[1] - p0[1]) * t
            for side in (-0.86, -0.25, 0.25, 0.86):
                spots.append((px, py, ang + side + rng.uniform(-0.22, 0.22), 0.94 - 0.22 * t))
    for p0, p1 in branches[8:]:
        ang = math.atan2(p1[1] - p0[1], p1[0] - p0[0])
        for t in (0.34, 0.66, 0.94):
            px = p0[0] + (p1[0] - p0[0]) * t
            py = p0[1] + (p1[1] - p0[1]) * t
            for side in (-0.72, 0.0, 0.68):
                spots.append((px, py, ang + side + rng.uniform(-0.22, 0.22), 0.82))
    for t in (0.10, 0.22, 0.34, 0.46, 0.58, 0.70, 0.82, 0.94):
        px = 512.0 + rng.uniform(-16.0, 16.0)
        py = 920.0 - t * 760.0
        for side in (-1.12, -0.45, 0.45, 1.12):
            spots.append((px, py, -math.pi * 0.5 + side + rng.uniform(-0.22, 0.22), 0.90 - 0.20 * t))
    rng.shuffle(spots)
    for idx, (px, py, ang, sc) in enumerate(spots):
        v = rng.uniform(-0.07, 0.08)
        warm = rng.uniform(-0.03, 0.05)
        cb = (0.185 + v + warm, 0.302 + v, 0.094 + v * 0.55)
        ct = (0.40 + v + warm, 0.546 + v, 0.183 + v * 0.67)
        ln = rng.uniform(58.0, 92.0) * sc
        wd = ln * rng.uniform(0.34, 0.46)
        lh = 0.32 + 0.48 * (idx / max(len(spots) - 1, 1))
        draw_leaf_shape(
            c, h_buf, r_buf, px, py, ang, ln, wd, cb, ct,
            serrate=0.09 if not lobed else 0.045,
            lobes=0.88 if lobed else 0.0,
            layer_h=lh,
            rough_base=rng.uniform(0.56, 0.70),
        )
    _save_pbr_triplet(paths_entry, c, h_buf, r_buf, n_str=6.3)


def build_leaf_needle_tex(paths_entry, seed=202):
    n = 512
    rng = np.random.default_rng(seed)
    c = np.zeros((n, n, 4), dtype=np.float32)
    h_buf = np.full((n, n), 0.25, dtype=np.float32)
    r_buf = np.full((n, n), 0.74, dtype=np.float32)
    twig = np.array([0.30, 0.20, 0.13, 1.0], dtype=np.float32)
    stems = [
        ((256, 492), (256, 44)),
        ((256, 412), (108, 236)),
        ((256, 396), (406, 228)),
        ((256, 294), (120, 126)),
        ((256, 284), (394, 122)),
        ((256, 184), (176, 64)),
        ((256, 178), (336, 62)),
    ]
    for p0, p1 in stems:
        draw_segment(c, h_buf, r_buf, p0, p1, 4.2, 1.5, twig, rough=0.88, h_base=0.32)
        ang = math.atan2(p1[1] - p0[1], p1[0] - p0[0])
        steps = 44
        for k in range(steps):
            t = 0.05 + 0.93 * (k / steps)
            bx = p0[0] + (p1[0] - p0[0]) * t
            by = p0[1] + (p1[1] - p0[1]) * t
            for side in (-1.0, 1.0):
                for _ in range(2):
                    na = ang + side * rng.uniform(0.28, 1.06)
                    nlen = rng.uniform(36.0, 62.0) * (1.0 - 0.34 * t)
                    v = rng.uniform(-0.06, 0.08)
                    col = np.array([0.21 + v + 0.08 * t, 0.42 + v + 0.12 * t, 0.21 + v, 1.0], dtype=np.float32)
                    ex = bx + math.cos(na) * nlen
                    ey = by + math.sin(na) * nlen
                    draw_segment(c, h_buf, r_buf, (bx, by), (ex, ey), 2.0, 0.8, col, rough=0.64, h_base=0.42 + 0.25 * t)
    _save_pbr_triplet(paths_entry, c, h_buf, r_buf, n_str=13.0)


def build_leaf_weeping_tex(paths_entry, seed=303):
    n = 512
    rng = np.random.default_rng(seed)
    c = np.zeros((n, n, 4), dtype=np.float32)
    h_buf = np.full((n, n), 0.25, dtype=np.float32)
    r_buf = np.full((n, n), 0.70, dtype=np.float32)
    twig = np.array([0.34, 0.30, 0.16, 1.0], dtype=np.float32)
    strands = np.linspace(29,483,12)
    for sx in strands:
        y_end = int(rng.uniform(410, 495))
        sway = rng.uniform(-28, 28)
        draw_segment(c, h_buf, r_buf, (sx, 12), (sx + sway, y_end), 2.0, 0.9, twig, rough=0.84)
        for k in range(29):
            t = k / 28.0
            px = sx + sway * t
            py = 20 + (y_end - 30) * t
            if rng.random() < 0.22:
                continue
            for side in (-1.0, 1.0):
                ang = math.pi * 0.5 + side * rng.uniform(0.32, 0.78)
                v = rng.uniform(-0.06, 0.08)
                cb = (0.31 + v, 0.50 + v, 0.19 + v * 0.5)
                ct = (0.48 + v, 0.67 + v, 0.25 + v * 0.5)
                draw_leaf_shape(c, h_buf, r_buf, px, py, ang, rng.uniform(36.0, 56.0), rng.uniform(7.0, 12.0), cb, ct, serrate=0.04, layer_h=0.45 + 0.25 * t)
    _save_pbr_triplet(paths_entry, c, h_buf, r_buf, n_str=10.0)


def build_leaf_blossom_tex(paths_entry, seed=404):
    n = 512
    rng = np.random.default_rng(seed)
    c = np.zeros((n, n, 4), dtype=np.float32)
    h_buf = np.full((n, n), 0.25, dtype=np.float32)
    r_buf = np.full((n, n), 0.62, dtype=np.float32)
    twig = np.array([0.24, 0.16, 0.14, 1.0], dtype=np.float32)
    branches = [
        ((256, 492), (256, 104)),
        ((256, 405), (126, 278)),
        ((256, 390), (386, 268)),
        ((256, 285), (132, 162)),
        ((256, 275), (380, 158)),
        ((256, 185), (192, 84)),
        ((256, 180), (322, 82)),
    ]
    for p0, p1 in branches:
        draw_segment(c, h_buf, r_buf, p0, p1, 4.5, 1.6, twig)
    for p0, p1 in branches:
        for t in (0.30, 0.62, 0.90):
            px = p0[0] + (p1[0] - p0[0]) * t
            py = p0[1] + (p1[1] - p0[1]) * t
            ang = math.atan2(p1[1] - p0[1], p1[0] - p0[0])
            for side in (-0.85, 0.85):
                draw_leaf_shape(c, h_buf, r_buf, px, py, ang + side, 64.0, 25.0, (0.28, 0.48, 0.22), (0.44, 0.62, 0.28), serrate=0.10, layer_h=0.42)
    for p0, p1 in branches:
        for t in (0.24, 0.48, 0.72, 0.96):
            bx = p0[0] + (p1[0] - p0[0]) * t + rng.uniform(-24, 24)
            by = p0[1] + (p1[1] - p0[1]) * t + rng.uniform(-24, 24)
            rot0 = rng.uniform(0, 2.0 * math.pi)
            pr = rng.uniform(34.0, 50.0)
            v = rng.uniform(-0.04, 0.04)
            for p_i in range(5):
                pa = rot0 + (2.0 * math.pi * p_i) / 5.0
                draw_leaf_shape(c, h_buf, r_buf, bx, by, pa, pr, pr * 0.54, (0.94 + v, 0.72 + v, 0.80 + v), (0.99, 0.93, 0.96), serrate=0.0, layer_h=0.68, rough_base=0.52)
            draw_segment(c, h_buf, r_buf, (bx, by), (bx + 1, by), 7.5, 7.5, np.array([0.92, 0.72, 0.28, 1.0], dtype=np.float32), rough=0.68, h_base=0.78)
    _save_pbr_triplet(paths_entry, c, h_buf, r_buf, n_str=9.0)


def build_leaf_palm_tex(paths_entry):
    n = 512
    c = np.zeros((n, n, 4), dtype=np.float32)
    h_buf = np.full((n, n), 0.25, dtype=np.float32)
    r_buf = np.full((n, n), 0.64, dtype=np.float32)
    stem = np.array([0.42, 0.48, 0.22, 1.0], dtype=np.float32)
    draw_segment(c, h_buf, r_buf, (256, 502), (256, 20), 8.0, 2.0, stem, rough=0.72)
    pairs = 28
    for k in range(pairs):
        t = 0.07 + 0.89 * (k / (pairs - 1))
        py = 500 - t * 475
        env = math.sin(math.pow(t, 0.65) * math.pi)
        llen = 68.0 + 174.0 * env
        for s in (-1.0, 1.0):
            ang = -math.pi * 0.5 + s * (1.25 - 0.58 * t)
            draw_leaf_shape(c, h_buf, r_buf, 256, py, ang, llen, 13.0 + 4.0 * env, (0.24, 0.44, 0.16), (0.44, 0.62, 0.24), serrate=0.0, layer_h=0.48 + 0.2 * t, rough_base=0.56)
    _save_pbr_triplet(paths_entry, c, h_buf, r_buf, n_str=11.0)


def build_leaf_fan_tex(paths_entry):
    n = 512
    c = np.zeros((n, n, 4), dtype=np.float32)
    h_buf = np.full((n, n), 0.25, dtype=np.float32)
    r_buf = np.full((n, n), 0.64, dtype=np.float32)
    stem = np.array([0.40, 0.46, 0.20, 1.0], dtype=np.float32)
    draw_segment(c, h_buf, r_buf, (256, 504), (256, 290), 9.0, 6.0, stem, rough=0.74)
    fingers = 21
    for k in range(fingers):
        f = (k / (fingers - 1)) * 2.0 - 1.0
        ang = -math.pi * 0.5 + f * 2.05
        llen = 230.0 - abs(f) * 52.0
        shade = 0.04 if (k % 2 == 0) else -0.04
        draw_leaf_shape(c, h_buf, r_buf, 256, 296, ang, llen, 24.0, (0.26 + shade, 0.46 + shade, 0.18 + shade * 0.5), (0.46 + shade, 0.64 + shade, 0.25 + shade * 0.5), serrate=0.0, layer_h=0.55 + (0.08 if k % 2 == 0 else -0.04), rough_base=0.58)
    _save_pbr_triplet(paths_entry, c, h_buf, r_buf, n_str=11.0)


def build_leaf_fern_tex(paths_entry):
    n = 512
    c = np.zeros((n, n, 4), dtype=np.float32)
    h_buf = np.full((n, n), 0.25, dtype=np.float32)
    r_buf = np.full((n, n), 0.68, dtype=np.float32)
    stem = np.array([0.24, 0.42, 0.14, 1.0], dtype=np.float32)
    draw_segment(c, h_buf, r_buf, (256, 500), (256, 18), 5.0, 1.4, stem, rough=0.78)
    pairs = 24
    for k in range(pairs):
        t = 0.05 + 0.91 * (k / (pairs - 1))
        py = 496 - t * 472
        env = math.sin(math.pow(t, 0.60) * math.pi)
        llen = 36.0 + 164.0 * env
        for s in (-1.0, 1.0):
            ang = -math.pi * 0.5 + s * (1.32 - 0.45 * t)
            draw_leaf_shape(c, h_buf, r_buf, 256, py, ang, llen, 16.0 + 8.0 * env, (0.19, 0.42, 0.12), (0.38, 0.64, 0.18), serrate=0.30, layer_h=0.45 + 0.25 * t, rough_base=0.62)
    _save_pbr_triplet(paths_entry, c, h_buf, r_buf, n_str=12.0)


def _tnoise(n, f, s):
    r = np.random.default_rng(s)
    g = r.random((f, f), dtype=np.float32)
    u = np.linspace(0, f, n, endpoint=False, dtype=np.float32)
    gx, gy = np.meshgrid(u, u)
    x0 = np.floor(gx).astype(np.int32) % f
    y0 = np.floor(gy).astype(np.int32) % f
    x1 = (x0 + 1) % f
    y1 = (y0 + 1) % f
    fx = gx - np.floor(gx)
    fy = gy - np.floor(gy)
    ux = fx * fx * (3.0 - 2.0 * fx)
    uy = fy * fy * (3.0 - 2.0 * fy)
    return (g[y0, x0] * (1 - ux) + g[y0, x1] * ux) * (1 - uy) + (g[y1, x0] * (1 - ux) + g[y1, x1] * ux) * uy


def build_leaf_euca_tex(paths_entry, seed=505):
    n = 1024
    rng = np.random.default_rng(seed)
    c = np.zeros((n, n, 4), dtype=np.float32)
    h_buf = np.full((n, n), 0.22, dtype=np.float32)
    r_buf = np.full((n, n), 0.56, dtype=np.float32)
    twig = np.array([0.36, 0.22, 0.16, 1.0], dtype=np.float32)
    draw_segment(c, h_buf, r_buf, (512, 990), (512, 240), 7.5, 2.2, twig, rough=0.78)
    branches = [
        ((512, 860), (260, 560)),
        ((512, 820), (770, 520)),
        ((512, 620), (230, 320)),
        ((512, 580), (790, 290)),
        ((512, 400), (340, 150)),
        ((512, 380), (680, 145)),
    ]
    for p0, p1 in branches:
        draw_segment(c, h_buf, r_buf, p0, p1, 4.2, 1.6, twig, rough=0.78)
    spots = []
    for p0, p1 in branches:
        ang = math.atan2(p1[1] - p0[1], p1[0] - p0[0])
        for t in (0.28, 0.55, 0.80, 1.00):
            px = p0[0] + (p1[0] - p0[0]) * t
            py = p0[1] + (p1[1] - p0[1]) * t
            for s in (-0.52, 0.0, 0.52):
                spots.append((px, py, ang * 0.4 + math.pi * 0.48 + s * 0.65 + rng.uniform(-0.22, 0.22), 1.0 - 0.18 * t))
    for t in (0.16, 0.36, 0.56, 0.76, 0.94):
        px = 512.0 + rng.uniform(-14.0, 14.0)
        py = 890.0 - t * 680.0
        for s in (-0.65, 0.0, 0.65):
            spots.append((px, py, -math.pi * 0.5 + s + rng.uniform(-0.20, 0.20), 0.94 - 0.18 * t))
    rng.shuffle(spots)
    for idx, (px, py, ang, sc) in enumerate(spots):
        v = rng.uniform(-0.06, 0.07)
        cb = (0.24 + v, 0.38 + v * 0.9, 0.30 + v * 0.8)
        ct = (0.36 + v, 0.50 + v * 0.9, 0.39 + v * 0.8)
        ln = rng.uniform(140.0, 210.0) * sc
        wd = ln * rng.uniform(0.16, 0.23)
        draw_leaf_shape(
            c, h_buf, r_buf, px, py, ang, ln, wd, cb, ct,
            serrate=0.0, lobes=0.0, layer_h=0.35 + 0.45 * (idx / max(len(spots) - 1, 1)),
            rough_base=rng.uniform(0.46, 0.60),
        )
    _save_pbr_triplet(paths_entry, c, h_buf, r_buf, n_str=10.0)


def build_leaf_casuarina_tex(paths_entry, seed=606):
    n = 1024
    rng = np.random.default_rng(seed)
    c = np.zeros((n, n, 4), dtype=np.float32)
    h_buf = np.full((n, n), 0.22, dtype=np.float32)
    r_buf = np.full((n, n), 0.74, dtype=np.float32)
    twig = np.array([0.24, 0.18, 0.13, 1.0], dtype=np.float32)
    draw_segment(c, h_buf, r_buf, (512, 980), (512, 340), 7.0, 2.0, twig, rough=0.84)
    nodes = [(512, 840), (340, 720), (684, 710), (260, 540), (760, 530), (512, 580), (410, 400), (610, 410)]
    for p1 in nodes[1:]:
        draw_segment(c, h_buf, r_buf, (512, min(900, p1[1] + 150)), p1, 3.6, 1.5, twig, rough=0.84)
    for nx, ny in nodes:
        for _ in range(18):
            ang = -math.pi * 0.5 + rng.uniform(-0.42, 0.42)
            ln = rng.uniform(220.0, 420.0)
            segs = 5
            px0, py0 = float(nx) + rng.uniform(-24.0, 24.0), float(ny) + rng.uniform(-16.0, 16.0)
            v = rng.uniform(-0.06, 0.06)
            col = np.array([0.22 + v, 0.34 + v * 1.1, 0.19 + v * 0.6, 1.0], dtype=np.float32)
            for s in range(segs):
                a_s = ang + (s / segs) * rng.uniform(-0.18, 0.18)
                px1 = px0 + math.cos(a_s) * (ln / segs)
                py1 = py0 - abs(math.sin(a_s)) * (ln / segs)
                if 8 <= px1 < n - 8 and 8 <= py1 < n - 8:
                    draw_segment(c, h_buf, r_buf, (px0, py0), (px1, py1), 3.4 - 0.4 * s, 2.2 - 0.3 * s, col, rough=0.72, h_base=0.45 + 0.06 * s)
                px0, py0 = px1, py1
    _save_pbr_triplet(paths_entry, c, h_buf, r_buf, n_str=11.0)


def build_rock_tex(albedo_path, normal_path, rough_path):
    n = 512
    f1 = _tnoise(n, 6, 1) * 0.5 + _tnoise(n, 12, 2) * 0.25 + _tnoise(n, 24, 3) * 0.15 + _tnoise(n, 48, 4) * 0.10
    f2 = _tnoise(n, 16, 5) * 0.5 + _tnoise(n, 32, 6) * 0.3 + _tnoise(n, 96, 7) * 0.2
    cracks = np.abs(_tnoise(n, 8, 8) * 0.6 + _tnoise(n, 16, 9) * 0.4 - 0.5) * 2.0
    crack_m = np.clip((cracks - 0.04) / 0.14, 0.0, 1.0)
    speck = _tnoise(n, 128, 10)
    moss = np.clip((f1 - 0.64) / 0.18, 0.0, 1.0) * (0.4 + 0.6 * f2)
    base = 0.34 + (f1 - 0.5) * 0.18 + (f2 - 0.5) * 0.12 + (speck - 0.5) * 0.10
    r = (base + 0.02) * (0.55 + 0.45 * crack_m)
    g = (base + 0.01) * (0.55 + 0.45 * crack_m)
    b = (base - 0.01) * (0.55 + 0.45 * crack_m)
    r = r * (1.0 - moss * 0.65) + 0.24 * moss * 0.65
    g = g * (1.0 - moss * 0.65) + 0.34 * moss * 0.65
    b = b * (1.0 - moss * 0.65) + 0.17 * moss * 0.65
    alb = np.stack([clamp01(r), clamp01(g), clamp01(b)], axis=-1)
    write_jpg_rgb(albedo_path, (alb * 255.0 + 0.5).astype(np.uint8))
    h = 0.4 + f1 * 0.35 + f2 * 0.18 - (1.0 - crack_m) * 0.25 + speck * 0.06
    write_jpg_rgb(normal_path, height_to_normal_u8(h, strength=16.0))
    rgh = np.clip(0.84 + (0.5 - h) * 0.14 + moss * 0.08, 0.68, 0.96)
    write_jpg_rgb(rough_path, rough_to_rgba_u8(rgh))


def build_succulent_tex(albedo_path, normal_path, rough_path, base_rgb, seed=1515):
    n = 256
    f1 = _tnoise(n, 12, seed) * 0.55 + _tnoise(n, 32, seed + 1) * 0.30 + _tnoise(n, 84, seed + 2) * 0.15
    u = np.linspace(0.0, 1.0, n, endpoint=False, dtype=np.float32)[None, :]
    stripes = 0.5 + 0.5 * np.sin(u * 18.0 * math.pi + f1 * 2.0)
    h = np.clip(0.65 * f1 + 0.35 * stripes, 0.0, 1.0)
    shade = 0.80 + 0.34 * h
    alb = np.empty((n, n, 3), dtype=np.float32)
    alb[:, :, 0] = clamp01(base_rgb[0] * shade)
    alb[:, :, 1] = clamp01(base_rgb[1] * shade)
    alb[:, :, 2] = clamp01(base_rgb[2] * shade)
    write_jpg_rgb(albedo_path, (alb * 255.0 + 0.5).astype(np.uint8))
    write_jpg_rgb(normal_path, height_to_normal_u8(h, strength=8.0))
    rgh = np.clip(0.64 + (0.5 - h) * 0.16, 0.48, 0.84)
    write_jpg_rgb(rough_path, rough_to_rgba_u8(rgh))


def build_petal_tex(albedo_path, normal_path, rough_path):
    n = 256
    u = np.linspace(0.0, 1.0, n, endpoint=False, dtype=np.float32)[None, :]
    v = np.linspace(0.0, 1.0, n, endpoint=False, dtype=np.float32)[:, None]
    u = np.broadcast_to(u, (n, n))
    v = np.broadcast_to(v, (n, n))
    vein = 0.5 + 0.5 * np.sin((u - 0.5) * 32.0 * math.pi)
    grad = np.clip(v, 0.0, 1.0)
    r = clamp01(0.76 + 0.18 * grad + 0.04 * vein)
    g = clamp01(0.20 + 0.22 * grad + 0.04 * vein)
    b = clamp01(0.42 + 0.20 * grad + 0.04 * vein)
    alb = np.stack([r, g, b], axis=-1)
    write_jpg_rgb(albedo_path, (alb * 255.0 + 0.5).astype(np.uint8))
    h = np.clip(0.5 + 0.25 * vein + 0.15 * (1.0 - np.abs(u - 0.5) * 2.0), 0.0, 1.0)
    write_jpg_rgb(normal_path, height_to_normal_u8(h, strength=6.0))
    rgh = np.clip(0.52 + 0.10 * (1.0 - grad), 0.42, 0.68)
    write_jpg_rgb(rough_path, rough_to_rgba_u8(rgh))


def build_wood_cut_tex(albedo_path, normal_path, rough_path):
    n = 256
    u = np.linspace(-1.0, 1.0, n, endpoint=False, dtype=np.float32)[None, :]
    v = np.linspace(-1.0, 1.0, n, endpoint=False, dtype=np.float32)[:, None]
    r = np.sqrt(u * u + v * v)
    ang = np.arctan2(v, u)
    wobble = 0.035 * np.sin(ang * 5.0) + 0.018 * np.cos(ang * 11.0)
    rings = 0.5 + 0.5 * np.sin((r + wobble) * 54.0 * math.pi)
    heart = 1.0 - smoothstep(0.18, 0.58, r)
    cracks = np.exp(-((np.abs(np.sin(ang * 3.0 + 0.4))) * 22.0)) * smoothstep(0.05, 0.85, r)
    grain = _tnoise(n, 32, 919)
    h = np.clip(0.55 + 0.22 * rings + 0.14 * grain - 0.35 * cracks, 0.0, 1.0)
    base_r = 0.66 - 0.16 * heart - 0.12 * rings - 0.26 * cracks + (grain - 0.5) * 0.08
    base_g = 0.50 - 0.14 * heart - 0.11 * rings - 0.22 * cracks + (grain - 0.5) * 0.07
    base_b = 0.31 - 0.10 * heart - 0.08 * rings - 0.15 * cracks + (grain - 0.5) * 0.05
    alb = np.stack([clamp01(base_r), clamp01(base_g), clamp01(base_b)], axis=-1)
    write_jpg_rgb(albedo_path, (alb * 255.0 + 0.5).astype(np.uint8))
    write_jpg_rgb(normal_path, height_to_normal_u8(h, strength=8.0))
    rgh = np.clip(0.76 + 0.14 * (1.0 - rings) + 0.10 * cracks, 0.58, 0.94)
    write_jpg_rgb(rough_path, rough_to_rgba_u8(rgh))


def build_leaf_spray_tex(paths_entry, seed, length=(40.0, 62.0), slim=(0.19, 0.26), lobed=False, tone=(0.0, 0.0, 0.0)):
    n = 1024
    rng = np.random.default_rng(seed)
    c = np.zeros((n, n, 4), dtype=np.float32)
    h_buf = np.full((n, n), 0.25, dtype=np.float32)
    r_buf = np.full((n, n), 0.66, dtype=np.float32)
    twig = np.array([0.20, 0.15, 0.10, 1.0], dtype=np.float32)
    shoots = [((512.0, 1010.0), (512.0 + rng.uniform(-30, 30), 120.0), 6.5)]
    for k in range(9):
        t = 0.10 + 0.085 * k
        for side in (-1, 1):
            base = (512.0 + rng.uniform(-6, 6), 1010.0 - 890.0 * t)
            reach = (430.0 - 250.0 * t) * rng.uniform(0.86, 1.08)
            lean = rng.uniform(0.34, 0.72)
            tip = (base[0] + side * reach * math.cos(lean), base[1] - reach * math.sin(lean))
            shoots.append((base, tip, 3.6))
            for f in (0.42, 0.70):
                p = (base[0] + (tip[0] - base[0]) * f, base[1] + (tip[1] - base[1]) * f)
                a = -math.pi / 2 + side * rng.uniform(-0.15, 0.55)
                l = reach * rng.uniform(0.28, 0.42)
                shoots.append((p, (p[0] + l * math.cos(a), p[1] + l * math.sin(a)), 2.2))
    for p0, p1, w in shoots:
        draw_segment(c, h_buf, r_buf, p0, p1, w, 1.2, twig, rough=0.86)
    spots = []
    for p0, p1, w in shoots:
        span = math.hypot(p1[0] - p0[0], p1[1] - p0[1])
        ang = math.atan2(p1[1] - p0[1], p1[0] - p0[0])
        steps = max(3, int(span / (length[0] * 0.70)))
        for i in range(1 if w < 5 else 3, steps + 1):
            t = i / steps
            for side in (-1, 1):
                a = ang + side * rng.uniform(0.70, 1.25) * (1.0 - 0.45 * t)
                spots.append((p0[0] + (p1[0] - p0[0]) * t, p0[1] + (p1[1] - p0[1]) * t, a, 1.0 - 0.28 * t))
        spots.append((p1[0], p1[1], ang, 0.82))
    rng.shuffle(spots)
    for idx, (px, py, ang, sc) in enumerate(spots):
        depth = idx / max(len(spots) - 1, 1)
        v = rng.normal(0.0, 0.028) + 0.05 * (depth - 0.5)
        young = rng.random() < 0.12
        cb = (0.292 + v + tone[0] + 0.05 * young, 0.418 + v + tone[1] + 0.05 * young, 0.165 + v * 0.6 + tone[2])
        ct = (cb[0] + 0.055, cb[1] + 0.070, cb[2] + 0.025)
        ln = rng.uniform(*length) * sc
        draw_leaf_shape(
            c, h_buf, r_buf, px, py, ang, ln, ln * rng.uniform(*slim), cb, ct,
            serrate=0.05 if lobed else 0.0, lobes=0.70 if lobed else 0.0,
            layer_h=0.30 + 0.45 * depth, rough_base=rng.uniform(0.62, 0.74),
        )
    _save_pbr_triplet(paths_entry, c, h_buf, r_buf, n_str=2.6)


def ensure_textures(tex_dir):
    os.makedirs(tex_dir, exist_ok=True)

    def trip(tag, alb_ext="png"):
        return (
            os.path.join(tex_dir, f"{tag}_alb.{alb_ext}"),
            os.path.join(tex_dir, f"{tag}_nrm.jpg"),
            os.path.join(tex_dir, f"{tag}_rgh.jpg"),
        )

    paths = {
        "bark": trip("bark", "jpg"),
        "euca_bark": trip("euca_bark", "jpg"),
        "wood_cut": trip("wood_cut", "jpg"),
        "broad": trip("leaf_broad"),
        "spray": trip("leaf_spray"),
        "spray_lobed": trip("leaf_spray_lobed"),
        "lobed": trip("leaf_lobed"),
        "needle": trip("leaf_needle"),
        "weeping": trip("leaf_weeping"),
        "blossom": trip("leaf_blossom"),
        "euca": trip("leaf_euca"),
        "casuarina": trip("leaf_casuarina"),
        "palm": trip("leaf_palm"),
        "fan": trip("leaf_fan"),
        "fern": trip("leaf_fern"),
        "rock": trip("rock", "jpg"),
        "agave": trip("agave", "jpg"),
        "cactus": trip("cactus", "jpg"),
        "petal": trip("petal", "jpg"),
    }
    build_bark_tex(*paths["bark"], seed=77)
    build_euca_bark_tex(*paths["euca_bark"], seed=177)
    build_wood_cut_tex(*paths["wood_cut"])
    build_leaf_broad_tex(paths["broad"], seed=101, lobed=False)
    build_leaf_broad_tex(paths["lobed"], seed=117, lobed=True)
    build_leaf_spray_tex(paths["spray"], 311)
    build_leaf_spray_tex(paths["spray_lobed"], 327, length=(54.0, 82.0), slim=(0.30, 0.40), lobed=True, tone=(0.012, 0.006, -0.012))
    build_leaf_needle_tex(paths["needle"], seed=202)
    build_leaf_weeping_tex(paths["weeping"], seed=303)
    build_leaf_blossom_tex(paths["blossom"], seed=404)
    build_leaf_euca_tex(paths["euca"], seed=505)
    build_leaf_casuarina_tex(paths["casuarina"], seed=606)
    build_leaf_palm_tex(paths["palm"])
    build_leaf_fan_tex(paths["fan"])
    build_leaf_fern_tex(paths["fern"])
    build_rock_tex(*paths["rock"])
    build_succulent_tex(*paths["agave"], (0.34, 0.52, 0.39), seed=1515)
    build_succulent_tex(*paths["cactus"], (0.28, 0.46, 0.24), seed=1616)
    build_petal_tex(*paths["petal"])
    return paths


def make_bark_material(name="bark", tint=(1.0, 1.0, 1.0), tex_triplet=None):
    mat = bpy.data.materials.new(name=name)
    if not mat.node_tree:
        mat.use_nodes = True
    nt = mat.node_tree
    bsdf = nt.nodes["Principled BSDF"]
    bsdf.inputs["Roughness"].default_value = 0.90
    bsdf.inputs["Metallic"].default_value = 0.0
    if tex_triplet is not None:
        alb_path, nrm_path, rgh_path = tex_triplet
    else:
        alb_path = os.path.join(WORLD_TEX_DIR, "bark_albedo.png")
        nrm_path = os.path.join(WORLD_TEX_DIR, "bark_normal.png")
        rgh_path = os.path.join(WORLD_TEX_DIR, "bark_orm.png")
    if os.path.exists(alb_path):
        img_a = bpy.data.images.load(alb_path, check_existing=True)
        img_a.pack()
        tex_a = nt.nodes.new("ShaderNodeTexImage")
        tex_a.image = img_a
        if tint != (1.0, 1.0, 1.0):
            mix = nt.nodes.new("ShaderNodeMix")
            mix.data_type = "RGBA"
            mix.blend_type = "MULTIPLY"
            mix.inputs["Factor"].default_value = 1.0
            mix.inputs[7].default_value = (tint[0], tint[1], tint[2], 1.0)
            nt.links.new(tex_a.outputs["Color"], mix.inputs[6])
            nt.links.new(mix.outputs[2], bsdf.inputs["Base Color"])
        else:
            nt.links.new(tex_a.outputs["Color"], bsdf.inputs["Base Color"])
    if os.path.exists(rgh_path):
        img_o = bpy.data.images.load(rgh_path, check_existing=True)
        img_o.colorspace_settings.name = "Non-Color"
        img_o.pack()
        tex_o = nt.nodes.new("ShaderNodeTexImage")
        tex_o.image = img_o
        if tex_triplet is not None:
            nt.links.new(tex_o.outputs["Color"], bsdf.inputs["Roughness"])
        else:
            sep = nt.nodes.new("ShaderNodeSeparateColor")
            nt.links.new(tex_o.outputs["Color"], sep.inputs["Color"])
            nt.links.new(sep.outputs["Green"], bsdf.inputs["Roughness"])
    if os.path.exists(nrm_path):
        img_n = bpy.data.images.load(nrm_path, check_existing=True)
        img_n.colorspace_settings.name = "Non-Color"
        img_n.pack()
        tex_n = nt.nodes.new("ShaderNodeTexImage")
        tex_n.image = img_n
        nmap = nt.nodes.new("ShaderNodeNormalMap")
        nmap.inputs["Strength"].default_value = 0.92
        nt.links.new(tex_n.outputs["Color"], nmap.inputs["Color"])
        nt.links.new(nmap.outputs["Normal"], bsdf.inputs["Normal"])
    return mat


def make_foliage_material(tex_triplet, name="foliage", roughness=0.72, normal_str=0.82):
    alb_path, nrm_path, rgh_path = tex_triplet
    mat = bpy.data.materials.new(name=name)
    if not mat.node_tree:
        mat.use_nodes = True
    mat.use_backface_culling = False
    nt = mat.node_tree
    bsdf = nt.nodes["Principled BSDF"]
    bsdf.inputs["Roughness"].default_value = roughness
    bsdf.inputs["Metallic"].default_value = 0.0
    img = bpy.data.images.load(alb_path, check_existing=True)
    img.pack()
    tex = nt.nodes.new("ShaderNodeTexImage")
    tex.image = img
    nt.links.new(tex.outputs["Color"], bsdf.inputs["Base Color"])
    clip = nt.nodes.new("ShaderNodeMath")
    clip.operation = "GREATER_THAN"
    clip.inputs[1].default_value = 0.5
    nt.links.new(tex.outputs["Alpha"], clip.inputs[0])
    nt.links.new(clip.outputs["Value"], bsdf.inputs["Alpha"])
    if rgh_path and os.path.exists(rgh_path):
        img_r = bpy.data.images.load(rgh_path, check_existing=True)
        img_r.colorspace_settings.name = "Non-Color"
        img_r.pack()
        tex_r = nt.nodes.new("ShaderNodeTexImage")
        tex_r.image = img_r
        nt.links.new(tex_r.outputs["Color"], bsdf.inputs["Roughness"])
    if nrm_path and os.path.exists(nrm_path):
        img_n = bpy.data.images.load(nrm_path, check_existing=True)
        img_n.colorspace_settings.name = "Non-Color"
        img_n.pack()
        tex_n = nt.nodes.new("ShaderNodeTexImage")
        tex_n.image = img_n
        nmap = nt.nodes.new("ShaderNodeNormalMap")
        nmap.inputs["Strength"].default_value = normal_str
        nt.links.new(tex_n.outputs["Color"], nmap.inputs["Color"])
        nt.links.new(nmap.outputs["Normal"], bsdf.inputs["Normal"])
    return mat


def make_solid_material(name, base_color, roughness=0.80, tex_triplet=None, normal_str=0.88):
    mat = bpy.data.materials.new(name=name)
    if not mat.node_tree:
        mat.use_nodes = True
    nt = mat.node_tree
    bsdf = nt.nodes["Principled BSDF"]
    bsdf.inputs["Base Color"].default_value = base_color
    bsdf.inputs["Roughness"].default_value = roughness
    bsdf.inputs["Metallic"].default_value = 0.0
    if tex_triplet is not None:
        alb_path, nrm_path, rgh_path = tex_triplet
        if alb_path and os.path.exists(alb_path):
            img_a = bpy.data.images.load(alb_path, check_existing=True)
            img_a.pack()
            tex_a = nt.nodes.new("ShaderNodeTexImage")
            tex_a.image = img_a
            nt.links.new(tex_a.outputs["Color"], bsdf.inputs["Base Color"])
        if rgh_path and os.path.exists(rgh_path):
            img_r = bpy.data.images.load(rgh_path, check_existing=True)
            img_r.colorspace_settings.name = "Non-Color"
            img_r.pack()
            tex_r = nt.nodes.new("ShaderNodeTexImage")
            tex_r.image = img_r
            nt.links.new(tex_r.outputs["Color"], bsdf.inputs["Roughness"])
        if nrm_path and os.path.exists(nrm_path):
            img_n = bpy.data.images.load(nrm_path, check_existing=True)
            img_n.colorspace_settings.name = "Non-Color"
            img_n.pack()
            tex_n = nt.nodes.new("ShaderNodeTexImage")
            tex_n.image = img_n
            nmap = nt.nodes.new("ShaderNodeNormalMap")
            nmap.inputs["Strength"].default_value = normal_str
            nt.links.new(tex_n.outputs["Color"], nmap.inputs["Color"])
            nt.links.new(nmap.outputs["Normal"], bsdf.inputs["Normal"])
    return mat


def add_branch_tube(bm, uv_layer, col_layer, points, radii, sides, mat_idx, u_scale=1.0, v_scale=0.5, cap_end=True, cap_start=False, cap_mat_idx=None):
    rings = []
    v_acc = 0.0
    v_coords = [0.0]
    for k in range(1, len(points)):
        v_acc += (points[k] - points[k - 1]).length * v_scale
        v_coords.append(v_acc)
    prev_x = None
    for idx, (pt, rad) in enumerate(zip(points, radii)):
        if idx == 0:
            tangent = (points[1] - points[0]).normalized()
        elif idx == len(points) - 1:
            tangent = (points[-1] - points[-2]).normalized()
        else:
            tangent = (points[idx + 1] - points[idx - 1]).normalized()
        if prev_x is None:
            ref = Vector((1.0, 0.0, 0.0)) if abs(tangent.x) < 0.85 else Vector((0.0, 1.0, 0.0))
            x_ax = ref.cross(tangent).normalized()
        else:
            x_ax = prev_x - tangent * prev_x.dot(tangent)
            if x_ax.length < 1e-4:
                x_ax = Vector((1.0, 0.0, 0.0)).cross(tangent)
            x_ax.normalize()
        y_ax = tangent.cross(x_ax).normalized()
        prev_x = x_ax
        ring = []
        for s in range(sides):
            a = (2.0 * math.pi * s) / sides
            flute = 1.0 + (0.16 * math.cos(a * 5.0) if idx == 0 and rad > 0.15 else 0.0)
            p = pt + (x_ax * math.cos(a) + y_ax * math.sin(a)) * (rad * flute)
            ring.append(bm.verts.new(p))
        rings.append(ring)
    for k in range(len(rings) - 1):
        ra = rings[k]
        rb = rings[k + 1]
        va = v_coords[k]
        vb = v_coords[k + 1]
        for s in range(sides):
            ns = (s + 1) % sides
            f = bm.faces.new((ra[s], ra[ns], rb[ns], rb[s]))
            f.material_index = mat_idx
            u0 = (s / sides) * u_scale
            u1 = ((s + 1) / sides) * u_scale
            uvs = [(u0, va), (u1, va), (u1, vb), (u0, vb)]
            for loop, uv in zip(f.loops, uvs):
                loop[uv_layer].uv = uv
                loop[col_layer] = (1.0, 1.0, 1.0, 1.0)
    c_mat = mat_idx if cap_mat_idx is None else cap_mat_idx
    if cap_start and len(rings) > 0:
        f_bot = bm.faces.new(list(reversed(rings[0])))
        f_bot.material_index = c_mat
        n_s = len(f_bot.loops)
        for li, loop in enumerate(f_bot.loops):
            a = 2.0 * math.pi * (li / max(n_s, 1))
            loop[uv_layer].uv = (0.5 + 0.44 * math.cos(a), 0.5 + 0.44 * math.sin(a))
            loop[col_layer] = (1.0, 1.0, 1.0, 1.0)
    if cap_end and len(rings) > 0:
        f_top = bm.faces.new(rings[-1])
        f_top.material_index = c_mat
        n_s = len(f_top.loops)
        for li, loop in enumerate(f_top.loops):
            a = 2.0 * math.pi * (li / max(n_s, 1))
            loop[uv_layer].uv = (0.5 + 0.44 * math.cos(a), 0.5 + 0.44 * math.sin(a))
            loop[col_layer] = (1.0, 1.0, 1.0, 1.0)


def add_curved_foliage_shell(bm, uv_layer, col_layer, center, forward, up, width, length, bend_z, cup_z, mat_idx, vcol=(1.0, 1.0, 1.0, 0.85)):
    fwd = forward.normalized()
    u_vec = up - fwd * up.dot(fwd)
    if u_vec.length < 1e-4:
        u_vec = Vector((0.0, 0.0, 1.0)) if abs(fwd.z) < 0.9 else Vector((1.0, 0.0, 0.0))
        u_vec = u_vec - fwd * u_vec.dot(fwd)
    u_vec.normalize()
    right = fwd.cross(u_vec).normalized()
    u_steps = (-0.5, 0.0, 0.5)
    v_steps = (0.0, 0.5, 1.0)
    grid = []
    for vi, v in enumerate(v_steps):
        row = []
        for ui, u in enumerate(u_steps):
            lx = u * width
            ly = (v - 0.15) * length
            lz = -bend_z * (v * v) - cup_z * (u * u * 4.0)
            pos = center + right * lx + fwd * ly + u_vec * lz
            row.append(bm.verts.new(pos))
        grid.append(row)
    for vi in range(2):
        for ui in range(2):
            v00 = grid[vi][ui]
            v10 = grid[vi][ui + 1]
            v11 = grid[vi + 1][ui + 1]
            v01 = grid[vi + 1][ui]
            f = bm.faces.new((v00, v10, v11, v01))
            f.material_index = mat_idx
            u0 = ui * 0.5
            u1 = (ui + 1) * 0.5
            v0 = vi * 0.5
            v1 = (vi + 1) * 0.5
            for loop, uv in zip(f.loops, [(u0, v0), (u1, v0), (u1, v1), (u0, v1)]):
                loop[uv_layer].uv = uv
                loop[col_layer] = vcol


def add_foliage_cluster_3d(bm, uv_layer, col_layer, center, crown_center, size_w, size_l, rng, mat_idx, droop=0.22, count=3, sky_ao=0.85):
    out = center - crown_center
    if out.length < 1e-3:
        out = Vector((0.0, 0.0, 1.0))
    out.normalize()
    n_cards = max(count, 2)
    base_yaw = rng.uniform(0.0, 2.0 * math.pi)
    for ci in range(n_cards):
        yaw = base_yaw + ci * (2.0 * math.pi / n_cards) + rng.uniform(-0.35, 0.35)
        pitch = rng.uniform(-0.38, 0.68)
        horiz = Vector((math.cos(yaw), math.sin(yaw), 0.0))
        fwd = (out * 0.40 + horiz * 0.60 + Vector((0.0, 0.0, pitch))).normalized()
        roll_ax = Vector((-horiz.y, horiz.x, 0.0)) * rng.uniform(-0.65, 0.65)
        up = (out * 0.48 + Vector((0.0, 0.0, 0.72)) + roll_ax).normalized()
        off = Vector((rng.uniform(-0.14, 0.14), rng.uniform(-0.14, 0.14), rng.uniform(-0.12, 0.12))) * size_w
        bright = rng.uniform(0.84, 1.12) * (0.64 + 0.40 * sky_ao)
        r_v = min(1.0, bright * rng.uniform(0.92, 1.07))
        g_v = min(1.0, bright * rng.uniform(0.95, 1.06))
        b_v = min(1.0, bright * rng.uniform(0.88, 1.04))
        add_curved_foliage_shell(
            bm, uv_layer, col_layer,
            center + off, fwd, up,
            size_w * rng.uniform(0.82, 1.14),
            size_l * rng.uniform(0.82, 1.14),
            size_l * droop,
            size_w * 0.22,
            mat_idx,
            vcol=(r_v, g_v, b_v, max(0.38, min(1.0, sky_ao))),
        )


def finalize_and_export(bm, name, mats, target_height=None, center_xy=True, ground_z_offset=0.0):
    min_z = min(v.co.z for v in bm.verts)
    for v in bm.verts:
        v.co.z -= (min_z - ground_z_offset)
    if center_xy and not name.startswith(("tree_", "shrub_")):
        xs = [v.co.x for v in bm.verts]
        ys = [v.co.y for v in bm.verts]
        cx = 0.5 * (min(xs) + max(xs))
        cy = 0.5 * (min(ys) + max(ys))
        for v in bm.verts:
            v.co.x -= cx
            v.co.y -= cy
    if target_height is not None:
        max_z = max(v.co.z for v in bm.verts)
        if max_z > 1e-4:
            sc = target_height / max_z
            for v in bm.verts:
                v.co *= sc
    bmesh.ops.triangulate(bm, faces=bm.faces)
    mesh = bpy.data.meshes.new(name)
    bm.to_mesh(mesh)
    bm.free()
    for m in mats:
        mesh.materials.append(m)
    for p in mesh.polygons:
        p.use_smooth = True
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.collection.objects.link(obj)
    os.makedirs(OUT_DIR, exist_ok=True)
    path = os.path.join(OUT_DIR, f"{name}.glb")
    bpy.ops.export_scene.gltf(
        filepath=path,
        export_format="GLB",
        export_materials="EXPORT",
        export_image_format="AUTO",
        export_image_quality=86,
        export_texcoords=True,
        export_normals=True,
        export_tangents=True,
        export_vertex_color="ACTIVE",
    )
    print(f"exported {path} ({os.path.getsize(path)} bytes)")


def build_deciduous_tree(name, tex_triplet, seed, crown_rx, crown_ry, crown_z0, crown_z1, n_limbs, limb_spread, limb_rise, tufts_n, shell_w, shell_l, bark_tint=(1.0, 1.0, 1.0), trunk_r=0.34, vase=False, bark_triplet=None):
    clear_scene()
    rng = np.random.default_rng(seed)
    mat_bark = make_bark_material("bark", tint=bark_tint, tex_triplet=bark_triplet)
    mat_leaf = make_foliage_material(tex_triplet, "foliage", roughness=0.63, normal_str=0.72)
    bm = bmesh.new()
    uv = bm.loops.layers.uv.verify()
    col = bm.loops.layers.color.verify()
    up = Vector((0,0,1))
    def direction(a):
        return Vector((math.cos(a),math.sin(a),0))

    def limb(points, radii, sides):
        add_branch_tube(bm, uv, col, points, radii, sides, 0, u_scale=1.0, v_scale=.53)

    def shoot(base, end, r):
        bend = direction(rng.uniform(0,6.28))*rng.uniform(.08,.21)
        mid = base.lerp(end,.51) + bend - .07*up
        limb([base,mid,end],[r,r*.61,.008],4)
        return mid

    height = crown_z1-crown_z0
    centre = up*(crown_z0+.5*height)
    def leaf(point, count, size=1.0):
        light = .58 + .27*(point.z-crown_z0)/height + .15*point.xy.length/crown_rx
        add_foliage_cluster_3d(bm, uv, col, point, centre, shell_w*size, shell_l*size, rng, 1,
                               droop=rng.uniform(.12,.32), count=count, sky_ao=min(1,light))

    trunk = []
    radius = []
    dbh = trunk_r*.68
    lean = direction(seed)*rng.uniform(.16,.44)
    for i,z in enumerate([-.35,0,.26,.7,1.3,1.9,2.42,2.78,3.28,3.87,4.65,5.4,6.3,7.2,8.12,8.91]):
        t = max(0,z/crown_z1)
        bend = direction(seed+9*t)*min(.14,t*.37)
        trunk.append(up*z+lean*t+bend)
        radius.append(dbh*(1-.82*t**1.24)*[1.76,1.52,1.22,1.06,1.0][min(i,4)])
    limb(trunk,radius,14)
    n = n_limbs+3
    for i in range(n):
        f = i/(n-1)
        angle = i*2.39996+seed+rng.uniform(-.29,.29)
        d = direction(angle)
        side = direction(angle+math.pi/2)
        start = trunk[6+round(f*7)]
        stretch = math.sqrt(1-(f*.94)**2)
        reach = limb_spread*stretch*rng.uniform(.89,1.17)
        rise = min(crown_z1-start.z-.56,limb_rise*(.69+.60*f)+rng.uniform(-.42,.51))
        if vase:
            rise += .83*(1-f)
        arc = rng.uniform(-.52,.52)
        arm = [start]
        for t in [.23,.48,.77,1.]:
            drift = side*(arc*math.sin(t*math.pi)+rng.uniform(-.17,.17))
            arm.append(start+d*reach*t**(1.34 if vase else .85)+up*rise*t**(.78 if vase else 1.24)+drift)
        r = dbh*(.54-.26*f)
        limb(arm,[r,r*.82,r*.61,r*.38,.016],6)
        leaf(arm[-1],4)
        for j in range(4):
            origin = arm[1+j%3]
            turn = (-1 if j%2 else 1)*rng.uniform(.58,1.21)
            branch = direction(angle+turn)
            span = rng.uniform(.28,.47)*min(crown_rx,crown_ry)*(1-.34*f)
            dz = rng.uniform(.53,1.68) if j!=3 else rng.uniform(.1,.64)
            tip = origin+branch*span+up*dz
            middle = shoot(origin,tip,r*.44)
            leaf(tip,3)
            for sign in [-1,1]:
                out = direction(angle+turn+sign*rng.uniform(.41,1.17))
                twig = middle+out*span*rng.uniform(.39,.82)+up*rng.uniform(.30,1.09)
                shoot(middle,twig,.022)
                leaf(twig,3,.96)
    for i in range(9):
        d = direction(i*2.4)
        start = trunk[11+i%5]
        tip = start+d*rng.uniform(.65,1.63)+up*rng.uniform(.27,1.33)
        shoot(start,tip,.034)
        leaf(tip,4)
    finalize_and_export(bm, name, [mat_bark, mat_leaf], target_height=10.0, ground_z_offset=-.35)


def build_eucalyptus_tree(name, tex_triplet, seed, bark_triplet=None):
    clear_scene()
    rng = np.random.default_rng(seed)
    mat_bark = make_bark_material("bark", tint=(1.0, 1.0, 1.0), tex_triplet=bark_triplet)
    mat_leaf = make_foliage_material(tex_triplet, "foliage", roughness=0.50, normal_str=0.88)
    bm = bmesh.new()
    uv_layer = bm.loops.layers.uv.verify()
    col_layer = bm.loops.layers.color.verify()
    trunk_pts = []
    trunk_rads = []
    for k in range(11):
        t = k / 10.0
        z = t * 5.2
        px = math.sin(t * 2.8 + seed) * 0.22 * t + 0.14 * t
        py = math.cos(t * 2.4 + seed) * 0.18 * t - 0.10 * t
        flare = 1.55 * math.exp(-t * 7.5) + 1.0
        r = 0.31 * (1.0 - 0.48 * t) * (0.78 + 0.22 * flare if k == 0 else 1.0)
        trunk_pts.append(Vector((px, py, z)))
        trunk_rads.append(r)
    add_branch_tube(bm, uv_layer, col_layer, trunk_pts, trunk_rads, 12, 0, u_scale=1.4, v_scale=0.55)
    for r_i in range(4):
        ra = (2.0 * math.pi * r_i) / 4.0 + rng.uniform(-0.3, 0.3)
        rd = Vector((math.cos(ra), math.sin(ra), 0.0))
        add_branch_tube(bm, uv_layer, col_layer, [rd * 0.42, rd * 0.24 + Vector((0, 0, 0.30)), trunk_pts[1]], [0.08, 0.10, 0.12], 6, 0)
    crown_center = Vector((0.0, 0.0, 7.2))
    branch_tips = []
    n_limbs = 5
    for i in range(n_limbs):
        a = (2.0 * math.pi * i) / n_limbs + rng.uniform(-0.28, 0.28)
        p0 = trunk_pts[7 + (i % 3)]
        r0 = trunk_rads[7 + (i % 3)] * 0.70
        reach = rng.uniform(2.5, 3.5)
        rise = rng.uniform(3.2, 4.4)
        dxy = Vector((math.cos(a), math.sin(a), 0.0))
        pts = [p0]
        rads = [r0]
        for s in range(1, 5):
            ft = s / 4.0
            wob = Vector((rng.uniform(-0.22, 0.22), rng.uniform(-0.22, 0.22), rng.uniform(-0.14, 0.18))) * ft
            pts.append(p0 + dxy * (reach * math.pow(ft, 0.90)) + Vector((0.0, 0.0, rise * math.pow(ft, 1.08))) + wob)
            rads.append(max(0.028, r0 * (1.0 - 0.78 * ft)))
        add_branch_tube(bm, uv_layer, col_layer, pts, rads, 6, 0, u_scale=1.0, v_scale=0.6)
        branch_tips.append((pts[-1], 0.98))
        for sub_i in range(3):
            sp0 = pts[1 + (sub_i % 3)]
            sa = a + (-0.68 + sub_i * 0.68) + rng.uniform(-0.24, 0.24)
            sd = Vector((math.cos(sa), math.sin(sa), 0.0))
            slen = reach * rng.uniform(0.45, 0.65)
            sp1 = sp0 + sd * (slen * 0.5) + Vector((0.0, 0.0, rise * 0.25))
            sp2 = sp0 + sd * slen + Vector((0.0, 0.0, rise * 0.42 + rng.uniform(-0.18, 0.25)))
            add_branch_tube(bm, uv_layer, col_layer, [sp0, sp1, sp2], [rads[2] * 0.60, rads[2] * 0.35, 0.016], 5, 0)
            branch_tips.append((sp2, 0.96))
            for tw_i in (-1.0, 1.0):
                ta = sa + tw_i * rng.uniform(0.38, 0.68)
                td = Vector((math.cos(ta), math.sin(ta), 0.0))
                tp2 = sp1 + td * (slen * 0.48) + Vector((0.0, 0.0, 0.32))
                add_branch_tube(bm, uv_layer, col_layer, [sp1, tp2], [0.020, 0.008], 4, 0)
                branch_tips.append((tp2, 0.98))
    for tip, ao in branch_tips:
        add_foliage_cluster_3d(bm, uv_layer, col_layer, tip, crown_center, 1.08, 1.24, rng, 1, droop=0.46, count=3, sky_ao=ao)
    golden = 2.39996323
    for k in range(110):
        t = (k + 0.5) / 110.0
        ang = k * golden + rng.uniform(-0.2, 0.2)
        z_norm = -0.75 + 1.55 * t
        prof = math.sqrt(max(0.08, 1.0 - z_norm * z_norm * 0.72))
        rad_f = rng.uniform(0.55, 1.05)
        px = math.cos(ang) * 3.3 * prof * rad_f
        py = math.sin(ang) * 3.1 * prof * rad_f
        pz = 7.1 + z_norm * 2.4 + rng.uniform(-0.25, 0.25)
        add_foliage_cluster_3d(bm, uv_layer, col_layer, Vector((px, py, pz)), crown_center, 1.04, 1.22, rng, 1, droop=0.48, count=2, sky_ao=0.55 + 0.42 * rad_f)
    finalize_and_export(bm, name, [mat_bark, mat_leaf], target_height=10.5)


def build_casuarina_tree(name, tex_triplet, seed, bark_triplet=None):
    clear_scene()
    rng = np.random.default_rng(seed)
    mat_bark = make_bark_material("bark", tint=(0.74, 0.70, 0.66), tex_triplet=bark_triplet)
    mat_leaf = make_foliage_material(tex_triplet, "foliage", roughness=0.72, normal_str=0.85)
    bm = bmesh.new()
    uv_layer = bm.loops.layers.uv.verify()
    col_layer = bm.loops.layers.color.verify()
    trunk_pts = [
        Vector((0.0, 0.0, 0.0)),
        Vector((0.06, -0.04, 1.3)),
        Vector((0.10, 0.04, 2.8)),
        Vector((0.04, 0.08, 4.4)),
        Vector((-0.02, 0.02, 6.2)),
        Vector((0.0, 0.0, 8.2)),
    ]
    trunk_rads = [0.34, 0.25, 0.20, 0.15, 0.10, 0.04]
    add_branch_tube(bm, uv_layer, col_layer, trunk_pts, trunk_rads, 10, 0, u_scale=1.4, v_scale=0.6)
    crown_center = Vector((0.0, 0.0, 6.4))
    branch_tips = []
    n_limbs = 7
    for i in range(n_limbs):
        a = (2.0 * math.pi * i) / n_limbs + rng.uniform(-0.22, 0.22)
        idx0 = 2 + (i % 3)
        p0 = trunk_pts[idx0]
        r0 = trunk_rads[idx0] * 0.65
        dxy = Vector((math.cos(a), math.sin(a), 0.0))
        reach = rng.uniform(1.6, 2.5)
        rise = rng.uniform(2.4, 3.6)
        pts = [
            p0,
            p0 + dxy * (reach * 0.45) + Vector((0.0, 0.0, rise * 0.42)),
            p0 + dxy * (reach * 0.85) + Vector((0.0, 0.0, rise * 0.82)),
            p0 + dxy * reach + Vector((0.0, 0.0, rise)),
        ]
        add_branch_tube(bm, uv_layer, col_layer, pts, [r0, r0 * 0.65, r0 * 0.38, 0.015], 5, 0)
        branch_tips.append((pts[-1], 0.96))
        for s_side in (-0.48, 0.48):
            sa = a + s_side
            sd = Vector((math.cos(sa), math.sin(sa), 0.0))
            sp0 = pts[1]
            sp1 = sp0 + sd * (reach * 0.55) + Vector((0.0, 0.0, rise * 0.40))
            add_branch_tube(bm, uv_layer, col_layer, [sp0, sp1], [0.04, 0.012], 4, 0)
            branch_tips.append((sp1, 0.92))
    for tip, ao in branch_tips:
        add_foliage_cluster_3d(bm, uv_layer, col_layer, tip, crown_center, 1.04, 1.48, rng, 1, droop=0.56, count=4, sky_ao=ao)
    golden = 2.39996323
    for k in range(175):
        t = (k + 0.5) / 175.0
        ang = k * golden + rng.uniform(-0.18, 0.18)
        z = 2.6 + t * 7.2
        prof = math.sin(math.pow(t, 0.72) * math.pi)
        r = (0.45 + 2.25 * prof) * rng.uniform(0.50, 1.05)
        px = math.cos(ang) * r
        py = math.sin(ang) * r
        out = Vector((math.cos(ang), math.sin(ang), 0.0))
        fwd = (out * 0.25 + Vector((0.0, 0.0, -1.0))).normalized()
        br = rng.uniform(0.84, 1.06)
        add_curved_foliage_shell(bm, uv_layer, col_layer, Vector((px, py, z)), fwd, out, rng.uniform(0.92, 1.32), rng.uniform(1.45, 2.35), -0.18, 0.14, 1, vcol=(br * 0.94, br, br * 0.90, 0.62 + 0.36 * t))
    finalize_and_export(bm, name, [mat_bark, mat_leaf], target_height=10.0, ground_z_offset=-0.36)


def build_weeping_tree(name, tex_triplet, seed, bark_triplet=None):
    clear_scene()
    rng = np.random.default_rng(seed)
    mat_bark = make_bark_material("bark", tint=(0.92, 0.88, 0.78), tex_triplet=bark_triplet)
    mat_leaf = make_foliage_material(tex_triplet, "foliage")
    bm = bmesh.new()
    uv_layer = bm.loops.layers.uv.verify()
    col_layer = bm.loops.layers.color.verify()
    trunk_pts = [
        Vector((0.0, 0.0, 0.0)),
        Vector((0.12, -0.06, 1.0)),
        Vector((0.22, 0.08, 2.2)),
        Vector((0.14, 0.16, 3.4)),
        Vector((0.05, 0.08, 4.4)),
    ]
    trunk_rads = [0.46, 0.34, 0.29, 0.24, 0.18]
    add_branch_tube(bm, uv_layer, col_layer, trunk_pts, trunk_rads, 10, 0)
    crown_center = Vector((0.0, 0.0, 5.8))
    n_limbs = 6
    for i in range(n_limbs):
        a = (2.0 * math.pi * i) / n_limbs + rng.uniform(-0.2, 0.2)
        dxy = Vector((math.cos(a), math.sin(a), 0.0))
        p0 = trunk_pts[-1]
        pts = [
            p0,
            p0 + dxy * 1.1 + Vector((0.0, 0.0, 1.6)),
            p0 + dxy * 2.4 + Vector((0.0, 0.0, 2.8)),
            p0 + dxy * 3.5 + Vector((0.0, 0.0, 2.3)),
            p0 + dxy * 4.2 + Vector((0.0, 0.0, 1.2)),
        ]
        add_branch_tube(bm, uv_layer, col_layer, pts, [0.15, 0.12, 0.085, 0.055, 0.03], 6, 0)
        for s_side in (-0.55, 0.55):
            sa = a + s_side
            sd = Vector((math.cos(sa), math.sin(sa), 0.0))
            sp0 = pts[2]
            add_branch_tube(bm, uv_layer, col_layer, [sp0, sp0 + sd * 1.1 + Vector((0.0, 0.0, 0.3)), sp0 + sd * 1.8 - Vector((0.0, 0.0, 0.6))], [0.055, 0.032, 0.014], 4, 0)
        tip = pts[-1]
        for wb in range(3):
            wa = a + (wb - 1) * 0.48 + rng.uniform(-0.12, 0.12)
            wd = Vector((math.cos(wa), math.sin(wa), 0.0))
            wp0 = pts[3].lerp(tip, 0.5 + 0.25 * wb)
            w_pts = [wp0, wp0 + wd * 0.45 - Vector((0.0, 0.0, 0.45)), wp0 + wd * 0.62 - Vector((0.0, 0.0, 1.35)), wp0 + wd * 0.56 - Vector((0.0, 0.0, 2.25))]
            add_branch_tube(bm, uv_layer, col_layer, w_pts, [0.028, 0.018, 0.011, 0.005], 4, 0)

    def add_weeping_spray(origin, out_dir, spray_w, spray_l, sway_side, vcol):
        n_seg = 3
        lat = Vector((-out_dir.y, out_dir.x, 0.0)).normalized()
        for cross_ang in (-0.65, 0.65):
            c_dir = (lat * math.cos(cross_ang) + out_dir * math.sin(cross_ang)).normalized()
            rows = []
            for si in range(n_seg + 1):
                s = si / float(n_seg)
                reach = spray_l * (0.28 * s - 0.12 * s * s)
                drop = spray_l * (s ** 1.18)
                sway = sway_side * (s * s) * 0.28
                ctr = origin + out_dir * reach + lat * sway - Vector((0.0, 0.0, drop))
                w_s = spray_w * (0.90 - 0.56 * s)
                p_l = ctr - c_dir * (0.5 * w_s) - out_dir * (0.06 * w_s)
                p_m = ctr + out_dir * (0.08 * w_s)
                p_r = ctr + c_dir * (0.5 * w_s) - out_dir * (0.06 * w_s)
                rows.append((bm.verts.new(p_l), bm.verts.new(p_m), bm.verts.new(p_r)))
            for si in range(n_seg):
                v0 = si / float(n_seg)
                v1 = (si + 1) / float(n_seg)
                ra, rb = rows[si], rows[si + 1]
                for ui, u0, u1 in ((0, 0.0, 0.5), (1, 0.5, 1.0)):
                    f = bm.faces.new((ra[ui], ra[ui + 1], rb[ui + 1], rb[ui]))
                    f.material_index = 1
                    for lp, uv in zip(f.loops, ((u0, v0), (u1, v0), (u1, v1), (u0, v1))):
                        lp[uv_layer].uv = (uv[0], 1.0-uv[1])
                        lp[col_layer] = vcol

    up = Vector((0,0,1))
    for k in range(12):
        a = k*math.pi/6
        out = Vector((math.cos(a),math.sin(a),0))
        lat = Vector((-out.y,out.x,0))
        root = trunk_pts[-1]
        elbow = root + out*rng.uniform(1.0,1.5) + up*rng.uniform(2.4,3.55)
        top = elbow + out*rng.uniform(.6,1.23) + up*rng.uniform(.7,1.7)
        add_branch_tube(bm, uv_layer, col_layer, [root,elbow,top], [.095,.052,.019],5,0)
        for j in range(9):
            t = j/8
            start = top if j%2 else elbow
            tip = start + out*(3.18*t-1.0)+lat*rng.uniform(-1.02,1.02)
            tip.z = 9.25-2.20*(tip.xy.length/4.6)**1.45+rng.uniform(-.6,.6)
            mid = start.lerp(tip,.65)+up*.37
            add_branch_tube(bm, uv_layer, col_layer,[start,mid,tip],[.038,.022,.007],3,0)
            for origin in [mid,tip]:
                r = origin.xy.length
                density = min(1.0,.68+r*.07)
                tone = rng.uniform(.75,1.07)
                length = min(origin.z-1.22, rng.uniform(2.15,4.1)+r*.43)
                add_weeping_spray(origin, out, rng.uniform(.78,1.26), length, rng.uniform(-.78,.78),
                                  (tone,tone*.99,tone*.87,density))
    finalize_and_export(bm, name, [mat_bark, mat_leaf], target_height=10.0, ground_z_offset=-0.36)


def build_columnar_tree(name, tex_triplet, seed, bark_triplet=None):
    clear_scene()
    rng = np.random.default_rng(seed)
    mat_bark = make_bark_material("bark", tex_triplet=bark_triplet)
    mat_leaf = make_foliage_material(tex_triplet, "foliage")
    bm = bmesh.new()
    uv_layer = bm.loops.layers.uv.verify()
    col_layer = bm.loops.layers.color.verify()
    trunk_pts = [Vector((math.sin(k * 0.7) * 0.04, math.cos(k * 0.6) * 0.04, k * 1.45)) for k in range(7)]
    trunk_rads = [0.24, 0.18, 0.15, 0.12, 0.09, 0.06, 0.03]
    add_branch_tube(bm, uv_layer, col_layer, trunk_pts, trunk_rads, 8, 0)
    center = Vector((0.0, 0.0, 5.2))
    golden = 2.39996323
    for k in range(18):
        t = k / 17.0
        z = 1.6 + t * 6.8
        ang = k * golden
        dxy = Vector((math.cos(ang), math.sin(ang), 0.0))
        reach = 0.42 + 0.72 * math.sin(math.pow(t, 0.72) * math.pi)
        p0 = Vector((0.0, 0.0, z))
        p1 = p0 + dxy * (reach * 0.52) + Vector((0.0, 0.0, 0.52))
        p2 = p0 + dxy * reach + Vector((0.0, 0.0, 1.15))
        add_branch_tube(bm, uv_layer, col_layer, [p0, p1, p2], [0.055 * (1.0 - 0.5 * t), 0.032, 0.012], 5, 0)
    for k in range(280):
        t = (k + 0.5) / 280.0
        z = 1.2 + t * 8.4
        prof = math.sin(math.pow(t, 0.72) * math.pi)
        r = (0.30 + 1.00 * prof) * rng.uniform(0.55, 1.05)
        ang = k * golden + rng.uniform(-0.18, 0.18)
        p = Vector((math.cos(ang) * r, math.sin(ang) * r, z))
        add_foliage_cluster_3d(bm, uv_layer, col_layer, p, center, rng.uniform(0.46, 0.68), rng.uniform(0.54, 0.78), rng, 1, droop=0.14, count=1, sky_ao=0.62 + 0.36 * t)
    finalize_and_export(bm, name, [mat_bark, mat_leaf], target_height=10.0, ground_z_offset=-0.36)


def build_conical_tree(name, tex_triplet, seed, base_radius=2.95, skirt_z=1.35, droop=0.28, bark_triplet=None):
    clear_scene()
    rng = np.random.default_rng(seed)
    mat_bark = make_bark_material("bark", tint=(0.95, 0.78, 0.68), tex_triplet=bark_triplet)
    mat_leaf = make_foliage_material(tex_triplet, "foliage", roughness=0.72)
    bm = bmesh.new()
    uv_layer = bm.loops.layers.uv.verify()
    col_layer = bm.loops.layers.color.verify()
    trunk_pts = [Vector((math.sin(seed) * 0.04, math.cos(seed) * 0.04, -0.36))] + [Vector((math.sin(k * 0.5 + seed) * 0.04, math.cos(k * 0.4 + seed) * 0.04, k * 1.32)) for k in range(8)]
    trunk_rads = [0.34, 0.28, 0.21, 0.18, 0.15, 0.12, 0.09, 0.055, 0.02]
    add_branch_tube(bm, uv_layer, col_layer, trunk_pts, trunk_rads, 8, 0)
    tiers = 15
    for tier in range(tiers):
        t = tier / (tiers - 1)
        z = skirt_z + t * (9.35 - skirt_z)
        tier_r = base_radius * math.pow(1.0 - t * 0.88, 0.88)
        n_boughs = max(5, int(round(8 - t * 3)))
        rot_off = tier * 0.87 + rng.uniform(-0.2, 0.2)
        for b in range(n_boughs):
            ang = rot_off + (2.0 * math.pi * b) / n_boughs + rng.uniform(-0.16, 0.16)
            blen = tier_r * rng.uniform(0.86, 1.12)
            dxy = Vector((math.cos(ang), math.sin(ang), 0.0))
            side_v = Vector((-dxy.y, dxy.x, 0.0))
            p0 = Vector((0.0, 0.0, z))
            p1 = p0 + dxy * (blen * 0.42) + Vector((0.0, 0.0, -blen * droop * 0.30))
            p2 = p0 + dxy * (blen * 0.72) + Vector((0.0, 0.0, -blen * droop * 0.48))
            if tier < 9:
                add_branch_tube(bm, uv_layer, col_layer, [p0, p1, p2], [0.050 * (1.0 - t * 0.6), 0.028, 0.012], 5, 0)
            fwd = (dxy + Vector((0.0, 0.0, -droop * 0.85 - 0.12))).normalized()
            sw = max(0.68, blen * 0.78)
            sl = max(0.88, blen * 1.05)
            up_a = (Vector((0.0, 0.0, 1.0)) + side_v * 0.48 + dxy * 0.35).normalized()
            up_b = (Vector((0.0, 0.0, 1.0)) - side_v * 0.48 + dxy * 0.35).normalized()
            br = rng.uniform(0.86, 1.08)
            vc = (br * 0.96, br, br * 0.95, 0.58 + 0.40 * t)
            add_curved_foliage_shell(bm, uv_layer, col_layer, p0 + dxy * (blen * 0.12), fwd, up_a, sw, sl, sl * 0.24, sw * 0.14, 1, vcol=vc)
            if tier < 11:
                add_curved_foliage_shell(bm, uv_layer, col_layer, p0 + dxy * (blen * 0.18) + Vector((0.0, 0.0, 0.08)), fwd, up_b, sw * 0.92, sl * 0.92, sl * 0.22, sw * 0.14, 1, vcol=vc)
    for k in range(6):
        ang = (2.0 * math.pi * k) / 6.0
        dxy = Vector((math.cos(ang), math.sin(ang), 0.0))
        fwd = (dxy * 0.42 + Vector((0.0, 0.0, 0.90))).normalized()
        add_curved_foliage_shell(bm, uv_layer, col_layer, Vector((0.0, 0.0, 9.05)), fwd, dxy, 0.72, 1.05, 0.16, 0.10, 1, vcol=(1.0, 1.02, 0.96, 1.0))
    for vert in bm.verts:
        if vert.co.z < skirt_z and any(face.material_index == 1 for face in vert.link_faces):
            vert.co.z = skirt_z + (vert.co.z - skirt_z) * 0.51
    finalize_and_export(bm, name, [mat_bark, mat_leaf], target_height=10.0, ground_z_offset=-0.36)


def build_palm_tree(name, tex_triplet, is_fan, seed, bark_triplet=None):
    clear_scene()
    rng = np.random.default_rng(seed)
    mat_bark = make_bark_material("bark", tint=(0.95, 0.86, 0.72), tex_triplet=bark_triplet)
    mat_leaf = make_foliage_material(tex_triplet, "foliage", roughness=0.66)
    bm = bmesh.new()
    uv_layer = bm.loops.layers.uv.verify()
    col_layer = bm.loops.layers.color.verify()
    trunk_h = 8.4 if not is_fan else 8.8
    lean_x = rng.uniform(0.35, 0.65)
    lean_y = rng.uniform(-0.25, 0.25)
    pts = []
    rads = []
    segs = 11
    for k in range(segs):
        t = k / (segs - 1)
        curve = math.sin(t * math.pi * 0.78)
        px = lean_x * curve
        py = lean_y * curve
        pz = t * trunk_h
        ring_bump = 1.0 + 0.06 * math.sin(k * math.pi)
        r = (0.30 * (1.0 - 0.36 * t) + (0.12 * math.exp(-t * 8.0))) * ring_bump
        pts.append(Vector((px, py, pz)))
        rads.append(r)
    add_branch_tube(bm, uv_layer, col_layer, pts, rads, 8, 0, u_scale=1.2, v_scale=0.9)
    crown_p = pts[-1]
    if is_fan:
        skirt_pts = [pts[-4], pts[-3], pts[-2], pts[-1]]
        add_branch_tube(bm, uv_layer, col_layer, skirt_pts, [0.22, 0.34, 0.38, 0.26], 8, 0, u_scale=2.0, v_scale=0.8)
    n_fronds = 24
    golden = 2.39996323
    for k in range(n_fronds):
        ring_t = k / (n_fronds - 1)
        ang = k * golden
        elev = -0.22 + ring_t * 1.25
        dxy = Vector((math.cos(ang), math.sin(ang), 0.0))
        br = rng.uniform(0.90, 1.06)
        vc = (br, br * 1.02, br * 0.94, 0.76 + 0.24 * ring_t)
        if not is_fan:
            flen = rng.uniform(2.9, 3.6) * (1.0 - 0.16 * ring_t)
            fw = flen * 0.46
            base = crown_p + Vector((0.0, 0.0, ring_t * 0.24))
            side = Vector((-dxy.y, dxy.x, 0.0))
            n_fseg = 8
            arch_drop = flen * (0.48 - 0.16 * ring_t)
            twist = rng.uniform(-0.18, 0.18)
            rib_pts = []
            rib_rads = []
            f_rows = []
            for si in range(n_fseg + 1):
                s = si / float(n_fseg)
                r_dist = flen * (s * math.cos(elev) + 0.10 * s * (1.0 - s))
                z_off = flen * s * math.sin(elev) - arch_drop * (s ** 1.95)
                c_pt = base + dxy * r_dist + Vector((0.0, 0.0, z_off))
                rib_pts.append(c_pt)
                rib_rads.append(0.026 * (1.0 - 0.80 * s))
                w_env = math.sin(math.pow(s, 0.65) * math.pi * 0.94) * (1.0 - 0.15 * s)
                hw = max(0.02, 0.5 * fw * w_env)
                droop_lat = 0.22 * hw * (0.4 + 0.6 * s)
                lat_dir = (side + Vector((0.0, 0.0, twist * (0.5 + s)))).normalized()
                p_l = c_pt - lat_dir * hw - Vector((0.0, 0.0, droop_lat))
                p_c = c_pt + Vector((0.0, 0.0, 0.03 * hw))
                p_r = c_pt + lat_dir * hw - Vector((0.0, 0.0, droop_lat))
                f_rows.append((bm.verts.new(p_l), bm.verts.new(p_c), bm.verts.new(p_r)))
            add_branch_tube(bm, uv_layer, col_layer, rib_pts, rib_rads, 4, 0, cap_end=False)
            for si in range(n_fseg):
                v0 = si / float(n_fseg)
                v1 = (si + 1) / float(n_fseg)
                ra, rb = f_rows[si], f_rows[si + 1]
                for ui, u0, u1 in ((0, 0.0, 0.5), (1, 0.5, 1.0)):
                    f = bm.faces.new((ra[ui], ra[ui + 1], rb[ui + 1], rb[ui]))
                    f.material_index = 1
                    for lp, uv in zip(f.loops, ((u0, v0), (u1, v0), (u1, v1), (u0, v1))):
                        lp[uv_layer].uv = (uv[0], 1.0-uv[1])
                        lp[col_layer] = vc
        else:
            pet_l = rng.uniform(1.05, 1.48)
            p_end = crown_p + dxy * (pet_l * math.cos(elev)) + Vector((0.0, 0.0, pet_l * math.sin(elev) + 0.14))
            add_branch_tube(bm, uv_layer, col_layer, [crown_p, p_end], [0.032, 0.020], 5, 0, cap_end=False)
            blade_elev = elev - 0.52
            fwd = (dxy * math.cos(blade_elev) + Vector((0.0, 0.0, math.sin(blade_elev)))).normalized()
            lat = Vector((-dxy.y, dxy.x, 0.0)).normalized()
            up_f = lat.cross(fwd).normalized()
            n_rays = 13
            n_rad = 4
            grid_vs = []
            for ri in range(n_rad + 1):
                s = ri / float(n_rad)
                row = []
                for ai in range(n_rays):
                    af = (ai / float(n_rays - 1)) * 2.0 - 1.0
                    ray_ang = af * 1.18
                    r_len = (1.10 + 0.62 * (1.0 - 0.45 * af * af)) * (0.12 + 0.88 * s)
                    pleat = (0.045 if ai % 2 == 0 else -0.045) * (s * (1.0 - 0.25 * s))
                    droop_f = 0.44 * (s * s)
                    d_r = (fwd * math.cos(ray_ang) + lat * math.sin(ray_ang)).normalized()
                    pt = p_end + d_r * r_len + up_f * (pleat - droop_f)
                    row.append(bm.verts.new(pt))
                grid_vs.append(row)
            for ri in range(n_rad):
                v0 = ri / float(n_rad)
                v1 = (ri + 1) / float(n_rad)
                for ai in range(n_rays - 1):
                    u0 = ai / float(n_rays - 1)
                    u1 = (ai + 1) / float(n_rays - 1)
                    f = bm.faces.new((grid_vs[ri][ai], grid_vs[ri][ai + 1], grid_vs[ri + 1][ai + 1], grid_vs[ri + 1][ai]))
                    f.material_index = 1
                    f.smooth = True
                    for lp, uv_p in zip(f.loops, ((u0, v0), (u1, v0), (u1, v1), (u0, v1))):
                        lp[uv_layer].uv = (0.05 + 0.90 * uv_p[0], 0.05 + 0.90 * uv_p[1])
                        lp[col_layer] = vc
    finalize_and_export(bm, name, [mat_bark, mat_leaf], target_height=10.0, ground_z_offset=-0.36)


def build_agave_tree(name, tex_triplet, seed):
    clear_scene()
    mat_leaf = make_solid_material("foliage", (0.34, 0.50, 0.38, 1.0), roughness=0.58, tex_triplet=tex_triplet)
    bm = bmesh.new()
    uv_layer = bm.loops.layers.uv.verify()
    col_layer = bm.loops.layers.color.verify()
    n_blades = 28
    golden = 2.39996323
    for k in range(n_blades):
        t = k / (n_blades - 1)
        ang = k * golden
        elev = 0.34 + t * 1.04
        blen = (0.48 + 0.56 * t) * 10.5
        bw = 0.92 * (1.0 - 0.24 * t)
        dxy = Vector((math.cos(ang), math.sin(ang), 0.0))
        side = Vector((-dxy.y, dxy.x, 0.0))
        up_b = Vector((0.0, 0.0, 1.0))
        segs = 10
        rows = []
        for s in range(segs + 1):
            st = s / segs
            r_reach = blen * st * math.cos(elev) + (st * st) * blen * 0.08 * (1.0 - t)
            z_h = blen * st * math.sin(elev) - (st * st) * blen * 0.16 * (1.0 - 0.65 * t)
            tooth = 1.18 if (s % 2 == 1 and 0.12 < st < 0.90) else 1.0
            w_s = bw * tooth * math.sin(math.pow(max(0.015, 1.0 - st * 0.97), 0.62) * math.pi * 0.5) * (0.68 + 0.52 * math.sin(st * math.pi))
            thick = 0.34 * (1.0 - 0.88 * st)
            center = dxy * r_reach + up_b * max(0.05, z_h)
            p_l = center - side * (w_s * 0.5) + up_b * (thick * 0.52)
            p_c = center - up_b * (thick * 0.42)
            p_r = center + side * (w_s * 0.5) + up_b * (thick * 0.52)
            p_b = center - up_b * thick
            rows.append([bm.verts.new(p_l), bm.verts.new(p_c), bm.verts.new(p_r), bm.verts.new(p_b)])
        for s in range(segs):
            ra = rows[s]
            rb = rows[s + 1]
            tip_tint = (0.52, 0.28, 0.22, 1.0) if s == segs - 1 else (1.0, 1.0, 1.0, 0.62 + 0.38 * (s / segs))
            for j in range(4):
                nj = (j + 1) % 4
                f = bm.faces.new((ra[j], ra[nj], rb[nj], rb[j]))
                f.material_index = 0
                f.smooth = True
                for loop in f.loops:
                    loop[uv_layer].uv = (j * 0.25, s / segs)
                    loop[col_layer] = tip_tint
    finalize_and_export(bm, name, [mat_leaf], target_height=10.0)


def build_saguaro_tree(name, tex_triplet, seed):
    clear_scene()
    mat_cactus = make_solid_material("foliage", (0.28, 0.46, 0.24, 1.0), roughness=0.72, tex_triplet=tex_triplet)
    bm = bmesh.new()
    uv_layer = bm.loops.layers.uv.verify()
    col_layer = bm.loops.layers.color.verify()

    def add_fluted_column(pts, rads, ribs=12):
        rings = []
        sides = ribs * 2
        prev_x = None
        for idx, (pt, rad) in enumerate(zip(pts, rads)):
            if idx == 0:
                tang = (pts[1] - pts[0]).normalized()
            elif idx == len(pts) - 1:
                tang = (pts[-1] - pts[-2]).normalized()
            else:
                tang = (pts[idx + 1] - pts[idx - 1]).normalized()
            if prev_x is None:
                ref = Vector((1.0, 0.0, 0.0)) if abs(tang.x) < 0.85 else Vector((0.0, 1.0, 0.0))
                x_ax = ref.cross(tang).normalized()
            else:
                x_ax = (prev_x - tang * prev_x.dot(tang)).normalized()
            y_ax = tang.cross(x_ax).normalized()
            prev_x = x_ax
            ring = []
            for s in range(sides):
                a = (2.0 * math.pi * s) / sides
                fl = 1.055 if (s % 2 == 0) else 0.945
                p = pt + (x_ax * math.cos(a) + y_ax * math.sin(a)) * (rad * fl)
                ring.append(bm.verts.new(p))
            rings.append(ring)
        for k in range(len(rings) - 1):
            ra = rings[k]
            rb = rings[k + 1]
            for s in range(sides):
                ns = (s + 1) % sides
                f = bm.faces.new((ra[s], ra[ns], rb[ns], rb[s]))
                f.material_index = 0
                f.smooth = True
                for loop in f.loops:
                    loop[uv_layer].uv = (s / sides, k / len(rings))
                    loop[col_layer] = (1.0, 1.0, 1.0, 0.35)
        f_top = bm.faces.new(rings[-1])
        f_top.material_index = 0
        f_top.smooth = True
        for loop in f_top.loops:
            loop[uv_layer].uv = (0.5, 1.0)
            loop[col_layer] = (1.0, 1.0, 1.0, 0.35)

    main_pts = [Vector((0.0, 0.0, z)) for z in (0.0, 1.5, 3.5, 5.5, 7.5, 9.1, 9.65, 9.95)]
    main_rads = [0.42, 0.48, 0.50, 0.49, 0.47, 0.42, 0.28, 0.06]
    add_fluted_column(main_pts, main_rads, ribs=12)
    arms = [
        (3.8, 0.4, 1.65, 3.8),
        (4.9, 2.55, 1.50, 3.2),
        (5.8, 4.70, 1.30, 2.4),
    ]
    for az, ang, reach, rise in arms:
        dxy = Vector((math.cos(ang), math.sin(ang), 0.0))
        p0 = Vector((0.0, 0.0, az))
        arm_pts = [
            p0,
            p0 + dxy * (reach * 0.35) + Vector((0.0, 0.0, -0.06)),
            p0 + dxy * (reach * 0.72) + Vector((0.0, 0.0, 0.02)),
            p0 + dxy * (reach * 0.94) + Vector((0.0, 0.0, 0.30)),
            p0 + dxy * (reach * 1.05) + Vector((0.0, 0.0, 0.78)),
            p0 + dxy * (reach * 1.06) + Vector((0.0, 0.0, 1.35)),
            p0 + dxy * (reach * 1.05) + Vector((0.0, 0.0, rise - 0.65)),
            p0 + dxy * (reach * 1.05) + Vector((0.0, 0.0, rise - 0.22)),
            p0 + dxy * (reach * 1.05) + Vector((0.0, 0.0, rise)),
        ]
        arm_rads = [0.22, 0.29, 0.35, 0.38, 0.39, 0.39, 0.36, 0.24, 0.06]
        add_fluted_column(arm_pts, arm_rads, ribs=10)
    finalize_and_export(bm, name, [mat_cactus], target_height=10.0)


def build_shrub(name, tex_triplet, seed, rx, ry, height, tufts_n, bark_triplet=None):
    clear_scene()
    rng = np.random.default_rng(seed)
    mat_bark = make_bark_material("bark", tex_triplet=bark_triplet)
    mat_leaf = make_foliage_material(tex_triplet, "foliage")
    bm = bmesh.new()
    uv_layer = bm.loops.layers.uv.verify()
    col_layer = bm.loops.layers.color.verify()
    n_stems = 8
    for i in range(n_stems):
        a = (2.0 * math.pi * i) / n_stems + rng.uniform(-0.28, 0.28)
        dxy = Vector((math.cos(a), math.sin(a), 0.0))
        p1 = dxy * (rx * 0.38) + Vector((0.0, 0.0, height * 0.34))
        p2 = dxy * (rx * 0.72) + Vector((0.0, 0.0, height * 0.68))
        add_branch_tube(bm, uv_layer, col_layer, [Vector((0.0, 0.0, 0.0)), p1, p2], [0.032, 0.022, 0.010], 5, 0)
        for s_side in (-0.55, 0.55):
            sa = a + s_side
            sd = Vector((math.cos(sa), math.sin(sa), 0.0))
            add_branch_tube(bm, uv_layer, col_layer, [p1, p1 + sd * (rx * 0.36) + Vector((0.0, 0.0, height * 0.26))], [0.016, 0.008], 4, 0)
    for i in range(6):
        a = i * 2.39996
        foot = Vector((rx*.14*math.cos(a),ry*.14*math.sin(a),-.32*height))
        root = Vector((0,0,.015*height))
        tip = Vector((rx*.34*math.cos(a),ry*.34*math.sin(a),.53*height))
        add_branch_tube(bm, uv_layer, col_layer,[foot,root,tip],[.033,.036,.012],5,0)
    center = Vector((0.0, 0.0, height * 0.42))
    golden = 2.39996323
    for k in range(tufts_n + 16):
        t = (k + 0.5) / (tufts_n + 16)
        z_f = 0.21 + 0.75 * t
        prof = math.sin(math.pow(z_f, 0.62) * math.pi)
        ang = k * golden + rng.uniform(-0.2, 0.2)
        is_inner = (k % 3 == 0)
        rad_f = rng.uniform(0.28, 0.62) if is_inner else rng.uniform(0.68, 1.04)
        p = Vector((math.cos(ang) * rx * prof * rad_f, math.sin(ang) * ry * prof * rad_f, z_f * height))
        ao = (0.54 if is_inner else 0.78) + 0.20 * z_f
        add_foliage_cluster_3d(bm, uv_layer, col_layer, p, center, rx * 0.76, height * 0.53, rng, 1, droop=0.22, count=1, sky_ao=ao)
    finalize_and_export(bm, name, [mat_bark, mat_leaf], target_height=height, ground_z_offset=-.32*height)


def build_hedge_segment(name, tex_triplet, bark_triplet=None):
    clear_scene()
    rng = np.random.default_rng(707)
    mat_core = make_solid_material("hedge_core", (0.075, 0.145, 0.045, 1.0), roughness=0.94)
    mat_leaf = make_foliage_material(tex_triplet, "foliage")
    bm = bmesh.new()
    uv_layer = bm.loops.layers.uv.verify()
    col_layer = bm.loops.layers.color.verify()
    core_bm = bmesh.new()
    bmesh.ops.create_cube(core_bm, size=1.0)
    for v in core_bm.verts:
        v.co = Vector((v.co.x * 0.72, v.co.y * 0.88, (v.co.z + 0.5) * 0.80 + 0.05))
    bmesh.ops.subdivide_edges(core_bm, edges=core_bm.edges[:], cuts=4, use_grid_fill=True)
    for v in core_bm.verts:
        nrm_p = v.co - Vector((0.0, 0.0, 0.45))
        lobe = 0.035 * math.sin(v.co.x * 11.0 + 1.2) * math.cos(v.co.y * 11.0) + 0.025 * math.sin(v.co.z * 13.0)
        if v.co.z > 0.72:
            taper = smoothstep(0.72, 0.85, v.co.z)
            v.co.x *= (1.0 - 0.14 * taper)
        v.co += nrm_p.normalized() * lobe
    for f in core_bm.faces:
        f.material_index = 0
        f.smooth = True
    me_core = bpy.data.meshes.new("_hcore")
    core_bm.to_mesh(me_core); core_bm.free()
    bm.from_mesh(me_core)
    bpy.data.meshes.remove(me_core)
    uv_layer = bm.loops.layers.uv.verify()
    col_layer = bm.loops.layers.color.verify()
    for f in bm.faces:
        if f.material_index == 0:
            for lp in f.loops:
                lp[uv_layer].uv = (lp.vert.co.x * 2.0 + lp.vert.co.y, lp.vert.co.z * 2.0)
                lp[col_layer] = (0.76, 0.88, 0.68, 0.58 + 0.36 * lp.vert.co.z)

    ctr = Vector((0.0, 0.0, 0.44))
    pts = []
    for side in range(4):
        for iu in range(7):
            for iz in range(5):
                u = -0.46 + (0.92 * iu) / 6.0 + rng.uniform(-0.04, 0.04)
                z = 0.08 + (0.76 * iz) / 4.0 + rng.uniform(-0.04, 0.04)
                if side == 0:
                    pts.append(Vector((0.39 + rng.uniform(-0.03, 0.03), u, z)))
                elif side == 1:
                    pts.append(Vector((-0.39 + rng.uniform(-0.03, 0.03), u, z)))
                elif side == 2:
                    pts.append(Vector((u * 0.82, 0.47 + rng.uniform(-0.02, 0.02), z)))
                else:
                    pts.append(Vector((u * 0.82, -0.47 + rng.uniform(-0.02, 0.02), z)))
    for ix in range(5):
        for iy in range(6):
            pts.append(Vector((-0.34 + (0.68 * ix) / 4.0 + rng.uniform(-0.04, 0.04), -0.45 + (0.90 * iy) / 5.0 + rng.uniform(-0.04, 0.04), 0.84 + rng.uniform(-0.04, 0.04))))
    for pos in pts:
        sky_ao = min(1.0, 0.60 + 0.40 * pos.z)
        add_foliage_cluster_3d(bm, uv_layer, col_layer, pos, ctr, rng.uniform(0.30, 0.40), rng.uniform(0.32, 0.44), rng, 1, droop=0.14, count=3, sky_ao=sky_ao)
    finalize_and_export(bm, name, [mat_core, mat_leaf], target_height=1.0)


def build_flower_clump(name, leaf_triplet, petal_triplet):
    clear_scene()
    rng = np.random.default_rng(808)
    mat_leaf = make_foliage_material(leaf_triplet, "foliage")
    mat_stem = make_solid_material("stem", (0.20, 0.42, 0.14, 1.0), roughness=0.75)
    mat_bloom = make_solid_material("blossom", (0.88, 0.30, 0.54, 1.0), roughness=0.52, tex_triplet=petal_triplet, normal_str=0.55)
    mat_center = make_solid_material("pollen", (0.95, 0.78, 0.18, 1.0), roughness=0.58)
    bm = bmesh.new()
    uv_layer = bm.loops.layers.uv.verify()
    col_layer = bm.loops.layers.color.verify()
    for k in range(14):
        a = (2.0 * math.pi * k) / 14.0 + rng.uniform(-0.2, 0.2)
        dxy = Vector((math.cos(a), math.sin(a), 0.0))
        elev = 0.32 + (k % 3) * 0.22
        fwd = (dxy * math.cos(elev) + Vector((0.0, 0.0, math.sin(elev)))).normalized()
        br = rng.uniform(0.86, 1.06)
        add_curved_foliage_shell(bm, uv_layer, col_layer, dxy * 0.02 + Vector((0.0, 0.0, 0.03)), fwd, Vector((0.0, 0.0, 1.0)), 0.16, 0.24, 0.07, 0.035, 0, vcol=(br, br * 1.02, br * 0.94, 0.65 + 0.25 * (k % 2)))
    for k in range(9):
        a = (2.0 * math.pi * k) / 9.0 + rng.uniform(-0.22, 0.22)
        rad = rng.uniform(0.03, 0.16)
        h = rng.uniform(0.24, 0.40)
        dxy = Vector((math.cos(a), math.sin(a), 0.0))
        p0 = Vector((0.0, 0.0, 0.0))
        p1 = dxy * (rad * 0.55) + Vector((0.0, 0.0, h * 0.56))
        p2 = dxy * rad + Vector((0.0, 0.0, h))
        add_branch_tube(bm, uv_layer, col_layer, [p0, p1, p2], [0.008, 0.006, 0.005], 5, 1, cap_end=False)
        n_petals = 6 if k % 2 == 0 else 7
        hue_shift = (1.0, 0.96, 1.0) if k % 3 == 0 else ((1.0, 0.82, 0.92) if k % 3 == 1 else (0.94, 0.88, 1.0))
        for p_i in range(n_petals):
            pa = (2.0 * math.pi * p_i) / n_petals + k * 0.4
            pfwd = Vector((math.cos(pa), math.sin(pa), 0.30)).normalized()
            add_curved_foliage_shell(bm, uv_layer, col_layer, p2, pfwd, Vector((0.0, 0.0, 1.0)), 0.048, 0.064, 0.016, 0.012, 2, vcol=(hue_shift[0], hue_shift[1], hue_shift[2], 0.96))
        res = bmesh.ops.create_icosphere(bm, subdivisions=1, radius=0.020)
        for v in res["verts"]:
            v.co = Vector((v.co.x, v.co.y, v.co.z * 0.65)) + p2 + Vector((0.0, 0.0, 0.008))
        vset = set(res["verts"])
        for f in bm.faces:
            if all(v in vset for v in f.verts):
                f.material_index = 3
                for loop in f.loops:
                    loop[uv_layer].uv = (0.5, 0.5)
                    loop[col_layer] = (1.0, 1.0, 1.0, 0.96)
    finalize_and_export(bm, name, [mat_leaf, mat_stem, mat_bloom, mat_center], target_height=0.40)


def build_lawn_flower(name, kind, leaf_triplet, petal_triplet):
    clear_scene()
    rng = np.random.default_rng({"daisy": 811, "clover": 823, "buttercup": 839}[kind])
    petal = {"daisy": (0.93, 0.93, 0.90, 1.0), "clover": (0.80, 0.70, 0.74, 1.0), "buttercup": (0.96, 0.74, 0.06, 1.0)}[kind]
    mat_leaf = make_solid_material("leaf_low", (0.13, 0.27, 0.07, 1.0), roughness=0.78)
    mat_stem = make_solid_material("stem", (0.17, 0.30, 0.10, 1.0), roughness=0.78)
    mat_bloom = make_solid_material("petal", petal, roughness=0.60)
    mat_center = make_solid_material("pollen", (0.86, 0.62, 0.06, 1.0), roughness=0.70)
    bm = bmesh.new()
    uv_layer = bm.loops.layers.uv.verify()
    col_layer = bm.loops.layers.color.verify()
    up = Vector((0.0, 0.0, 1.0))
    heads = {"daisy": 7, "clover": 6, "buttercup": 5}[kind]
    for k in range(heads):
        a = 2.4 * k + rng.uniform(-0.4, 0.4)
        rad = 0.035 + 0.14 * math.sqrt((k + 0.5) / heads)
        foot = Vector((math.cos(a) * rad, math.sin(a) * rad, 0.0))
        h = {"daisy": rng.uniform(0.09, 0.15), "clover": rng.uniform(0.08, 0.14), "buttercup": rng.uniform(0.18, 0.30)}[kind]
        lean = Vector((rng.uniform(-0.03, 0.03), rng.uniform(-0.03, 0.03), 0.0))
        top = foot + lean + Vector((0.0, 0.0, h))
        add_branch_tube(bm, uv_layer, col_layer, [foot, foot + lean * 0.4 + Vector((0.0, 0.0, h * 0.55)), top], [0.0024, 0.0020, 0.0018], 5, 1, cap_end=False)
        face = (up + lean * 3.0).normalized()
        if kind == "clover":
            for ring in range(4):
                for j in range(9 - ring):
                    b = 6.283 * j / (9 - ring) + ring * 0.4
                    rise = -0.35 + ring * 0.52
                    out = Vector((math.cos(b) * math.cos(rise), math.sin(b) * math.cos(rise), math.sin(rise)))
                    shade = 0.80 + 0.07 * ring
                    add_curved_foliage_shell(bm, uv_layer, col_layer, top + out * 0.004, out, up, 0.0055, 0.014, 0.002, 0.001, 2, vcol=(shade, shade * 0.97, shade, 0.95))
        else:
            count = 17 if kind == "daisy" else 5
            size = (0.0050, 0.0155) if kind == "daisy" else (0.0170, 0.0150)
            for j in range(count):
                b = 6.283 * j / count + rng.uniform(-0.05, 0.05)
                tilt = rng.uniform(0.02, 0.16) if kind == "daisy" else 0.62
                out = Vector((math.cos(b), math.sin(b), tilt)).normalized()
                shade = rng.uniform(0.90, 1.0)
                add_curved_foliage_shell(bm, uv_layer, col_layer, top + out * 0.004, out, face, size[0], size[1], -0.002, 0.0015, 2, vcol=(shade, shade, shade, 0.96))
            res = bmesh.ops.create_icosphere(bm, subdivisions=1, radius=0.0062 if kind == "daisy" else 0.0050)
            mine = set(res["verts"])
            for v in mine:
                v.co = Vector((v.co.x, v.co.y, v.co.z * 0.62)) + top + Vector((0.0, 0.0, 0.002))
            for f in bm.faces:
                if all(v in mine for v in f.verts):
                    f.material_index = 3
                    for loop in f.loops:
                        loop[uv_layer].uv = (0.5, 0.5)
                        loop[col_layer] = (1.0, 1.0, 1.0, 0.96)
    if kind == "clover":
        for k in range(26):
            a = rng.uniform(0, 6.283)
            rad = 0.20 * math.sqrt(rng.uniform(0, 1))
            foot = Vector((math.cos(a) * rad, math.sin(a) * rad, 0.0))
            tip = foot + Vector((rng.uniform(-0.01, 0.01), rng.uniform(-0.01, 0.01), rng.uniform(0.03, 0.07)))
            add_branch_tube(bm, uv_layer, col_layer, [foot, (foot + tip) * 0.5, tip], [0.0012, 0.0011, 0.0010], 4, 1, cap_end=False)
            turn = rng.uniform(0, 6.283)
            for j in range(3):
                b = turn + 2.094 * j
                out = Vector((math.cos(b), math.sin(b), 0.18)).normalized()
                shade = rng.uniform(0.85, 1.12)
                add_curved_foliage_shell(bm, uv_layer, col_layer, tip, out, up, 0.0125, 0.0165, 0.001, 0.0018, 0, vcol=(shade, shade, shade, 0.85))
    else:
        for k in range(30 if kind == "daisy" else 18):
            a = 2.4 * k + rng.uniform(-0.3, 0.3)
            rad = 0.17 * math.sqrt(rng.uniform(0, 1))
            foot = Vector((math.cos(a) * rad, math.sin(a) * rad, 0.004))
            out = Vector((math.cos(a * 1.7), math.sin(a * 1.7), rng.uniform(0.15, 0.7))).normalized()
            shade = rng.uniform(0.80, 1.15)
            add_curved_foliage_shell(bm, uv_layer, col_layer, foot, out, up, 0.010, rng.uniform(0.030, 0.050), -0.004, 0.002, 0, vcol=(shade, shade, shade * 0.95, 0.80))
    finalize_and_export(bm, name, [mat_leaf, mat_stem, mat_bloom, mat_center], center_xy=False)


def build_fern(name, tex_triplet):
    clear_scene()
    rng = np.random.default_rng(909)
    mat_stem = make_solid_material("fern_stem", (0.14, 0.29, 0.09, 1.0), roughness=0.72)
    mat_leaf = make_foliage_material(tex_triplet, "foliage", roughness=0.66)
    bm = bmesh.new()
    uv_layer = bm.loops.layers.uv.verify()
    col_layer = bm.loops.layers.color.verify()
    for ci in range(6):
        ca = (2.0 * math.pi * ci) / 6.0
        add_branch_tube(bm, uv_layer, col_layer, [Vector((math.cos(ca) * 0.035, math.sin(ca) * 0.035, 0.0)), Vector((0.0, 0.0, 0.065))], [0.024, 0.012], 5, 0)
    tiers = [
        (12, 0.62, 0.88, 0.40, 0.175, 0.32, 0.74),
        (10, 0.86, 1.12, 0.34, 0.155, 0.28, 0.86),
        (6,  1.10, 1.32, 0.27, 0.120, 0.24, 0.96),
    ]
    golden = 2.39996323
    idx_f = 0
    for count, el_lo, el_hi, flen_b, hw_b, droop_k, ao_k in tiers:
        for k in range(count):
            ang = idx_f * golden + rng.uniform(-0.14, 0.14)
            idx_f += 1
            elev = rng.uniform(el_lo, el_hi)
            dxy = Vector((math.cos(ang), math.sin(ang), 0.0))
            side_v = Vector((-dxy.y, dxy.x, 0.0))
            flen = flen_b * rng.uniform(0.90, 1.10)
            br = rng.uniform(0.84, 1.06) * ao_k
            n_seg = 6
            pts = []
            for si in range(n_seg + 1):
                u = si / float(n_seg)
                r_xy = 0.02 + flen * (u * math.cos(elev) + 0.08 * u * u)
                z_p = 0.02 + flen * (math.sin(elev) * 1.12 * u - droop_k * 0.52 * u * u)
                pts.append(dxy * r_xy + Vector((0.0, 0.0, max(0.02, z_p))))
            add_branch_tube(bm, uv_layer, col_layer, pts, [0.0055 * (1.0 - 0.75 * (si / float(n_seg))) for si in range(n_seg + 1)], 4, 0)
            verts_l, verts_c, verts_r = [], [], []
            for si in range(n_seg + 1):
                u = si / float(n_seg)
                p = pts[si]
                t_dir = (pts[min(n_seg, si + 1)] - pts[max(0, si - 1)]).normalized()
                up_n = side_v.cross(t_dir).normalized()
                half_w = flen * hw_b * (0.30 + 0.70 * math.sin(math.pow(max(u, 0.02), 0.62) * math.pi))
                mid_dip = half_w * 0.22 + 0.008 * math.sin(u * math.pi * 8.0)
                twist = 0.18 * half_w * math.sin(ang * 2.0 + u * 3.0)
                verts_l.append(bm.verts.new(p - side_v * half_w + up_n * (mid_dip + twist)))
                verts_c.append(bm.verts.new(p + up_n * 0.003))
                verts_r.append(bm.verts.new(p + side_v * half_w + up_n * (mid_dip - twist)))
            for si in range(n_seg):
                u0, u1 = si / float(n_seg), (si + 1) / float(n_seg)
                u_mid = 0.5 * (u0 + u1)
                vc = (br * 0.94, br * 1.03, br * 0.88, 0.56 + 0.42 * u_mid)
                for quad, uvs in (
                    ((verts_l[si], verts_l[si + 1], verts_c[si + 1], verts_c[si]), ((0.06, u0), (0.06, u1), (0.50, u1), (0.50, u0))),
                    ((verts_c[si], verts_c[si + 1], verts_r[si + 1], verts_r[si]), ((0.50, u0), (0.50, u1), (0.94, u1), (0.94, u0))),
                ):
                    f = bm.faces.new(quad)
                    f.material_index = 1
                    f.smooth = True
                    for lp, uvc in zip(f.loops, uvs):
                        lp[uv_layer].uv = uvc
                        lp[col_layer] = vc
    finalize_and_export(bm, name, [mat_stem, mat_leaf], target_height=0.55)


def build_bramble(name, tex_triplet, bark_triplet=None):
    clear_scene()
    rng = np.random.default_rng(1010)
    mat_bark = make_bark_material("bark", tint=(0.38, 0.28, 0.20), tex_triplet=bark_triplet)
    mat_leaf = make_foliage_material(tex_triplet, "foliage")
    mat_berry = make_solid_material("berry", (0.08, 0.05, 0.10, 1.0), roughness=0.28)
    mat_flower = make_solid_material("blossom_w", (0.94, 0.90, 0.92, 1.0), roughness=0.52)
    bm = bmesh.new()
    uv_layer = bm.loops.layers.uv.verify()
    col_layer = bm.loops.layers.color.verify()
    for i in range(14):
        a = (2.0 * math.pi * i) / 14.0 + rng.uniform(-0.20, 0.20)
        dxy = Vector((math.cos(a), math.sin(a), 0.0))
        perp = Vector((-dxy.y, dxy.x, 0.0))
        reach = rng.uniform(0.56, 0.94)
        peak = rng.uniform(0.46, 0.88)
        n_c = 7
        pts = []
        for ci in range(n_c):
            t = ci / float(n_c - 1)
            lat = math.sin(t * math.pi * 1.3) * rng.uniform(-0.07, 0.07)
            pts.append(dxy * (0.04 + reach * t) + perp * lat + Vector((0.0, 0.0, 0.02 + peak * math.sin(t * math.pi * 0.86) + 0.14 * t)))
        add_branch_tube(bm, uv_layer, col_layer, pts, [0.013 * (1.0 - 0.68 * (k / 6.0)) for k in range(n_c)], 5, 0)
        for ci in range(1, n_c):
            p = pts[ci]
            seg_d = (p - pts[ci - 1]).normalized()
            th_d = (perp * (1.0 if ci % 2 == 0 else -1.0) + Vector((0.0, 0.0, 0.8)) - seg_d * 0.3).normalized()
            add_branch_tube(bm, uv_layer, col_layer, [p, p + th_d * 0.022], [0.004, 0.0008], 4, 0)
            for si in range(4 if ci >= 2 else 2):
                ta = a + rng.uniform(-2.4, 2.4)
                sp_fwd = (Vector((math.cos(ta), math.sin(ta), rng.uniform(-0.30, 0.50))) + seg_d * 0.25).normalized()
                sp_up = (Vector((0.0, 0.0, 1.0)) + Vector((-sp_fwd.y, sp_fwd.x, 0.0)) * rng.uniform(-0.45, 0.45)).normalized()
                br = rng.uniform(0.76, 1.06) * (0.64 + 0.34 * min(1.0, p.z / 0.72))
                add_curved_foliage_shell(
                    bm, uv_layer, col_layer,
                    p + sp_fwd * 0.03, sp_fwd, sp_up,
                    rng.uniform(0.14, 0.21), rng.uniform(0.16, 0.24),
                    0.035, 0.016, 1,
                    vcol=(br * 0.90, br * 0.98, br * 0.84, 0.76 + 0.20 * (p.z / 0.8)),
                )
        if i % 2 == 0:
            bp = pts[3] + Vector((rng.uniform(-0.04, 0.04), rng.uniform(-0.04, 0.04), -0.02))
            res = bmesh.ops.create_icosphere(bm, subdivisions=1, radius=0.018)
            vset = set(res["verts"])
            for v in res["verts"]:
                v.co += bp
            m_i = 2 if i % 4 == 0 else 3
            for f in bm.faces:
                if all(v in vset for v in f.verts):
                    f.material_index = m_i
                    for loop in f.loops:
                        loop[uv_layer].uv = (0.5, 0.5)
                        loop[col_layer] = (1.0, 1.0, 1.0, 0.90)
        if i % 2 == 1:
            pf = pts[2]
            fa = a + rng.uniform(-0.75, 0.75)
            fd = Vector((math.cos(fa), math.sin(fa), 0.0))
            f_pts = [pf, pf + fd * 0.22 + Vector((0.0, 0.0, 0.10)), pf + fd * 0.42 + Vector((0.0, 0.0, -0.04))]
            add_branch_tube(bm, uv_layer, col_layer, f_pts, [0.008, 0.006, 0.004], 4, 0)
            for fp in f_pts[1:]:
                for _ in range(2):
                    ta = rng.uniform(0.0, 2.0 * math.pi)
                    sp_fwd = Vector((math.cos(ta), math.sin(ta), rng.uniform(-0.2, 0.4))).normalized()
                    add_curved_foliage_shell(bm, uv_layer, col_layer, fp, sp_fwd, Vector((0.0, 0.0, 1.0)), 0.12, 0.15, 0.026, 0.012, 1, vcol=(0.84, 0.90, 0.78, 0.84))
    finalize_and_export(bm, name, [mat_bark, mat_leaf, mat_berry, mat_flower], target_height=0.92)


def build_log(name, bark_triplet=None, cut_triplet=None):
    clear_scene()
    rng = np.random.default_rng(707)
    mat_bark = make_bark_material("bark", tex_triplet=bark_triplet)
    mat_cut = make_solid_material("wood_cut", (0.64, 0.48, 0.30, 1.0), roughness=0.78, tex_triplet=cut_triplet, normal_str=0.80)
    mat_moss = make_solid_material("moss", (0.20, 0.35, 0.12, 1.0), roughness=0.90)
    mat_fungus = make_solid_material("fungus", (0.74, 0.62, 0.46, 1.0), roughness=0.82)
    bm = bmesh.new()
    uv_layer = bm.loops.layers.uv.verify()
    col_layer = bm.loops.layers.color.verify()
    n_len = 14
    n_seg = 22
    rings = []
    for li in range(n_len + 1):
        u = li / float(n_len)
        x = -0.95 + 1.90 * u
        y = 0.03 * math.sin(u * math.pi * 1.4)
        z = 0.18 - 0.015 * u + 0.012 * math.sin(u * math.pi)
        flare = 0.08 * math.exp(-((u / 0.14) ** 2))
        r_base = 0.18 - 0.028 * u + flare
        ring = []
        for si in range(n_seg):
            a = (2.0 * math.pi * si) / n_seg
            ridge = 0.010 * math.sin(a * 7.0 + u * 5.0) + 0.006 * math.cos(a * 11.0 - u * 9.0)
            root_lobe = flare * 0.65 * max(0.0, math.cos(a * 4.0 + 0.4))
            rr = r_base + ridge + root_lobe
            vx = x + (0.022 * math.sin(a * 3.0) if (li == 0 or li == n_len) else 0.0)
            vy = y + rr * math.cos(a)
            vz = max(0.0, z + rr * math.sin(a))
            ring.append(bm.verts.new((vx, vy, vz)))
        rings.append(ring)
    for li in range(n_len):
        u0, u1 = li / float(n_len), (li + 1) / float(n_len)
        r0, r1 = rings[li], rings[li + 1]
        for si in range(n_seg):
            sn = (si + 1) % n_seg
            f = bm.faces.new((r0[si], r1[si], r1[sn], r0[sn]))
            f.material_index = 0
            f.smooth = True
            v0, v1 = si / float(n_seg), (si + 1) / float(n_seg)
            for lp, uv_p in zip(f.loops, ((u0, v0), (u1, v0), (u1, v1), (u0, v1))):
                lp[uv_layer].uv = (0.04 + 0.92 * uv_p[0], 0.04 + 0.92 * uv_p[1])
                lp[col_layer] = (0.92, 0.90, 0.86, 1.0)
    for end_r, cx, rev, m_idx in ((rings[0], -0.96, False, 0), (rings[-1], 0.96, True, 1)):
        vc = bm.verts.new((cx, 0.0, 0.17))
        for si in range(n_seg):
            sn = (si + 1) % n_seg
            f = bm.faces.new((end_r[sn], end_r[si], vc) if rev else (end_r[si], end_r[sn], vc))
            f.material_index = m_idx
            for lp in f.loops:
                lp[uv_layer].uv = (max(0.04, min(0.96, 0.5 + lp.vert.co.y * 2.0)), max(0.04, min(0.96, 0.5 + (lp.vert.co.z - 0.17) * 2.0)))
                lp[col_layer] = (0.96, 0.92, 0.84, 1.0)
    stub1 = [Vector((0.15, 0.02, 0.24)), Vector((0.30, 0.14, 0.36)), Vector((0.40, 0.22, 0.46))]
    add_branch_tube(bm, uv_layer, col_layer, stub1, [0.075, 0.055, 0.042], 10, 0, cap_end=True, cap_mat_idx=1)
    stub2 = [Vector((-0.38, -0.04, 0.22)), Vector((-0.48, -0.15, 0.32))]
    add_branch_tube(bm, uv_layer, col_layer, stub2, [0.058, 0.040], 8, 0, cap_end=True, cap_mat_idx=1)
    for mx in (-0.52, -0.12, 0.28, 0.56):
        res_m = bmesh.ops.create_icosphere(bm, subdivisions=2, radius=1.0)
        for v in res_m["verts"]:
            n = 1.0 + 0.18 * math.sin(v.co.x * 5.0 + v.co.y * 7.0)
            v.co = Vector((mx + v.co.x * 0.18 * n, v.co.y * 0.10 * n, 0.32 + max(-0.04, v.co.z * 0.042 * n)))
        m_set = set(res_m["verts"])
        for f in bm.faces:
            if all(v in m_set for v in f.verts):
                f.material_index = 2
                f.smooth = True
                for lp in f.loops:
                    lp[uv_layer].uv = (max(0.05, min(0.95, 0.5 + lp.vert.co.x * 0.4)), max(0.05, min(0.95, 0.5 + lp.vert.co.y * 2.0)))
                    lp[col_layer] = (0.82, 0.94, 0.72, 1.0)
    for fx, fz, fs, side_s in ((-0.26, 0.24, 0.065, 1.0), (-0.18, 0.22, 0.052, 1.0), (0.42, 0.21, 0.058, -1.0), (0.50, 0.19, 0.046, -1.0)):
        res_f = bmesh.ops.create_icosphere(bm, subdivisions=1, radius=1.0)
        for v in res_f["verts"]:
            v.co = Vector((fx + v.co.x * fs, side_s * (0.14 + max(0.0, v.co.y) * fs * 0.95), fz + v.co.z * fs * 0.22))
        f_set = set(res_f["verts"])
        for f in bm.faces:
            if all(v in f_set for v in f.verts):
                f.material_index = 3
                f.smooth = True
                for lp in f.loops:
                    lp[uv_layer].uv = (0.5, 0.5)
                    lp[col_layer] = (0.96, 0.92, 0.86, 1.0)
    finalize_and_export(bm, name, [mat_bark, mat_cut, mat_moss, mat_fungus], target_height=None)


def build_rock_pile(name, rock_triplet):
    clear_scene()
    rng = np.random.default_rng(1212)
    mat_rock = make_solid_material("rock", (0.46, 0.45, 0.42, 1.0), roughness=0.88, tex_triplet=rock_triplet)
    mat_moss = make_solid_material("moss", (0.21, 0.34, 0.13, 1.0), roughness=0.92)
    bm = bmesh.new()
    uv_layer = bm.loops.layers.uv.verify()
    col_layer = bm.loops.layers.color.verify()
    stones = [
        (Vector((0.0, 0.0, 0.24)), (0.44, 0.36, 0.29)),
        (Vector((0.36, 0.18, 0.16)), (0.31, 0.26, 0.21)),
        (Vector((-0.34, 0.20, 0.18)), (0.32, 0.28, 0.23)),
        (Vector((-0.18, -0.30, 0.15)), (0.28, 0.24, 0.18)),
        (Vector((0.28, -0.26, 0.13)), (0.24, 0.22, 0.16)),
        (Vector((0.04, 0.06, 0.43)), (0.22, 0.20, 0.17)),
        (Vector((-0.44, -0.10, 0.11)), (0.20, 0.18, 0.13)),
        (Vector((0.46, -0.06, 0.10)), (0.19, 0.17, 0.12)),
        (Vector((0.12, 0.36, 0.12)), (0.21, 0.19, 0.14)),
    ]
    for si, (pos, scale) in enumerate(stones):
        res = bmesh.ops.create_icosphere(bm, subdivisions=3, radius=1.0)
        verts = res["verts"]
        planes = [Vector((rng.uniform(-1, 1), rng.uniform(-1, 1), rng.uniform(-0.6, 1.0))).normalized() for _ in range(7)]
        for v in verts:
            p = v.co.copy()
            d = 1.05
            for pl in planes:
                proj = p.dot(pl)
                if proj > 0.62:
                    d = min(d, 0.66 / max(proj, 1e-4))
            strata = 0.05 * math.sin(p.z * 9.0 + si)
            v.co = Vector((p.x * scale[0] * d, p.y * scale[1] * d, p.z * scale[2] * (d + strata))) + pos
            if v.co.z < 0.0:
                v.co.z = 0.0
        v_set = set(verts)
        for f in bm.faces:
            if all(v in v_set for v in f.verts):
                fc = f.calc_center_median()
                f.material_index = 1 if (fc.z > 0.28 and f.normal.z > 0.72 and rng.random() < 0.35) else 0
                f.smooth = False
    for f in bm.faces:
        n = f.normal
        ax, ay, az = abs(n.x), abs(n.y), abs(n.z)
        for loop in f.loops:
            co = loop.vert.co
            if az >= ax and az >= ay:
                u_p, v_p = 0.5 + 0.45 * co.x, 0.5 + 0.45 * co.y
            elif ax >= ay:
                u_p, v_p = 0.5 + 0.45 * co.y, 0.1 + 0.80 * co.z
            else:
                u_p, v_p = 0.5 + 0.45 * co.x, 0.1 + 0.80 * co.z
            loop[uv_layer].uv = (max(0.02, min(0.98, u_p)), max(0.02, min(0.98, v_p)))
            loop[col_layer] = (0.94, 0.96, 0.90, 1.0)
    finalize_and_export(bm, name, [mat_rock, mat_moss], target_height=None)


def main():
    only = set(sys.argv[sys.argv.index("--") + 1:]) if "--" in sys.argv else None
    with tempfile.TemporaryDirectory() as tex_dir:
        tex = ensure_textures(tex_dir)
        jobs = [
            ("tree_round_0", lambda: build_deciduous_tree("tree_round_0", tex["broad"], 11, 3.6, 3.5, 3.0, 9.6, 6, 2.8, 2.5, 185, 1.02, 1.10, bark_triplet=tex["bark"])),
            ("tree_round_1", lambda: build_deciduous_tree("tree_round_1", tex["lobed"], 23, 3.5, 3.2, 3.1, 9.5, 6, 2.7, 2.4, 185, 1.04, 1.12, bark_tint=(0.92, 0.90, 0.85), bark_triplet=tex["bark"])),
            ("tree_spreading_0", lambda: build_deciduous_tree("tree_spreading_0", tex["lobed"], 37, 4.4, 4.1, 3.5, 9.6, 6, 3.5, 2.3, 195, 1.12, 1.20, trunk_r=0.38, bark_triplet=tex["bark"])),
            ("tree_spreading_1", lambda: build_deciduous_tree("tree_spreading_1", tex["broad"], 49, 4.7, 4.3, 3.3, 9.5, 7, 3.7, 2.2, 200, 1.14, 1.22, bark_tint=(1.12, 1.08, 0.96), trunk_r=0.40, bark_triplet=tex["bark"])),
            ("tree_vase_0", lambda: build_deciduous_tree("tree_vase_0", tex["broad"], 61, 3.8, 3.7, 4.1, 9.7, 5, 3.1, 3.2, 185, 1.06, 1.14, vase=True, bark_triplet=tex["bark"])),
            ("tree_weeping_0", lambda: build_weeping_tree("tree_weeping_0", tex["weeping"], 73, bark_triplet=tex["bark"])),
            ("tree_columnar_0", lambda: build_columnar_tree("tree_columnar_0", tex["broad"], 85, bark_triplet=tex["bark"])),
            ("tree_conical_0", lambda: build_conical_tree("tree_conical_0", tex["needle"], 97, base_radius=2.9, skirt_z=1.35, droop=0.28, bark_triplet=tex["bark"])),
            ("tree_conical_1", lambda: build_conical_tree("tree_conical_1", tex["needle"], 109, base_radius=3.3, skirt_z=1.80, droop=0.22, bark_triplet=tex["bark"])),
            ("tree_palm_0", lambda: build_palm_tree("tree_palm_0", tex["palm"], False, 121, bark_triplet=tex["bark"])),
            ("tree_fan_palm_0", lambda: build_palm_tree("tree_fan_palm_0", tex["fan"], True, 133, bark_triplet=tex["bark"])),
            ("tree_blossom_0", lambda: build_deciduous_tree("tree_blossom_0", tex["blossom"], 145, 3.6, 3.5, 3.2, 9.5, 6, 2.8, 2.4, 185, 1.06, 1.14, bark_tint=(0.68, 0.56, 0.54), bark_triplet=tex["bark"])),
            ("tree_eucalyptus_0", lambda: build_eucalyptus_tree("tree_eucalyptus_0", tex["euca"], 181, bark_triplet=tex["euca_bark"])),
            ("tree_casuarina_0", lambda: build_casuarina_tree("tree_casuarina_0", tex["casuarina"], 193, bark_triplet=tex["bark"])),
            ("tree_agave_0", lambda: build_agave_tree("tree_agave_0", tex["agave"], 157)),
            ("tree_saguaro_0", lambda: build_saguaro_tree("tree_saguaro_0", tex["cactus"], 169)),
            ("shrub_round_0", lambda: build_shrub("shrub_round_0", tex["spray"], 211, 0.62, 0.60, 1.00, 68, bark_triplet=tex["bark"])),
            ("shrub_round_1", lambda: build_shrub("shrub_round_1", tex["spray_lobed"], 223, 0.58, 0.56, 1.00, 72, bark_triplet=tex["bark"])),
            ("shrub_spread_0", lambda: build_shrub("shrub_spread_0", tex["spray"], 235, 0.78, 0.72, 0.75, 76, bark_triplet=tex["bark"])),
            ("hedge_segment", lambda: build_hedge_segment("hedge_segment", tex["spray"], bark_triplet=tex["bark"])),
            ("flower_clump", lambda: build_flower_clump("flower_clump", tex["broad"], tex["petal"])),
            ("lawn_daisy", lambda: build_lawn_flower("lawn_daisy", "daisy", tex["broad"], tex["petal"])),
            ("lawn_clover", lambda: build_lawn_flower("lawn_clover", "clover", tex["broad"], tex["petal"])),
            ("lawn_buttercup", lambda: build_lawn_flower("lawn_buttercup", "buttercup", tex["broad"], tex["petal"])),
            ("fern", lambda: build_fern("fern", tex["fern"])),
            ("bramble", lambda: build_bramble("bramble", tex["lobed"], bark_triplet=tex["bark"])),
            ("log", lambda: build_log("log", bark_triplet=tex["bark"], cut_triplet=tex["wood_cut"])),
            ("rock_pile", lambda: build_rock_pile("rock_pile", tex["rock"])),
        ]
        for nm, fn in jobs:
            if only is None or nm in only:
                fn()


if __name__ == "__main__":
    main()
