import bpy
import bmesh
import math
import os
import json
import struct
import numpy as np
from mathutils import Vector, Matrix, Euler

MAT_DEFS = {
    "steel_dark": ((0.11, 0.13, 0.15, 1.0), 0.78, 0.44, None, 0.0, 1.0, "metal"),
    "steel_galv": ((0.56, 0.59, 0.61, 1.0), 0.82, 0.38, None, 0.0, 1.0, "galv"),
    "steel_brushed": ((0.68, 0.71, 0.74, 1.0), 0.88, 0.30, None, 0.0, 1.0, "metal"),
    "steel_painted_green": ((0.12, 0.26, 0.18, 1.0), 0.22, 0.46, None, 0.0, 1.0, "paint_metal"),
    "steel_painted_blue": ((0.10, 0.24, 0.44, 1.0), 0.22, 0.40, None, 0.0, 1.0, "paint_metal"),
    "steel_painted_red": ((0.64, 0.10, 0.08, 1.0), 0.20, 0.38, None, 0.0, 1.0, "paint_metal"),
    "steel_painted_yellow": ((0.85, 0.64, 0.06, 1.0), 0.18, 0.40, None, 0.0, 1.0, "paint_metal"),
    "steel_painted_white": ((0.86, 0.87, 0.85, 1.0), 0.14, 0.38, None, 0.0, 1.0, "paint_metal"),
    "steel_painted_grey": ((0.44, 0.47, 0.49, 1.0), 0.32, 0.46, None, 0.0, 1.0, "paint_metal"),
    "steel_light_grey": ((0.66, 0.68, 0.67, 1.0), 0.22, 0.44, None, 0.0, 1.0, "paint_metal"),
    "cast_iron": ((0.09, 0.10, 0.11, 1.0), 0.80, 0.58, None, 0.0, 1.0, "cast"),
    "worn_iron": ((0.235, 0.226, 0.215, 1.0), 0.56, 0.43, None, 0.0, 1.0, "cast"),
    "aluminum": ((0.74, 0.76, 0.79, 1.0), 0.88, 0.28, None, 0.0, 1.0, "metal"),
    "chrome": ((0.88, 0.90, 0.92, 1.0), 0.98, 0.10, None, 0.0, 1.0, None),
    "brass": ((0.76, 0.58, 0.24, 1.0), 0.92, 0.26, None, 0.0, 1.0, "metal"),
    "copper": ((0.72, 0.34, 0.20, 1.0), 0.92, 0.28, None, 0.0, 1.0, "metal"),
    "rust_iron": ((0.30, 0.18, 0.13, 1.0), 0.50, 0.74, None, 0.0, 1.0, "cast"),
    "wood_weathered": ((0.28, 0.21, 0.15, 1.0), 0.0, 0.86, None, 0.0, 1.0, "wood"),
    "wood_timber": ((0.38, 0.24, 0.14, 1.0), 0.0, 0.80, None, 0.0, 1.0, "wood"),
    "wood_oak": ((0.50, 0.34, 0.19, 1.0), 0.0, 0.62, None, 0.0, 1.0, "wood"),
    "wood_walnut": ((0.25, 0.15, 0.09, 1.0), 0.0, 0.56, None, 0.0, 1.0, "wood"),
    "wood_cedar": ((0.46, 0.25, 0.15, 1.0), 0.0, 0.72, None, 0.0, 1.0, "wood"),
    "wood_pine": ((0.64, 0.48, 0.28, 1.0), 0.0, 0.64, None, 0.0, 1.0, "wood"),
    "wood_split": ((0.68, 0.54, 0.34, 1.0), 0.0, 0.82, None, 0.0, 1.0, "wood"),
    "wood_painted_white": ((0.88, 0.87, 0.83, 1.0), 0.0, 0.48, None, 0.0, 1.0, "wood"),
    "wood_painted_cream": ((0.82, 0.79, 0.72, 1.0), 0.0, 0.52, None, 0.0, 1.0, "wood"),
    "wood_painted_dark": ((0.16, 0.17, 0.18, 1.0), 0.0, 0.54, None, 0.0, 1.0, "wood"),
    "wood_painted_slate": ((0.24, 0.30, 0.34, 1.0), 0.0, 0.52, None, 0.0, 1.0, "wood"),
    "wood_bark": ((0.22, 0.15, 0.10, 1.0), 0.0, 0.92, None, 0.0, 1.0, "bark"),
    "concrete": ((0.56, 0.55, 0.52, 1.0), 0.0, 0.88, None, 0.0, 1.0, "stone"),
    "concrete_dark": ((0.34, 0.34, 0.33, 1.0), 0.0, 0.90, None, 0.0, 1.0, "stone"),
    "stone_light": ((0.66, 0.63, 0.58, 1.0), 0.0, 0.84, None, 0.0, 1.0, "stone"),
    "stone_dark": ((0.30, 0.29, 0.28, 1.0), 0.0, 0.86, None, 0.0, 1.0, "stone"),
    "brick": ((0.46, 0.20, 0.14, 1.0), 0.0, 0.86, None, 0.0, 1.0, "brick"),
    "terracotta": ((0.60, 0.27, 0.15, 1.0), 0.0, 0.74, None, 0.0, 1.0, "terracotta"),
    "slate": ((0.19, 0.21, 0.24, 1.0), 0.05, 0.76, None, 0.0, 1.0, "stone"),
    "plaster": ((0.78, 0.75, 0.68, 1.0), 0.0, 0.80, None, 0.0, 1.0, "stone"),
    "soil": ((0.18, 0.12, 0.08, 1.0), 0.0, 0.95, None, 0.0, 1.0, "soil"),
    "wet_silt": ((0.10, 0.088, 0.074, 1.0), 0.0, 0.51, None, 0.0, 1.0, "soil"),
    "sand": ((0.74, 0.64, 0.42, 1.0), 0.0, 0.92, None, 0.0, 1.0, "soil"),
    "gravel": ((0.42, 0.40, 0.37, 1.0), 0.0, 0.90, None, 0.0, 1.0, "soil"),
    "ceramic_insulator": ((0.76, 0.78, 0.80, 1.0), 0.0, 0.16, None, 0.0, 1.0, "ceramic"),
    "porcelain": ((0.92, 0.92, 0.90, 1.0), 0.0, 0.12, None, 0.0, 1.0, "ceramic"),
    "marble_top": ((0.80, 0.78, 0.75, 1.0), 0.0, 0.22, None, 0.0, 1.0, "stone"),
    "tile_white": ((0.88, 0.88, 0.85, 1.0), 0.0, 0.24, None, 0.0, 1.0, "ceramic"),
    "fabric_navy": ((0.14, 0.21, 0.31, 1.0), 0.0, 0.88, None, 0.0, 1.0, "fabric"),
    "fabric_slate": ((0.26, 0.30, 0.35, 1.0), 0.0, 0.86, None, 0.0, 1.0, "fabric"),
    "fabric_terracotta": ((0.52, 0.26, 0.19, 1.0), 0.0, 0.86, None, 0.0, 1.0, "fabric"),
    "fabric_cream": ((0.88, 0.85, 0.78, 1.0), 0.0, 0.84, None, 0.0, 1.0, "fabric"),
    "fabric_linen": ((0.78, 0.73, 0.64, 1.0), 0.0, 0.88, None, 0.0, 1.0, "fabric"),
    "fabric_olive": ((0.22, 0.34, 0.20, 1.0), 0.0, 0.86, None, 0.0, 1.0, "fabric"),
    "fabric_red": ((0.58, 0.14, 0.12, 1.0), 0.0, 0.86, None, 0.0, 1.0, "fabric"),
    "fabric_mustard": ((0.68, 0.48, 0.16, 1.0), 0.0, 0.86, None, 0.0, 1.0, "fabric"),
    "fabric_charcoal": ((0.16, 0.17, 0.19, 1.0), 0.0, 0.86, None, 0.0, 1.0, "fabric"),
    "fabric_rug_a": ((0.46, 0.18, 0.14, 1.0), 0.0, 0.92, None, 0.0, 1.0, "fabric"),
    "fabric_rug_b": ((0.68, 0.46, 0.28, 1.0), 0.0, 0.92, None, 0.0, 1.0, "fabric"),
    "coir": ((0.52, 0.36, 0.18, 1.0), 0.0, 0.94, None, 0.0, 1.0, "soil"),
    "foliage_dark": ((0.13, 0.30, 0.10, 1.0), 0.0, 0.76, None, 0.0, 1.0, "foliage"),
    "foliage_mid": ((0.20, 0.44, 0.13, 1.0), 0.0, 0.72, None, 0.0, 1.0, "foliage"),
    "foliage_light": ((0.30, 0.54, 0.17, 1.0), 0.0, 0.70, None, 0.0, 1.0, "foliage"),
    "foliage_heart": ((0.48, 0.66, 0.28, 1.0), 0.0, 0.68, None, 0.0, 1.0, "foliage"),
    "leaf_litter": ((0.30, 0.19, 0.09, 1.0), 0.0, 0.90, None, 0.0, 1.0, "foliage"),
    "dry_grass": ((0.56, 0.45, 0.23, 1.0), 0.0, 0.92, None, 0.0, 1.0, "bark"),
    "straw": ((0.86, 0.72, 0.42, 1.0), 0.0, 0.88, None, 0.0, 1.0, "bark"),
    "straw_pale": ((0.93, 0.83, 0.56, 1.0), 0.0, 0.86, None, 0.0, 1.0, "bark"),
    "twig": ((0.25, 0.17, 0.10, 1.0), 0.0, 0.92, None, 0.0, 1.0, "bark"),
    "bracken": ((0.50, 0.26, 0.09, 1.0), 0.0, 0.88, None, 0.0, 1.0, "foliage"),
    "bracken_dark": ((0.34, 0.17, 0.06, 1.0), 0.0, 0.90, None, 0.0, 1.0, "foliage"),
    "bracken_stalk": ((0.31, 0.19, 0.08, 1.0), 0.0, 0.92, None, 0.0, 1.0, "bark"),
    "moss": ((0.22, 0.36, 0.13, 1.0), 0.0, 0.92, None, 0.0, 1.0, "foliage"),
    "fungus": ((0.74, 0.64, 0.48, 1.0), 0.0, 0.84, None, 0.0, 1.0, "stone"),
    "tomato_red": ((0.76, 0.11, 0.08, 1.0), 0.0, 0.24, None, 0.0, 1.0, None),
    "blossom_pink": ((0.84, 0.26, 0.46, 1.0), 0.0, 0.56, None, 0.0, 1.0, "foliage"),
    "blossom_yellow": ((0.92, 0.72, 0.14, 1.0), 0.0, 0.52, None, 0.0, 1.0, "foliage"),
    "blossom_purple": ((0.46, 0.24, 0.68, 1.0), 0.0, 0.58, None, 0.0, 1.0, "foliage"),
    "rubber_black": ((0.06, 0.06, 0.07, 1.0), 0.0, 0.78, None, 0.0, 1.0, None),
    "plastic_green": ((0.12, 0.34, 0.18, 1.0), 0.0, 0.46, None, 0.0, 1.0, "paint_metal"),
    "plastic_blue": ((0.10, 0.32, 0.62, 1.0), 0.0, 0.42, None, 0.0, 1.0, "paint_metal"),
    "plastic_grey": ((0.28, 0.30, 0.32, 1.0), 0.0, 0.48, None, 0.0, 1.0, "paint_metal"),
    "plastic_red": ((0.72, 0.12, 0.10, 1.0), 0.0, 0.40, None, 0.0, 1.0, None),
    "plastic_yellow": ((0.88, 0.68, 0.08, 1.0), 0.0, 0.40, None, 0.0, 1.0, None),
    "plastic_white": ((0.88, 0.89, 0.88, 1.0), 0.0, 0.36, None, 0.0, 1.0, None),
    "plastic_orange": ((0.84, 0.32, 0.06, 1.0), 0.0, 0.40, None, 0.0, 1.0, None),
    "acrylic_white": ((0.94, 0.95, 0.96, 1.0), 0.0, 0.14, None, 0.0, 1.0, "ceramic"),
    "mesh_dark": ((0.12, 0.13, 0.15, 1.0), 0.25, 0.62, None, 0.0, 1.0, None),
    "glass_clear": ((0.68, 0.82, 0.88, 1.0), 0.0, 0.06, None, 0.0, 0.32, None),
    "glass_frosted": ((0.82, 0.87, 0.90, 1.0), 0.0, 0.28, None, 0.0, 0.58, None),
    "glass_tinted": ((0.16, 0.24, 0.30, 1.0), 0.05, 0.08, None, 0.0, 0.55, None),
    "mirror": ((0.82, 0.88, 0.92, 1.0), 0.96, 0.04, None, 0.0, 1.0, None),
    "solar_pv": ((0.04, 0.08, 0.18, 1.0), 0.35, 0.12, None, 0.0, 1.0, None),
    "water": ((0.14, 0.36, 0.48, 1.0), 0.0, 0.06, None, 0.0, 0.72, None),
    "water_pool": ((0.14, 0.56, 0.72, 1.0), 0.0, 0.05, None, 0.0, 0.76, None),
    "emissive_lamp": ((1.0, 0.90, 0.68, 1.0), 0.0, 0.18, (1.0, 0.86, 0.56, 1.0), 3.2, 1.0, None),
    "emissive_red": ((0.95, 0.12, 0.08, 1.0), 0.0, 0.16, (1.0, 0.10, 0.05, 1.0), 3.0, 1.0, None),
    "emissive_amber": ((0.98, 0.66, 0.06, 1.0), 0.0, 0.16, (1.0, 0.62, 0.04, 1.0), 2.8, 1.0, None),
    "emissive_green": ((0.06, 0.84, 0.36, 1.0), 0.0, 0.16, (0.04, 0.92, 0.38, 1.0), 3.0, 1.0, None),
    "emissive_cyan": ((0.20, 0.78, 0.96, 1.0), 0.0, 0.18, (0.16, 0.74, 0.96, 1.0), 1.8, 1.0, None),
    "emissive_white": ((0.96, 0.97, 1.0, 1.0), 0.0, 0.20, (0.95, 0.96, 1.0, 1.0), 1.6, 1.0, None),
    "screen_dark": ((0.04, 0.06, 0.08, 1.0), 0.10, 0.12, None, 0.0, 1.0, None),
    "cavity_dark": ((0.02, 0.02, 0.02, 1.0), 0.0, 0.98, None, 0.0, 1.0, None),
    "sign_red": ((0.68, 0.06, 0.05, 1.0), 0.05, 0.30, None, 0.0, 1.0, None),
    "sign_white": ((0.92, 0.92, 0.89, 1.0), 0.05, 0.30, None, 0.0, 1.0, None),
    "sign_green": ((0.02, 0.36, 0.18, 1.0), 0.05, 0.30, None, 0.0, 1.0, None),
    "sign_blue": ((0.06, 0.24, 0.62, 1.0), 0.05, 0.30, None, 0.0, 1.0, None),
    "sign_yellow": ((0.94, 0.72, 0.02, 1.0), 0.05, 0.30, None, 0.0, 1.0, None),
    "sign_black": ((0.04, 0.04, 0.05, 1.0), 0.05, 0.35, None, 0.0, 1.0, None),
    "hazard_yellow": ((0.96, 0.76, 0.02, 1.0), 0.0, 0.32, None, 0.0, 1.0, None),
}

_TEX_CACHE = {}


def _tile_noise(sz, gh, gw, seed):
    rng = np.random.default_rng(seed)
    g = rng.random((gh, gw), dtype=np.float32)
    y = np.linspace(0, gh, sz, endpoint=False, dtype=np.float32)
    x = np.linspace(0, gw, sz, endpoint=False, dtype=np.float32)
    yi = np.floor(y).astype(np.int32)
    xi = np.floor(x).astype(np.int32)
    yn = (yi + 1) % gh
    xn = (xi + 1) % gw
    yf = y - yi
    xf = x - xi
    ys = yf * yf * (3.0 - 2.0 * yf)
    xs = xf * xf * (3.0 - 2.0 * xf)
    c00 = g[yi[:, None], xi[None, :]]
    c10 = g[yi[:, None], xn[None, :]]
    c01 = g[yn[:, None], xi[None, :]]
    c11 = g[yn[:, None], xn[None, :]]
    a = c00 * (1.0 - xs[None, :]) + c10 * xs[None, :]
    b = c01 * (1.0 - xs[None, :]) + c11 * xs[None, :]
    return a * (1.0 - ys[:, None]) + b * ys[:, None]


def _height_to_normal(h, strength=3.0):
    gx = (np.roll(h, -1, axis=1) - np.roll(h, 1, axis=1)) * strength
    gy = (np.roll(h, -1, axis=0) - np.roll(h, 1, axis=0)) * strength
    nz = np.ones_like(h)
    inv = 1.0 / np.sqrt(gx * gx + gy * gy + nz * nz + 1e-8)
    out = np.empty((h.shape[0], h.shape[1], 4), dtype=np.float32)
    out[:, :, 0] = 0.5 - 0.5 * gx * inv
    out[:, :, 1] = 0.5 - 0.5 * gy * inv
    out[:, :, 2] = 0.5 + 0.5 * nz * inv
    out[:, :, 3] = 1.0
    return out


def _get_family_maps(family):
    if family in _TEX_CACHE:
        return _TEX_CACHE[family]
    sz = 256
    u = np.linspace(0.0, 1.0, sz, endpoint=False, dtype=np.float32)[None, :]
    v = np.linspace(0.0, 1.0, sz, endpoint=False, dtype=np.float32)[:, None]
    u = np.broadcast_to(u, (sz, sz))
    v = np.broadcast_to(v, (sz, sz))

    if family == "wood":
        warp = _tile_noise(sz, 8, 8, 101) * 0.45 + _tile_noise(sz, 16, 16, 102) * 0.25
        rings = 0.5 + 0.5 * np.sin((v * 14.0 + warp * 4.5) * math.pi * 2.0)
        fibers = _tile_noise(sz, 64, 12, 103) * 0.6 + _tile_noise(sz, 128, 24, 104) * 0.4
        seam = np.minimum(np.abs((v * 4.0) % 1.0 - 0.5), 0.5)
        seam_m = np.clip((seam - 0.025) / 0.04, 0.0, 1.0)
        h = np.clip((0.40 * rings + 0.45 * fibers + 0.15 * warp) * (0.55 + 0.45 * seam_m), 0.0, 1.0)
        shade = (0.76 + 0.36 * h) * (0.68 + 0.32 * seam_m)
        r_delta = (0.5 - h) * 0.16
        n_str = 3.2
    elif family == "bark":
        w = _tile_noise(sz, 10, 10, 201)
        furrow = _tile_noise(sz, 18, 48, 202) * 0.55 + _tile_noise(sz, 36, 96, 203) * 0.30 + _tile_noise(sz, 96, 96, 204) * 0.15
        cracks = np.abs(np.sin((u * 10.0 + w * 2.4) * math.pi))
        h = np.clip(0.55 * furrow + 0.45 * (cracks ** 0.65), 0.0, 1.0)
        shade = 0.62 + 0.52 * h
        r_delta = (0.5 - h) * 0.12
        n_str = 5.2
    elif family == "soil":
        c1 = _tile_noise(sz, 12, 12, 301)
        c2 = _tile_noise(sz, 32, 32, 302)
        c3 = _tile_noise(sz, 96, 96, 303)
        speck = _tile_noise(sz, 128, 128, 304)
        h = np.clip(0.32 * c1 + 0.34 * c2 + 0.22 * c3 + 0.12 * speck, 0.0, 1.0)
        shade = 0.68 + 0.52 * h
        r_delta = (0.5 - h) * 0.10
        n_str = 4.6
    elif family == "terracotta":
        t1 = _tile_noise(sz, 16, 16, 401)
        t2 = _tile_noise(sz, 64, 64, 402)
        bands = 0.5 + 0.5 * np.sin(v * 24.0 * math.pi)
        h = np.clip(0.45 * t1 + 0.40 * t2 + 0.15 * bands, 0.0, 1.0)
        shade = 0.84 + 0.28 * h
        r_delta = (0.5 - h) * 0.14
        n_str = 2.0
    elif family == "brick":
        rows = 8.0
        cols = 4.0
        ry = (v * rows) % 1.0
        row_i = np.floor(v * rows)
        rx = (u * cols + 0.5 * (row_i % 2.0)) % 1.0
        m_y = np.clip((np.minimum(ry, 1.0 - ry) - 0.04) / 0.04, 0.0, 1.0)
        m_x = np.clip((np.minimum(rx, 1.0 - rx) - 0.025) / 0.03, 0.0, 1.0)
        mortar = m_y * m_x
        b_var = _tile_noise(sz, 8, 8, 501)
        grain = _tile_noise(sz, 48, 48, 502) * 0.6 + _tile_noise(sz, 96, 96, 503) * 0.4
        h = np.clip(mortar * (0.65 + 0.35 * grain) + (1.0 - mortar) * 0.18, 0.0, 1.0)
        shade = mortar * (0.76 + 0.26 * b_var + 0.16 * grain) + (1.0 - mortar) * 1.18
        r_delta = (1.0 - mortar) * 0.10 + (0.5 - grain) * 0.08
        n_str = 4.5
    elif family == "stone":
        s1 = _tile_noise(sz, 10, 10, 601)
        s2 = _tile_noise(sz, 28, 28, 602)
        s3 = _tile_noise(sz, 84, 84, 603)
        h = np.clip(0.42 * s1 + 0.34 * s2 + 0.24 * s3, 0.0, 1.0)
        shade = 0.78 + 0.38 * h
        r_delta = (0.5 - h) * 0.14
        n_str = 3.4
    elif family == "galv":
        g1 = _tile_noise(sz, 20, 20, 701)
        g2 = _tile_noise(sz, 48, 48, 702)
        fl = np.floor(g1 * 6.0) / 6.0
        h = np.clip(0.55 * fl + 0.45 * g2, 0.0, 1.0)
        shade = 0.86 + 0.24 * h
        r_delta = (0.5 - h) * 0.18
        n_str = 1.6
    elif family == "cast":
        c1 = _tile_noise(sz, 40, 40, 711)
        c2 = _tile_noise(sz, 112, 112, 712)
        h = np.clip(0.55 * c1 + 0.45 * c2, 0.0, 1.0)
        shade = 0.82 + 0.30 * h
        r_delta = (0.5 - h) * 0.16
        n_str = 2.8
    elif family == "metal":
        m1 = _tile_noise(sz, 16, 96, 721)
        m2 = _tile_noise(sz, 32, 32, 722)
        h = np.clip(0.60 * m1 + 0.40 * m2, 0.0, 1.0)
        shade = 0.88 + 0.20 * h
        r_delta = (0.5 - h) * 0.14
        n_str = 1.4
    elif family == "paint_metal":
        p1 = _tile_noise(sz, 16, 16, 731)
        p2 = _tile_noise(sz, 64, 64, 732)
        h = np.clip(0.50 * p1 + 0.50 * p2, 0.0, 1.0)
        shade = 0.88 + 0.20 * h
        r_delta = (0.5 - h) * 0.14
        n_str = 1.2
    elif family == "ceramic":
        c1 = _tile_noise(sz, 12, 12, 741)
        c2 = _tile_noise(sz, 48, 48, 742)
        h = np.clip(0.55 * c1 + 0.45 * c2, 0.0, 1.0)
        shade = 0.94 + 0.09 * h
        r_delta = (0.5 - h) * 0.08
        n_str = 0.7
    elif family == "fabric":
        warp = 0.5 + 0.5 * np.sin(u * 48.0 * math.pi)
        weft = 0.5 + 0.5 * np.sin(v * 48.0 * math.pi)
        weave = np.maximum(warp * (0.35 + 0.65 * (1.0 - weft)), weft * (0.35 + 0.65 * (1.0 - warp)))
        nap = _tile_noise(sz, 24, 24, 751) * 0.6 + _tile_noise(sz, 96, 96, 752) * 0.4
        h = np.clip(0.52 * weave + 0.48 * nap, 0.0, 1.0)
        shade = 0.80 + 0.34 * h
        r_delta = (0.5 - h) * 0.12
        n_str = 3.2
    else:
        f1 = _tile_noise(sz, 16, 16, 801)
        f2 = _tile_noise(sz, 48, 24, 802)
        vein = 0.5 + 0.5 * np.sin((u * 12.0 + np.abs(v - 0.5) * 10.0) * math.pi)
        h = np.clip(0.42 * f1 + 0.38 * f2 + 0.20 * vein, 0.0, 1.0)
        shade = 0.74 + 0.44 * h
        r_delta = (0.5 - h) * 0.14
        n_str = 2.8

    nrm = _height_to_normal(h, strength=n_str)
    _TEX_CACHE[family] = (shade.astype(np.float32), nrm.astype(np.float32), r_delta.astype(np.float32))
    return _TEX_CACHE[family]


def _linear_to_srgb(rgb):
    c = np.clip(rgb, 0.0, 1.0)
    return np.where(c <= 0.0031308, c * 12.92, 1.055 * np.power(np.maximum(c, 0.0), 1.0 / 2.4) - 0.055)


def _pack_img(name, rgba, colorspace="sRGB"):
    h, w, _ = rgba.shape
    out = np.clip(rgba, 0.0, 1.0).astype(np.float32).copy()
    if colorspace == "sRGB":
        out[:, :, :3] = _linear_to_srgb(out[:, :, :3])
    img = bpy.data.images.new(name, width=w, height=h, alpha=True, float_buffer=False)
    img.colorspace_settings.name = colorspace
    img.pixels.foreach_set(out.ravel())
    img.pack()
    return img


def make_material(name):
    existing = bpy.data.materials.get(name)
    if existing is not None:
        return existing
    spec = MAT_DEFS.get(name, MAT_DEFS["steel_painted_grey"])
    color, metallic, roughness, emit_col, emit_str, alpha, family = spec
    mat = bpy.data.materials.new(name=name)
    nt = mat.node_tree
    bsdf = nt.nodes.get("Principled BSDF")
    if bsdf is None:
        bsdf = nt.nodes.new("ShaderNodeBsdfPrincipled")
    bsdf.inputs["Base Color"].default_value = color
    bsdf.inputs["Metallic"].default_value = metallic
    bsdf.inputs["Roughness"].default_value = roughness
    bsdf.inputs["Alpha"].default_value = alpha
    if emit_col is not None and emit_str > 0.0:
        bsdf.inputs["Emission Color"].default_value = emit_col
        bsdf.inputs["Emission Strength"].default_value = emit_str
    if family is not None and alpha >= 0.99:
        shade, nrm, r_delta = _get_family_maps(family)
        sz = shade.shape[0]
        base = np.array([color[0], color[1], color[2]], dtype=np.float32)
        alb = np.empty((sz, sz, 4), dtype=np.float32)
        alb[:, :, :3] = np.clip(base[None, None, :] * shade[:, :, None], 0.0, 1.0)
        alb[:, :, 3] = 1.0
        rgh_v = np.clip(roughness + r_delta, 0.08, 0.98)
        rgh = np.stack([rgh_v, rgh_v, rgh_v, np.ones_like(rgh_v)], axis=-1)

        tex_a = nt.nodes.new("ShaderNodeTexImage")
        tex_a.image = _pack_img(name + "_alb", alb, "sRGB")
        nt.links.new(tex_a.outputs["Color"], bsdf.inputs["Base Color"])

        tex_r = nt.nodes.new("ShaderNodeTexImage")
        tex_r.image = _pack_img(name + "_rgh", rgh, "Non-Color")
        nt.links.new(tex_r.outputs["Color"], bsdf.inputs["Roughness"])

        tex_n = nt.nodes.new("ShaderNodeTexImage")
        tex_n.image = _pack_img(name + "_nrm", nrm, "Non-Color")
        nm = nt.nodes.new("ShaderNodeNormalMap")
        nm.inputs["Strength"].default_value = 0.75
        nt.links.new(tex_n.outputs["Color"], nm.inputs["Color"])
        nt.links.new(nm.outputs["Normal"], bsdf.inputs["Normal"])
    return mat


def clear_scene():
    bpy.ops.wm.read_factory_settings(use_empty=True)


def smoothstep(edge0, edge1, x):
    t = np.clip((x - edge0) / max(edge1 - edge0, 1e-6), 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


class ModelBuilder:
    def __init__(self, name):
        self.name = name
        self.bm = bmesh.new()
        self.mat_names = []
        self.mat_map = {}

    def mat_idx(self, mat_name):
        idx = self.mat_map.get(mat_name)
        if idx is None:
            idx = len(self.mat_names)
            self.mat_names.append(mat_name)
            self.mat_map[mat_name] = idx
        return idx

    def _xform(self, cx, cy, cz, rot=(0.0, 0.0, 0.0)):
        m = Matrix.Translation((cx, cy, cz))
        if rot != (0.0, 0.0, 0.0):
            m = m @ Euler(rot, "XYZ").to_matrix().to_4x4()
        return m

    def _tag_faces(self, faces, mat_name):
        mi = self.mat_idx(mat_name)
        for f in faces:
            f.material_index = mi
            f.smooth = True

    def box(self, cx, cy, cz, sx, sy, sz, mat, bevel=0.0, segs=1, rot=(0.0, 0.0, 0.0)):
        if sx <= 1e-6 or sy <= 1e-6 or sz <= 1e-6:
            return
        res = bmesh.ops.create_cube(self.bm, size=1.0)
        verts = res["verts"]
        vset = set(verts)
        for v in verts:
            v.co.x *= sx
            v.co.y *= sy
            v.co.z *= sz
        if bevel > 1e-5:
            lim = min(sx, sy, sz) * 0.42
            b = min(bevel, lim)
            edges = [e for e in self.bm.edges if e.verts[0] in vset and e.verts[1] in vset]
            bres = bmesh.ops.bevel(
                self.bm,
                geom=edges,
                offset=b,
                segments=segs,
                profile=0.5,
                affect="EDGES",
                clamp_overlap=True,
            )
            for v in bres.get("verts", []):
                vset.add(v)
        vlist = [v for v in vset if v.is_valid]
        vset = set(vlist)
        m = self._xform(cx, cy, cz, rot)
        bmesh.ops.transform(self.bm, matrix=m, verts=vlist)
        faces = [f for f in self.bm.faces if f.is_valid and all(v in vset for v in f.verts)]
        self._tag_faces(faces, mat)

    def box_z0(self, cx, cy, z0, sx, sy, sz, mat, bevel=0.0, segs=1, rot=(0.0, 0.0, 0.0)):
        self.box(cx, cy, z0 + sz * 0.5, sx, sy, sz, mat, bevel=bevel, segs=segs, rot=rot)

    def cyl(self, cx, cy, z0, r0, r1, h, mat, segs=14, cap=True, rot=(0.0, 0.0, 0.0), center_z=False):
        if h <= 1e-6 or (r0 <= 1e-6 and r1 <= 1e-6):
            return
        res = bmesh.ops.create_cone(
            self.bm,
            cap_ends=cap,
            cap_tris=False,
            segments=segs,
            radius1=max(r0, 1e-5),
            radius2=max(r1, 1e-5),
            depth=h,
        )
        verts = res["verts"]
        vset = set(verts)
        if not center_z:
            for v in verts:
                v.co.z += h * 0.5
        m = self._xform(cx, cy, z0, rot)
        bmesh.ops.transform(self.bm, matrix=m, verts=verts)
        faces = [f for f in self.bm.faces if all(v in vset for v in f.verts)]
        self._tag_faces(faces, mat)

    def cyl_between(self, p0, p1, r0, r1, mat, segs=10, cap=True):
        v0 = Vector(p0)
        v1 = Vector(p1)
        d = v1 - v0
        length = d.length
        if length <= 1e-6:
            return
        mid = (v0 + v1) * 0.5
        quat = Vector((0.0, 0.0, 1.0)).rotation_difference(d.normalized())
        res = bmesh.ops.create_cone(
            self.bm,
            cap_ends=cap,
            cap_tris=False,
            segments=segs,
            radius1=max(r0, 1e-5),
            radius2=max(r1, 1e-5),
            depth=length,
        )
        verts = res["verts"]
        vset = set(verts)
        m = Matrix.Translation(mid) @ quat.to_matrix().to_4x4()
        bmesh.ops.transform(self.bm, matrix=m, verts=verts)
        faces = [f for f in self.bm.faces if all(v in vset for v in f.verts)]
        self._tag_faces(faces, mat)

    def pipe(self, pts, r, mat, segs=8, cap=True, r_end=None):
        if len(pts) < 2:
            return
        vecs = [Vector(p) for p in pts]
        n = len(vecs)
        mi = self.mat_idx(mat)
        rings = []
        prev_u = None
        for i in range(n):
            t = i / max(n - 1, 1)
            rad = r if r_end is None else (r * (1.0 - t) + r_end * t)
            if i == 0:
                tang = (vecs[1] - vecs[0]).normalized()
            elif i == n - 1:
                tang = (vecs[-1] - vecs[-2]).normalized()
            else:
                t1 = (vecs[i] - vecs[i - 1]).normalized()
                t2 = (vecs[i + 1] - vecs[i]).normalized()
                s = t1 + t2
                tang = s.normalized() if s.length > 1e-5 else t2
            if prev_u is None:
                up = Vector((0.0, 0.0, 1.0)) if abs(tang.z) < 0.92 else Vector((1.0, 0.0, 0.0))
                u = tang.cross(up).normalized()
            else:
                u = prev_u - tang * prev_u.dot(tang)
                if u.length < 1e-5:
                    up = Vector((0.0, 0.0, 1.0)) if abs(tang.z) < 0.92 else Vector((1.0, 0.0, 0.0))
                    u = tang.cross(up).normalized()
                else:
                    u.normalize()
            v = tang.cross(u).normalized()
            prev_u = u
            ring_verts = []
            for k in range(segs):
                ang = 2.0 * math.pi * k / segs
                pt = vecs[i] + (u * math.cos(ang) + v * math.sin(ang)) * rad
                ring_verts.append(self.bm.verts.new(pt))
            rings.append(ring_verts)
        for i in range(n - 1):
            r_a = rings[i]
            r_b = rings[i + 1]
            for k in range(segs):
                kn = (k + 1) % segs
                try:
                    f = self.bm.faces.new((r_a[k], r_a[kn], r_b[kn], r_b[k]))
                    f.material_index = mi
                    f.smooth = True
                except ValueError:
                    pass
        if cap:
            try:
                f0 = self.bm.faces.new(list(reversed(rings[0])))
                f0.material_index = mi
                f0.smooth = False
            except ValueError:
                pass
            try:
                f1 = self.bm.faces.new(rings[-1])
                f1.material_index = mi
                f1.smooth = False
            except ValueError:
                pass

    def lathe(self, cx, cy, z0, profile_rz, mat, segs=16, rot=(0.0, 0.0, 0.0), cap_bottom=True, cap_top=True):
        if len(profile_rz) < 2:
            return
        mi = self.mat_idx(mat)
        m = self._xform(cx, cy, z0, rot)
        rings = []
        for rad, z in profile_rz:
            if rad <= 1e-5:
                v = self.bm.verts.new(m @ Vector((0.0, 0.0, z)))
                rings.append([v])
            else:
                rv = []
                for k in range(segs):
                    ang = 2.0 * math.pi * k / segs
                    rv.append(self.bm.verts.new(m @ Vector((rad * math.cos(ang), rad * math.sin(ang), z))))
                rings.append(rv)
        for i in range(len(rings) - 1):
            a = rings[i]
            b = rings[i + 1]
            if len(a) == 1 and len(b) == segs:
                for k in range(segs):
                    kn = (k + 1) % segs
                    try:
                        f = self.bm.faces.new((a[0], b[kn], b[k]))
                        f.material_index = mi
                        f.smooth = True
                    except ValueError:
                        pass
            elif len(a) == segs and len(b) == 1:
                for k in range(segs):
                    kn = (k + 1) % segs
                    try:
                        f = self.bm.faces.new((a[k], a[kn], b[0]))
                        f.material_index = mi
                        f.smooth = True
                    except ValueError:
                        pass
            elif len(a) == segs and len(b) == segs:
                for k in range(segs):
                    kn = (k + 1) % segs
                    try:
                        f = self.bm.faces.new((a[k], a[kn], b[kn], b[k]))
                        f.material_index = mi
                        f.smooth = True
                    except ValueError:
                        pass
        if cap_bottom and len(rings[0]) == segs:
            try:
                f = self.bm.faces.new(list(reversed(rings[0])))
                f.material_index = mi
                f.smooth = False
            except ValueError:
                pass
        if cap_top and len(rings[-1]) == segs:
            try:
                f = self.bm.faces.new(rings[-1])
                f.material_index = mi
                f.smooth = False
            except ValueError:
                pass

    def sphere(self, cx, cy, cz, rx, ry, rz, mat, u_segs=12, v_segs=8, hemi=0, rot=(0.0, 0.0, 0.0)):
        prof = []
        if hemi == 1:
            for i in range(v_segs + 1):
                a = 0.5 * math.pi * i / v_segs
                prof.append((math.cos(a), math.sin(a)))
        elif hemi == -1:
            for i in range(v_segs + 1):
                a = -0.5 * math.pi + 0.5 * math.pi * i / v_segs
                prof.append((math.cos(a), math.sin(a)))
        else:
            for i in range(v_segs + 1):
                a = -0.5 * math.pi + math.pi * i / v_segs
                prof.append((math.cos(a), math.sin(a)))
        mi = self.mat_idx(mat)
        m = self._xform(cx, cy, cz, rot)
        rings = []
        for cr, sz in prof:
            if cr <= 1e-5:
                rings.append([self.bm.verts.new(m @ Vector((0.0, 0.0, sz * rz)))])
            else:
                rv = []
                for k in range(u_segs):
                    ang = 2.0 * math.pi * k / u_segs
                    rv.append(self.bm.verts.new(m @ Vector((cr * rx * math.cos(ang), cr * ry * math.sin(ang), sz * rz))))
                rings.append(rv)
        for i in range(len(rings) - 1):
            a = rings[i]
            b = rings[i + 1]
            if len(a) == 1 and len(b) == u_segs:
                for k in range(u_segs):
                    kn = (k + 1) % u_segs
                    try:
                        f = self.bm.faces.new((a[0], b[kn], b[k]))
                        f.material_index = mi
                        f.smooth = True
                    except ValueError:
                        pass
            elif len(a) == u_segs and len(b) == 1:
                for k in range(u_segs):
                    kn = (k + 1) % u_segs
                    try:
                        f = self.bm.faces.new((a[k], a[kn], b[0]))
                        f.material_index = mi
                        f.smooth = True
                    except ValueError:
                        pass
            elif len(a) == u_segs and len(b) == u_segs:
                for k in range(u_segs):
                    kn = (k + 1) % u_segs
                    try:
                        f = self.bm.faces.new((a[k], a[kn], b[kn], b[k]))
                        f.material_index = mi
                        f.smooth = True
                    except ValueError:
                        pass
        if hemi == 1 and len(rings[0]) == u_segs:
            try:
                f = self.bm.faces.new(list(reversed(rings[0])))
                f.material_index = mi
            except ValueError:
                pass
        elif hemi == -1 and len(rings[-1]) == u_segs:
            try:
                f = self.bm.faces.new(rings[-1])
                f.material_index = mi
            except ValueError:
                pass

    def mound(self, cx, cy, z0, rx, ry, h, mat, u_segs=16, v_segs=8, seed=1, roughness=0.14):
        mi = self.mat_idx(mat)
        rng = np.random.default_rng(seed)
        ph = [rng.uniform(0.0, 2.0 * math.pi) for _ in range(4)]
        rings = []
        for i in range(v_segs + 1):
            t = i / v_segs
            a = 0.5 * math.pi * t
            cr = math.cos(a)
            sz = math.sin(a)
            if cr <= 1e-5:
                v = self.bm.verts.new(Vector((cx, cy, z0 + h * (1.0 + roughness * 0.15 * math.sin(ph[0])))))
                rings.append([v])
            else:
                rv = []
                for k in range(u_segs):
                    ang = 2.0 * math.pi * k / u_segs
                    wob = 1.0 + roughness * (
                        0.55 * math.sin(ang * 3.0 + ph[0])
                        + 0.30 * math.cos(ang * 5.0 - ph[1] + t * 2.5)
                        + 0.15 * math.sin(ang * 7.0 + ph[2])
                    )
                    px = cx + cr * rx * wob * math.cos(ang)
                    py = cy + cr * ry * wob * math.sin(ang)
                    pz = z0 + sz * h * (1.0 + roughness * 0.45 * math.sin(ang * 2.0 + ph[3]) * (1.0 - t * 0.4))
                    if i == 0:
                        pz = z0
                    rv.append(self.bm.verts.new(Vector((px, py, pz))))
                rings.append(rv)
        for i in range(len(rings) - 1):
            a = rings[i]
            b = rings[i + 1]
            if len(b) == 1:
                for k in range(u_segs):
                    kn = (k + 1) % u_segs
                    try:
                        f = self.bm.faces.new((a[k], a[kn], b[0]))
                        f.material_index = mi
                        f.smooth = True
                    except ValueError:
                        pass
            else:
                for k in range(u_segs):
                    kn = (k + 1) % u_segs
                    try:
                        f = self.bm.faces.new((a[k], a[kn], b[kn], b[k]))
                        f.material_index = mi
                        f.smooth = True
                    except ValueError:
                        pass
        try:
            f = self.bm.faces.new(list(reversed(rings[0])))
            f.material_index = mi
        except ValueError:
            pass

    def rock(self, cx, cy, cz, rx, ry, rz, mat, seed=1, flat_bottom=True):
        res = bmesh.ops.create_icosphere(self.bm, subdivisions=2, radius=1.0)
        verts = res["verts"]
        vset = set(verts)
        rng = np.random.default_rng(seed)
        axes = [(rng.uniform(-1.0, 1.0), rng.uniform(-1.0, 1.0), rng.uniform(-1.0, 1.0)) for _ in range(4)]
        for v in verts:
            p = v.co.copy()
            d = 1.0
            for ax, ay, az in axes:
                d += 0.12 * math.sin(p.x * ax * 3.0 + p.y * ay * 3.0 + p.z * az * 3.0)
            v.co = Vector((cx + p.x * rx * d, cy + p.y * ry * d, cz + p.z * rz * d))
            if flat_bottom and v.co.z < 0.0:
                v.co.z = 0.0
        faces = [f for f in self.bm.faces if all(v in vset for v in f.verts)]
        self._tag_faces(faces, mat)

    def leaf_blade(self, cx, cy, cz, yaw, pitch, length, width, arch, cup, mat, ruffle=0.0, segs_l=4):
        mi = self.mat_idx(mat)
        m = Matrix.Translation((cx, cy, cz)) @ Euler((0.0, -pitch, yaw), "XYZ").to_matrix().to_4x4()
        grid = []
        for i in range(segs_l + 1):
            t = i / segs_l
            env = math.sin(math.pow(max(t, 1e-4), 0.72) * math.pi)
            if i == segs_l:
                env = 0.06
            w_t = width * env
            row = []
            for j in range(3):
                u = (j - 1) * 0.5
                lx = t * length
                ly = u * w_t
                wavy = ruffle * math.sin(t * 4.5 * math.pi + j * 1.6) * width * 0.35 if j != 1 else 0.0
                lz = -arch * (t * t) * length + cup * (abs(u) * 2.0) * width + wavy
                row.append(self.bm.verts.new(m @ Vector((lx, ly, lz))))
            grid.append(row)
        for i in range(segs_l):
            for j in range(2):
                try:
                    f = self.bm.faces.new((grid[i][j], grid[i][j + 1], grid[i + 1][j + 1], grid[i + 1][j]))
                    f.material_index = mi
                    f.smooth = True
                except ValueError:
                    pass

    def ring(self, cx, cy, z0, r_out, r_in, h, mat, segs=16, rot=(0.0, 0.0, 0.0)):
        mi = self.mat_idx(mat)
        m = self._xform(cx, cy, z0, rot)
        bo, to, bi, ti = [], [], [], []
        for k in range(segs):
            ang = 2.0 * math.pi * k / segs
            ca, sa = math.cos(ang), math.sin(ang)
            bo.append(self.bm.verts.new(m @ Vector((r_out * ca, r_out * sa, 0.0))))
            to.append(self.bm.verts.new(m @ Vector((r_out * ca, r_out * sa, h))))
            bi.append(self.bm.verts.new(m @ Vector((r_in * ca, r_in * sa, 0.0))))
            ti.append(self.bm.verts.new(m @ Vector((r_in * ca, r_in * sa, h))))
        for k in range(segs):
            kn = (k + 1) % segs
            for quad in (
                (bo[k], bo[kn], to[kn], to[k]),
                (ti[k], ti[kn], bi[kn], bi[k]),
                (to[k], to[kn], ti[kn], ti[k]),
                (bi[k], bi[kn], bo[kn], bo[k]),
            ):
                try:
                    f = self.bm.faces.new(quad)
                    f.material_index = mi
                    f.smooth = True
                except ValueError:
                    pass

    def prism(self, cx, cy, z0, pts_xy, h, mat, rot=(0.0, 0.0, 0.0)):
        n = len(pts_xy)
        if n < 3:
            return
        mi = self.mat_idx(mat)
        m = self._xform(cx, cy, z0, rot)
        bot = [self.bm.verts.new(m @ Vector((x, y, 0.0))) for x, y in pts_xy]
        top = [self.bm.verts.new(m @ Vector((x, y, h))) for x, y in pts_xy]
        for k in range(n):
            kn = (k + 1) % n
            try:
                f = self.bm.faces.new((bot[k], bot[kn], top[kn], top[k]))
                f.material_index = mi
                f.smooth = False
            except ValueError:
                pass
        try:
            fb = self.bm.faces.new(list(reversed(bot)))
            fb.material_index = mi
        except ValueError:
            pass
        try:
            ft = self.bm.faces.new(top)
            ft.material_index = mi
        except ValueError:
            pass

    def extrude_xz(self, cx, cy, z0, pts_xz, depth_y, mat, rot=(0.0, 0.0, 0.0)):
        n = len(pts_xz)
        if n < 3:
            return
        mi = self.mat_idx(mat)
        m = self._xform(cx, cy, z0, rot)
        hy = depth_y * 0.5
        v0 = [self.bm.verts.new(m @ Vector((x, -hy, z))) for x, z in pts_xz]
        v1 = [self.bm.verts.new(m @ Vector((x, hy, z))) for x, z in pts_xz]
        for k in range(n):
            kn = (k + 1) % n
            try:
                f = self.bm.faces.new((v0[k], v0[kn], v1[kn], v1[k]))
                f.material_index = mi
            except ValueError:
                pass
        try:
            f0 = self.bm.faces.new(v0)
            f0.material_index = mi
        except ValueError:
            pass
        try:
            f1 = self.bm.faces.new(list(reversed(v1)))
            f1.material_index = mi
        except ValueError:
            pass

    def extrude_yz(self, cx, cy, z0, pts_yz, width_x, mat, rot=(0.0, 0.0, 0.0)):
        n = len(pts_yz)
        if n < 3:
            return
        mi = self.mat_idx(mat)
        m = self._xform(cx, cy, z0, rot)
        hx = width_x * 0.5
        v0 = [self.bm.verts.new(m @ Vector((-hx, y, z))) for y, z in pts_yz]
        v1 = [self.bm.verts.new(m @ Vector((hx, y, z))) for y, z in pts_yz]
        for k in range(n):
            kn = (k + 1) % n
            try:
                f = self.bm.faces.new((v0[k], v0[kn], v1[kn], v1[k]))
                f.material_index = mi
            except ValueError:
                pass
        try:
            f0 = self.bm.faces.new(list(reversed(v0)))
            f0.material_index = mi
        except ValueError:
            pass
        try:
            f1 = self.bm.faces.new(v1)
            f1.material_index = mi
        except ValueError:
            pass

    def torus(self, cx, cy, cz, r_maj, r_min, mat, maj_segs=16, min_segs=8, rot=(0.0, 0.0, 0.0)):
        m = self._xform(cx, cy, cz, rot)
        mi = self.mat_idx(mat)
        rings = []
        for i in range(maj_segs):
            a = 2.0 * math.pi * i / maj_segs
            ca, sa = math.cos(a), math.sin(a)
            rv = []
            for j in range(min_segs):
                b = 2.0 * math.pi * j / min_segs
                cb, sb = math.cos(b), math.sin(b)
                rad = r_maj + r_min * cb
                rv.append(self.bm.verts.new(m @ Vector((rad * ca, rad * sa, r_min * sb))))
            rings.append(rv)
        for i in range(maj_segs):
            inext = (i + 1) % maj_segs
            for j in range(min_segs):
                jnext = (j + 1) % min_segs
                try:
                    f = self.bm.faces.new((rings[i][j], rings[inext][j], rings[inext][jnext], rings[i][jnext]))
                    f.material_index = mi
                    f.smooth = True
                except ValueError:
                    pass

    def louver_panel(self, cx, cy, z0, w, h, depth, slats, mat_slat, mat_back, facing_y=1):
        self.box_z0(cx, cy, z0, w, depth * 0.5, h, mat_back)
        step = h / max(slats, 1)
        for i in range(slats):
            sz = z0 + (i + 0.5) * step
            self.box(
                cx,
                cy + facing_y * depth * 0.45,
                sz,
                w - 0.02,
                depth * 0.7,
                step * 0.48,
                mat_slat,
                rot=(facing_y * 0.42, 0.0, 0.0),
            )

    def hazard_triangle(self, cx, cy, cz, size, facing_y=1):
        r = size * 0.58
        pts_o = [
            (0.0, r),
            (-size * 0.5, -r * 0.55),
            (size * 0.5, -r * 0.55),
        ]
        pts_i = [(x * 0.80, y * 0.80) for x, y in pts_o]
        dy = facing_y * 0.004
        self.extrude_xz(cx, cy + dy, cz, pts_o, 0.004, "sign_black")
        self.extrude_xz(cx, cy + dy * 1.6, cz, pts_i, 0.004, "hazard_yellow")
        bolt = [
            (0.02 * size, 0.34 * size),
            (-0.14 * size, -0.02 * size),
            (0.02 * size, -0.02 * size),
            (-0.06 * size, -0.26 * size),
            (0.14 * size, 0.06 * size),
            (-0.02 * size, 0.06 * size),
        ]
        self.extrude_xz(cx, cy + dy * 2.2, cz, bolt, 0.003, "sign_black")

    def clamp_z_min(self, z_min=0.0):
        for v in self.bm.verts:
            if v.co.z < z_min:
                v.co.z = z_min

    def export(self, filepath, split_angle_deg=35.0):
        clear_scene()
        bmesh.ops.recalc_face_normals(self.bm, faces=self.bm.faces)
        uv_layer = self.bm.loops.layers.uv.verify()
        for f in self.bm.faces:
            n = f.normal
            ax, ay, az = abs(n.x), abs(n.y), abs(n.z)
            for loop in f.loops:
                co = loop.vert.co
                if az >= ax and az >= ay:
                    loop[uv_layer].uv = (co.x * 1.25, co.y * 1.25)
                elif ay >= ax:
                    loop[uv_layer].uv = (co.x * 1.25, co.z * 1.25)
                else:
                    loop[uv_layer].uv = (co.y * 1.25, co.z * 1.25)
        mesh = bpy.data.meshes.new(self.name)
        self.bm.to_mesh(mesh)
        self.bm.free()
        for p in mesh.polygons:
            p.use_smooth = True
        for mname in self.mat_names:
            mesh.materials.append(make_material(mname))
        obj = bpy.data.objects.new(self.name, mesh)
        bpy.context.collection.objects.link(obj)
        mod = obj.modifiers.new("EdgeSplit", "EDGE_SPLIT")
        mod.use_edge_angle = True
        mod.split_angle = math.radians(split_angle_deg)
        mod.use_edge_sharp = True
        os.makedirs(os.path.dirname(filepath), exist_ok=True)
        bpy.ops.export_scene.gltf(
            filepath=filepath,
            export_format="GLB",
            export_materials="EXPORT",
            export_image_format="JPEG",
            export_image_quality=86,
            export_texcoords=True,
            export_normals=True,
            export_yup=True,
            export_apply=True,
        )
        return inspect_glb(filepath)


def inspect_glb(filepath):
    size = os.path.getsize(filepath)
    with open(filepath, "rb") as f:
        data = f.read()
    json_len = struct.unpack("<I", data[12:16])[0]
    g = json.loads(data[20 : 20 + json_len])
    accessors = g.get("accessors", [])
    tris = 0
    bmin = [1e9, 1e9, 1e9]
    bmax = [-1e9, -1e9, -1e9]
    for mesh in g.get("meshes", []):
        for prim in mesh.get("primitives", []):
            idx_a = prim.get("indices")
            if idx_a is not None:
                tris += accessors[idx_a]["count"] // 3
            pos_a = prim.get("attributes", {}).get("POSITION")
            if pos_a is not None:
                mn = accessors[pos_a].get("min")
                mx = accessors[pos_a].get("max")
                if mn and mx:
                    for k in range(3):
                        if mn[k] < bmin[k]:
                            bmin[k] = mn[k]
                        if mx[k] > bmax[k]:
                            bmax[k] = mx[k]
    return size, tris, bmin, bmax


def run_registry(builders, out_dir, no_clamp=(), only=None):
    os.makedirs(out_dir, exist_ok=True)
    results = []
    skip = set(no_clamp)
    only_set = set(only) if only else None
    for name, fn in builders.items():
        if only_set is not None and name not in only_set:
            continue
        b = ModelBuilder(name)
        fn(b)
        if name not in skip:
            b.clamp_z_min(0.0)
        path = os.path.join(out_dir, name + ".glb")
        size, tris, bmin, bmax = b.export(path)
        results.append((name, size, tris, bmin, bmax))
    print(f"EXPORTED {len(results)} MODELS -> {out_dir}")
    print(f"{'NAME':<28} {'BYTES':>8} {'TRIS':>6} {'MIN (X,Y,Z)':<26} {'MAX (X,Y,Z)':<26}")
    for name, size, tris, bmin, bmax in results:
        smin = f"({bmin[0]:+.2f},{bmin[1]:+.2f},{bmin[2]:+.2f})"
        smax = f"({bmax[0]:+.2f},{bmax[1]:+.2f},{bmax[2]:+.2f})"
        print(f"{name:<28} {size:>8} {tris:>6} {smin:<26} {smax:<26}")
    return results
