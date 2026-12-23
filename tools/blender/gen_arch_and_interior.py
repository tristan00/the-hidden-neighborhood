import math
import os
import sys

SCRIPT_DIR = os.path.dirname(os.path.abspath(__file__))
if SCRIPT_DIR not in sys.path:
    sys.path.insert(0, SCRIPT_DIR)

from kit import run_registry

ARCH_DIR = os.path.abspath(os.path.join(SCRIPT_DIR, "..", "..", "assets", "models", "arch"))
FURN_DIR = os.path.abspath(os.path.join(SCRIPT_DIR, "..", "..", "assets", "models", "furniture"))


def build_chimney(b):
    w, d, h = 0.62, 0.62, 1.24
    b.box_z0(0.0, 0.0, 0.0, w, d, h - 0.14, "brick", bevel=0.01)
    b.box_z0(0.0, 0.0, h - 0.14, w + 0.06, d + 0.06, 0.07, "brick", bevel=0.008)
    b.box_z0(0.0, 0.0, h - 0.07, w + 0.12, d + 0.12, 0.07, "brick", bevel=0.008)
    b.box_z0(0.0, 0.0, h, w + 0.16, d + 0.16, 0.08, "stone_light", bevel=0.012)
    pot = [
        (0.125, 0.0),
        (0.115, 0.12),
        (0.095, 0.44),
        (0.112, 0.48),
        (0.112, 0.54),
        (0.082, 0.54),
        (0.082, 0.42),
    ]
    for sx in (-0.15, 0.15):
        b.lathe(sx, 0.0, h + 0.08, pot, "terracotta", segs=12, cap_top=False)
        b.cyl(sx, 0.0, h + 0.46, 0.080, 0.080, 0.02, "cavity_dark", segs=12)


def build_condenser(b):
    w, d, h = 0.90, 0.35, 0.60
    for sx in (-0.34, 0.34):
        b.box_z0(sx, d * 0.5 + 0.02, 0.0, 0.06, d + 0.04, 0.04, "steel_dark")
    b.box_z0(0.0, d * 0.5 + 0.03, 0.04, w, d, h - 0.04, "steel_painted_white", bevel=0.014)
    b.box_z0(0.0, d * 0.5 + 0.03, h - 0.02, w + 0.02, d + 0.02, 0.025, "steel_light_grey", bevel=0.005)
    fx, fz = -0.11, 0.32
    b.cyl(fx, d + 0.02, fz, 0.21, 0.21, 0.025, "cavity_dark", segs=16, rot=(math.pi * 0.5, 0.0, 0.0), center_z=True)
    b.cyl(fx, d + 0.022, fz, 0.045, 0.045, 0.03, "steel_dark", segs=10, rot=(math.pi * 0.5, 0.0, 0.0), center_z=True)
    for k in range(4):
        ang = k * math.pi * 0.5 + 0.35
        b.box(fx + math.cos(ang) * 0.11, d + 0.024, fz + math.sin(ang) * 0.11, 0.14, 0.012, 0.055, "plastic_grey", rot=(0.24, ang, 0.0))
    for rr in (0.10, 0.16, 0.215):
        b.torus(fx, d + 0.038, fz, rr, 0.004, "steel_dark", maj_segs=18, min_segs=5, rot=(math.pi * 0.5, 0.0, 0.0))
    b.louver_panel(0.28, d + 0.034, 0.12, 0.24, 0.38, 0.018, 7, "steel_light_grey", "steel_dark", facing_y=1)
    b.box_z0(w * 0.5 + 0.06, 0.012, 0.10, 0.075, 0.024, 0.17, "steel_dark", bevel=0.004)
    for cz in (0.14, 0.22):
        b.cyl(w * 0.5 + 0.06, 0.022, cz, 0.017, 0.017, 0.018, "rubber_black", segs=8, rot=(math.pi * 0.5, 0.0, 0.0), center_z=True)
        b.pipe([(w * 0.5, 0.16, cz), (w * 0.5 + 0.06, 0.16, cz), (w * 0.5 + 0.06, 0.004, cz)], 0.010, "copper", segs=6)


def build_rooftop_unit(b):
    w, d, h = 2.00, 1.50, 1.20
    b.box_z0(0.0, 0.0, 0.0, w + 0.10, d + 0.10, 0.12, "steel_dark")
    b.box_z0(0.0, 0.0, 0.12, w, d, h - 0.16, "steel_light_grey", bevel=0.014)
    b.box_z0(0.0, 0.0, h - 0.04, w + 0.05, d + 0.05, 0.045, "steel_painted_grey", bevel=0.008)
    b.louver_panel(-0.46, d * 0.505, 0.24, 0.78, 0.74, 0.028, 8, "steel_painted_grey", "steel_dark", facing_y=1)
    b.box_z0(0.48, d * 0.508, 0.20, 0.76, 0.02, 0.84, "steel_painted_white", bevel=0.005)
    b.box_z0(0.80, d * 0.522, 0.56, 0.03, 0.025, 0.10, "steel_dark")
    for fx in (-0.42, 0.42):
        b.ring(fx, 0.0, h, 0.32, 0.27, 0.08, "steel_dark", segs=16)
        b.cyl(fx, 0.0, h + 0.01, 0.27, 0.27, 0.02, "cavity_dark", segs=14)
        for k in range(3):
            ang = 2.0 * math.pi * k / 3.0
            b.box(fx + math.cos(ang) * 0.13, math.sin(ang) * 0.13, h + 0.045, 0.20, 0.06, 0.012, "aluminum", rot=(0.2, 0.0, ang))


def build_hvac(b):
    w, d, h = 1.40, 1.00, 1.00
    b.box_z0(0.0, 0.0, 0.0, w + 0.08, d + 0.08, 0.09, "steel_dark")
    b.box_z0(0.0, 0.0, 0.09, w, d, h - 0.13, "steel_light_grey", bevel=0.014)
    b.box_z0(0.0, 0.0, h - 0.04, w + 0.04, d + 0.04, 0.04, "steel_painted_grey", bevel=0.006)
    b.louver_panel(0.0, d * 0.505, 0.20, w * 0.72, 0.56, 0.024, 7, "steel_painted_grey", "steel_dark", facing_y=1)
    b.ring(0.0, 0.0, h, 0.30, 0.25, 0.06, "steel_dark", segs=16)
    b.cyl(0.0, 0.0, h + 0.01, 0.25, 0.25, 0.02, "cavity_dark", segs=14)
    b.box_z0(w * 0.515, 0.15, 0.45, 0.08, 0.18, 0.24, "steel_dark", bevel=0.005)


def build_vent(b):
    b.cyl(0.0, 0.0, 0.0, 0.15, 0.14, 0.025, "steel_dark", segs=16)
    b.cyl(0.0, 0.0, 0.025, 0.085, 0.080, 0.58, "steel_galv", segs=14)
    for k in range(3):
        ang = 2.0 * math.pi * k / 3.0
        b.cyl(math.cos(ang) * 0.072, math.sin(ang) * 0.072, 0.58, 0.008, 0.008, 0.07, "steel_dark", segs=6)
    b.cyl(0.0, 0.0, 0.64, 0.165, 0.018, 0.10, "steel_galv", segs=16)


def build_skylight(b):
    w, d, h = 1.00, 1.00, 0.16
    b.box_z0(0.0, 0.0, 0.0, w, d, h - 0.03, "steel_dark", bevel=0.01)
    b.box_z0(0.0, 0.0, h - 0.03, w + 0.06, d + 0.06, 0.04, "steel_dark", bevel=0.008)
    b.box_z0(0.0, 0.0, h - 0.005, w - 0.10, d - 0.10, 0.024, "glass_clear")
    b.box_z0(0.0, 0.0, h + 0.005, 0.03, d - 0.08, 0.022, "steel_dark")


def build_solar_panel(b):
    w, d = 3.20, 1.80
    for sy in (-0.58, 0.58):
        b.box_z0(0.0, sy, 0.0, w - 0.08, 0.045, 0.025, "steel_dark")
    cz = 0.042
    b.box(0.0, 0.0, cz, w, d, 0.036, "steel_dark", bevel=0.006)
    pw = (w - 0.12) / 3.0
    for k in range(3):
        px = -w * 0.5 + 0.06 + (k + 0.5) * pw
        b.box(px, 0.0, cz + 0.012, pw - 0.03, d - 0.10, 0.020, "solar_pv")
        for bx in (-pw * 0.28, 0.0, pw * 0.28):
            b.box(px + bx, 0.0, cz + 0.023, 0.007, d - 0.12, 0.003, "aluminum")
    for r in range(5):
        ry = -0.68 + r * 0.34
        b.box(0.0, ry, cz + 0.023, w - 0.14, 0.007, 0.003, "aluminum")


def build_awning(b):
    w, d, h = 3.00, 1.50, 0.60
    b.box_z0(0.0, 0.03, h + 0.16, w + 0.08, 0.06, 0.08, "steel_dark", bevel=0.006)
    stripes = 10
    sw = w / stripes
    slope_pts = [(0.02, h + 0.20), (0.02, h + 0.14), (d, 0.20), (d, 0.26)]
    for k in range(stripes):
        sx = -w * 0.5 + (k + 0.5) * sw
        mat = "fabric_red" if k % 2 == 0 else "fabric_cream"
        b.extrude_yz(sx, 0.0, 0.0, slope_pts, sw - 0.002, mat)
        b.box_z0(sx, d - 0.01, 0.05, sw - 0.002, 0.02, 0.20, mat)
        b.cyl(sx, d - 0.01, 0.05, sw * 0.48, sw * 0.48, 0.02, mat, segs=10, rot=(math.pi * 0.5, 0.0, 0.0), center_z=True)
    for sx in (-w * 0.44, w * 0.44):
        b.cyl_between((sx, 0.02, 0.24), (sx, d * 0.52, 0.22), 0.016, 0.016, "steel_dark", segs=6)
        b.cyl_between((sx, d * 0.52, 0.22), (sx, d - 0.04, 0.22), 0.014, 0.014, "steel_dark", segs=6)
    b.cyl_between((-w * 0.5, d - 0.02, 0.22), (w * 0.5, d - 0.02, 0.22), 0.016, 0.016, "steel_dark", segs=8)


def build_canopy(b):
    w, d = 2.00, 1.00
    b.box_z0(0.0, 0.025, 0.0, w + 0.06, 0.05, 0.08, "steel_dark", bevel=0.005)
    b.box(0.0, d * 0.5, 0.05, w, d, 0.024, "glass_clear", rot=(-0.05, 0.0, 0.0))
    for sx in (-w * 0.44, w * 0.44):
        b.cyl_between((sx, 0.03, 0.04), (sx, d - 0.02, 0.02), 0.022, 0.016, "steel_brushed", segs=8)
        b.cyl_between((sx, 0.02, 0.52), (sx, d - 0.14, 0.04), 0.011, 0.011, "chrome", segs=8)
        b.cyl(sx, 0.02, 0.52, 0.036, 0.036, 0.03, "steel_dark", segs=10, rot=(math.pi * 0.5, 0.0, 0.0), center_z=True)


def build_balcony(b):
    w, d, h = 3.00, 1.20, 1.10
    b.box_z0(0.0, d * 0.5, -0.18, w, d, 0.18, "concrete", bevel=0.014)
    b.box_z0(0.0, d - 0.025, h - 0.045, w, 0.05, 0.045, "cast_iron", bevel=0.006)
    b.box_z0(0.0, d - 0.025, 0.08, w, 0.035, 0.03, "cast_iron")
    for sx in (-w * 0.5 + 0.025, w * 0.5 - 0.025):
        b.box_z0(sx, d * 0.5, h - 0.045, 0.05, d, 0.045, "cast_iron", bevel=0.006)
        b.box_z0(sx, d * 0.5, 0.08, 0.035, d, 0.03, "cast_iron")
        b.box_z0(sx, d - 0.025, 0.0, 0.045, 0.045, h - 0.04, "cast_iron")
        for k in range(1, 8):
            py = k * (d / 8.0)
            b.box_z0(sx, py, 0.08, 0.016, 0.016, h - 0.12, "cast_iron")
    n_bars = 20
    for k in range(n_bars):
        px = -w * 0.5 + 0.09 + k * (w - 0.18) / (n_bars - 1)
        b.box_z0(px, d - 0.025, 0.08, 0.016, 0.016, h - 0.12, "cast_iron")


def build_porch(b):
    w, d = 3.00, 2.00
    fh = 0.60
    b.box_z0(0.0, d * 0.5, 0.0, w, d, fh - 0.06, "brick")
    b.box_z0(0.0, (d + 0.03) * 0.5, fh - 0.06, w + 0.06, d + 0.03, 0.06, "wood_oak", bevel=0.008)
    for k in range(3):
        b.box_z0(0.0, d + 0.14 + k * 0.28, 0.0, 1.24, 0.28, fh - (k + 1) * 0.15, "stone_light", bevel=0.006)
    col_prof = [
        (0.11, 0.0),
        (0.11, 0.07),
        (0.082, 0.12),
        (0.074, 1.92),
        (0.105, 1.98),
        (0.115, 2.05),
    ]
    for sx in (-w * 0.5 + 0.16, w * 0.5 - 0.16):
        b.lathe(sx, d - 0.16, fh, col_prof, "wood_painted_white", segs=12)
        b.box_z0(sx, d * 0.5, fh + 0.86, 0.07, d - 0.16, 0.055, "wood_painted_white")
        for k in range(1, 9):
            b.box_z0(sx, k * (d - 0.24) / 9.0, fh, 0.032, 0.032, 0.86, "wood_painted_white")
    for sx in (-1.06, 1.06):
        b.box_z0(sx, d - 0.16, fh + 0.86, 0.84, 0.07, 0.055, "wood_painted_white")
        for k in range(4):
            b.box_z0(sx - 0.30 + k * 0.20, d - 0.16, fh, 0.032, 0.032, 0.86, "wood_painted_white")
    b.box_z0(0.0, (d + 0.08) * 0.5, fh + 2.05, w + 0.16, d + 0.08, 0.14, "wood_painted_white", bevel=0.01)
    roof = [(0.0, 0.36), (d + 0.24, 0.0), (d + 0.24, 0.06), (0.0, 0.44)]
    b.extrude_yz(0.0, 0.0, fh + 2.16, roof, w + 0.28, "slate")


def build_stoop(b):
    w, h = 1.40, 0.90
    b.box_z0(0.0, 0.34, 0.0, w, 0.68, h, "stone_light", bevel=0.008)
    steps = 4
    for i in range(steps):
        sh = h * (steps - i) / (steps + 1)
        b.box_z0(0.0, 0.68 + (i + 0.5) * 0.24, 0.0, w, 0.24, sh, "stone_light", bevel=0.006)
        b.box_z0(0.0, 0.68 + (i + 0.5) * 0.24 + 0.01, sh - 0.03, w + 0.03, 0.26, 0.032, "concrete")
    cheek = [(0.0, 0.0), (1.64, 0.0), (1.64, 0.24), (0.68, h + 0.06), (0.0, h + 0.06)]
    for sx in (-w * 0.5 - 0.07, w * 0.5 + 0.07):
        b.extrude_yz(sx, 0.0, 0.0, cheek, 0.14, "stone_dark")
        b.cyl(sx, 0.08, h + 0.06, 0.018, 0.018, 0.86, "cast_iron", segs=8)
        b.cyl(sx, 0.68, h + 0.06, 0.018, 0.018, 0.86, "cast_iron", segs=8)
        b.cyl(sx, 1.56, 0.24, 0.018, 0.018, 0.86, "cast_iron", segs=8)
        b.pipe([(sx, 0.0, h + 0.92), (sx, 0.68, h + 0.92), (sx, 1.58, 1.10)], 0.020, "cast_iron", segs=8)


def build_fire_escape(b):
    w, d, h = 3.00, 1.20, 3.00
    b.box_z0(0.0, d * 0.5, 0.0, w, d, 0.06, "cast_iron")
    for k in range(10):
        b.box_z0(0.0, 0.08 + k * 0.115, 0.055, w - 0.06, 0.025, 0.018, "steel_dark")
    for sx in (-w * 0.42, 0.0, w * 0.42):
        b.cyl_between((sx, 0.03, -0.56), (sx, d - 0.10, 0.02), 0.026, 0.026, "cast_iron", segs=6)
    b.box_z0(0.0, d - 0.025, 0.98, w, 0.04, 0.04, "cast_iron")
    for sx in (-w * 0.5 + 0.025, w * 0.5 - 0.025):
        b.box_z0(sx, d * 0.5, 0.98, 0.04, d, 0.04, "cast_iron")
    for k in range(18):
        px = -w * 0.5 + 0.06 + k * (w - 0.12) / 17.0
        b.box_z0(px, d - 0.025, 0.06, 0.015, 0.015, 0.92, "cast_iron")
    for sy in (0.36, 0.94):
        b.cyl_between((-w * 0.36, sy, 0.06), (w * 0.36, sy, h), 0.028, 0.028, "cast_iron", segs=6)
        b.cyl_between((-w * 0.36, sy, 0.96), (w * 0.36, sy, h + 0.90), 0.018, 0.018, "cast_iron", segs=6)
    for k in range(11):
        t = (k + 0.5) / 11.0
        b.box_z0(-w * 0.36 + t * (w * 0.72), 0.65, 0.06 + t * (h - 0.06), 0.22, 0.56, 0.024, "steel_dark")


def build_lantern(b):
    b.box_z0(0.0, 0.014, 0.06, 0.10, 0.028, 0.22, "cast_iron", bevel=0.005)
    b.pipe([(0.0, 0.02, 0.20), (0.0, 0.16, 0.26), (0.0, 0.18, 0.22)], 0.012, "cast_iron", segs=6)
    b.cyl(0.0, 0.18, 0.02, 0.062, 0.095, 0.19, "emissive_lamp", segs=6)
    for k in range(6):
        ang = 2.0 * math.pi * k / 6.0
        ca, sa = math.cos(ang), math.sin(ang)
        b.cyl_between((ca * 0.064, 0.18 + sa * 0.064, 0.02), (ca * 0.098, 0.18 + sa * 0.098, 0.21), 0.007, 0.007, "cast_iron", segs=5)
    b.lathe(0.0, 0.18, 0.21, [(0.118, 0.0), (0.04, 0.09), (0.012, 0.15), (0.0, 0.17)], "cast_iron", segs=6)
    b.lathe(0.0, 0.18, 0.0, [(0.0, 0.0), (0.065, 0.02)], "cast_iron", segs=6)


def build_hose_reel(b):
    b.box_z0(0.0, 0.015, 0.04, 0.24, 0.03, 0.28, "steel_dark", bevel=0.005)
    b.cyl_between((-0.14, 0.02, 0.18), (-0.14, 0.18, 0.18), 0.014, 0.014, "steel_dark", segs=6)
    b.cyl_between((0.14, 0.02, 0.18), (0.14, 0.18, 0.18), 0.014, 0.014, "steel_dark", segs=6)
    for sx in (-0.12, 0.12):
        b.cyl(sx, 0.18, 0.18, 0.18, 0.18, 0.016, "steel_painted_grey", segs=16, rot=(0.0, math.pi * 0.5, 0.0), center_z=True)
    for k in range(5):
        b.torus(-0.08 + k * 0.04, 0.18, 0.18, 0.135, 0.018, "plastic_green", maj_segs=16, min_segs=6, rot=(0.0, math.pi * 0.5, 0.0))
    b.pipe([(0.13, 0.18, 0.18), (0.19, 0.18, 0.18), (0.19, 0.25, 0.26), (0.24, 0.25, 0.26)], 0.010, "steel_dark", segs=6)
    b.cyl(0.0, 0.30, 0.06, 0.016, 0.010, 0.09, "brass", segs=8, rot=(0.4, 0.0, 0.0))


def build_doormat(b):
    w, d, h = 0.76, 0.46, 0.024
    b.box_z0(0.0, 0.0, 0.0, w, d, h * 0.72, "rubber_black", bevel=0.006)
    b.box_z0(0.0, 0.0, h * 0.62, w - 0.07, d - 0.07, h * 0.38, "coir", bevel=0.003)


def build_letterbox(b):
    w, d, h = 0.26, 0.11, 0.36
    b.box_z0(0.0, d * 0.5, 0.0, w, d, h - 0.04, "steel_dark", bevel=0.008)
    pts = [(0.0, 0.0), (d + 0.03, 0.0), (d + 0.03, 0.02), (0.0, 0.055)]
    b.extrude_yz(0.0, 0.0, h - 0.045, pts, w + 0.025, "cast_iron")
    b.box_z0(0.0, d + 0.005, h - 0.09, w * 0.76, 0.012, 0.028, "cavity_dark")
    b.box_z0(0.0, d + 0.006, h * 0.42, w * 0.46, 0.010, 0.052, "brass", bevel=0.002)


def build_bay_window(b):
    w, d = 2.40, 0.80
    pts_base = [(-w * 0.5, 0.0), (w * 0.5, 0.0), (w * 0.32, d), (-w * 0.32, d)]
    b.prism(0.0, 0.0, 0.0, pts_base, 0.88, "plaster")
    b.prism(0.0, 0.0, 0.0, [(x * 1.02, y * 1.02) for x, y in pts_base], 0.16, "stone_light")
    b.prism(0.0, 0.0, 0.88, [(x * 1.03, y * 1.04) for x, y in pts_base], 0.07, "stone_light")
    b.prism(0.0, 0.0, 0.95, pts_base, 1.62, "wood_painted_white")
    b.box_z0(0.0, d + 0.005, 1.02, w * 0.56, 0.02, 1.48, "glass_tinted")
    b.box_z0(0.0, d + 0.018, 1.02, 0.035, 0.02, 1.48, "wood_painted_white")
    b.box_z0(0.0, d + 0.018, 1.74, w * 0.56, 0.02, 0.035, "wood_painted_white")
    for sx in (-1.0, 1.0):
        ang = sx * 1.08
        b.box_z0(sx * (w * 0.41), d * 0.5, 1.02, 0.68, 0.025, 1.48, "glass_tinted", rot=(0.0, 0.0, -ang))
    b.prism(0.0, 0.0, 2.57, [(x * 1.04, y * 1.05) for x, y in pts_base], 0.12, "stone_light")
    pts_top = [(-w * 0.54, 0.0), (w * 0.54, 0.0), (w * 0.35, d + 0.08), (-w * 0.35, d + 0.08)]
    b.prism(0.0, 0.0, 2.69, pts_top, 0.08, "slate")
    b.extrude_yz(0.0, 0.0, 2.74, [(0.0, 0.0), (d + 0.08, 0.0), (0.0, 0.32)], w * 0.96, "slate")


def build_dormer(b):
    w, d, h = 1.40, 2.00, 1.60
    eh = h * 0.66
    b.box_z0(0.0, d * 0.5, 0.0, w, d, eh, "plaster")
    b.extrude_xz(0.0, d * 0.5, eh, [(-w * 0.5, 0.0), (w * 0.5, 0.0), (0.0, h - eh)], d, "plaster")
    roof = [(-w * 0.5 - 0.15, -0.04), (0.0, h - eh + 0.04), (w * 0.5 + 0.15, -0.04), (w * 0.5 + 0.15, 0.04), (0.0, h - eh + 0.12), (-w * 0.5 - 0.15, 0.04)]
    b.extrude_xz(0.0, (d + 0.18) * 0.5, eh, roof, d + 0.18, "slate")
    b.box_z0(0.0, d + 0.03, 0.12, 0.96, 0.07, 0.06, "stone_light", bevel=0.008)
    b.box_z0(0.0, d + 0.015, 0.18, 0.90, 0.05, 0.78, "wood_painted_white")
    b.box_z0(0.0, d + 0.032, 0.23, 0.78, 0.02, 0.68, "glass_tinted")
    b.box_z0(0.0, d + 0.044, 0.23, 0.03, 0.02, 0.68, "wood_painted_white")
    b.box_z0(0.0, d + 0.044, 0.56, 0.78, 0.02, 0.03, "wood_painted_white")


def build_cat_flap(b):
    w, h = 0.24, 0.26
    for sx in (-w * 0.5 + 0.02, w * 0.5 - 0.02):
        b.box_z0(sx, 0.0, 0.0, 0.04, 0.055, h, "plastic_white", bevel=0.005)
    b.box_z0(0.0, 0.0, 0.0, w, 0.055, 0.04, "plastic_white", bevel=0.005)
    b.box_z0(0.0, 0.0, h - 0.04, w, 0.055, 0.04, "plastic_white", bevel=0.005)
    b.box_z0(0.0, 0.0, 0.038, w - 0.08, 0.012, h - 0.076, "glass_frosted")
    b.box_z0(0.0, 0.032, 0.018, 0.05, 0.016, 0.018, "steel_painted_blue")


def _add_bed(b, w, d, duvet_mat, two_pillows=True):
    for sx in (-w * 0.46, w * 0.46):
        for sy in (-d * 0.46, d * 0.46):
            b.box_z0(sx, sy, 0.0, 0.06, 0.06, 0.18, "wood_walnut", bevel=0.005)
    b.box_z0(0.0, 0.0, 0.18, w, d, 0.16, "wood_oak", bevel=0.01)
    b.box_z0(0.0, -d * 0.5 + 0.04, 0.18, w + 0.04, 0.075, 0.86, "wood_oak", bevel=0.012)
    b.box_z0(0.0, -d * 0.5 + 0.05, 1.04, w + 0.08, 0.095, 0.05, "wood_walnut", bevel=0.008)
    b.box_z0(0.0, 0.03, 0.34, w - 0.06, d - 0.10, 0.19, "fabric_cream", bevel=0.03, segs=2)
    b.box_z0(0.0, 0.30, 0.36, w + 0.04, d * 0.66, 0.21, duvet_mat, bevel=0.035, segs=2)
    b.box_z0(0.0, -0.34, 0.54, w + 0.03, 0.24, 0.06, "fabric_linen", bevel=0.018, segs=2)
    if two_pillows:
        for sx in (-w * 0.24, w * 0.24):
            b.sphere(sx, -d * 0.5 + 0.34, 0.59, w * 0.21, 0.20, 0.085, "fabric_cream", u_segs=12, v_segs=7)
    else:
        b.sphere(0.0, -d * 0.5 + 0.34, 0.59, w * 0.36, 0.20, 0.085, "fabric_cream", u_segs=12, v_segs=7)


def build_bed_double(b):
    _add_bed(b, 1.55, 2.05, "fabric_navy", two_pillows=True)


def build_bed_single(b):
    _add_bed(b, 0.95, 2.00, "fabric_terracotta", two_pillows=False)


def build_nightstand(b):
    w, d, h = 0.46, 0.42, 0.56
    for sx in (-w * 0.42, w * 0.42):
        for sy in (-d * 0.40, d * 0.40):
            b.box_z0(sx, sy, 0.0, 0.038, 0.038, 0.08, "wood_walnut")
    b.box_z0(0.0, 0.0, 0.08, w - 0.02, d - 0.02, h - 0.11, "wood_oak", bevel=0.008)
    b.box_z0(0.0, 0.0, h - 0.03, w + 0.025, d + 0.025, 0.032, "wood_walnut", bevel=0.006)
    for dz in (0.12, 0.32):
        b.box_z0(0.0, d * 0.5, dz, w - 0.08, 0.022, 0.17, "wood_oak", bevel=0.005)
        b.sphere(0.0, d * 0.525, dz + 0.085, 0.016, 0.016, 0.016, "brass", u_segs=8, v_segs=6)
    b.lathe(0.0, -0.02, h, [(0.065, 0.0), (0.055, 0.03), (0.015, 0.06), (0.014, 0.20)], "brass", segs=12)
    b.cyl(0.0, -0.02, h + 0.17, 0.12, 0.085, 0.18, "fabric_cream", segs=14, cap=False)
    b.sphere(0.0, -0.02, h + 0.23, 0.035, 0.035, 0.042, "emissive_lamp", u_segs=8, v_segs=6)


def build_wardrobe(b):
    w, d, h = 1.10, 0.60, 2.02
    b.box_z0(0.0, 0.0, 0.0, w - 0.04, d - 0.04, 0.09, "wood_walnut")
    b.box_z0(0.0, 0.0, 0.09, w, d, h - 0.16, "wood_oak", bevel=0.008)
    b.box_z0(0.0, 0.0, h - 0.07, w + 0.06, d + 0.05, 0.07, "wood_walnut", bevel=0.012)
    for sx in (-w * 0.24, w * 0.24):
        b.box_z0(sx, d * 0.506, 0.13, w * 0.45, 0.024, h - 0.24, "wood_oak", bevel=0.005)
        b.box_z0(sx, d * 0.520, 0.22, w * 0.34, 0.014, 0.68, "wood_oak", bevel=0.006)
        b.box_z0(sx, d * 0.520, 1.00, w * 0.34, 0.014, 0.78, "wood_oak", bevel=0.006)
    for sx in (-0.05, 0.05):
        b.sphere(sx, d * 0.538, 1.02, 0.018, 0.018, 0.018, "brass", u_segs=8, v_segs=6)


def build_sofa(b):
    w, d, h = 2.05, 0.92, 0.86
    for sx in (-w * 0.44, w * 0.44):
        for sy in (-d * 0.40, d * 0.40):
            b.cyl(sx, sy, 0.0, 0.022, 0.032, 0.13, "wood_walnut", segs=8)
    b.box_z0(0.0, 0.04, 0.13, w - 0.04, d - 0.10, 0.19, "fabric_slate", bevel=0.025)
    b.box_z0(0.0, -d * 0.5 + 0.11, 0.13, w, 0.22, h - 0.18, "fabric_slate", bevel=0.035, segs=2)
    for sx in (-w * 0.5 + 0.095, w * 0.5 - 0.095):
        b.box_z0(sx, 0.02, 0.13, 0.19, d - 0.04, 0.48, "fabric_slate", bevel=0.04, segs=2)
    cw = (w - 0.42) / 3.0
    for k in range(3):
        cx = -cw + k * cw
        b.box_z0(cx, 0.10, 0.31, cw - 0.02, d - 0.24, 0.15, "fabric_navy", bevel=0.035, segs=2)
        b.box(cx, -d * 0.5 + 0.26, 0.63, cw - 0.03, 0.17, 0.38, "fabric_navy", bevel=0.038, segs=2, rot=(-0.15, 0.0, 0.0))
    for sx in (-0.72, 0.72):
        b.sphere(sx, -0.10, 0.56, 0.13, 0.075, 0.16, "fabric_mustard", u_segs=10, v_segs=7, rot=(0.0, 0.22 * (1 if sx < 0 else -1), 0.3 * (1 if sx < 0 else -1)))


def build_armchair(b):
    w, d, h = 0.88, 0.86, 0.86
    for sx in (-w * 0.40, w * 0.40):
        for sy in (-d * 0.38, d * 0.38):
            b.cyl(sx, sy, 0.0, 0.022, 0.032, 0.13, "wood_walnut", segs=8)
    b.box_z0(0.0, 0.04, 0.13, w - 0.04, d - 0.10, 0.19, "fabric_terracotta", bevel=0.025)
    b.box_z0(0.0, -d * 0.5 + 0.11, 0.13, w, 0.22, h - 0.18, "fabric_terracotta", bevel=0.035, segs=2)
    for sx in (-w * 0.5 + 0.085, w * 0.5 - 0.085):
        b.box_z0(sx, 0.02, 0.13, 0.17, d - 0.04, 0.46, "fabric_terracotta", bevel=0.038, segs=2)
    b.box_z0(0.0, 0.09, 0.31, w - 0.34, d - 0.24, 0.15, "fabric_terracotta", bevel=0.035, segs=2)
    b.box(0.0, -d * 0.5 + 0.25, 0.62, w - 0.36, 0.16, 0.38, "fabric_terracotta", bevel=0.035, segs=2, rot=(-0.15, 0.0, 0.0))


def build_bookshelf(b):
    w, d, h = 1.00, 0.34, 1.95
    b.box_z0(0.0, 0.0, 0.0, w, d, 0.08, "wood_walnut")
    b.box_z0(0.0, -d * 0.5 + 0.014, 0.08, w, 0.028, h - 0.08, "wood_walnut")
    for sx in (-w * 0.5 + 0.022, w * 0.5 - 0.022):
        b.box_z0(sx, 0.0, 0.08, 0.044, d, h - 0.08, "wood_oak", bevel=0.004)
    b.box_z0(0.0, 0.0, h - 0.04, w + 0.04, d + 0.03, 0.04, "wood_walnut", bevel=0.006)
    book_mats = ["fabric_red", "fabric_navy", "fabric_olive", "fabric_mustard", "fabric_terracotta", "fabric_slate", "fabric_cream"]
    for s in range(5):
        sz = 0.08 + s * 0.365
        b.box_z0(0.0, 0.0, sz, w - 0.05, d - 0.02, 0.028, "wood_oak")
        bx = -w * 0.5 + 0.07
        idx = s * 5
        while bx < w * 0.5 - 0.10:
            bw = 0.032 + (idx % 3) * 0.012
            bh = 0.21 + (idx % 4) * 0.024
            bd = 0.18 + (idx % 2) * 0.03
            lean = 0.18 if (idx % 9 == 4 and bx > 0.10) else 0.0
            b.box_z0(bx + bw * 0.5, 0.02, sz + 0.028, bw, bd, bh, book_mats[idx % len(book_mats)], rot=(0.0, lean, 0.0))
            bx += bw + (0.045 if lean > 0 else 0.006)
            idx += 1


def build_floor_lamp(b):
    h = 1.65
    b.lathe(0.0, 0.0, 0.0, [(0.17, 0.0), (0.165, 0.025), (0.05, 0.05), (0.018, 0.08), (0.016, h - 0.30)], "brass", segs=14)
    b.cyl(0.0, 0.0, h - 0.34, 0.195, 0.135, 0.34, "fabric_cream", segs=16, cap=False)
    b.ring(0.0, 0.0, h - 0.345, 0.198, 0.190, 0.012, "brass", segs=16)
    b.ring(0.0, 0.0, h - 0.005, 0.138, 0.130, 0.012, "brass", segs=16)
    b.sphere(0.0, 0.0, h - 0.18, 0.042, 0.042, 0.055, "emissive_lamp", u_segs=10, v_segs=7)


def build_coffee_table(b):
    w, d, h = 1.08, 0.56, 0.44
    for sx in (-w * 0.44, w * 0.44):
        for sy in (-d * 0.40, d * 0.40):
            b.cyl(sx, sy, 0.0, 0.018, 0.026, h - 0.04, "wood_walnut", segs=8)
    b.box_z0(0.0, 0.0, 0.14, w - 0.14, d - 0.14, 0.024, "wood_oak", bevel=0.004)
    b.box_z0(0.0, 0.0, h - 0.04, w, d, 0.04, "wood_oak", bevel=0.01)
    b.box_z0(-0.22, 0.02, h, 0.24, 0.18, 0.026, "fabric_navy", bevel=0.003)
    b.box_z0(-0.20, 0.03, h + 0.026, 0.21, 0.16, 0.022, "fabric_terracotta", bevel=0.003, rot=(0.0, 0.0, 0.14))
    b.cyl(0.24, -0.04, h, 0.045, 0.042, 0.09, "porcelain", segs=12)


def build_rug(b):
    w, d = 2.20, 1.50
    b.box_z0(0.0, 0.0, 0.0, w, d, 0.009, "fabric_rug_a", bevel=0.003)
    b.box_z0(0.0, 0.0, 0.007, w - 0.24, d - 0.24, 0.005, "fabric_rug_b")
    b.box_z0(0.0, 0.0, 0.010, w - 0.46, d - 0.46, 0.004, "fabric_rug_a")
    b.box_z0(0.0, 0.0, 0.012, 0.62, 0.42, 0.003, "fabric_cream")


def build_tv(b):
    w, d = 1.35, 0.42
    for sx in (-w * 0.44, w * 0.44):
        for sy in (-d * 0.38, d * 0.38):
            b.cyl(sx, sy, 0.0, 0.018, 0.024, 0.12, "wood_walnut", segs=8)
    b.box_z0(0.0, 0.0, 0.12, w, d, 0.36, "wood_oak", bevel=0.008)
    for k in range(3):
        cx = -w * 0.32 + k * (w * 0.32)
        b.box_z0(cx, d * 0.506, 0.15, w * 0.29, 0.02, 0.30, "wood_walnut", bevel=0.004)
        b.box_z0(cx, d * 0.52, 0.30, 0.08, 0.014, 0.014, "brass")
    b.box_z0(0.0, 0.0, 0.48, 0.40, 0.20, 0.022, "steel_dark", bevel=0.005)
    b.box_z0(0.0, -0.02, 0.50, 0.09, 0.04, 0.12, "steel_dark")
    b.box_z0(0.0, 0.0, 0.58, 1.20, 0.042, 0.66, "steel_dark", bevel=0.008)
    b.box_z0(0.0, 0.022, 0.60, 1.15, 0.01, 0.61, "screen_dark")


def build_dining_table(b):
    w, d, h = 1.65, 0.92, 0.75
    for sx in (-w * 0.44, w * 0.44):
        for sy in (-d * 0.41, d * 0.41):
            b.cyl(sx, sy, 0.0, 0.022, 0.034, h - 0.045, "wood_walnut", segs=8)
    b.box_z0(0.0, 0.0, h - 0.11, w - 0.14, d - 0.14, 0.065, "wood_walnut")
    b.box_z0(0.0, 0.0, h - 0.045, w, d, 0.045, "wood_oak", bevel=0.01)


def build_table(b):
    w, d, h = 0.80, 0.80, 0.75
    b.lathe(0.0, 0.0, 0.0, [(0.26, 0.0), (0.24, 0.03), (0.055, 0.07), (0.038, h - 0.05), (0.14, h - 0.04)], "cast_iron", segs=16)
    b.box_z0(0.0, 0.0, h - 0.04, w, d, 0.04, "wood_oak", bevel=0.012, segs=2)


def build_chair(b):
    w, d, h = 0.46, 0.46, 0.90
    for sx in (-w * 0.42, w * 0.42):
        b.cyl_between((sx, d * 0.42, 0.0), (sx, d * 0.40, 0.43), 0.016, 0.022, "wood_walnut", segs=8)
        b.cyl_between((sx, -d * 0.42, 0.0), (sx, -d * 0.40, 0.44), 0.016, 0.022, "wood_walnut", segs=8)
        b.cyl_between((sx, -d * 0.40, 0.44), (sx, -d * 0.48, h), 0.021, 0.016, "wood_walnut", segs=8)
    b.box_z0(0.0, 0.0, 0.42, w, d, 0.038, "wood_oak", bevel=0.008)
    b.box_z0(0.0, 0.01, 0.455, w - 0.06, d - 0.08, 0.042, "fabric_linen", bevel=0.014, segs=2)
    for k in range(3):
        b.box(0.0, -d * 0.42 - k * 0.018, 0.58 + k * 0.12, w - 0.06, 0.024, 0.068, "wood_oak", bevel=0.005, rot=(-0.12, 0.0, 0.0))


def build_office_chair(b):
    for k in range(5):
        ang = 2.0 * math.pi * k / 5.0
        ca, sa = math.cos(ang), math.sin(ang)
        b.cyl_between((0.0, 0.0, 0.075), (ca * 0.28, sa * 0.28, 0.055), 0.022, 0.016, "steel_dark", segs=6)
        b.cyl(ca * 0.28, sa * 0.28, 0.024, 0.024, 0.024, 0.022, "rubber_black", segs=10, rot=(0.0, math.pi * 0.5, ang), center_z=True)
    b.cyl(0.0, 0.0, 0.07, 0.028, 0.024, 0.39, "chrome", segs=10)
    b.box_z0(0.0, 0.0, 0.45, 0.48, 0.46, 0.075, "fabric_charcoal", bevel=0.025, segs=2)
    b.pipe([(0.0, -0.04, 0.46), (0.0, -0.24, 0.49), (0.0, -0.25, 0.80)], 0.018, "steel_dark", segs=8)
    b.box(0.0, -0.23, 0.78, 0.46, 0.05, 0.48, "mesh_dark", bevel=0.018, segs=2, rot=(-0.10, 0.0, 0.0))
    for sx in (-0.255, 0.255):
        b.pipe([(sx, 0.0, 0.47), (sx, 0.0, 0.65), (sx, 0.14, 0.65), (sx, -0.14, 0.65)], 0.016, "steel_dark", segs=6)


def build_desk(b):
    w, d, h = 1.55, 0.78, 0.75
    b.box_z0(0.0, 0.0, h - 0.038, w, d, 0.038, "wood_oak", bevel=0.008)
    for sy in (-d * 0.42, d * 0.42):
        b.box_z0(-w * 0.46, sy, 0.0, 0.042, 0.042, h - 0.038, "steel_dark")
    b.box_z0(-w * 0.46, 0.0, 0.03, 0.042, d - 0.10, 0.03, "steel_dark")
    b.box_z0(w * 0.5 - 0.23, 0.0, 0.0, 0.42, d - 0.08, h - 0.038, "wood_walnut", bevel=0.006)
    for k in range(3):
        b.box_z0(w * 0.5 - 0.23, d * 0.46 + 0.008, 0.05 + k * 0.215, 0.36, 0.018, 0.19, "wood_oak", bevel=0.004)
        b.box_z0(w * 0.5 - 0.23, d * 0.48, 0.14 + k * 0.215, 0.09, 0.016, 0.014, "aluminum")
    b.box_z0(-0.08, -0.18, h, 0.22, 0.15, 0.016, "steel_dark", bevel=0.004)
    b.box_z0(-0.08, -0.20, h + 0.016, 0.04, 0.03, 0.15, "steel_dark")
    b.box_z0(-0.08, -0.18, h + 0.13, 0.56, 0.028, 0.34, "steel_dark", bevel=0.005)
    b.box_z0(-0.08, -0.164, h + 0.145, 0.53, 0.008, 0.31, "screen_dark")
    b.box_z0(-0.08, 0.10, h, 0.40, 0.13, 0.016, "steel_dark", bevel=0.003)
    b.cyl(-0.56, -0.20, h, 0.07, 0.06, 0.022, "steel_dark", segs=12)
    b.pipe([(-0.56, -0.20, h + 0.02), (-0.60, -0.22, h + 0.26), (-0.48, -0.14, h + 0.38)], 0.009, "brass", segs=6)
    b.cyl(-0.46, -0.12, h + 0.33, 0.065, 0.028, 0.085, "steel_painted_green", segs=12, rot=(0.45, 0.35, 0.0))


def build_school_desk(b):
    w, d, h = 1.20, 0.60, 0.71
    b.box_z0(0.0, 0.0, h - 0.03, w, d, 0.03, "wood_pine", bevel=0.006)
    b.box_z0(0.0, 0.0, h - 0.13, w - 0.12, d - 0.12, 0.09, "steel_light_grey")
    for sx in (-w * 0.46, w * 0.46):
        b.pipe([(sx, -d * 0.42, 0.0), (sx, -d * 0.42, h - 0.03), (sx, d * 0.42, h - 0.03), (sx, d * 0.42, 0.0)], 0.018, "steel_painted_grey", segs=8)
    b.box_z0(0.0, d * 0.5 + 0.22, 0.41, 0.44, 0.38, 0.03, "wood_pine", bevel=0.006)
    b.box_z0(0.0, d * 0.5 + 0.40, 0.58, 0.44, 0.028, 0.18, "wood_pine", bevel=0.005)
    for sx in (-0.18, 0.18):
        b.cyl(sx, d * 0.5 + 0.06, 0.0, 0.013, 0.013, 0.41, "steel_painted_grey", segs=6)
        b.cyl(sx, d * 0.5 + 0.39, 0.0, 0.013, 0.013, 0.75, "steel_painted_grey", segs=6)


def _add_counter(b, w, d, h, doors, upper=False):
    b.box_z0(0.0, -0.04, 0.0, w - 0.04, d - 0.10, 0.10, "wood_painted_dark")
    b.box_z0(0.0, -0.01, 0.10, w, d - 0.04, h - 0.14, "wood_painted_cream", bevel=0.006)
    dw = w / doors
    for k in range(doors):
        dx = -w * 0.5 + (k + 0.5) * dw
        b.box_z0(dx, d * 0.49, 0.14, dw - 0.04, 0.024, h - 0.22, "wood_painted_white", bevel=0.005)
        b.box_z0(dx, d * 0.51, h - 0.20, 0.12, 0.018, 0.016, "steel_brushed")
    b.box_z0(0.0, 0.0, h - 0.042, w + 0.025, d + 0.03, 0.042, "marble_top", bevel=0.006)
    b.box_z0(0.0, -d * 0.5 + 0.012, h, w, 0.024, 0.44, "tile_white")
    sx = 0.16 if doors == 4 else 0.0
    b.box_z0(sx, 0.01, h - 0.005, 0.56, 0.42, 0.012, "steel_brushed", bevel=0.004)
    b.box_z0(sx, 0.01, h + 0.005, 0.48, 0.34, 0.006, "steel_dark")
    b.pipe([(sx, -0.22, h), (sx, -0.22, h + 0.24), (sx, -0.14, h + 0.30), (sx, -0.04, h + 0.26), (sx, -0.02, h + 0.19)], 0.013, "chrome", segs=8)
    if upper:
        b.box_z0(0.0, -d * 0.5 + 0.17, h + 0.56, w, 0.34, 0.72, "wood_painted_cream", bevel=0.006)
        for k in range(doors):
            dx = -w * 0.5 + (k + 0.5) * dw
            b.box_z0(dx, -d * 0.5 + 0.35, h + 0.59, dw - 0.04, 0.022, 0.66, "wood_painted_white", bevel=0.004)


def build_kitchen_counter(b):
    _add_counter(b, 2.40, 0.62, 0.90, 4, upper=True)


def build_kitchen_counter_short(b):
    _add_counter(b, 1.80, 0.62, 0.90, 3, upper=False)


def build_kitchen_island(b):
    w, d, h = 1.80, 0.90, 0.90
    b.box_z0(0.0, 0.0, 0.0, w - 0.08, d - 0.14, 0.10, "wood_painted_dark")
    b.box_z0(0.0, 0.0, 0.10, w - 0.04, d - 0.10, h - 0.145, "wood_painted_slate", bevel=0.008)
    for k in range(3):
        dx = -0.56 + k * 0.56
        b.box_z0(dx, d * 0.45, 0.14, 0.52, 0.022, 0.68, "wood_painted_slate", bevel=0.005)
        b.box_z0(dx, d * 0.47, 0.70, 0.12, 0.018, 0.016, "brass")
    b.box_z0(0.0, 0.0, h - 0.045, w + 0.06, d + 0.08, 0.045, "marble_top", bevel=0.008)


def build_cooker(b):
    w, d, h = 0.62, 0.62, 0.90
    b.box_z0(0.0, 0.0, 0.0, w, d, h, "steel_brushed", bevel=0.01)
    b.box_z0(0.0, d * 0.506, 0.14, w - 0.06, 0.026, 0.58, "steel_brushed", bevel=0.006)
    b.box_z0(0.0, d * 0.520, 0.25, w - 0.16, 0.014, 0.34, "glass_tinted")
    b.pipe([(-0.22, d * 0.52, 0.66), (-0.22, d * 0.555, 0.66), (0.22, d * 0.555, 0.66), (0.22, d * 0.52, 0.66)], 0.012, "chrome", segs=8)
    for k in range(5):
        kx = -0.22 + k * 0.11
        b.cyl(kx, d * 0.515, 0.81, 0.020, 0.018, 0.024, "steel_dark", segs=10, rot=(math.pi * 0.5, 0.0, 0.0), center_z=True)
    b.box_z0(0.0, 0.0, h, w - 0.04, d - 0.04, 0.016, "steel_dark")
    for bx in (-0.14, 0.14):
        for by in (-0.13, 0.13):
            b.cyl(bx, by, h + 0.016, 0.088, 0.082, 0.014, "cast_iron", segs=12)
            b.box_z0(bx, by, h + 0.028, 0.18, 0.014, 0.012, "cast_iron")
            b.box_z0(bx, by, h + 0.028, 0.014, 0.18, 0.012, "cast_iron")
    b.box_z0(0.0, -d * 0.5 + 0.04, h, w, 0.08, 0.18, "steel_brushed", bevel=0.006)


def build_fridge(b):
    w, d, h = 0.72, 0.68, 1.82
    b.box_z0(0.0, -0.02, 0.0, w, d - 0.05, h, "steel_painted_grey", bevel=0.014)
    b.box_z0(0.0, d * 0.5 - 0.02, 0.04, w - 0.02, 0.05, 0.54, "steel_brushed", bevel=0.012)
    b.pipe([(-0.24, d * 0.5 + 0.01, 0.48), (-0.24, d * 0.5 + 0.045, 0.48), (0.24, d * 0.5 + 0.045, 0.48), (0.24, d * 0.5 + 0.01, 0.48)], 0.011, "chrome", segs=8)
    for sx in (-w * 0.25, w * 0.25):
        b.box_z0(sx, d * 0.5 - 0.02, 0.60, w * 0.485, 0.05, h - 0.62, "steel_brushed", bevel=0.012)
        hx = -0.045 if sx < 0 else 0.045
        b.pipe([(hx, d * 0.5 + 0.01, 0.80), (hx, d * 0.5 + 0.045, 0.80), (hx, d * 0.5 + 0.045, 1.32), (hx, d * 0.5 + 0.01, 1.32)], 0.011, "chrome", segs=8)
    b.box_z0(-w * 0.25, d * 0.506, 1.04, 0.18, 0.016, 0.28, "steel_dark", bevel=0.004)
    b.box_z0(-w * 0.25, d * 0.515, 1.24, 0.12, 0.008, 0.05, "emissive_cyan")


def build_kitchen_bin(b):
    w, d, h = 0.36, 0.30, 0.68
    b.box_z0(0.0, 0.0, 0.0, w, d, 0.04, "rubber_black", bevel=0.012)
    b.box_z0(0.0, 0.0, 0.04, w - 0.01, d - 0.01, h - 0.12, "steel_brushed", bevel=0.03, segs=2)
    b.box_z0(0.0, 0.0, h - 0.08, w + 0.01, d + 0.01, 0.04, "steel_dark", bevel=0.01)
    b.sphere(0.0, 0.0, h - 0.045, w * 0.48, d * 0.48, 0.055, "steel_brushed", u_segs=14, v_segs=6, hemi=1)
    b.box_z0(0.0, d * 0.52, 0.025, 0.11, 0.05, 0.02, "rubber_black", bevel=0.004)


def build_pantry(b):
    w, d, h = 1.00, 0.48, 1.95
    b.box_z0(0.0, 0.0, 0.0, w, d, 0.08, "wood_walnut")
    b.box_z0(0.0, -d * 0.5 + 0.015, 0.08, w, 0.03, h - 0.08, "wood_oak")
    for sx in (-w * 0.5 + 0.022, w * 0.5 - 0.022):
        b.box_z0(sx, 0.0, 0.08, 0.044, d, h - 0.08, "wood_oak", bevel=0.004)
    b.box_z0(0.0, 0.0, h - 0.04, w + 0.05, d + 0.04, 0.045, "wood_walnut", bevel=0.008)
    for s in range(5):
        sz = 0.08 + s * 0.365
        b.box_z0(0.0, 0.0, sz, w - 0.06, d - 0.04, 0.028, "wood_pine")
        for k in range(5):
            ix = -0.36 + k * 0.18
            if (s + k) % 2 == 0:
                b.cyl(ix, 0.04, sz + 0.028, 0.048, 0.048, 0.15, "glass_clear", segs=10)
                b.cyl(ix, 0.04, sz + 0.035, 0.040, 0.040, 0.10, "fabric_mustard" if k % 2 == 0 else "terracotta", segs=8)
                b.cyl(ix, 0.04, sz + 0.175, 0.044, 0.044, 0.022, "brass", segs=10)
            else:
                mat = ["plastic_red", "plastic_blue", "plastic_yellow", "plastic_green"][(s + k) % 4]
                b.box_z0(ix, 0.04, sz + 0.028, 0.11, 0.12, 0.20, mat, bevel=0.004)


def build_toilet(b):
    ped = [
        (0.13, 0.0),
        (0.11, 0.08),
        (0.11, 0.22),
        (0.19, 0.34),
        (0.195, 0.40),
        (0.155, 0.40),
        (0.12, 0.26),
        (0.0, 0.24),
    ]
    b.lathe(0.0, 0.10, 0.0, ped, "porcelain", segs=18)
    b.ring(0.0, 0.11, 0.40, 0.195, 0.135, 0.026, "acrylic_white", segs=18)
    b.cyl(0.0, 0.11, 0.425, 0.185, 0.185, 0.022, "acrylic_white", segs=18)
    b.box_z0(0.0, -0.22, 0.34, 0.42, 0.20, 0.46, "porcelain", bevel=0.025, segs=2)
    b.box_z0(0.0, -0.22, 0.80, 0.45, 0.22, 0.032, "porcelain", bevel=0.01)
    b.cyl(0.0, -0.22, 0.832, 0.028, 0.028, 0.012, "chrome", segs=10)


def build_basin(b):
    w, d, h = 0.64, 0.48, 0.86
    b.lathe(0.0, 0.0, 0.0, [(0.15, 0.0), (0.14, 0.04), (0.095, 0.14), (0.085, 0.68), (0.15, 0.74)], "porcelain", segs=14)
    b.box_z0(0.0, 0.0, h - 0.12, w, d, 0.12, "porcelain", bevel=0.025, segs=2)
    b.sphere(0.0, 0.03, h - 0.01, w * 0.36, d * 0.32, 0.06, "steel_light_grey", u_segs=14, v_segs=6, hemi=-1)
    b.pipe([(0.0, -0.16, h), (0.0, -0.16, h + 0.12), (0.0, -0.06, h + 0.14), (0.0, -0.04, h + 0.10)], 0.014, "chrome", segs=8)
    b.box_z0(0.0, -d * 0.5 + 0.02, h + 0.26, w + 0.06, 0.032, 0.74, "wood_oak", bevel=0.006)
    b.box_z0(0.0, -d * 0.5 + 0.038, h + 0.30, w - 0.02, 0.01, 0.66, "mirror")


def build_bathtub(b):
    w, d, h = 1.70, 0.74, 0.56
    b.box_z0(0.0, 0.0, 0.0, w, d, 0.12, "porcelain", bevel=0.025)
    b.box_z0(0.0, -d * 0.5 + 0.05, 0.10, w, 0.10, h - 0.10, "porcelain", bevel=0.02)
    b.box_z0(0.0, d * 0.5 - 0.05, 0.10, w, 0.10, h - 0.10, "porcelain", bevel=0.02)
    b.box_z0(-w * 0.5 + 0.05, 0.0, 0.10, 0.10, d - 0.18, h - 0.10, "porcelain", bevel=0.02)
    b.box_z0(w * 0.5 - 0.05, 0.0, 0.10, 0.10, d - 0.18, h - 0.10, "porcelain", bevel=0.02)
    b.cyl(-w * 0.34, 0.0, 0.12, 0.026, 0.026, 0.008, "chrome", segs=10)
    b.pipe([(-w * 0.5 + 0.06, 0.0, h), (-w * 0.5 + 0.06, 0.0, h + 0.12), (-w * 0.5 + 0.20, 0.0, h + 0.10)], 0.016, "chrome", segs=8)
    for sy in (-0.09, 0.09):
        b.cyl(-w * 0.5 + 0.06, sy, h, 0.02, 0.02, 0.06, "chrome", segs=8)


def build_shower(b):
    w, d, h = 0.92, 0.92, 2.02
    b.box_z0(0.0, 0.0, 0.0, w, d, 0.09, "porcelain", bevel=0.014)
    b.cyl(0.0, 0.0, 0.09, 0.04, 0.04, 0.006, "chrome", segs=10)
    b.box_z0(w * 0.5 - 0.018, 0.0, 0.09, 0.018, d - 0.04, h - 0.10, "glass_clear")
    b.box_z0(0.0, d * 0.5 - 0.018, 0.09, w - 0.04, 0.018, h - 0.10, "glass_clear")
    for sx, sy in ((w * 0.5 - 0.02, -d * 0.5 + 0.02), (w * 0.5 - 0.02, d * 0.5 - 0.02), (-w * 0.5 + 0.02, d * 0.5 - 0.02)):
        b.box_z0(sx, sy, 0.09, 0.036, 0.036, h - 0.09, "chrome")
    b.box_z0(w * 0.5 - 0.02, 0.0, h - 0.02, 0.036, d, 0.032, "chrome")
    b.box_z0(0.0, d * 0.5 - 0.02, h - 0.02, w, 0.036, 0.032, "chrome")
    b.pipe([(-w * 0.5 + 0.06, 0.0, 1.08), (-w * 0.5 + 0.06, 0.0, 1.94), (-w * 0.5 + 0.30, 0.0, 1.94)], 0.014, "chrome", segs=8)
    b.cyl(-w * 0.5 + 0.30, 0.0, 1.88, 0.11, 0.03, 0.05, "chrome", segs=14)
    b.box_z0(-w * 0.5 + 0.05, 0.0, 1.05, 0.05, 0.16, 0.08, "chrome", bevel=0.006)


def build_shop_shelf(b):
    w, d, h = 2.00, 0.50, 2.00
    b.box_z0(0.0, -d * 0.5 + 0.02, 0.0, w, 0.04, h, "steel_painted_white")
    b.box_z0(0.0, 0.0, 0.0, w, d, 0.10, "steel_dark")
    item_mats = ["plastic_red", "plastic_blue", "plastic_yellow", "plastic_green", "plastic_orange", "plastic_white"]
    for r in range(5):
        sz = 0.12 + r * 0.41
        b.box_z0(0.0, 0.0, sz, w, d - 0.02, 0.03, "steel_light_grey")
        b.box_z0(0.0, d * 0.5, sz, w, 0.01, 0.032, "steel_painted_blue")
        for c in range(7):
            cx = -w * 0.42 + c * (w * 0.84 / 6.0)
            mat = item_mats[(r * 3 + c) % len(item_mats)]
            if (r + c) % 2 == 0:
                b.box_z0(cx, 0.06, sz + 0.03, 0.16, 0.14, 0.22, mat, bevel=0.004)
            else:
                b.cyl(cx, 0.06, sz + 0.03, 0.052, 0.048, 0.20, mat, segs=8)


def build_shelving(b):
    w, d, h = 1.80, 0.45, 1.80
    for sx in (-w * 0.5 + 0.02, w * 0.5 - 0.02):
        for sy in (-d * 0.5 + 0.02, d * 0.5 - 0.02):
            b.box_z0(sx, sy, 0.0, 0.038, 0.038, h, "steel_galv")
    for r in range(4):
        sz = 0.12 + r * 0.52
        b.box_z0(0.0, 0.0, sz, w - 0.02, d - 0.02, 0.032, "steel_painted_grey")
    b.box_z0(-0.46, 0.0, 0.152, 0.52, 0.36, 0.30, "plastic_blue", bevel=0.01)
    b.box_z0(0.32, 0.0, 0.152, 0.46, 0.34, 0.28, "wood_pine", bevel=0.006)
    b.box_z0(-0.24, 0.0, 0.672, 0.44, 0.34, 0.28, "plastic_grey", bevel=0.01)
    b.box_z0(0.46, 0.0, 1.192, 0.48, 0.34, 0.30, "plastic_blue", bevel=0.01)


def build_shop_counter(b):
    w, d, h = 1.80, 0.62, 1.00
    b.box_z0(0.0, 0.0, 0.0, w, d, 0.09, "steel_dark")
    b.box_z0(0.0, 0.0, 0.09, w, d, h - 0.13, "wood_oak", bevel=0.01)
    b.box_z0(0.0, d * 0.506, 0.18, w - 0.16, 0.02, 0.66, "wood_painted_cream", bevel=0.005)
    b.box_z0(0.0, 0.0, h - 0.04, w + 0.04, d + 0.04, 0.04, "marble_top", bevel=0.008)
    b.box_z0(-0.28, 0.0, h, 0.40, 0.36, 0.08, "steel_dark", bevel=0.006)
    b.box(-0.28, 0.02, h + 0.20, 0.34, 0.03, 0.24, "steel_dark", bevel=0.005, rot=(-0.38, 0.0, 0.0))
    b.box(-0.28, 0.036, h + 0.20, 0.30, 0.008, 0.20, "emissive_cyan", rot=(-0.38, 0.0, 0.0))
    b.box(0.28, 0.12, h + 0.04, 0.10, 0.16, 0.04, "steel_dark", bevel=0.004, rot=(0.30, 0.0, 0.0))


def build_workbench(b):
    w, d, h = 1.80, 0.60, 0.90
    for sx in (-w * 0.46, w * 0.46):
        for sy in (-d * 0.42, d * 0.42):
            b.box_z0(sx, sy, 0.0, 0.075, 0.075, h - 0.055, "wood_timber")
    b.box_z0(0.0, 0.0, 0.22, w - 0.12, d - 0.12, 0.035, "wood_timber")
    b.box_z0(0.0, 0.0, h - 0.055, w, d, 0.055, "wood_oak", bevel=0.008)
    b.box_z0(0.0, -d * 0.5 + 0.015, h, w, 0.03, 0.65, "wood_walnut")
    b.box_z0(-0.68, d * 0.46, h, 0.16, 0.22, 0.12, "steel_painted_blue", bevel=0.008)
    b.cyl(-0.68, d * 0.58, h + 0.05, 0.012, 0.012, 0.14, "chrome", segs=8, rot=(0.0, math.pi * 0.5, 0.0), center_z=True)
    for k in range(4):
        b.box_z0(-0.50 + k * 0.32, -d * 0.5 + 0.04, h + 0.22, 0.03, 0.02, 0.24, "steel_brushed")


def build_furnace(b):
    w, d, h = 0.60, 0.75, 1.20
    b.box_z0(0.0, 0.0, 0.0, w, d, h, "steel_painted_grey", bevel=0.012)
    b.louver_panel(0.0, d * 0.506, 0.14, w - 0.12, 0.36, 0.02, 6, "steel_light_grey", "steel_dark", facing_y=1)
    b.box_z0(0.0, d * 0.508, 0.60, w - 0.10, 0.018, 0.46, "steel_light_grey", bevel=0.004)
    b.box_z0(0.0, 0.0, h, w - 0.10, d - 0.16, 0.22, "steel_galv")
    b.cyl(0.18, -0.18, h, 0.065, 0.065, 0.36, "steel_galv", segs=12)


def build_water_heater(b):
    r, h = 0.275, 1.50
    b.cyl(0.0, 0.0, 0.0, r + 0.02, r + 0.02, 0.04, "steel_dark", segs=18)
    b.cyl(0.0, 0.0, 0.04, r, r, h - 0.08, "steel_painted_white", segs=18)
    b.cyl(0.0, 0.0, h - 0.04, r, r - 0.02, 0.04, "steel_light_grey", segs=18)
    b.cyl(0.0, 0.0, h, 0.055, 0.055, 0.18, "steel_galv", segs=12)
    for sx in (-0.11, 0.11):
        b.cyl(sx, 0.06, h, 0.015, 0.015, 0.22, "copper", segs=8)
    b.box_z0(0.0, r + 0.008, 0.34, 0.16, 0.05, 0.18, "steel_dark", bevel=0.006)
    b.cyl(0.0, r + 0.036, 0.43, 0.024, 0.024, 0.02, "plastic_red", segs=10, rot=(math.pi * 0.5, 0.0, 0.0), center_z=True)


def build_ceiling_light(b):
    b.cyl(0.0, 0.0, 0.125, 0.155, 0.16, 0.035, "steel_brushed", segs=18)
    b.sphere(0.0, 0.0, 0.125, 0.145, 0.145, 0.125, "emissive_lamp", u_segs=16, v_segs=7, hemi=-1)
    b.cyl(0.0, 0.0, 0.0, 0.026, 0.026, 0.012, "brass", segs=10)


ARCH_BUILDERS = {
    "chimney": build_chimney,
    "condenser": build_condenser,
    "rooftop_unit": build_rooftop_unit,
    "hvac": build_hvac,
    "vent": build_vent,
    "skylight": build_skylight,
    "solar_panel": build_solar_panel,
    "awning": build_awning,
    "canopy": build_canopy,
    "balcony": build_balcony,
    "porch": build_porch,
    "stoop": build_stoop,
    "fire_escape": build_fire_escape,
    "lantern": build_lantern,
    "hose_reel": build_hose_reel,
    "doormat": build_doormat,
    "letterbox": build_letterbox,
    "bay_window": build_bay_window,
    "dormer": build_dormer,
    "cat_flap": build_cat_flap,
}

FURN_BUILDERS = {
    "bed_double": build_bed_double,
    "bed_single": build_bed_single,
    "nightstand": build_nightstand,
    "wardrobe": build_wardrobe,
    "sofa": build_sofa,
    "armchair": build_armchair,
    "bookshelf": build_bookshelf,
    "floor_lamp": build_floor_lamp,
    "coffee_table": build_coffee_table,
    "rug": build_rug,
    "tv": build_tv,
    "dining_table": build_dining_table,
    "table": build_table,
    "chair": build_chair,
    "office_chair": build_office_chair,
    "desk": build_desk,
    "school_desk": build_school_desk,
    "kitchen_counter": build_kitchen_counter,
    "kitchen_counter_short": build_kitchen_counter_short,
    "kitchen_island": build_kitchen_island,
    "cooker": build_cooker,
    "fridge": build_fridge,
    "kitchen_bin": build_kitchen_bin,
    "pantry": build_pantry,
    "toilet": build_toilet,
    "basin": build_basin,
    "bathtub": build_bathtub,
    "shower": build_shower,
    "shop_shelf": build_shop_shelf,
    "shelving": build_shelving,
    "shop_counter": build_shop_counter,
    "workbench": build_workbench,
    "furnace": build_furnace,
    "water_heater": build_water_heater,
    "ceiling_light": build_ceiling_light,
}

if __name__ == "__main__":
    import sys
    only = set(sys.argv[sys.argv.index("--") + 1:]) if "--" in sys.argv else None
    run_registry(ARCH_BUILDERS, ARCH_DIR, no_clamp=("balcony", "fire_escape"), only=only)
    run_registry(FURN_BUILDERS, FURN_DIR, only=only)
