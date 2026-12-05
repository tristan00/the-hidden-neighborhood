import json
import os
from pathlib import Path

import cv2
import numpy as np

from targets import A, AREAS, LINES, POINTS

PROP_DIR = Path(os.environ.get("HIDDEN_NEIGHBORHOOD_DATA") or os.environ.get("URBAN_LIFE_DATA") or r"D:\hidden_neighborhood_data") / "property" / "places"
EU_TRAIN = ("houten_nl", "uster_ch", "hiltrup_de", "tournefeuille_fr")
EU_TEST = ("zeist_nl", "winterthur_ch", "paderborn_de", "balma_fr")
VALID_YARD = {
    "houten_nl": {"shed", "carport"},
    "uster_ch": {"pool", "shed", "wall"},
    "hiltrup_de": {"shed"},
    "tournefeuille_fr": {"pool", "shed"},
}
PAVED_BITS = A["street"] | A["driveway"] | A["parking"] | A["walk"] | A["patio"] | A["deck"] | A["court"]
GREEN_BITS = A["lawn"] | A["shrub"] | A["canopy"] | A["grassland"] | A["wetland"]
MARKS = LINES + POINTS
M = len(MARKS)


def build_eu_target(name):
    d = PROP_DIR / name
    tb = np.load(d / "tg_build.npy", mmap_mode="r")
    ts = np.load(d / "tg_surf.npy", mmap_mode="r")
    ty = np.load(d / "tg_yard.npy", mmap_mode="r")
    t = np.zeros(tb.shape, np.int32)
    t[ts == 0] = PAVED_BITS
    t[ts == 1] = GREEN_BITS
    t[ts == 2] = A["water"] | A["pool"]
    t[ts == 3] = A["bare"]
    t[tb == 1] = A["house"] | A["outbuilding"]
    v = VALID_YARD.get(name, set())
    if "shed" in v:
        t[ty[1] > 0] = A["outbuilding"]
    if "carport" in v:
        t[ty[2] > 0] = A["carport"]
    if "pool" in v:
        t[ty[0] > 0] = A["pool"]
    t[tb == 255] = 0
    return t, ("wall" in v), (ty[3] > 0 if "wall" in v else None)


def pack_eu_sharp(name):
    d = PROP_DIR / name
    f = d / "yard_pack_sharp.npy"
    mf = d / "yard_pack_sharp_meta.npz"
    if f.exists() and mf.exists():
        return np.load(f, mmap_mode="r"), np.load(mf)
    meta = json.load(open(d / "in_meta.json"))
    ph = np.load(d / "in_photo.npy")
    nd = np.load(d / "in_ndsm.npy").astype(np.float32)
    vec = np.load(d / "in_vec.npy")
    t_raw, has_wall, wall_mask = build_eu_target(name)
    t_raw = np.where(ph[..., :3].sum(-1) == 0, 0, t_raw)
    values, t = np.unique(t_raw, return_inverse=True)
    H, W = t_raw.shape
    out = np.empty((H, W, 9), np.uint8)
    out[..., :4] = ph
    out[..., 4] = np.clip(nd * 10.0, 0, 255).astype(np.uint8)
    bld = (vec[0] > 0) | (vec[1] > 0)
    rd = (vec[2] > 0) | (vec[3] > 0)
    out[..., 5] = bld.astype(np.uint8) | (rd.astype(np.uint8) << 1) | (1 << 2)
    out[..., 6] = t.reshape(H, W)
    m = np.zeros((M, H, W), np.uint8)
    if has_wall and wall_mask is not None:
        m[LINES.index("wall")] = wall_mask.astype(np.uint8)
    mp = np.packbits(m, axis=0)
    out[..., 7:9] = np.moveaxis(mp, 0, -1)
    fg_bits = A["outbuilding"] | A["pool"]
    fg = ((t_raw[::25, ::25] > 0) & ((t_raw[::25, ::25] & ~fg_bits) == 0))
    if has_wall and wall_mask is not None:
        fg |= wall_mask[::25, ::25]
    pts = np.argwhere(fg).astype(np.uint16) * 25
    nir = 255 if meta.get("nir") and ph[..., 3].any() else 0
    np.savez(mf, values=values, nir=nir, fg=pts, known=np.array(["wall"] if has_wall else [], dtype=str))
    np.save(f, out)
    return np.load(f, mmap_mode="r"), np.load(mf)


def pack_eu_coarse(name):
    d = PROP_DIR / name
    f = d / "yard_pack_coarse.npy"
    mf = d / "yard_pack_coarse_meta.npz"
    if f.exists() and mf.exists():
        return np.load(f, mmap_mode="r"), np.load(mf)
    meta = json.load(open(d / "in_meta.json"))
    ph = cv2.resize(np.load(d / "in_photo.npy"), (5000, 5000), interpolation=cv2.INTER_AREA)
    nd = cv2.resize(np.load(d / "in_ndsm.npy").astype(np.float32), (5000, 5000), interpolation=cv2.INTER_LINEAR)
    vec = np.load(d / "in_vec.npy")
    bld = (((vec[0] > 0) | (vec[1] > 0)).reshape(5000, 2, 5000, 2).max((1, 3))).astype(np.uint8)
    rd = (((vec[2] > 0) | (vec[3] > 0)).reshape(5000, 2, 5000, 2).max((1, 3))).astype(np.uint8)
    lot = (np.load(d / "tg_lot.npz")["cls"] == 2).astype(np.uint8)
    t_raw, _, _ = build_eu_target(name)
    t_raw = t_raw[::2, ::2]
    t_raw = np.where(ph[..., :3].sum(-1) == 0, 0, t_raw)
    values, t = np.unique(t_raw, return_inverse=True)
    out = np.empty((5000, 5000, 7), np.uint8)
    out[..., :4] = ph
    out[..., 4] = np.clip(nd * 10.0, 0, 255).astype(np.uint8)
    out[..., 5] = bld | (rd << 1) | (1 << 2) | (lot << 3)
    out[..., 6] = t.reshape(5000, 5000)
    fg_bits = A["outbuilding"] | A["pool"]
    fg = (t_raw[::12, ::12] > 0) & ((t_raw[::12, ::12] & ~fg_bits) == 0)
    pts = np.argwhere(fg).astype(np.uint16) * 12
    nir = 255 if meta.get("nir") and ph[..., 3].any() else 0
    np.savez(mf, values=values, nir=nir, fg=pts)
    np.save(f, out)
    return np.load(f, mmap_mode="r"), np.load(mf)
