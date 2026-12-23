import math
import os
import sys

SCRIPT_DIR = os.path.dirname(os.path.abspath(__file__))
if SCRIPT_DIR not in sys.path:
    sys.path.insert(0, SCRIPT_DIR)

from kit import run_registry

OUT_DIR = os.path.abspath(os.path.join(SCRIPT_DIR, "..", "..", "assets", "models", "props"))


def _add_insulator(b, x, y, z, scale=1.0):
    prof = [
        (0.016 * scale, 0.0),
        (0.018 * scale, 0.03 * scale),
        (0.052 * scale, 0.045 * scale),
        (0.028 * scale, 0.068 * scale),
        (0.048 * scale, 0.090 * scale),
        (0.025 * scale, 0.112 * scale),
        (0.042 * scale, 0.132 * scale),
        (0.026 * scale, 0.155 * scale),
        (0.0, 0.165 * scale),
    ]
    b.lathe(x, y, z, prof, "ceramic_insulator", segs=10)


def _add_pole_base(b):
    h = 9.6
    b.cyl(0.0, 0.0, 0.0, 0.145, 0.095, h, "wood_weathered", segs=12)
    b.cyl(0.0, 0.0, h - 0.08, 0.102, 0.098, 0.10, "steel_galv", segs=12)
    b.cyl(0.0, 0.0, h + 0.02, 0.098, 0.02, 0.05, "steel_galv", segs=12)
    b.box_z0(0.0, 0.0, h - 0.62, 2.25, 0.11, 0.12, "wood_timber", bevel=0.008)
    b.box_z0(0.0, 0.0, h - 0.63, 0.18, 0.15, 0.14, "steel_galv")
    for s in (-1.0, 1.0):
        b.cyl_between((s * 0.11, 0.0, h - 1.18), (s * 0.78, 0.0, h - 0.60), 0.016, 0.016, "steel_galv", segs=6)
    for ix in (-0.96, 0.0, 0.96):
        b.cyl(ix, 0.0, h - 0.50, 0.014, 0.014, 0.06, "steel_galv", segs=6)
        _add_insulator(b, ix, 0.0, h - 0.45, scale=1.0)
    b.box_z0(0.0, 0.11, h - 1.65, 0.24, 0.08, 0.09, "steel_galv")
    _add_insulator(b, 0.0, 0.16, h - 1.64, scale=0.72)
    for k in range(11):
        side = 1.0 if k % 2 == 0 else -1.0
        sz = 2.6 + k * 0.52
        b.cyl_between((side * 0.10, 0.0, sz), (side * 0.24, 0.0, sz), 0.009, 0.009, "steel_galv", segs=6)
        b.cyl_between((side * 0.24, 0.0, sz), (side * 0.24, 0.0, sz + 0.03), 0.009, 0.009, "steel_galv", segs=6)
    b.cyl(0.145, 0.0, 0.0, 0.028, 0.028, 3.4, "steel_galv", segs=8)
    for cz in (0.6, 1.6, 2.6, 3.3):
        b.ring(0.0, 0.0, cz, 0.148, 0.130, 0.035, "steel_dark", segs=12)


def build_utility_pole(b):
    _add_pole_base(b)


def build_utility_pole_transformer(b):
    _add_pole_base(b)
    h = 9.6
    ty = 0.44
    tz = h - 2.74
    b.box_z0(0.0, 0.19, tz + 0.16, 0.18, 0.24, 0.68, "steel_galv")
    b.ring(0.0, 0.0, tz + 0.24, 0.125, 0.105, 0.05, "steel_galv", segs=12)
    b.ring(0.0, 0.0, tz + 0.72, 0.122, 0.102, 0.05, "steel_galv", segs=12)
    b.cyl(0.0, ty, tz, 0.25, 0.25, 0.96, "steel_painted_grey", segs=12)
    b.cyl(0.0, ty, tz + 0.95, 0.268, 0.265, 0.045, "steel_dark", segs=12)
    b.cyl(0.0, ty, tz - 0.02, 0.262, 0.262, 0.03, "steel_dark", segs=12)
    for k in range(5):
        ang = math.pi * 0.20 + (math.pi * 0.60) * k / 4.0
        for s in (-1.0, 1.0):
            fx = s * math.sin(ang) * 0.275
            fy = ty + math.cos(ang) * 0.275
            b.box_z0(fx, fy, tz + 0.14, 0.018, 0.07, 0.68, "steel_painted_grey", rot=(0.0, 0.0, -s * ang))
    for bx in (-0.10, 0.10):
        _add_insulator(b, bx, ty, tz + 0.99, scale=1.25)
    b.box_z0(0.28, 0.22, tz + 0.92, 0.06, 0.18, 0.05, "steel_galv")
    b.cyl_between((0.28, 0.28, tz + 0.96), (0.32, 0.34, tz + 1.24), 0.018, 0.018, "ceramic_insulator", segs=8)


def build_power_tower(b):
    w, d, h = 6.0, 6.0, 30.0
    levels = [
        (0.0, 3.0),
        (5.2, 2.35),
        (10.5, 1.75),
        (15.8, 1.28),
        (21.0, 0.96),
        (25.5, 0.72),
        (29.0, 0.45),
        (30.0, 0.08),
    ]
    for k in range(4):
        sx = -1.0 if k in (0, 3) else 1.0
        sy = -1.0 if k in (0, 1) else 1.0
        b.box_z0(sx * 3.0, sy * 3.0, 0.0, 0.55, 0.55, 0.45, "concrete")
    for i in range(len(levels) - 1):
        z0, r0 = levels[i]
        z1, r1 = levels[i + 1]
        c0 = [(-r0, -r0, z0), (r0, -r0, z0), (r0, r0, z0), (-r0, r0, z0)]
        c1 = [(-r1, -r1, z1), (r1, -r1, z1), (r1, r1, z1), (-r1, r1, z1)]
        leg_r = 0.11 - i * 0.008
        brace_r = 0.048 - i * 0.003
        for k in range(4):
            kn = (k + 1) % 4
            b.cyl_between(c0[k], c1[k], leg_r, leg_r * 0.92, "steel_galv", segs=4)
            if i < len(levels) - 2:
                b.cyl_between(c1[k], c1[kn], brace_r, brace_r, "steel_galv", segs=4)
                b.cyl_between(c0[k], c1[kn], brace_r * 0.85, brace_r * 0.85, "steel_galv", segs=4)
                b.cyl_between(c0[kn], c1[k], brace_r * 0.85, brace_r * 0.85, "steel_galv", segs=4)
    arms = [(18.6, 5.2, 1.15), (23.2, 4.6, 0.95), (27.2, 3.6, 0.72)]
    for az, span, half_r in arms:
        b.cyl_between((-span, 0.0, az), (span, 0.0, az), 0.09, 0.09, "steel_galv", segs=4)
        for s in (-1.0, 1.0):
            b.cyl_between((s * span, 0.0, az), (s * half_r, -half_r * 0.8, az + 1.25), 0.055, 0.055, "steel_galv", segs=4)
            b.cyl_between((s * span, 0.0, az), (s * half_r, half_r * 0.8, az + 1.25), 0.055, 0.055, "steel_galv", segs=4)
            b.cyl_between((s * span, 0.0, az), (s * half_r, -half_r * 0.8, az - 0.35), 0.05, 0.05, "steel_galv", segs=4)
            b.cyl_between((s * span, 0.0, az), (s * half_r, half_r * 0.8, az - 0.35), 0.05, 0.05, "steel_galv", segs=4)
            ins_x = s * (span - 0.15)
            b.cyl(ins_x, 0.0, az - 1.35, 0.08, 0.08, 1.35, "ceramic_insulator", segs=8)
            for dk in range(5):
                b.cyl(ins_x, 0.0, az - 0.28 - dk * 0.22, 0.14, 0.14, 0.05, "ceramic_insulator", segs=8)


def build_telecom_mast(b):
    h = 16.0
    b.box_z0(0.0, 0.0, 0.0, 2.2, 2.0, 0.24, "concrete")
    b.cyl(0.0, 0.0, 0.24, 0.42, 0.38, 0.18, "steel_dark", segs=12)
    b.cyl(0.0, 0.0, 0.42, 0.34, 0.16, h - 0.42, "steel_galv", segs=14)
    b.cyl(0.0, 0.0, h, 0.17, 0.02, 0.85, "steel_galv", segs=8)
    b.box_z0(0.75, 0.25, 0.24, 0.62, 0.56, 1.48, "steel_light_grey", bevel=0.015)
    b.louver_panel(0.75, 0.53, 0.42, 0.46, 0.44, 0.03, 5, "steel_painted_grey", "steel_dark", facing_y=1)
    b.box_z0(0.28, 0.0, 0.24, 0.12, 0.16, h - 2.6, "steel_dark")
    for kz in (12.8, 14.6):
        b.ring(0.0, 0.0, kz, 0.52, 0.46, 0.08, "steel_galv", segs=12)
        for k in range(3):
            ang = math.radians(k * 120.0 + 30.0)
            ca, sa = math.cos(ang), math.sin(ang)
            b.cyl_between((0.0, 0.0, kz + 0.04), (ca * 0.55, sa * 0.55, kz + 0.04), 0.024, 0.024, "steel_galv", segs=6)
    for k in range(3):
        ang = math.radians(k * 120.0 + 30.0)
        ca, sa = math.cos(ang), math.sin(ang)
        b.box(ca * 0.62, sa * 0.62, 13.7, 0.26, 0.14, 2.2, "plastic_white", bevel=0.012, rot=(0.0, 0.0, ang + math.pi * 0.5))
    b.cyl_between((0.0, 0.0, 10.6), (0.58, 0.0, 10.6), 0.032, 0.032, "steel_galv", segs=8)
    b.cyl(0.62, 0.0, 10.6, 0.44, 0.44, 0.22, "steel_light_grey", segs=16, rot=(0.0, math.pi * 0.5, 0.0), center_z=True)
    b.cyl(0.75, 0.0, 10.6, 0.43, 0.40, 0.06, "plastic_white", segs=16, rot=(0.0, math.pi * 0.5, 0.0), center_z=True)


def build_cabinet(b):
    w, d, h = 0.80, 0.40, 1.20
    b.box_z0(0.0, 0.0, 0.0, w + 0.08, d + 0.08, 0.12, "concrete", bevel=0.01)
    b.box_z0(0.0, 0.0, 0.12, w, d, h - 0.20, "steel_painted_grey", bevel=0.012)
    pts = [(-d * 0.54, 0.0), (d * 0.54, 0.0), (d * 0.54, 0.045), (-d * 0.54, 0.095)]
    b.extrude_yz(0.0, 0.0, h - 0.085, pts, w + 0.05, "steel_dark")
    for sx in (-1.0, 1.0):
        dx = sx * (w * 0.24)
        b.box_z0(dx, d * 0.50 + 0.008, 0.17, w * 0.44, 0.022, h - 0.30, "steel_light_grey", bevel=0.005)
        b.louver_panel(dx, d * 0.518, 0.24, w * 0.32, 0.24, 0.018, 5, "steel_painted_grey", "steel_dark", facing_y=1)
        b.box_z0(sx * (w * 0.46), d * 0.51, 0.28, 0.018, 0.02, 0.06, "steel_dark")
        b.box_z0(sx * (w * 0.46), d * 0.51, 0.92, 0.018, 0.02, 0.06, "steel_dark")
    b.box_z0(0.04, d * 0.528, 0.64, 0.024, 0.028, 0.11, "chrome", bevel=0.004)
    b.hazard_triangle(-0.18, d * 0.522, 0.78, 0.16, facing_y=1)


def build_transformer(b):
    w, d, h = 1.80, 1.60, 1.50
    b.box_z0(0.0, 0.0, 0.0, w + 0.20, d + 0.20, 0.12, "concrete", bevel=0.012)
    b.box_z0(0.0, 0.0, 0.12, w, d, h - 0.22, "steel_painted_green", bevel=0.016)
    pts = [(-d * 0.55, 0.0), (d * 0.55, 0.0), (d * 0.52, 0.08), (0.0, 0.15), (-d * 0.52, 0.08)]
    b.extrude_yz(0.0, 0.0, h - 0.10, pts, w + 0.16, "steel_dark")
    for sx in (-1.0, 1.0):
        b.box_z0(sx * 0.44, d * 0.505, 0.18, 0.80, 0.028, h - 0.34, "steel_painted_green", bevel=0.006)
        b.louver_panel(sx * 0.44, d * 0.52, 0.26, 0.58, 0.36, 0.024, 6, "steel_painted_grey", "steel_dark", facing_y=1)
        b.box_z0(sx * 0.08, d * 0.53, 0.76, 0.03, 0.04, 0.14, "chrome", bevel=0.005)
    for k in range(7):
        fy = -0.54 + k * 0.18
        for sx in (-1.0, 1.0):
            b.box_z0(sx * (w * 0.5 + 0.045), fy, 0.24, 0.09, 0.024, h - 0.44, "steel_dark")
    b.hazard_triangle(-0.44, d * 0.522, 0.94, 0.24, facing_y=1)


def build_ev_charger(b):
    w, d, h = 0.50, 0.30, 1.50
    b.box_z0(0.0, 0.0, 0.0, w + 0.08, d + 0.08, 0.08, "concrete", bevel=0.01)
    b.box_z0(0.0, 0.0, 0.08, w, d, h - 0.12, "steel_painted_white", bevel=0.025, segs=2)
    b.box_z0(0.0, 0.0, h - 0.06, w - 0.02, d - 0.02, 0.06, "steel_dark", bevel=0.015)
    b.box_z0(0.0, d * 0.50, h - 0.24, w * 0.76, 0.018, 0.045, "emissive_cyan")
    b.box_z0(0.0, d * 0.50, 0.88, w * 0.66, 0.016, 0.30, "screen_dark", bevel=0.004)
    b.box_z0(0.0, d * 0.50, 0.72, w * 0.42, 0.014, 0.09, "steel_dark")
    b.box_z0(w * 0.51, 0.0, 0.86, 0.06, 0.09, 0.16, "steel_dark", bevel=0.008)
    b.pipe(
        [(w * 0.53, 0.0, 0.88), (w * 0.64, 0.04, 0.64), (w * 0.60, -0.02, 0.36), (w * 0.52, 0.0, 0.44)],
        0.018,
        "rubber_black",
        segs=8,
    )


def build_charging_station(b):
    w, d, h = 0.38, 0.26, 1.35
    b.box_z0(0.0, 0.0, 0.0, w + 0.06, d + 0.06, 0.08, "concrete", bevel=0.008)
    b.box_z0(0.0, 0.0, 0.08, w, d, h - 0.14, "steel_dark", bevel=0.02, segs=2)
    b.box_z0(0.0, 0.0, h - 0.06, w + 0.02, d + 0.02, 0.06, "aluminum", bevel=0.01)
    b.box_z0(0.0, d * 0.50, h * 0.84, w * 0.68, 0.016, 0.04, "emissive_green")
    b.box_z0(0.0, d * 0.50, h * 0.56, w * 0.62, 0.015, 0.24, "screen_dark")
    b.cyl(w * 0.51, 0.0, 0.76, 0.038, 0.038, 0.05, "steel_painted_blue", segs=10, rot=(0.0, math.pi * 0.5, 0.0), center_z=True)


def build_meter_box(b):
    w, d, h = 0.40, 0.20, 0.60
    b.box_z0(0.0, d * 0.5, 0.0, w + 0.04, d, 0.05, "steel_dark", bevel=0.005)
    b.box_z0(0.0, d * 0.5, 0.05, w, d, h - 0.09, "steel_light_grey", bevel=0.01)
    pts = [(0.0, 0.0), (d + 0.025, 0.0), (d + 0.025, 0.028), (0.0, 0.055)]
    b.extrude_yz(0.0, 0.0, h - 0.045, pts, w + 0.03, "steel_painted_grey")
    b.box_z0(0.0, d + 0.006, 0.09, w - 0.06, 0.016, h - 0.17, "steel_painted_white", bevel=0.004)
    b.ring(0.0, d + 0.015, h * 0.62, 0.072, 0.054, 0.018, "steel_dark", segs=14, rot=(math.pi * 0.5, 0.0, 0.0))
    b.cyl(0.0, d + 0.012, h * 0.62, 0.054, 0.054, 0.012, "glass_tinted", segs=14, rot=(math.pi * 0.5, 0.0, 0.0))
    b.box_z0(w * 0.34, d + 0.016, h * 0.34, 0.022, 0.018, 0.06, "chrome")
    b.cyl(0.0, d * 0.45, -0.001, 0.02, 0.02, 0.06, "steel_galv", segs=8)


def build_street_lamp(b):
    h = 8.0
    prof_base = [
        (0.155, 0.0),
        (0.155, 0.06),
        (0.132, 0.14),
        (0.115, 0.18),
        (0.112, 0.85),
        (0.088, 1.05),
        (0.078, 1.12),
    ]
    b.lathe(0.0, 0.0, 0.0, prof_base, "steel_dark", segs=12)
    b.box_z0(0.0, -0.106, 0.28, 0.09, 0.022, 0.36, "cast_iron", bevel=0.004)
    b.cyl(0.0, 0.0, 1.12, 0.078, 0.044, h - 1.38, "steel_painted_grey", segs=12)
    b.cyl(0.0, 0.0, h - 0.34, 0.056, 0.056, 0.12, "steel_dark", segs=12)
    b.sphere(0.0, 0.0, h - 0.22, 0.046, 0.046, 0.046, "steel_dark", u_segs=10, v_segs=6, hemi=1)
    arm_pts = [
        (0.0, 0.0, h - 0.28),
        (0.0, 0.26, h - 0.06),
        (0.0, 0.62, h + 0.07),
        (0.0, 1.02, h + 0.10),
        (0.0, 1.32, h + 0.06),
    ]
    b.pipe(arm_pts, 0.028, "steel_painted_grey", segs=10, r_end=0.022)
    b.sphere(0.0, 1.48, h + 0.05, 0.15, 0.32, 0.075, "steel_painted_grey", u_segs=12, v_segs=6, hemi=1)
    b.box_z0(0.0, 1.48, h - 0.01, 0.26, 0.56, 0.06, "steel_dark", bevel=0.015)
    b.box_z0(0.0, 1.50, h - 0.026, 0.20, 0.42, 0.022, "emissive_lamp", bevel=0.005)


def build_street_lamp_post_top(b):
    h = 4.6
    prof = [
        (0.18, 0.0),
        (0.18, 0.10),
        (0.145, 0.16),
        (0.125, 0.72),
        (0.140, 0.78),
        (0.088, 0.96),
        (0.052, h - 0.45),
        (0.076, h - 0.38),
        (0.062, h - 0.30),
        (0.11, h - 0.18),
        (0.09, h - 0.14),
    ]
    b.lathe(0.0, 0.0, 0.0, prof, "cast_iron", segs=10)
    b.cyl(0.0, 0.0, h - 0.14, 0.115, 0.195, 0.40, "emissive_lamp", segs=6)
    for k in range(6):
        ang = 2.0 * math.pi * k / 6.0
        ca, sa = math.cos(ang), math.sin(ang)
        b.cyl_between((ca * 0.12, sa * 0.12, h - 0.14), (ca * 0.20, sa * 0.20, h + 0.26), 0.012, 0.012, "cast_iron", segs=6)
    cap_prof = [
        (0.24, h + 0.25),
        (0.22, h + 0.29),
        (0.08, h + 0.43),
        (0.032, h + 0.48),
        (0.042, h + 0.52),
        (0.012, h + 0.62),
        (0.0, h + 0.65),
    ]
    b.lathe(0.0, 0.0, 0.0, cap_prof, "cast_iron", segs=6)


def build_street_lamp_gas(b):
    h = 4.2
    prof = [
        (0.17, 0.0),
        (0.17, 0.08),
        (0.135, 0.18),
        (0.115, 0.68),
        (0.078, 0.88),
        (0.046, h - 0.50),
        (0.068, h - 0.44),
        (0.052, h - 0.36),
    ]
    b.lathe(0.0, 0.0, 0.0, prof, "cast_iron", segs=12)
    b.cyl_between((-0.34, 0.0, h - 0.42), (0.34, 0.0, h - 0.42), 0.016, 0.016, "cast_iron", segs=8)
    for sx in (-0.34, 0.34):
        b.sphere(sx, 0.0, h - 0.42, 0.026, 0.026, 0.026, "brass", u_segs=8, v_segs=6)
    b.cyl(0.0, 0.0, h - 0.36, 0.06, 0.11, 0.22, "cast_iron", segs=8)
    b.cyl(0.0, 0.0, h - 0.14, 0.12, 0.19, 0.42, "emissive_lamp", segs=4, rot=(0.0, 0.0, math.pi * 0.25))
    for k in range(4):
        ang = math.pi * 0.25 + math.pi * 0.5 * k
        ca, sa = math.cos(ang), math.sin(ang)
        b.cyl_between((ca * 0.125, sa * 0.125, h - 0.14), (ca * 0.195, sa * 0.195, h + 0.28), 0.013, 0.013, "cast_iron", segs=6)
    b.lathe(0.0, 0.0, 0.0, [(0.23, h + 0.28), (0.07, h + 0.46), (0.03, h + 0.56), (0.0, h + 0.60)], "cast_iron", segs=4, rot=(0.0, 0.0, math.pi * 0.25))


def _add_signal_head(b, cx, cy, z0):
    b.box_z0(cx, cy, z0, 0.34, 0.24, 1.04, "steel_dark", bevel=0.014)
    b.box_z0(cx, cy - 0.08, z0 - 0.03, 0.40, 0.02, 1.10, "sign_black")
    lenses = [(0.82, "emissive_red"), (0.52, "emissive_amber"), (0.22, "emissive_green")]
    for lz, mat in lenses:
        b.cyl(cx, cy + 0.125, z0 + lz, 0.105, 0.105, 0.024, mat, segs=14, rot=(math.pi * 0.5, 0.0, 0.0))
        b.box_z0(cx, cy + 0.21, z0 + lz + 0.10, 0.25, 0.18, 0.02, "steel_dark")
        for sx in (-0.125, 0.125):
            b.box_z0(cx + sx, cy + 0.19, z0 + lz - 0.02, 0.018, 0.14, 0.13, "steel_dark")


def build_traffic_signal(b):
    h = 4.0
    b.cyl(0.0, 0.0, 0.0, 0.12, 0.105, 0.35, "steel_dark", segs=12)
    b.cyl(0.0, 0.0, 0.35, 0.072, 0.064, h - 0.35, "steel_painted_grey", segs=12)
    b.cyl(0.0, 0.0, h, 0.068, 0.04, 0.05, "steel_dark", segs=12)
    b.box_z0(0.0, 0.08, h - 0.58, 0.08, 0.16, 0.14, "steel_dark")
    _add_signal_head(b, 0.0, 0.18, h - 1.06)
    b.box_z0(0.0, 0.14, 2.20, 0.28, 0.20, 0.34, "steel_dark", bevel=0.01)
    b.box_z0(0.0, 0.245, 2.25, 0.20, 0.016, 0.22, "screen_dark")
    b.box_z0(0.0, 0.254, 2.30, 0.09, 0.008, 0.12, "emissive_white")
    b.box_z0(0.0, -0.09, 1.10, 0.09, 0.06, 0.16, "steel_painted_yellow", bevel=0.008)
    b.cyl(0.0, -0.125, 1.18, 0.022, 0.022, 0.02, "chrome", segs=10, rot=(math.pi * 0.5, 0.0, 0.0))


def build_traffic_signal_mast(b):
    h = 6.0
    arm = 5.0
    b.cyl(0.0, 0.0, 0.0, 0.20, 0.18, 0.32, "concrete", segs=12)
    b.cyl(0.0, 0.0, 0.32, 0.145, 0.11, h - 0.32, "steel_galv", segs=12)
    b.cyl_between((0.0, 0.0, h - 0.25), (0.0, arm, h - 0.10), 0.105, 0.062, "steel_galv", segs=10)
    b.cyl_between((0.0, 0.10, h - 0.85), (0.0, 1.15, h - 0.20), 0.042, 0.042, "steel_galv", segs=8)
    for ay in (2.6, 4.5):
        b.cyl(0.0, ay, h - 0.36, 0.028, 0.028, 0.28, "steel_dark", segs=8)
        _add_signal_head(b, 0.0, ay, h - 1.38)
    b.box_z0(0.0, 1.45, h - 0.55, 0.04, 1.15, 0.28, "sign_green", bevel=0.006)
    b.box_z0(0.022, 1.45, h - 0.52, 0.006, 1.08, 0.22, "sign_white")
    b.box_z0(0.026, 1.45, h - 0.50, 0.006, 1.02, 0.18, "sign_green")
    _add_word_x(b, "MAIN ST", 0.030, 1.45, h - 0.46, 0.075, 0.105, 0.024, mat="sign_white")
    _add_signal_head(b, 0.0, 0.24, 3.15)


def build_manhole(b):
    r = 0.37
    b.ring(0.0, 0.0, 0.0, r, r - 0.055, 0.018, "cast_iron", segs=24)
    b.cyl(0.0, 0.0, 0.002, r - 0.052, r - 0.052, 0.016, "rust_iron", segs=24)
    b.ring(0.0, 0.0, 0.016, r - 0.09, r - 0.115, 0.006, "cast_iron", segs=20)
    b.ring(0.0, 0.0, 0.016, r - 0.20, r - 0.225, 0.006, "cast_iron", segs=16)
    for k in range(8):
        ang = math.pi * k / 4.0
        b.box_z0(math.cos(ang) * 0.21, math.sin(ang) * 0.21, 0.016, 0.14, 0.018, 0.006, "cast_iron", rot=(0.0, 0.0, ang))
    for sx in (-0.18, 0.18):
        b.box_z0(sx, 0.0, 0.017, 0.055, 0.022, 0.005, "cavity_dark")


def build_grate_inlet(b):
    w, d = 0.84, 0.32
    b.box_z0(0.0, 0.0, 0.0, w, d, 0.035, "cavity_dark")
    for side in (-1, 1):
        b.box_z0(0.0, side * (d - 0.034) * 0.5, 0.022, w, 0.034, 0.016, "cast_iron", bevel=0.002)
        b.box_z0(side * (w - 0.036) * 0.5, 0.0, 0.022, 0.036, d - 0.068, 0.016, "cast_iron", bevel=0.002)
    for i in range(-5, 6):
        b.box_z0(i * .066, 0.0, .022, .030, d - .068, .015, "worn_iron", bevel=.0025)
    b.box_z0(0.0, 0.0, .022, w - .072, .016, .014, "cast_iron")
    for x, length in ((-.31, .115), (-.088, .234), (.18, .14), (.288, .038)):
        b.box_z0(x, .144, .037, length, .009, .002, "worn_iron")


def build_storm_inlet(b):
    build_grate_inlet(b)
    b.box_z0(0.0, -0.18, 0.03, 0.89, 0.08, 0.096, "cavity_dark")
    concrete = b.mat_idx("concrete")
    dark = b.mat_idx("concrete_dark")
    previous = None
    for x, chip in ((-.54, .009), (-.51, .002), (-.39, 0), (-.365, .011), (-.331, .016),
                    (-.317, .004), (-.30, 0), (.075, 0), (.091, .009), (.113, 0),
                    (.373, 0), (.410, .017), (.439, .01), (.45, 0), (.524, 0), (.54, .008)):
        profile = [(-.316, .124), (-.126, .124), (-.12, .13), (-.12, .167-chip),
                   (-.127-chip, .174), (-.308, .174), (-.316, .166)]
        row = [b.bm.verts.new((x, y, z)) for y, z in profile]
        if previous is None:
            b.bm.faces.new(row[::-1]).material_index = concrete
        else:
            for i in range(len(row)):
                face = b.bm.faces.new((previous[i-1], previous[i], row[i], row[i-1]))
                face.material_index = dark if i in (1, 2) or (i == 4 and chip > .007) else concrete
        previous = row
    b.bm.faces.new(previous).material_index = concrete
    for side in (-1, 1):
        b.box_z0(side * 0.48, -0.214, 0.0, 0.094, 0.18, 0.126, "concrete", bevel=0.005)
        b.box_z0(side * .48, -.213, .028, .096, .184, .032, "concrete_dark", bevel=.004)
        streaks = (.036, .016, .049, .025) if side < 0 else (.022, .041, .014)
        for i, height in enumerate(streaks):
            x = side*(.448+.021*i)
            b.prism(x, -.123, .056, [(-.009, 0), (.008, 0), (.004, height), (-.006, height*.71)],
                    .003, "concrete_dark", rot=(math.pi/2, 0, 0))
        edge = [(.418, -.134), (.529, -.134), (.509, -.095), (.487, -.072),
                (.495, -.038), (.466, .021), (.464, .074), (.429, .163), (.418, .14)]
        if side > 0:
            edge = [(.418, -.134), (.491, -.134), (.455, -.088), (.449, -.014),
                    (.438, -.032), (.418, .051)]
        b.prism(0, 0, .032, [(side*x, y) for x, y in edge], .004, "wet_silt")
    for x, y, yaw, length in ((-.39, .12, .34, .105), (-.305, .14, -2.67, .088),
                              (-.361, .094, 1.08, .101), (.25, -.082, -.72, .084)):
        b.leaf_blade(x, y, .038, yaw, .20, length, .057, .18, .17, "leaf_litter", ruffle=.19)
    b.cyl_between((-.40, .11, .041), (-.20, .174, .047), .005, .002, "twig", segs=5)
    b.cyl_between((-.285, .146, .045), (-.234, .115, .041), .003, .001, "twig", segs=5)


def build_culvert_end(b):
    w, d, h = 2.0, 0.6, 0.85
    b.box_z0(0.0, -0.10, 0.0, w, 0.28, h, "concrete", bevel=0.018)
    b.box_z0(0.0, -0.10, h, w + 0.10, 0.34, 0.07, "stone_light", bevel=0.012)
    b.box_z0(0.0, 0.18, 0.0, w + 0.12, 0.52, 0.06, "concrete_dark")
    wing = [(0.0, 0.0), (0.48, 0.0), (0.48, 0.22), (0.0, h * 0.78)]
    for sx in (-1.0, 1.0):
        b.extrude_yz(sx * (w * 0.5 - 0.10), 0.02, 0.0, wing, 0.20, "concrete")
    pr = 0.29
    pz = 0.34
    b.ring(0.0, 0.04, pz, pr + 0.055, pr, 0.16, "concrete", segs=18, rot=(math.pi * 0.5, 0.0, 0.0))
    b.cyl(0.0, -0.02, pz, pr, pr, 0.12, "cavity_dark", segs=18, rot=(math.pi * 0.5, 0.0, 0.0))
    rocks = [(-0.62, 0.36, 0.12), (-0.36, 0.44, 0.10), (0.40, 0.42, 0.11), (0.64, 0.34, 0.13), (0.04, 0.48, 0.09)]
    for rx, ry, rr in rocks:
        b.sphere(rx, ry, rr * 0.55, rr, rr * 0.85, rr * 0.6, "stone_dark", u_segs=7, v_segs=5)


def build_fire_hydrant(b):
    prof = [
        (0.165, 0.0),
        (0.165, 0.05),
        (0.135, 0.08),
        (0.118, 0.12),
        (0.112, 0.54),
        (0.145, 0.57),
        (0.145, 0.62),
        (0.116, 0.64),
        (0.108, 0.71),
        (0.075, 0.76),
        (0.036, 0.78),
        (0.036, 0.82),
        (0.0, 0.825),
    ]
    b.lathe(0.0, 0.0, 0.0, prof, "steel_painted_red", segs=16)
    for k in range(8):
        ang = 2.0 * math.pi * k / 8.0
        b.cyl(math.cos(ang) * 0.142, math.sin(ang) * 0.142, 0.048, 0.011, 0.011, 0.018, "steel_dark", segs=6)
    for sx in (-1.0, 1.0):
        b.cyl(sx * 0.15, 0.0, 0.48, 0.048, 0.044, 0.10, "steel_painted_red", segs=10, rot=(0.0, math.pi * 0.5, 0.0), center_z=True)
        b.cyl(sx * 0.20, 0.0, 0.48, 0.054, 0.050, 0.032, "brass", segs=6, rot=(0.0, math.pi * 0.5, 0.0), center_z=True)
    b.cyl(0.0, 0.14, 0.40, 0.072, 0.068, 0.12, "steel_painted_red", segs=12, rot=(math.pi * 0.5, 0.0, 0.0), center_z=True)
    b.cyl(0.0, 0.21, 0.40, 0.078, 0.074, 0.034, "brass", segs=6, rot=(math.pi * 0.5, 0.0, 0.0), center_z=True)
    b.cyl(0.0, 0.0, 0.78, 0.038, 0.034, 0.045, "brass", segs=5)
    b.pipe([(0.0, 0.22, 0.37), (0.04, 0.18, 0.26), (0.08, 0.11, 0.32)], 0.006, "steel_galv", segs=5)


def build_bench(b):
    w, d, h = 1.80, 0.60, 0.85
    for sx in (-w * 0.5 + 0.16, w * 0.5 - 0.16):
        b.pipe([(sx, 0.24, 0.0), (sx, 0.22, 0.42), (sx, 0.20, 0.62), (sx, -0.18, 0.62), (sx, -0.22, 0.42)], 0.022, "cast_iron", segs=8)
        b.pipe([(sx, -0.24, 0.0), (sx, -0.20, 0.42), (sx, -0.27, 0.84)], 0.022, "cast_iron", segs=8)
        b.cyl_between((sx, -0.20, 0.22), (sx, 0.22, 0.22), 0.015, 0.015, "cast_iron", segs=6)
    b.cyl_between((-w * 0.5 + 0.16, 0.0, 0.24), (w * 0.5 - 0.16, 0.0, 0.24), 0.014, 0.014, "cast_iron", segs=6)
    for k in range(4):
        sy = -0.14 + k * 0.125
        sz = 0.425 + (0.015 if k == 3 else 0.0)
        b.box_z0(0.0, sy, sz, w, 0.095, 0.032, "wood_oak", bevel=0.006)
    for k in range(3):
        sz = 0.54 + k * 0.115
        sy = -0.21 - k * 0.022
        b.box(0.0, sy, sz, w, 0.030, 0.092, "wood_oak", bevel=0.006, rot=(-0.18, 0.0, 0.0))


def build_picnic_table(b):
    w, d, h = 1.80, 1.60, 0.76
    for sx in (-w * 0.38, w * 0.38):
        b.cyl_between((sx, -0.58, 0.0), (sx, -0.22, h - 0.04), 0.042, 0.042, "wood_timber", segs=4)
        b.cyl_between((sx, 0.58, 0.0), (sx, 0.22, h - 0.04), 0.042, 0.042, "wood_timber", segs=4)
        b.box_z0(sx, 0.0, 0.37, 0.055, d - 0.12, 0.075, "wood_timber", bevel=0.006)
        b.box_z0(sx, 0.0, h - 0.10, 0.055, 0.72, 0.06, "wood_timber")
    b.cyl_between((-w * 0.38, 0.0, 0.39), (w * 0.38, 0.0, 0.39), 0.035, 0.035, "wood_timber", segs=4)
    for k in range(5):
        sy = -0.30 + k * 0.15
        b.box_z0(0.0, sy, h - 0.045, w, 0.132, 0.045, "wood_oak", bevel=0.006)
    for side in (-1.0, 1.0):
        for k in range(2):
            sy = side * (0.56 + k * 0.14)
            b.box_z0(0.0, sy, 0.44, w, 0.125, 0.04, "wood_oak", bevel=0.006)


def build_cafe_table(b):
    b.lathe(0.0, 0.0, 0.0, [(0.26, 0.0), (0.24, 0.03), (0.06, 0.08), (0.042, 0.70), (0.14, 0.72)], "cast_iron", segs=16)
    b.cyl(0.0, 0.0, 0.715, 0.38, 0.38, 0.035, "wood_oak", segs=20)
    b.ring(0.0, 0.0, 0.713, 0.386, 0.375, 0.038, "brass", segs=20)
    for sx in (-0.60, 0.60):
        facing = -1.0 if sx > 0 else 1.0
        for lx in (-0.16, 0.16):
            for ly in (-0.16, 0.16):
                b.cyl_between((sx + lx * 1.08, ly * 1.08, 0.0), (sx + lx, ly, 0.44), 0.013, 0.013, "cast_iron", segs=6)
        b.cyl(sx, 0.0, 0.435, 0.21, 0.21, 0.028, "wood_walnut", segs=14)
        bx = sx - facing * 0.18
        b.pipe([(bx, -0.16, 0.44), (bx - facing * 0.03, -0.15, 0.80), (bx - facing * 0.04, 0.0, 0.84), (bx - facing * 0.03, 0.15, 0.80), (bx, 0.16, 0.44)], 0.013, "cast_iron", segs=6)
        b.box(bx - facing * 0.02, 0.0, 0.74, 0.024, 0.30, 0.09, "wood_walnut", bevel=0.005)


def build_bus_stop_flag(b):
    b.cyl(0, 0, 0, 0.048, 0.039, 2.70, "steel_galv", segs=14)
    b.cyl(0, 0, 0, 0.084, 0.066, 0.22, "steel_dark", segs=12)
    b.cyl(0, 0, 2.68, 0.046, 0.028, 0.043, "steel_dark", segs=12)
    for z in (1.08, 1.62, 2.27, 2.58):
        b.cyl(0, 0, z, 0.052, 0.052, 0.03, "steel_dark", segs=12)
    b.box_z0(0, 0, 2.17, 0.068, 0.54, 0.52, "steel_painted_blue", bevel=0.018)
    for side in (-1, 1):
        b.box_z0(side * 0.036, 0, 2.20, 0.008, 0.48, 0.46, "sign_blue")
        b.box_z0(side * 0.042, 0, 2.305, 0.008, 0.305, 0.25, "sign_white", bevel=0.004)
        b.box_z0(side * 0.048, 0, 2.404, 0.006, 0.262, 0.107, "sign_blue")
        for y in (-0.10, 0.10):
            b.box_z0(side * 0.042, y, 2.273, 0.007, 0.047, 0.045, "sign_white")
            b.cyl(side * 0.048, y, 2.355, 0.019, 0.019, 0.007, "sign_blue", segs=10, rot=(0, math.pi / 2, 0), center_z=True)
    b.box_z0(0, -0.075, 1.02, 0.295, 0.075, 0.64, "steel_dark", bevel=0.008)
    b.box_z0(0, -0.114, 1.04, 0.26, 0.01, 0.60, "sign_white")
    for row in range(15):
        w = 0.225 if row % 5 == 0 else 0.16 + (row % 4) * 0.017
        b.box_z0((w - 0.225) / 2, -0.121, 1.595 - row * 0.037, w, 0.005, 0.025 if row % 5 == 0 else 0.007, "sign_blue" if row % 5 == 0 else "steel_painted_grey")


def build_bus_stop(b):
    w, d, h = 4.0, 1.60, 2.55
    for px in (-1.92, -0.64, 0.64, 1.92):
        b.cyl(px, -0.72, 0.0, 0.042, 0.042, 2.38, "steel_dark", segs=10)
    for px in (-1.92, 1.92):
        b.cyl(px, 0.62, 0.0, 0.040, 0.040, 2.34, "steel_dark", segs=10)
        b.cyl_between((px, -0.72, 2.38), (px, 0.72, 2.34), 0.038, 0.038, "steel_dark", segs=8)
    roof_pts = [(-0.88, 0.0), (0.88, -0.04), (0.86, 0.06), (0.0, 0.20), (-0.86, 0.08)]
    b.extrude_yz(0.0, 0.0, 2.34, roof_pts, w + 0.18, "aluminum")
    b.box_z0(0.0, -0.72, 0.16, 3.80, 0.022, 2.16, "glass_clear")
    b.box_z0(0.0, -0.72, 0.12, 3.86, 0.055, 0.05, "steel_dark")
    b.box_z0(0.0, -0.72, 2.32, 3.86, 0.055, 0.05, "steel_dark")
    b.box_z0(-1.92, -0.05, 0.14, 0.12, 1.28, 2.18, "steel_dark", bevel=0.01)
    b.box_z0(-1.92, -0.05, 0.34, 0.14, 1.06, 1.66, "emissive_white")
    b.box_z0(1.92, -0.05, 0.16, 0.022, 1.26, 2.16, "glass_clear")
    b.box_z0(1.28, -0.68, 1.12, 0.56, 0.04, 0.72, "steel_painted_blue", bevel=0.005)
    b.box_z0(1.28, -0.658, 1.18, 0.46, 0.01, 0.58, "sign_white")
    b.box_z0(-0.15, -0.44, 0.44, 2.10, 0.36, 0.05, "wood_oak", bevel=0.008)
    for lx in (-0.95, 0.65):
        b.box_z0(lx, -0.46, 0.0, 0.055, 0.34, 0.44, "steel_dark")


def build_shelter(b):
    w, d, h = 3.60, 2.40, 2.65
    b.box_z0(0.0, 0.0, 0.0, w + 0.18, d + 0.18, 0.09, "concrete", bevel=0.012)
    for sx in (-w * 0.5 + 0.16, w * 0.5 - 0.16):
        for sy in (-d * 0.5 + 0.16, d * 0.5 - 0.16):
            b.box_z0(sx, sy, 0.09, 0.12, 0.12, 2.02, "wood_timber", bevel=0.008)
            b.box_z0(sx, sy, 0.09, 0.16, 0.16, 0.08, "steel_dark")
    for sy in (-d * 0.5 + 0.16, d * 0.5 - 0.16):
        b.box_z0(0.0, sy, 2.04, w - 0.16, 0.10, 0.14, "wood_timber")
    for sx in (-w * 0.5 + 0.16, w * 0.5 - 0.16):
        b.box_z0(sx, 0.0, 2.04, 0.10, d - 0.16, 0.14, "wood_timber")
    roof = [(-d * 0.5 - 0.24, 0.0), (0.0, 0.58), (d * 0.5 + 0.24, 0.0), (d * 0.5 + 0.24, -0.08), (0.0, 0.48), (-d * 0.5 - 0.24, -0.08)]
    b.extrude_yz(0.0, 0.0, 2.10, roof, w + 0.44, "slate")
    b.box_z0(0.0, 0.0, 2.65, w + 0.48, 0.12, 0.06, "steel_dark")
    b.box_z0(0.0, -0.78, 0.46, 2.40, 0.42, 0.05, "wood_oak", bevel=0.008)
    for lx in (-0.90, 0.90):
        b.box_z0(lx, -0.78, 0.09, 0.07, 0.36, 0.37, "steel_dark")


def build_bollard(b):
    prof = [
        (0.105, 0.0),
        (0.105, 0.06),
        (0.086, 0.10),
        (0.080, 0.72),
        (0.088, 0.75),
        (0.080, 0.78),
        (0.078, 0.90),
        (0.086, 0.92),
        (0.074, 0.94),
        (0.054, 0.98),
        (0.0, 1.00),
    ]
    b.lathe(0.0, 0.0, 0.0, prof, "cast_iron", segs=16)
    b.cyl(0.0, 0.0, 0.78, 0.082, 0.082, 0.08, "sign_white", segs=16)


def build_refuge_bollard(b):
    w, d, h = 0.34, 0.24, 1.02
    b.box_z0(0.0, 0.0, 0.0, w + 0.06, d + 0.06, 0.10, "concrete", bevel=0.01)
    b.box_z0(0.0, 0.0, 0.10, w, d, h - 0.18, "plastic_white", bevel=0.025, segs=2)
    b.box_z0(0.0, 0.0, h - 0.08, w - 0.04, d - 0.04, 0.08, "steel_dark", bevel=0.015)
    b.box_z0(0.0, 0.0, 0.16, w + 0.008, d + 0.008, 0.38, "emissive_amber")
    for sy in (-1.0, 1.0):
        b.cyl(0.0, sy * (d * 0.5 + 0.008), 0.74, 0.115, 0.115, 0.016, "sign_blue", segs=16, rot=(math.pi * 0.5, 0.0, 0.0), center_z=True)
        b.box_z0(0.0, sy * (d * 0.5 + 0.018), 0.72, 0.11, 0.008, 0.032, "sign_white", rot=(0.0, 0.78, 0.0))


def build_trash_can(b):
    r, h = 0.26, 1.06
    b.cyl(0.0, 0.0, 0.0, r + 0.04, r + 0.025, 0.09, "cast_iron", segs=18)
    b.cyl(0.0, 0.0, 0.09, r - 0.03, r - 0.025, 0.65, "steel_dark", segs=16)
    for k in range(16):
        ang = 2.0 * math.pi * k / 16.0
        b.box_z0(math.cos(ang) * (r - 0.004), math.sin(ang) * (r - 0.004), 0.11, 0.024, 0.044, 0.61, "steel_painted_green", bevel=0.003, rot=(0.0, 0.0, ang))
    b.ring(0.0, 0.0, 0.17, r + 0.016, r - 0.01, 0.032, "brass", segs=18)
    b.ring(0.0, 0.0, 0.67, r + 0.018, r - 0.01, 0.038, "brass", segs=18)
    b.cyl(0.0, 0.0, 0.72, r - 0.05, r - 0.05, 0.16, "cavity_dark", segs=14)
    for sx in (-1.0, 1.0):
        b.box_z0(sx * (r - 0.02), 0.0, 0.71, 0.046, 0.085, 0.19, "cast_iron", bevel=0.005)
    b.lathe(0.0, 0.0, 0.88, [(r + 0.04, 0.0), (r + 0.035, 0.035), (0.18, 0.11), (0.10, 0.145), (0.09, 0.175), (0.0, 0.18)], "cast_iron", segs=18)
    b.cyl(0.0, 0.0, 1.045, 0.078, 0.078, 0.016, "steel_brushed", segs=14)


def _add_wheelie_bin(b, open_lid=False):
    w, d, h = 0.58, 0.74, 1.08
    b.box_z0(0.0, 0.0, 0.08, w * 0.84, d * 0.82, 0.16, "plastic_green", bevel=0.018)
    b.box_z0(0.0, 0.0, 0.22, w * 0.94, d * 0.92, 0.38, "plastic_green", bevel=0.022, segs=2)
    b.box_z0(0.0, 0.0, 0.56, w, d, h - (0.66 if open_lid else 0.64), "plastic_green", bevel=0.024, segs=2)
    if not open_lid:
        b.box_z0(0.0, 0.0, h - 0.105, w + 0.05, d + 0.05, 0.048, "steel_painted_green", bevel=0.008)
    else:
        rim_z = h - 0.105
        rim_h = 0.048
        rim_t = 0.055
        b.box_z0(0.0, d * 0.5 + 0.025 - rim_t * 0.5, rim_z, w + 0.05, rim_t, rim_h, "steel_painted_green", bevel=0.006)
        b.box_z0(0.0, -d * 0.5 - 0.025 + rim_t * 0.5, rim_z, w + 0.05, rim_t, rim_h, "steel_painted_green", bevel=0.006)
        for sx in (-1.0, 1.0):
            b.box_z0(sx * (w * 0.5 + 0.025 - rim_t * 0.5), 0.0, rim_z, rim_t, d + 0.05 - rim_t * 2.0, rim_h, "steel_painted_green", bevel=0.006)
    for k in range(3):
        rx = -0.18 + k * 0.18
        b.box_z0(rx, d * 0.5 + 0.006, 0.28, 0.026, 0.016, 0.58, "steel_painted_green", bevel=0.003)
    for sx in (-1.0, 1.0):
        b.box_z0(sx * (w * 0.5 + 0.004), 0.0, 0.34, 0.014, d * 0.68, 0.03, "steel_painted_green")
    b.cyl(0.0, -d * 0.5 + 0.11, 0.10, 0.014, 0.014, w + 0.07, "steel_galv", segs=8, rot=(0.0, math.pi * 0.5, 0.0), center_z=True)
    for sx in (-1.0, 1.0):
        b.cyl(sx * (w * 0.5 + 0.016), -d * 0.5 + 0.11, 0.10, 0.105, 0.105, 0.050, "rubber_black", segs=16, rot=(0.0, math.pi * 0.5, 0.0), center_z=True)
        b.cyl(sx * (w * 0.5 + 0.022), -d * 0.5 + 0.11, 0.10, 0.048, 0.048, 0.054, "plastic_grey", segs=12, rot=(0.0, math.pi * 0.5, 0.0), center_z=True)
    b.pipe([(-w * 0.42, -d * 0.5, h - 0.085), (-w * 0.42, -d * 0.5 - 0.068, h - 0.085), (w * 0.42, -d * 0.5 - 0.068, h - 0.085), (w * 0.42, -d * 0.5, h - 0.085)], 0.017, "steel_dark", segs=8)
    if not open_lid:
        b.box_z0(0.0, 0.015, h - 0.062, w + 0.04, d + 0.05, 0.062, "plastic_green", bevel=0.016)
        b.box_z0(0.0, d * 0.5 + 0.04, h - 0.058, 0.24, 0.025, 0.024, "steel_dark", bevel=0.005)
    else:
        b.box_z0(0.0, 0.0, h - 0.115, w - 0.04, d - 0.04, 0.028, "cavity_dark")
        tilt = math.radians(173.0)
        lid_len = d * 0.72
        hinge_y = -d * 0.5 - 0.018
        hinge_z = h - 0.068
        cy = hinge_y - 0.5 * lid_len * math.sin(tilt)
        cz = hinge_z + 0.5 * lid_len * math.cos(tilt)
        b.cyl(0.0, hinge_y + 0.008, hinge_z - 0.004, 0.020, 0.020, w * 0.88, "steel_dark", segs=8, rot=(0.0, math.pi * 0.5, 0.0), center_z=True)
        b.box(0.0, cy, cz, w + 0.02, 0.038, lid_len, "plastic_green", bevel=0.010, rot=(tilt, 0.0, 0.0))
        b.box(0.0, cy - 0.017 * math.cos(tilt), cz - 0.017 * math.sin(tilt), w - 0.08, 0.010, lid_len - 0.08, "cavity_dark", rot=(tilt, 0.0, 0.0))


def build_wheelie_bin(b):
    _add_wheelie_bin(b, open_lid=False)


def build_wheelie_bin_open(b):
    _add_wheelie_bin(b, open_lid=True)


def _add_dumpster(b, open_lid=False):
    w, d, h = 1.37, 1.07, 1.33
    for sx in (-w * 0.42, w * 0.42):
        for sy in (-d * 0.40, d * 0.40):
            b.cyl(sx, sy, 0.075, 0.075, 0.075, 0.045, "rubber_black", segs=12, rot=(0.0, math.pi * 0.5, 0.0), center_z=True)
            b.box_z0(sx, sy, 0.08, 0.07, 0.07, 0.08, "steel_galv")
    pts = [(-d * 0.5, 0.0), (d * 0.5, 0.0), (d * 0.5, h - 0.28), (-d * 0.5, h - 0.16)]
    b.extrude_yz(0.0, 0.0, 0.15, pts, w, "steel_painted_green")
    b.box_z0(0.0, d * 0.5, 0.15, w + 0.04, 0.04, 0.06, "steel_dark")
    for k in range(4):
        rx = -w * 0.36 + k * (w * 0.24)
        b.box_z0(rx, d * 0.508, 0.22, 0.036, 0.024, h - 0.42, "steel_dark")
    for sx in (-1.0, 1.0):
        b.box_z0(sx * (w * 0.5 + 0.045), 0.0, 0.52, 0.09, 0.28, 0.14, "steel_dark")
        b.box_z0(sx * (w * 0.5 + 0.05), 0.0, 0.54, 0.08, 0.22, 0.09, "cavity_dark")
    for sx in (-w * 0.25, w * 0.25):
        if not open_lid:
            b.box(sx, 0.0, h - 0.06, w * 0.49, d + 0.05, 0.05, "rubber_black", bevel=0.01, rot=(0.11, 0.0, 0.0))
        else:
            lid_l = d * 0.88
            ang = math.radians(166.0)
            hy = -d * 0.50 - 0.03
            hz = h - 0.01
            b.box_z0(sx, -d * 0.50 + 0.02, hz - 0.03, 0.06, 0.06, 0.05, "steel_dark")
            b.box(sx, hy - 0.5 * lid_l * math.sin(ang), hz + 0.5 * lid_l * math.cos(ang), w * 0.48, 0.045, lid_l, "rubber_black", bevel=0.01, rot=(ang, 0.0, 0.0))
    if open_lid:
        b.box_z0(0.0, 0.0, h - 0.24, w - 0.10, d - 0.10, 0.03, "cavity_dark")


def build_dumpster(b):
    _add_dumpster(b, open_lid=False)


def build_dumpster_open(b):
    _add_dumpster(b, open_lid=True)


def build_recycling(b):
    w, d, h = 1.50, 1.50, 1.60
    b.box_z0(0.0, 0.0, 0.0, w + 0.04, d + 0.04, 0.10, "steel_dark", bevel=0.01)
    b.box_z0(0.0, 0.0, 0.10, w, d, h - 0.48, "steel_painted_green", bevel=0.04, segs=2)
    b.sphere(0.0, 0.0, h - 0.38, w * 0.50, d * 0.50, 0.36, "steel_painted_green", u_segs=16, v_segs=7, hemi=1)
    b.cyl(0.0, 0.0, h - 0.04, 0.08, 0.08, 0.06, "steel_galv", segs=10)
    for sx in (-0.34, 0.34):
        b.ring(sx, d * 0.5 + 0.01, 1.02, 0.14, 0.10, 0.04, "steel_painted_yellow", segs=14, rot=(math.pi * 0.5, 0.0, 0.0))
        b.cyl(sx, d * 0.5, 1.02, 0.10, 0.10, 0.03, "cavity_dark", segs=14, rot=(math.pi * 0.5, 0.0, 0.0))
    b.box_z0(0.0, d * 0.505, 0.52, 0.72, 0.015, 0.30, "sign_white")
    b.box_z0(0.0, d * 0.512, 0.58, 0.56, 0.01, 0.18, "sign_green")


def build_mailbox(b):
    w, d, h = 0.46, 0.42, 1.25
    for sx in (-w * 0.38, w * 0.38):
        for sy in (-d * 0.36, d * 0.36):
            b.box_z0(sx, sy, 0.0, 0.055, 0.055, 0.28, "steel_painted_blue")
    b.box_z0(0.0, 0.0, 0.26, w, d, 0.74, "steel_painted_blue", bevel=0.015)
    b.cyl(0.0, 0.0, 1.00, d * 0.5, d * 0.5, w, "steel_painted_blue", segs=14, rot=(0.0, math.pi * 0.5, 0.0), center_z=True)
    b.box_z0(0.0, d * 0.51, 0.90, w * 0.80, 0.08, 0.16, "steel_painted_blue", bevel=0.01)
    b.box_z0(0.0, d * 0.555, 0.93, w * 0.64, 0.016, 0.04, "chrome")
    b.box_z0(0.0, d * 0.505, 0.56, w * 0.54, 0.012, 0.14, "sign_white")


def build_post_box(b):
    r, h = 0.24, 1.60
    b.cyl(0.0, 0.0, 0.0, r + 0.04, r + 0.03, 0.16, "cast_iron", segs=16)
    b.cyl(0.0, 0.0, 0.16, r, r, h - 0.40, "steel_painted_red", segs=18)
    b.ring(0.0, 0.0, h - 0.25, r + 0.045, r - 0.01, 0.045, "steel_painted_red", segs=18)
    b.sphere(0.0, 0.0, h - 0.21, r + 0.02, r + 0.02, 0.19, "steel_painted_red", u_segs=18, v_segs=7, hemi=1)
    b.cyl(0.0, 0.0, h - 0.03, 0.04, 0.018, 0.05, "steel_painted_red", segs=10)
    b.box_z0(0.0, r + 0.008, 1.12, 0.22, 0.04, 0.08, "steel_painted_red", bevel=0.006)
    b.box_z0(0.0, r + 0.028, 1.14, 0.17, 0.012, 0.032, "cavity_dark")
    b.box_z0(0.0, r + 0.006, 0.84, 0.15, 0.012, 0.18, "sign_white")


def build_rural_mailbox(b):
    h = 1.28
    b.box_z0(0.0, -0.04, 0.0, 0.16, 0.16, 0.08, "concrete", bevel=0.008)
    b.box_z0(0.0, -0.04, 0.08, 0.095, 0.095, h - 0.30, "wood_timber", bevel=0.006)
    b.box_z0(0.0, 0.06, h - 0.26, 0.095, 0.42, 0.055, "wood_timber")
    b.cyl_between((0.0, -0.02, h - 0.46), (0.0, 0.20, h - 0.24), 0.028, 0.028, "wood_timber", segs=4)
    b.box_z0(0.0, 0.05, h - 0.205, 0.20, 0.50, 0.11, "steel_dark", bevel=0.006)
    b.cyl(0.0, 0.05, h - 0.095, 0.10, 0.10, 0.50, "steel_dark", segs=14, rot=(math.pi * 0.5, 0.0, 0.0), center_z=True)
    b.box_z0(0.0, 0.308, h - 0.205, 0.21, 0.016, 0.115, "cast_iron")
    b.box_z0(0.0, 0.32, h - 0.05, 0.036, 0.022, 0.024, "chrome")
    b.box_z0(0.112, 0.12, h - 0.14, 0.012, 0.022, 0.14, "steel_painted_red")
    b.box_z0(0.112, 0.15, h - 0.04, 0.012, 0.072, 0.046, "steel_painted_red")


def _add_rosette(b, cx, cy, z0, radius, tiers, mats, ruffle=0.22, seed=0):
    for tier in range(tiers):
        t = tier / max(tiers - 1, 1)
        n_leaves = 7 - tier
        mat = mats[min(tier, len(mats) - 1)]
        for k in range(n_leaves):
            ang = (2.0 * math.pi * k) / n_leaves + tier * 0.55 + seed * 0.7
            pitch = 0.26 + 0.72 * t
            llen = radius * (1.15 - 0.42 * t)
            lw = radius * (0.64 - 0.18 * t)
            arch = 0.24 * (1.0 - 0.65 * t)
            cup = 0.18 + 0.22 * t
            ox = cx + math.cos(ang) * radius * 0.08 * (1.0 - t)
            oy = cy + math.sin(ang) * radius * 0.08 * (1.0 - t)
            b.leaf_blade(ox, oy, z0 + 0.015 * t, ang, pitch, llen, lw, arch, cup, mat, ruffle=ruffle)


def _add_flower_head(b, cx, cy, cz, radius, petal_mat, center_mat="blossom_yellow", n_petals=6, tilt=0.2):
    for k in range(n_petals):
        ang = (2.0 * math.pi * k) / n_petals
        b.leaf_blade(cx, cy, cz, ang, tilt, radius, radius * 0.62, 0.14, 0.16, petal_mat, ruffle=0.0, segs_l=3)
    b.sphere(cx, cy, cz + radius * 0.12, radius * 0.28, radius * 0.28, radius * 0.20, center_mat, u_segs=8, v_segs=5)


def build_planter(b):
    w, d, h = 1.24, 0.62, 0.60
    b.box_z0(0.0, 0.0, 0.0, w - 0.06, d - 0.06, 0.06, "concrete_dark", bevel=0.008)
    b.box_z0(0.0, 0.0, 0.06, w, d, h - 0.12, "terracotta", bevel=0.014)
    for sy in (-d * 0.5 + 0.01, d * 0.5 - 0.01):
        for kz in (0.14, 0.30, 0.46):
            b.box_z0(0.0, sy, kz, w - 0.06, 0.025, 0.025, "wood_timber", bevel=0.004)
    for sx in (-w * 0.5 + 0.02, w * 0.5 - 0.02):
        for sy in (-d * 0.5 + 0.02, d * 0.5 - 0.02):
            b.box_z0(sx, sy, 0.06, 0.07, 0.07, h - 0.11, "wood_walnut", bevel=0.006)
    b.box_z0(0.0, 0.0, h - 0.06, w + 0.06, d + 0.06, 0.06, "stone_light", bevel=0.012)
    b.box_z0(0.0, 0.0, h - 0.07, w - 0.10, d - 0.10, 0.04, "soil")
    b.mound(0.0, 0.0, h - 0.04, w * 0.44, d * 0.42, 0.075, "soil", u_segs=14, v_segs=6, seed=17, roughness=0.12)
    for k, (px, py, rad) in enumerate([(-0.36, 0.02, 0.22), (0.0, -0.02, 0.26), (0.36, 0.02, 0.21)]):
        _add_rosette(b, px, py, h + 0.01, rad, 3, ["foliage_dark", "foliage_mid", "foliage_light"], ruffle=0.14, seed=k)
    for k in range(12):
        ang = 2.0 * math.pi * k / 12.0 + 0.2
        px = -0.44 + (k / 11.0) * 0.88
        py = math.sin(k * 2.1) * 0.14
        b.leaf_blade(px, py, h + 0.02, ang, 0.65 + (k % 3) * 0.18, 0.26, 0.055, 0.42, 0.14, "foliage_mid" if k % 2 == 0 else "foliage_light")
    blooms = [
        (-0.32, 0.08, 0.28, "blossom_pink"),
        (-0.14, -0.09, 0.34, "blossom_purple"),
        (0.04, 0.06, 0.38, "blossom_pink"),
        (0.22, -0.06, 0.31, "blossom_yellow"),
        (0.38, 0.04, 0.27, "blossom_purple"),
    ]
    for fx, fy, fh, fmat in blooms:
        b.cyl_between((fx * 0.92, fy * 0.92, h + 0.01), (fx, fy, h + fh), 0.008, 0.005, "foliage_dark", segs=5)
        _add_flower_head(b, fx, fy, h + fh, 0.062, fmat)


def build_fountain(b):
    r, h = 1.50, 1.55
    b.lathe(0.0, 0.0, 0.0, [(r + 0.08, 0.0), (r + 0.08, 0.08), (r, 0.12), (r, 0.46), (r + 0.07, 0.50), (r + 0.07, 0.56), (r - 0.14, 0.56), (r - 0.14, 0.42)], "stone_light", segs=24)
    b.cyl(0.0, 0.0, 0.44, r - 0.14, r - 0.14, 0.04, "water", segs=24)
    ped = [
        (0.32, 0.42),
        (0.28, 0.52),
        (0.18, 0.68),
        (0.16, 0.88),
        (0.22, 0.94),
        (0.68, 1.04),
        (0.72, 1.12),
        (0.60, 1.12),
        (0.18, 1.00),
        (0.14, 1.24),
        (0.36, 1.34),
        (0.38, 1.40),
        (0.28, 1.40),
        (0.09, 1.34),
        (0.06, 1.52),
        (0.0, 1.56),
    ]
    b.lathe(0.0, 0.0, 0.0, ped, "stone_light", segs=18)
    b.cyl(0.0, 0.0, 1.08, 0.58, 0.58, 0.02, "water", segs=16)


def build_bicycle_parking(b):
    b.box_z0(0.0, 0.0, 0.0, 2.10, 0.90, 0.018, "steel_dark", bevel=0.004)
    for hx in (-0.75, 0.0, 0.75):
        pts = [
            (hx, -0.38, 0.015),
            (hx, -0.38, 0.62),
            (hx, -0.30, 0.73),
            (hx, -0.18, 0.75),
            (hx, 0.18, 0.75),
            (hx, 0.30, 0.73),
            (hx, 0.38, 0.62),
            (hx, 0.38, 0.015),
        ]
        b.pipe(pts, 0.024, "steel_galv", segs=10)
        b.cyl_between((hx, -0.38, 0.34), (hx, 0.38, 0.34), 0.016, 0.016, "steel_galv", segs=8)


def build_parking_meter(b):
    h = 1.40
    b.cyl(0.0, 0.0, 0.0, 0.085, 0.07, 0.06, "cast_iron", segs=12)
    b.cyl(0.0, 0.0, 0.06, 0.036, 0.034, 0.96, "steel_galv", segs=12)
    b.box_z0(0.0, 0.0, 1.00, 0.24, 0.19, 0.34, "steel_dark", bevel=0.022, segs=2)
    b.sphere(0.0, 0.0, 1.33, 0.115, 0.09, 0.07, "steel_dark", u_segs=12, v_segs=6, hemi=1)
    b.box_z0(0.0, 0.098, 1.18, 0.15, 0.014, 0.10, "screen_dark")
    b.box_z0(0.0, 0.10, 1.06, 0.12, 0.016, 0.07, "aluminum")


def build_vending_machine(b):
    w, d, h = 0.94, 0.82, 1.88
    b.box_z0(0.0, 0.0, 0.0, w - 0.04, d - 0.04, 0.08, "steel_dark")
    b.box_z0(0.0, -0.09, 0.08, w, d - 0.18, h - 0.08, "steel_painted_red", bevel=0.018)
    b.box_z0(-0.425, d * 0.40, 0.08, 0.09, 0.20, h - 0.08, "steel_painted_red", bevel=0.01)
    b.box_z0( 0.315, d * 0.40, 0.08, 0.31, 0.20, h - 0.08, "steel_painted_red", bevel=0.01)
    b.box_z0(-0.09, d * 0.40, 1.66, 0.58, 0.20, 0.22, "steel_painted_red", bevel=0.01)
    b.box_z0(-0.09, d * 0.40, 0.08, 0.58, 0.20, 0.46, "steel_painted_red", bevel=0.01)
    b.box_z0(-0.09, d * 0.506, 1.71, 0.62, 0.016, 0.11, "emissive_white")
    b.box_z0(-0.09, d * 0.31, 0.54, 0.56, 0.04, 1.14, "cavity_dark")
    b.box_z0(-0.37, d * 0.502, 0.54, 0.032, 0.035, 1.15, "steel_dark")
    b.box_z0( 0.19, d * 0.502, 0.54, 0.032, 0.035, 1.15, "steel_dark")
    b.box_z0(-0.09, d * 0.502, 1.66, 0.59, 0.035, 0.032, "steel_dark")
    b.box_z0(-0.09, d * 0.502, 0.54, 0.59, 0.035, 0.032, "steel_dark")
    b.box_z0(-0.09, d * 0.510, 0.57, 0.52, 0.008, 1.09, "glass_clear")
    colors = ["plastic_blue", "plastic_yellow", "plastic_green", "plastic_orange", "plastic_red"]
    for row in range(4):
        rz = 0.65 + row * 0.24
        b.box_z0(-0.09, d * 0.415, rz, 0.50, 0.13, 0.018, "aluminum")
        for col in range(5):
            cx = -0.29 + col * 0.10
            b.cyl(cx, d * 0.435, rz + 0.018, 0.032, 0.032, 0.135, colors[(row + col) % len(colors)], segs=8)
    b.box_z0(0.315, d * 0.505, 0.88, 0.18, 0.028, 0.56, "steel_dark", bevel=0.006)
    b.box_z0(0.315, d * 0.522, 1.24, 0.12, 0.012, 0.09, "emissive_cyan")
    for kb in range(6):
        b.box_z0(0.285 + (kb % 2) * 0.055, d * 0.524, 0.99 + (kb // 2) * 0.055, 0.034, 0.012, 0.034, "aluminum")
    b.box_z0(0.315, d * 0.522, 0.90, 0.09, 0.014, 0.05, "steel_brushed")
    b.box_z0(-0.09, d * 0.485, 0.18, 0.54, 0.07, 0.24, "cavity_dark", bevel=0.008)
    b.box_z0(-0.09, d * 0.515, 0.36, 0.54, 0.018, 0.08, "aluminum")
    b.box_z0(-0.09, d * 0.516, 0.44, 0.58, 0.030, 0.035, "steel_brushed")


def build_atm(b):
    w, d, h = 0.72, 0.80, 1.62
    b.box_z0(0.0, 0.0, 0.0, w, d, 0.08, "steel_dark")
    b.box_z0(0.0, 0.0, 0.08, w, d, h - 0.12, "steel_painted_blue", bevel=0.018)
    b.box_z0(0.0, 0.02, h - 0.05, w + 0.04, d + 0.06, 0.05, "steel_dark", bevel=0.01)
    b.box_z0(0.0, d * 0.48, 0.94, w * 0.86, 0.07, 0.56, "steel_dark", bevel=0.010)
    b.box_z0(-0.04, d * 0.526, 1.07, 0.34, 0.014, 0.26, "emissive_cyan")
    b.box(0.0, d * 0.530, 0.89, 0.34, 0.16, 0.03, "steel_brushed", rot=(0.35, 0.0, 0.0))
    for r in range(3):
        for c in range(3):
            b.box_z0(-0.08 + c * 0.045, d * 0.560, 0.87 + r * 0.022, 0.026, 0.012, 0.012, "aluminum")
    b.box_z0(0.21, d * 0.528, 1.12, 0.09, 0.016, 0.045, "emissive_green")
    b.box_z0(0.0, d * 0.512, 0.71, 0.32, 0.028, 0.07, "cavity_dark")
    b.box_z0(0.0, d * 0.508, 1.47, w * 0.86, 0.024, 0.11, "emissive_white")


def build_parcel_locker(b):
    w, d, h = 2.24, 0.64, 2.02
    b.box_z0(0.0, 0.0, 0.0, w + 0.04, d + 0.02, 0.08, "steel_dark")
    b.box_z0(0.0, -0.025, 0.08, w, d - 0.05, h - 0.14, "steel_dark")
    b.box_z0(0.0, 0.04, h - 0.07, w + 0.08, d + 0.16, 0.07, "steel_painted_grey", bevel=0.010)
    b.box_z0(-w * 0.5 + 0.035, 0.0, 0.08, 0.07, d, h - 0.14, "steel_painted_yellow", bevel=0.008)
    b.box_z0( w * 0.5 - 0.035, 0.0, 0.08, 0.07, d, h - 0.14, "steel_painted_yellow", bevel=0.008)
    cols = 4
    cw = (w - 0.18) / cols
    for c in range(cols):
        cx = -w * 0.5 + 0.09 + (c + 0.5) * cw
        b.box_z0(cx + cw * 0.5 + 0.008, d * 0.495, 0.08, 0.018, 0.04, h - 0.14, "steel_painted_grey")
        if c == 2:
            b.box_z0(cx, d * 0.485, 0.10, cw - 0.02, 0.035, 0.56, "steel_painted_yellow", bevel=0.005)
            b.box_z0(cx, d * 0.490, 0.70, cw - 0.02, 0.04, 0.80, "steel_dark", bevel=0.006)
            b.box_z0(cx, d * 0.514, 1.06, 0.28, 0.014, 0.34, "screen_dark", bevel=0.004)
            b.box_z0(cx, d * 0.522, 1.11, 0.22, 0.008, 0.24, "emissive_cyan")
            b.box_z0(cx, d * 0.514, 0.84, 0.18, 0.016, 0.12, "aluminum")
            b.box_z0(cx, d * 0.485, 1.54, cw - 0.02, 0.035, 0.36, "steel_painted_yellow", bevel=0.005)
        else:
            row_h = (0.28, 0.34, 0.42, 0.46, 0.28)
            rz = 0.10
            for rh in row_h:
                b.box_z0(cx, d * 0.492, rz, cw - 0.024, 0.032, rh - 0.022, "steel_painted_yellow", bevel=0.005)
                b.box_z0(cx + cw * 0.36, d * 0.512, rz + rh * 0.40, 0.024, 0.012, 0.055, "steel_brushed")
                rz += rh


def build_drinking_water(b):
    h = 0.95
    prof = [
        (0.17, 0.0),
        (0.17, 0.06),
        (0.13, 0.12),
        (0.10, 0.78),
        (0.12, 0.82),
        (0.19, 0.90),
        (0.195, 0.94),
        (0.165, 0.94),
        (0.14, 0.86),
        (0.0, 0.85),
    ]
    b.lathe(0.0, 0.0, 0.0, prof, "stone_light", segs=16)
    b.cyl(0.0, 0.0, 0.855, 0.035, 0.035, 0.01, "steel_brushed", segs=10)
    b.pipe([(0.0, -0.11, 0.92), (0.0, -0.11, 1.00), (0.0, -0.04, 1.02)], 0.011, "chrome", segs=8)
    b.cyl(0.0, 0.11, 0.82, 0.018, 0.018, 0.03, "chrome", segs=8, rot=(math.pi * 0.5, 0.0, 0.0))


def build_telephone(b):
    w, d, h = 0.92, 0.92, 2.50
    b.box_z0(0.0, 0.0, 0.0, w + 0.06, d + 0.06, 0.10, "concrete", bevel=0.01)
    for sx in (-w * 0.45, w * 0.45):
        for sy in (-d * 0.45, d * 0.45):
            b.box_z0(sx, sy, 0.10, 0.095, 0.095, h - 0.36, "steel_painted_red", bevel=0.01)
    b.box_z0(0.0, 0.0, 0.10, w - 0.06, d - 0.06, 0.36, "steel_painted_red", bevel=0.008)
    b.box_z0(0.0, 0.0, 0.10, w - 0.16, d - 0.16, 0.32, "steel_dark")
    b.box_z0(0.0, -d * 0.45, 0.44, w - 0.16, 0.05, h - 0.72, "steel_painted_red", bevel=0.006)
    for sx in (-w * 0.45, w * 0.45):
        b.box_z0(sx, 0.0, 0.46, 0.018, d - 0.18, h - 0.74, "glass_clear")
        for mz in (0.90, 1.34, 1.78):
            b.box_z0(sx, 0.0, mz, 0.042, d - 0.14, 0.030, "steel_painted_red")
        for my in (-0.12, 0.12):
            b.box_z0(sx, my, 0.46, 0.042, 0.028, h - 0.74, "steel_painted_red")
    b.box_z0(0.0, d * 0.45, 0.46, w - 0.18, 0.018, h - 0.74, "glass_clear")
    for mz in (0.90, 1.34, 1.78):
        b.box_z0(0.0, d * 0.45, mz, w - 0.14, 0.042, 0.030, "steel_painted_red")
    for mx in (-0.13, 0.13):
        b.box_z0(mx, d * 0.45, 0.46, 0.028, 0.042, h - 0.74, "steel_painted_red")
    b.box_z0(0.32, d * 0.48, 0.98, 0.024, 0.036, 0.22, "brass", bevel=0.004)
    b.box_z0(0.0, 0.0, h - 0.28, w + 0.04, d + 0.04, 0.16, "steel_painted_red", bevel=0.01)
    b.box_z0(0.0, d * 0.48, h - 0.24, 0.62, 0.016, 0.09, "emissive_white")
    b.sphere(0.0, 0.0, h - 0.12, w * 0.48, d * 0.48, 0.16, "steel_painted_red", u_segs=14, v_segs=6, hemi=1)
    b.box_z0(0.0, -0.24, 0.98, 0.58, 0.24, 0.04, "steel_dark", bevel=0.006)
    b.box_z0(0.0, -0.28, 1.04, 0.26, 0.18, 0.40, "steel_brushed", bevel=0.01)
    b.box_z0(-0.08, -0.18, 1.24, 0.055, 0.045, 0.18, "steel_dark", bevel=0.012)


def build_cctv(b):
    b.box_z0(0.0, 0.012, 0.0, 0.12, 0.024, 0.16, "steel_painted_white", bevel=0.004)
    b.pipe([(0.0, 0.02, 0.08), (0.0, 0.24, 0.08), (0.0, 0.24, 0.12)], 0.016, "steel_light_grey", segs=8)
    b.box(0.0, 0.31, 0.13, 0.12, 0.26, 0.10, "steel_painted_white", bevel=0.01, rot=(-0.22, 0.0, 0.0))
    b.box(0.0, 0.33, 0.185, 0.14, 0.30, 0.016, "steel_light_grey", rot=(-0.22, 0.0, 0.0))
    b.cyl(0.0, 0.44, 0.105, 0.038, 0.038, 0.03, "screen_dark", segs=12, rot=(math.pi * 0.5 - 0.22, 0.0, 0.0), center_z=True)


def _add_sign_post(b, h=2.2):
    b.cyl(0.0, 0.0, 0.0, 0.032, 0.032, h, "steel_galv", segs=10)
    b.cyl(0.0, 0.0, h, 0.035, 0.035, 0.02, "steel_dark", segs=10)


SIGN_GLYPHS = {
    "S": [(0.0, 0.84, 1.0, 0.16), (0.38, 0.48, 0.24, 0.42), (0.0, 0.42, 1.0, 0.16), (-0.38, 0.08, 0.24, 0.42), (0.0, 0.0, 1.0, 0.16)],
    "P": [(0.38, 0.0, 0.24, 1.0), (0.0, 0.84, 1.0, 0.16), (0.0, 0.42, 1.0, 0.16), (-0.38, 0.48, 0.24, 0.42)],
    "E": [(0.38, 0.0, 0.24, 1.0), (0.0, 0.84, 1.0, 0.16), (0.08, 0.42, 0.84, 0.16), (0.0, 0.0, 1.0, 0.16)],
    "D": [(0.38, 0.0, 0.24, 1.0), (-0.38, 0.10, 0.24, 0.80), (0.06, 0.84, 0.88, 0.16), (0.06, 0.0, 0.88, 0.16)],
    "L": [(0.38, 0.0, 0.24, 1.0), (0.0, 0.0, 1.0, 0.16)],
    "I": [(0.0, 0.0, 0.28, 1.0), (0.0, 0.84, 0.84, 0.16), (0.0, 0.0, 0.84, 0.16)],
    "M": [(0.38, 0.0, 0.24, 1.0), (-0.38, 0.0, 0.24, 1.0), (0.0, 0.44, 0.28, 0.36), (0.18, 0.68, 0.28, 0.30), (-0.18, 0.68, 0.28, 0.30)],
    "T": [(0.0, 0.0, 0.28, 1.0), (0.0, 0.84, 1.0, 0.16)],
    "O": [(0.38, 0.08, 0.24, 0.84), (-0.38, 0.08, 0.24, 0.84), (0.0, 0.84, 0.92, 0.16), (0.0, 0.0, 0.92, 0.16)],
    "A": [(0.38, 0.0, 0.24, 0.92), (-0.38, 0.0, 0.24, 0.92), (0.0, 0.84, 0.88, 0.16), (0.0, 0.38, 0.88, 0.16)],
    "N": [(0.38, 0.0, 0.24, 1.0), (-0.38, 0.0, 0.24, 1.0), (0.16, 0.52, 0.24, 0.42), (0.0, 0.30, 0.24, 0.42), (-0.16, 0.10, 0.24, 0.42)],
    "2": [(0.0, 0.84, 1.0, 0.16), (-0.38, 0.48, 0.24, 0.42), (0.0, 0.42, 1.0, 0.16), (0.38, 0.08, 0.24, 0.42), (0.0, 0.0, 1.0, 0.16)],
    "5": [(0.0, 0.84, 1.0, 0.16), (0.38, 0.48, 0.24, 0.42), (0.0, 0.42, 1.0, 0.16), (-0.38, 0.08, 0.24, 0.42), (0.0, 0.0, 1.0, 0.16)],
    " ": [],
}


def _add_word(b, word, cx, y, z0, char_w, char_h, gap, mat="sign_black", yaw_sign=1.0):
    n = len(word)
    step = char_w + gap
    start_x = cx + yaw_sign * 0.5 * (n - 1) * step
    for i, ch in enumerate(word):
        gx = start_x - yaw_sign * i * step
        for uc, vb, wu, hv in SIGN_GLYPHS[ch]:
            b.box_z0(gx + yaw_sign * uc * char_w, y, z0 + vb * char_h, wu * char_w, 0.006, hv * char_h, mat)


def _add_word_x(b, word, x, cy, z0, char_w, char_h, gap, mat="sign_white"):
    n = len(word)
    step = char_w + gap
    start_y = cy - 0.5 * (n - 1) * step
    for i, ch in enumerate(word):
        gy = start_y + i * step
        for uc, vb, wu, hv in SIGN_GLYPHS[ch]:
            b.box_z0(x, gy - uc * char_w, z0 + vb * char_h, 0.006, wu * char_w, hv * char_h, mat)


def build_stop_sign(b):
    h = 2.20
    _add_sign_post(b, h)
    r = 0.38
    pts = [(r * math.cos(math.pi / 8 + k * math.pi / 4), r * math.sin(math.pi / 8 + k * math.pi / 4)) for k in range(8)]
    pts_in = [(x * 0.91, y * 0.91) for x, y in pts]
    cz = h - r
    b.extrude_xz(0.0, 0.042, cz, pts, 0.016, "sign_white")
    b.extrude_xz(0.0, 0.052, cz, pts_in, 0.008, "sign_red")
    _add_word(b, "STOP", 0.0, 0.057, cz - 0.10, 0.105, 0.20, 0.032, mat="sign_white")


def build_yield_sign(b):
    h = 2.20
    _add_sign_post(b, h)
    r = 0.46
    pts = [(-r, r * 0.58), (r, r * 0.58), (0.0, -r * 0.98)]
    pts_in = [(x * 0.72, y * 0.72 + 0.04) for x, y in pts]
    cz = h - 0.40
    b.extrude_xz(0.0, 0.042, cz, pts, 0.016, "sign_red")
    b.extrude_xz(0.0, 0.052, cz, pts_in, 0.008, "sign_white")


def build_speed_limit_sign(b):
    h = 2.20
    _add_sign_post(b, h)
    b.box_z0(0.0, 0.042, h - 0.76, 0.60, 0.016, 0.75, "sign_white", bevel=0.005)
    b.box_z0(0.0, 0.051, h - 0.73, 0.54, 0.006, 0.69, "sign_black")
    b.box_z0(0.0, 0.055, h - 0.70, 0.50, 0.006, 0.63, "sign_white")
    _add_word(b, "SPEED", 0.0, 0.059, h - 0.22, 0.056, 0.082, 0.018)
    _add_word(b, "LIMIT", 0.0, 0.059, h - 0.33, 0.056, 0.082, 0.018)
    _add_word(b, "25", 0.0, 0.059, h - 0.63, 0.145, 0.240, 0.050)


def build_street_name_sign(b):
    h = 2.70
    _add_sign_post(b, h - 0.22)
    b.box_z0(0.0, 0.0, h - 0.24, 0.08, 0.045, 0.03, "steel_dark")
    b.box_z0(0.0, 0.0, h - 0.22, 0.90, 0.024, 0.20, "sign_green", bevel=0.004)
    b.box_z0(0.0, 0.0, h - 0.20, 0.84, 0.028, 0.16, "sign_white")
    b.box_z0(0.0, 0.0, h - 0.185, 0.80, 0.032, 0.13, "sign_green")
    _add_word(b, "MAIN ST", 0.0,  0.017, h - 0.162, 0.068, 0.086, 0.020, mat="sign_white", yaw_sign=1.0)
    _add_word(b, "MAIN ST", 0.0, -0.017, h - 0.162, 0.068, 0.086, 0.020, mat="sign_white", yaw_sign=-1.0)


def build_blade_sign(b):
    b.box_z0(0.0, 0.015, 0.24, 0.07, 0.03, 0.52, "cast_iron", bevel=0.005)
    b.cyl_between((0.0, 0.02, 0.70), (0.0, 0.82, 0.70), 0.015, 0.015, "cast_iron", segs=8)
    b.cyl_between((0.0, 0.02, 0.30), (0.0, 0.38, 0.70), 0.011, 0.011, "cast_iron", segs=6)
    b.sphere(0.0, 0.83, 0.70, 0.025, 0.025, 0.025, "brass", u_segs=8, v_segs=6)
    for ry in (0.24, 0.64):
        b.cyl(0.0, ry, 0.60, 0.008, 0.008, 0.10, "cast_iron", segs=6)
    b.box_z0(0.0, 0.44, 0.0, 0.055, 0.66, 0.60, "wood_painted_dark", bevel=0.008)
    b.box_z0(0.0, 0.44, 0.05, 0.064, 0.58, 0.50, "wood_painted_cream")


def build_billboard(b):
    w, d, h = 4.0, 0.42, 6.0
    for sx in (-1.15, 1.15):
        b.box_z0(sx, -0.06, 0.0, 0.52, 0.52, 0.22, "concrete")
        b.cyl(sx, -0.06, 0.22, 0.13, 0.12, 3.05, "steel_galv", segs=12)
    b.cyl_between((-1.15, -0.06, 1.2), (1.15, -0.06, 2.8), 0.04, 0.04, "steel_galv", segs=6)
    b.cyl_between((1.15, -0.06, 1.2), (-1.15, -0.06, 2.8), 0.04, 0.04, "steel_galv", segs=6)
    b.box_z0(0.0, 0.0, 3.00, w + 0.16, d, 3.00, "steel_dark", bevel=0.02)
    b.box_z0(0.0, d * 0.51, 3.10, w - 0.08, 0.02, 2.80, "sign_white")
    b.box_z0(0.0, d * 0.52, 3.35, w - 0.36, 0.012, 2.30, "steel_painted_blue")
    b.box_z0(0.0, d * 0.5 + 0.34, 2.94, w + 0.12, 0.58, 0.05, "steel_galv")
    b.cyl_between((-w * 0.5, d * 0.5 + 0.62, 3.72), (w * 0.5, d * 0.5 + 0.62, 3.72), 0.018, 0.018, "steel_galv", segs=6)
    for fx in (-1.4, 0.0, 1.4):
        b.cyl(fx, d * 0.5 + 0.62, 2.98, 0.018, 0.018, 0.76, "steel_galv", segs=6)
        b.cyl_between((fx, d * 0.5, 3.02), (fx, d * 0.5 + 0.72, 2.96), 0.018, 0.018, "steel_dark", segs=6)
        b.box(fx, d * 0.5 + 0.74, 3.02, 0.20, 0.12, 0.12, "steel_dark", rot=(0.55, 0.0, 0.0))
        b.box(fx, d * 0.5 + 0.68, 3.05, 0.16, 0.02, 0.09, "emissive_lamp", rot=(0.55, 0.0, 0.0))


def build_shed(b):
    w, d, h = 2.40, 1.80, 2.28
    eh = 1.64
    b.box_z0(0.0, 0.0, 0.0, w + 0.16, d + 0.16, 0.08, "concrete", bevel=0.012)
    b.box_z0(0.0, 0.0, 0.08, w - 0.04, d - 0.04, eh - 0.08, "wood_weathered")
    for k in range(10):
        sz = 0.08 + k * ((eh - 0.08) / 10.0)
        sh = (eh - 0.08) / 10.0 + 0.015
        for sy in (-d * 0.5, d * 0.5):
            b.box_z0(0.0, sy, sz, w + 0.02, 0.032, sh, "wood_timber", rot=(0.06 if sy > 0 else -0.06, 0.0, 0.0))
        for sx in (-w * 0.5, w * 0.5):
            b.box_z0(sx, 0.0, sz, 0.032, d + 0.02, sh, "wood_timber", rot=(0.0, -0.06 if sx > 0 else 0.06, 0.0))
    gable = [(-w * 0.5, 0.0), (w * 0.5, 0.0), (0.0, h - eh)]
    b.extrude_xz(0.0, 0.0, eh, gable, d, "wood_timber")
    roof = [(-w * 0.5 - 0.20, -0.06), (0.0, h - eh + 0.04), (w * 0.5 + 0.20, -0.06), (w * 0.5 + 0.20, 0.04), (0.0, h - eh + 0.13), (-w * 0.5 - 0.20, 0.04)]
    b.extrude_xz(0.0, 0.0, eh, roof, d + 0.34, "slate")
    b.box_z0(0.0, 0.0, h + 0.10, 0.10, d + 0.36, 0.05, "steel_dark", bevel=0.008)
    for sx in (-w * 0.5, w * 0.5):
        for sy in (-d * 0.5, d * 0.5):
            b.box_z0(sx, sy, 0.08, 0.09, 0.09, eh - 0.08, "wood_walnut", bevel=0.006)
    b.box_z0(0.0, d * 0.5 + 0.018, 0.08, 0.90, 0.04, 1.52, "wood_walnut", bevel=0.006)
    b.box_z0(0.0, d * 0.5 + 0.028, 0.10, 0.78, 0.03, 1.46, "wood_cedar", bevel=0.005)
    for pz in (0.28, 1.32):
        b.box_z0(0.0, d * 0.5 + 0.042, pz, 0.70, 0.022, 0.075, "wood_walnut")
    b.cyl_between((-0.30, d * 0.5 + 0.046, 0.32), (0.30, d * 0.5 + 0.046, 1.34), 0.028, 0.028, "wood_walnut", segs=4)
    b.box_z0(0.32, d * 0.5 + 0.052, 0.86, 0.03, 0.036, 0.12, "cast_iron")
    for hz in (0.34, 1.28):
        b.box_z0(-0.36, d * 0.5 + 0.048, hz, 0.14, 0.014, 0.038, "cast_iron")
    b.box_z0(w * 0.5 + 0.018, 0.0, 0.78, 0.045, 0.64, 0.64, "wood_painted_white", bevel=0.005)
    b.box_z0(w * 0.5 + 0.032, 0.0, 0.74, 0.09, 0.70, 0.04, "wood_painted_white", bevel=0.005)
    b.box_z0(w * 0.5 + 0.030, 0.0, 0.83, 0.02, 0.54, 0.54, "glass_tinted")
    b.box_z0(w * 0.5 + 0.038, 0.0, 0.83, 0.014, 0.032, 0.54, "wood_painted_white")
    b.box_z0(w * 0.5 + 0.038, 0.0, 1.09, 0.014, 0.54, 0.032, "wood_painted_white")


def build_greenhouse(b):
    w, d, h = 2.40, 3.00, 2.34
    eh = 1.66
    b.box_z0(0.0, 0.0, 0.0, w, d, 0.52, "brick", bevel=0.008)
    b.box_z0(0.0, 0.0, 0.52, w + 0.06, d + 0.06, 0.045, "stone_light", bevel=0.006)
    b.box_z0(0.0, 0.0, 0.565, w - 0.08, d - 0.08, eh - 0.565, "glass_clear")
    b.extrude_xz(0.0, 0.0, eh, [(-w * 0.5 + 0.04, 0.0), (w * 0.5 - 0.04, 0.0), (0.0, h - eh)], d - 0.08, "glass_clear")
    for k in range(5):
        fy = -d * 0.5 + 0.02 + k * (d - 0.04) / 4.0
        for sx in (-w * 0.5 + 0.02, w * 0.5 - 0.02):
            b.box_z0(sx, fy, 0.56, 0.048, 0.048, eh - 0.56, "aluminum")
        b.cyl_between((-w * 0.5 + 0.02, fy, eh), (0.0, fy, h), 0.024, 0.024, "aluminum", segs=4)
        b.cyl_between((w * 0.5 - 0.02, fy, eh), (0.0, fy, h), 0.024, 0.024, "aluminum", segs=4)
    for sx in (-w * 0.5 + 0.02, w * 0.5 - 0.02):
        b.box_z0(sx, 0.0, eh, 0.055, d + 0.04, 0.055, "aluminum")
        b.box_z0(sx, 0.0, 1.12, 0.032, d, 0.032, "aluminum")
    b.box_z0(0.0, 0.0, h - 0.03, 0.065, d + 0.04, 0.075, "aluminum")
    for sx in (-0.38, 0.38):
        b.box_z0(sx, d * 0.5 + 0.015, 0.0, 0.055, 0.055, eh, "aluminum")
    b.box_z0(0.0, d * 0.5 + 0.015, eh, 0.82, 0.055, 0.055, "aluminum")
    b.box_z0(-w * 0.28, -0.20, 0.78, 0.58, d - 0.60, 0.04, "wood_timber")
    for py in (-1.05, 0.0, 0.65):
        b.box_z0(-w * 0.28, py, 0.0, 0.05, 0.05, 0.78, "wood_weathered")
        b.cyl(-w * 0.28, py + 0.15, 0.82, 0.08, 0.11, 0.16, "terracotta", segs=10)
        _add_rosette(b, -w * 0.28, py + 0.15, 0.96, 0.14, 2, ["foliage_dark", "foliage_mid"])


def build_pergola(b):
    w, d, h = 3.00, 3.00, 2.40
    for sx in (-w * 0.5 + 0.10, w * 0.5 - 0.10):
        for sy in (-d * 0.5 + 0.10, d * 0.5 - 0.10):
            b.box_z0(sx, sy, 0.0, 0.14, 0.14, h, "wood_cedar", bevel=0.008)
            b.box_z0(sx, sy, 0.0, 0.18, 0.18, 0.06, "steel_dark")
            bx = -1.0 if sx > 0 else 1.0
            by = -1.0 if sy > 0 else 1.0
            b.cyl_between((sx, sy, h - 0.52), (sx + bx * 0.46, sy, h - 0.08), 0.045, 0.045, "wood_cedar", segs=4)
            b.cyl_between((sx, sy, h - 0.52), (sx, sy + by * 0.46, h - 0.08), 0.045, 0.045, "wood_cedar", segs=4)
    for sy in (-d * 0.5 + 0.10, d * 0.5 - 0.10):
        b.box_z0(0.0, sy, h - 0.12, w + 0.44, 0.08, 0.18, "wood_cedar", bevel=0.008)
    for k in range(8):
        rx = -w * 0.5 + k * (w / 7.0)
        b.box_z0(rx, 0.0, h + 0.04, 0.055, d + 0.44, 0.14, "wood_timber", bevel=0.006)


def build_trellis(b):
    w, d, h = 1.80, 0.045, 1.80
    b.box_z0(-w * 0.5 + 0.025, 0.0, 0.0, 0.05, d, h, "wood_timber")
    b.box_z0(w * 0.5 - 0.025, 0.0, 0.0, 0.05, d, h, "wood_timber")
    b.box_z0(0.0, 0.0, 0.0, w, d, 0.05, "wood_timber")
    b.box_z0(0.0, 0.0, h - 0.05, w, d, 0.05, "wood_timber")
    for k in range(1, 9):
        x = -w * 0.5 + k * (w / 9.0)
        z = k * (h / 9.0)
        b.box_z0(x, 0.0, 0.04, 0.022, 0.018, h - 0.08, "wood_oak")
        b.box_z0(0.0, 0.0, z, w - 0.08, 0.018, 0.022, "wood_oak")


def build_bbq(b):
    h = 0.96
    b.sphere(0.0, 0.0, 0.68, 0.29, 0.29, 0.21, "steel_dark", u_segs=16, v_segs=7, hemi=-1)
    b.sphere(0.0, 0.0, 0.70, 0.295, 0.295, 0.22, "steel_dark", u_segs=16, v_segs=7, hemi=1)
    b.ring(0.0, 0.0, 0.685, 0.305, 0.285, 0.025, "chrome", segs=16)
    b.cyl(0.09, 0.07, 0.90, 0.045, 0.045, 0.016, "aluminum", segs=10)
    b.pipe([(-0.08, 0.0, 0.91), (-0.08, 0.0, 0.96), (0.08, 0.0, 0.96), (0.08, 0.0, 0.91)], 0.012, "wood_oak", segs=8)
    for sx in (-1.0, 1.0):
        b.box_z0(sx * 0.42, 0.0, 0.66, 0.24, 0.34, 0.026, "wood_oak", bevel=0.005)
        b.cyl_between((sx * 0.22, -0.14, 0.08), (sx * 0.16, -0.10, 0.54), 0.015, 0.015, "steel_galv", segs=8)
        b.cyl(sx * 0.24, -0.14, 0.08, 0.08, 0.08, 0.032, "rubber_black", segs=12, rot=(0.0, math.pi * 0.5, 0.0), center_z=True)
    b.cyl_between((0.0, 0.22, 0.0), (0.0, 0.14, 0.54), 0.015, 0.015, "steel_galv", segs=8)
    b.cyl_between((-0.24, -0.14, 0.08), (0.24, -0.14, 0.08), 0.011, 0.011, "steel_galv", segs=6)
    b.cyl(0.0, 0.0, 0.22, 0.20, 0.18, 0.02, "aluminum", segs=12)


def build_garden_chair(b):
    w, d, h = 0.54, 0.54, 0.86
    for sx in (-w * 0.44, w * 0.44):
        b.cyl_between((sx, d * 0.44, 0.0), (sx, d * 0.44, 0.62), 0.016, 0.016, "steel_dark", segs=8)
        b.cyl_between((sx, -d * 0.44, 0.0), (sx, -d * 0.44, 0.44), 0.016, 0.016, "steel_dark", segs=8)
        b.cyl_between((sx, -d * 0.44, 0.44), (sx, -d * 0.52, h), 0.016, 0.016, "steel_dark", segs=8)
        b.box_z0(sx, 0.0, 0.60, 0.048, d * 0.90, 0.026, "wood_oak", bevel=0.005)
    for k in range(4):
        b.box_z0(0.0, -0.16 + k * 0.11, 0.42, w - 0.08, 0.085, 0.024, "wood_oak", bevel=0.005)
    for k in range(3):
        b.box(0.0, -0.25 - k * 0.018, 0.56 + k * 0.11, w - 0.08, 0.024, 0.082, "wood_oak", bevel=0.005, rot=(-0.15, 0.0, 0.0))


def build_garden_table(b):
    w, d, h = 1.20, 0.80, 0.74
    for sx in (-w * 0.44, w * 0.44):
        for sy in (-d * 0.42, d * 0.42):
            b.box_z0(sx, sy, 0.0, 0.048, 0.048, h - 0.035, "steel_dark", bevel=0.005)
    b.box_z0(0.0, 0.0, h - 0.09, w - 0.12, d - 0.12, 0.055, "steel_dark")
    for k in range(6):
        sy = -d * 0.5 + 0.07 + k * (d - 0.14) / 5.0
        b.box_z0(0.0, sy, h - 0.035, w, 0.115, 0.035, "wood_oak", bevel=0.005)
    b.ring(0.0, 0.0, h - 0.036, 0.032, 0.022, 0.038, "chrome", segs=12)


def build_parasol(b):
    r, h = 1.35, 2.40
    b.cyl(0.0, 0.0, 0.0, 0.28, 0.26, 0.08, "concrete_dark", segs=16)
    b.cyl(0.0, 0.0, 0.08, 0.024, 0.022, h - 0.08, "aluminum", segs=10)
    b.lathe(0.0, 0.0, h - 0.42, [(r, 0.0), (r * 0.96, 0.06), (0.08, 0.40), (0.0, 0.44)], "fabric_cream", segs=8, cap_bottom=False)
    for k in range(8):
        ang = 2.0 * math.pi * k / 8.0
        b.cyl_between((0.0, 0.0, h - 0.52), (math.cos(ang) * r * 0.88, math.sin(ang) * r * 0.88, h - 0.36), 0.008, 0.008, "aluminum", segs=5)


def build_raised_bed(b):
    w, d, h = 2.44, 1.24, 0.44
    for sy in (-d * 0.5 + 0.045, d * 0.5 - 0.045):
        for kz in (0.0, 0.145, 0.29):
            b.box_z0(0.0, sy, kz, w + 0.06, 0.088, 0.136, "wood_timber", bevel=0.008)
    for sx in (-w * 0.5 + 0.045, w * 0.5 - 0.045):
        for kz in (0.0, 0.145, 0.29):
            b.box_z0(sx, 0.0, kz, 0.088, d + 0.04, 0.136, "wood_weathered", bevel=0.008)
    for sx in (-w * 0.5 + 0.055, 0.0, w * 0.5 - 0.055):
        for sy in (-d * 0.5 + 0.055, d * 0.5 - 0.055):
            if sx == 0.0:
                b.box_z0(sx, sy, 0.0, 0.09, 0.09, h + 0.01, "wood_walnut", bevel=0.005)
            else:
                b.box_z0(sx, sy, 0.0, 0.115, 0.115, h + 0.03, "wood_walnut", bevel=0.008)
    b.box_z0(0.0, 0.0, 0.02, w - 0.16, d - 0.16, h - 0.08, "soil")
    for row_i, ry in enumerate((-0.34, 0.0, 0.34)):
        b.mound(0.0, ry, h - 0.07, w * 0.44, 0.17, 0.085, "soil", u_segs=16, v_segs=6, seed=31 + row_i * 7, roughness=0.10)
    for k in range(4):
        cx = -0.82 + k * 0.54
        _add_rosette(b, cx, 0.33, h - 0.01, 0.20, 3, ["foliage_dark", "foliage_mid", "foliage_heart"], ruffle=0.28, seed=k)
    for k in range(3):
        tx = -0.74 + k * 0.74
        ty = -0.32
        b.cyl(tx, ty - 0.03, h - 0.06, 0.016, 0.013, 0.78, "wood_weathered", segs=6)
        b.cyl(tx + 0.02, ty, h - 0.04, 0.013, 0.008, 0.62, "foliage_dark", segs=6)
        for lv in range(5):
            lz = h + 0.06 + lv * 0.11
            for side in range(3):
                ang = side * (2.0 * math.pi / 3.0) + lv * 0.8 + k
                b.leaf_blade(tx + 0.02, ty, lz, ang, 0.24 + 0.08 * (lv % 2), 0.19, 0.095, 0.30, 0.14, "foliage_mid" if lv % 2 == 0 else "foliage_dark", ruffle=0.16)
        for fi in range(4):
            fang = fi * 1.65 + k
            fx = tx + 0.02 + math.cos(fang) * 0.075
            fy = ty + math.sin(fang) * 0.075
            fz = h + 0.18 + fi * 0.085
            b.sphere(fx, fy, fz, 0.030, 0.030, 0.028, "tomato_red", u_segs=8, v_segs=6)
    for k in range(5):
        hx = -0.86 + k * 0.43
        hy = 0.0 + (0.04 if k % 2 == 0 else -0.04)
        _add_rosette(b, hx, hy, h - 0.01, 0.15, 2, ["foliage_mid", "foliage_light"], ruffle=0.22, seed=k + 10)
        if k % 2 == 1:
            _add_flower_head(b, hx, hy, h + 0.17, 0.038, "blossom_yellow", "foliage_dark", n_petals=5)


def build_woodpile(b):
    w, d, h = 2.00, 0.62, 1.24
    for sx in (-w * 0.48, w * 0.48):
        for sy in (-d * 0.40, d * 0.40):
            b.box_z0(sx, sy, 0.0, 0.065, 0.065, h - 0.06, "wood_weathered", bevel=0.005)
        b.box_z0(sx, 0.0, 0.34, 0.05, d - 0.10, 0.06, "wood_timber")
        b.box_z0(sx, 0.0, 0.84, 0.05, d - 0.10, 0.06, "wood_timber")
    b.box_z0(0.0, 0.0, 0.05, w, d - 0.10, 0.055, "wood_weathered", bevel=0.005)
    for row in range(6):
        rz = 0.17 + row * 0.155
        n = 10 if row % 2 == 0 else 9
        for k in range(n):
            lx = -0.84 + k * 0.18 + (0.09 if row % 2 == 1 else 0.0)
            rad = 0.066 + ((k * 3 + row) % 3) * 0.008
            ly = ((k * 7 + row * 5) % 5 - 2) * 0.015
            b.cyl(lx, ly, rz, rad, rad * 0.94, d - 0.05, "wood_bark", segs=8, cap=False, rot=(math.pi * 0.5, 0.0, 0.0), center_z=True)
            for sy in (-1.0, 1.0):
                b.cyl(lx, ly + sy * (d * 0.5 - 0.028), rz, rad * 0.90, rad * 0.90, 0.012, "wood_split", segs=8, rot=(math.pi * 0.5, 0.0, 0.0), center_z=True)
    b.box(0.0, 0.0, h - 0.01, w + 0.18, d + 0.22, 0.045, "slate", bevel=0.006, rot=(0.16, 0.0, 0.0))


def build_compost(b):
    w, d, h = 0.88, 0.88, 0.96
    for sx in (-w * 0.45, w * 0.45):
        for sy in (-d * 0.45, d * 0.45):
            b.box_z0(sx, sy, 0.0, 0.075, 0.075, h, "wood_weathered", bevel=0.006)
    for tier in range(6):
        sz = 0.04 + tier * 0.152
        for sy in (-d * 0.46, d * 0.46):
            if sy > 0 and tier < 2:
                continue
            b.box_z0(0.0, sy, sz, w, 0.032, 0.122, "wood_timber", bevel=0.004)
        for sx in (-w * 0.46, w * 0.46):
            b.box_z0(sx, 0.0, sz, 0.032, d - 0.06, 0.122, "wood_timber", bevel=0.004)
    b.box_z0(0.0, d * 0.465, 0.03, w - 0.12, 0.038, 0.28, "wood_walnut", bevel=0.006)
    b.box_z0(0.0, d * 0.495, 0.16, 0.14, 0.025, 0.03, "cast_iron")
    b.mound(0.0, 0.0, 0.62, w * 0.40, d * 0.40, 0.24, "soil", u_segs=14, v_segs=6, seed=44, roughness=0.16)
    b.mound(0.08, -0.06, 0.78, 0.20, 0.18, 0.08, "leaf_litter", u_segs=10, v_segs=5, seed=45, roughness=0.20)
    b.box(0.0, -0.04, h + 0.02, w + 0.08, d + 0.08, 0.038, "wood_weathered", bevel=0.006, rot=(-0.10, 0.0, 0.0))
    b.box_z0(0.0, d * 0.42, h + 0.04, 0.20, 0.04, 0.035, "cast_iron")


def build_washing_line(b):
    h = 1.82
    b.cyl(0.0, 0.0, 0.0, 0.028, 0.024, h, "steel_galv", segs=10)
    for k in range(4):
        ang = math.pi * 0.25 + k * math.pi * 0.5
        ca, sa = math.cos(ang), math.sin(ang)
        b.cyl_between((0.0, 0.0, 1.15), (ca * 1.42, sa * 1.42, h), 0.014, 0.012, "aluminum", segs=6)
        b.cyl_between((0.0, 0.0, 0.92), (ca * 0.65, sa * 0.65, 1.46), 0.010, 0.010, "aluminum", segs=6)
    for ring_t in (0.45, 0.72, 0.96):
        rad = 1.42 * ring_t
        z = 1.15 + (h - 1.15) * ring_t
        pts = [(rad * math.cos(math.pi * 0.25 + k * math.pi * 0.5), rad * math.sin(math.pi * 0.25 + k * math.pi * 0.5), z) for k in range(5)]
        b.pipe(pts, 0.004, "plastic_white", segs=4, cap=False)


def build_kennel(b):
    w, d, h = 0.94, 0.78, 0.86
    b.box_z0(0.0, 0.0, 0.0, w + 0.04, d + 0.04, 0.06, "wood_weathered", bevel=0.006)
    b.box_z0(0.0, 0.0, 0.06, w - 0.04, d - 0.04, 0.48, "wood_cedar", bevel=0.008)
    for sx in (-w * 0.48, w * 0.48):
        for sy in (-d * 0.48, d * 0.48):
            b.box_z0(sx, sy, 0.06, 0.055, 0.055, 0.48, "wood_walnut", bevel=0.005)
    b.extrude_xz(0.0, 0.0, 0.54, [(-w * 0.48, 0.0), (w * 0.48, 0.0), (0.0, 0.28)], d - 0.04, "wood_cedar")
    roof = [(-w * 0.58, -0.05), (0.0, 0.31), (w * 0.58, -0.05), (w * 0.58, 0.03), (0.0, 0.38), (-w * 0.58, 0.03)]
    b.extrude_xz(0.0, 0.0, 0.53, roof, d + 0.22, "slate")
    b.box_z0(0.0, 0.0, 0.90, 0.07, d + 0.24, 0.04, "wood_walnut", bevel=0.005)
    b.box_z0(0.0, d * 0.485, 0.06, 0.32, 0.06, 0.30, "cavity_dark")
    b.cyl(0.0, d * 0.485, 0.36, 0.16, 0.16, 0.06, "cavity_dark", segs=14, rot=(math.pi * 0.5, 0.0, 0.0), center_z=True)
    b.mound(0.0, d * 0.45, 0.06, 0.15, 0.09, 0.04, "dry_grass", u_segs=10, v_segs=4, seed=91, roughness=0.18)
    b.box_z0(-0.18, d * 0.50, 0.06, 0.045, 0.035, 0.36, "wood_painted_cream", bevel=0.004)
    b.box_z0(0.18, d * 0.50, 0.06, 0.045, 0.035, 0.36, "wood_painted_cream", bevel=0.004)
    b.box_z0(0.0, d * 0.50, 0.52, 0.30, 0.02, 0.09, "wood_oak", bevel=0.004)


def build_bird_bath(b):
    prof = [
        (0.19, 0.0),
        (0.18, 0.05),
        (0.12, 0.10),
        (0.072, 0.18),
        (0.062, 0.56),
        (0.095, 0.62),
        (0.24, 0.69),
        (0.255, 0.74),
        (0.22, 0.745),
        (0.19, 0.68),
        (0.0, 0.665),
    ]
    b.lathe(0.0, 0.0, 0.0, prof, "stone_light", segs=18)
    b.cyl(0.0, 0.0, 0.695, 0.195, 0.195, 0.015, "water", segs=16)


def build_bird_feeder(b):
    b.cyl(0.0, 0.0, 0.0, 0.014, 0.012, 1.72, "cast_iron", segs=8)
    b.pipe([(0.0, 0.0, 1.70), (0.0, 0.05, 1.80), (0.0, 0.14, 1.78), (0.0, 0.16, 1.70)], 0.008, "cast_iron", segs=6)
    b.cyl(0.0, 0.16, 1.32, 0.055, 0.055, 0.30, "glass_clear", segs=12)
    b.cyl(0.0, 0.16, 1.33, 0.046, 0.046, 0.22, "sand", segs=10)
    b.cyl(0.0, 0.16, 1.30, 0.09, 0.075, 0.025, "steel_painted_green", segs=12)
    b.cyl(0.0, 0.16, 1.62, 0.105, 0.015, 0.06, "steel_painted_green", segs=12)
    b.cyl_between((-0.10, 0.16, 1.36), (0.10, 0.16, 1.36), 0.006, 0.006, "wood_oak", segs=6)


def build_coop(b):
    w, d, h = 1.50, 1.00, 1.40
    for sx in (-w * 0.46, w * 0.46):
        for sy in (-d * 0.44, d * 0.44):
            b.box_z0(sx, sy, 0.0, 0.06, 0.06, 1.08, "wood_timber")
    b.box_z0(0.0, 0.0, 0.48, w, d, 0.62, "wood_cedar", bevel=0.008)
    b.extrude_xz(0.0, 0.0, 1.10, [(-w * 0.5, 0.0), (w * 0.5, 0.0), (0.0, 0.30)], d, "wood_cedar")
    roof = [(-w * 0.56, -0.03), (0.0, 0.32), (w * 0.56, -0.03), (w * 0.56, 0.03), (0.0, 0.38), (-w * 0.56, 0.03)]
    b.extrude_xz(0.0, 0.0, 1.08, roof, d + 0.16, "slate")
    b.box_z0(w * 0.58, 0.0, 0.52, 0.26, 0.62, 0.34, "wood_oak", bevel=0.006)
    b.box(w * 0.59, 0.0, 0.88, 0.30, 0.66, 0.03, "slate", rot=(0.0, 0.28, 0.0))
    top, foot = (d * 0.5 + 0.01, 0.52), (d * 0.5 + 0.74, 0.02)
    b.extrude_yz(0.0, 0.0, 0.0, [(top[0], top[1] - 0.03), (foot[0], foot[1] - 0.03), (foot[0], foot[1]), (top[0], top[1])], 0.26, "wood_oak")
    for k in range(1, 6):
        t = k / 6.0
        y, z = top[0] + (foot[0] - top[0]) * t, top[1] + (foot[1] - top[1]) * t
        b.box(0.0, y, z + 0.006, 0.24, 0.022, 0.018, "wood_oak")
    b.box_z0(0.0, d * 0.505, 0.52, 0.24, 0.02, 0.32, "cavity_dark")


def build_pot(b):
    b.lathe(0.0, 0.0, 0.0, [(0.16, 0.0), (0.18, 0.035), (0.155, 0.04), (0.145, 0.02)], "terracotta", segs=18)
    b.lathe(0.0, 0.0, 0.025, [(0.125, 0.0), (0.185, 0.31), (0.208, 0.32), (0.212, 0.38), (0.18, 0.385), (0.165, 0.32)], "terracotta", segs=18)
    b.mound(0.0, 0.0, 0.32, 0.168, 0.168, 0.065, "soil", u_segs=14, v_segs=5, seed=71, roughness=0.14)
    _add_rosette(b, 0.0, 0.0, 0.37, 0.22, 3, ["foliage_dark", "foliage_mid", "foliage_light"], ruffle=0.16, seed=3)
    for k, (sx, sy, sh, pmat) in enumerate([(-0.07, 0.05, 0.24, "blossom_pink"), (0.06, -0.04, 0.28, "blossom_pink"), (0.0, 0.02, 0.32, "blossom_yellow")]):
        b.cyl_between((sx * 0.3, sy * 0.3, 0.36), (sx, sy, 0.36 + sh), 0.008, 0.005, "foliage_dark", segs=5)
        _add_flower_head(b, sx, sy, 0.36 + sh, 0.058, pmat)


def build_pallet(b):
    w, d, h = 1.20, 0.80, 0.144
    for sy in (-0.34, 0.0, 0.34):
        b.box_z0(0.0, sy, 0.0, w, 0.11, 0.022, "wood_pine")
        for sx in (-0.52, 0.0, 0.52):
            b.box_z0(sx, sy, 0.022, 0.14, 0.10, 0.078, "wood_timber")
    for sx in (-0.52, 0.0, 0.52):
        b.box_z0(sx, 0.0, 0.100, 0.14, d, 0.022, "wood_pine")
    for k in range(5):
        sy = -0.34 + k * 0.17
        b.box_z0(0.0, sy, 0.122, w, 0.13, 0.022, "wood_pine", bevel=0.003)


def build_crate(b):
    w, d, h = 0.60, 0.40, 0.30
    b.box_z0(0.0, 0.0, 0.0, w, d, 0.02, "wood_pine")
    for sx in (-w * 0.46, w * 0.46):
        for sy in (-d * 0.44, d * 0.44):
            b.box_z0(sx, sy, 0.02, 0.04, 0.04, h - 0.02, "wood_timber")
    for rz in (0.03, 0.12, 0.21):
        b.box_z0(0.0, -d * 0.48, rz, w, 0.018, 0.075, "wood_pine")
        b.box_z0(0.0, d * 0.48, rz, w, 0.018, 0.075, "wood_pine")
        b.box_z0(-w * 0.48, 0.0, rz, 0.018, d, 0.075, "wood_pine")
        b.box_z0(w * 0.48, 0.0, rz, 0.018, d, 0.075, "wood_pine")


def build_hot_tub(b):
    w, d, h = 2.10, 2.10, 0.90
    b.box_z0(0.0, 0.0, 0.0, w - 0.08, d - 0.08, 0.06, "steel_dark")
    b.box_z0(0.0, 0.0, 0.06, w - 0.10, d - 0.10, 0.40, "acrylic_white")
    for sx in (-1.0, 1.0):
        for sy in (-1.0, 1.0):
            b.box_z0(sx * (w * 0.5 - 0.07), sy * (d * 0.5 - 0.07), 0.06, 0.14, 0.14, h - 0.16, "wood_walnut", bevel=0.014)
    for k in range(5):
        sz = 0.08 + k * 0.145
        for sy in (-d * 0.5 + 0.04, d * 0.5 - 0.04):
            b.box_z0(0.0, sy, sz, w - 0.24, 0.08, 0.135, "wood_cedar", bevel=0.006)
        for sx in (-w * 0.5 + 0.04, w * 0.5 - 0.04):
            b.box_z0(sx, 0.0, sz, 0.08, d - 0.24, 0.135, "wood_cedar", bevel=0.006)
    rim_t = 0.18
    b.box_z0(0.0,  d * 0.5 - rim_t * 0.5, h - 0.10, w + 0.04, rim_t, 0.10, "acrylic_white", bevel=0.025, segs=2)
    b.box_z0(0.0, -d * 0.5 + rim_t * 0.5, h - 0.10, w + 0.04, rim_t, 0.10, "acrylic_white", bevel=0.025, segs=2)
    b.box_z0(-w * 0.5 + rim_t * 0.5, 0.0, h - 0.10, rim_t, d - rim_t * 2.0 + 0.04, 0.10, "acrylic_white", bevel=0.025, segs=2)
    b.box_z0( w * 0.5 - rim_t * 0.5, 0.0, h - 0.10, rim_t, d - rim_t * 2.0 + 0.04, 0.10, "acrylic_white", bevel=0.025, segs=2)
    for sx in (-w * 0.5 + 0.09, w * 0.5 - 0.09):
        for sy in (-d * 0.5 + 0.09, d * 0.5 - 0.09):
            b.box_z0(sx, sy, h - 0.08, 0.22, 0.22, 0.08, "acrylic_white", bevel=0.03)
    b.box_z0(0.0, 0.0, 0.42, w - rim_t * 2.0, d - rim_t * 2.0, 0.14, "acrylic_white", bevel=0.02)
    b.box_z0(0.0,  d * 0.5 - rim_t - 0.14, 0.54, w - rim_t * 2.0 - 0.04, 0.28, 0.06, "acrylic_white", bevel=0.015)
    b.box_z0(0.0, -d * 0.5 + rim_t + 0.14, 0.54, w - rim_t * 2.0 - 0.04, 0.28, 0.06, "acrylic_white", bevel=0.015)
    b.box_z0(0.0, 0.0, h - 0.16, w - rim_t * 2.0 + 0.04, d - rim_t * 2.0 + 0.04, 0.03, "water_pool")
    for sx in (-0.56, 0.56):
        b.box_z0(sx, -0.92, h - 0.01, 0.30, 0.10, 0.045, "rubber_black", bevel=0.012)
    b.box_z0(0.0, d * 0.5 - 0.08, h - 0.005, 0.22, 0.09, 0.025, "screen_dark", bevel=0.004)
    b.box_z0(0.0, d * 0.5 + 0.24, 0.0, 0.94, 0.44, 0.20, "wood_walnut", bevel=0.01)
    b.box_z0(0.0, d * 0.5 + 0.12, 0.20, 0.94, 0.22, 0.22, "wood_cedar", bevel=0.01)


def build_pet_bowl(b):
    prof = [
        (0.11, 0.0),
        (0.092, 0.065),
        (0.082, 0.065),
        (0.076, 0.018),
        (0.0, 0.018),
    ]
    b.lathe(0.0, 0.0, 0.0, prof, "steel_brushed", segs=18)
    b.cyl(0.0, 0.0, 0.022, 0.078, 0.080, 0.028, "wood_weathered", segs=14)


def build_grease_trap(b):
    b.box_z0(0.0, 0.0, 0.0, 0.64, 0.64, 0.016, "concrete", bevel=0.004)
    b.box_z0(0.0, 0.0, 0.014, 0.56, 0.56, 0.016, "steel_dark", bevel=0.004)
    for sx in (-0.18, 0.18):
        b.box_z0(sx, 0.0, 0.030, 0.08, 0.024, 0.010, "steel_galv")


def build_loading_dock(b):
    w, d, h = 4.00, 3.00, 1.20
    b.box_z0(0.0, 0.0, 0.0, w, d, h, "concrete", bevel=0.018)
    b.box_z0(0.0, 0.20, h - 0.02, 2.20, 2.20, 0.035, "steel_dark")
    b.box_z0(0.0, d * 0.502, h - 0.08, w, 0.02, 0.08, "hazard_yellow")
    for sx in (-1.25, 1.25):
        b.box_z0(sx, d * 0.5 + 0.06, h - 0.42, 0.26, 0.12, 0.36, "rubber_black", bevel=0.012)
    for sx in (-1.88, 1.88):
        b.cyl(sx, -d * 0.42, h, 0.03, 0.03, 1.00, "steel_painted_yellow", segs=8)
        b.cyl(sx, d * 0.42, h, 0.03, 0.03, 1.00, "steel_painted_yellow", segs=8)
        b.cyl_between((sx, -d * 0.42, h + 0.96), (sx, d * 0.42, h + 0.96), 0.024, 0.024, "steel_painted_yellow", segs=6)


def build_swing(b):
    w, d, h = 3.00, 1.80, 2.40
    for sx in (-w * 0.5, w * 0.5):
        b.cyl_between((sx, -d * 0.5, 0.0), (sx, 0.0, h), 0.044, 0.044, "steel_painted_blue", segs=10)
        b.cyl_between((sx, d * 0.5, 0.0), (sx, 0.0, h), 0.044, 0.044, "steel_painted_blue", segs=10)
        b.cyl_between((sx, -d * 0.30, 0.96), (sx, d * 0.30, 0.96), 0.026, 0.026, "steel_painted_blue", segs=8)
    b.cyl_between((-w * 0.5 - 0.10, 0.0, h), (w * 0.5 + 0.10, 0.0, h), 0.048, 0.048, "steel_painted_red", segs=10)
    for cx in (-0.68, 0.68):
        for dx in (-0.21, 0.21):
            b.cyl_between((cx + dx, 0.0, h - 0.02), (cx + dx, 0.0, 0.44), 0.008, 0.008, "steel_galv", segs=6)
        b.box_z0(cx, 0.0, 0.42, 0.46, 0.19, 0.035, "rubber_black", bevel=0.008)


def build_slide(b):
    w, d, h = 0.80, 4.00, 1.75
    py = -1.30
    for sx in (-0.36, 0.36):
        b.cyl(sx, py - 0.36, 0.0, 0.035, 0.035, h + 0.62, "steel_painted_blue", segs=8)
        b.cyl(sx, py + 0.36, 0.0, 0.035, 0.035, h + 0.62, "steel_painted_blue", segs=8)
        b.cyl_between((sx, py - 0.36, h + 0.60), (sx, py + 0.36, h + 0.60), 0.025, 0.025, "steel_painted_blue", segs=6)
        b.cyl_between((sx, py - 0.36, h), (sx, py - 0.96, 0.0), 0.026, 0.026, "steel_painted_blue", segs=6)
    b.box_z0(0.0, py, h - 0.05, 0.78, 0.78, 0.06, "wood_oak", bevel=0.008)
    for k in range(6):
        t = (k + 1) / 7.0
        b.box_z0(0.0, py - 0.96 + t * 0.60, t * h, 0.66, 0.08, 0.03, "steel_painted_yellow")
    chute = [(-0.28, 0.0), (0.28, 0.0), (0.28, 0.14), (0.23, 0.14), (0.23, 0.04), (-0.23, 0.04), (-0.23, 0.14), (-0.28, 0.14)]
    b.extrude_xz(0.0, 0.25, 0.98, chute, 2.55, "steel_brushed", rot=(-0.56, 0.0, 0.0))
    b.extrude_xz(0.0, 1.62, 0.24, chute, 0.64, "steel_brushed")
    b.cyl(0.0, 1.72, 0.0, 0.03, 0.03, 0.26, "steel_painted_blue", segs=8)


def build_seesaw(b):
    b.box_z0(0.0, 0.0, 0.0, 0.42, 0.42, 0.05, "steel_dark")
    for sy in (-0.12, 0.12):
        b.cyl_between((0.0, sy, 0.04), (0.0, sy, 0.56), 0.035, 0.035, "steel_painted_red", segs=8)
    b.cyl(0.0, 0.0, 0.54, 0.024, 0.024, 0.34, "steel_galv", segs=8, rot=(math.pi * 0.5, 0.0, 0.0), center_z=True)
    b.box(0.0, 0.0, 0.58, 3.00, 0.24, 0.08, "wood_oak", bevel=0.01, rot=(0.0, 0.14, 0.0))
    for sx in (-1.30, 1.30):
        sz = 0.58 - sx * math.sin(0.14)
        b.box_z0(sx, 0.0, sz + 0.04, 0.32, 0.26, 0.04, "plastic_blue", bevel=0.008)
        hx = sx * 0.74
        hz = 0.58 - hx * math.sin(0.14)
        b.pipe([(hx, -0.10, hz + 0.04), (hx, -0.10, hz + 0.22), (hx, 0.10, hz + 0.22), (hx, 0.10, hz + 0.04)], 0.014, "steel_painted_yellow", segs=6)


def build_springer(b):
    b.cyl(0.0, 0.0, 0.0, 0.16, 0.16, 0.03, "steel_dark", segs=12)
    pts = []
    for i in range(25):
        t = i / 24.0
        ang = t * 3.0 * 2.0 * math.pi
        pts.append((0.095 * math.cos(ang), 0.095 * math.sin(ang), 0.04 + t * 0.34))
    b.pipe(pts, 0.018, "steel_painted_yellow", segs=6)
    b.box_z0(0.0, 0.0, 0.38, 0.22, 0.76, 0.22, "plastic_red", bevel=0.04, segs=2)
    b.box_z0(0.0, 0.26, 0.56, 0.18, 0.22, 0.24, "plastic_red", bevel=0.03)
    b.cyl_between((-0.18, 0.24, 0.72), (0.18, 0.24, 0.72), 0.016, 0.016, "steel_dark", segs=6)
    b.cyl_between((-0.18, 0.08, 0.42), (0.18, 0.08, 0.42), 0.014, 0.014, "steel_dark", segs=6)


def build_sandpit(b):
    w, d, h = 3.00, 3.00, 0.30
    b.box_z0(0.0, -d * 0.5 + 0.08, 0.0, w, 0.16, h, "wood_timber", bevel=0.012)
    b.box_z0(0.0, d * 0.5 - 0.08, 0.0, w, 0.16, h, "wood_timber", bevel=0.012)
    b.box_z0(-w * 0.5 + 0.08, 0.0, 0.0, 0.16, d - 0.32, h, "wood_timber", bevel=0.012)
    b.box_z0(w * 0.5 - 0.08, 0.0, 0.0, 0.16, d - 0.32, h, "wood_timber", bevel=0.012)
    for sx in (-1.0, 1.0):
        for sy in (-1.0, 1.0):
            b.box_z0(sx * (w * 0.5 - 0.24), sy * (d * 0.5 - 0.24), h - 0.04, 0.44, 0.44, 0.05, "wood_oak", bevel=0.008)
    b.box_z0(0.0, 0.0, 0.0, w - 0.28, d - 0.28, h - 0.07, "sand")
    b.sphere(-0.4, 0.3, h - 0.06, 0.55, 0.48, 0.08, "sand", u_segs=10, v_segs=5, hemi=1)
    b.sphere(0.5, -0.4, h - 0.06, 0.45, 0.52, 0.07, "sand", u_segs=10, v_segs=5, hemi=1)


def build_climbing_frame(b):
    w, d, h = 2.00, 2.00, 2.00
    for sx in (-w * 0.5, w * 0.5):
        for sy in (-d * 0.5, d * 0.5):
            b.cyl(sx, sy, 0.0, 0.032, 0.032, h, "steel_painted_red", segs=8)
    for sy in (-d * 0.5, d * 0.5):
        for kz in range(1, 5):
            b.cyl_between((-w * 0.5, sy, kz * 0.5), (w * 0.5, sy, kz * 0.5), 0.022, 0.022, "steel_painted_yellow", segs=6)
    for sx in (-w * 0.5, w * 0.5):
        b.cyl_between((sx, -d * 0.5, h), (sx, d * 0.5, h), 0.028, 0.028, "steel_painted_blue", segs=6)
    for k in range(5):
        y = -d * 0.4 + k * (d * 0.8 / 4.0)
        b.cyl_between((-w * 0.5, y, h), (w * 0.5, y, h), 0.020, 0.020, "steel_painted_blue", segs=6)


def build_goal(b):
    w, d, h = 7.32, 2.00, 2.44
    for sx in (-w * 0.5, w * 0.5):
        b.cyl(sx, 0.0, 0.0, 0.06, 0.06, h, "steel_painted_white", segs=10)
        b.pipe([(sx, 0.0, h), (sx, -0.75, h - 0.04), (sx, -d, 0.02), (sx, 0.0, 0.02)], 0.032, "steel_painted_white", segs=8)
    b.cyl_between((-w * 0.5, 0.0, h), (w * 0.5, 0.0, h), 0.06, 0.06, "steel_painted_white", segs=10)
    b.cyl_between((-w * 0.5, -d, 0.03), (w * 0.5, -d, 0.03), 0.032, 0.032, "steel_painted_white", segs=8)
    b.cyl_between((-w * 0.5, -0.75, h - 0.04), (w * 0.5, -0.75, h - 0.04), 0.026, 0.026, "steel_painted_white", segs=8)
    profile = [(0.0, h - 0.05), (-0.75, h - 0.09), (-1.03, h * 0.66), (-1.42, h * 0.34), (-d, 0.06)]
    cord, r = "fabric_cream", 0.0055
    lengths = [0.0]
    for p, q in zip(profile, profile[1:]):
        lengths.append(lengths[-1] + math.hypot(q[0] - p[0], q[1] - p[1]))

    def at(s):
        for i in range(len(profile) - 1):
            if s <= lengths[i + 1] + 1e-9:
                t = (s - lengths[i]) / (lengths[i + 1] - lengths[i])
                p, q = profile[i], profile[i + 1]
                return p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t
        return profile[-1]

    pitch = 0.24
    cols, rows = round(w / pitch), round(lengths[-1] / pitch)
    for i in range(cols + 1):
        x = -w * 0.5 + w * i / cols
        for p, q in zip(profile, profile[1:]):
            b.cyl_between((x, p[0], p[1]), (x, q[0], q[1]), r, r, cord, segs=3, cap=False)
    for j in range(1, rows):
        y, z = at(lengths[-1] * j / rows)
        b.cyl_between((-w * 0.5, y, z), (w * 0.5, y, z), r, r, cord, segs=3, cap=False)
        for sx in (-w * 0.5, w * 0.5):
            b.cyl_between((sx, y, z), (sx, 0.0, z), r, r, cord, segs=3, cap=False)
    for sx in (-w * 0.5, w * 0.5):
        for k in range(1, 8):
            y = -d * k / 8.0
            top = next(p[1] + (q[1] - p[1]) * (y - p[0]) / (q[0] - p[0]) for p, q in zip(profile, profile[1:]) if q[0] <= y <= p[0])
            b.cyl_between((sx, y, 0.03), (sx, y, top), r, r, cord, segs=3, cap=False)


def build_basketball_hoop(b):
    h = 3.05
    b.box_z0(0.0, -0.82, 0.0, 0.40, 0.40, 0.12, "concrete")
    b.box_z0(0.0, -0.82, 0.12, 0.15, 0.15, h + 0.36, "steel_dark", bevel=0.01)
    b.cyl_between((0.0, -0.82, h + 0.34), (0.0, -0.22, h + 0.34), 0.055, 0.055, "steel_dark", segs=8)
    b.cyl_between((0.0, -0.82, h - 0.12), (0.0, -0.22, h + 0.28), 0.035, 0.035, "steel_dark", segs=6)
    b.box_z0(0.0, -0.20, h - 0.15, 1.80, 0.04, 1.06, "steel_painted_white", bevel=0.008)
    b.box_z0(0.0, -0.178, h - 0.10, 1.68, 0.012, 0.96, "glass_clear")
    b.box_z0(0.0, -0.168, h + 0.02, 0.58, 0.01, 0.45, "sign_red")
    b.box_z0(0.0, -0.162, h + 0.06, 0.50, 0.01, 0.37, "glass_clear")
    b.torus(0.0, 0.07, h, 0.23, 0.016, "plastic_orange", maj_segs=18, min_segs=6)
    b.cyl(0.0, 0.07, h - 0.40, 0.14, 0.22, 0.40, "glass_frosted", segs=12, cap=False)


def build_table_tennis(b):
    w, d, h = 2.74, 1.525, 0.76
    b.box_z0(0.0, 0.0, 0.0, 0.48, d * 0.78, h - 0.06, "concrete", bevel=0.015)
    b.box_z0(0.0, 0.0, h - 0.06, w, d, 0.06, "steel_painted_green", bevel=0.008)
    b.box_z0(0.0, 0.0, h + 0.001, w - 0.06, 0.02, 0.004, "sign_white")
    for sy in (-d * 0.5 + 0.03, d * 0.5 - 0.03):
        b.box_z0(0.0, sy, h + 0.001, w - 0.04, 0.025, 0.004, "sign_white")
    for sx in (-w * 0.5 + 0.03, w * 0.5 - 0.03):
        b.box_z0(sx, 0.0, h + 0.001, 0.025, d - 0.04, 0.004, "sign_white")
    b.box_z0(0.0, 0.0, h, 0.022, d + 0.08, 0.155, "mesh_dark")
    b.box_z0(0.0, 0.0, h + 0.148, 0.028, d + 0.10, 0.016, "sign_white")


def build_fitness_station(b):
    for sx in (-1.0, 0.0, 1.0):
        ph = 2.25 if sx <= 0.0 else 1.55
        b.cyl(sx, 0.0, 0.0, 0.055, 0.055, ph, "steel_painted_green", segs=10)
        b.sphere(sx, 0.0, ph, 0.056, 0.056, 0.035, "steel_dark", u_segs=8, v_segs=5, hemi=1)
    b.cyl_between((-1.0, 0.0, 2.15), (0.0, 0.0, 2.15), 0.022, 0.022, "steel_brushed", segs=8)
    b.cyl_between((0.0, 0.0, 1.42), (1.0, 0.0, 1.42), 0.022, 0.022, "steel_brushed", segs=8)
    b.cyl_between((0.0, -0.26, 1.25), (1.0, -0.26, 1.25), 0.022, 0.022, "steel_brushed", segs=8)
    b.cyl_between((0.0, 0.26, 1.25), (1.0, 0.26, 1.25), 0.022, 0.022, "steel_brushed", segs=8)


def build_trampoline(b):
    r, h = 1.83, 0.90
    b.ring(0.0, 0.0, h - 0.05, r, r - 0.26, 0.055, "plastic_blue", segs=24)
    b.cyl(0.0, 0.0, h - 0.03, r - 0.25, r - 0.25, 0.025, "rubber_black", segs=24)
    for k in range(6):
        ang = 2.0 * math.pi * k / 6.0
        ca, sa = math.cos(ang), math.sin(ang)
        b.cyl(ca * (r - 0.06), sa * (r - 0.06), 0.0, 0.026, 0.026, h - 0.04, "steel_galv", segs=8)
        b.cyl(ca * r, sa * r, h, 0.022, 0.020, 1.65, "steel_dark", segs=8)
    b.torus(0.0, 0.0, h + 1.65, r, 0.018, "steel_galv", maj_segs=24, min_segs=6)


def build_play_set(b):
    w, h = 5.0, 2.80
    tx = -1.75
    for sx in (tx - 0.72, tx + 0.72):
        for sy in (-0.60, 0.60):
            b.box_z0(sx, sy, 0.0, 0.11, 0.11, h - 0.56, "wood_timber", bevel=0.008)
    b.box_z0(tx, 0.0, 1.20, 1.54, 1.26, 0.07, "wood_oak", bevel=0.008)
    for sy in (-0.60, 0.60):
        b.box_z0(tx, sy, 1.84, 1.52, 0.06, 0.06, "wood_timber")
        for k in range(5):
            b.box_z0(tx - 0.48 + k * 0.24, sy, 1.26, 0.055, 0.026, 0.58, "wood_oak")
    roof = [(-0.88, 0.0), (0.0, 0.62), (0.88, 0.0), (0.88, 0.05), (0.0, 0.67), (-0.88, 0.05)]
    b.extrude_xz(tx, 0.0, h - 0.62, roof, 1.50, "fabric_olive")
    b.box_z0(tx, 0.0, h + 0.01, 0.09, 1.54, 0.06, "wood_timber")
    for sx in (tx - 0.26, tx + 0.26):
        b.cyl_between((sx, -0.60, 1.22), (sx, -1.16, 0.0), 0.03, 0.03, "wood_timber", segs=4)
    for k in range(4):
        b.box_z0(tx, -0.70 - k * 0.11, 1.02 - k * 0.24, 0.52, 0.05, 0.035, "wood_oak")
    b.pipe([(tx, 0.60, 1.20), (tx, 1.55, 0.42), (tx, 2.05, 0.12)], 0.19, "plastic_yellow", segs=8)
    b.cyl_between((tx + 0.72, 0.0, h - 0.58), (2.42, 0.0, h - 0.58), 0.055, 0.055, "wood_timber", segs=4)
    b.cyl_between((2.42, 0.0, h - 0.58), (2.42, -0.96, 0.0), 0.052, 0.052, "wood_timber", segs=4)
    b.cyl_between((2.42, 0.0, h - 0.58), (2.42, 0.96, 0.0), 0.052, 0.052, "wood_timber", segs=4)
    for cx, mat in ((0.05, "plastic_red"), (1.25, "plastic_blue")):
        for dx in (-0.20, 0.20):
            b.cyl_between((cx + dx, 0.0, h - 0.58), (cx + dx, 0.0, 0.54), 0.008, 0.008, "steel_galv", segs=6)
        b.box_z0(cx, 0.0, 0.52, 0.44, 0.18, 0.035, mat, bevel=0.008)


def build_den_drey(b):
    b.mound(0.0, 0.0, 0.02, 0.33, 0.32, 0.48, "twig", u_segs=16, v_segs=8, seed=201, roughness=0.20)
    b.sphere(0.0, -0.02, 0.24, 0.28, 0.26, 0.22, "wood_bark", u_segs=14, v_segs=8)
    for k in range(32):
        ang = 2.0 * math.pi * k / 32.0
        z0 = 0.05 + (k % 5) * 0.085
        z1 = 0.14 + ((k + 2) % 5) * 0.095
        r0 = 0.30 + (k % 3) * 0.04
        r1 = 0.33 + ((k + 1) % 3) * 0.05
        p0 = (math.cos(ang) * r0, math.sin(ang) * r0, z0)
        p1 = (math.cos(ang + 1.05) * r1, math.sin(ang + 1.05) * r1, z1)
        b.cyl_between(p0, p1, 0.014, 0.008, "twig" if k % 2 == 0 else "wood_bark", segs=5)
    for k in range(14):
        ang = 2.0 * math.pi * k / 14.0
        pz = 0.22 + (k % 4) * 0.07
        rad = 0.29
        if math.sin(ang) > 0.55 and pz < 0.36:
            continue
        b.leaf_blade(math.cos(ang) * rad, math.sin(ang) * rad, pz, ang, 0.25 + (k % 3) * 0.15, 0.18, 0.09, 0.22, 0.14, "leaf_litter" if k % 3 != 0 else "foliage_dark", ruffle=0.14, segs_l=3)
    b.mound(-0.14, -0.10, 0.34, 0.18, 0.16, 0.12, "moss", u_segs=10, v_segs=5, seed=205, roughness=0.22)
    b.torus(0.0, 0.30, 0.24, 0.125, 0.036, "twig", maj_segs=14, min_segs=6, rot=(math.pi * 0.5, 0.0, 0.0))
    b.cyl(0.0, 0.28, 0.24, 0.115, 0.105, 0.14, "cavity_dark", segs=14, rot=(math.pi * 0.5, 0.0, 0.0), center_z=True)
    for k in range(8):
        ang = -0.8 + k * 0.22
        b.cyl_between((math.sin(ang) * 0.09, 0.30, 0.17), (math.sin(ang) * 0.14, 0.38, 0.15 + (k % 2) * 0.03), 0.007, 0.004, "dry_grass", segs=4)


def build_den_hollow(b):
    cx, cz = 0.0, 0.30
    rx, rz = 0.145, 0.21
    n_u, n_v = 24, 14
    mi = b.mat_idx("wood_bark")
    rings = []
    for i in range(n_u):
        a = 2.0 * math.pi * i / n_u
        wob = 1.0 + 0.055 * math.sin(a * 3.0 + 0.4) + 0.035 * math.cos(a * 2.0 - 0.3)
        ca, sa = math.cos(a), math.sin(a)
        row = []
        for j in range(n_v):
            v = 2.0 * math.pi * j / n_v
            cv, sv = math.cos(v), math.sin(v)
            flare = 1.0 + 0.26 * max(0.0, -sv)
            rad_x = rx * wob * flare
            rad_z = rz * wob * flare
            lip_r = 0.044 + 0.018 * max(0.0, -sv)
            px = ca * (rad_x + lip_r * cv)
            pz = cz + sa * (rad_z + lip_r * cv)
            py = -0.025 + 0.088 * sv - 0.065 * (px / (rx * 1.15)) ** 2
            row.append(b.bm.verts.new((px, py, pz)))
        rings.append(row)
    for i in range(n_u):
        ni = (i + 1) % n_u
        for j in range(n_v):
            nj = (j + 1) % n_v
            try:
                f = b.bm.faces.new((rings[i][j], rings[ni][j], rings[ni][nj], rings[i][nj]))
                f.material_index = mi
                f.smooth = True
            except ValueError:
                pass
    b.sphere(cx, -0.055, cz, rx * 0.96, 0.045, rz * 0.96, "cavity_dark", u_segs=20, v_segs=10)
    b.mound(cx, 0.022, 0.115, 0.112, 0.068, 0.026, "wood_bark", u_segs=12, v_segs=5, seed=304, roughness=0.14)
    b.mound(cx, 0.006, 0.128, 0.092, 0.062, 0.022, "dry_grass", u_segs=10, v_segs=4, seed=303, roughness=0.18)
    b.mound(-0.155, -0.015, 0.14, 0.075, 0.055, 0.042, "moss", u_segs=8, v_segs=4, seed=301, roughness=0.18)
    b.mound(0.145, -0.02, 0.46, 0.068, 0.05, 0.036, "moss", u_segs=8, v_segs=4, seed=302, roughness=0.18)
    for fx, fy, fz, fr in [(-0.155, -0.045, 0.40, 0.046), (0.155, -0.052, 0.22, 0.038)]:
        b.sphere(fx, fy, fz, fr, fr * 0.68, fr * 0.24, "fungus", u_segs=9, v_segs=4, hemi=1)


def build_den_nest(b):
    b.mound(0, -.035, 0, .35, .29, .042, "twig", seed=401)
    b.mound(.02, -.015, .018, .245, .205, .030, "leaf_litter", seed=402)
    for k in range(14):
        a = math.tau*k/14
        x, y = .285*math.cos(a), .225*math.sin(a)-.04
        height = .053+.065*math.cos(a)**2-.010*math.sin(a)+.012*math.cos(5*a)
        b.mound(x, y, .002, .120, .107, height, "twig", u_segs=8, v_segs=3, seed=410+k)
        for i in range(2):
            r = .26+i*.044
            path = []
            for j in range(3):
                t = a+.31*(j-1)+i*.09
                z = height*(.86+.12*math.sin(k+j+i))-.018*abs(j-1)
                path.append((r*math.cos(t), .82*r*math.sin(t)-.04, z))
            b.pipe(path, .009, "dry_grass" if i == 1 else "twig", segs=5, r_end=.003)
        b.leaf_blade(x, y, height*.84, a+.8, .22, .106, .051, .32, .13, "leaf_litter", ruffle=.12)


def build_den_under(b):
    b.mound(0.0, 0.30, 0.0, 0.56, 0.36, 0.042, "soil", u_segs=16, v_segs=5, seed=501, roughness=0.14)
    b.box_z0(-0.48, -0.02, 0.0, 0.34, 0.56, 0.30, "stone_dark", bevel=0.016)
    b.box_z0(0.48, -0.02, 0.0, 0.34, 0.56, 0.30, "stone_dark", bevel=0.016)
    b.box_z0(0.0, -0.26, 0.0, 1.24, 0.16, 0.32, "stone_dark", bevel=0.014)
    b.rock(-0.56, 0.22, 0.11, 0.17, 0.16, 0.13, "stone_light", seed=511)
    b.rock(0.56, 0.20, 0.10, 0.16, 0.15, 0.12, "stone_light", seed=512)
    b.box_z0(0.0, 0.22, 0.28, 1.32, 0.18, 0.10, "wood_timber", bevel=0.012)
    for px in (-0.44, -0.15, 0.15, 0.44):
        b.box_z0(px, 0.02, 0.37, 0.28, 0.64, 0.045, "wood_weathered", bevel=0.008)
    b.box_z0(0.0, -0.06, 0.29, 1.32, 0.54, 0.08, "stone_light", bevel=0.014)
    b.mound(-0.28, 0.02, 0.39, 0.26, 0.18, 0.06, "moss", u_segs=10, v_segs=5, seed=513, roughness=0.20)
    b.mound(0.32, 0.06, 0.39, 0.22, 0.16, 0.055, "moss", u_segs=10, v_segs=5, seed=514, roughness=0.20)
    b.box_z0(0.0, -0.04, 0.005, 0.62, 0.42, 0.015, "cavity_dark")
    b.box_z0(0.0, -0.18, 0.01, 0.62, 0.08, 0.28, "cavity_dark")
    b.box_z0(-0.30, -0.02, 0.01, 0.04, 0.40, 0.28, "cavity_dark")
    b.box_z0(0.30, -0.02, 0.01, 0.04, 0.40, 0.28, "cavity_dark")
    b.box_z0(0.0, -0.02, 0.26, 0.62, 0.40, 0.04, "cavity_dark")
    b.mound(0.0, 0.08, 0.01, 0.26, 0.18, 0.068, "dry_grass", u_segs=12, v_segs=5, seed=515, roughness=0.22)
    for k in range(12):
        ang = -1.3 + k * 0.24
        lx = math.sin(ang) * (0.16 + (k % 3) * 0.12)
        ly = 0.26 + (k % 4) * 0.08
        b.leaf_blade(lx, ly, 0.04, ang * 1.8, 0.14, 0.11, 0.055, 0.16, 0.16, "leaf_litter" if k % 3 != 0 else "dry_grass", ruffle=0.10, segs_l=3)
    for p0, p1 in [((-0.26, 0.36, 0.02), (-0.06, 0.52, 0.02)), ((0.18, 0.34, 0.02), (0.38, 0.50, 0.02))]:
        b.cyl_between(p0, p1, 0.010, 0.006, "twig", segs=5)


def build_cargo_food(b):
    b.sphere(0.06, -0.04, 0.0, 0.30, 0.28, 0.27, "tomato_red", u_segs=14, v_segs=8)
    b.cyl_between((0.06, -0.04, 0.22), (0.10, 0.02, 0.36), 0.026, 0.016, "twig", segs=6)
    b.leaf_blade(0.08, -0.01, 0.26, 0.55, 0.28, 0.16, 0.10, 0.04, 0.10, "foliage_mid", ruffle=0.05, segs_l=4)
    b.sphere(-0.18, 0.12, -0.04, 0.19, 0.16, 0.17, "wood_oak", u_segs=12, v_segs=6, rot=(0.2, 0.3, -0.4))
    b.sphere(-0.25, 0.15, 0.03, 0.18, 0.17, 0.11, "wood_timber", u_segs=12, v_segs=5, rot=(0.2, 0.3, -0.4))
    b.cyl_between((-0.34, 0.18, 0.10), (-0.38, 0.20, 0.18), 0.024, 0.014, "twig", segs=5)


def build_cargo_bedding(b):
    b.sphere(0.0, 0.0, 0.0, 0.11, 0.30, 0.10, "straw", u_segs=12, v_segs=8)
    for k in range(18):
        ring = k % 6
        ang = ring * math.pi / 3.0 + (k // 6) * 0.5
        rad = 0.045 + 0.035 * ((k * 7) % 3) / 2.0
        x, z = math.cos(ang) * rad, math.sin(ang) * rad * 0.9
        lean = ((k * 5) % 7 - 3) * 0.012
        y0 = -(0.40 + 0.06 * ((k * 3) % 4) / 3.0)
        y1 = 0.40 + 0.06 * ((k * 11) % 4) / 3.0
        mat = "straw_pale" if k % 3 == 0 else ("dry_grass" if k % 5 == 0 else "straw")
        b.cyl_between((x - lean, y0, z + lean), (x * 1.15 + lean, y1, z * 1.1 - lean), 0.017, 0.012, mat, segs=6)
    for s in (-1.0, 1.0):
        for k in range(5):
            ang = k * 2.0 * math.pi / 5.0 + (0.3 if s > 0 else 0.0)
            tip = (math.cos(ang) * 0.13, s * 0.50, math.sin(ang) * 0.11)
            b.cyl_between((math.cos(ang) * 0.06, s * 0.30, math.sin(ang) * 0.05), tip, 0.012, 0.004, "straw_pale" if k % 2 else "straw", segs=5)
    b.cyl_between((0.0, -0.035, 0.0), (0.0, 0.035, 0.0), 0.118, 0.118, "twig", segs=12)


def build_cargo_leaf_litter(b):
    b.sphere(0.0, 0.0, 0.0, 0.11, 0.27, 0.09, "leaf_litter", u_segs=12, v_segs=8)
    fronds = [
        (-0.05, 0.03, -0.42, 0.44, 0.10),
        (0.05, -0.02, -0.40, 0.46, -0.08),
        (0.00, 0.07, -0.38, 0.40, 0.00),
        (-0.03, -0.06, -0.44, 0.38, 0.14),
        (0.06, 0.05, -0.36, 0.42, -0.12),
    ]
    for k, (x, z, y0, y1, lean) in enumerate(fronds):
        b.cyl_between((x, y0, z), (x + lean * 0.3, y1, z + 0.02), 0.009, 0.005, "bracken_stalk", segs=5)
        n = 7
        for t in range(n):
            u = (t + 0.5) / n
            y = y0 + (y1 - y0) * (0.15 + 0.8 * u)
            ln = 0.11 * (1.0 - 0.55 * u) + 0.03
            for side in (-1.0, 1.0):
                yaw = 0.35 if side > 0 else math.pi - 0.35
                mat = "bracken" if (k + t) % 3 else "bracken_dark"
                b.leaf_blade(x + lean * 0.3 * u, y, z + 0.01, yaw, 0.18, ln, 0.035, 0.08, 0.03, mat, ruffle=0.15, segs_l=3)
    for k in range(12):
        ang = k * 2.39996
        y = -0.26 + 0.52 * ((k * 5) % 12) / 11.0
        r = 0.09 + 0.02 * (k % 3)
        mat = "leaf_litter" if k % 3 else "dry_grass"
        b.leaf_blade(math.cos(ang) * r, y, math.sin(ang) * r * 0.8, ang, 0.3 + 0.1 * (k % 4), 0.12, 0.08, 0.05, 0.06, mat, ruffle=0.2, segs_l=3)
    b.cyl_between((0.0, -0.03, 0.0), (0.0, 0.03, 0.0), 0.112, 0.112, "twig", segs=12)


def build_cargo_brushwood(b):
    sticks = [
        ((-0.03, -0.24, -0.02), (0.04, 0.22, 0.03), 0.018, 0.011, "twig"),
        ((0.04, -0.21, 0.02), (-0.03, 0.24, -0.01), 0.016, 0.010, "wood_bark"),
        ((-0.05, -0.19, 0.04), (0.05, 0.20, -0.03), 0.015, 0.010, "twig"),
        ((0.01, -0.25, -0.05), (-0.02, 0.23, 0.05), 0.017, 0.010, "wood_bark"),
        ((0.06, -0.18, -0.01), (-0.05, 0.21, 0.04), 0.014, 0.009, "twig"),
        ((-0.06, -0.20, -0.03), (0.03, 0.22, -0.05), 0.015, 0.009, "wood_bark"),
        ((0.00, -0.22, 0.06), (0.02, 0.19, 0.04), 0.013, 0.009, "twig"),
    ]
    for p0, p1, r0, r1, mat in sticks:
        b.cyl_between(p0, p1, r0, r1, mat, segs=6)
    for k in range(3):
        s = -1.0 if k % 2 == 0 else 1.0
        b.cyl_between((0.0, s * 0.17, 0.0), (s * 0.05, s * 0.26, (k - 1) * 0.04), 0.012, 0.004, "twig", segs=5)
    b.sphere(0.0, -0.02, 0.0, 0.07, 0.05, 0.06, "soil", u_segs=8, v_segs=5)
    roots = [
        ((0.0, -0.02, 0.0), (0.07, -0.10, -0.05), 0.009, 0.003),
        ((0.0, -0.02, 0.0), (-0.08, -0.07, 0.04), 0.008, 0.003),
        ((0.0, -0.02, 0.0), (0.05, 0.05, 0.07), 0.008, 0.003),
        ((0.0, -0.02, 0.0), (-0.06, 0.03, -0.07), 0.009, 0.003),
        ((0.0, -0.02, 0.0), (0.02, -0.12, 0.06), 0.007, 0.002),
        ((0.0, -0.02, 0.0), (-0.03, 0.08, 0.06), 0.007, 0.002),
    ]
    for p0, p1, r0, r1 in roots:
        b.cyl_between(p0, p1, r0, r1, "wood_bark", segs=5)
    for k in (-1.0, 1.0):
        b.cyl_between((0.0, k * 0.06, -0.075), (0.0, k * 0.06, 0.075), 0.011, 0.011, "dry_grass", segs=6)


BUILDERS = {
    "utility_pole": build_utility_pole,
    "utility_pole_transformer": build_utility_pole_transformer,
    "power_tower": build_power_tower,
    "telecom_mast": build_telecom_mast,
    "cabinet": build_cabinet,
    "transformer": build_transformer,
    "ev_charger": build_ev_charger,
    "charging_station": build_charging_station,
    "meter_box": build_meter_box,
    "street_lamp": build_street_lamp,
    "street_lamp_post_top": build_street_lamp_post_top,
    "street_lamp_gas": build_street_lamp_gas,
    "traffic_signal": build_traffic_signal,
    "traffic_signal_mast": build_traffic_signal_mast,
    "manhole": build_manhole,
    "storm_inlet": build_storm_inlet,
    "grate_inlet": build_grate_inlet,
    "culvert_end": build_culvert_end,
    "fire_hydrant": build_fire_hydrant,
    "bench": build_bench,
    "picnic_table": build_picnic_table,
    "cafe_table": build_cafe_table,
    "bus_stop": build_bus_stop,
    "bus_stop_flag": build_bus_stop_flag,
    "shelter": build_shelter,
    "bollard": build_bollard,
    "refuge_bollard": build_refuge_bollard,
    "trash_can": build_trash_can,
    "wheelie_bin": build_wheelie_bin,
    "wheelie_bin_open": build_wheelie_bin_open,
    "dumpster": build_dumpster,
    "dumpster_open": build_dumpster_open,
    "recycling": build_recycling,
    "mailbox": build_mailbox,
    "post_box": build_post_box,
    "rural_mailbox": build_rural_mailbox,
    "planter": build_planter,
    "fountain": build_fountain,
    "bicycle_parking": build_bicycle_parking,
    "parking_meter": build_parking_meter,
    "vending_machine": build_vending_machine,
    "atm": build_atm,
    "parcel_locker": build_parcel_locker,
    "drinking_water": build_drinking_water,
    "telephone": build_telephone,
    "cctv": build_cctv,
    "stop_sign": build_stop_sign,
    "yield_sign": build_yield_sign,
    "speed_limit_sign": build_speed_limit_sign,
    "street_name_sign": build_street_name_sign,
    "blade_sign": build_blade_sign,
    "billboard": build_billboard,
    "shed": build_shed,
    "greenhouse": build_greenhouse,
    "pergola": build_pergola,
    "trellis": build_trellis,
    "bbq": build_bbq,
    "garden_chair": build_garden_chair,
    "garden_table": build_garden_table,
    "parasol": build_parasol,
    "raised_bed": build_raised_bed,
    "woodpile": build_woodpile,
    "compost": build_compost,
    "washing_line": build_washing_line,
    "kennel": build_kennel,
    "bird_bath": build_bird_bath,
    "bird_feeder": build_bird_feeder,
    "coop": build_coop,
    "pot": build_pot,
    "pallet": build_pallet,
    "crate": build_crate,
    "hot_tub": build_hot_tub,
    "pet_bowl": build_pet_bowl,
    "grease_trap": build_grease_trap,
    "loading_dock": build_loading_dock,
    "swing": build_swing,
    "slide": build_slide,
    "seesaw": build_seesaw,
    "springer": build_springer,
    "sandpit": build_sandpit,
    "climbing_frame": build_climbing_frame,
    "goal": build_goal,
    "basketball_hoop": build_basketball_hoop,
    "table_tennis": build_table_tennis,
    "fitness_station": build_fitness_station,
    "trampoline": build_trampoline,
    "play_set": build_play_set,
    "den_drey": build_den_drey,
    "den_hollow": build_den_hollow,
    "den_nest": build_den_nest,
    "den_under": build_den_under,
    "cargo_food": build_cargo_food,
    "cargo_bedding": build_cargo_bedding,
    "cargo_leaf_litter": build_cargo_leaf_litter,
    "cargo_brushwood": build_cargo_brushwood,
}

if __name__ == "__main__":
    only = [a for a in sys.argv[sys.argv.index("--") + 1 :] if not a.startswith("-")] if "--" in sys.argv else None
    run_registry(BUILDERS, OUT_DIR, no_clamp=("cargo_food", "cargo_bedding", "cargo_leaf_litter", "cargo_brushwood"), only=only or None)
    if not only or "den_burrow" in only:
        import gen_den
        gen_den.main()
