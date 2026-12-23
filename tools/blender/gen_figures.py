import heapq
import math
import os
import re
import sys
import tomllib
import bpy
import bmesh
import numpy as np
from mathutils import Vector, Matrix, Euler, kdtree
from mathutils.bvhtree import BVHTree

SCRIPT_DIR = os.path.dirname(os.path.abspath(__file__))
if SCRIPT_DIR not in sys.path:
    sys.path.insert(0, SCRIPT_DIR)

from kit import smoothstep

REPO_ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
ROOT_DIR = REPO_ROOT
OUT_DIR = os.path.join(REPO_ROOT, "assets", "models", "figures")


def _load_sim_speeds():
    with open(os.path.join(REPO_ROOT, "defs", "sim", "species.toml"), "rb") as f:
        sp_t = tomllib.load(f)
    with open(os.path.join(REPO_ROOT, "defs", "sim", "body.toml"), "rb") as f:
        bd_t = tomllib.load(f)
    g = float(bd_t["gravity"])
    fw = float(bd_t["froude_walk"])
    fr = float(bd_t["froude_run"])
    fs = float(bd_t["froude_sneak"])
    out = {}
    p = sp_t["person"]
    ph = 1.68
    phip = float(p["hip_share"]) * ph
    out["person"] = {
        "walk": math.sqrt(fw * 0.45 * g * phip),
        "run": math.sqrt(fr * g * phip),
        "sneak": math.sqrt(fs * 0.45 * g * phip),
        "length": ph,
    }
    for name, k in sp_t["kind"].items():
        hip = float(k["hip_m"])
        walk = math.sqrt(fw * g * hip)
        run = max(float(k["run_mps"]), walk)
        sneak = math.sqrt(fs * g * hip)
        out[name] = {"walk": walk, "run": run, "sneak": sneak, "length": float(k["length_m"])}
    return out


SIM_SPEEDS = _load_sim_speeds()

TARGET_SPECIES = [
    "person",
    "red_fox",
    "raccoon",
    "grey_squirrel",
    "red_squirrel",
    "fox_squirrel",
    "cat",
    "dog",
    "brown_rat",
    "virginia_opossum",
    "striped_skunk",
    "european_hedgehog",
    "eurasian_badger",
    "stone_marten",
    "brushtail_possum",
    "ringtail_possum",
    "feral_pigeon",
    "house_sparrow",
    "carrion_crow",
]

TEMPLATES = {
    "biped": {
        "defaults": {},
        "derive": [
            ("shoulder_z", "1 - head*1.4"),
            ("trunk", "shoulder_z - leg"),
            ("knee", "leg*0.538"),
            ("ankle", 0.039),
            ("thigh", "leg - knee"),
            ("shin", "knee - ankle"),
            ("foot", 0.152),
            ("upper_arm", "arm*0.423"),
            ("forearm", "arm*0.332"),
            ("hand", "arm*0.245"),
            ("thigh_r", "0.052*girth"),
            ("knee_r", "0.035*girth"),
            ("calf_r", "0.038*girth"),
            ("ankle_r", "0.022*girth"),
            ("upperarm_r", "0.031*girth"),
            ("elbow_r", "0.024*girth"),
            ("forearm_r", "0.026*girth"),
            ("wrist_r", "0.017*girth"),
            ("neck_r", "0.040*girth"),
            ("chest", "chest_r*girth"),
            ("waist", "waist_r*girth"),
            ("hips", "hips_r*girth"),
        ],
        "bones": [
            {"name": "root", "at": [0, 0, "leg"]},
            {"name": "spine", "parent": "root", "at": [0, 0, "trunk*0.35"]},
            {"name": "chest", "parent": "spine", "at": [0, 0, "trunk*0.35"]},
            {"name": "neck", "parent": "chest", "at": [0, 0, "trunk*0.3"]},
            {"name": "head", "parent": "neck", "at": [0, 0, "head*0.4"], "tail": [0, 0, "head"]},
            {"name": "thigh_l", "parent": "root", "at": [0, "hip_w", 0]},
            {"name": "shin_l", "parent": "thigh_l", "at": [0, 0, "-thigh"]},
            {"name": "foot_l", "parent": "shin_l", "at": [0, 0, "-shin"], "tail": ["foot*0.75", 0, "-ankle"]},
            {"name": "upperarm_l", "parent": "chest", "at": [0, "shoulder*0.76", "trunk*0.21 - head*0.02"]},
            {"name": "forearm_l", "parent": "upperarm_l", "at": ["upper_arm*0.04", "upper_arm*0.04", "-upper_arm"]},
            {"name": "hand_l", "parent": "forearm_l", "at": ["forearm*0.12", "-forearm*0.02", "-forearm"], "tail": ["hand*0.10", 0, "-hand"]},
        ],
    },
    "quadruped": {
        "defaults": {
            "fur": 0.0,
            "tail_fur": 0.0,
            "spines": 0.0,
            "tail_bands": 0.0,
            "tail_tip": 0.0,
            "hock": 0.3,
            "aspect": 0.9,
            "back_cut": 0.75,
            "mask_l": 0.0,
            "mask_w": 0.0,
        },
        "derive": [
            ("fl", "shoulder - girth*0.65"),
            ("hl", "hip - girth*0.75"),
            ("rise", "shoulder*0.5 - hip*0.5"),
            ("tail3", "tail*0.333"),
            ("shin_drop", "hl*0.58 - hl*hock"),
            ("foot_run", "paw*0.65 + hock*hl*0.12"),
        ],
        "bones": [
            {"name": "root", "at": ["-torso*0.5", 0, "hip - girth"]},
            {"name": "spine", "parent": "root", "at": ["torso*0.5", 0, "rise"]},
            {"name": "chest", "parent": "spine", "at": ["torso*0.5", 0, "rise"]},
            {"name": "neck", "parent": "chest", "at": ["girth*0.5", 0, "girth*0.36"], "tail": ["neck_x", 0, "neck_z"]},
            {"name": "head", "parent": "neck", "at": ["neck_x", 0, "neck_z"], "tail": ["head", 0, "-head*0.1"]},
            {"name": "ear_l", "parent": "head", "at": ["head*0.20", "head_r*0.56", "head_r*0.62"], "tail": ["-ear*0.10", "ear*0.34", "ear*0.92"]},
            {"name": "tail_a", "parent": "root", "at": ["-girth*0.58", 0, "girth*0.24"]},
            {"name": "tail_b", "parent": "tail_a", "at": ["-tail3*tail_back", 0, "tail3*tail_lift"]},
            {"name": "tail_c", "parent": "tail_b", "at": ["-tail3*tail_back*0.55 - tail3*tip_back*0.45", 0, "tail3*tail_lift*0.55 + tail3*tip_lift*0.45"], "tail": ["-tail3*tip_back", 0, "tail3*tip_lift"]},
            {"name": "fore_upper_l", "parent": "chest", "at": ["girth*0.06", "body_w*0.60", "girth*0.32"]},
            {"name": "fore_lower_l", "parent": "fore_upper_l", "at": ["-fl*0.13", 0, "-fl*0.42"]},
            {"name": "fore_paw_l", "parent": "fore_lower_l", "at": ["fl*0.07", 0, "-fl*0.48"], "tail": ["paw*0.88", 0, "-fl*0.10"]},
            {"name": "hind_thigh_l", "parent": "root", "at": ["-girth*0.06", "body_w*0.62", "girth*0.14"]},
            {"name": "hind_shin_l", "parent": "hind_thigh_l", "at": ["hl*0.18", 0, "-hl*0.42"]},
            {"name": "hind_foot_l", "parent": "hind_shin_l", "at": ["-hl*0.24", 0, "-shin_drop"], "tail": ["foot_run", 0, "-hl*hock"]},
        ],
    },
    "bird": {
        "defaults": {"crest": 0.0},
        "derive": [("half_wing", "wing*0.5")],
        "bones": [
            {"name": "root", "at": [0, 0, "legs"]},
            {"name": "neck", "parent": "root", "at": ["body_l*0.56", 0, "body_r*0.98"], "tail": ["neck_x", 0, "neck_z"]},
            {"name": "head", "parent": "neck", "at": ["neck_x", 0, "neck_z"], "tail": ["head_r + beak", 0, 0]},
            {"name": "wing_l", "parent": "root", "at": ["body_l*0.24", "body_r*0.72", "body_r*0.92"], "tail": ["-half_wing*0.80", "-body_r*0.18", "-body_r*0.44"]},
            {"name": "wingtip_l", "parent": "wing_l", "at": ["-half_wing*0.80", "-body_r*0.18", "-body_r*0.44"], "tail": ["-half_wing*0.66", "-body_r*0.34", "-body_r*0.20"]},
            {"name": "tail_a", "parent": "root", "at": ["-body_l*0.74", 0, "body_r*0.28"], "tail": ["-tail", 0, "-tail*0.18"]},
            {"name": "thigh_l", "parent": "root", "at": [0, "leg_w", "body_r*0.18"]},
            {"name": "shank_l", "parent": "thigh_l", "at": ["legs*0.12", 0, "-legs*0.45 - body_r*0.18"]},
            {"name": "foot_l", "parent": "shank_l", "at": ["-legs*0.12", 0, "-legs*0.55"], "tail": ["toe", 0, 0]},
        ],
    },
}

SPECIES = {
    "person": {
        "template": "biped",
        "length": 1.72,
        "params": {},
        "coat": {},
    },
    "red_fox": {
        "template": "quadruped",
        "length": 0.68,
        "params": {
            "shoulder": 0.56, "hip": 0.56, "girth": 0.134, "aspect": 0.80, "torso": 0.48,
            "head": 0.220, "head_r": 0.086, "snout_r": 0.034, "neck_x": 0.09, "neck_z": 0.11,
            "neck_r": 0.082, "ear": 0.148, "ear_r": 0.062, "tail": 0.68, "tail_r": 0.072,
            "tail_lift": -0.34, "tail_back": 0.94, "tip_lift": -0.10, "tip_back": 0.98,
            "tail_fur": 0.062, "tail_tip": 0.28, "fur": 0.036, "leg_r": 0.030, "paw": 0.072,
            "hock": 0.21, "body_w": 0.058, "eye_r": 0.0175,
        },
        "coat": {
            "coat": (200, 84, 30), "under": (238, 232, 222), "back": (166, 62, 22),
            "throat": (242, 236, 226), "muzzle": (238, 230, 218), "dark": (38, 30, 26),
            "tail": (190, 78, 30), "band": (150, 56, 24), "tip": (246, 244, 238),
            "nose": (20, 17, 17), "eye": (206, 134, 34),
        },
    },
    "raccoon": {
        "template": "quadruped",
        "length": 0.62,
        "params": {
            "shoulder": 0.43, "hip": 0.53, "girth": 0.172, "aspect": 1.02, "torso": 0.48,
            "head": 0.205, "head_r": 0.108, "snout_r": 0.035, "neck_x": 0.06, "neck_z": 0.05,
            "neck_r": 0.104, "ear": 0.068, "ear_r": 0.070, "tail": 0.58, "tail_r": 0.088,
            "tail_lift": -0.14, "tail_back": 0.98, "tip_lift": -0.04, "tip_back": 0.99,
            "tail_fur": 0.070, "tail_bands": 6.0, "tail_tip": 0.16, "fur": 0.056,
            "leg_r": 0.032, "paw": 0.084, "hock": 0.08, "body_w": 0.104, "eye_r": 0.015,
        },
        "coat": {
            "coat": (122, 114, 104), "under": (176, 168, 156), "back": (64, 58, 52),
            "throat": (184, 178, 168), "muzzle": (236, 232, 224), "dark": (22, 20, 20),
            "tail": (162, 154, 140), "band": (26, 24, 22), "tip": (22, 20, 20),
            "nose": (18, 17, 17), "eye": (92, 60, 34),
        },
    },
    "grey_squirrel": {
        "template": "quadruped",
        "length": 0.26,
        "params": {
            "shoulder": 0.38, "hip": 0.48, "girth": 0.166, "aspect": 0.94, "torso": 0.50,
            "head": 0.24, "head_r": 0.092, "snout_r": 0.040, "neck_x": 0.05, "neck_z": 0.06,
            "neck_r": 0.078, "ear": 0.11, "ear_r": 0.060, "tail": 0.98, "tail_r": 0.148,
            "tail_lift": 0.94, "tail_back": 0.28, "tip_lift": 0.42, "tip_back": -0.68,
            "tail_fur": 0.082, "tail_tip": 0.18, "fur": 0.040, "leg_r": 0.028, "paw": 0.10,
            "hock": 0.13, "body_w": 0.096, "eye_r": 0.024,
        },
        "coat": {
            "coat": (136, 130, 122), "under": (234, 230, 222), "back": (114, 102, 90),
            "throat": (234, 230, 222), "muzzle": (146, 138, 128), "dark": (98, 90, 82),
            "tail": (98, 92, 86), "band": (76, 70, 64), "tip": (212, 208, 200),
            "nose": (52, 42, 42), "eye": (36, 26, 20),
        },
    },
    "red_squirrel": {
        "template": "quadruped",
        "length": 0.21,
        "params": {
            "shoulder": 0.38, "hip": 0.46, "girth": 0.142, "aspect": 0.90, "torso": 0.52,
            "head": 0.24, "head_r": 0.080, "snout_r": 0.036, "neck_x": 0.05, "neck_z": 0.05,
            "neck_r": 0.070, "ear": 0.142, "ear_r": 0.055, "tail": 0.88, "tail_r": 0.118,
            "tail_lift": 0.95, "tail_back": 0.30, "tip_lift": 0.35, "tip_back": -0.85,
            "tail_fur": 0.068, "tail_tip": 0.14, "fur": 0.030, "leg_r": 0.023, "paw": 0.10,
            "hock": 0.12, "body_w": 0.090, "eye_r": 0.023,
        },
        "coat": {
            "coat": (174, 74, 34), "under": (238, 232, 220), "back": (146, 58, 26),
            "throat": (238, 232, 220), "muzzle": (180, 84, 40), "dark": (112, 44, 22),
            "tail": (162, 66, 28), "band": (140, 56, 24), "tip": (198, 104, 52),
            "nose": (52, 36, 34), "eye": (32, 22, 18),
        },
    },
    "fox_squirrel": {
        "template": "quadruped",
        "length": 0.28,
        "params": {
            "shoulder": 0.36, "hip": 0.46, "girth": 0.156, "aspect": 0.94, "torso": 0.52,
            "head": 0.24, "head_r": 0.082, "snout_r": 0.038, "neck_x": 0.05, "neck_z": 0.05,
            "neck_r": 0.072, "ear": 0.102, "ear_r": 0.060, "tail": 0.88, "tail_r": 0.126,
            "tail_lift": 0.88, "tail_back": 0.36, "tip_lift": 0.24, "tip_back": -0.75,
            "tail_fur": 0.062, "tail_tip": 0.15, "fur": 0.032, "leg_r": 0.025, "paw": 0.10,
            "hock": 0.12, "body_w": 0.100, "eye_r": 0.022,
        },
        "coat": {
            "coat": (148, 120, 88), "under": (212, 134, 68), "back": (118, 98, 78),
            "throat": (210, 136, 72), "muzzle": (188, 136, 84), "dark": (104, 82, 60),
            "tail": (156, 108, 64), "band": (116, 84, 52), "tip": (208, 136, 70),
            "nose": (54, 44, 40), "eye": (32, 24, 18),
        },
    },
    "cat": {
        "template": "quadruped",
        "length": 0.46,
        "params": {
            "shoulder": 0.54, "hip": 0.56, "girth": 0.144, "aspect": 0.84, "torso": 0.50,
            "head": 0.146, "head_r": 0.102, "snout_r": 0.042, "neck_x": 0.05, "neck_z": 0.08,
            "neck_r": 0.084, "ear": 0.094, "ear_r": 0.058, "tail": 0.70, "tail_r": 0.042,
            "tail_lift": 0.20, "tail_back": 0.95, "tip_lift": 0.65, "tip_back": 0.55,
            "tail_fur": 0.028, "fur": 0.024, "leg_r": 0.033, "paw": 0.068, "hock": 0.24,
            "body_w": 0.068, "eye_r": 0.021,
        },
        "coat": {
            "coat": (148, 118, 86), "under": (216, 196, 168), "back": (84, 64, 44),
            "throat": (222, 206, 184), "muzzle": (206, 186, 158), "dark": (62, 46, 32),
            "tail": (136, 108, 78), "band": (66, 48, 34), "tip": (48, 36, 26),
            "nose": (192, 118, 116), "eye": (152, 188, 62),
        },
    },
    "dog": {
        "template": "quadruped",
        "length": 0.80,
        "params": {
            "shoulder": 0.68, "hip": 0.65, "girth": 0.172, "aspect": 0.84, "torso": 0.48,
            "head": 0.252, "head_r": 0.102, "snout_r": 0.055, "neck_x": 0.092, "neck_z": 0.105,
            "neck_r": 0.106, "ear": 0.118, "ear_r": 0.072, "tail": 0.49, "tail_r": 0.052,
            "tail_lift": 0.26, "tail_back": 0.95, "tip_lift": 0.46, "tip_back": 0.86,
            "tail_fur": 0.044, "fur": 0.032, "leg_r": 0.045, "paw": 0.088, "hock": 0.20,
            "body_w": 0.076, "eye_r": 0.016,
        },
        "coat": {
            "coat": (182, 134, 82), "under": (226, 202, 164), "back": (84, 58, 36),
            "throat": (232, 212, 178), "muzzle": (146, 106, 68), "dark": (54, 38, 26),
            "tail": (156, 112, 68), "band": (90, 62, 38), "tip": (64, 44, 28),
            "nose": (24, 21, 21), "eye": (114, 70, 32),
        },
    },
    "brown_rat": {
        "template": "quadruped",
        "length": 0.22,
        "params": {
            "shoulder": 0.32, "hip": 0.39, "girth": 0.160, "aspect": 0.95, "torso": 0.48,
            "head": 0.25, "head_r": 0.080, "snout_r": 0.038, "neck_x": 0.06, "neck_z": 0.01,
            "neck_r": 0.075, "ear": 0.090, "ear_r": 0.068, "tail": 0.90, "tail_r": 0.018,
            "tail_lift": -0.05, "tail_back": 1.0, "tip_lift": -0.05, "tip_back": 1.0,
            "fur": 0.036, "leg_r": 0.027, "paw": 0.09, "hock": 0.10, "body_w": 0.10, "eye_r": 0.018,
        },
        "coat": {
            "coat": (112, 96, 80), "under": (176, 166, 152), "back": (86, 72, 60),
            "throat": (162, 152, 138), "muzzle": (118, 102, 86), "dark": (182, 146, 138),
            "tail": (176, 142, 132), "band": (156, 124, 114), "tip": (170, 138, 128),
            "nose": (196, 142, 140), "eye": (24, 16, 16),
        },
    },
    "virginia_opossum": {
        "template": "quadruped",
        "length": 0.43,
        "params": {
            "shoulder": 0.39, "hip": 0.46, "girth": 0.166, "aspect": 1.02, "torso": 0.46,
            "head": 0.26, "head_r": 0.084, "snout_r": 0.040, "neck_x": 0.055, "neck_z": 0.04,
            "neck_r": 0.092, "ear": 0.082, "ear_r": 0.086, "tail": 0.68, "tail_r": 0.024,
            "tail_lift": -0.14, "tail_back": 0.98, "tip_lift": 0.08, "tip_back": 0.96,
            "fur": 0.060, "leg_r": 0.032, "paw": 0.09, "hock": 0.08, "body_w": 0.105, "eye_r": 0.0145,
        },
        "coat": {
            "coat": (166, 162, 154), "under": (146, 142, 136), "back": (110, 106, 100),
            "throat": (200, 196, 190), "muzzle": (232, 228, 222), "dark": (28, 26, 26),
            "tail": (208, 180, 172), "band": (192, 164, 156), "tip": (214, 188, 180),
            "nose": (224, 158, 158), "eye": (24, 18, 16),
        },
    },
    "striped_skunk": {
        "template": "quadruped",
        "length": 0.40,
        "params": {
            "shoulder": 0.42, "hip": 0.50, "girth": 0.162, "aspect": 1.0, "torso": 0.53,
            "head": 0.21, "head_r": 0.075, "snout_r": 0.036, "neck_x": 0.05, "neck_z": 0.05,
            "neck_r": 0.080, "ear": 0.060, "ear_r": 0.050, "tail": 0.64, "tail_r": 0.104,
            "tail_lift": 0.62, "tail_back": 0.78, "tip_lift": 0.90, "tip_back": 0.44,
            "tail_fur": 0.082, "tail_tip": 0.30, "fur": 0.050, "leg_r": 0.030, "paw": 0.10,
            "hock": 0.08, "body_w": 0.11, "eye_r": 0.013,
        },
        "coat": {
            "coat": (26, 26, 28), "under": (24, 24, 26), "back": (238, 236, 230),
            "throat": (24, 24, 26), "muzzle": (26, 26, 28), "dark": (18, 18, 20),
            "tail": (28, 28, 30), "band": (236, 234, 228), "tip": (236, 234, 228),
            "nose": (16, 15, 16), "eye": (24, 18, 16),
        },
    },
    "european_hedgehog": {
        "template": "quadruped",
        "length": 0.26,
        "params": {
            "shoulder": 0.44, "hip": 0.45, "girth": 0.240, "aspect": 1.30, "torso": 0.36,
            "head": 0.26, "head_r": 0.096, "snout_r": 0.034, "neck_x": 0.03, "neck_z": 0.01,
            "neck_r": 0.110, "ear": 0.060, "ear_r": 0.032, "tail": 0.08, "tail_r": 0.022,
            "tail_lift": -0.29, "tail_back": 0.96, "tip_lift": -0.29, "tip_back": 0.96,
            "spines": 0.16, "fur": 0.0, "leg_r": 0.030, "paw": 0.085, "hock": 0.06,
            "body_w": 0.12, "eye_r": 0.020,
        },
        "coat": {
            "coat": (112, 92, 72), "under": (152, 132, 110), "back": (176, 152, 120),
            "throat": (136, 116, 98), "muzzle": (78, 62, 50), "dark": (50, 40, 32),
            "tail": (108, 88, 68), "band": (64, 52, 42), "tip": (214, 196, 164),
            "nose": (18, 15, 15), "eye": (24, 18, 16),
        },
    },
    "eurasian_badger": {
        "template": "quadruped",
        "length": 0.75,
        "params": {
            "shoulder": 0.42, "hip": 0.45, "girth": 0.160, "aspect": 1.18, "torso": 0.48,
            "head": 0.22, "head_r": 0.080, "snout_r": 0.034, "neck_x": 0.06, "neck_z": 0.02,
            "neck_r": 0.112, "ear": 0.062, "ear_r": 0.050, "tail": 0.22, "tail_r": 0.046,
            "tail_lift": -0.24, "tail_back": 0.97, "tip_lift": -0.24, "tip_back": 0.97,
            "tail_fur": 0.040, "fur": 0.053, "leg_r": 0.042, "paw": 0.088, "hock": 0.08,
            "body_w": 0.098, "eye_r": 0.012,
        },
        "coat": {
            "coat": (132, 130, 126), "under": (26, 26, 26), "back": (162, 160, 156),
            "throat": (26, 26, 26), "muzzle": (242, 240, 236), "dark": (22, 22, 22),
            "tail": (148, 146, 142), "band": (122, 120, 116), "tip": (164, 162, 158),
            "nose": (20, 20, 20), "eye": (32, 26, 22),
        },
    },
    "stone_marten": {
        "template": "quadruped",
        "length": 0.45,
        "params": {
            "shoulder": 0.27, "hip": 0.30, "girth": 0.100, "aspect": 0.90, "torso": 0.61,
            "head": 0.18, "head_r": 0.055, "snout_r": 0.029, "neck_x": 0.08, "neck_z": 0.05,
            "neck_r": 0.050, "ear": 0.056, "ear_r": 0.050, "tail": 0.56, "tail_r": 0.056,
            "tail_lift": -0.10, "tail_back": 1.0, "tip_lift": -0.10, "tip_back": 1.0,
            "tail_fur": 0.042, "fur": 0.033, "leg_r": 0.020, "paw": 0.067, "hock": 0.15,
            "body_w": 0.067, "eye_r": 0.011,
        },
        "coat": {
            "coat": (102, 76, 56), "under": (92, 68, 50), "back": (84, 62, 46),
            "throat": (238, 232, 222), "muzzle": (108, 82, 62), "dark": (54, 40, 30),
            "tail": (78, 58, 42), "band": (64, 46, 34), "tip": (52, 38, 28),
            "nose": (42, 30, 30), "eye": (28, 20, 16),
        },
    },
    "brushtail_possum": {
        "template": "quadruped",
        "length": 0.42,
        "params": {
            "shoulder": 0.40, "hip": 0.45, "girth": 0.142, "aspect": 0.95, "torso": 0.58,
            "head": 0.19, "head_r": 0.070, "snout_r": 0.035, "neck_x": 0.05, "neck_z": 0.05,
            "neck_r": 0.080, "ear": 0.122, "ear_r": 0.060, "tail": 0.76, "tail_r": 0.072,
            "tail_lift": -0.20, "tail_back": 0.98, "tip_lift": -0.20, "tip_back": 0.98,
            "tail_fur": 0.052, "fur": 0.048, "leg_r": 0.026, "paw": 0.083, "hock": 0.08,
            "body_w": 0.095, "eye_r": 0.020,
        },
        "coat": {
            "coat": (104, 100, 98), "under": (218, 212, 196), "back": (74, 70, 68),
            "throat": (224, 218, 200), "muzzle": (118, 114, 108), "dark": (54, 48, 44),
            "tail": (54, 48, 44), "band": (44, 39, 36), "tip": (36, 32, 30),
            "nose": (218, 164, 164), "eye": (30, 22, 18),
        },
    },
    "ringtail_possum": {
        "template": "quadruped",
        "length": 0.33,
        "params": {
            "shoulder": 0.36, "hip": 0.42, "girth": 0.132, "aspect": 0.92, "torso": 0.56,
            "head": 0.20, "head_r": 0.070, "snout_r": 0.034, "neck_x": 0.05, "neck_z": 0.05,
            "neck_r": 0.075, "ear": 0.090, "ear_r": 0.060, "tail": 0.98, "tail_r": 0.032,
            "tail_lift": -0.15, "tail_back": 0.98, "tip_lift": 0.45, "tip_back": 0.85,
            "tail_fur": 0.020, "tail_tip": 0.35, "fur": 0.040, "leg_r": 0.024, "paw": 0.085,
            "hock": 0.09, "body_w": 0.090, "eye_r": 0.022,
        },
        "coat": {
            "coat": (128, 114, 100), "under": (226, 218, 202), "back": (106, 94, 82),
            "throat": (226, 218, 202), "muzzle": (140, 118, 98), "dark": (146, 94, 58),
            "tail": (232, 228, 218), "band": (34, 28, 24), "tip": (244, 242, 236),
            "nose": (210, 154, 150), "eye": (30, 22, 18),
        },
    },
    "feral_pigeon": {
        "template": "bird",
        "length": 0.32,
        "params": {
            "legs": 0.22, "body_l": 0.28, "body_r": 0.142, "neck_x": 0.09, "neck_z": 0.16,
            "head_r": 0.056, "beak": 0.056, "beak_r": 0.0125, "wing": 0.69, "tail": 0.34,
            "tail_w": 0.22, "leg_r": 0.014, "toe": 0.094, "eye_r": 0.012, "leg_w": 0.068,
        },
        "coat": {
            "coat": (126, 132, 144), "under": (142, 148, 158), "back": (158, 164, 174),
            "muzzle": (92, 98, 112), "tip": (38, 40, 48), "nose": (54, 50, 52),
            "legs": (188, 78, 78), "eye": (224, 122, 34),
        },
    },
    "house_sparrow": {
        "template": "bird",
        "length": 0.15,
        "params": {
            "legs": 0.21, "body_l": 0.27, "body_r": 0.152, "neck_x": 0.05, "neck_z": 0.10,
            "head_r": 0.075, "beak": 0.067, "beak_r": 0.026, "wing": 0.50, "tail": 0.37,
            "tail_w": 0.23, "leg_r": 0.012, "toe": 0.10, "eye_r": 0.0125, "leg_w": 0.050,
        },
        "coat": {
            "coat": (142, 106, 72), "under": (196, 190, 180), "back": (120, 84, 52),
            "muzzle": (118, 118, 120), "tip": (64, 46, 32), "nose": (56, 50, 46),
            "legs": (170, 140, 118), "eye": (28, 22, 18),
        },
    },
    "carrion_crow": {
        "template": "bird",
        "length": 0.48,
        "params": {
            "legs": 0.24, "body_l": 0.25, "body_r": 0.128, "neck_x": 0.05, "neck_z": 0.10,
            "head_r": 0.058, "beak": 0.102, "beak_r": 0.019, "wing": 0.67, "tail": 0.37,
            "tail_w": 0.21, "leg_r": 0.013, "toe": 0.094, "eye_r": 0.0085, "leg_w": 0.072,
        },
        "coat": {
            "coat": (34, 36, 44), "under": (36, 38, 46), "back": (46, 50, 64),
            "muzzle": (30, 32, 40), "tip": (26, 28, 36), "nose": (22, 22, 24),
            "legs": (28, 28, 30), "eye": (42, 34, 28),
        },
    },
}

QUADRUPED_SPECS = {
    "red_fox": {
        "waist_tuck": 0.72, "chest_depth": 1.18, "belly_lift": 0.26, "chest_drop": 0.22,
        "spine_arch": 0.04, "shoulder_flare": 0.12, "haunch_flare": 0.16,
        "snout_taper": 0.30, "cheek_puff": 1.34, "brow_stop": 0.28, "jaw_depth": 0.42,
        "ear_flop": 0.0, "ear_round": 0.0, "ear_tuft": 0.0, "tail_plume": 0.90, "tail_aspect": 0.94,
        "leg_bulk": 0.86, "eye_color": (0.045, 0.018, 0.004), "nose_color": (0.035, 0.03, 0.03),
        "slit_pupil": True, "fur_cards": True,
    },
    "raccoon": {
        "waist_tuck": 1.12, "chest_depth": 1.02, "belly_lift": -0.05, "chest_drop": 0.06,
        "spine_arch": 0.26, "shoulder_flare": 0.12, "haunch_flare": 0.24,
        "snout_taper": 0.40, "cheek_puff": 1.44, "brow_stop": 0.22, "jaw_depth": 0.42,
        "ear_flop": 0.0, "ear_round": 0.72, "ear_tuft": 0.0, "tail_plume": 1.24, "tail_aspect": 1.02,
        "leg_bulk": 1.04, "eye_color": (0.28, 0.18, 0.09), "nose_color": (0.04, 0.038, 0.038),
    },
    "grey_squirrel": {
        "waist_tuck": 0.94, "chest_depth": 0.96, "belly_lift": 0.12, "chest_drop": 0.06,
        "spine_arch": 0.22, "shoulder_flare": 0.08, "haunch_flare": 0.26,
        "snout_taper": 0.48, "cheek_puff": 1.28, "brow_stop": 0.18, "jaw_depth": 0.40,
        "ear_flop": 0.0, "ear_round": 0.42, "ear_tuft": 0.0, "tail_plume": 1.32, "tail_aspect": 0.78,
        "leg_bulk": 0.94, "eye_color": (0.14, 0.09, 0.06), "nose_color": (0.16, 0.12, 0.12), "squirrel_tail": True,
    },
    "red_squirrel": {
        "waist_tuck": 0.92, "chest_depth": 0.94, "belly_lift": 0.14, "chest_drop": 0.06,
        "spine_arch": 0.22, "shoulder_flare": 0.08, "haunch_flare": 0.24,
        "snout_taper": 0.46, "cheek_puff": 1.24, "brow_stop": 0.18, "jaw_depth": 0.38,
        "ear_flop": 0.0, "ear_round": 0.22, "ear_tuft": 1.0, "tail_plume": 1.30, "tail_aspect": 0.80,
        "leg_bulk": 0.92, "eye_color": (0.14, 0.09, 0.06), "nose_color": (0.16, 0.10, 0.09), "squirrel_tail": True,
    },
    "fox_squirrel": {
        "waist_tuck": 0.96, "chest_depth": 0.98, "belly_lift": 0.10, "chest_drop": 0.06,
        "spine_arch": 0.22, "shoulder_flare": 0.08, "haunch_flare": 0.26,
        "snout_taper": 0.48, "cheek_puff": 1.26, "brow_stop": 0.18, "jaw_depth": 0.40,
        "ear_flop": 0.0, "ear_round": 0.46, "ear_tuft": 0.0, "tail_plume": 1.32, "tail_aspect": 0.82,
        "leg_bulk": 0.96, "eye_color": (0.14, 0.09, 0.06), "nose_color": (0.16, 0.12, 0.11), "squirrel_tail": True,
    },
    "cat": {
        "waist_tuck": 0.74, "chest_depth": 1.08, "belly_lift": 0.26, "chest_drop": 0.16,
        "spine_arch": 0.06, "shoulder_flare": 0.16, "haunch_flare": 0.18,
        "snout_taper": 0.56, "cheek_puff": 1.32, "brow_stop": 0.26, "jaw_depth": 0.46,
        "ear_flop": 0.0, "ear_round": 0.04, "ear_tuft": 0.0, "tail_plume": 0.98, "tail_aspect": 1.0,
        "leg_bulk": 0.88, "eye_color": (0.56, 0.76, 0.22), "nose_color": (0.76, 0.42, 0.42),
    },
    "dog": {
        "waist_tuck": 0.72, "chest_depth": 1.28, "belly_lift": 0.30, "chest_drop": 0.28,
        "spine_arch": -0.02, "shoulder_flare": 0.20, "haunch_flare": 0.22,
        "snout_taper": 0.62, "cheek_puff": 1.12, "brow_stop": 0.32, "jaw_depth": 0.54,
        "ear_flop": 1.0, "ear_round": 0.48, "ear_tuft": 0.0, "tail_plume": 1.12, "tail_aspect": 0.96,
        "leg_bulk": 1.02, "eye_color": (0.38, 0.22, 0.09), "nose_color": (0.05, 0.045, 0.045),
    },
    "brown_rat": {
        "waist_tuck": 1.08, "chest_depth": 0.92, "belly_lift": -0.04, "chest_drop": 0.04,
        "spine_arch": 0.18, "shoulder_flare": 0.06, "haunch_flare": 0.18,
        "snout_taper": 0.38, "cheek_puff": 1.12, "brow_stop": 0.14, "jaw_depth": 0.36,
        "ear_flop": 0.0, "ear_round": 0.95, "ear_tuft": 0.0, "tail_plume": 0.90, "tail_slender": True,
        "leg_bulk": 0.92, "eye_color": (0.10, 0.07, 0.06), "nose_color": (0.76, 0.52, 0.52),
    },
    "virginia_opossum": {
        "waist_tuck": 1.12, "chest_depth": 1.02, "belly_lift": -0.05, "chest_drop": 0.06,
        "spine_arch": 0.16, "shoulder_flare": 0.08, "haunch_flare": 0.18,
        "snout_taper": 0.32, "cheek_puff": 1.16, "brow_stop": 0.14, "jaw_depth": 0.38,
        "ear_flop": 0.0, "ear_round": 0.90, "ear_tuft": 0.0, "tail_plume": 0.95, "tail_slender": True,
        "leg_bulk": 1.00, "eye_color": (0.10, 0.07, 0.06), "nose_color": (0.88, 0.58, 0.58),
    },
    "striped_skunk": {
        "waist_tuck": 1.14, "chest_depth": 0.96, "belly_lift": -0.06, "chest_drop": 0.04,
        "spine_arch": 0.22, "shoulder_flare": 0.08, "haunch_flare": 0.24,
        "snout_taper": 0.42, "cheek_puff": 1.12, "brow_stop": 0.16, "jaw_depth": 0.38,
        "ear_flop": 0.0, "ear_round": 0.82, "ear_tuft": 0.0, "tail_plume": 1.48, "tail_aspect": 0.90,
        "leg_bulk": 0.98, "eye_color": (0.10, 0.07, 0.06), "nose_color": (0.04, 0.04, 0.04),
    },
    "european_hedgehog": {
        "waist_tuck": 1.18, "chest_depth": 1.04, "belly_lift": -0.10, "chest_drop": 0.02,
        "spine_arch": 0.24, "shoulder_flare": 0.06, "haunch_flare": 0.14,
        "snout_taper": 0.34, "cheek_puff": 1.10, "brow_stop": 0.12, "jaw_depth": 0.34,
        "ear_flop": 0.0, "ear_round": 0.90, "ear_tuft": 0.0, "tail_plume": 0.85, "tail_slender": True,
        "leg_bulk": 0.88, "eye_color": (0.10, 0.07, 0.06), "nose_color": (0.05, 0.04, 0.04), "spiky": True,
    },
    "eurasian_badger": {
        "waist_tuck": 1.14, "chest_depth": 1.12, "belly_lift": -0.08, "chest_drop": 0.10,
        "spine_arch": 0.16, "shoulder_flare": 0.22, "haunch_flare": 0.22,
        "snout_taper": 0.42, "cheek_puff": 1.24, "brow_stop": 0.14, "jaw_depth": 0.44,
        "ear_flop": 0.0, "ear_round": 0.85, "ear_tuft": 0.0, "tail_plume": 1.06, "tail_aspect": 1.10,
        "leg_bulk": 1.16, "eye_color": (0.14, 0.10, 0.08), "nose_color": (0.05, 0.045, 0.045),
    },
    "stone_marten": {
        "waist_tuck": 0.86, "chest_depth": 0.98, "belly_lift": 0.16, "chest_drop": 0.10,
        "spine_arch": 0.12, "shoulder_flare": 0.10, "haunch_flare": 0.16,
        "snout_taper": 0.44, "cheek_puff": 1.16, "brow_stop": 0.18, "jaw_depth": 0.38,
        "ear_flop": 0.0, "ear_round": 0.72, "ear_tuft": 0.0, "tail_plume": 1.22, "tail_aspect": 1.0,
        "leg_bulk": 0.96, "eye_color": (0.14, 0.10, 0.08), "nose_color": (0.14, 0.09, 0.09),
    },
    "brushtail_possum": {
        "waist_tuck": 1.00, "chest_depth": 0.98, "belly_lift": 0.06, "chest_drop": 0.06,
        "spine_arch": 0.16, "shoulder_flare": 0.10, "haunch_flare": 0.20,
        "snout_taper": 0.46, "cheek_puff": 1.22, "brow_stop": 0.18, "jaw_depth": 0.38,
        "ear_flop": 0.0, "ear_round": 0.30, "ear_tuft": 0.0, "tail_plume": 1.28, "tail_aspect": 1.0,
        "leg_bulk": 0.96, "eye_color": (0.14, 0.10, 0.08), "nose_color": (0.86, 0.62, 0.62),
    },
    "ringtail_possum": {
        "waist_tuck": 0.98, "chest_depth": 0.96, "belly_lift": 0.08, "chest_drop": 0.06,
        "spine_arch": 0.16, "shoulder_flare": 0.08, "haunch_flare": 0.18,
        "snout_taper": 0.46, "cheek_puff": 1.22, "brow_stop": 0.18, "jaw_depth": 0.38,
        "ear_flop": 0.0, "ear_round": 0.78, "ear_tuft": 0.0, "tail_plume": 0.95, "tail_slender": True,
        "leg_bulk": 0.92, "eye_color": (0.14, 0.10, 0.08), "nose_color": (0.82, 0.56, 0.54),
    },
}

BIRD_SPECS = {
    "feral_pigeon": {
        "eye_color": (0.90, 0.45, 0.10),
        "beak_color": (0.20, 0.19, 0.21),
        "leg_color": (0.76, 0.30, 0.30),
        "cere": True,
        "tail_fan": 1.08,
    },
    "house_sparrow": {
        "eye_color": (0.12, 0.08, 0.06),
        "beak_color": (0.22, 0.19, 0.17),
        "leg_color": (0.64, 0.50, 0.40),
        "cere": False,
        "tail_fan": 0.94,
    },
    "carrion_crow": {
        "eye_color": (0.18, 0.14, 0.12),
        "beak_color": (0.07, 0.07, 0.08),
        "leg_color": (0.10, 0.10, 0.11),
        "cere": False,
        "tail_fan": 1.04,
    },
}


def eval_term(val, params):
    if isinstance(val, (int, float)):
        return float(val)
    return float(eval(str(val), {"__builtins__": {}}, params))


def eval_vec3(arr, params, scale):
    return Vector((
        eval_term(arr[0], params) * scale,
        eval_term(arr[1], params) * scale,
        eval_term(arr[2], params) * scale,
    ))


def twin_name(name):
    if name.endswith("_l"):
        return name[:-2] + "_r"
    return None


def flip_y(v):
    return Vector((v.x, -v.y, v.z))


def expand_bone_defs(template):
    out = []
    for b in template["bones"]:
        out.append(dict(b))
        tw = twin_name(b["name"])
        if tw is not None:
            parent = b.get("parent", "")
            p_tw = twin_name(parent) if parent else None
            nb = dict(b)
            nb["name"] = tw
            nb["parent"] = p_tw if p_tw is not None else parent
            out.append(nb)
    return out


def create_armature(bones):
    arm_data = bpy.data.armatures.new("Armature")
    arm_obj = bpy.data.objects.new("Armature", arm_data)
    bpy.context.scene.collection.objects.link(arm_obj)
    bpy.context.view_layer.objects.active = arm_obj
    bpy.ops.object.mode_set(mode="EDIT")
    eb_map = {}
    for b in bones:
        eb = arm_data.edit_bones.new(b["name"])
        eb.head = b["head"]
        eb.tail = b["head"] + b["tail"]
        if (eb.tail - eb.head).length < 1e-4:
            eb.tail = eb.head + Vector((0.0, 0.0, 0.01))
        eb.use_connect = False
        eb_map[b["name"]] = eb
    for b in bones:
        if b["parent_name"] is not None:
            eb_map[b["name"]].parent = eb_map[b["parent_name"]]
    bpy.ops.object.mode_set(mode="OBJECT")
    return arm_obj


def make_noise_2d(h, w, gh, gw, seed):
    rng = np.random.default_rng(seed)
    grid = rng.random((gh + 1, gw + 1), dtype=np.float32)
    grid[-1, :] = grid[0, :]
    grid[:, -1] = grid[:, 0]
    y = np.linspace(0, gh, h, endpoint=False, dtype=np.float32)
    x = np.linspace(0, gw, w, endpoint=False, dtype=np.float32)
    yi = np.floor(y).astype(np.int32)
    xi = np.floor(x).astype(np.int32)
    yf = y - yi
    xf = x - xi
    ys = yf * yf * (3.0 - 2.0 * yf)
    xs = xf * xf * (3.0 - 2.0 * xf)
    c00 = grid[yi[:, None], xi[None, :]]
    c10 = grid[yi[:, None], xi[None, :] + 1]
    c01 = grid[yi[:, None] + 1, xi[None, :]]
    c11 = grid[yi[:, None] + 1, xi[None, :] + 1]
    a = c00 * (1.0 - xs[None, :]) + c10 * xs[None, :]
    b = c01 * (1.0 - xs[None, :]) + c11 * xs[None, :]
    return a * (1.0 - ys[:, None]) + b * ys[:, None]


def fur_layers(sz, seed, stretch_u=20, stretch_v=180):
    under = 0.55 * make_noise_2d(sz, sz, 24, 14, seed + 1) + 0.45 * make_noise_2d(sz, sz, 56, 26, seed + 5)
    warp = (make_noise_2d(sz, sz, 18, 18, seed + 11) - 0.5) * 14.0
    m1 = make_noise_2d(sz, sz, stretch_v, stretch_u, seed + 19)
    m2 = make_noise_2d(sz, sz, min(sz // 2, stretch_v * 2), min(sz // 4, stretch_u * 2), seed + 29)
    guard = make_noise_2d(sz, sz, min(sz // 2, int(stretch_v * 2.6)), min(sz // 3, int(stretch_u * 2.8)), seed + 43)
    idx_y = (np.arange(sz)[:, None] + warp.astype(np.int32)) % sz
    idx_x = np.arange(sz)[None, :]
    m1 = m1[idx_y, idx_x]
    guard = guard[idx_y, idx_x]
    tick = make_noise_2d(sz, sz, 220, 110, seed + 61)
    hf = np.clip(0.24 * under + 0.34 * m1 + 0.24 * m2 + 0.18 * guard, 0.0, 1.0)
    return hf, under, m1, guard, tick


def height_to_normal(height, strength=3.4):
    gx = (np.roll(height, -1, axis=1) - np.roll(height, 1, axis=1)) * strength
    gy = (np.roll(height, -1, axis=0) - np.roll(height, 1, axis=0)) * strength
    nz = np.ones_like(height)
    inv_len = 1.0 / np.sqrt(gx * gx + gy * gy + nz * nz)
    nx = -gx * inv_len
    ny = -gy * inv_len
    nz = nz * inv_len
    out = np.empty((height.shape[0], height.shape[1], 4), dtype=np.float32)
    out[:, :, 0] = 0.5 + 0.5 * nx
    out[:, :, 1] = 0.5 + 0.5 * ny
    out[:, :, 2] = 0.5 + 0.5 * nz
    out[:, :, 3] = 1.0
    return out


def pack_rgba_image(name, rgba, colorspace="sRGB", has_alpha=False):
    old_im = bpy.data.images.get(name)
    if old_im is not None:
        bpy.data.images.remove(old_im)
    h, w, _ = rgba.shape
    img = bpy.data.images.new(name, width=w, height=h, alpha=has_alpha, float_buffer=False)
    img.file_format = "PNG"
    img.colorspace_settings.name = colorspace
    img.pixels.foreach_set(np.clip(rgba, 0.0, 1.0).astype(np.float32).ravel())
    img.pack()
    return img


def build_pbr_material(name, albedo_rgba, normal_rgba=None, rough_rgba=None, rough_val=0.82, metallic=0.0, normal_str=0.85, coat_w=0.0, coat_rough=0.08, alpha_cut=None):
    old_m = bpy.data.materials.get(name)
    if old_m is not None:
        bpy.data.materials.remove(old_m)
    mat = bpy.data.materials.new(name)
    nt = mat.node_tree
    nt.nodes.clear()
    out = nt.nodes.new("ShaderNodeOutputMaterial")
    bsdf = nt.nodes.new("ShaderNodeBsdfPrincipled")
    bsdf.inputs["Metallic"].default_value = metallic
    bsdf.inputs["Roughness"].default_value = rough_val
    bsdf.inputs["Coat Weight"].default_value = coat_w
    bsdf.inputs["Coat Roughness"].default_value = coat_rough
    nt.links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])
    if isinstance(albedo_rgba, np.ndarray):
        tex_a = nt.nodes.new("ShaderNodeTexImage")
        tex_a.image = pack_rgba_image(name + "_albedo", albedo_rgba, "sRGB", has_alpha=(alpha_cut is not None))
        nt.links.new(tex_a.outputs["Color"], bsdf.inputs["Base Color"])
        if alpha_cut is not None:
            mat.use_backface_culling = False
            clip = nt.nodes.new("ShaderNodeMath")
            clip.operation = "GREATER_THAN"
            clip.inputs[1].default_value = alpha_cut
            nt.links.new(tex_a.outputs["Alpha"], clip.inputs[0])
            nt.links.new(clip.outputs["Value"], bsdf.inputs["Alpha"])
    else:
        bsdf.inputs["Base Color"].default_value = (albedo_rgba[0], albedo_rgba[1], albedo_rgba[2], 1.0)
    if rough_rgba is not None:
        tex_r = nt.nodes.new("ShaderNodeTexImage")
        tex_r.image = pack_rgba_image(name + "_rough", rough_rgba, "Non-Color", has_alpha=False)
        nt.links.new(tex_r.outputs["Color"], bsdf.inputs["Roughness"])
    if normal_rgba is not None:
        tex_n = nt.nodes.new("ShaderNodeTexImage")
        tex_n.image = pack_rgba_image(name + "_normal", normal_rgba, "Non-Color", has_alpha=False)
        nm = nt.nodes.new("ShaderNodeNormalMap")
        nm.inputs["Strength"].default_value = normal_str
        nt.links.new(tex_n.outputs["Color"], nm.inputs["Color"])
        nt.links.new(nm.outputs["Normal"], bsdf.inputs["Normal"])
    return mat


def build_eye_material(name, iris_rgb, sclera=False, slit_pupil=False):
    sz = 256
    u = np.linspace(0.0, 1.0, sz, dtype=np.float32)[None, :]
    v = np.linspace(0.0, 1.0, sz, dtype=np.float32)[:, None]
    u = np.broadcast_to(u, (sz, sz))
    v = np.broadcast_to(v, (sz, sz))
    du = u - 0.5
    dv = v - 0.5
    r = np.sqrt((du * 2.0) ** 2 + (dv * 2.0) ** 2)
    ang = np.arctan2(dv, du)
    fibers = 0.97 + 0.03 * np.sin(ang * 28.0 + r * 14.0) + 0.02 * np.cos(ang * 54.0)
    iris = np.array(iris_rgb, dtype=np.float32)
    pupil = np.array([0.012, 0.012, 0.015], dtype=np.float32)
    limbal = iris * 0.24
    if sclera:
        outer = np.array([0.88, 0.86, 0.83], dtype=np.float32)
        m_limbal = 1.0 - smoothstep(0.32, 0.40, r)
        m_iris = 1.0 - smoothstep(0.27, 0.34, r)
        m_pupil = 1.0 - smoothstep(0.14, 0.19, r)
    else:
        outer = iris * 0.18
        m_limbal = 1.0 - smoothstep(0.35, 0.46, r)
        m_iris = 1.0 - smoothstep(0.28, 0.38, r)
        if slit_pupil:
            r_slit = np.sqrt((du * 4.0) ** 2 + (dv * 1.50) ** 2)
            m_pupil = 1.0 - smoothstep(0.22, 0.32, r_slit)
        else:
            m_pupil = 1.0 - smoothstep(0.16, 0.22, r)
    iris_tex = np.clip(iris[None, None, :] * fibers[:, :, None], 0.0, 1.0)
    col = outer * (1.0 - m_limbal[:, :, None]) + limbal * m_limbal[:, :, None]
    col = col * (1.0 - m_iris[:, :, None]) + iris_tex * m_iris[:, :, None]
    col = col * (1.0 - m_pupil[:, :, None]) + pupil * m_pupil[:, :, None]
    lid_shadow = 1.0 - 0.28 * smoothstep(0.55, 0.78, v)
    col = np.clip(col * lid_shadow[:, :, None], 0.0, 1.0)
    alb = np.concatenate([col, np.ones((sz, sz, 1), dtype=np.float32)], axis=-1)
    return build_pbr_material(name, alb, rough_val=0.04, coat_w=1.0, coat_rough=0.02)


def point_seg_dist(p, a, b):
    ab = b - a
    l2 = ab.length_squared
    if l2 < 1e-10:
        return (p - a).length
    t = max(0.0, min(1.0, (p - a).dot(ab) / l2))
    proj = a + ab * t
    return (p - proj).length


def char_euler_to_bone_quat(deg_xyz, rest_mat):
    rx, ry, rz = math.radians(deg_xyz[0]), math.radians(deg_xyz[1]), math.radians(deg_xyz[2])
    r_char = Euler((rx, ry, rz), "XYZ").to_matrix()
    r_local = rest_mat.transposed() @ r_char @ rest_mat
    return r_local.to_quaternion()


def reset_armature_pose(arm_obj):
    for pb in arm_obj.pose.bones:
        pb.rotation_mode = "QUATERNION"
        pb.location = (0.0, 0.0, 0.0)
        pb.rotation_quaternion = (1.0, 0.0, 0.0, 0.0)
        pb.scale = (1.0, 1.0, 1.0)


def bake_action(arm_obj, mesh_obj, clip_name, n_frames, n_keys, pose_fn, rest_mats, clamp_mode="ground"):
    act = bpy.data.actions.new(clip_name)
    arm_obj.animation_data.action = act
    prev_q = {}
    frames = [1 + int(round(k * n_frames / n_keys)) for k in range(n_keys + 1)]
    clamp_mask = None
    if clamp_mode == "ground" and mesh_obj is not None and len(mesh_obj.data.vertices) > 0:
        skip_g = {
            vg.index for vg in mesh_obj.vertex_groups
            if vg.name.startswith("tail_") or vg.name in ("head", "neck", "ear_l", "ear_r")
        }
        if skip_g:
            cm = np.ones(len(mesh_obj.data.vertices), dtype=bool)
            for vi, v in enumerate(mesh_obj.data.vertices):
                if v.groups:
                    top_g = max(v.groups, key=lambda g: g.weight)
                    if top_g.group in skip_g:
                        cm[vi] = False
            if np.any(cm):
                clamp_mask = cm
    for f in frames:
        t = (f - 1) / float(n_frames)
        shift_char, rots = pose_fn(t)[:2]
        for pb in arm_obj.pose.bones:
            bname = pb.name
            pb.rotation_mode = "QUATERNION"
            deg = rots.get(bname, (0.0, 0.0, 0.0))
            q = char_euler_to_bone_quat(deg, rest_mats[bname])
            if bname in prev_q and prev_q[bname].dot(q) < 0.0:
                q = -q
            prev_q[bname] = q.copy()
            pb.rotation_quaternion = q
            pb.keyframe_insert(data_path="rotation_quaternion", frame=f)
            if bname == "root":
                loc_local = rest_mats[bname].transposed() @ Vector(shift_char)
                pb.location = loc_local
        if clamp_mode != "none" and mesh_obj is not None and "root" in arm_obj.pose.bones:
            bpy.context.view_layer.update()
            deps = bpy.context.evaluated_depsgraph_get()
            ev = mesh_obj.evaluated_get(deps)
            me = ev.to_mesh()
            if len(me.vertices) > 0:
                cos = np.empty(len(me.vertices) * 3, dtype=np.float32)
                me.vertices.foreach_get("co", cos)
                zs = cos[2::3]
                if clamp_mask is not None and len(clamp_mask) == len(zs):
                    min_z = float(zs[clamp_mask].min())
                else:
                    min_z = float(zs.min())
                ev.to_mesh_clear()
                dz_fix = 0.0
                if clamp_mode == "ground":
                    dz_fix = -min_z + 0.0005
                elif clamp_mode == "min_floor" and min_z < 0.002:
                    dz_fix = 0.002 - min_z
                if abs(dz_fix) > 1e-5:
                    if clip_name == "eat" and float(zs.min()) + dz_fix < 0.0003:
                        dz_fix = -float(zs.min()) + 0.0005
                    adj = Vector((shift_char[0], shift_char[1], shift_char[2] + dz_fix))
                    arm_obj.pose.bones["root"].location = rest_mats["root"].transposed() @ adj
            else:
                ev.to_mesh_clear()
        if "root" in arm_obj.pose.bones:
            arm_obj.pose.bones["root"].keyframe_insert(data_path="location", frame=f)
    if clamp_mode == "clip_ground" and mesh_obj is not None and "root" in arm_obj.pose.bones:
        clip_min_z = float("inf")
        for f in frames:
            bpy.context.scene.frame_set(f)
            bpy.context.view_layer.update()
            deps = bpy.context.evaluated_depsgraph_get()
            ev = mesh_obj.evaluated_get(deps)
            me = ev.to_mesh()
            if len(me.vertices) > 0:
                cos = np.empty(len(me.vertices) * 3, dtype=np.float32)
                me.vertices.foreach_get("co", cos)
                zs = cos[2::3]
                clip_min_z = min(clip_min_z, float(zs[clamp_mask].min() if clamp_mask is not None else zs.min()))
            ev.to_mesh_clear()
        if clip_min_z < float("inf") and clip_min_z < 0.0005:
            clip_dz = 0.0005 - clip_min_z
            for f in frames:
                t = (f - 1) / float(n_frames)
                shift_char = pose_fn(t)[0]
                adj = Vector((shift_char[0], shift_char[1], shift_char[2] + clip_dz))
                arm_obj.pose.bones["root"].location = rest_mats["root"].transposed() @ adj
                arm_obj.pose.bones["root"].keyframe_insert(data_path="location", frame=f)
    track = arm_obj.animation_data.nla_tracks.new()
    track.name = clip_name
    strip = track.strips.new(clip_name, 1, act)
    strip.name = clip_name
    track.mute = True
    arm_obj.animation_data.action = None


def solve_leg_ik_2d(rest_u, rest_v, target_x, target_z, bend_sign=1, parent_pitch_deg=0.0):
    ux, uz = float(rest_u[0]), float(rest_u[1])
    vx, vz = float(rest_v[0]), float(rest_v[1])
    l1 = max(math.hypot(ux, uz), 1e-4)
    l2 = max(math.hypot(vx, vz), 1e-4)
    t1_rest = math.atan2(-ux, -uz)
    t2_rest = math.atan2(-vx, -vz)
    r = math.hypot(target_x, target_z)
    r_max = 0.992 * (l1 + l2)
    r_min = abs(l1 - l2) + 1e-4
    if r > r_max and r > 1e-6:
        sc = r_max / r
        target_x *= sc
        target_z *= sc
        r = r_max
    elif r < r_min and r > 1e-6:
        sc = r_min / r
        target_x *= sc
        target_z *= sc
        r = r_min
    phi = math.atan2(-target_x, -target_z)
    cos_a1 = max(-1.0, min(1.0, (l1 * l1 + r * r - l2 * l2) / max(2.0 * l1 * r, 1e-6)))
    a1 = math.acos(cos_a1)
    t1_world = phi + bend_sign * a1
    u_wx = -l1 * math.sin(t1_world)
    u_wz = -l1 * math.cos(t1_world)
    t2_world = math.atan2(-(target_x - u_wx), -(target_z - u_wz))
    up_deg = math.degrees(t1_world - t1_rest) - parent_pitch_deg
    lo_deg = math.degrees((t2_world - t2_rest) - (t1_world - t1_rest))
    foot_deg = -math.degrees(t2_world - t2_rest)
    return up_deg, lo_deg, foot_deg


def leg_ik_grounded(phase, rest_u, rest_v, half_stride, dz_cur, lift_h, bend_sign=1, duty=0.60, parent_pitch_deg=0.0):
    p = phase % 1.0
    rx = float(rest_u[0]) + float(rest_v[0])
    rz = float(rest_u[1]) + float(rest_v[1])
    l_tot = max(math.hypot(float(rest_u[0]), float(rest_u[1])) + math.hypot(float(rest_v[0]), float(rest_v[1])), 1e-4)
    tz_st = max(-0.93 * l_tot, min(-0.30 * l_tot, rz - dz_cur))
    max_hs = math.sqrt(max(1e-6, (0.968 * l_tot) ** 2 - tz_st * tz_st))
    hs = min(half_stride, 0.90 * max_hs)
    cx = max(-max_hs + hs, min(max_hs - hs, rx))
    if p < duty:
        u = p / duty
        tx = cx + hs * (1.0 - 2.0 * u)
        tz = tz_st
        up_p, lo_p, ft_p = solve_leg_ik_2d(rest_u, rest_v, tx, tz, bend_sign, parent_pitch_deg)
    else:
        u = (p - duty) / max(1.0 - duty, 1e-4)
        s_ret = 0.5 - 0.5 * math.cos(math.pi * u)
        lift = (math.sin(math.pi * u) ** 0.16) * lift_h
        tx = cx + hs * (2.0 * s_ret - 1.0)
        tz = tz_st + lift
        up_p, lo_p, ft_p = solve_leg_ik_2d(rest_u, rest_v, tx, tz, bend_sign, parent_pitch_deg)
        ft_p -= 14.0 * math.sin(math.pi * u)
    return up_p, lo_p, ft_p


def quad_leg_grounded(phase, amp_up, amp_lo, is_fore=True, swing_lo_scale=None, duty=0.60):
    p = phase % 1.0
    s_amp = min(0.96, math.sin(math.radians(amp_up)))
    if p < duty:
        u = p / duty
        u_lin = 1.0 - 2.0 * u
        up_p = -math.degrees(math.asin(max(-0.96, min(0.96, s_amp * u_lin))))
        lo_p = 0.0
        paw_p = -up_p
    else:
        u = (p - duty) / max(1.0 - duty, 1e-4)
        lift = math.sin(math.pi * u) ** 0.72
        s_ret = 0.5 - 0.5 * math.cos(math.pi * u)
        u_lin = 1.0 - 2.0 * s_ret
        up_p = math.degrees(math.asin(max(-0.96, min(0.96, s_amp * u_lin))))
        lo_sc = swing_lo_scale if swing_lo_scale is not None else (1.0 if is_fore else 0.88)
        lo_p = amp_lo * lo_sc * lift
        paw_p = -0.35 * lo_p - (4.0 if is_fore else 3.0) * lift
    return up_p, lo_p, paw_p


def author_quadruped_actions(sp, arm_obj, mesh_obj, bones, by_name, scale, rest_mats):
    leg_h = max(bones[by_name["root"]]["head"].z, 0.05)
    fl_u_v = bones[by_name["fore_upper_l"]]["tail"]
    fl_l_v = bones[by_name["fore_lower_l"]]["tail"]
    fr_u_v = bones[by_name["fore_upper_r"]]["tail"]
    fr_l_v = bones[by_name["fore_lower_r"]]["tail"]
    hl_u_v = bones[by_name["hind_thigh_l"]]["tail"]
    hl_l_v = bones[by_name["hind_shin_l"]]["tail"]
    hr_u_v = bones[by_name["hind_thigh_r"]]["tail"]
    hr_l_v = bones[by_name["hind_shin_r"]]["tail"]
    fl_u_xz = (fl_u_v.x, fl_u_v.z)
    fl_l_xz = (fl_l_v.x, fl_l_v.z)
    fr_u_xz = (fr_u_v.x, fr_u_v.z)
    fr_l_xz = (fr_l_v.x, fr_l_v.z)
    hl_u_xz = (hl_u_v.x, hl_u_v.z)
    hl_l_xz = (hl_l_v.x, hl_l_v.z)
    hr_u_xz = (hr_u_v.x, hr_u_v.z)
    hr_l_xz = (hr_l_v.x, hr_l_v.z)
    fl_tot = max(0.035, min(math.hypot(*fl_u_xz) + math.hypot(*fl_l_xz), math.hypot(*fr_u_xz) + math.hypot(*fr_l_xz)))
    hl_tot = max(0.035, min(math.hypot(*hl_u_xz) + math.hypot(*hl_l_xz), math.hypot(*hr_u_xz) + math.hypot(*hr_l_xz)))
    eff_leg = 0.5 * (fl_tot + hl_tot)
    sh_z = max(bones[by_name["fore_upper_l"]]["head"].z, bones[by_name["hind_thigh_l"]]["head"].z)
    leg_ratio = max(0.45, min(1.0, (sh_z / max(scale, 0.05)) / 0.34))
    low_tail = any(bones[by_name[tb]]["head"].z < 0.080 for tb in ("tail_b", "tail_c") if tb in by_name)
    tail_lift = 14.0 if (low_tail or leg_ratio < 0.70) else 3.0

    sp_spd = SIM_SPEEDS.get(sp, {"walk": 1.0, "run": 4.0, "sneak": 0.5, "length": scale})
    sim_walk = sp_spd["walk"]
    sim_run = sp_spd["run"]
    sim_sneak = sp_spd["sneak"]

    dz_w = -0.11 * eff_leg
    dz_r = -0.20 * eff_leg
    dz_c = -0.22 * eff_leg
    hs_w_f = 0.24 * fl_tot
    hs_w_h = 0.24 * hl_tot
    hs_r_f = 0.45 * fl_tot
    hs_r_h = 0.45 * hl_tot
    hs_c_f = 0.23 * fl_tot
    hs_c_h = 0.23 * hl_tot
    est_dx_w = 2.0 * min(hs_w_f, hs_w_h)
    est_dx_r = 2.0 * max(hs_r_f, hs_r_h)
    est_dx_c = 2.0 * min(hs_c_f, hs_c_h)

    bpy.context.scene.render.fps = 480
    dur_w = max(0.125, min(0.85, est_dx_w / (0.60 * max(sim_walk / 1.65, 0.15))))
    dur_r = max(0.050, min(0.60, est_dx_r / (0.50 * max(sim_run / 1.85, 0.25))))
    dur_c = max(0.14, min(0.95, est_dx_c / (0.62 * max(sim_sneak / 1.65, 0.10))))
    nf_w = max(60, int(round((dur_w * 480.0) / 20.0)) * 20)
    nf_r = max(28, int(round((dur_r * 480.0) / 4.0)) * 4)
    nf_c = max(48, int(round((dur_c * 480.0) / 8.0)) * 8)

    def pose_idle(t):
        a = 2.0 * math.pi * t
        br = math.sin(a)
        tw = math.sin(2.0 * a)
        ear_l = 10.0 * (max(0.0, math.sin(a * 2.0)) ** 4)
        ear_r = 10.0 * (max(0.0, math.sin(a * 2.0 + 1.9)) ** 4)
        return (0.0, 0.0, 0.006 * leg_h * br), {
            "spine": (0.0, 1.8 * br, 0.0),
            "chest": (0.0, 2.2 * br, 1.5 * math.sin(a)),
            "neck": (0.0, -2.4 * br, 5.5 * math.sin(a)),
            "head": (2.2 * math.sin(a), 1.6 * tw, 8.0 * math.sin(a + 0.4)),
            "mouth": (0.0, 1.5 * max(0.0, br), 0.0),
            "ear_l": (ear_l, -0.4 * ear_l, 0.0),
            "ear_r": (-ear_r, -0.4 * ear_r, 0.0),
            "tail_a": (0.0, tail_lift * 0.5 + 2.5 * br, 10.0 * math.sin(a)),
            "tail_b": (0.0, 3.0 * math.sin(a - 0.5), 14.0 * math.sin(a - 0.6)),
            "tail_c": (0.0, 3.5 * math.sin(a - 1.0), 18.0 * math.sin(a - 1.2)),
        }

    def pose_walk(t):
        a = 2.0 * math.pi * t
        bob = dz_w
        fl_u, fl_l, fl_p = leg_ik_grounded(t + 0.25, fl_u_xz, fl_l_xz, hs_w_f, bob, 0.22 * fl_tot, bend_sign=1, duty=0.60)
        fr_u, fr_l, fr_p = leg_ik_grounded(t + 0.75, fr_u_xz, fr_l_xz, hs_w_f, bob, 0.22 * fl_tot, bend_sign=1, duty=0.60)
        hl_u, hl_l, hl_p = leg_ik_grounded(t + 0.00, hl_u_xz, hl_l_xz, hs_w_h, bob, 0.20 * hl_tot, bend_sign=-1, duty=0.60)
        hr_u, hr_l, hr_p = leg_ik_grounded(t + 0.50, hr_u_xz, hr_l_xz, hs_w_h, bob, 0.20 * hl_tot, bend_sign=-1, duty=0.60)
        return (0.0, 0.0, bob), {
            "root": (0.0, 0.0, 0.0),
            "spine": (0.0, 0.0, 0.0),
            "chest": (0.0, 0.0, 0.0),
            "neck": (0.0, -2.0 * math.cos(2.0 * a), -2.0 * math.sin(a)),
            "head": (0.0, 2.0 * math.cos(2.0 * a), 0.0),
            "fore_upper_l": (0.0, fl_u, 0.0),
            "fore_lower_l": (0.0, fl_l, 0.0),
            "fore_paw_l": (0.0, fl_p, 0.0),
            "fore_upper_r": (0.0, fr_u, 0.0),
            "fore_lower_r": (0.0, fr_l, 0.0),
            "fore_paw_r": (0.0, fr_p, 0.0),
            "hind_thigh_l": (0.0, hl_u, 0.0),
            "hind_shin_l": (0.0, hl_l, 0.0),
            "hind_foot_l": (0.0, hl_p, 0.0),
            "hind_thigh_r": (0.0, hr_u, 0.0),
            "hind_shin_r": (0.0, hr_l, 0.0),
            "hind_foot_r": (0.0, hr_p, 0.0),
            "tail_a": (0.0, tail_lift + 3.0 * math.cos(2.0 * a), 8.0 * math.sin(a)),
            "tail_b": (0.0, 4.0 * math.cos(2.0 * a - 0.5), 11.0 * math.sin(a - 0.5)),
            "tail_c": (0.0, 5.0 * math.cos(2.0 * a - 1.0), 14.0 * math.sin(a - 1.0)),
        }

    def pose_run(t):
        a = 2.0 * math.pi * t
        bob = dz_r
        fl_u, fl_l, fl_p = leg_ik_grounded(t + 0.00, fl_u_xz, fl_l_xz, hs_r_f, bob, 0.28 * fl_tot, bend_sign=1, duty=0.50)
        fr_u, fr_l, fr_p = leg_ik_grounded(t + 0.14, fr_u_xz, fr_l_xz, hs_r_f, bob, 0.28 * fl_tot, bend_sign=1, duty=0.50)
        hl_u, hl_l, hl_p = leg_ik_grounded(t + 0.50, hl_u_xz, hl_l_xz, hs_r_h, bob, 0.26 * hl_tot, bend_sign=-1, duty=0.50)
        hr_u, hr_l, hr_p = leg_ik_grounded(t + 0.64, hr_u_xz, hr_l_xz, hs_r_h, bob, 0.26 * hl_tot, bend_sign=-1, duty=0.50)
        return (0.0, 0.0, bob), {
            "root": (0.0, 0.0, 0.0),
            "spine": (0.0, 0.0, 0.0),
            "chest": (0.0, 0.0, 0.0),
            "neck": (0.0, -4.0, 0.0),
            "head": (0.0, 3.0, 0.0),
            "fore_upper_l": (0.0, fl_u, 0.0),
            "fore_lower_l": (0.0, fl_l, 0.0),
            "fore_paw_l": (0.0, fl_p, 0.0),
            "fore_upper_r": (0.0, fr_u, 0.0),
            "fore_lower_r": (0.0, fr_l, 0.0),
            "fore_paw_r": (0.0, fr_p, 0.0),
            "hind_thigh_l": (0.0, hl_u, 0.0),
            "hind_shin_l": (0.0, hl_l, 0.0),
            "hind_foot_l": (0.0, hl_p, 0.0),
            "hind_thigh_r": (0.0, hr_u, 0.0),
            "hind_shin_r": (0.0, hr_l, 0.0),
            "hind_foot_r": (0.0, hr_p, 0.0),
            "tail_a": (0.0, tail_lift + 8.0 * math.sin(a), 0.0),
            "tail_b": (0.0, 9.0 * math.sin(a - 0.5), 0.0),
            "tail_c": (0.0, 11.0 * math.sin(a - 1.0), 0.0),
        }

    def pose_jump(t):
        if t < 0.25:
            u = math.sin(math.pi * t / 0.25)
            dz = -0.22 * leg_h * u
            rp = 10.0 * u
            sp = -14.0 * u
            fu = 26.0 * u
            fl = 42.0 * u
            hu = -38.0 * u
            hl = 56.0 * u
        elif t < 0.65:
            u = math.sin(math.pi * (t - 0.25) / 0.40)
            dz = 0.64 * leg_h * u
            rp = -26.0 * math.cos(math.pi * (t - 0.25) / 0.40)
            sp = 18.0 * u
            fu = -54.0 * u
            fl = 28.0 * u
            hu = 52.0 * u
            hl = 18.0 * u
        else:
            u = math.sin(math.pi * (t - 0.65) / 0.35)
            dz = -0.16 * leg_h * u
            rp = 12.0 * u
            sp = -10.0 * u
            fu = -18.0 * u
            fl = 34.0 * u
            hu = -22.0 * u
            hl = 38.0 * u
        return (0.0, 0.0, dz), {
            "root": (0.0, rp, 0.0),
            "spine": (0.0, sp, 0.0),
            "chest": (0.0, -0.5 * sp, 0.0),
            "neck": (0.0, -10.0 - 0.3 * rp, 0.0),
            "head": (0.0, 8.0, 0.0),
            "fore_upper_l": (0.0, fu, 0.0),
            "fore_lower_l": (0.0, fl, 0.0),
            "fore_upper_r": (0.0, fu, 0.0),
            "fore_lower_r": (0.0, fl, 0.0),
            "hind_thigh_l": (0.0, hu, 0.0),
            "hind_shin_l": (0.0, hl, 0.0),
            "hind_thigh_r": (0.0, hu, 0.0),
            "hind_shin_r": (0.0, hl, 0.0),
            "tail_a": (0.0, 14.0, 0.0),
            "tail_b": (0.0, 12.0, 0.0),
        }

    def pose_climb(t):
        a = 2.0 * math.pi * t
        s = math.sin(a)
        c = math.cos(a)
        fl_reach = -28.0 - 30.0 * s
        fl_grip = 48.0 + 26.0 * max(0.0, c)
        fr_reach = -28.0 + 30.0 * s
        fr_grip = 48.0 + 26.0 * max(0.0, -c)
        hl_reach = -16.0 + 28.0 * s
        hl_grip = 46.0 + 24.0 * max(0.0, -c)
        hr_reach = -16.0 - 28.0 * s
        hr_grip = 46.0 + 24.0 * max(0.0, c)
        return (0.0, 0.025 * leg_h * s, -0.18 * leg_h + 0.03 * leg_h * math.cos(2.0 * a)), {
            "root": (6.0 * s, 0.0, 5.0 * s),
            "spine": (0.0, 5.0, -14.0 * s),
            "chest": (0.0, 4.0, 14.0 * s),
            "neck": (0.0, -16.0, -6.0 * s),
            "head": (0.0, 14.0, 4.0 * s),
            "fore_upper_l": (22.0, fl_reach, 0.0),
            "fore_lower_l": (-12.0, fl_grip, 0.0),
            "fore_paw_l": (0.0, -28.0, 0.0),
            "fore_upper_r": (-22.0, fr_reach, 0.0),
            "fore_lower_r": (12.0, fr_grip, 0.0),
            "fore_paw_r": (0.0, -28.0, 0.0),
            "hind_thigh_l": (20.0, hl_reach, 0.0),
            "hind_shin_l": (-10.0, hl_grip, 0.0),
            "hind_foot_l": (0.0, -26.0, 0.0),
            "hind_thigh_r": (-20.0, hr_reach, 0.0),
            "hind_shin_r": (10.0, hr_grip, 0.0),
            "hind_foot_r": (0.0, -26.0, 0.0),
            "tail_a": (0.0, 12.0, 14.0 * s),
            "tail_b": (0.0, 8.0, 18.0 * math.sin(a - 0.5)),
            "tail_c": (0.0, 4.0, 20.0 * math.sin(a - 1.0)),
        }

    def pose_climb_down(t):
        a = 2.0 * math.pi * t
        s = math.sin(a)
        c = math.cos(a)
        fl_brake = -36.0 + 24.0 * s
        fl_grip = 36.0 + 22.0 * max(0.0, -c)
        fr_brake = -36.0 - 24.0 * s
        fr_grip = 36.0 + 22.0 * max(0.0, c)
        hl_anchor = 10.0 - 22.0 * s
        hl_grip = 48.0 + 20.0 * max(0.0, c)
        hr_anchor = 10.0 + 22.0 * s
        hr_grip = 48.0 + 20.0 * max(0.0, -c)
        return (0.0, -0.022 * leg_h * s, -0.22 * leg_h + 0.025 * leg_h * math.cos(2.0 * a)), {
            "root": (-5.0 * s, 0.0, -4.0 * s),
            "spine": (0.0, -4.0, 12.0 * s),
            "chest": (0.0, 6.0, -12.0 * s),
            "neck": (0.0, 14.0, 5.0 * s),
            "head": (0.0, -12.0, -4.0 * s),
            "fore_upper_l": (24.0, fl_brake, 0.0),
            "fore_lower_l": (-14.0, fl_grip, 0.0),
            "fore_paw_l": (0.0, -20.0, 0.0),
            "fore_upper_r": (-24.0, fr_brake, 0.0),
            "fore_lower_r": (14.0, fr_grip, 0.0),
            "fore_paw_r": (0.0, -20.0, 0.0),
            "hind_thigh_l": (26.0, hl_anchor, -14.0),
            "hind_shin_l": (-12.0, hl_grip, 0.0),
            "hind_foot_l": (0.0, -32.0, 0.0),
            "hind_thigh_r": (-26.0, hr_anchor, 14.0),
            "hind_shin_r": (12.0, hr_grip, 0.0),
            "hind_foot_r": (0.0, -32.0, 0.0),
            "tail_a": (0.0, -10.0, -14.0 * s),
            "tail_b": (0.0, -8.0, -16.0 * math.sin(a - 0.5)),
            "tail_c": (0.0, -6.0, -18.0 * math.sin(a - 1.0)),
        }

    def pose_swim(t):
        a = 2.0 * math.pi * t
        fl_u, fl_l, _ = quad_leg_grounded(t + 0.0, 34.0, 44.0, True)
        fr_u, fr_l, _ = quad_leg_grounded(t + 0.5, 34.0, 44.0, True)
        hl_u, hl_l, _ = quad_leg_grounded(t + 0.5, 36.0, 38.0, False)
        hr_u, hr_l, _ = quad_leg_grounded(t + 0.0, 36.0, 38.0, False)
        return (0.0, 0.0, 0.02 * leg_h * math.sin(2.0 * a)), {
            "root": (4.0 * math.sin(a), -4.0, 4.0 * math.sin(a)),
            "spine": (0.0, 0.0, -8.0 * math.sin(a)),
            "chest": (0.0, -6.0, 6.0 * math.sin(a)),
            "neck": (0.0, -24.0, 0.0),
            "head": (0.0, 18.0, 0.0),
            "fore_upper_l": (0.0, fl_u - 10.0, 0.0),
            "fore_lower_l": (0.0, fl_l + 15.0, 0.0),
            "fore_upper_r": (0.0, fr_u - 10.0, 0.0),
            "fore_lower_r": (0.0, fr_l + 15.0, 0.0),
            "hind_thigh_l": (0.0, hl_u + 16.0, 0.0),
            "hind_shin_l": (0.0, hl_l + 12.0, 0.0),
            "hind_thigh_r": (0.0, hr_u + 16.0, 0.0),
            "hind_shin_r": (0.0, hr_l + 12.0, 0.0),
            "tail_a": (0.0, 4.0, 14.0 * math.sin(a)),
            "tail_b": (0.0, 2.0, 18.0 * math.sin(a - 0.6)),
            "tail_c": (0.0, 0.0, 22.0 * math.sin(a - 1.2)),
        }

    def pose_eat(t):
        a = 2.0 * math.pi * t
        nib = math.sin(3.0 * a)
        dip = leg_ratio ** 1.8
        return (0.0, 0.0, -0.02 * leg_h * dip), {
            "root": (0.0, 1.5 * dip, 0.0),
            "spine": (0.0, 2.0 * dip, 0.0),
            "chest": (0.0, 2.5 * dip, 0.0),
            "neck": (0.0, 4.0 + 14.0 * dip + 3.0 * nib, 3.0 * math.sin(a)),
            "head": (0.0, 2.0 + 6.0 * dip + 4.0 * math.sin(3.0 * a + 0.5), 4.0 * math.sin(a)),
            "mouth": (0.0, 14.0 * max(0.0, nib), 0.0),
            "fore_upper_l": (5.0, -8.0 * leg_ratio, 0.0),
            "fore_lower_l": (0.0, 12.0 * leg_ratio, 0.0),
            "fore_paw_l": (0.0, -4.0 * leg_ratio, 0.0),
            "fore_upper_r": (-5.0, -8.0 * leg_ratio, 0.0),
            "fore_lower_r": (0.0, 12.0 * leg_ratio, 0.0),
            "fore_paw_r": (0.0, -4.0 * leg_ratio, 0.0),
            "ear_l": (6.0, 4.0, 0.0),
            "ear_r": (-6.0, 4.0, 0.0),
            "tail_a": (0.0, tail_lift + 4.0, 6.0 * math.sin(a)),
            "tail_b": (0.0, 4.0, 9.0 * math.sin(a - 0.5)),
        }

    def pose_sleep(t):
        a = 2.0 * math.pi * t
        br = math.sin(a)
        return (0.0, 0.0, -0.78 * leg_h), {
            "root": (0.0, 16.0 + 1.0 * br, 0.0),
            "spine": (0.0, 7.0 + 1.5 * br, -18.0),
            "chest": (0.0, 7.0 + 2.0 * br, -20.0),
            "neck": (0.0, 14.0, -18.0),
            "head": (-4.0, 8.0, -14.0),
            "fore_upper_l": (14.0, 44.0, 10.0),
            "fore_lower_l": (0.0, -112.0, 0.0),
            "fore_paw_l": (0.0, 68.0, 0.0),
            "fore_upper_r": (-14.0, 44.0, -10.0),
            "fore_lower_r": (0.0, -112.0, 0.0),
            "fore_paw_r": (0.0, 68.0, 0.0),
            "hind_thigh_l": (14.0, -64.0, 10.0),
            "hind_shin_l": (0.0, 108.0, 0.0),
            "hind_foot_l": (0.0, -44.0, 0.0),
            "hind_thigh_r": (-14.0, -64.0, -10.0),
            "hind_shin_r": (0.0, 108.0, 0.0),
            "hind_foot_r": (0.0, -44.0, 0.0),
            "tail_a": (0.0, 12.0, -26.0),
            "tail_b": (0.0, 10.0, -32.0),
            "tail_c": (0.0, 6.0, -28.0),
        }

    def pose_curl(t):
        a = 2.0 * math.pi * t
        br = math.sin(a)
        return (0.0, 0.0, -0.70 * leg_h), {
            "root": (0.0, 26.0 + 1.0 * br, 0.0),
            "spine": (0.0, 32.0 + 1.5 * br, 0.0),
            "chest": (0.0, 34.0 + 1.5 * br, 0.0),
            "neck": (0.0, 42.0, 0.0),
            "head": (0.0, 48.0, 0.0),
            "fore_upper_l": (12.0, 68.0, 0.0),
            "fore_lower_l": (0.0, -105.0, 0.0),
            "fore_upper_r": (-12.0, 68.0, 0.0),
            "fore_lower_r": (0.0, -105.0, 0.0),
            "hind_thigh_l": (12.0, -78.0, 0.0),
            "hind_shin_l": (0.0, 108.0, 0.0),
            "hind_thigh_r": (-12.0, -78.0, 0.0),
            "hind_shin_r": (0.0, 108.0, 0.0),
            "tail_a": (0.0, 42.0, 0.0),
        }

    def pose_play_dead(t):
        a = 2.0 * math.pi * t
        br = math.sin(a)
        return (0.0, 0.0, -0.75 * leg_h), {
            "root": (76.0, 6.0 + 0.8 * br, 0.0),
            "spine": (-8.0, 12.0, 14.0),
            "chest": (-6.0, 10.0, 12.0),
            "neck": (-12.0, 18.0, 16.0),
            "head": (-10.0, 14.0, 12.0),
            "mouth": (0.0, 26.0, 0.0),
            "fore_upper_l": (18.0, 24.0, 10.0),
            "fore_lower_l": (0.0, -68.0, 0.0),
            "fore_upper_r": (-10.0, 18.0, -10.0),
            "fore_lower_r": (0.0, -56.0, 0.0),
            "hind_thigh_l": (14.0, -32.0, 8.0),
            "hind_shin_l": (0.0, 62.0, 0.0),
            "hind_thigh_r": (-12.0, -24.0, -8.0),
            "hind_shin_r": (0.0, 52.0, 0.0),
            "tail_a": (10.0, 12.0, 24.0),
            "tail_b": (8.0, 8.0, 22.0),
        }

    def pose_spray(t):
        a = 2.0 * math.pi * t
        stomp = max(0.0, math.sin(2.0 * a))
        return (-0.02 * scale, 0.0, 0.03 * leg_h * stomp), {
            "root": (0.0, -14.0, 18.0),
            "spine": (0.0, -10.0, -10.0),
            "chest": (0.0, 12.0, -12.0),
            "neck": (0.0, 14.0, -8.0),
            "head": (0.0, -16.0, -12.0),
            "ear_l": (12.0, -24.0, -8.0),
            "ear_r": (-12.0, -24.0, 8.0),
            "fore_upper_l": (10.0, -28.0 * stomp, 0.0),
            "fore_lower_l": (0.0, 32.0 * stomp, 0.0),
            "fore_upper_r": (-10.0, -28.0 * stomp, 0.0),
            "fore_lower_r": (0.0, 32.0 * stomp, 0.0),
            "tail_a": (0.0, 68.0 + 4.0 * math.sin(a), 0.0),
            "tail_b": (0.0, 24.0, 0.0),
            "tail_c": (0.0, -12.0, 0.0),
        }

    def pose_sit(t):
        a = 2.0 * math.pi * t
        br = math.sin(a)
        look = math.sin(a)
        return (-0.04 * scale, 0.0, -0.34 * leg_h), {
            "root": (0.0, -25.0, 0.0),
            "spine": (0.0, 16.0 + 1.2 * br, 0.0),
            "chest": (0.0, 16.0 + 1.5 * br, 2.0 * look),
            "neck": (0.0, -4.0 - 1.2 * br, 5.0 * look),
            "head": (2.0 * look, 2.0, 8.0 * math.sin(a + 0.3)),
            "fore_upper_l": (2.0, -6.0, 0.0),
            "fore_lower_l": (0.0, 6.0, 0.0),
            "fore_paw_l": (0.0, 0.0, 0.0),
            "fore_upper_r": (-2.0, -6.0, 0.0),
            "fore_lower_r": (0.0, 6.0, 0.0),
            "fore_paw_r": (0.0, 0.0, 0.0),
            "hind_thigh_l": (8.0, -56.0, -6.0),
            "hind_shin_l": (0.0, 94.0, 0.0),
            "hind_foot_l": (0.0, -38.0, 0.0),
            "hind_thigh_r": (-8.0, -56.0, 6.0),
            "hind_shin_r": (0.0, 94.0, 0.0),
            "hind_foot_r": (0.0, -38.0, 0.0),
            "tail_a": (0.0, 26.0, 16.0 + 5.0 * math.sin(a)),
            "tail_b": (0.0, 16.0, 18.0 + 6.0 * math.sin(a - 0.5)),
            "tail_c": (0.0, 10.0, 16.0 + 8.0 * math.sin(a - 1.0)),
        }

    def pose_crouch(t):
        a = 2.0 * math.pi * t
        bob = dz_c
        fl_u, fl_l, fl_p = leg_ik_grounded(t + 0.25, fl_u_xz, fl_l_xz, hs_c_f, bob, 0.16 * fl_tot, bend_sign=1, duty=0.62)
        fr_u, fr_l, fr_p = leg_ik_grounded(t + 0.75, fr_u_xz, fr_l_xz, hs_c_f, bob, 0.16 * fl_tot, bend_sign=1, duty=0.62)
        hl_u, hl_l, hl_p = leg_ik_grounded(t + 0.00, hl_u_xz, hl_l_xz, hs_c_h, bob, 0.15 * hl_tot, bend_sign=-1, duty=0.62)
        hr_u, hr_l, hr_p = leg_ik_grounded(t + 0.50, hr_u_xz, hr_l_xz, hs_c_h, bob, 0.15 * hl_tot, bend_sign=-1, duty=0.62)
        return (0.0, 0.0, bob), {
            "root": (0.0, 0.0, 0.0),
            "spine": (0.0, 0.0, 0.0),
            "chest": (0.0, 0.0, 0.0),
            "neck": (0.0, 6.0, 0.0),
            "head": (0.0, -6.0, 0.0),
            "ear_l": (3.0, 6.0, 0.0),
            "ear_r": (-3.0, 6.0, 0.0),
            "fore_upper_l": (0.0, fl_u, 0.0),
            "fore_lower_l": (0.0, fl_l, 0.0),
            "fore_paw_l": (0.0, fl_p, 0.0),
            "fore_upper_r": (0.0, fr_u, 0.0),
            "fore_lower_r": (0.0, fr_l, 0.0),
            "fore_paw_r": (0.0, fr_p, 0.0),
            "hind_thigh_l": (0.0, hl_u, 0.0),
            "hind_shin_l": (0.0, hl_l, 0.0),
            "hind_foot_l": (0.0, hl_p, 0.0),
            "hind_thigh_r": (0.0, hr_u, 0.0),
            "hind_shin_r": (0.0, hr_l, 0.0),
            "hind_foot_r": (0.0, hr_p, 0.0),
            "tail_a": (0.0, tail_lift + 5.0, 4.0 * math.sin(a)),
            "tail_b": (0.0, 4.0, 6.0 * math.sin(a - 0.6)),
            "tail_c": (0.0, 0.0, 9.0 * math.sin(2.0 * a)),
        }

    def pose_warn(t):
        a = 2.0 * math.pi * t
        sway = math.sin(a)
        pulse = math.sin(2.0 * a)
        return (-0.015 * scale * pulse, 0.018 * leg_h * sway, -0.04 * leg_h + 0.015 * leg_h * pulse), {
            "root": (2.5 * sway, -4.0 + 1.5 * pulse, 2.5 * sway),
            "spine": (0.0, 14.0 + 3.0 * pulse, -4.0 * sway),
            "chest": (0.0, 10.0 - 1.5 * pulse, 4.0 * sway),
            "neck": (0.0, 12.0 + 2.0 * pulse, -3.0 * sway),
            "head": (-2.0 * sway, -16.0 - 2.0 * pulse, -2.0 * sway),
            "mouth": (0.0, 18.0 + 6.0 * abs(pulse), 0.0),
            "ear_l": (12.0, -28.0, -10.0),
            "ear_r": (-12.0, -28.0, 10.0),
            "fore_upper_l": (8.0, -12.0 + 2.0 * pulse, 0.0),
            "fore_lower_l": (0.0, 16.0 - 2.0 * pulse, 0.0),
            "fore_paw_l": (0.0, -4.0, 0.0),
            "fore_upper_r": (-8.0, -12.0 + 2.0 * pulse, 0.0),
            "fore_lower_r": (0.0, 16.0 - 2.0 * pulse, 0.0),
            "fore_paw_r": (0.0, -4.0, 0.0),
            "hind_thigh_l": (6.0, -8.0, 0.0),
            "hind_shin_l": (0.0, 14.0, 0.0),
            "hind_foot_l": (0.0, -6.0, 0.0),
            "hind_thigh_r": (-6.0, -8.0, 0.0),
            "hind_shin_r": (0.0, 14.0, 0.0),
            "hind_foot_r": (0.0, -6.0, 0.0),
            "tail_a": (0.0, 24.0 + 3.0 * pulse, 10.0 * sway),
            "tail_b": (0.0, 14.0, 14.0 * math.sin(a - 0.4)),
            "tail_c": (0.0, 8.0, 16.0 * math.sin(a - 0.8)),
        }

    def pose_attack(t):
        if t < 0.24:
            u = 0.5 - 0.5 * math.cos(math.pi * t / 0.24)
            dx = -0.14 * scale * u
            dz = -0.22 * leg_h * u
            rp = 8.0 * u
            sp = -18.0 * u
            nk = 16.0 * u
            fr_u = 24.0 * u
            fr_l = 52.0 * u
            fl_u = -10.0 * u
            ear = -32.0 * u
            h_drv = -24.0 * u
            ch_yaw = 10.0 * u
        elif t < 0.56:
            u = math.sin(math.pi * (t - 0.24) / 0.32)
            dx = -0.14 * scale * (1.0 - u) + 0.28 * scale * u
            dz = -0.22 * leg_h * (1.0 - u) + 0.10 * leg_h * u
            rp = -10.0 * u
            sp = 20.0 * u
            nk = -24.0 * u
            fr_u = -72.0 * u
            fr_l = 14.0 * u
            fl_u = 18.0 * u
            ear = -40.0 * u
            h_drv = 32.0 * u
            ch_yaw = -16.0 * u
        else:
            u = 0.5 + 0.5 * math.cos(math.pi * (t - 0.56) / 0.44)
            dx = 0.06 * scale * u
            dz = -0.04 * leg_h * u
            rp = 0.0
            sp = 5.0 * u
            nk = -6.0 * u
            fr_u = -16.0 * u
            fr_l = 12.0 * u
            fl_u = 4.0 * u
            ear = -14.0 * u
            h_drv = 8.0 * u
            ch_yaw = -4.0 * u
        return (dx, 0.0, dz), {
            "root": (0.0, rp, 0.0),
            "spine": (0.0, sp, 0.0),
            "chest": (0.0, -0.4 * sp, ch_yaw),
            "neck": (0.0, nk, -0.4 * ch_yaw),
            "head": (0.0, -0.5 * nk, -0.3 * ch_yaw),
            "mouth": (0.0, 26.0 * max(0.0, math.sin(math.pi * t)), 0.0),
            "ear_l": (12.0 * (abs(ear) / 40.0), ear, 0.0),
            "ear_r": (-12.0 * (abs(ear) / 40.0), ear, 0.0),
            "fore_upper_r": (-14.0, fr_u, 0.0),
            "fore_lower_r": (0.0, fr_l, 0.0),
            "fore_upper_l": (8.0, fl_u, 0.0),
            "fore_lower_l": (0.0, max(0.0, -fl_u) * 0.8, 0.0),
            "hind_thigh_l": (0.0, h_drv, 0.0),
            "hind_shin_l": (0.0, max(0.0, -h_drv) * 1.4, 0.0),
            "hind_thigh_r": (0.0, h_drv, 0.0),
            "hind_shin_r": (0.0, max(0.0, -h_drv) * 1.4, 0.0),
            "tail_a": (0.0, -16.0, 0.0),
        }

    def pose_hit(t):
        if t < 0.25:
            u = math.sin(0.5 * math.pi * (t / 0.25))
        else:
            u = 0.5 + 0.5 * math.cos(math.pi * (t - 0.25) / 0.75)
        return (-0.14 * scale * u, 0.04 * scale * u, -0.10 * leg_h * u), {
            "root": (-8.0 * u, -10.0 * u, 8.0 * u),
            "spine": (0.0, 16.0 * u, -10.0 * u),
            "chest": (0.0, -10.0 * u, -12.0 * u),
            "neck": (0.0, -24.0 * u, -14.0 * u),
            "head": (-10.0 * u, 14.0 * u, -16.0 * u),
            "ear_l": (18.0 * u, -42.0 * u, 0.0),
            "ear_r": (-18.0 * u, -42.0 * u, 0.0),
            "fore_upper_l": (12.0 * u, -24.0 * u, 0.0),
            "fore_lower_l": (0.0, 38.0 * u, 0.0),
            "fore_upper_r": (-12.0 * u, -18.0 * u, 0.0),
            "fore_lower_r": (0.0, 32.0 * u, 0.0),
            "hind_thigh_l": (0.0, -16.0 * u, 0.0),
            "hind_shin_l": (0.0, 26.0 * u, 0.0),
            "hind_thigh_r": (0.0, -16.0 * u, 0.0),
            "hind_shin_r": (0.0, 26.0 * u, 0.0),
            "tail_a": (0.0, 22.0 * u, 14.0 * u),
            "tail_b": (0.0, 14.0 * u, 18.0 * u),
        }

    clips = [
        ("idle", 480, 24, pose_idle),
        ("walk", nf_w, nf_w, pose_walk),
        ("run", nf_r, nf_r, pose_run),
        ("jump", 256, 26, pose_jump),
        ("climb", 256, 24, pose_climb),
        ("climb_down", 256, 24, pose_climb_down),
        ("swim", 256, 24, pose_swim),
        ("eat", 480, 26, pose_eat),
        ("sleep", 480, 24, pose_sleep),
        ("sit", 480, 24, pose_sit),
        ("crouch", nf_c, nf_c, pose_crouch),
        ("warn", 320, 24, pose_warn),
        ("attack", 224, 24, pose_attack),
        ("hit", 224, 24, pose_hit),
    ]
    if sp == "european_hedgehog":
        clips.append(("curl", 480, 24, pose_curl))
    elif sp == "virginia_opossum":
        clips.append(("play_dead", 480, 24, pose_play_dead))
    elif sp == "striped_skunk":
        clips.append(("spray", 320, 24, pose_spray))
    for nm, nf, nk, fn in clips:
        cm = "none" if nm in ("climb", "climb_down", "swim") else ("clip_ground" if nm in ("walk", "run", "crouch") else ("min_floor" if nm == "jump" else "ground"))
        bake_action(arm_obj, mesh_obj, nm, nf, nk, fn, rest_mats, clamp_mode=cm)


def author_bird_actions(sp, arm_obj, mesh_obj, bones, by_name, scale, rest_mats):
    leg_h = max(bones[by_name["root"]]["head"].z, 0.05)
    th_v = bones[by_name["thigh_l"]]["tail"]
    sh_v = bones[by_name["shank_l"]]["tail"]
    thr_v = bones[by_name["thigh_r"]]["tail"]
    shr_v = bones[by_name["shank_r"]]["tail"]
    th_xz = (th_v.x, th_v.z)
    sh_xz = (sh_v.x, sh_v.z)
    thr_xz = (thr_v.x, thr_v.z)
    shr_xz = (shr_v.x, shr_v.z)
    bl_tot = max(0.030, min(math.hypot(*th_xz) + math.hypot(*sh_xz), math.hypot(*thr_xz) + math.hypot(*shr_xz)))
    sp_spd = SIM_SPEEDS.get(sp, {"walk": 0.7, "run": 1.4, "sneak": 0.4, "length": scale})
    sim_walk = sp_spd["walk"]
    sim_run = sp_spd["run"]
    sim_sneak = sp_spd["sneak"]

    dz_bw = -0.09 * bl_tot
    dz_br = -0.12 * bl_tot
    dz_bc = -0.22 * bl_tot
    hs_bw = 0.28 * bl_tot
    hs_br = 0.34 * bl_tot
    hs_bc = 0.24 * bl_tot
    est_dx_w = 2.0 * hs_bw
    est_dx_r = 2.0 * hs_br
    est_dx_c = 2.0 * hs_bc

    bpy.context.scene.render.fps = 480
    dur_w = max(0.10, min(0.75, est_dx_w / (0.60 * max(sim_walk / 1.65, 0.15))))
    dur_r = max(0.068, min(0.55, est_dx_r / (0.50 * max(sim_run / 1.85, 0.25))))
    dur_c = max(0.14, min(0.85, est_dx_c / (0.62 * max(sim_sneak / 1.65, 0.10))))
    nf_w = max(28, int(round(dur_w * 480)))
    nf_r = max(24, int(round(dur_r * 480)))
    nf_c = max(32, int(round(dur_c * 480)))

    fold_rot_l = (0.0, 0.0, 0.0)
    fold_rot_r = (0.0, 0.0, 0.0)
    fold_tip_l = (0.0, 0.0, 0.0)
    fold_tip_r = (0.0, 0.0, 0.0)

    def pose_idle(t):
        a = 2.0 * math.pi * t
        br = math.sin(a)
        glance = math.sin(2.0 * a) ** 3
        return (0.0, 0.0, 0.015 * leg_h * br), {
            "root": (0.0, 2.0 * br, 0.0),
            "neck": (0.0, 3.0 * br, 8.0 * glance),
            "head": (5.0 * glance, -2.0 * br, 16.0 * glance),
            "wing_l": fold_rot_l,
            "wingtip_l": fold_tip_l,
            "wing_r": fold_rot_r,
            "wingtip_r": fold_tip_r,
            "tail_a": (0.0, -6.0 * br, 0.0),
        }

    def pose_walk(t):
        a = 2.0 * math.pi * t
        bob_h = math.sin(2.0 * a)
        bob = dz_bw
        th_l, sh_l, ft_l = leg_ik_grounded(t + 0.00, th_xz, sh_xz, hs_bw, bob, 0.22 * bl_tot, bend_sign=1, duty=0.60)
        th_r, sh_r, ft_r = leg_ik_grounded(t + 0.50, thr_xz, shr_xz, hs_bw, bob, 0.22 * bl_tot, bend_sign=1, duty=0.60)
        return (0.0, 0.0, bob), {
            "root": (0.0, 0.0, 0.0),
            "neck": (2.0 * math.sin(a), 8.0 * bob_h, 0.0),
            "head": (0.0, -7.0 * bob_h, 0.0),
            "wing_l": fold_rot_l,
            "wingtip_l": fold_tip_l,
            "wing_r": fold_rot_r,
            "wingtip_r": fold_tip_r,
            "thigh_l": (0.0, th_l, 0.0),
            "shank_l": (0.0, sh_l, 0.0),
            "foot_l": (0.0, ft_l, 0.0),
            "thigh_r": (0.0, th_r, 0.0),
            "shank_r": (0.0, sh_r, 0.0),
            "foot_r": (0.0, ft_r, 0.0),
            "tail_a": (0.0, -4.0 * bob_h, 0.0),
        }

    def pose_run(t):
        a = 2.0 * math.pi * t
        bob = dz_br
        th_l, sh_l, ft_l = leg_ik_grounded(t + 0.00, th_xz, sh_xz, hs_br, bob, 0.28 * bl_tot, bend_sign=1, duty=0.50)
        th_r, sh_r, ft_r = leg_ik_grounded(t + 0.50, thr_xz, shr_xz, hs_br, bob, 0.28 * bl_tot, bend_sign=1, duty=0.50)
        return (0.0, 0.0, bob), {
            "root": (0.0, 0.0, 0.0),
            "neck": (2.5 * math.sin(a), 6.0 * math.sin(2.0 * a) - 4.0, 0.0),
            "head": (0.0, -5.0 * math.sin(2.0 * a), 0.0),
            "wing_l": (6.0 + 6.0 * abs(math.sin(a)), 4.0, -18.0),
            "wingtip_l": (0.0, 0.0, -6.0),
            "wing_r": (-6.0 - 6.0 * abs(math.sin(a)), 4.0, 18.0),
            "wingtip_r": (0.0, 0.0, 6.0),
            "thigh_l": (0.0, th_l, 0.0),
            "shank_l": (0.0, sh_l, 0.0),
            "foot_l": (0.0, ft_l, 0.0),
            "thigh_r": (0.0, th_r, 0.0),
            "shank_r": (0.0, sh_r, 0.0),
            "foot_r": (0.0, ft_r, 0.0),
            "tail_a": (0.0, -8.0, 0.0),
        }

    def pose_crouch(t):
        a = 2.0 * math.pi * t
        bob = dz_bc + 0.005 * bl_tot * math.cos(2.0 * a)
        th_l, sh_l, ft_l = leg_ik_grounded(t + 0.00, th_xz, sh_xz, hs_bc, bob, 0.16 * bl_tot, bend_sign=1, duty=0.62)
        th_r, sh_r, ft_r = leg_ik_grounded(t + 0.50, thr_xz, shr_xz, hs_bc, bob, 0.16 * bl_tot, bend_sign=1, duty=0.62)
        return (0.0, 0.0, bob), {
            "root": (0.0, 0.0, 0.0),
            "neck": (0.0, 10.0, 0.0),
            "head": (0.0, -10.0, 0.0),
            "wing_l": fold_rot_l,
            "wingtip_l": fold_tip_l,
            "wing_r": fold_rot_r,
            "wingtip_r": fold_tip_r,
            "thigh_l": (0.0, th_l, 0.0),
            "shank_l": (0.0, sh_l, 0.0),
            "foot_l": (0.0, ft_l, 0.0),
            "thigh_r": (0.0, th_r, 0.0),
            "shank_r": (0.0, sh_r, 0.0),
            "foot_r": (0.0, ft_r, 0.0),
            "tail_a": (0.0, -6.0, 0.0),
        }

    def pose_fly(t):
        a = 2.0 * math.pi * t
        flap = math.sin(a)
        lag = math.cos(a)
        return (0.0, 0.0, 0.24 * scale + 0.04 * scale * (-flap)), {
            "root": (0.0, 8.0 + 3.0 * flap, 0.0),
            "neck": (0.0, -6.0, 0.0),
            "head": (0.0, -5.0, 0.0),
            "wing_l": (28.0 * flap - 4.0, 10.0 + 5.0 * lag, -78.0),
            "wingtip_l": (-18.0 * lag + 10.0 * flap, 0.0, -12.0),
            "wing_r": (-28.0 * flap + 4.0, 10.0 + 5.0 * lag, 78.0),
            "wingtip_r": (18.0 * lag - 10.0 * flap, 0.0, 12.0),
            "tail_a": (0.0, -10.0 * flap - 6.0, 0.0),
            "thigh_l": (0.0, 76.0, 0.0),
            "shank_l": (0.0, 12.0, 0.0),
            "foot_l": (0.0, 24.0, 0.0),
            "thigh_r": (0.0, 76.0, 0.0),
            "shank_r": (0.0, 12.0, 0.0),
            "foot_r": (0.0, 24.0, 0.0),
        }

    def pose_jump(t):
        u = math.sin(math.pi * t)
        flap = math.sin(2.0 * math.pi * t)
        return (0.0, 0.0, 0.45 * leg_h * u), {
            "root": (0.0, -14.0 * u, 0.0),
            "neck": (0.0, -8.0 * u, 0.0),
            "wing_l": (26.0 * flap * u, 8.0 * u, -72.0 * u),
            "wingtip_l": (12.0 * flap * u, 0.0, -10.0 * u),
            "wing_r": (-26.0 * flap * u, 8.0 * u, 72.0 * u),
            "wingtip_r": (-12.0 * flap * u, 0.0, 10.0 * u),
            "thigh_l": (0.0, -32.0 * u, 0.0),
            "shank_l": (0.0, 56.0 * u, 0.0),
            "thigh_r": (0.0, -32.0 * u, 0.0),
            "shank_r": (0.0, 56.0 * u, 0.0),
            "tail_a": (0.0, -14.0 * u, 0.0),
        }

    def pose_perch(t):
        a = 2.0 * math.pi * t
        br = math.sin(a)
        look = math.sin(2.0 * a) ** 3
        return (0.0, 0.0, -0.22 * leg_h), {
            "root": (0.0, -4.0 + 1.5 * br, 0.0),
            "neck": (0.0, 4.0 * br, 10.0 * look),
            "head": (4.0 * look, -3.0 * br, 18.0 * look),
            "wing_l": fold_rot_l,
            "wingtip_l": fold_tip_l,
            "wing_r": fold_rot_r,
            "wingtip_r": fold_tip_r,
            "thigh_l": (0.0, -38.0, 0.0),
            "shank_l": (0.0, 74.0, 0.0),
            "foot_l": (0.0, -36.0, 0.0),
            "thigh_r": (0.0, -38.0, 0.0),
            "shank_r": (0.0, 74.0, 0.0),
            "foot_r": (0.0, -36.0, 0.0),
            "tail_a": (0.0, 18.0 - 4.0 * br, 0.0),
        }

    def pose_eat(t):
        a = 2.0 * math.pi * t
        peck = max(0.0, math.sin(2.0 * a)) ** 2
        return (0.0, 0.0, -0.02 * leg_h * peck), {
            "root": (0.0, 6.0 + 10.0 * peck, 0.0),
            "neck": (0.0, 10.0 + 18.0 * peck, 0.0),
            "head": (0.0, 6.0 + 14.0 * peck, 0.0),
            "mouth": (0.0, 14.0 * peck, 0.0),
            "wing_l": fold_rot_l,
            "wingtip_l": fold_tip_l,
            "wing_r": fold_rot_r,
            "wingtip_r": fold_tip_r,
            "tail_a": (0.0, -8.0 - 8.0 * peck, 0.0),
        }

    def pose_sleep(t):
        a = 2.0 * math.pi * t
        br = math.sin(a)
        return (0.0, 0.0, -0.68 * leg_h), {
            "root": (0.0, 4.0 + 2.0 * br, 0.0),
            "neck": (0.0, 16.0, 48.0),
            "head": (8.0, 16.0, 40.0),
            "wing_l": fold_rot_l,
            "wingtip_l": fold_tip_l,
            "wing_r": fold_rot_r,
            "wingtip_r": fold_tip_r,
            "thigh_l": (0.0, -68.0, 0.0),
            "shank_l": (0.0, 114.0, 0.0),
            "foot_l": (0.0, -46.0, 0.0),
            "thigh_r": (0.0, -68.0, 0.0),
            "shank_r": (0.0, 114.0, 0.0),
            "foot_r": (0.0, -46.0, 0.0),
            "tail_a": (0.0, 10.0, 0.0),
        }

    def pose_warn(t):
        a = 2.0 * math.pi * t
        puff = 0.5 + 0.5 * math.sin(2.0 * a)
        sway = math.sin(a)
        return (0.0, 0.015 * leg_h * sway, 0.02 * leg_h * puff), {
            "root": (3.0 * sway, -6.0 - 4.0 * puff, 5.0 * sway),
            "neck": (0.0, 16.0 + 8.0 * puff, -4.0 * sway),
            "head": (0.0, -10.0 - 6.0 * puff, -4.0 * sway),
            "mouth": (0.0, 22.0 * puff, 0.0),
            "wing_l": (16.0 + 12.0 * puff, 6.0, -52.0 - 18.0 * puff),
            "wingtip_l": (6.0, 0.0, -8.0),
            "wing_r": (-16.0 - 12.0 * puff, 6.0, 52.0 + 18.0 * puff),
            "wingtip_r": (-6.0, 0.0, 8.0),
            "tail_a": (0.0, -20.0 - 8.0 * puff, 0.0),
        }

    def pose_attack(t):
        u = math.sin(math.pi * t) ** 1.4
        return (0.14 * scale * u, 0.0, 0.06 * leg_h * u), {
            "root": (0.0, 10.0 * u, 0.0),
            "neck": (0.0, 20.0 * u, 0.0),
            "head": (0.0, 12.0 * u, 0.0),
            "mouth": (0.0, 26.0 * u, 0.0),
            "wing_l": (28.0 * u, 8.0 * u, -68.0 * u),
            "wingtip_l": (10.0 * u, 0.0, -10.0 * u),
            "wing_r": (-28.0 * u, 8.0 * u, 68.0 * u),
            "wingtip_r": (-10.0 * u, 0.0, 10.0 * u),
            "tail_a": (0.0, -20.0 * u, 0.0),
        }

    def pose_hit(t):
        u = math.sin(math.pi * t) ** 0.85
        return (-0.10 * scale * u, 0.0, -0.08 * leg_h * u), {
            "root": (-6.0 * u, -12.0 * u, 8.0 * u),
            "neck": (0.0, -18.0 * u, -10.0 * u),
            "head": (-8.0 * u, 12.0 * u, -12.0 * u),
            "mouth": (0.0, 18.0 * u, 0.0),
            "wing_l": (22.0 * u, 6.0 * u, -54.0 * u),
            "wing_r": (-22.0 * u, 6.0 * u, 54.0 * u),
            "tail_a": (0.0, 18.0 * u, 12.0 * u),
        }

    clips = [
        ("idle", 480, 24, pose_idle),
        ("walk", nf_w, nf_w, pose_walk),
        ("run", nf_r, nf_r, pose_run),
        ("crouch", nf_c, nf_c, pose_crouch),
        ("climb", 256, 24, pose_perch),
        ("climb_down", 256, 24, pose_perch),
        ("swim", 256, 24, pose_idle),
        ("fly", 192, 24, pose_fly),
        ("jump", 224, 24, pose_jump),
        ("eat", 384, 24, pose_eat),
        ("sleep", 480, 24, pose_sleep),
        ("sit", 480, 24, pose_perch),
        ("perch", 480, 24, pose_perch),
        ("warn", 320, 24, pose_warn),
        ("attack", 208, 24, pose_attack),
        ("hit", 208, 24, pose_hit),
    ]
    for nm, nf, nk, fn in clips:
        cm = "clip_ground" if nm in ("walk", "run", "crouch") else ("min_floor" if nm in ("fly", "jump") else "ground")
        bake_action(arm_obj, mesh_obj, nm, nf, nk, fn, rest_mats, clamp_mode=cm)


def author_person_actions(arm_obj, mesh_obj, bones, by_name, scale, rest_mats):
    bpy.context.scene.render.fps = 30
    pth_v = bones[by_name["thigh_l"]]["tail"]
    psh_v = bones[by_name["shin_l"]]["tail"]
    pth_xz = (pth_v.x, pth_v.z)
    psh_xz = (psh_v.x, psh_v.z)
    pl_tot = max(0.30, math.hypot(*pth_xz) + math.hypot(*psh_xz))

    def pose_idle(t):
        a = 2.0 * math.pi * t
        br = math.sin(a)
        return (0.0, 0.014 * math.sin(a), 0.005 * br), {
            "root": (1.5 * math.sin(a), 0.0, 1.5 * math.sin(a)),
            "spine": (-1.2 * math.sin(a), 1.0 * br, 0.0),
            "chest": (0.0, 1.8 * br, -1.5 * math.sin(a)),
            "neck": (0.0, -1.0 * br, 3.5 * math.sin(a)),
            "head": (1.5 * math.sin(a), 1.5 * math.cos(a), 5.0 * math.sin(a + 0.4)),
            "upperarm_l": (-2.5, 2.0 * br, 0.0),
            "forearm_l": (0.0, -14.0 - 2.0 * br, 0.0),
            "upperarm_r": (2.5, -2.0 * br, 0.0),
            "forearm_r": (0.0, -14.0 + 2.0 * br, 0.0),
            "thigh_l": (-1.2 * math.sin(a), 0.0, 0.0),
            "thigh_r": (-1.2 * math.sin(a), 0.0, 0.0),
        }

    def pose_walk(t):
        a = 2.0 * math.pi * t
        s = math.sin(a)
        bob = -0.045 * pl_tot + 0.012 * pl_tot * math.cos(2.0 * a)
        th_l, sh_l, ft_l = leg_ik_grounded(t + 0.00, pth_xz, psh_xz, 0.36 * pl_tot, bob, 0.14 * pl_tot, bend_sign=-1, duty=0.58)
        th_r, sh_r, ft_r = leg_ik_grounded(t + 0.50, pth_xz, psh_xz, 0.36 * pl_tot, bob, 0.14 * pl_tot, bend_sign=-1, duty=0.58)
        return (0.0, 0.0, bob), {
            "root": (0.0, 0.0, 0.0),
            "spine": (2.0 * s, 0.0, -4.0 * s),
            "chest": (0.0, 0.0, -5.5 * s),
            "neck": (0.0, -1.0, 2.5 * s),
            "head": (0.0, -1.0, 2.5 * s),
            "thigh_l": (0.0, th_l, 0.0),
            "shin_l": (0.0, sh_l, 0.0),
            "foot_l": (0.0, ft_l, 0.0),
            "thigh_r": (0.0, th_r, 0.0),
            "shin_r": (0.0, sh_r, 0.0),
            "foot_r": (0.0, ft_r, 0.0),
            "upperarm_l": (4.0, 16.0 * s, -2.0 * s),
            "forearm_l": (0.0, -22.0 - 10.0 * max(0.0, -s), 0.0),
            "hand_l": (-4.0, 0.0, 0.0),
            "upperarm_r": (-4.0, -16.0 * s, 2.0 * s),
            "forearm_r": (0.0, -22.0 - 10.0 * max(0.0, s), 0.0),
            "hand_r": (4.0, 0.0, 0.0),
        }

    def pose_run(t):
        a = 2.0 * math.pi * t
        s = math.sin(a)
        bob = -0.14 * pl_tot
        th_l, sh_l, ft_l = leg_ik_grounded(t + 0.00, pth_xz, psh_xz, 0.35 * pl_tot, bob, 0.24 * pl_tot, bend_sign=-1, duty=0.48)
        th_r, sh_r, ft_r = leg_ik_grounded(t + 0.50, pth_xz, psh_xz, 0.35 * pl_tot, bob, 0.24 * pl_tot, bend_sign=-1, duty=0.48)
        return (0.0, 0.0, bob), {
            "root": (0.0, 0.0, 0.0),
            "spine": (2.5 * s, 6.0, -5.0 * s),
            "chest": (0.0, 5.0, -8.0 * s),
            "neck": (0.0, -6.0, 3.0 * s),
            "head": (0.0, -4.0, 3.0 * s),
            "thigh_l": (0.0, th_l, 0.0),
            "shin_l": (0.0, sh_l, 0.0),
            "foot_l": (0.0, ft_l, 0.0),
            "thigh_r": (0.0, th_r, 0.0),
            "shin_r": (0.0, sh_r, 0.0),
            "foot_r": (0.0, ft_r, 0.0),
            "upperarm_l": (8.0, 40.0 * s, -4.0),
            "forearm_l": (0.0, -76.0, 0.0),
            "hand_l": (-4.0, 0.0, 0.0),
            "upperarm_r": (-8.0, -40.0 * s, 4.0),
            "forearm_r": (0.0, -76.0, 0.0),
            "hand_r": (4.0, 0.0, 0.0),
        }

    def pose_crouch(t):
        a = 2.0 * math.pi * t
        s = math.sin(a)
        bob = -0.25 * pl_tot + 0.008 * pl_tot * math.cos(2.0 * a)
        th_l, sh_l, ft_l = leg_ik_grounded(t + 0.00, pth_xz, psh_xz, 0.24 * pl_tot, bob, 0.12 * pl_tot, bend_sign=-1, duty=0.62)
        th_r, sh_r, ft_r = leg_ik_grounded(t + 0.50, pth_xz, psh_xz, 0.24 * pl_tot, bob, 0.12 * pl_tot, bend_sign=-1, duty=0.62)
        return (0.0, 0.0, bob), {
            "root": (0.0, 0.0, 0.0),
            "spine": (0.0, 14.0, -2.5 * s),
            "chest": (0.0, 12.0, -3.5 * s),
            "neck": (0.0, -14.0, 2.0 * s),
            "head": (0.0, -10.0, 2.0 * s),
            "thigh_l": (0.0, th_l, 0.0),
            "shin_l": (0.0, sh_l, 0.0),
            "foot_l": (0.0, ft_l, 0.0),
            "thigh_r": (0.0, th_r, 0.0),
            "shin_r": (0.0, sh_r, 0.0),
            "foot_r": (0.0, ft_r, 0.0),
            "upperarm_l": (6.0, 10.0 * s - 14.0, 0.0),
            "forearm_l": (0.0, -48.0, 0.0),
            "upperarm_r": (-6.0, -10.0 * s - 14.0, 0.0),
            "forearm_r": (0.0, -48.0, 0.0),
        }

    def pose_climb(t):
        a = 2.0 * math.pi * t
        s = math.sin(a)
        return (0.0, 0.0, 0.04 * math.cos(2.0 * a)), {
            "spine": (0.0, 4.0, -6.0 * s),
            "chest": (0.0, 4.0, 6.0 * s),
            "neck": (0.0, -14.0, 0.0),
            "head": (0.0, -10.0, 0.0),
            "upperarm_l": (8.0, -98.0 - 28.0 * s, 0.0),
            "forearm_l": (0.0, -64.0 + 24.0 * s, 0.0),
            "upperarm_r": (-8.0, -98.0 + 28.0 * s, 0.0),
            "forearm_r": (0.0, -64.0 - 24.0 * s, 0.0),
            "thigh_l": (0.0, -48.0 + 28.0 * s, 0.0),
            "shin_l": (0.0, 78.0 - 30.0 * s, 0.0),
            "foot_l": (0.0, -24.0, 0.0),
            "thigh_r": (0.0, -48.0 - 28.0 * s, 0.0),
            "shin_r": (0.0, 78.0 + 30.0 * s, 0.0),
            "foot_r": (0.0, -24.0, 0.0),
        }

    def pose_climb_down(t):
        return pose_climb(1.0 - t)

    def pose_swim(t):
        a = 2.0 * math.pi * t
        s = math.sin(a)
        return (0.0, 0.0, -0.35 + 0.02 * math.sin(2.0 * a)), {
            "root": (0.0, 78.0, 6.0 * s),
            "spine": (0.0, -10.0, -8.0 * s),
            "chest": (0.0, -10.0, 8.0 * s),
            "neck": (0.0, -24.0, 0.0),
            "head": (0.0, -22.0, 0.0),
            "upperarm_l": (14.0, -85.0 - 55.0 * s, 12.0),
            "forearm_l": (0.0, -28.0 - 22.0 * max(0.0, s), 0.0),
            "upperarm_r": (-14.0, -85.0 + 55.0 * s, -12.0),
            "forearm_r": (0.0, -28.0 - 22.0 * max(0.0, -s), 0.0),
            "thigh_l": (0.0, 14.0 * s, 0.0),
            "shin_l": (0.0, 18.0 + 14.0 * s, 0.0),
            "thigh_r": (0.0, -14.0 * s, 0.0),
            "shin_r": (0.0, 18.0 - 14.0 * s, 0.0),
        }

    def pose_warn(t):
        a = 2.0 * math.pi * t
        wave = math.sin(2.0 * a)
        return (0.0, 0.0, 0.0), {
            "spine": (0.0, -4.0, 3.0 * wave),
            "chest": (0.0, -4.0, -4.0 * wave),
            "upperarm_r": (-18.0, -78.0 - 18.0 * wave, 22.0),
            "forearm_r": (0.0, -54.0 + 24.0 * wave, 0.0),
            "upperarm_l": (10.0, -14.0, -10.0),
            "forearm_l": (0.0, -34.0, 0.0),
        }

    def pose_hit(t):
        u = math.sin(math.pi * t) ** 0.85
        return (-0.12 * u, 0.0, -0.04 * u), {
            "root": (-4.0 * u, -8.0 * u, 6.0 * u),
            "spine": (0.0, -14.0 * u, -8.0 * u),
            "chest": (0.0, -12.0 * u, -10.0 * u),
            "neck": (0.0, -16.0 * u, -10.0 * u),
            "head": (-6.0 * u, 14.0 * u, -12.0 * u),
            "upperarm_l": (18.0 * u, -24.0 * u, -14.0 * u),
            "forearm_l": (0.0, -44.0 * u, 0.0),
            "upperarm_r": (-18.0 * u, -20.0 * u, 14.0 * u),
            "forearm_r": (0.0, -40.0 * u, 0.0),
        }

    def pose_sit(t):
        a = 2.0 * math.pi * t
        br = math.sin(a)
        return (0.0, 0.0, -0.46), {
            "spine": (0.0, 5.0 + 1.0 * br, 0.0),
            "chest": (0.0, 2.0 * br, 0.0),
            "neck": (0.0, -4.0, 3.0 * math.sin(a)),
            "head": (0.0, 4.0, 4.0 * math.sin(a + 0.4)),
            "thigh_l": (5.0, -86.0, 0.0),
            "shin_l": (0.0, 90.0, 0.0),
            "foot_l": (0.0, -4.0, 0.0),
            "thigh_r": (-5.0, -86.0, 0.0),
            "shin_r": (0.0, 90.0, 0.0),
            "foot_r": (0.0, -4.0, 0.0),
            "upperarm_l": (8.0, -10.0, -8.0),
            "forearm_l": (0.0, -46.0, 12.0),
            "upperarm_r": (-8.0, -10.0, 8.0),
            "forearm_r": (0.0, -46.0, -12.0),
        }

    def pose_jump(t):
        if t < 0.22:
            u = math.sin(math.pi * t / 0.22)
            dz = -0.06 * u
            th = -24.0 * u
            sh = 44.0 * u
            ft = -18.0 * u
            ua = 18.0 * u
            fa = -24.0 * u
            sp = 8.0 * u
        elif t < 0.72:
            u = math.sin(math.pi * (t - 0.22) / 0.50)
            dz = 0.0
            th = -32.0 * u
            sh = 56.0 * u
            ft = 12.0 * u
            ua = -42.0 * u
            fa = -34.0 * u
            sp = -4.0 * u
        else:
            u = math.sin(math.pi * (t - 0.72) / 0.28)
            dz = -0.05 * u
            th = -20.0 * u
            sh = 36.0 * u
            ft = -14.0 * u
            ua = 10.0 * u
            fa = -20.0 * u
            sp = 6.0 * u
        return (0.0, 0.0, dz), {
            "spine": (0.0, sp, 0.0),
            "chest": (0.0, sp * 0.5, 0.0),
            "neck": (0.0, -sp * 0.5, 0.0),
            "head": (0.0, -sp * 0.4, 0.0),
            "thigh_l": (4.0, th, 0.0),
            "shin_l": (0.0, sh, 0.0),
            "foot_l": (0.0, ft, 0.0),
            "thigh_r": (-4.0, th * 0.88, 0.0),
            "shin_r": (0.0, sh * 0.90, 0.0),
            "foot_r": (0.0, ft, 0.0),
            "upperarm_l": (12.0, ua, 0.0),
            "forearm_l": (0.0, fa, 0.0),
            "upperarm_r": (-12.0, ua, 0.0),
            "forearm_r": (0.0, fa, 0.0),
        }

    def pose_sleep(t):
        a = 2.0 * math.pi * t
        br = math.sin(a)
        return (0.0, 0.0, -0.80), {
            "root": (0.0, -88.0, 0.0),
            "spine": (0.0, 1.5 * br, 0.0),
            "chest": (0.0, 2.8 * br, 0.0),
            "head": (0.0, 4.0, 14.0),
            "upperarm_l": (2.0, 2.0, 0.0),
            "forearm_l": (0.0, -12.0, 0.0),
            "upperarm_r": (-2.0, 2.0, 0.0),
            "forearm_r": (0.0, -12.0, 0.0),
            "thigh_l": (4.0, -8.0, 0.0),
            "shin_l": (0.0, 12.0, 0.0),
            "thigh_r": (-4.0, -8.0, 0.0),
            "shin_r": (0.0, 12.0, 0.0),
        }

    def pose_eat(t):
        a = 2.0 * math.pi * t
        lift = 0.5 - 0.5 * math.cos(a)
        chew = math.sin(4.0 * a)
        return (0.0, 0.0, 0.0), {
            "chest": (0.0, 2.0 + 1.5 * math.sin(a), 0.0),
            "neck": (0.0, 5.0 + 4.0 * lift, -3.0 * lift),
            "head": (0.0, 3.0 + 3.0 * lift + 2.5 * chew * (1.0 - lift), -2.0 * lift),
            "upperarm_l": (-3.0, 4.0, 0.0),
            "forearm_l": (0.0, -16.0, 0.0),
            "hand_l": (-8.0, -4.0, 0.0),
            "upperarm_r": (-10.0, -18.0 - 20.0 * lift, 12.0 * lift),
            "forearm_r": (-12.0 * lift, -62.0 - 52.0 * lift, 18.0 * lift),
            "hand_r": (14.0, -16.0 * lift, 64.0 * lift),
        }

    def pose_attack(t):
        a = 2.0 * math.pi * t
        wave = math.sin(2.0 * a)
        lean = math.sin(math.pi * t)
        return (0.06 * lean, 0.0, -0.02 * lean), {
            "spine": (0.0, 10.0 * lean, -6.0 * wave),
            "chest": (0.0, 8.0 * lean, -10.0 * wave),
            "neck": (0.0, -6.0 * lean, 6.0 * wave),
            "head": (0.0, -4.0 * lean, 6.0 * wave),
            "upperarm_r": (-18.0 * lean, -54.0 * lean - 24.0 * wave, 26.0 * wave),
            "forearm_r": (0.0, -48.0 * lean + 18.0 * wave, 0.0),
            "upperarm_l": (14.0 * lean, -32.0 * lean + 18.0 * wave, -18.0 * wave),
            "forearm_l": (0.0, -42.0 * lean, 0.0),
        }

    clips = [
        ("idle", 60, 24, pose_idle),
        ("walk", 30, 30, pose_walk),
        ("run", 18, 18, pose_run),
        ("crouch", 34, 34, pose_crouch),
        ("climb", 32, 24, pose_climb),
        ("climb_down", 32, 24, pose_climb_down),
        ("swim", 30, 24, pose_swim),
        ("jump", 30, 24, pose_jump),
        ("sit", 60, 24, pose_sit),
        ("sleep", 60, 24, pose_sleep),
        ("eat", 48, 24, pose_eat),
        ("warn", 36, 24, pose_warn),
        ("attack", 28, 24, pose_attack),
        ("hit", 24, 24, pose_hit),
    ]
    for nm, nf, nk, fn in clips:
        cm = "none" if nm in ("climb", "climb_down", "swim") else ("clip_ground" if nm in ("walk", "run", "crouch") else ("min_floor" if nm == "jump" else "ground"))
        bake_action(arm_obj, mesh_obj, nm, nf, nk, fn, rest_mats, clamp_mode=cm)


def author_animations(sp, arm_obj, mesh_obj, tpl_name, bones, by_name, scale):
    arm_obj.animation_data_create()
    rest_mats = {b.name: b.matrix_local.to_3x3().copy() for b in arm_obj.data.bones}
    reset_armature_pose(arm_obj)
    if tpl_name == "quadruped":
        author_quadruped_actions(sp, arm_obj, mesh_obj, bones, by_name, scale, rest_mats)
    elif tpl_name == "bird":
        author_bird_actions(sp, arm_obj, mesh_obj, bones, by_name, scale, rest_mats)
    else:
        author_person_actions(arm_obj, mesh_obj, bones, by_name, scale, rest_mats)
    reset_armature_pose(arm_obj)
    arm_obj.animation_data.action = None



SRC_DIR = os.environ.get("FIGURES_SRC_DIR", os.path.join(ROOT_DIR, "assets_src", "figures"))

TRANSFORMS = {
    "red_fox":           (0.0, 0.0, os.path.join(SRC_DIR, "hy3d_fox_3q_painted.glb"), 0.88),
    "raccoon":           (0.0, 0.0, None, 0.68),
    "cat":               (35.0, 0.0, None, 0.66),
    "dog":               (0.0, 0.0, None, 0.90),
    "eurasian_badger":   (90.0, 0.0, None, 0.80),
    "red_squirrel":      (0.0, 0.0, None, 0.36),
    "grey_squirrel":     (180.0, 0.0, None, 0.40),
    "fox_squirrel":      (90.0, 0.0, None, 0.46),
    "brown_rat":         (0.0, 22.0, None, 0.42),
    "virginia_opossum":  (180.0, -2.0, None, 0.68),
    "striped_skunk":     (0.0, 0.0, None, 0.56),
    "european_hedgehog": (0.0, 0.0, None, 0.28),
    "stone_marten":      (0.0, 0.0, None, 0.64),
    "brushtail_possum":  (180.0, 0.0, None, 0.68),
    "ringtail_possum":   (180.0, 0.0, os.path.join(SRC_DIR, "hy3d_painted", "brushtail_possum.glb"), 0.60),
    "carrion_crow":      (0.0, 0.0, None, 0.48),
    "feral_pigeon":      (180.0, 0.0, None, 0.34),
    "house_sparrow":     (0.0, 0.0, None, 0.16),
}

def sample_uv_rgb(img_arr, w, h, u, v):
    ix = int(round(u * (w - 1))) % w
    iy = int(round(v * (h - 1))) % h
    return img_arr[iy, ix, :3]

def add_uv_sphere_eyes(obj, _mesh_bvh, eye_center_l, eye_center_r, eye_n_l, eye_n_r, r_eye, eye_mat, embed_frac=0.56, gaze_override=None):
    bm = bmesh.new()
    bm.from_mesh(obj.data)
    uv_layer = bm.loops.layers.uv.verify()
    eye_slot = len(obj.data.materials)
    obj.data.materials.append(eye_mat)

    eye_verts_idx = []
    for idx_e, (ctr, nrm) in enumerate(((eye_center_l, eye_n_l), (eye_center_r, eye_n_r))):
        gaze = gaze_override[idx_e].normalized() if gaze_override is not None else (nrm * 0.78 + Vector((0.40, 0.0, 0.04))).normalized()
        q = gaze.to_track_quat("Z", "Y")
        pos = ctr - nrm * (r_eye * embed_frac)
        ret = bmesh.ops.create_uvsphere(bm, u_segments=14, v_segments=10, radius=r_eye)
        sverts = ret["verts"]
        for v in sverts:
            v.co = pos + (q @ v.co)
        eye_verts_idx.append(set())
        for f in bm.faces:
            if all(fv in sverts for fv in f.verts):
                f.material_index = eye_slot
                f.smooth = True
                for lp in f.loops:
                    d_local = (q.inverted() @ (lp.vert.co - pos)).normalized()
                    ang = math.acos(max(-1.0, min(1.0, d_local.z)))
                    phi = math.atan2(d_local.y, d_local.x)
                    rr = (ang / math.pi) * 0.95
                    lp[uv_layer].uv = (0.5 + rr * math.cos(phi) * 0.5, 0.5 + rr * math.sin(phi) * 0.5)
        bm.verts.ensure_lookup_table()

    old_n = len(obj.data.vertices)
    bm.to_mesh(obj.data)
    bm.free()
    new_n = len(obj.data.vertices)
    if "head" in obj.vertex_groups:
        hg = obj.vertex_groups["head"]
        for vg in obj.vertex_groups:
            vg.remove(list(range(old_n, new_n)))
        hg.add(list(range(old_n, new_n)), 1.0, "REPLACE")
    return eye_center_l, eye_center_r

EYE_ANCHORS = {
    "red_fox":           (0.66, -0.25, True,  0.24),
    "raccoon":           (0.58,  0.04, True,  0.30),
    "cat":               (0.66,  0.08, True,  0.24),
    "dog":               (0.62,  0.22, True,  0.28),
    "eurasian_badger":   (0.52,  0.04, True,  0.32),
    "red_squirrel":      (0.48,  0.06, False, 0.32),
    "grey_squirrel":     (0.58,  0.06, True,  0.30),
    "fox_squirrel":      (0.60,  0.18, True,  0.28),
    "brown_rat":         (0.46,  0.08, True,  0.32),
    "virginia_opossum":  (0.52,  0.12, False, 0.30),
    "striped_skunk":     (0.54,  0.04, True,  0.32),
    "european_hedgehog": (0.32,  0.06, True,  0.32),
    "stone_marten":      (0.60,  0.08, True,  0.28),
    "brushtail_possum":  (0.66, -0.35, True,  0.28),
    "ringtail_possum":   (0.66, -0.35, True,  0.28),
    "carrion_crow":      (0.42,  0.22, False, 0.28),
    "feral_pigeon":      (0.46,  0.16, True,  0.28),
    "house_sparrow":     (0.42,  0.24, True,  0.34),
}

def detect_eye_sockets(sp, obj, alb_arr, head_c, snout_c, ear_span_y, _head_bone_tail, is_bird=False):
    h, w, _ = alb_arr.shape
    head_dir = (snout_c - head_c)
    head_dir.y = 0.0
    hlen = max(head_dir.length, 0.03)
    fwd = head_dir.normalized()
    up = Vector((0.0, 0.0, 1.0))
    lat = Vector((0.0, 1.0, 0.0))

    t_eye, z_frac, use_dark, _ = EYE_ANCHORS.get(sp, (0.56, 0.08, True, 0.30))
    prior_c = head_c.lerp(snout_c, t_eye)
    eye_x = prior_c.x
    z_band_lo = prior_c.z - hlen * 0.20
    z_band_hi = prior_c.z + hlen * 0.40
    skull_pts = [
        v.co for v in obj.data.vertices
        if abs(v.co.x - eye_x) < max(0.015, hlen * 0.22) and z_band_lo <= v.co.z <= z_band_hi
    ]
    if not skull_pts:
        skull_pts = [
            v.co for v in obj.data.vertices
            if abs(v.co.x - eye_x) < max(0.018, hlen * 0.28) and v.co.z > head_c.z - hlen * 0.25
        ]
    if skull_pts:
        sorted_hw = sorted(abs(p.y - prior_c.y) for p in skull_pts)
        skull_hw = max(0.010, sorted_hw[int(0.72 * (len(sorted_hw) - 1))])
        crown_z = max(p.z for p in skull_pts)
        z_eye = min(crown_z - hlen * 0.14, prior_c.z + hlen * (z_frac * 0.45))
        z_eye = max(head_c.z - hlen * 0.38, z_eye)
    else:
        skull_hw = max(0.012, ear_span_y * 0.50)
        z_eye = prior_c.z + hlen * (z_frac * 0.35)

    eye_half_w = skull_hw * 0.78 if is_bird else min(skull_hw * 0.72, max(0.012, hlen * 0.48))
    prior_c = Vector((eye_x, prior_c.y, z_eye))
    prior_l = prior_c + lat * eye_half_w
    prior_r = prior_c - lat * eye_half_w

    bm = bmesh.new()
    bm.from_mesh(obj.data)
    bm.faces.ensure_lookup_table()
    uv_layer = bm.loops.layers.uv.active
    bvh = BVHTree.FromBMesh(bm)

    best_l = (1e9, prior_l, (lat * 0.70 + fwd * 0.65 + up * 0.06).normalized())
    best_r = (1e9, prior_r, (-lat * 0.70 + fwd * 0.65 + up * 0.06).normalized())

    search_r = max(0.010, hlen * 0.18)
    min_lat_dot = 0.32 if is_bird else 0.16
    min_fwd_dot = 0.04 if is_bird else 0.14
    for f in bm.faces:
        fc = f.calc_center_median()
        fn = f.normal
        lat_dot = fn.dot(lat)
        if abs(lat_dot) < min_lat_dot or abs(fn.z) > 0.45 or fn.dot(fwd) < min_fwd_dot:
            continue
        if fc.z < prior_c.z - hlen * 0.22 or fc.z > prior_c.z + hlen * 0.38:
            continue
        side = fc.y - prior_c.y
        if abs(side) < eye_half_w * 0.35 or abs(side) > eye_half_w * 1.35:
            continue
        if use_dark and uv_layer and len(f.loops) > 0:
            uv_c = sum((lp[uv_layer].uv for lp in f.loops), Vector((0.0, 0.0))) / len(f.loops)
            rgb = sample_uv_rgb(alb_arr, w, h, uv_c.x, uv_c.y)
            lum = float(rgb[0] * 0.299 + rgb[1] * 0.587 + rgb[2] * 0.114)
        else:
            lum = 0.5
        if side > 0 and lat_dot > 0:
            d = (fc - prior_l).length
            if d < search_r:
                sc = (lum * 0.9 if use_dark else 0.0) + (d / search_r) * 1.5
                if sc < best_l[0]:
                    best_l = (sc, fc.copy(), fn.copy())
        elif side < 0 and lat_dot < 0:
            d = (fc - prior_r).length
            if d < search_r:
                sc = (lum * 0.9 if use_dark else 0.0) + (d / search_r) * 1.5
                if sc < best_r[0]:
                    best_r = (sc, fc.copy(), fn.copy())

    def snap(pt, fallback_n):
        loc, nm, _, _ = bvh.find_nearest(pt)
        if loc is not None:
            return loc.copy(), nm.normalized()
        return pt, fallback_n

    lp, ln = snap(best_l[1], best_l[2])
    rp, rn = snap(best_r[1], best_r[2])
    sym_x = 0.5 * (lp.x + rp.x)
    sym_z = 0.5 * (lp.z + rp.z)
    raw_off = 0.5 * (abs(lp.y - prior_c.y) + abs(rp.y - prior_c.y))
    sym_off = min(eye_half_w * 1.15, max(eye_half_w * 0.65, raw_off))
    base_pt = Vector((sym_x, prior_c.y, sym_z))
    lp, ln = snap(base_pt + lat * sym_off, ln)
    rp, rn = snap(base_pt - lat * sym_off, rn)
    bm.free()
    return lp, rp, ln, rn

def fix_sky_rim(alb_arr):
    r, g, b = alb_arr[:, :, 0], alb_arr[:, :, 1], alb_arr[:, :, 2]
    sky = (b > r + 0.08) & (b > g + 0.03) & (b > 0.42)
    if np.any(sky):
        valid = ~sky
        if np.any(valid):
            med = np.median(alb_arr[valid, :3], axis=0)
            alb_arr[sky, 0] = med[0] * 0.85
            alb_arr[sky, 1] = med[1] * 0.85
            alb_arr[sky, 2] = med[2] * 0.85
    return alb_arr

def build_geodesic_rig(obj, bones, clamp_max=0.28, fore_y_split=None, hind_y_split=None):
    n_v = len(obj.data.vertices)
    v_coords = np.array([[v.co.x, v.co.y, v.co.z] for v in obj.data.vertices], dtype=np.float32)
    pos_to_uid = {}
    v_to_uid = np.empty(n_v, dtype=np.int32)
    uid_coords = []
    for vi in range(n_v):
        key = (round(float(v_coords[vi, 0]), 5), round(float(v_coords[vi, 1]), 5), round(float(v_coords[vi, 2]), 5))
        uid = pos_to_uid.get(key)
        if uid is None:
            uid = len(uid_coords)
            pos_to_uid[key] = uid
            uid_coords.append(v_coords[vi])
        v_to_uid[vi] = uid

    n_u = len(uid_coords)
    adj_sets = [set() for _ in range(n_u)]
    for e in obj.data.edges:
        ua, ub = int(v_to_uid[e.vertices[0]]), int(v_to_uid[e.vertices[1]])
        if ua != ub:
            adj_sets[ua].add(ub)
            adj_sets[ub].add(ua)
    adj = [[(ub, float(np.linalg.norm(uid_coords[ua] - uid_coords[ub]))) for ub in adj_sets[ua]] for ua in range(n_u)]

    bone_segs = [(b["name"], b["head"], b["head"] + b["tail"]) for b in bones]
    bone_map = {b["name"]: b for b in bones}
    fore_y_mid = fore_y_split if fore_y_split is not None else (0.5 * (bone_map["fore_upper_l"]["head"].y + bone_map["fore_upper_r"]["head"].y) if ("fore_upper_l" in bone_map and "fore_upper_r" in bone_map) else 0.0)
    hind_y_mid = hind_y_split if hind_y_split is not None else (
        0.5 * (bone_map["hind_thigh_l"]["head"].y + bone_map["hind_thigh_r"]["head"].y)
        if ("hind_thigh_l" in bone_map and "hind_thigh_r" in bone_map)
        else (0.5 * (bone_map["foot_l"]["head"].y + bone_map["foot_r"]["head"].y) if ("foot_l" in bone_map and "foot_r" in bone_map) else 0.0)
    )
    def side_mid(bn):
        if bn.startswith("fore_"):
            return fore_y_mid
        if bn.startswith(("hind_", "thigh_", "shank_", "foot_")):
            return hind_y_mid
        return 0.0
    seeds = {b["name"]: [] for b in bones}
    seed_thresh = clamp_max * 0.24
    for ui in range(n_u):
        p = Vector(uid_coords[ui])
        best_b, best_d = None, 1e9
        for bname, p0, p1 in bone_segs:
            sm_y = side_mid(bname)
            if bname.endswith("_l") and p.y < sm_y - 0.010 and "ear" not in bname:
                continue
            if bname.endswith("_r") and p.y > sm_y + 0.010 and "ear" not in bname:
                continue
            if ("fore_" in bname or "hind_" in bname) and p.z > p0.z + clamp_max * 0.14:
                continue
            d = point_seg_dist(p, p0, p1)
            if d < best_d:
                best_d = d
                best_b = bname
        if best_d < seed_thresh and best_b is not None:
            seeds[best_b].append((ui, best_d))

    for bname, p0, p1 in bone_segs:
        if not seeds[bname]:
            ui_best = min(range(n_u), key=lambda ui: point_seg_dist(Vector(uid_coords[ui]), p0, p1))
            seeds[bname].append((ui_best, point_seg_dist(Vector(uid_coords[ui_best]), p0, p1)))

    geo = {}
    for bname, slist in seeds.items():
        dist = np.full(n_u, 1e6, dtype=np.float32)
        pq = []
        slist.sort(key=lambda x: x[1])
        for ui, d0 in slist:
            dist[ui] = d0
            heapq.heappush(pq, (d0, ui))
        while pq:
            d, u = heapq.heappop(pq)
            if d > dist[u] + 1e-6 or d > clamp_max:
                continue
            sm_y = side_mid(bname)
            for nb, w in adj[u]:
                if bname.endswith("_l") and "ear" not in bname and uid_coords[nb][1] < sm_y - 0.004:
                    continue
                if bname.endswith("_r") and "ear" not in bname and uid_coords[nb][1] > sm_y + 0.004:
                    continue
                nd = d + w
                if nd < dist[nb]:
                    dist[nb] = nd
                    heapq.heappush(pq, (nd, nb))
        geo[bname] = dist

    u_arr = np.zeros((n_u, len(bones)), dtype=np.float32)
    leg_allowed = np.ones((n_u, len(bones)), dtype=bool)
    body_span_x = max(0.14, bone_map["chest"]["head"].x - bone_map["root"]["head"].x) if ("chest" in bone_map and "root" in bone_map) else clamp_max * 2.5
    fore_lat_off = abs(bone_map["fore_upper_l"]["head"].y - fore_y_mid) if "fore_upper_l" in bone_map else 0.04
    fp_z = bone_map["fore_paw_l"]["head"].z if "fore_paw_l" in bone_map else 0.01
    hp_z = bone_map["hind_foot_l"]["head"].z if "hind_foot_l" in bone_map else 0.01
    for ui in range(n_u):
        p = Vector(uid_coords[ui])
        scored = []
        disconnected = all(float(geo[b["name"]][ui]) >= 1e5 for b in bones)
        for bi, b in enumerate(bones):
            bn = b["name"]
            sm_y = side_mid(bn)
            lat_pad = 0.0 if bn.startswith(("hind_shin", "hind_foot", "fore_lower", "fore_paw", "shank_", "foot_")) else 0.004
            if (bn.endswith("_l") and p.y < sm_y - lat_pad and "ear" not in bn) or (bn.endswith("_r") and p.y > sm_y + lat_pad and "ear" not in bn):
                leg_allowed[ui, bi] = False
                continue
            if ("fore_" in bn or "hind_" in bn) and p.z > b["head"].z + clamp_max * 0.02:
                leg_allowed[ui, bi] = False
                continue
            if ("fore_lower" in bn or "fore_paw" in bn or "hind_shin" in bn or "hind_foot" in bn) and p.z > b["head"].z + 0.012:
                leg_allowed[ui, bi] = False
                continue
            if bn.startswith("fore_") and "fore_upper_l" in bone_map and p.z > fp_z + 0.022:
                fu_head = bone_map["fore_upper_l"]["head"]
                if p.x > fu_head.x + max(0.050, 0.28 * body_span_x):
                    leg_allowed[ui, bi] = False
                    continue
                if p.x < fu_head.x - max(0.055, 0.34 * body_span_x):
                    leg_allowed[ui, bi] = False
                    continue
                if abs(p.y - fore_y_mid) < max(0.009, 0.36 * fore_lat_off):
                    leg_allowed[ui, bi] = False
                    continue
            if "ear_" in bn:
                if p.z < b["head"].z - max(0.012, 0.04 * body_span_x):
                    leg_allowed[ui, bi] = False
                    continue
                if bn == "ear_l" and p.y < bone_map["head"]["head"].y - 0.002:
                    leg_allowed[ui, bi] = False
                    continue
                if bn == "ear_r" and p.y > bone_map["head"]["head"].y + 0.002:
                    leg_allowed[ui, bi] = False
                    continue
            if bn.startswith("tail_") and ((p.z < bones[0]["head"].z * 0.55 and p.x > b["head"].x - 0.04) or p.x > bones[0]["head"].x + 0.02) and p.x > b["head"].x - 0.03:
                leg_allowed[ui, bi] = False
                continue
            if bn.startswith("tail_") and "tail_a" in bone_map and p.x > bone_map["tail_a"]["head"].x + 0.015:
                leg_allowed[ui, bi] = False
                continue
            if "hind_" in bn and "tail_a" in bone_map and p.x < min(bone_map["tail_a"]["head"].x - 0.015, bone_map["hind_thigh_l"]["head"].x - 0.035) and p.z > hp_z + 0.040:
                leg_allowed[ui, bi] = False
                continue
            if disconnected and "tail_a" in bone_map and p.x < bone_map["root"]["head"].x + 0.05:
                if bn == "root":
                    d_t0 = (p - bone_map["tail_a"]["head"]).length
                    w_r = max(0.0, 1.0 - d_t0 / 0.065)
                    if w_r > 0.01:
                        scored.append((w_r * 1.4, bi))
                    continue
                if not bn.startswith("tail_"):
                    continue
            gd = point_seg_dist(p, b["head"], b["head"] + b["tail"]) if disconnected else float(geo[bn][ui])
            if gd >= 1e5:
                continue
            blen = max(b["tail"].length, 0.048 if bn in ("chest", "neck", "ear_l", "ear_r") else 0.022)
            sigma = max(0.014, min(blen * (1.15 if bn == "neck" else 0.72), clamp_max * 0.38))
            w = math.exp(-((gd / sigma) ** 2))
            if w > 1e-4:
                scored.append((w, bi))
        scored.sort(reverse=True)
        top = scored[:4]
        if not top:
            bi0 = min(range(len(bones)), key=lambda bi: point_seg_dist(p, bones[bi]["head"], bones[bi]["head"] + bones[bi]["tail"]) if leg_allowed[ui, bi] else 1e9)
            top = [(1.0, bi0)]
        tot = sum(w for w, _ in top)
        for w, bi in top:
            u_arr[ui, bi] = w / tot

    for _ in range(6):
        nxt = u_arr * 0.52
        for ui in range(n_u):
            if not adj[ui]:
                nxt[ui] = u_arr[ui]
                continue
            nb_sum = sum(u_arr[nb] for nb, _ in adj[ui]) / len(adj[ui])
            nxt[ui] += nb_sum * 0.48
        nxt[~leg_allowed] = 0.0
        row_s = nxt.sum(axis=1, keepdims=True)
        bad = (row_s[:, 0] < 1e-5)
        if np.any(bad):
            nxt[bad, 0] = 1.0
            row_s = nxt.sum(axis=1, keepdims=True)
        u_arr = nxt / row_s

    for bi, b in enumerate(bones):
        if bi == 0 or b["name"].startswith("wing"):
            continue
        dom_count = int(np.sum(np.argmax(u_arr, axis=1) == bi))
        if dom_count < 3:
            mid_pt = b["head"] + b["tail"] * 0.5
            dists = [(float((Vector(uid_coords[ui]) - mid_pt).length), ui) for ui in range(n_u) if leg_allowed[ui, bi]]
            dists.sort()
            for _, ui in dists[:min(6, len(dists))]:
                u_arr[ui] *= 0.36
                u_arr[ui, bi] += 0.64

    obj.vertex_groups.clear()
    vgs = [obj.vertex_groups.new(name=b["name"]) for b in bones]
    for vi in range(n_v):
        row = u_arr[v_to_uid[vi]]
        idx = np.argsort(-row)[:4]
        vals = [(int(i), float(row[i])) for i in idx if row[i] > 1e-4]
        if not vals:
            vals = [(0, 1.0)]
        tot = sum(w for _, w in vals)
        for bi, w in vals:
            vgs[bi].add([vi], w / tot, "REPLACE")

def make_bird_wing_material(sp):
    sz = 1024
    us = np.linspace(0.0, 1.0, sz, dtype=np.float32)[None, :]
    vs = np.linspace(0.0, 1.0, sz, dtype=np.float32)[:, None]
    feather_phase = us * 16.0 - vs * 2.4
    feather_id = np.floor(feather_phase)
    feather_f = feather_phase - feather_id
    barb = np.sin((vs * 90.0 + feather_f * 18.0) * math.pi) * 0.5 + 0.5
    shaft = np.exp(-((feather_f - 0.5) * 10.0) ** 2)
    vane = np.clip(1.0 - 0.35 * (np.abs(feather_f - 0.5) * 2.0) ** 2.2, 0.45, 1.0)
    covert = smoothstep(0.45, 0.25, vs)
    height = np.clip(0.35 * vane + 0.25 * covert + 0.22 * barb - 0.18 * shaft, 0.0, 1.0)

    alb = np.zeros((sz, sz, 4), dtype=np.float32)
    alb[:, :, 3] = 1.0
    if sp == "carrion_crow":
        base = np.array([0.028, 0.031, 0.039], dtype=np.float32)
        sheen = np.array([0.044, 0.052, 0.068], dtype=np.float32)
        mix_t = np.clip(0.55 * vane + 0.35 * covert - 0.25 * shaft, 0.0, 1.0)[..., None]
        alb[:, :, :3] = base * (1.0 - mix_t) + sheen * mix_t
    elif sp == "feral_pigeon":
        grey = np.array([0.26, 0.29, 0.34], dtype=np.float32)
        dark = np.array([0.07, 0.08, 0.10], dtype=np.float32)
        tip_mask = smoothstep(0.50, 0.72, us) * smoothstep(0.25, 0.55, vs)
        bar1 = np.exp(-((vs - 0.40) * 18.0) ** 2) * smoothstep(0.62, 0.42, us)
        bar2 = np.exp(-((vs - 0.56) * 18.0) ** 2) * smoothstep(0.58, 0.38, us)
        dark_w = np.clip(tip_mask + 0.85 * np.maximum(bar1, bar2) + 0.25 * (1.0 - vane), 0.0, 1.0)[..., None]
        alb[:, :, :3] = grey * (1.0 - dark_w) + dark * dark_w
    else:
        rufous = np.array([0.27, 0.17, 0.10], dtype=np.float32)
        dark = np.array([0.09, 0.06, 0.04], dtype=np.float32)
        buff = np.array([0.52, 0.44, 0.32], dtype=np.float32)
        bar = np.exp(-((vs - 0.44) * 20.0) ** 2) * smoothstep(0.56, 0.34, us)
        streak = smoothstep(0.3, 0.7, np.abs(feather_f - 0.5) * 2.0) * (1.0 - covert) * 0.5
        col = rufous * covert[..., None] + dark * (1.0 - covert[..., None])
        col = col * (1.0 - 0.45 * streak[..., None]) + dark * 0.45 * streak[..., None]
        col = col * (1.0 - 0.75 * bar[..., None]) + buff * 0.75 * bar[..., None]
        alb[:, :, :3] = np.clip(col * (0.78 + 0.22 * vane[..., None]), 0.02, 0.90)

    nrm = height_to_normal(height, strength=2.4)
    rgh_v = np.clip(0.76 - 0.14 * covert - 0.08 * vane, 0.54, 0.88)
    rgh = np.stack([rgh_v, rgh_v, rgh_v, np.ones_like(rgh_v)], axis=-1).astype(np.float32)
    mat = build_pbr_material(f"{sp}_wing_plumage", alb, nrm, rgh, rough_val=0.72, normal_str=0.80)
    mat.use_backface_culling = True
    return mat


def add_bird_wings(sp, obj, bones, by_name, dx, dz):
    wl_h = bones[by_name["wing_l"]]["head"]
    wl_t = bones[by_name["wing_l"]]["head"] + bones[by_name["wing_l"]]["tail"]
    wt_t = bones[by_name["wingtip_l"]]["head"] + bones[by_name["wingtip_l"]]["tail"]
    wing_mat = make_bird_wing_material(sp)
    wing_mat.use_backface_culling = False
    w_slot = len(obj.data.materials)
    obj.data.materials.append(wing_mat)

    bm = bmesh.new()
    bm.from_mesh(obj.data)
    uv_layer = bm.loops.layers.uv.verify()
    old_n = len(obj.data.vertices)
    wing_meta = []
    new_faces = []

    nu = 16
    prof_s = [0.0, 0.16, 0.42, 0.72, 1.0]
    for side in (1.0, -1.0):
        rings = []
        for iu in range(nu + 1):
            u = iu / float(nu)
            if u <= 0.42:
                k = u / 0.42
                cx_p = Vector((wl_h.x, max(0.004, wl_h.y), wl_h.z)).lerp(wl_t, k)
            else:
                k = (u - 0.42) / 0.58
                cx_p = wl_t.lerp(wt_t, k)
            y_pos = side * cx_p.y
            chord = dx * (0.14 * (1.0 - 0.10 * u) if u < 0.42 else 0.14 * 0.94 * (1.0 - ((u - 0.42) / 0.58) ** 1.35 * 0.72))
            z_base = cx_p.z + 0.006 * dx * math.sin(math.pi * u)
            thick_max = max(0.0016, (0.010 if u < 0.14 else 0.006) * dx * (1.0 - 0.62 * u))

            ring_verts = []
            sec_pts = []
            for s in prof_s:
                pz = z_base - s * chord * 0.88
                px = cx_p.x - s * chord * 0.25
                camber = 0.014 * dx * math.sin(math.pi * s) * (1.0 - 0.35 * u)
                half_t = thick_max * (math.sin(math.pi * (s ** 0.72)) + 0.18 * (1.0 - s))
                sec_pts.append((px, y_pos + side * (camber + half_t), pz, s))
            for s in reversed(prof_s[1:-1]):
                pz = z_base - s * chord * 0.88
                px = cx_p.x - s * chord * 0.25
                camber = 0.010 * dx * math.sin(math.pi * s) * (1.0 - 0.35 * u)
                half_t = thick_max * (math.sin(math.pi * (s ** 0.72)) + 0.18 * (1.0 - s))
                sec_pts.append((px, y_pos + side * (camber - half_t * 0.72), pz, s))
            for px, py, pz, s_uv in sec_pts:
                v = bm.verts.new((px, py, pz))
                wing_meta.append((side, u))
                ring_verts.append((v, u, s_uv))
            rings.append(ring_verts)

        m = len(rings[0])
        for iu in range(nu):
            r0 = rings[iu]
            r1 = rings[iu + 1]
            for j in range(m):
                jn = (j + 1) % m
                v00, u00, s00 = r0[j]
                v01, u01, s01 = r0[jn]
                v11, u11, s11 = r1[jn]
                v10, u10, s10 = r1[j]
                verts_f = (v00, v01, v11, v10) if side > 0 else (v00, v10, v11, v01)
                uvs_f = ((u00, s00), (u01, s01), (u11, s11), (u10, s10)) if side > 0 else ((u00, s00), (u10, s10), (u11, s11), (u01, s01))
                f = bm.faces.new(verts_f)
                f.material_index = w_slot
                f.smooth = True
                for lp, uv_c in zip(f.loops, uvs_f):
                    lp[uv_layer].uv = uv_c
                new_faces.append(f)

        for end_ring, flip in ((rings[0], side > 0), (rings[-1], side < 0)):
            vs_cap = [item[0] for item in (reversed(end_ring) if flip else end_ring)]
            f = bm.faces.new(vs_cap)
            f.material_index = w_slot
            f.smooth = True
            for lp in f.loops:
                lp[uv_layer].uv = (0.5, 0.5)
            new_faces.append(f)

    bmesh.ops.recalc_face_normals(bm, faces=new_faces)
    bm.to_mesh(obj.data)
    bm.free()

    vg_root = obj.vertex_groups["root"]
    vg_wl = obj.vertex_groups["wing_l"]
    vg_wtl = obj.vertex_groups["wingtip_l"]
    vg_wr = obj.vertex_groups["wing_r"]
    vg_wtr = obj.vertex_groups["wingtip_r"]
    for idx_off, (side, u) in enumerate(wing_meta):
        vi = old_n + idx_off
        vw_in = vg_wl if side > 0 else vg_wr
        vw_tip = vg_wtl if side > 0 else vg_wtr
        if u <= 0.22:
            w_r = max(0.0, 1.0 - u / 0.22)
            vg_root.add([vi], w_r, "REPLACE")
            vw_in.add([vi], 1.0 - w_r, "REPLACE")
        elif u <= 0.36:
            w_t = (u - 0.22) / 0.28 * 0.35
            vw_in.add([vi], 1.0 - w_t, "REPLACE")
            vw_tip.add([vi], w_t, "REPLACE")
        elif u < 0.62:
            t_w = 0.35 + (u - 0.36) / 0.26 * 0.55
            vw_in.add([vi], 1.0 - t_w, "REPLACE")
            vw_tip.add([vi], t_w, "REPLACE")
        else:
            vw_in.add([vi], 0.10, "REPLACE")
            vw_tip.add([vi], 0.90, "REPLACE")


SCULPTED_SPECIES = set()

def _smoothstep_scalar(e0, e1, x):
    t = max(0.0, min(1.0, (x - e0) / max(e1 - e0, 1e-6)))
    return t * t * (3.0 - 2.0 * t)

def _catmull_point(pts, t):
    n = len(pts)
    if n < 2:
        return pts[0].copy()
    f = max(0.0, min(1.0, t)) * (n - 1)
    i = min(int(f), n - 2)
    u = f - i
    p0 = pts[max(0, i - 1)]
    p1 = pts[i]
    p2 = pts[i + 1]
    p3 = pts[min(n - 1, i + 2)]
    u2 = u * u
    u3 = u2 * u
    return 0.5 * ((2.0 * p1) + (-p0 + p2) * u + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * u2 + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * u3)

def synthesize_coat_atlas(sp, sz=512):
    coat_cfg = SPECIES[sp]["coat"]
    c_coat = np.array(coat_cfg["coat"], dtype=np.float32) / 255.0
    c_back = np.array(coat_cfg["back"], dtype=np.float32) / 255.0
    c_under = np.array(coat_cfg["under"], dtype=np.float32) / 255.0
    c_throat = np.array(coat_cfg["throat"], dtype=np.float32) / 255.0
    c_muzzle = np.array(coat_cfg["muzzle"], dtype=np.float32) / 255.0
    c_dark = np.array(coat_cfg["dark"], dtype=np.float32) / 255.0
    c_tail = np.array(coat_cfg["tail"], dtype=np.float32) / 255.0
    c_band = np.array(coat_cfg["band"], dtype=np.float32) / 255.0
    c_tip = np.array(coat_cfg["tip"], dtype=np.float32) / 255.0
    c_nose = np.array(coat_cfg["nose"], dtype=np.float32) / 255.0

    seed = abs(hash(sp)) % 997
    hf, under_n, m1, guard, tick = fur_layers(sz, seed, stretch_u=28, stretch_v=148)
    u = np.linspace(0.0, 1.0, sz, dtype=np.float32)[None, :]
    v = np.linspace(0.0, 1.0, sz, dtype=np.float32)[:, None]

    alb = np.zeros((sz, sz, 4), dtype=np.float32)
    alb[:, :, 3] = 1.0

    u_body = np.clip((u - 0.02) / 0.44, 0.0, 1.0)
    v_body = np.clip((v - 0.02) / 0.44, 0.0, 1.0)
    d_dors = np.abs(u_body - 0.5) * 2.0
    col_body = c_coat[None, None, :] * (0.86 + 0.28 * hf[:, :, None])
    m_back = 1.0 - smoothstep(0.18, 0.52, d_dors)
    m_belly = smoothstep(0.66, 0.88, d_dors)
    col_body = col_body * (1.0 - m_back[:, :, None]) + c_back[None, None, :] * (0.84 + 0.30 * guard[:, :, None]) * m_back[:, :, None]
    belly_col = c_throat[None, None, :] * smoothstep(0.45, 0.78, v_body)[:, :, None] + c_under[None, None, :] * (1.0 - smoothstep(0.45, 0.78, v_body)[:, :, None])
    col_body = col_body * (1.0 - m_belly[:, :, None]) + belly_col * (0.92 + 0.14 * m1[:, :, None]) * m_belly[:, :, None]

    m_muz = smoothstep(0.76, 0.88, v_body) * (0.35 + 0.65 * smoothstep(0.15, 0.55, d_dors))
    col_body = col_body * (1.0 - m_muz[:, :, None]) + c_muzzle[None, None, :] * (0.90 + 0.16 * hf[:, :, None]) * m_muz[:, :, None]
    if sp in ("ringtail_possum", "brushtail_possum", "european_hedgehog"):
        eye_mask_l = np.exp(-((u_body - 0.68) * 14.0) ** 2 - ((v_body - 0.81) * 18.0) ** 2)
        eye_mask_r = np.exp(-((u_body - 0.32) * 14.0) ** 2 - ((v_body - 0.81) * 18.0) ** 2)
        em = np.clip(eye_mask_l + eye_mask_r, 0.0, 1.0)
        col_body = col_body * (1.0 - 0.72 * em[:, :, None]) + c_dark[None, None, :] * (0.72 * em[:, :, None])
    if sp == "fox_squirrel":
        tick_m = np.clip(tick - 0.45, 0.0, 0.55) * 1.4
        col_body = col_body * (1.0 - 0.30 * tick_m[:, :, None] * (1.0 - m_belly[:, :, None]))
    m_nose = smoothstep(0.94, 0.975, v_body) * (1.0 - smoothstep(0.46, 0.50, v))
    col_body = col_body * (1.0 - m_nose[:, :, None]) + c_nose[None, None, :] * m_nose[:, :, None]

    u_tail = np.clip((u - 0.02) / 0.44, 0.0, 1.0)
    v_tail = np.clip((v - 0.54) / 0.44, 0.0, 1.0)
    col_tail = c_tail[None, None, :] * (0.84 + 0.30 * hf[:, :, None])
    if sp == "raccoon":
        n_bands = 6.0
        ring_wave = 0.5 + 0.5 * np.sin(v_tail * math.pi * 2.0 * n_bands)
        m_band = smoothstep(0.32, 0.68, ring_wave) * smoothstep(0.04, 0.12, v_tail) * (1.0 - smoothstep(0.84, 0.92, v_tail))
        col_tail = col_tail * (1.0 - m_band[:, :, None]) + c_band[None, None, :] * (0.88 + 0.20 * guard[:, :, None]) * m_band[:, :, None]
        m_tip = smoothstep(0.86, 0.94, v_tail)
        col_tail = col_tail * (1.0 - m_tip[:, :, None]) + c_tip[None, None, :] * (0.90 + 0.16 * m1[:, :, None]) * m_tip[:, :, None]
    elif sp == "ringtail_possum":
        m_tip = smoothstep(0.50, 0.64, v_tail)
        col_base = np.array([0.11, 0.095, 0.085], dtype=np.float32)[None, None, :] * (0.86 + 0.26 * hf[:, :, None])
        col_tip = np.array([0.84, 0.80, 0.72], dtype=np.float32)[None, None, :] * (0.88 + 0.18 * m1[:, :, None])
        col_tail = col_base * (1.0 - m_tip[:, :, None]) + col_tip * m_tip[:, :, None]
    elif sp == "brushtail_possum":
        m_brush = smoothstep(0.06, 0.20, v_tail)
        col_tail = c_coat[None, None, :] * (0.84 + 0.24 * hf[:, :, None]) * (1.0 - m_brush[:, :, None]) + c_tail[None, None, :] * (0.82 + 0.28 * guard[:, :, None]) * m_brush[:, :, None]
    elif sp == "brown_rat":
        ring_rat = 0.90 + 0.10 * np.sin(v_tail * math.pi * 2.0 * 32.0)
        col_tail = c_tail[None, None, :] * ring_rat[:, :, None] * (0.94 + 0.12 * tick[:, :, None])
    elif sp in ("red_squirrel", "grey_squirrel", "fox_squirrel"):
        d_edge = np.abs(u_tail - 0.5) * 2.0
        frost_start = 0.72 if sp == "grey_squirrel" else 0.56
        frost_str = 0.42 if sp == "grey_squirrel" else 0.65
        frost = smoothstep(frost_start, 0.94, d_edge)
        col_tail = col_tail * (1.0 - frost_str * frost[:, :, None]) + c_tip[None, None, :] * (0.88 + 0.20 * m1[:, :, None]) * (frost_str * frost[:, :, None])

    u_ep = np.clip((u - 0.5) / 0.5, 0.0, 1.0)
    v_ep = np.clip(v / 0.5, 0.0, 1.0)
    inner_ear = np.array([min(1.0, c_nose[0] * 0.72 + 0.26), min(1.0, c_nose[1] * 0.55 + 0.16), min(1.0, c_nose[2] * 0.55 + 0.16)], dtype=np.float32)
    m_inner = (1.0 - smoothstep(0.35, 0.55, u_ep)) * (1.0 - smoothstep(0.35, 0.60, v_ep))
    m_paw = smoothstep(0.52, 0.58, u_ep)
    col_ep = c_coat[None, None, :] * (0.86 + 0.22 * hf[:, :, None])
    col_ep = col_ep * (1.0 - m_inner[:, :, None]) + inner_ear[None, None, :] * m_inner[:, :, None]
    col_ep = col_ep * (1.0 - m_paw[:, :, None]) + (c_dark[None, None, :] * 0.55 + c_muzzle[None, None, :] * 0.45) * (0.88 + 0.20 * tick[:, :, None]) * m_paw[:, :, None]

    v_q = np.clip((v - 0.5) / 0.5, 0.0, 1.0)
    if sp == "european_hedgehog":
        b1 = smoothstep(0.18, 0.28, v_q) * (1.0 - smoothstep(0.60, 0.70, v_q))
        b2 = smoothstep(0.86, 0.94, v_q)
        col_q = c_band[None, None, :] * (0.85 + 0.22 * tick[:, :, None])
        col_q = col_q * (1.0 - b1[:, :, None]) + c_tip[None, None, :] * b1[:, :, None]
        col_q = col_q * (1.0 - b2[:, :, None]) + (c_tip[None, None, :] * 0.95) * b2[:, :, None]
    else:
        col_q = col_tail

    m_left = u < 0.5
    m_bot = v < 0.5
    alb[:, :, :3] = np.where(
        m_left[:, :, None],
        np.where(m_bot[:, :, None], col_body, col_tail),
        np.where(m_bot[:, :, None], col_ep, col_q),
    )
    alb[:, :, :3] = np.clip(alb[:, :, :3], 0.015, 0.98)
    return alb

def _add_loft_tube(bm, uv_layer, centers, radii, tangents, n_seg, uv_fn, shape_fn=None, cap_start=True, cap_end=True):
    rings = []
    n_c = len(centers)
    prev_side = None
    for i in range(n_c):
        c = centers[i]
        t = tangents[i].normalized()
        if prev_side is None:
            ref = Vector((0.0, 1.0, 0.0)) if abs(t.y) < 0.85 else Vector((0.0, 0.0, 1.0))
            side = (ref - t * ref.dot(t)).normalized()
        else:
            cand = prev_side - t * prev_side.dot(t)
            if cand.length < 1e-4:
                ref = Vector((0.0, 1.0, 0.0)) if abs(t.y) < 0.85 else Vector((0.0, 0.0, 1.0))
                cand = ref - t * ref.dot(t)
            side = cand.normalized()
        prev_side = side
        up_l = side.cross(t).normalized()
        ry, rz = radii[i]
        s_frac = i / max(n_c - 1, 1)
        ring = []
        for j in range(n_seg):
            ang = 2.0 * math.pi * j / n_seg
            cs, sn = math.cos(ang), math.sin(ang)
            dy, dz = ry * cs, rz * sn
            if shape_fn is not None:
                dy, dz = shape_fn(ang, s_frac, dy, dz)
            v = bm.verts.new(c + side * dy + up_l * dz)
            ring.append((v, ang))
        rings.append((ring, s_frac))

    for i in range(n_c - 1):
        r0, s0 = rings[i]
        r1, s1 = rings[i + 1]
        for j in range(n_seg):
            jn = (j + 1) % n_seg
            v00, a0 = r0[j]
            v10, a1 = r0[jn]
            v11, _ = r1[jn]
            v01, _ = r1[j]
            f = bm.faces.new((v00, v01, v11, v10))
            f.smooth = True
            u00 = uv_fn(s0, a0)
            u10 = uv_fn(s0, a1)
            u11 = uv_fn(s1, a1)
            u01 = uv_fn(s1, a0)
            for lp, uv_c in zip(f.loops, (u00, u01, u11, u10)):
                lp[uv_layer].uv = uv_c

    if cap_start and len(rings) > 0:
        r0, s0 = rings[0]
        vc = bm.verts.new(centers[0] - tangents[0].normalized() * (0.35 * max(radii[0][0], radii[0][1], 0.002)))
        for j in range(n_seg):
            jn = (j + 1) % n_seg
            f = bm.faces.new((vc, r0[jn][0], r0[j][0]))
            f.smooth = True
            for lp in f.loops:
                lp[uv_layer].uv = uv_fn(s0, r0[j][1])
    if cap_end and len(rings) > 0:
        r1, s1 = rings[-1]
        vc = bm.verts.new(centers[-1] + tangents[-1].normalized() * (0.35 * max(radii[-1][0], radii[-1][1], 0.002)))
        for j in range(n_seg):
            jn = (j + 1) % n_seg
            f = bm.faces.new((r1[j][0], r1[jn][0], vc))
            f.smooth = True
            for lp in f.loops:
                lp[uv_layer].uv = uv_fn(s1, r1[j][1])
    return rings

def _compute_tangents(pts):
    n = len(pts)
    ts = []
    for i in range(n):
        if i == 0:
            d = pts[1] - pts[0]
        elif i == n - 1:
            d = pts[-1] - pts[-2]
        else:
            d = pts[i + 1] - pts[i - 1]
        ts.append(d.normalized() if d.length > 1e-6 else Vector((1.0, 0.0, 0.0)))
    return ts

def _add_quill_cone(bm, uv_layer, base_pt, axis_dir, length, base_r, uv_tile=(0.56, 0.94, 0.54, 0.96)):
    d = axis_dir.normalized()
    ref = Vector((0.0, 0.0, 1.0)) if abs(d.z) < 0.9 else Vector((1.0, 0.0, 0.0))
    ax1 = d.cross(ref).normalized()
    ax2 = d.cross(ax1).normalized()
    v_tip = bm.verts.new(base_pt + d * length)
    ring = []
    n_s = 5
    for k in range(n_s):
        ang = 2.0 * math.pi * k / n_s
        ring.append(bm.verts.new(base_pt + (ax1 * math.cos(ang) + ax2 * math.sin(ang)) * base_r))
    u0, u1, v0, v1 = uv_tile
    for k in range(n_s):
        kn = (k + 1) % n_s
        f = bm.faces.new((ring[k], ring[kn], v_tip))
        f.smooth = False
        lp0, lp1, lp2 = f.loops
        lp0[uv_layer].uv = (u0 + (k / n_s) * (u1 - u0), v0)
        lp1[uv_layer].uv = (u0 + ((k + 1) / n_s) * (u1 - u0), v0)
        lp2[uv_layer].uv = (0.5 * (u0 + u1), v1)

def graft_tail_onto_obj(obj, sp, cut_fn, tail_ctrl, rads_list, n_tr=18, with_tufts=False):
    tail_slot = len(obj.data.materials)
    bm = bmesh.new()
    bm.from_mesh(obj.data)
    uv_layer = bm.loops.layers.uv.verify()
    border_rgb = None
    to_del = [v for v in bm.verts if cut_fn(v.co)]
    cap_faces = []
    if to_del:
        bmesh.ops.delete(bm, geom=to_del, context="VERTS")
        bm.verts.ensure_lookup_table()
        seen_c = set()
        comps = []
        for sv in bm.verts:
            if sv in seen_c:
                continue
            comp = []
            stk = [sv]
            seen_c.add(sv)
            while stk:
                cv = stk.pop()
                comp.append(cv)
                for ce in cv.link_edges:
                    ov = ce.other_vert(cv)
                    if ov not in seen_c:
                        seen_c.add(ov)
                        stk.append(ov)
            comps.append(comp)
        if len(comps) > 1:
            comps.sort(key=len, reverse=True)
            stray = [v for comp in comps[1:] for v in comp]
            if stray:
                bmesh.ops.delete(bm, geom=stray, context="VERTS")
        bm.edges.ensure_lookup_table()
        b_edges = [e for e in bm.edges if e.is_boundary]
        if b_edges:
            pre_fill = set(bm.faces[:])
            b_verts = list({v for e in b_edges for v in e.verts})
            src_img = None
            if len(obj.data.materials) > 0 and obj.data.materials[0] and obj.data.materials[0].use_nodes:
                for nd in obj.data.materials[0].node_tree.nodes:
                    if nd.type == "TEX_IMAGE" and nd.image and nd.image.size[0] > 0:
                        src_img = nd.image
                        break
            if src_img is not None and b_verts:
                sw, sh = src_img.size[:]
                spx = np.array(src_img.pixels[:], dtype=np.float32).reshape((sh, sw, 4))[:, :, :3]
                cols = []
                for bv in b_verts:
                    for lp in bv.link_loops:
                        if lp.face in pre_fill:
                            uvc = lp[uv_layer].uv
                            iu = int(max(0, min(sw - 1, uvc.x * (sw - 1))))
                            iv = int(max(0, min(sh - 1, uvc.y * (sh - 1))))
                            cols.append(spx[iv, iu])
                            break
                if cols:
                    border_rgb = np.median(np.array(cols, dtype=np.float32), axis=0)
            pre_verts = set(bm.verts)
            bv_uvs = {}
            for bv in b_verts:
                for lp in bv.link_loops:
                    if lp.face in pre_fill:
                        bv_uvs[bv] = lp[uv_layer].uv.copy()
                        break
            ret_h = bmesh.ops.holes_fill(bm, edges=b_edges, sides=256)
            if ret_h and ret_h.get("faces"):
                bmesh.ops.poke(bm, faces=ret_h["faces"])
                cap_faces = [f for f in bm.faces if f not in pre_fill]
                cap_edges = list({
                    e for f in cap_faces for e in f.edges
                    if not (e.verts[0] in pre_verts and e.verts[1] in pre_verts)
                })
                if cap_edges:
                    bmesh.ops.subdivide_edges(bm, edges=cap_edges, cuts=3, use_grid_fill=False)
                b_verts = [v for v in b_verts if v.is_valid]
                cap_faces = [f for f in bm.faces if f not in pre_fill]
                b_set = {v for v in pre_verts if v.is_valid}
                cap_vs_all = list({v for f in cap_faces for v in f.verts})
                if b_verts:
                    b_ctr = sum((v.co for v in b_verts), Vector()) / len(b_verts)
                    b_rad = max((v.co - b_ctr).length for v in b_verts)
                    b_rad = max(b_rad, 0.02)
                    dome_depth = max(0.045, min(0.085, b_rad * 0.52))
                    for v in cap_vs_all:
                        if v not in b_set:
                            rel = min(1.0, (v.co - b_ctr).length / b_rad)
                            dome = max(0.0, 1.0 - rel * rel)
                            v.co.x -= dome_depth * dome
                smooth_verts = [v for v in cap_vs_all if v.is_valid and v not in b_set]
                if smooth_verts:
                    for _ in range(3):
                        bmesh.ops.smooth_vert(bm, verts=smooth_verts, factor=0.35, use_axis_x=True, use_axis_y=True, use_axis_z=True)
                bmesh.ops.triangulate(bm, faces=cap_faces)
                cap_faces = [f for f in bm.faces if f not in pre_fill]
                b_ctr = sum((v.co for v in b_verts), Vector()) / len(b_verts) if b_verts else Vector((0.0, 0.0, 0.15))
                b_rad = max(0.02, max((v.co - b_ctr).length for v in b_verts)) if b_verts else 0.08
                patch_uv = Vector((0.5, 0.5))
                valid_uvs = [(bv.co.z, buv) for bv, buv in bv_uvs.items() if bv.is_valid]
                if src_img is not None and valid_uvs:
                    sw, sh = src_img.size[:]
                    spx = np.array(src_img.pixels[:], dtype=np.float32).reshape((sh, sw, 4))[:, :, :3]
                    cands = []
                    for bz, buv in valid_uvs:
                        if bz > b_ctr.z - 0.15 * b_rad:
                            iu = int(max(0, min(sw - 1, buv.x * (sw - 1))))
                            iv = int(max(0, min(sh - 1, buv.y * (sh - 1))))
                            rgb = spx[iv, iu]
                            cands.append((rgb, buv))
                    if cands:
                        med = np.quantile(np.array([c[0] for c in cands], dtype=np.float32), 0.62, axis=0)
                        best_uv = min(cands, key=lambda c: float(np.sum((c[0] - med) ** 2)))[1]
                        patch_uv = best_uv.copy()
                elif valid_uvs:
                    patch_uv = valid_uvs[0][1].copy()
                for f in cap_faces:
                    f.smooth = True
                    f.material_index = 0
                    for lp in f.loops:
                        co = lp.vert.co
                        yr = max(-1.0, min(1.0, (co.y - b_ctr.y) / b_rad))
                        zr = max(-1.0, min(1.0, (co.z - b_ctr.z) / b_rad))
                        lp[uv_layer].uv = (
                            max(0.01, min(0.99, patch_uv.x + yr * 0.022)),
                            max(0.01, min(0.99, patch_uv.y + zr * 0.022)),
                        )

    t_pts = [_catmull_point(tail_ctrl, i / (n_tr - 1)) for i in range(n_tr)]
    t_rads = []
    for i in range(n_tr):
        u = i / (n_tr - 1)
        ry, rz = rads_list(u)
        flare = 1.0 + 0.32 * max(0.0, 1.0 - u / 0.18) ** 2
        t_rads.append((ry * flare, rz * flare))
    n_seg_t = 20 if with_tufts else 16
    old_faces = set(bm.faces[:])

    def tail_uv(s, ang):
        return (0.24 + 0.20 * math.cos(ang), 0.55 + 0.42 * s)

    def tail_shape(ang, s, dy, dz):
        env = math.sin(min(1.0, s * 1.05) * math.pi) ** 0.75
        tuft = 1.0 + (0.065 * math.cos(ang * 5.0 + s * 14.0) + 0.035 * math.sin(ang * 7.0 - s * 10.0)) * env
        plume_z = 1.0 + 0.16 * (abs(math.sin(ang)) ** 1.4) * env
        return dy * tuft * (0.90 if env > 0.1 else 1.0), dz * tuft * plume_z

    _add_loft_tube(bm, uv_layer, t_pts, t_rads, _compute_tangents(t_pts), n_seg_t, tail_uv, shape_fn=(tail_shape if with_tufts else None), cap_start=True, cap_end=True)

    new_tail_faces = [f for f in bm.faces if f not in old_faces]
    for f in new_tail_faces:
        f.material_index = tail_slot
        f.smooth = True

    bmesh.ops.recalc_face_normals(bm, faces=new_tail_faces + cap_faces)
    bm.to_mesh(obj.data)
    bm.free()

    tail_alb = synthesize_coat_atlas(sp, 1024)
    fine_t = fur_layers(1024, abs(hash(sp + "_tail")) % 1000, stretch_u=26, stretch_v=130)[0]
    if border_rgb is not None:
        vv_t = np.linspace(0.0, 1.0, 1024, dtype=np.float32)[:, None]
        blend_r = np.clip(1.0 - (vv_t - 0.55) / 0.14, 0.0, 1.0)
        fur_var = (0.86 + 0.28 * fine_t[:, :, None])
        base_col = np.clip(border_rgb[None, None, :] * fur_var, 0.02, 0.96)
        tail_alb[:, :, :3] = base_col * blend_r[:, :, None] + tail_alb[:, :, :3] * (1.0 - blend_r[:, :, None])
    lum_t = tail_alb[:, :, 0] * 0.299 + tail_alb[:, :, 1] * 0.587 + tail_alb[:, :, 2] * 0.114
    nrm_t = height_to_normal(np.clip(lum_t * 0.52 + fine_t * 0.48, 0.0, 1.0), strength=3.0)
    rgh_v = np.clip(0.84 - fine_t * 0.14, 0.56, 0.94)
    rgh_t = np.stack([rgh_v, rgh_v, rgh_v, np.ones_like(rgh_v)], axis=-1).astype(np.float32)
    tail_mat = build_pbr_material(f"{sp}_tail_fur", tail_alb, nrm_t, rgh_t, rough_val=0.82, normal_str=0.85)
    tail_mat.use_backface_culling = True
    obj.data.materials.append(tail_mat)
    return t_pts


def compute_quadruped_landmarks(vs, grafted_tail_pts, target_x):
    x0 = min(v.x for v in vs)
    x1 = max(v.x for v in vs)
    dx = max(x1 - x0, 0.05)
    z0 = min(v.z for v in vs)
    z1 = max(v.z for v in vs)
    dz = max(z1 - z0, 0.05)

    def avg_box(xa, xb, ya=-9.0, yb=9.0, za=-9.0, zb=9.0, fallback=None):
        pts = [v for v in vs if xa <= v.x <= xb and ya <= v.y <= yb and za <= v.z <= zb]
        if not pts:
            return fallback if fallback is not None else Vector(((xa + xb) * 0.5, 0.0, z0 + 0.5 * dz))
        return sum(pts, Vector()) / len(pts)

    snout_c = avg_box(x1 - 0.10 * dx, x1 + 0.01, za=z0 + 0.25 * dz, fallback=Vector((x1 - 0.04 * dx, 0.0, z0 + 0.65 * dz)))
    head_c = avg_box(x1 - 0.24 * dx, x1 - 0.08 * dx, za=z0 + 0.54 * dz, fallback=avg_box(x1 - 0.26 * dx, x1 - 0.08 * dx, za=z0 + 0.42 * dz, fallback=Vector((x1 - 0.17 * dx, snout_c.y, z0 + 0.72 * dz))))
    head_c.y = max(-0.007, min(0.007, head_c.y))
    snout_c.y = max(-0.007, min(0.007, snout_c.y))
    if head_c.x > snout_c.x - 0.04 * dx:
        head_c.x = snout_c.x - 0.05 * dx

    low_pts = [v for v in vs if v.z < z0 + 0.16 * dz]
    if len(low_pts) < 16:
        low_pts = [v for v in vs if v.z < z0 + 0.24 * dz]
    if low_pts:
        lx0 = min(v.x for v in low_pts)
        lx1 = max(v.x for v in low_pts)
        lx_mid = 0.5 * (lx0 + lx1)
        fore_low = [v for v in low_pts if v.x >= lx_mid]
        hind_low = [v for v in low_pts if v.x < lx_mid]
    else:
        lx_mid = head_c.x - 0.26 * dx
        fore_low = []
        hind_low = []
    fore_x = sum(v.x for v in fore_low) / len(fore_low) if fore_low else (head_c.x - 0.14 * dx)
    hind_x = sum(v.x for v in hind_low) / len(hind_low) if hind_low else (fore_x - 0.42 * dx)
    if hind_x > fore_x - 0.20 * dx:
        hind_x = fore_x - 0.30 * dx

    chest_c = avg_box(fore_x - 0.08 * dx, fore_x + 0.10 * dx, za=z0 + 0.30 * dz, zb=z0 + 0.85 * dz, fallback=Vector((fore_x, 0.0, z0 + 0.52 * dz)))
    rump_c = avg_box(hind_x - 0.08 * dx, hind_x + 0.10 * dx, za=z0 + 0.30 * dz, zb=z0 + 0.85 * dz, fallback=Vector((hind_x, 0.0, z0 + 0.52 * dz)))
    if chest_c.x > head_c.x - 0.06 * dx:
        chest_c.x = head_c.x - 0.08 * dx
    if rump_c.x > chest_c.x - 0.15 * dx:
        rump_c.x = chest_c.x - 0.20 * dx
    spine_c = avg_box(rump_c.x + 0.25 * (chest_c.x - rump_c.x), chest_c.x - 0.20 * (chest_c.x - rump_c.x), za=z0 + 0.35 * dz, zb=z0 + 0.90 * dz, fallback=rump_c.lerp(chest_c, 0.5))
    neck_c = avg_box(chest_c.x, head_c.x, za=z0 + 0.40 * dz, fallback=chest_c.lerp(head_c, 0.55))
    neck_c.x = max(chest_c.x + 0.02 * dx, min(head_c.x - 0.02 * dx, neck_c.x))
    neck_c.z = max(chest_c.z, min(head_c.z, neck_c.z))

    def largest_y_gap(pts):
        ys = sorted(v.y for v in pts if abs(v.y) < 0.14)
        if len(ys) < 12:
            return 0.0
        lo_i = max(2, len(ys) // 8)
        hi_i = min(len(ys) - 2, len(ys) - len(ys) // 8)
        best_g, best_m = 0.0, 0.0
        for ii in range(lo_i, hi_i):
            g = ys[ii + 1] - ys[ii]
            if g > best_g:
                best_g = g
                best_m = 0.5 * (ys[ii] + ys[ii + 1])
        if best_g > 0.004:
            return max(-0.075, min(0.075, best_m))
        return max(-0.075, min(0.075, 0.5 * (ys[0] + ys[-1])))

    fore_band_y = [v for v in vs if v.z < z0 + 0.28 * dz and v.x >= lx_mid]
    hind_band_y = [v for v in vs if v.z < z0 + 0.28 * dz and v.x < lx_mid and v.x >= lx_mid - 0.55 * dx]
    y_mid_f = largest_y_gap(fore_band_y if len(fore_band_y) >= 16 else fore_low)
    y_mid_h = largest_y_gap(hind_band_y if len(hind_band_y) >= 16 else hind_low)

    def paw_side(cx, sy, y_split):
        pts = [v for v in low_pts if abs(v.x - cx) < 0.16 * dx and ((v.y - y_split) * sy > 0.004)]
        if not pts:
            pts = [v for v in vs if v.z < z0 + 0.30 * dz and abs(v.x - cx) < 0.22 * dx and ((v.y - y_split) * sy > 0.004)]
        if pts:
            c = sum(pts, Vector()) / len(pts)
            c.y = y_split + sy * max(abs(c.y - y_split), 0.026 * dx)
            return c
        ys = [abs(v.y - y_split) for v in vs if abs(v.x - cx) < 0.14 * dx and v.z < z0 + 0.40 * dz]
        w = max(0.026 * dx, 0.45 * (max(ys) if ys else 0.08))
        return Vector((cx, y_split + sy * w, z0 + 0.02 * dz))

    fl_paw = paw_side(fore_x, 1.0, y_mid_f)
    fr_paw = paw_side(fore_x, -1.0, y_mid_f)
    hl_paw = paw_side(hind_x, 1.0, y_mid_h)
    hr_paw = paw_side(hind_x, -1.0, y_mid_h)

    ear_band = [v for v in vs if abs(v.x - head_c.x) < 0.18 * dx and v.z > head_c.z + 0.06 * dz]
    ey_l = [v for v in ear_band if v.y > head_c.y + 0.025 * dx]
    ey_r = [v for v in ear_band if v.y < head_c.y - 0.025 * dx]
    lat_ear = max(0.028, 0.06 * dx)
    ear_l_tip = max(ey_l, key=lambda v: v.z) if ey_l else (head_c + Vector((-0.02 * dx, lat_ear, 0.14 * dz)))
    ear_r_tip = max(ey_r, key=lambda v: v.z) if ey_r else (head_c + Vector((-0.02 * dx, -lat_ear, 0.14 * dz)))
    ear_l_tip.y = max(ear_l_tip.y, head_c.y + 0.04 * dx)
    ear_r_tip.y = min(ear_r_tip.y, head_c.y - 0.04 * dx)
    ear_l_base = Vector((head_c.x - 0.02 * dx, max(head_c.y + 0.03 * dx, 0.5 * (head_c.y + ear_l_tip.y)), head_c.z + 0.06 * dz))
    ear_r_base = Vector((head_c.x - 0.02 * dx, min(head_c.y - 0.03 * dx, 0.5 * (head_c.y + ear_r_tip.y)), head_c.z + 0.06 * dz))

    if grafted_tail_pts and len(grafted_tail_pts) >= 4:
        n_t = len(grafted_tail_pts)
        tail_root = grafted_tail_pts[0].copy()
        tail_mid = grafted_tail_pts[min(n_t - 1, max(1, n_t // 3))].copy()
        tail_low = grafted_tail_pts[min(n_t - 1, max(1, (2 * n_t) // 3))].copy()
        tail_tip = grafted_tail_pts[-1].copy()
    else:
        t_pts = sorted([v for v in vs if v.x < rump_c.x - 0.04 * dx and v.z > z0 + 0.22 * dz], key=lambda v: v.x, reverse=True)
        if len(t_pts) >= 12:
            n_t = len(t_pts)
            tail_root = sum(t_pts[:max(1, n_t // 6)], Vector()) / max(1, n_t // 6)
            tail_mid = sum(t_pts[n_t // 3:n_t // 2], Vector()) / max(1, n_t // 2 - n_t // 3)
            tail_low = sum(t_pts[(2 * n_t) // 3:(5 * n_t) // 6], Vector()) / max(1, (5 * n_t) // 6 - (2 * n_t) // 3)
            tail_tip = min(t_pts, key=lambda v: v.x)
        else:
            tail_root = rump_c + Vector((-0.06 * dx, 0.0, 0.02 * dz))
            tail_mid = tail_root + Vector((-0.09 * dx, 0.0, -0.02 * dz))
            tail_low = tail_root + Vector((-0.18 * dx, 0.0, -0.04 * dz))
            tail_tip = tail_root + Vector((-0.26 * dx, 0.0, -0.02 * dz))

    return {
        "rump_c": rump_c,
        "spine_c": spine_c,
        "chest_c": chest_c,
        "neck_c": neck_c,
        "head_c": head_c,
        "snout_c": snout_c,
        "ear_l_base": ear_l_base,
        "ear_l_tip": ear_l_tip,
        "ear_r_base": ear_r_base,
        "ear_r_tip": ear_r_tip,
        "fl_paw": fl_paw,
        "fr_paw": fr_paw,
        "hl_paw": hl_paw,
        "hr_paw": hr_paw,
        "tail_root": tail_root,
        "tail_mid": tail_mid,
        "tail_low": tail_low,
        "tail_tip": tail_tip,
        "ear_span_y": max(0.02, (ear_l_tip.y - ear_r_tip.y) * 0.5),
        "fore_y_split": y_mid_f,
        "hind_y_split": y_mid_h,
    }


def _sculpt_belly_arch(obj, x_min, x_max, y_half, z_floor, z_lift):
    for v in obj.data.vertices:
        if x_min < v.co.x < x_max and abs(v.co.y) < y_half and v.co.z < z_floor:
            tx = math.sin(math.pi * (v.co.x - x_min) / max(x_max - x_min, 1e-4))
            ty = 1.0 - (abs(v.co.y) / max(y_half, 1e-4)) ** 2
            tz = 1.0 - (v.co.z / max(z_floor, 1e-4))
            v.co.z += z_lift * tx * ty * tz


def _paint_region_rgb(obj, alb_rgba, weight_fn, target_rgb):
    uv_layer = obj.data.uv_layers.active.data if obj.data.uv_layers.active else None
    if uv_layer is None:
        return
    h, w, _ = alb_rgba.shape
    mask = np.zeros((h, w), dtype=np.float32)
    v_wt = [weight_fn(v.co) for v in obj.data.vertices]
    for poly in obj.data.polygons:
        ws = [v_wt[vi] for vi in poly.vertices]
        if min(ws) <= 0.05:
            continue
        pw = sum(ws) / len(ws)
        pts = [(uv_layer[li].uv[0] * (w - 1), uv_layer[li].uv[1] * (h - 1)) for li in poly.loop_indices]
        for ti in range(1, len(pts) - 1):
            ax, ay = pts[0]
            bx, by = pts[ti]
            cx, cy = pts[ti + 1]
            den = (by - cy) * (ax - cx) + (cx - bx) * (ay - cy)
            if abs(den) < 1e-6:
                continue
            u0 = max(0, int(math.floor(min(ax, bx, cx))))
            u1 = min(w - 1, int(math.ceil(max(ax, bx, cx))))
            v0 = max(0, int(math.floor(min(ay, by, cy))))
            v1 = min(h - 1, int(math.ceil(max(ay, by, cy))))
            if u1 < u0 or v1 < v0:
                continue
            gx = np.arange(u0, u1 + 1, dtype=np.float32)[None, :]
            gy = np.arange(v0, v1 + 1, dtype=np.float32)[:, None]
            l1 = ((by - cy) * (gx - cx) + (cx - bx) * (gy - cy)) / den
            l2 = ((cy - ay) * (gx - cx) + (ax - cx) * (gy - cy)) / den
            l3 = 1.0 - l1 - l2
            inside = (l1 >= -0.05) & (l2 >= -0.05) & (l3 >= -0.05)
            mask[v0:v1 + 1, u0:u1 + 1] = np.maximum(mask[v0:v1 + 1, u0:u1 + 1], inside.astype(np.float32) * pw)
    rgb = np.array(target_rgb, dtype=np.float32)[None, None, :]
    alb_rgba[:, :, :3] = alb_rgba[:, :, :3] * (1.0 - mask[:, :, None]) + rgb * mask[:, :, None]


def _add_hedgehog_quills(obj, by_name):
    bm = bmesh.new()
    bm.from_mesh(obj.data)
    uv_layer = bm.loops.layers.uv.verify()
    bvh = BVHTree.FromBMesh(bm)
    old_n = len(bm.verts)
    q_slot = len(obj.data.materials)
    q_alb = synthesize_coat_atlas("european_hedgehog", 512)
    vv_q = np.linspace(0.0, 1.0, 512, dtype=np.float32)[:, None]
    band_dark = np.exp(-((vv_q - 0.72) * 8.0) ** 2)
    q_alb[:, :, 0] = np.clip(q_alb[:, :, 0] * 0.52 * (1.0 - 0.55 * band_dark) + 0.48 * (1.0 - smoothstep(0.84, 0.96, vv_q)), 0.04, 0.85)
    q_alb[:, :, 1] = np.clip(q_alb[:, :, 1] * 0.46 * (1.0 - 0.55 * band_dark) + 0.42 * (1.0 - smoothstep(0.84, 0.96, vv_q)), 0.03, 0.78)
    q_alb[:, :, 2] = np.clip(q_alb[:, :, 2] * 0.38 * (1.0 - 0.55 * band_dark) + 0.32 * (1.0 - smoothstep(0.84, 0.96, vv_q)), 0.02, 0.68)
    lum_q = q_alb[:, :, 0] * 0.299 + q_alb[:, :, 1] * 0.587 + q_alb[:, :, 2] * 0.114
    nrm_q = height_to_normal(lum_q, strength=2.6)
    rgh_v = np.full_like(lum_q, 0.78)
    rgh_q = np.stack([rgh_v, rgh_v, rgh_v, np.ones_like(rgh_v)], axis=-1).astype(np.float32)
    mat_q = build_pbr_material("european_hedgehog_quills_fur", q_alb, nrm_q, rgh_q, rough_val=0.78, normal_str=0.65)
    mat_q.use_backface_culling = False
    obj.data.materials.append(mat_q)
    old_f = set(bm.faces[:])
    rng_q = np.random.default_rng(707)
    for ir in range(18):
        fx0 = -0.115 + (ir / 17.0) * 0.145
        for ic in range(19):
            fx = fx0 + float(rng_q.uniform(-0.0025, 0.0025))
            fy = -0.070 + (ic / 18.0) * 0.140 + float(rng_q.uniform(-0.0025, 0.0025))
            hit, hnorm, _, _ = bvh.ray_cast(Vector((fx, fy, 0.30)), Vector((0.0, 0.0, -1.0)), 0.35)
            if hit is not None and hit.z > 0.056:
                qdir = (hnorm * 0.38 + Vector((-0.82, fy * 4.2, 0.46 + float(rng_q.uniform(-0.08, 0.08))))).normalized()
                _add_quill_cone(bm, uv_layer, hit - hnorm * 0.004, qdir, float(rng_q.uniform(0.015, 0.023)), 0.0024)
    new_f = [f for f in bm.faces if f not in old_f]
    for f in new_f:
        f.material_index = q_slot
    bmesh.ops.recalc_face_normals(bm, faces=new_f)
    bm.to_mesh(obj.data)
    bm.free()
    new_n = len(obj.data.vertices)
    if new_n > old_n and "spine" in obj.vertex_groups:
        vgs = obj.vertex_groups
        for vi in range(old_n, new_n):
            px = obj.data.vertices[vi].co.x
            if px < -0.02:
                w_sp = max(0.20, min(0.80, (px + 0.09) / 0.08))
                vgs["root"].add([vi], 1.0 - w_sp, "REPLACE")
                vgs["spine"].add([vi], w_sp, "REPLACE")
            elif px > 0.01:
                w_ch = max(0.20, min(0.80, (px - 0.01) / 0.06))
                vgs["spine"].add([vi], 1.0 - w_ch, "REPLACE")
                vgs["chest"].add([vi], w_ch, "REPLACE")
            else:
                vgs["spine"].add([vi], 0.65, "REPLACE")
                vgs["root"].add([vi], 0.20, "REPLACE")
                vgs["chest"].add([vi], 0.15, "REPLACE")


def _add_hedgehog_paws(obj):
    bm = bmesh.new()
    bm.from_mesh(obj.data)
    uv_layer = bm.loops.layers.uv.verify()
    paw_coords = [
        (0.050, 0.041, 0.0),
        (0.050, -0.041, 0.0),
        (-0.046, 0.042, 0.0),
        (-0.046, -0.042, 0.0),
    ]
    p_faces = []
    for px, py, pz in paw_coords:
        pts = [
            Vector((px - 0.008, py * 0.90, pz + 0.072)),
            Vector((px - 0.004, py * 0.96, pz + 0.038)),
            Vector((px + 0.002, py, pz + 0.015)),
            Vector((px + 0.009, py, pz + 0.005)),
            Vector((px + 0.016, py, pz + 0.003)),
        ]
        rads = [(0.016, 0.016), (0.012, 0.012), (0.009, 0.008), (0.008, 0.005), (0.006, 0.003)]
        rings = _add_loft_tube(bm, uv_layer, pts, rads, _compute_tangents(pts), 12, lambda s, a: (0.78 + 0.14 * math.cos(a), 0.18 + 0.16 * s), cap_start=True, cap_end=True)
        for r, _ in rings:
            for v, _ in r:
                p_faces.extend(list(v.link_faces))
    for f in set(p_faces):
        f.material_index = 0
        f.smooth = True
    bmesh.ops.recalc_face_normals(bm, faces=list(set(p_faces)))
    bm.to_mesh(obj.data)
    bm.free()


def _recenter_head_y(vs, weight_fn, test_fn):
    hpts = [v.co for v in vs if test_fn(v.co)]
    if hpts:
        y_off = 0.5 * (min(p.y for p in hpts) + max(p.y for p in hpts))
        for v in vs:
            v.co.y -= y_off * weight_fn(v.co)


def untwist_head_mesh(sp, obj, from_exported=True):
    vs = obj.data.vertices
    if sp == "red_fox":
        piv = Vector((0.20, -0.02, 0.34))
        wfn = lambda co: _smoothstep_scalar(0.14, 0.28, co.x) * _smoothstep_scalar(0.24, 0.38, co.z)
        ang = 48.0 if from_exported else 44.0
        for v in vs:
            w = wfn(v.co)
            if w > 0.0:
                rm = Matrix.Rotation(math.radians(ang) * w, 3, "Z")
                np_v = rm @ (v.co - piv)
                v.co.x = piv.x + np_v.x
                v.co.y = piv.y + np_v.y
        _recenter_head_y(vs, wfn, lambda co: co.x > 0.34 and 0.42 < co.z < 0.52)
    elif sp == "cat":
        rm_body = Matrix.Rotation(math.radians(-14.0), 3, "Z")
        for v in vs:
            v.co = rm_body @ v.co
        piv = Vector((0.14, 0.02, 0.36))
        wfn = lambda co: _smoothstep_scalar(0.08, 0.20, co.x) * _smoothstep_scalar(0.28, 0.40, co.z)
        for v in vs:
            w = wfn(v.co)
            if w > 0.0:
                rm = Matrix.Rotation(math.radians(58.0) * w, 3, "Z")
                np_v = rm @ (v.co - piv)
                v.co.x = piv.x + np_v.x
                v.co.y = piv.y + np_v.y
        _recenter_head_y(vs, wfn, lambda co: co.x > 0.28 and 0.44 < co.z < 0.51)
    elif sp == "stone_marten":
        piv = Vector((0.14, -0.01, 0.18))
        wfn = lambda co: _smoothstep_scalar(0.10, 0.19, co.x) * _smoothstep_scalar(0.10, 0.16, co.z)
        ang = 66.0 if from_exported else 78.0
        for v in vs:
            w = wfn(v.co)
            if w > 0.0:
                rm = Matrix.Rotation(math.radians(ang) * w, 3, "Z")
                np_v = rm @ (v.co - piv)
                v.co.x = piv.x + np_v.x
                v.co.y = piv.y + np_v.y
        _recenter_head_y(vs, wfn, lambda co: co.x > 0.23 and co.z > 0.19)
    elif sp == "fox_squirrel":
        piv = Vector((0.08, -0.01, 0.11))
        wfn = lambda co: _smoothstep_scalar(0.05, 0.13, co.x) * _smoothstep_scalar(0.06, 0.11, co.z)
        for v in vs:
            w = wfn(v.co)
            if w > 0.0:
                rm = Matrix.Rotation(math.radians(16.0) * w, 3, "Z")
                np_v = rm @ (v.co - piv)
                v.co.x = piv.x + np_v.x
                v.co.y = piv.y + np_v.y
        _recenter_head_y(vs, wfn, lambda co: co.x > 0.14 and co.z > 0.11)
    elif sp in ("brushtail_possum", "ringtail_possum"):
        sc = 0.60 / 0.68 if sp == "ringtail_possum" else 1.0
        piv = Vector((0.18 * sc, 0.02 * sc, 0.12 * sc))
        wfn = lambda co: _smoothstep_scalar(0.14 * sc, 0.19 * sc, co.x) * max(_smoothstep_scalar(0.15 * sc, 0.18 * sc, co.x), _smoothstep_scalar(0.036 * sc, 0.062 * sc, co.z))
        for v in vs:
            w = wfn(v.co)
            if w > 0.0:
                rm = Matrix.Rotation(math.radians(-56.0) * w, 3, "Z")
                np_v = rm @ (v.co - piv)
                v.co.x = piv.x + np_v.x
                v.co.y = piv.y + np_v.y
        _recenter_head_y(vs, wfn, lambda co: co.x > 0.23 * sc and co.z > 0.06 * sc)
    elif sp == "feral_pigeon":
        piv = Vector((0.088, 0.024, 0.285))
        wfn = lambda co: _smoothstep_scalar(0.240, 0.268, co.z) * _smoothstep_scalar(0.02, 0.055, co.x)
        for v in vs:
            w = wfn(v.co)
            if w > 0.0:
                rm = Matrix.Rotation(math.radians(-100.0) * w, 3, "Z")
                np_v = rm @ (v.co - piv)
                v.co.x = piv.x + np_v.x
                v.co.y = piv.y + np_v.y
        _recenter_head_y(vs, wfn, lambda co: co.z > 0.275 and co.x > 0.06)


def _extract_embedded_coat_rgba(obj, sp):
    for mat in obj.data.materials:
        if not mat or not mat.use_nodes:
            continue
        mn = mat.name.lower()
        if any(k in mn for k in ("eye", "wing", "quill", "tail")):
            continue
        bsdf = next((n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED"), None)
        if bsdf and bsdf.inputs["Base Color"].is_linked:
            src_nd = bsdf.inputs["Base Color"].links[0].from_node
            if src_nd.type == "TEX_IMAGE" and src_nd.image:
                im = src_nd.image
                w, h = im.size[0], im.size[1]
                if w >= 64 and h >= 64:
                    arr = np.array(im.pixels[:], dtype=np.float32).reshape((h, w, 4))
                    arr[:, :, 3] = 1.0
                    return arr
    for im in bpy.data.images:
        nm = im.name.lower()
        if ("coat_albedo" in nm or "fur_albedo" in nm or sp in nm) and all(k not in nm for k in ("eye", "normal", "rough", "wing", "quill", "tail")):
            w, h = im.size[0], im.size[1]
            if w >= 64 and h >= 64:
                arr = np.array(im.pixels[:], dtype=np.float32).reshape((h, w, 4))
                arr[:, :, 3] = 1.0
                return arr
    return None


def _resize_rgba_bilinear(arr, target_sz):
    h, w, c = arr.shape
    if h == target_sz and w == target_sz:
        return arr
    if target_sz > h and target_sz % h == 0 and w == h:
        f = target_sz // h
        out = np.empty((target_sz, target_sz, c), dtype=np.float32)
        ys = np.linspace(0.0, h - 1.0, target_sz, dtype=np.float32)
        xs = np.linspace(0.0, w - 1.0, target_sz, dtype=np.float32)
        y0 = np.floor(ys).astype(np.int32)
        x0 = np.floor(xs).astype(np.int32)
        y1 = np.minimum(y0 + 1, h - 1)
        x1 = np.minimum(x0 + 1, w - 1)
        dy = (ys - y0)[:, None, None]
        dx = (xs - x0)[None, :, None]
        out[:] = (
            arr[y0[:, None], x0[None, :]] * (1.0 - dy) * (1.0 - dx)
            + arr[y0[:, None], x1[None, :]] * (1.0 - dy) * dx
            + arr[y1[:, None], x0[None, :]] * dy * (1.0 - dx)
            + arr[y1[:, None], x1[None, :]] * dy * dx
        )
        return out
    ys = np.linspace(0.0, h - 1.0, target_sz, dtype=np.float32)
    xs = np.linspace(0.0, w - 1.0, target_sz, dtype=np.float32)
    y0 = np.floor(ys).astype(np.int32)
    x0 = np.floor(xs).astype(np.int32)
    y1 = np.minimum(y0 + 1, h - 1)
    x1 = np.minimum(x0 + 1, w - 1)
    dy = (ys - y0)[:, None, None]
    dx = (xs - x0)[None, :, None]
    return (
        arr[y0[:, None], x0[None, :]] * (1.0 - dy) * (1.0 - dx)
        + arr[y0[:, None], x1[None, :]] * (1.0 - dy) * dx
        + arr[y1[:, None], x0[None, :]] * dy * (1.0 - dx)
        + arr[y1[:, None], x1[None, :]] * dy * dx
    ).astype(np.float32)


def _strip_exported_attachments(obj, strip_tail=False):
    strip_idxs = set()
    for i, m in enumerate(obj.data.materials):
        if not m:
            continue
        mn = m.name.lower()
        if any(k in mn for k in ("_eye", "_wing", "_quill")):
            strip_idxs.add(i)
        elif strip_tail and "_tail" in mn:
            strip_idxs.add(i)
    if not strip_idxs:
        return
    bm = bmesh.new()
    bm.from_mesh(obj.data)
    del_fs = [f for f in bm.faces if f.material_index in strip_idxs]
    if del_fs:
        bmesh.ops.delete(bm, geom=del_fs, context="FACES")
    loose_vs = [v for v in bm.verts if not v.link_faces]
    if loose_vs:
        bmesh.ops.delete(bm, geom=loose_vs, context="VERTS")
    for f in bm.faces:
        f.material_index = 0
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces[:])
    bm.to_mesh(obj.data)
    bm.free()


def _keep_largest_component(obj):
    bm = bmesh.new()
    bm.from_mesh(obj.data)
    bm.verts.ensure_lookup_table()
    visited = set()
    comps = []
    for v in bm.verts:
        if v.index in visited:
            continue
        stack = [v]
        comp = []
        visited.add(v.index)
        while stack:
            cur = stack.pop()
            comp.append(cur)
            for e in cur.link_edges:
                nb = e.other_vert(cur)
                if nb.index not in visited:
                    visited.add(nb.index)
                    stack.append(nb)
        comps.append(comp)
    if len(comps) > 1:
        comps.sort(key=len, reverse=True)
        del_vs = [v for c in comps[1:] if len(c) < 80 for v in c]
        if del_vs:
            bmesh.ops.delete(bm, geom=del_vs, context="VERTS")
    bm.to_mesh(obj.data)
    bm.free()


def _assign_mouth_weights(obj, mouth_c, snout_c, by_name):
    if "mouth" not in obj.vertex_groups:
        obj.vertex_groups.new(name="mouth")
    vg_m = obj.vertex_groups["mouth"]
    jaw_pts = [
        v for v in obj.data.vertices
        if v.co.x > mouth_c.x - 0.030 and v.co.z <= snout_c.z + 0.015
    ]
    jaw_pts.sort(key=lambda v: (v.co - mouth_c).length)
    sel = jaw_pts[:min(24, len(jaw_pts))]
    if not sel:
        sel = sorted(obj.data.vertices, key=lambda v: (v.co - mouth_c).length)[:16]
    m_idx = vg_m.index
    for v in sel:
        d = (v.co - mouth_c).length
        wm = max(0.56, min(0.74, 0.78 - d * 3.0))
        scale_other = 1.0 - wm
        for g in v.groups:
            if g.group != m_idx:
                g.weight *= scale_other
        vg_m.add([v.index], wm, "REPLACE")


def rig_species(sp):
    yaw_deg, pitch_deg, custom_src, target_x = TRANSFORMS[sp]
    spec = SPECIES[sp]
    tpl = spec["template"]

    bpy.ops.wm.read_factory_settings(use_empty=True)
    sculpted_alb = None
    sculpted_lm = None
    grafted_tail_pts = None
    flipped = 0
    regraft_species = ("brushtail_possum", "fox_squirrel", "ringtail_possum", "striped_skunk", "grey_squirrel", "stone_marten")

    raw_src = custom_src if custom_src else os.path.join(os.path.join(SRC_DIR, "hy3d_painted"), f"{sp}.glb")
    out_glb = os.path.join(OUT_DIR, f"{sp}.glb")
    from_exported_glb = not os.path.exists(raw_src)
    src = out_glb if from_exported_glb else raw_src

    bpy.ops.import_scene.gltf(filepath=src)
    for act in list(bpy.data.actions):
        bpy.data.actions.remove(act)
    meshes = [o for o in bpy.context.scene.objects if o.type == "MESH" and len(o.data.vertices) > 50]
    obj = max(meshes, key=lambda o: len(o.data.vertices))
    for o in list(bpy.context.scene.objects):
        if o != obj:
            bpy.data.objects.remove(o, do_unlink=True)
    if obj.animation_data:
        obj.animation_data_clear()
    bpy.context.view_layer.objects.active = obj
    obj.parent = None
    bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)

    exported_coat_rgba = None
    if from_exported_glb:
        exported_coat_rgba = _extract_embedded_coat_rgba(obj, sp)
        _strip_exported_attachments(obj, strip_tail=(sp in regraft_species))
        bm_weld = bmesh.new()
        bm_weld.from_mesh(obj.data)
        bmesh.ops.remove_doubles(bm_weld, verts=bm_weld.verts[:], dist=1e-4)
        bm_weld.to_mesh(obj.data)
        bm_weld.free()
        _keep_largest_component(obj)

    if not from_exported_glb:
        rot_m = Euler((0.0, math.radians(pitch_deg), math.radians(yaw_deg)), "XYZ").to_matrix()
        for v in obj.data.vertices:
            v.co = rot_m @ v.co

        mn_x = min(v.co.x for v in obj.data.vertices)
        mx_x = max(v.co.x for v in obj.data.vertices)
        mn_z = min(v.co.z for v in obj.data.vertices)
        raw_len = max(mx_x - mn_x, 0.1)
        scale_f = target_x / raw_len

        mid_band = [v.co.y for v in obj.data.vertices if mn_x + 0.25 * raw_len <= v.co.x <= mn_x + 0.75 * raw_len]
        cy = sum(mid_band) / max(len(mid_band), 1)
        mid_x = 0.5 * (mn_x + mx_x)
        for v in obj.data.vertices:
            v.co.x = (v.co.x - mid_x) * scale_f
            v.co.y = (v.co.y - cy) * scale_f
            v.co.z = (v.co.z - mn_z) * scale_f

        if sp in ("red_fox", "stone_marten", "raccoon", "virginia_opossum"):
            dz_tmp = max(v.co.z for v in obj.data.vertices)
            low_ys = [v.co.y for v in obj.data.vertices if v.co.z < 0.22 * dz_tmp and -0.42 * target_x <= v.co.x <= 0.42 * target_x]
            if low_ys:
                cy2 = 0.5 * (min(low_ys) + max(low_ys))
                for v in obj.data.vertices:
                    v.co.y -= cy2

    bm_pre = bmesh.new()
    bm_pre.from_mesh(obj.data)
    bmesh.ops.remove_doubles(bm_pre, verts=bm_pre.verts[:], dist=1e-4)
    bmesh.ops.recalc_face_normals(bm_pre, faces=bm_pre.faces[:])
    for f in bm_pre.faces:
        f.smooth = True
    bm_pre.to_mesh(obj.data)
    bm_pre.free()

    if not from_exported_glb:
        if sp == "red_fox":
            piv = Vector((0.18, 0.0, 0.0))
            for v in obj.data.vertices:
                tx = max(0.0, min(1.0, (v.co.x - 0.14) / 0.14))
                tz = max(0.0, min(1.0, (v.co.z - 0.24) / 0.12))
                t_h = (tx * tx * (3.0 - 2.0 * tx)) * (tz * tz * (3.0 - 2.0 * tz))
                if t_h > 0.0:
                    rm = Matrix.Rotation(math.radians(34.0) * t_h, 3, "Z")
                    np_v = rm @ (v.co - piv)
                    v.co.x = piv.x + np_v.x
                    v.co.y = piv.y + np_v.y
            for v in obj.data.vertices:
                if v.co.z > 0.40 and 0.00 < v.co.x < 0.24 and abs(v.co.y) > 0.045:
                    te = max(0.0, min(1.0, (v.co.z - 0.40) / 0.09))
                    sg = 1.0 if v.co.y > 0 else -1.0
                    v.co.y -= sg * 0.018 * te
            bm_rf = bmesh.new()
            bm_rf.from_mesh(obj.data)
            sh_vs = [v for v in bm_rf.verts if 0.08 < v.co.x < 0.24 and 0.18 < v.co.z < 0.42 and v.co.y > 0.02]
            if sh_vs:
                bmesh.ops.smooth_vert(bm_rf, verts=sh_vs, factor=0.45, use_axis_x=True, use_axis_y=True, use_axis_z=True)
            bm_rf.to_mesh(obj.data)
            bm_rf.free()
        elif sp == "brown_rat":
            bm_br = bmesh.new()
            bm_br.from_mesh(obj.data)
            rd_br = [v for v in bm_br.verts if -0.14 < v.co.x < 0.08 and abs(v.co.y) < 0.036 and v.co.z > 0.075]
            if rd_br:
                for _ in range(3):
                    bmesh.ops.smooth_vert(bm_br, verts=rd_br, factor=0.50, use_axis_x=False, use_axis_y=True, use_axis_z=True)
            for v in bm_br.verts:
                if 0.11 < v.co.x < 0.19 and v.co.y < -0.006 and v.co.z < 0.085:
                    tf = max(0.0, min(1.0, (0.085 - v.co.z) / 0.050))
                    v.co.z = max(0.0, v.co.z - 0.036 * tf)
                elif 0.11 < v.co.x < 0.19 and v.co.y > 0.006 and v.co.z < 0.048:
                    tf = max(0.0, min(1.0, (0.048 - v.co.z) / 0.040))
                    v.co.z = max(0.0, v.co.z - 0.012 * tf)
                elif -0.02 < v.co.x < 0.08 and abs(v.co.y) > 0.010 and v.co.z < 0.045:
                    tf = max(0.0, min(1.0, (0.045 - v.co.z) / 0.038))
                    v.co.z = max(0.0, v.co.z - 0.010 * tf)
            bm_br.to_mesh(obj.data)
            bm_br.free()
        elif sp == "red_squirrel":
            for v in obj.data.vertices:
                if v.co.z > 0.150 and abs(v.co.y) < 0.055 and v.co.x > 0.055:
                    te = max(0.0, min(1.0, (v.co.z - 0.150) / 0.055))
                    ec = 0.024 if v.co.y >= 0.0 else -0.024
                    v.co.y = ec + (v.co.y - ec) * (1.0 - 0.78 * te)
                    v.co.x = 0.082 + (v.co.x - 0.082) * (1.0 - 0.65 * te)
                    v.co.z = 0.150 + (v.co.z - 0.150) * 0.72
            bm_rs = bmesh.new()
            bm_rs.from_mesh(obj.data)
            sn_rs = [v for v in bm_rs.verts if v.co.x > 0.125 and v.co.z < 0.148]
            if sn_rs:
                for _ in range(3):
                    bmesh.ops.smooth_vert(bm_rs, verts=sn_rs, factor=0.42, use_axis_x=True, use_axis_y=True, use_axis_z=True)
            bm_rs.to_mesh(obj.data)
            bm_rs.free()
        elif sp == "raccoon":
            for v in obj.data.vertices:
                v.co.x *= 1.08
                if -0.14 < v.co.x < 0.08 and v.co.z > 0.24:
                    th = max(0.0, min(1.0, (v.co.z - 0.24) / 0.18))
                    tx_h = 1.0 - min(1.0, abs(v.co.x + 0.03) / 0.13)
                    v.co.z -= 0.040 * th * tx_h
                if v.co.x > 0.10:
                    tl = max(0.0, min(1.0, (v.co.x - 0.10) / 0.16))
                    v.co.z += 0.020 * tl * tl * (3.0 - 2.0 * tl)
                if v.co.x < -0.28:
                    tt = max(0.0, min(1.0, (-0.28 - v.co.x) / 0.09))
                    v.co.z += 0.035 * tt * tt
        elif sp == "stone_marten":
            for v in obj.data.vertices:
                if v.co.x < -0.26:
                    tt = max(0.0, min(1.0, (-0.26 - v.co.x) / 0.07))
                    v.co.z += 0.030 * tt * tt

    if sp == "european_hedgehog":
        if not from_exported_glb:
            for v in obj.data.vertices:
                if v.co.x > 0.03:
                    ts = max(0.0, min(1.0, (v.co.x - 0.03) / 0.11))
                    ts = ts * ts * (3.0 - 2.0 * ts)
                    v.co.y *= (1.0 - 0.56 * ts)
                    v.co.z = v.co.z * (1.0 - 0.58 * ts) + (0.044 + 0.010 * math.sin(math.pi * ts)) * (0.58 * ts)
                    v.co.x += 0.020 * ts
                elif v.co.x < -0.06:
                    tr = max(0.0, min(1.0, (-0.06 - v.co.x) / 0.08))
                    tr = tr * tr * (3.0 - 2.0 * tr)
                    v.co.y *= (1.0 - 0.36 * tr)
                    v.co.z = v.co.z * (1.0 - 0.28 * tr) + 0.055 * (0.28 * tr)
            _sculpt_belly_arch(obj, -0.082, 0.068, 0.105, 0.044, 0.028)
            _add_hedgehog_paws(obj)
        bm_eh = bmesh.new()
        bm_eh.from_mesh(obj.data)
        fh_vs = [v for v in bm_eh.verts if v.co.x > 0.045 and abs(v.co.y) < 0.040 and 0.035 < v.co.z < 0.145]
        if fh_vs:
            for _ in range(4):
                bmesh.ops.smooth_vert(bm_eh, verts=fh_vs, factor=0.45, use_axis_x=True, use_axis_y=True, use_axis_z=True)
        bm_eh.to_mesh(obj.data)
        bm_eh.free()
    elif sp == "virginia_opossum":
        bm_op = bmesh.new()
        bm_op.from_mesh(obj.data)
        if not from_exported_glb:
            sn_vs = [v for v in bm_op.verts if v.co.x > 0.308 and v.co.z > 0.070 and v.co.y > 0.004]
            if sn_vs:
                for _ in range(3):
                    bmesh.ops.smooth_vert(bm_op, verts=sn_vs, factor=0.45, use_axis_x=True, use_axis_y=True, use_axis_z=True)
            for v in bm_op.verts:
                if 0.12 < v.co.x < 0.30 and v.co.y < -0.018 and v.co.z < 0.088:
                    tf = max(0.0, min(1.0, (0.088 - v.co.z) / 0.052))
                    v.co.z = max(0.0, v.co.z - 0.036 * tf)
        for v in bm_op.verts:
            if 0.05 < v.co.x < 0.23 and abs(v.co.y) < 0.016 and v.co.z < 0.046:
                tk = max(0.0, min(1.0, (0.046 - v.co.z) / 0.046))
                v.co.z += 0.040 * tk
        sp_vs = [v for v in bm_op.verts if 0.05 < v.co.x < 0.24 and abs(v.co.y) < 0.025 and v.co.z < 0.068]
        if sp_vs:
            for _ in range(3):
                bmesh.ops.smooth_vert(bm_op, verts=sp_vs, factor=0.48, use_axis_x=True, use_axis_y=True, use_axis_z=True)
        bm_op.to_mesh(obj.data)
        bm_op.free()
    elif sp == "stone_marten":
        for v in obj.data.vertices:
            if 0.04 < v.co.x < 0.22 and v.co.y > 0.012 and v.co.z < 0.095:
                tf = max(0.0, min(1.0, (0.095 - v.co.z) / 0.060))
                v.co.z = max(0.0, v.co.z - 0.038 * tf)
            elif -0.34 < v.co.x < -0.13 and v.co.y > 0.010 and v.co.z < 0.085:
                tf = max(0.0, min(1.0, (0.085 - v.co.z) / 0.062))
                v.co.z = max(0.0, v.co.z - 0.026 * tf)
    elif sp == "brown_rat":
        for v in obj.data.vertices:
            if 0.09 < v.co.x < 0.19 and abs(v.co.y) > 0.008 and v.co.z < 0.055:
                tf = max(0.0, min(1.0, (0.055 - v.co.z) / 0.045))
                v.co.z = max(0.0, v.co.z - 0.012 * tf)
    elif sp == "cat":
        kd_cat = kdtree.KDTree(len(obj.data.vertices))
        for i, v in enumerate(obj.data.vertices):
            kd_cat.insert(v.co, i)
        kd_cat.balance()
        new_cos = {}
        for i, v in enumerate(obj.data.vertices):
            if v.co.x > 0.12 and v.co.z > 0.34 and abs(v.co.y) > 0.006:
                m_co, _, _ = kd_cat.find(Vector((v.co.x, -v.co.y, v.co.z)))
                sym = Vector((m_co.x, -m_co.y, m_co.z))
                blend = 0.68 if v.co.y > 0.0 else 0.32
                new_cos[i] = v.co.lerp(sym, blend)
        for i, nc in new_cos.items():
            obj.data.vertices[i].co = nc
        bm_cat = bmesh.new()
        bm_cat.from_mesh(obj.data)
        fc_vs = [v for v in bm_cat.verts if v.co.x > 0.13 and v.co.z > 0.36]
        if fc_vs:
            for _ in range(2):
                bmesh.ops.smooth_vert(bm_cat, verts=fc_vs, factor=0.36, use_axis_x=True, use_axis_y=True, use_axis_z=True)
        bm_cat.to_mesh(obj.data)
        bm_cat.free()

    if not from_exported_glb:
        untwist_head_mesh(sp, obj, from_exported=False)

    bm = bmesh.new()
    bm.from_mesh(obj.data)
    bmesh.ops.remove_doubles(bm, verts=bm.verts[:], dist=1e-4)
    b_ed = [e for e in bm.edges if e.is_boundary]
    if b_ed:
        ret_b = bmesh.ops.holes_fill(bm, edges=b_ed, sides=256)
        if ret_b and ret_b.get("faces"):
            bmesh.ops.triangulate(bm, faces=ret_b["faces"])
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces[:])
    for f in bm.faces:
        f.smooth = True
    bm.to_mesh(obj.data)
    bm.free()

    if sp == "dog":
        sn_ys = sorted(v.co.y for v in obj.data.vertices if v.co.x > 0.34)
        if sn_ys:
            sn_ym = sn_ys[len(sn_ys) // 2]
            if abs(sn_ym) > 0.008:
                for v in obj.data.vertices:
                    v.co.y -= sn_ym

    if sp in ("brushtail_possum", "ringtail_possum"):
        sc_p = 0.60 / 0.68 if sp == "ringtail_possum" else 1.0
        sn_ys = sorted(v.co.y for v in obj.data.vertices if v.co.x > 0.28 * sc_p)
        if sn_ys:
            sn_ym = sn_ys[len(sn_ys) // 2]
            if abs(sn_ym) > 0.005:
                ang_fix = math.atan2(-sn_ym, 0.11 * sc_p)
                piv_bp = Vector((0.20 * sc_p, 0.0, 0.14 * sc_p))
                for v in obj.data.vertices:
                    if v.co.x > 0.20 * sc_p:
                        w_f = _smoothstep_scalar(0.20 * sc_p, 0.30 * sc_p, v.co.x)
                        rm_f = Matrix.Rotation(ang_fix * w_f, 3, "Z")
                        np_f = rm_f @ (v.co - piv_bp)
                        v.co.x = piv_bp.x + np_f.x
                        v.co.y = piv_bp.y + np_f.y

    if sp == "brushtail_possum":
        bm_bp = bmesh.new()
        bm_bp.from_mesh(obj.data)
        rd_vs = [v for v in bm_bp.verts if -0.14 < v.co.x < 0.08 and abs(v.co.y) < 0.042 and v.co.z > 0.135]
        if rd_vs:
            for _ in range(3):
                bmesh.ops.smooth_vert(bm_bp, verts=rd_vs, factor=0.55, use_axis_x=False, use_axis_y=True, use_axis_z=True)
        bm_bp.to_mesh(obj.data)
        bm_bp.free()
        t_ctrl = [
            Vector((-0.020, 0.0, 0.092)),
            Vector((-0.115, 0.0, 0.090)),
            Vector((-0.225, 0.0, 0.118)),
            Vector((-0.335, 0.0, 0.168)),
        ]
        grafted_tail_pts = graft_tail_onto_obj(
            obj, sp,
            lambda co: co.x < -0.105,
            t_ctrl,
            lambda u: (0.024 * (0.76 + 0.34 * math.sin(math.pi * min(1.0, u * 0.88 + 0.08))) * (1.0 - 0.54 * max(0.0, u - 0.78) / 0.22), 0.028 * (0.76 + 0.34 * math.sin(math.pi * min(1.0, u * 0.88 + 0.08))) * (1.0 - 0.54 * max(0.0, u - 0.78) / 0.22)),
            n_tr=24,
            with_tufts=True,
        )
    elif sp == "grey_squirrel":
        _sculpt_belly_arch(obj, -0.085, 0.045, 0.042, 0.048, 0.026)
        t_ctrl = [
            Vector((-0.068, 0.0, 0.088)),
            Vector((-0.145, 0.0, 0.128)),
            Vector((-0.195, 0.0, 0.228)),
            Vector((-0.155, 0.0, 0.320)),
            Vector((-0.085, 0.0, 0.352)),
        ]
        grafted_tail_pts = graft_tail_onto_obj(
            obj, sp,
            lambda co: (co.x < -0.095 and co.z > 0.048) or (co.x < -0.055 and co.z > 0.075),
            t_ctrl,
            lambda u: (0.036 * (0.56 + 0.62 * math.sin(math.pi * min(1.0, u * 0.90 + 0.06))) * (1.0 - 0.58 * max(0.0, u - 0.84) / 0.16), 0.050 * (0.56 + 0.62 * math.sin(math.pi * min(1.0, u * 0.90 + 0.06))) * (1.0 - 0.58 * max(0.0, u - 0.84) / 0.16)),
            n_tr=26,
            with_tufts=True,
        )
    elif sp == "fox_squirrel":
        t_ctrl = [
            Vector((-0.052, 0.0, 0.084)),
            Vector((-0.165, 0.0, 0.122)),
            Vector((-0.220, 0.0, 0.218)),
            Vector((-0.165, 0.0, 0.285)),
            Vector((-0.095, 0.0, 0.296)),
        ]
        grafted_tail_pts = graft_tail_onto_obj(
            obj, sp,
            lambda co: (co.x < -0.105) or (co.x < -0.052 and co.z > 0.060) or (co.x < -0.055 and abs(co.y) < 0.018 and co.z < 0.072),
            t_ctrl,
            lambda u: (0.038 * (0.54 + 0.64 * math.sin(math.pi * min(1.0, u * 0.90 + 0.06))) * (1.0 - 0.62 * max(0.0, u - 0.84) / 0.16), 0.054 * (0.54 + 0.64 * math.sin(math.pi * min(1.0, u * 0.90 + 0.06))) * (1.0 - 0.62 * max(0.0, u - 0.84) / 0.16)),
            n_tr=24,
            with_tufts=True,
        )
    elif sp == "striped_skunk":
        _sculpt_belly_arch(obj, -0.115, 0.085, 0.042, 0.060, 0.048)
        for v in obj.data.vertices:
            if v.co.x > 0.04:
                ts_k = max(0.0, min(1.0, (v.co.x - 0.04) / 0.20))
                v.co.z += 0.028 * ts_k * ts_k * (3.0 - 2.0 * ts_k)
            if v.co.z < 0.078 and -0.16 < v.co.x < 0.18 and abs(v.co.y) > 0.006:
                tk_l = max(0.0, min(1.0, (0.078 - v.co.z) / 0.065))
                lcx = 0.095 if v.co.x > -0.02 else -0.095
                lcy = 0.028 if v.co.y > 0.0 else -0.028
                dx_l = v.co.x - lcx
                dy_l = v.co.y - lcy
                rad_l = math.hypot(dx_l, dy_l)
                if 1e-4 < rad_l < 0.032:
                    push = 1.0 + 0.42 * tk_l
                    v.co.x = lcx + dx_l * push
                    v.co.y = lcy + dy_l * push
        t_ctrl = [
            Vector((-0.090, 0.0, 0.114)),
            Vector((-0.185, 0.0, 0.172)),
            Vector((-0.275, 0.0, 0.258)),
            Vector((-0.240, 0.0, 0.348)),
        ]
        grafted_tail_pts = graft_tail_onto_obj(
            obj, sp,
            lambda co: co.x < -0.155 and co.z > 0.065,
            t_ctrl,
            lambda u: (0.052 * (0.68 + 0.56 * math.sin(math.pi * min(1.0, u * 0.88 + 0.08))) * (1.0 - 0.58 * max(0.0, u - 0.82) / 0.18), 0.066 * (0.68 + 0.56 * math.sin(math.pi * min(1.0, u * 0.88 + 0.08))) * (1.0 - 0.58 * max(0.0, u - 0.82) / 0.18)),
            n_tr=24,
            with_tufts=True,
        )
        t_mat = obj.data.materials[-1]
        for nd in t_mat.node_tree.nodes:
            if nd.type == "TEX_IMAGE" and nd.image and "albedo" in nd.image.name.lower():
                tw, th = nd.image.size[:]
                tpx = np.array(nd.image.pixels[:], dtype=np.float32).reshape((th, tw, 4))
                uu = np.linspace(0.0, 1.0, tw)[None, :]
                vv = np.linspace(0.0, 1.0, th)[:, None]
                hf_s = fur_layers(max(tw, th), 515, stretch_u=28, stretch_v=140)[0][:th, :tw]
                s_len = np.clip((vv - 0.55) / 0.43, 0.0, 1.0)
                ang_off = np.abs(uu - 0.24) / 0.20
                lat_stripe = np.exp(-((ang_off - 0.34) / 0.18) ** 2) * np.clip(s_len * 2.2, 0.0, 1.0)
                tip_w = np.clip((s_len - 0.78) / 0.18, 0.0, 1.0)
                strands = np.clip(np.maximum(lat_stripe, tip_w * 0.75) * (0.45 + 0.75 * hf_s) - 0.18, 0.0, 1.0)
                tpx[:, :, 0] = 0.025 + 0.82 * strands
                tpx[:, :, 1] = 0.025 + 0.80 * strands
                tpx[:, :, 2] = 0.028 + 0.76 * strands
                nd.image.pixels.foreach_set(tpx.ravel())
                nd.image.update()
                break
    elif sp == "ringtail_possum":
        bm_rp = bmesh.new()
        bm_rp.from_mesh(obj.data)
        rd_vs = [v for v in bm_rp.verts if -0.14 < v.co.x < 0.08 and abs(v.co.y) < 0.042 and v.co.z > 0.130]
        if rd_vs:
            for _ in range(3):
                bmesh.ops.smooth_vert(bm_rp, verts=rd_vs, factor=0.55, use_axis_x=False, use_axis_y=True, use_axis_z=True)
        bm_rp.to_mesh(obj.data)
        bm_rp.free()
        if not from_exported_glb:
            for v in obj.data.vertices:
                v.co.y *= 0.88
                v.co.z *= 0.92
        t_ctrl = [
            Vector((-0.045, 0.012, 0.088)),
            Vector((-0.145, 0.010, 0.090)),
            Vector((-0.265, 0.005, 0.135)),
            Vector((-0.345, 0.000, 0.215)),
            Vector((-0.295, 0.000, 0.275)),
        ]
        grafted_tail_pts = graft_tail_onto_obj(
            obj, sp,
            lambda co: co.x < -0.092,
            t_ctrl,
            lambda u: (0.024 * (1.0 - 0.55 * u), 0.024 * (1.0 - 0.55 * u)),
            n_tr=22,
            with_tufts=False,
        )
        t_mat = obj.data.materials[-1]
        for nd in t_mat.node_tree.nodes:
            if nd.type == "TEX_IMAGE" and nd.image and "albedo" in nd.image.name.lower():
                tw, th = nd.image.size[:]
                tpx = np.array(nd.image.pixels[:], dtype=np.float32).reshape((th, tw, 4))
                vv = np.linspace(0.0, 1.0, th)[:, None]
                hf_r = fur_layers(max(tw, th), 313, stretch_u=24, stretch_v=120)[0][:th, :tw]
                s_t = np.clip((vv - 0.55) / 0.42, 0.0, 1.0)
                tip_w = np.clip((s_t - 0.52) / 0.14, 0.0, 1.0)
                col_dark = np.array([0.11, 0.095, 0.085], dtype=np.float32)
                col_white = np.array([0.84, 0.80, 0.72], dtype=np.float32)
                mod = (0.86 + 0.26 * hf_r)[..., None]
                tpx[:, :, :3] = np.clip((col_dark[None, None, :] * (1.0 - tip_w[..., None]) + col_white[None, None, :] * tip_w[..., None]) * mod, 0.02, 0.94)
                nd.image.pixels.foreach_set(tpx.ravel())
                nd.image.update()
                break
    elif sp == "stone_marten":
        t_ctrl = [
            Vector((-0.155, 0.0, 0.145)),
            Vector((-0.240, 0.0, 0.150)),
            Vector((-0.320, 0.0, 0.140)),
            Vector((-0.375, 0.0, 0.125)),
        ]
        grafted_tail_pts = graft_tail_onto_obj(
            obj, sp,
            lambda co: co.x < -0.178 and co.z > 0.082,
            t_ctrl,
            lambda u: (0.028 * (0.85 + 0.30 * math.sin(math.pi * u)) * (1.0 - 0.48 * max(0.0, u - 0.72) / 0.28), 0.032 * (0.85 + 0.30 * math.sin(math.pi * u)) * (1.0 - 0.48 * max(0.0, u - 0.72) / 0.28)),
            n_tr=22,
            with_tufts=True,
        )

    if sp == "feral_pigeon" and not from_exported_glb:
        bm_fp = bmesh.new()
        bm_fp.from_mesh(obj.data)
        bridge_fs = [
            f for f in bm_fp.faces
            if (lambda c: 0.060 < c.x < 0.094 and -0.0175 < c.y < -0.0110 and c.z < 0.018)(f.calc_center_median())
        ]
        if bridge_fs:
            bmesh.ops.delete(bm_fp, geom=bridge_fs, context="FACES")
            bm_fp.edges.ensure_lookup_table()
            b_ed = [e for e in bm_fp.edges if e.is_boundary and e.verts[0].co.z < 0.025]
            if b_ed:
                bmesh.ops.holes_fill(bm_fp, edges=b_ed, sides=16)
        for v in bm_fp.verts:
            if v.co.z < 0.035:
                v.co.y += 0.0035 if v.co.y > -0.014 else -0.0035
        bmesh.ops.recalc_face_normals(bm_fp, faces=bm_fp.faces[:])
        bm_fp.to_mesh(obj.data)
        bm_fp.free()

    if len(obj.data.polygons) > 10800:
        bpy.context.view_layer.objects.active = obj
        m_cap = obj.modifiers.new("DecCap", "DECIMATE")
        m_cap.ratio = 10200.0 / float(len(obj.data.polygons))
        bpy.ops.object.modifier_apply(modifier="DecCap")

    mn_z_after = min(v.co.z for v in obj.data.vertices)
    if abs(mn_z_after) > 1e-4:
        for v in obj.data.vertices:
            v.co.z -= mn_z_after

    vs = [v.co.copy() for v in obj.data.vertices]
    x0 = min(v.x for v in vs); x1 = max(v.x for v in vs); dx = x1 - x0
    z0 = min(v.z for v in vs); z1 = max(v.z for v in vs); dz = z1 - z0

    def band_avg(xf0, xf1, y0=-9, y1=9, zf0=0.0, zf1=1.0, fallback=None):
        xa, xb = x0 + xf0 * dx, x0 + xf1 * dx
        za, zb = z0 + zf0 * dz, z0 + zf1 * dz
        pts = [v for v in vs if xa <= v.x <= xb and y0 <= v.y <= y1 and za <= v.z <= zb]
        if not pts:
            return fallback if fallback is not None else Vector(((xa + xb) * 0.5, 0.0, (za + zb) * 0.5))
        return sum(pts, Vector()) / len(pts)

    if tpl == "quadruped":
        if sculpted_lm is None:
            sculpted_lm = compute_quadruped_landmarks(vs, grafted_tail_pts, target_x)
        if sculpted_lm is not None:
            rump_c = sculpted_lm["rump_c"].copy()
            spine_c = sculpted_lm["spine_c"].copy()
            chest_c = sculpted_lm["chest_c"].copy()
            neck_c = sculpted_lm["neck_c"].copy()
            head_c = sculpted_lm["head_c"].copy()
            snout_c = sculpted_lm["snout_c"].copy()
            ear_l_base = sculpted_lm["ear_l_base"].copy()
            ear_l_tip = sculpted_lm["ear_l_tip"].copy()
            ear_r_base = sculpted_lm["ear_r_base"].copy()
            ear_r_tip = sculpted_lm["ear_r_tip"].copy()
            fl_paw = sculpted_lm["fl_paw"].copy()
            fr_paw = sculpted_lm["fr_paw"].copy()
            hl_paw = sculpted_lm["hl_paw"].copy()
            hr_paw = sculpted_lm["hr_paw"].copy()
            tail_root = sculpted_lm["tail_root"].copy()
            tail_mid = sculpted_lm["tail_mid"].copy()
            tail_low = sculpted_lm["tail_low"].copy()
            tail_tip = sculpted_lm["tail_tip"].copy()
            ear_span_y = sculpted_lm["ear_span_y"]
        else:
            rump_c  = band_avg(0.32, 0.44, -0.3, 0.3, 0.32, 0.72)
            spine_c = band_avg(0.48, 0.60, -0.3, 0.3, 0.32, 0.72)
            chest_c = band_avg(0.64, 0.76, -0.3, 0.3, 0.30, 0.74)
            if sp == "cat":
                neck_c  = band_avg(0.45, 0.72, -0.3, 0.3, 0.56, 0.70)
                head_c  = band_avg(0.35, 0.70, -0.3, 0.3, 0.68, 0.86)
                front_pts = sorted([v for v in vs if v.z > z0 + 0.64 * dz and v.z < z0 + 0.84 * dz], key=lambda v: v.x, reverse=True)
            else:
                neck_c  = band_avg(0.75, 0.84, -0.3, 0.3, 0.40, 0.78)
                head_c  = band_avg(0.82, 0.92, -0.3, 0.3, 0.42, 0.74)
                front_pts = sorted([v for v in vs if v.x > x0 + 0.80 * dx and v.z > z0 + 0.25 * dz], key=lambda v: v.x, reverse=True)
            snout_c = sum(front_pts[:max(6, len(front_pts)//30)], Vector()) / max(len(front_pts[:max(6, len(front_pts)//30)]), 1)
            if (snout_c - head_c).length < dx * 0.05:
                snout_c = head_c + Vector((dx * 0.09, 0.0, -dz * 0.04))

            ear_pts = [v for v in vs if v.x > x0 + 0.70 * dx and v.z > head_c.z + dz * 0.06]
            ear_l_pts = sorted([v for v in ear_pts if v.y > head_c.y + 0.004], key=lambda v: v.z, reverse=True)[:12]
            ear_r_pts = sorted([v for v in ear_pts if v.y < head_c.y - 0.004], key=lambda v: v.z, reverse=True)[:12]
            ear_l_tip = sum(ear_l_pts, Vector()) / len(ear_l_pts) if ear_l_pts else head_c + Vector((-dx*0.03, dx*0.05, dz*0.14))
            ear_r_tip = sum(ear_r_pts, Vector()) / len(ear_r_pts) if ear_r_pts else head_c + Vector((-dx*0.03, -dx*0.05, dz*0.14))
            ear_l_base = head_c.lerp(ear_l_tip, 0.42)
            ear_r_base = head_c.lerp(ear_r_tip, 0.42)

            def foot_pt(xf0, xf1, is_left):
                xa, xb = x0 + xf0 * dx, x0 + xf1 * dx
                pts = [v for v in vs if xa <= v.x <= xb and ((v.y > 0.002) if is_left else (v.y < -0.002)) and v.z < z0 + 0.35 * dz]
                if not pts:
                    pts = [v for v in vs if xa <= v.x <= xb and ((v.y > 0) if is_left else (v.y < 0))]
                if not pts:
                    return Vector(((xa + xb) * 0.5, (0.04 if is_left else -0.04) * dx, 0.015))
                pts.sort(key=lambda v: v.z)
                sel = pts[:max(4, len(pts) // 4)]
                c = sum(sel, Vector()) / len(sel)
                c.z = max(c.z, 0.008)
                return c

            fl_paw = foot_pt(0.55, 0.85, True)
            fr_paw = foot_pt(0.55, 0.85, False)
            hl_paw = foot_pt(0.25, 0.55, True)
            hr_paw = foot_pt(0.25, 0.55, False)

            if grafted_tail_pts is not None:
                nt = len(grafted_tail_pts)
                tail_root = grafted_tail_pts[0].copy()
                tail_mid = grafted_tail_pts[min(nt - 1, max(1, nt // 3))].copy()
                tail_low = grafted_tail_pts[min(nt - 1, max(1, (2 * nt) // 3))].copy()
                tail_tip = grafted_tail_pts[-1].copy()
            else:
                tail_pts = sorted([v for v in vs if v.x < rump_c.x - 0.02 * dx], key=lambda v: v.x)
                tail_tip = sum(tail_pts[:max(6, len(tail_pts)//18)], Vector()) / max(len(tail_pts[:max(6, len(tail_pts)//18)]), 1) if tail_pts else rump_c + Vector((-dx * 0.14, 0.0, -0.02))
                tail_root = Vector((rump_c.x - 0.02 * dx, rump_c.y, rump_c.z))
                tail_mid  = tail_root.lerp(tail_tip, 0.35)
                tail_low  = tail_root.lerp(tail_tip, 0.70)

            head_y_pts = [abs(v.y - head_c.y) for v in vs if v.x > head_c.x - dx * 0.08]
            ear_span_y = max(head_y_pts) if head_y_pts else dx * 0.06

        def leg_pts(paw, shoulder_pt, is_fore):
            top = Vector((shoulder_pt.x, paw.y * 0.65, shoulder_pt.z * 0.78))
            if (top - paw).length < 0.025:
                top.z = paw.z + 0.035
            mid = top.lerp(paw, 0.52)
            mid.x += (-0.018 if is_fore else 0.022) * dx
            ph = Vector((paw.x - 0.012 * dx, paw.y, paw.z + 0.008))
            pt = Vector((paw.x + 0.028 * dx, paw.y, paw.z))
            return top, mid, ph, pt

        fl_t, fl_m, fl_ph, fl_pt = leg_pts(fl_paw, chest_c, True)
        fr_t, fr_m, fr_ph, fr_pt = leg_pts(fr_paw, chest_c, True)
        hl_t, hl_m, hl_ph, hl_pt = leg_pts(hl_paw, rump_c, False)
        hr_t, hr_m, hr_ph, hr_pt = leg_pts(hr_paw, rump_c, False)

        hlen_q = max((snout_c - head_c).length, 0.03)
        head_c.y = max(-0.007, min(0.007, head_c.y))
        mouth_c = snout_c.lerp(head_c, 0.18) - Vector((0.0, 0.0, hlen_q * 0.10))
        mouth_c.y = max(-0.006, min(0.006, mouth_c.y))
        bones = [
            {"name": "root",         "parent_name": None,           "head": rump_c,  "tail": spine_c - rump_c},
            {"name": "spine",        "parent_name": "root",         "head": spine_c, "tail": chest_c - spine_c},
            {"name": "chest",        "parent_name": "spine",        "head": chest_c, "tail": neck_c - chest_c},
            {"name": "neck",         "parent_name": "chest",        "head": neck_c,  "tail": head_c - neck_c},
            {"name": "head",         "parent_name": "neck",         "head": head_c,  "tail": snout_c - head_c},
            {"name": "mouth",        "parent_name": "head",         "head": mouth_c, "tail": Vector((0.0, 0.02, 0.0))},
            {"name": "ear_l",        "parent_name": "head",         "head": ear_l_base, "tail": ear_l_tip - ear_l_base},
            {"name": "ear_r",        "parent_name": "head",         "head": ear_r_base, "tail": ear_r_tip - ear_r_base},
            {"name": "tail_a",       "parent_name": "root",         "head": tail_root, "tail": tail_mid - tail_root},
            {"name": "tail_b",       "parent_name": "tail_a",       "head": tail_mid,  "tail": tail_low - tail_mid},
            {"name": "tail_c",       "parent_name": "tail_b",       "head": tail_low,  "tail": tail_tip - tail_low},
            {"name": "fore_upper_l", "parent_name": "chest",        "head": fl_t,    "tail": fl_m - fl_t},
            {"name": "fore_lower_l", "parent_name": "fore_upper_l", "head": fl_m,    "tail": fl_ph - fl_m},
            {"name": "fore_paw_l",   "parent_name": "fore_lower_l", "head": fl_ph,   "tail": fl_pt - fl_ph},
            {"name": "fore_upper_r", "parent_name": "chest",        "head": fr_t,    "tail": fr_m - fr_t},
            {"name": "fore_lower_r", "parent_name": "fore_upper_r", "head": fr_m,    "tail": fr_ph - fr_m},
            {"name": "fore_paw_r",   "parent_name": "fore_lower_r", "head": fr_ph,   "tail": fr_pt - fr_ph},
            {"name": "hind_thigh_l", "parent_name": "root",         "head": hl_t,    "tail": hl_m - hl_t},
            {"name": "hind_shin_l",  "parent_name": "hind_thigh_l", "head": hl_m,    "tail": hl_ph - hl_m},
            {"name": "hind_foot_l",  "parent_name": "hind_shin_l",  "head": hl_ph,   "tail": hl_pt - hl_ph},
            {"name": "hind_thigh_r", "parent_name": "root",         "head": hr_t,    "tail": hr_m - hr_t},
            {"name": "hind_shin_r",  "parent_name": "hind_thigh_r", "head": hr_m,    "tail": hr_ph - hr_m},
            {"name": "hind_foot_r",  "parent_name": "hind_shin_r",  "head": hr_ph,   "tail": hr_pt - hr_ph},
        ]
        eye_color = tuple(c / 255.0 for c in spec["coat"]["eye"]) if "coat" in spec else QUADRUPED_SPECS[sp]["eye_color"]
        eye_r = max(0.0040, min(0.012, dx * (0.018 if sp in SCULPTED_SPECIES else 0.012)))
        slit = QUADRUPED_SPECS.get(sp, {}).get("slit_pupil", False) or sp in ("cat", "red_fox")
    else:
        body_c  = band_avg(0.30, 0.62, -0.3, 0.3, 0.28, 0.68)
        neck_c  = band_avg(0.56, 0.78, -0.3, 0.3, 0.54, 0.80)
        head_zf = 0.76 if sp == "feral_pigeon" else 0.68
        head_c  = band_avg(0.66, 0.88, -0.3, 0.3, head_zf, 0.98)
        beak_pts = sorted([v for v in vs if v.x > head_c.x and v.z > z0 + (head_zf - 0.04) * dz], key=lambda v: v.x, reverse=True)
        snout_c = sum(beak_pts[:max(4, len(beak_pts)//25)], Vector()) / max(len(beak_pts[:max(4, len(beak_pts)//25)]), 1) if beak_pts else head_c + Vector((0.05 * dx, 0.0, -0.01 * dz))
        tail_pts = sorted([v for v in vs if v.x < x0 + 0.25 * dx], key=lambda v: v.x)
        tail_tip = sum(tail_pts[:max(4, len(tail_pts)//20)], Vector()) / max(len(tail_pts[:max(4, len(tail_pts)//20)]), 1)
        dy = max(v.y for v in vs) - min(v.y for v in vs)
        wz = body_c.z + 0.06 * dz
        wx = body_c.x + 0.03 * dx
        wing_l_h = Vector((wx, max(dy * 0.22, dx * 0.11), wz))
        wing_l_t = Vector((wx - dx * 0.14, max(dy * 0.28, dx * 0.13), wz - dz * 0.02))
        wing_r_h = Vector((wing_l_h.x, -wing_l_h.y, wing_l_h.z))
        wing_r_t = Vector((wing_l_t.x, -wing_l_t.y, wing_l_t.z))
        wt_l_t = Vector((wx - dx * 0.30, max(dy * 0.20, dx * 0.09), wz - dz * 0.05))
        wt_r_t = Vector((wt_l_t.x, -wt_l_t.y, wt_l_t.z))

        def bird_foot(is_left):
            pts = [v for v in vs if ((v.y > 0.002) if is_left else (v.y < -0.002)) and v.z < z0 + 0.24 * dz]
            if not pts:
                return Vector((body_c.x, (0.04 if is_left else -0.04) * dx, 0.01))
            pts.sort(key=lambda v: v.z)
            sel = pts[:max(4, len(pts) // 4)]
            c = sum(sel, Vector()) / len(sel)
            c.z = max(c.z, 0.006)
            return c

        fl_f = bird_foot(True); fr_f = bird_foot(False)
        hl_t = Vector((body_c.x - dx * 0.02, fl_f.y * 0.7, body_c.z - dz * 0.08))
        hr_t = Vector((body_c.x - dx * 0.02, fr_f.y * 0.7, body_c.z - dz * 0.08))
        hl_k = hl_t.lerp(fl_f, 0.50); hl_k.x -= dx * 0.03
        hr_k = hr_t.lerp(fr_f, 0.50); hr_k.x -= dx * 0.03
        fl_ph = Vector((fl_f.x - 0.01 * dx, fl_f.y, fl_f.z + 0.006))
        fr_ph = Vector((fr_f.x - 0.01 * dx, fr_f.y, fr_f.z + 0.006))
        fl_pt = Vector((fl_f.x + 0.04 * dx, fl_f.y, fl_f.z))
        fr_pt = Vector((fr_f.x + 0.04 * dx, fr_f.y, fr_f.z))

        hlen_b = max((snout_c - head_c).length, 0.02)
        mouth_b = snout_c.lerp(head_c, 0.22) - Vector((0.0, 0.0, hlen_b * 0.04))
        bones = [
            {"name": "root",      "parent_name": None,      "head": body_c,   "tail": neck_c - body_c},
            {"name": "neck",      "parent_name": "root",    "head": neck_c,   "tail": head_c - neck_c},
            {"name": "head",      "parent_name": "neck",    "head": head_c,   "tail": snout_c - head_c},
            {"name": "mouth",     "parent_name": "head",    "head": mouth_b,  "tail": Vector((0.0, 0.02, 0.0))},
            {"name": "wing_l",    "parent_name": "root",    "head": wing_l_h, "tail": wing_l_t - wing_l_h},
            {"name": "wingtip_l", "parent_name": "wing_l",  "head": wing_l_t, "tail": wt_l_t - wing_l_t},
            {"name": "wing_r",    "parent_name": "root",    "head": wing_r_h, "tail": wing_r_t - wing_r_h},
            {"name": "wingtip_r", "parent_name": "wing_r",  "head": wing_r_t, "tail": wt_r_t - wing_r_t},
            {"name": "tail_a",    "parent_name": "root",    "head": Vector((body_c.x - dx*0.08, 0.0, body_c.z)), "tail": tail_tip - Vector((body_c.x - dx*0.08, 0.0, body_c.z))},
            {"name": "thigh_l",   "parent_name": "root",    "head": hl_t,     "tail": hl_k - hl_t},
            {"name": "shank_l",   "parent_name": "thigh_l", "head": hl_k,     "tail": fl_ph - hl_k},
            {"name": "foot_l",    "parent_name": "shank_l", "head": fl_ph,    "tail": fl_pt - fl_ph},
            {"name": "thigh_r",   "parent_name": "root",    "head": hr_t,     "tail": hr_k - hr_t},
            {"name": "shank_r",   "parent_name": "thigh_r", "head": hr_k,     "tail": fr_ph - hr_k},
            {"name": "foot_r",    "parent_name": "shank_r", "head": fr_ph,    "tail": fr_pt - fr_ph},
        ]
        head_y_pts = [abs(v.y - head_c.y) for v in vs if v.x > head_c.x - dx * 0.04 and v.z > head_c.z - dz * 0.08]
        ear_span_y = max(head_y_pts) if head_y_pts else dx * 0.09
        eye_color = BIRD_SPECS[sp]["eye_color"]
        eye_r = max(0.0032, min(0.009, dx * 0.020))
        slit = False

    for b in bones:
        if b["tail"].length < 0.008:
            b["tail"] = Vector((0.012, 0.0, 0.0))

    by_name = {b["name"]: i for i, b in enumerate(bones)}
    arm_obj = create_armature(bones)
    geo_bones = [b for b in bones if (not b["name"].startswith("wing")) and b["name"] != "mouth"] if tpl == "bird" else [b for b in bones if b["name"] != "mouth"]
    fys = sculpted_lm.get("fore_y_split") if sculpted_lm else None
    hys = sculpted_lm.get("hind_y_split") if sculpted_lm else (-0.0145 if sp == "feral_pigeon" else None)
    build_geodesic_rig(obj, geo_bones, clamp_max=max(0.055, dx * 0.24), fore_y_split=fys, hind_y_split=hys)
    if tpl == "bird":
        for wn in ("wing_l", "wingtip_l", "wing_r", "wingtip_r"):
            if wn not in obj.vertex_groups:
                obj.vertex_groups.new(name=wn)
    m_head_c = bones[by_name["head"]]["head"]
    m_snout_c = m_head_c + bones[by_name["head"]]["tail"]
    _assign_mouth_weights(obj, bones[by_name["mouth"]]["head"], m_snout_c, by_name)

    obj.parent = arm_obj
    mod = obj.modifiers.new("Armature", "ARMATURE")
    mod.object = arm_obj

    mn_z2 = min(v.co.z for v in obj.data.vertices)
    if abs(mn_z2) > 1e-4:
        for v in obj.data.vertices:
            v.co.z -= mn_z2
        bpy.context.view_layer.objects.active = arm_obj
        bpy.ops.object.mode_set(mode="EDIT")
        for eb in arm_obj.data.edit_bones:
            eb.head.z -= mn_z2
            eb.tail.z -= mn_z2
        bpy.ops.object.mode_set(mode="OBJECT")
        for b in bones:
            b["head"].z -= mn_z2
        head_c.z -= mn_z2
        snout_c.z -= mn_z2
        if sculpted_lm is not None:
            for ept in sculpted_lm["eye_sockets"][:2]:
                ept.z -= mn_z2

    tex_sz = 1024
    if sculpted_alb is not None:
        alb_rgba = _resize_rgba_bilinear(sculpted_alb, tex_sz)
        lp, rp, ln, rn = sculpted_lm["eye_sockets"]
    else:
        if exported_coat_rgba is not None:
            alb_rgba = _resize_rgba_bilinear(exported_coat_rgba, tex_sz)
        else:
            src_img = [im for im in bpy.data.images if "_tail_coat" not in im.name]
            src_img = max(src_img if src_img else bpy.data.images, key=lambda im: im.size[0] * im.size[1])
            src_img.pack()
            src_img.scale(tex_sz, tex_sz)
            alb_rgba = np.array(src_img.pixels[:], dtype=np.float32).reshape(tex_sz, tex_sz, 4)
        alb_rgba[:, :, 3] = 1.0
        if not from_exported_glb:
            alb_rgba = fix_sky_rim(alb_rgba)
            if sp == "carrion_crow":
                lum_c = alb_rgba[:, :, 0] * 0.299 + alb_rgba[:, :, 1] * 0.587 + alb_rgba[:, :, 2] * 0.114
                norm_l = np.clip((lum_c - 0.02) / 0.65, 0.0, 1.0)
                alb_rgba[:, :, 0] = 0.024 + 0.034 * norm_l
                alb_rgba[:, :, 1] = 0.028 + 0.040 * norm_l
                alb_rgba[:, :, 2] = 0.036 + 0.056 * norm_l
            elif sp == "red_fox":
                _paint_region_rgb(obj, alb_rgba, lambda co: max(0.0, min(1.0, (0.165 - co.z) / 0.065)) if co.x > -0.24 else 0.0, (0.055, 0.040, 0.035))
            elif sp == "ringtail_possum":
                alb_rgba[:, :, :3] = np.clip(alb_rgba[:, :, :3] * 1.12, 0.0, 0.96)
            elif sp == "european_hedgehog":
                _paint_region_rgb(obj, alb_rgba, lambda co: max(0.0, min(1.0, (co.x - 0.160) / 0.012)), (0.05, 0.045, 0.045))
            elif sp == "red_squirrel":
                _paint_region_rgb(obj, alb_rgba, lambda co: max(0.0, min(1.0, (co.z - 0.152) / 0.014)) if co.x > 0.04 else 0.0, (0.34, 0.14, 0.06))
            elif sp == "striped_skunk":
                lum_s = alb_rgba[:, :, 0] * 0.299 + alb_rgba[:, :, 1] * 0.587 + alb_rgba[:, :, 2] * 0.114
                dark_m = lum_s < 0.28
                alb_rgba[dark_m, 0] *= 0.45
                alb_rgba[dark_m, 1] *= 0.45
                alb_rgba[dark_m, 2] *= 0.50
        head_c = bones[by_name["head"]]["head"]
        snout_c = head_c + bones[by_name["head"]]["tail"]
        lp, rp, ln, rn = detect_eye_sockets(sp, obj, alb_rgba, head_c, snout_c, ear_span_y, bones[by_name["head"]]["tail"], is_bird=(tpl == "bird"))

    mat_eye = build_eye_material(f"{sp}_eye", eye_color, sclera=False, slit_pupil=slit)
    mat_eye.use_backface_culling = True
    add_uv_sphere_eyes(obj, None, lp, rp, ln, rn, eye_r, mat_eye, embed_frac=0.56)

    arr_512 = alb_rgba.reshape(512, 2, 512, 2, 4).mean(axis=(1, 3)) if tex_sz == 1024 else alb_rgba
    lum = arr_512[:, :, 0] * 0.299 + arr_512[:, :, 1] * 0.587 + arr_512[:, :, 2] * 0.114
    fine = fur_layers(512, abs(hash(sp)) % 1000, stretch_u=26, stretch_v=130)[0]
    height = np.clip(lum * 0.52 + fine * 0.48, 0.0, 1.0)
    nrm_rgba = height_to_normal(height, strength=3.0 if tpl == "quadruped" else 2.2)
    rough_base = 0.84 if tpl == "quadruped" else (0.58 if sp == "carrion_crow" else 0.72)
    rough_val = np.clip(rough_base - fine * 0.14, 0.44 if sp == "carrion_crow" else 0.56, 0.94)
    rgh_rgba = np.stack([rough_val, rough_val, rough_val, np.ones_like(rough_val)], axis=-1).astype(np.float32)

    fur_mat_name = f"{sp}_plumage" if tpl == "bird" else f"{sp}_fur"
    mat_fur = build_pbr_material(fur_mat_name, alb_rgba, nrm_rgba, rgh_rgba, rough_val=0.62 if sp == "carrion_crow" else 0.80, normal_str=0.85)
    mat_fur.use_backface_culling = True
    if not obj.data.materials:
        obj.data.materials.append(mat_fur)
    else:
        obj.data.materials[0] = mat_fur
    keep_mats = [mat_fur] + [m for m in obj.data.materials[1:] if m and any(k in m.name.lower() for k in ("_tail", "_eye"))]
    mat_remap = {}
    for oi, om in enumerate(obj.data.materials):
        if oi == 0:
            mat_remap[oi] = 0
        elif om in keep_mats:
            mat_remap[oi] = keep_mats.index(om)
        else:
            mat_remap[oi] = 0
    face_targets = [mat_remap.get(f.material_index, 0) for f in obj.data.polygons]
    obj.data.materials.clear()
    for km in keep_mats:
        obj.data.materials.append(km)
    for f, ti in zip(obj.data.polygons, face_targets):
        f.material_index = ti

    if sp == "european_hedgehog":
        _add_hedgehog_quills(obj, by_name)
    if tpl == "bird":
        add_bird_wings(sp, obj, bones, by_name, dx, dz)
    for p in obj.data.polygons:
        p.use_smooth = True
    for m in obj.data.materials:
        if m:
            m.name = re.sub(r"\.\d{3}$", "", m.name)

    used_imgs = set()
    for m in obj.data.materials:
        if m and m.use_nodes:
            for n in m.node_tree.nodes:
                if n.type == "TEX_IMAGE" and n.image:
                    used_imgs.add(n.image.name)
    for im in list(bpy.data.images):
        if im.name not in used_imgs:
            bpy.data.images.remove(im)

    obj.data.validate(verbose=False)
    author_animations(sp, arm_obj, obj, tpl, bones, by_name, spec["length"])

    bpy.ops.object.select_all(action="DESELECT")
    arm_obj.select_set(True)
    obj.select_set(True)
    bpy.context.view_layer.objects.active = arm_obj
    bpy.ops.export_scene.gltf(
        filepath=out_glb,
        export_format="GLB",
        use_selection=True,
        export_yup=True,
        export_texcoords=True,
        export_normals=True,
        export_tangents=False,
        export_materials="EXPORT",
        export_image_format="AUTO",
        export_skins=True,
        export_influence_nb=4,
        export_all_influences=False,
        export_def_bones=False,
        export_leaf_bone=False,
        export_animations=True,
        export_nla_strips=True,
        export_animation_mode="ACTIONS",
        export_anim_slide_to_zero=True,
        export_reset_pose_bones=True,
        export_rest_position_armature=True,
        export_optimize_animation_size=False,
        export_apply=False,
    )
    tris = sum(len(p.vertices) - 2 for p in obj.data.polygons)
    print(f"RIGGED {sp:18s} tris={tris:5d} bytes={os.path.getsize(out_glb):7d} len={dx:.2f}m eyeL=({lp.x:.3f},{lp.y:.3f},{lp.z:.3f}) flip={flipped}")



def _add_person_legs_and_shoes(bm, uv_layer, waist_z, ankle_z):
    leg_stns = [
        (0.955, 0.068, 0.092, 0.088, 0.002),
        (0.895, 0.074, 0.086, 0.084, 0.002),
        (0.825, 0.084, 0.080, 0.077, 0.003),
        (0.710, 0.088, 0.074, 0.071, 0.004),
        (0.580, 0.090, 0.065, 0.062, 0.002),
        (0.490, 0.092, 0.059, 0.057, -0.002),
        (0.380, 0.092, 0.060, 0.058, -0.008),
        (0.240, 0.092, 0.053, 0.051, -0.006),
        (0.140, 0.092, 0.048, 0.046, -0.003),
        (ankle_z, 0.092, 0.046, 0.044, 0.000),
        (0.068, 0.092, 0.044, 0.042, 0.000),
    ]
    n_seg = 18
    ank_centers = []
    for side_s in (1.0, -1.0):
        rings = []
        for sz, y_off, rx, ry, x_c in leg_stns:
            ring = []
            for j in range(n_seg):
                a = (2.0 * math.pi * j) / n_seg
                px = x_c + rx * math.cos(a)
                py = side_s * y_off + ry * math.sin(a)
                ring.append(bm.verts.new((px, py, sz)))
            rings.append((sz, ring))
        for ri in range(len(rings) - 1):
            z0_r, r0 = rings[ri]
            z1_r, r1 = rings[ri + 1]
            v0 = max(0.02, min(0.98, z0_r / max(waist_z, 0.94)))
            v1 = max(0.02, min(0.98, z1_r / max(waist_z, 0.94)))
            for j in range(n_seg):
                jn = (j + 1) % n_seg
                f = bm.faces.new((r0[jn], r0[j], r1[j], r1[jn]))
                f.smooth = True
                u0 = max(0.02, min(0.98, 0.04 + 0.92 * (j / float(n_seg))))
                u1 = max(0.02, min(0.98, 0.04 + 0.92 * ((j + 1) / float(n_seg))))
                uvs = ((u1, v0), (u0, v0), (u0, v1), (u1, v1))
                for lp, uv_p in zip(f.loops, uvs):
                    lp[uv_layer].uv = uv_p
        top_c = bm.verts.new((0.002, side_s * 0.068, 0.955))
        bot_c = bm.verts.new((0.0, side_s * 0.092, 0.068))
        for j in range(n_seg):
            jn = (j + 1) % n_seg
            ft = bm.faces.new((rings[0][1][j], rings[0][1][jn], top_c))
            ft.smooth = True
            for lp in ft.loops:
                lp[uv_layer].uv = (0.5, 0.96)
            fb = bm.faces.new((rings[-1][1][jn], rings[-1][1][j], bot_c))
            fb.smooth = True
            for lp in fb.loops:
                lp[uv_layer].uv = (0.5, 0.04)
        ank_centers.append((0.0, side_s * 0.092))

    for ax, ym in ank_centers:
        stns = [
            (ax - 0.056, 0.032, 0.062, 0.014),
            (ax - 0.036, 0.045, 0.106, 0.002),
            (ax + 0.000, 0.050, 0.110, 0.000),
            (ax + 0.042, 0.050, 0.078, 0.000),
            (ax + 0.092, 0.050, 0.056, 0.000),
            (ax + 0.138, 0.045, 0.042, 0.002),
            (ax + 0.170, 0.033, 0.028, 0.005),
        ]
        n_r = 16
        rings_sh = []
        for sx, hw, ztop, zbot in stns:
            ring = []
            for j in range(n_r):
                a = (2.0 * math.pi * j) / n_r
                cy_s, sz_s = math.cos(a), math.sin(a)
                vy = ym + hw * cy_s
                vz = zbot + (0.5 + 0.5 * sz_s) * (ztop - zbot) if sz_s >= -0.35 else zbot + max(0.0, (sz_s + 0.55) / 0.20) * 0.12 * (ztop - zbot)
                ring.append(bm.verts.new((sx, vy, max(0.0, vz))))
            rings_sh.append(ring)
        for ri in range(len(rings_sh) - 1):
            r0, r1 = rings_sh[ri], rings_sh[ri + 1]
            for j in range(n_r):
                jn = (j + 1) % n_r
                f = bm.faces.new((r0[j], r0[jn], r1[jn], r1[j]))
                f.smooth = True
                for lp in f.loops:
                    lp[uv_layer].uv = (max(0.02, min(0.98, 0.5 + lp.vert.co.x * 2.4)), max(0.02, min(0.98, lp.vert.co.z * 4.0 + 0.08)))
        for r_end, xc_p, rev_cap in ((rings_sh[0], ax - 0.062, True), (rings_sh[-1], ax + 0.182, False)):
            vc = bm.verts.new((xc_p, ym, 0.018))
            for j in range(n_r):
                jn = (j + 1) % n_r
                f = bm.faces.new((r_end[jn], r_end[j], vc) if rev_cap else (r_end[j], r_end[jn], vc))
                f.smooth = True
                for lp in f.loops:
                    lp[uv_layer].uv = (0.5, 0.25)


def _add_articulated_hand(bm, uv_layer, wrist_pt, side_s, arm_grp_idx, df_layer):
    def add_limb_seg(pts_rads, n_s=8):
        rings = []
        for idx_p, (pt, rx, ry) in enumerate(pts_rads):
            d_fwd = (pts_rads[min(idx_p + 1, len(pts_rads) - 1)][0] - pts_rads[max(idx_p - 1, 0)][0]).normalized()
            ax_y = Vector((0.0, side_s, 0.0))
            ax_x = d_fwd.cross(ax_y).normalized()
            if ax_x.length < 1e-4:
                ax_x = Vector((1.0, 0.0, 0.0))
            ax_y = ax_x.cross(d_fwd).normalized()
            ring = []
            for j in range(n_s):
                a = (2.0 * math.pi * j) / n_s
                v = bm.verts.new(pt + ax_x * (rx * math.cos(a)) + ax_y * (ry * math.sin(a)))
                if arm_grp_idx >= 0:
                    v[df_layer][arm_grp_idx] = 1.0
                ring.append(v)
            rings.append(ring)
        for ri in range(len(rings) - 1):
            r0, r1 = rings[ri], rings[ri + 1]
            for j in range(n_s):
                jn = (j + 1) % n_s
                f = bm.faces.new((r0[j], r0[jn], r1[jn], r1[j]))
                f.smooth = True
                for lp in f.loops:
                    lp[uv_layer].uv = (0.08, 0.08)
        for r_end, rev in ((rings[0], True), (rings[-1], False)):
            vc = bm.verts.new(sum((v.co for v in r_end), Vector()) / len(r_end))
            if arm_grp_idx >= 0:
                vc[df_layer][arm_grp_idx] = 1.0
            for j in range(n_s):
                jn = (j + 1) % n_s
                f = bm.faces.new((r_end[jn], r_end[j], vc) if rev else (r_end[j], r_end[jn], vc))
                f.smooth = True
                for lp in f.loops:
                    lp[uv_layer].uv = (0.08, 0.08)

    down = Vector((0.08, -side_s * 0.16, -0.98)).normalized()
    fwd = Vector((1.0, 0.0, 0.0))
    palm_pts = [
        (wrist_pt + down * 0.000, 0.025, 0.017),
        (wrist_pt + down * 0.024, 0.032, 0.015),
        (wrist_pt + down * 0.056, 0.034, 0.014),
        (wrist_pt + down * 0.072, 0.029, 0.011),
    ]
    add_limb_seg(palm_pts, n_s=10)
    finger_specs = [
        (0.022, 0.064, 0.0075),
        (0.008, 0.072, 0.0078),
        (-0.007, 0.066, 0.0073),
        (-0.021, 0.052, 0.0064),
    ]
    for fx_off, flen, frad in finger_specs:
        k_base = wrist_pt + down * 0.066 + fwd * fx_off - Vector((0.0, side_s * 0.002, 0.0))
        f_pts = [
            (k_base, frad, frad * 0.92),
            (k_base + down * (flen * 0.48) - Vector((0.0, side_s * 0.004, 0.0)), frad * 0.88, frad * 0.82),
            (k_base + down * (flen * 0.88) - Vector((0.0, side_s * 0.011, 0.0)), frad * 0.70, frad * 0.66),
            (k_base + down * flen - Vector((0.0, side_s * 0.014, 0.0)), frad * 0.42, frad * 0.40),
        ]
        add_limb_seg(f_pts, n_s=6)
    th_base = wrist_pt + down * 0.026 + fwd * 0.027 - Vector((0.0, side_s * 0.004, 0.0))
    th_dir = (down * 0.72 + fwd * 0.56 - Vector((0.0, side_s * 0.38, 0.0))).normalized()
    add_limb_seg([
        (th_base, 0.0095, 0.0088),
        (th_base + th_dir * 0.024, 0.0082, 0.0076),
        (th_base + th_dir * 0.044, 0.0055, 0.0052),
    ], n_s=6)


def build_person(src_glb, out_glb):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    from_exported_glb = not os.path.exists(src_glb)
    bpy.ops.import_scene.gltf(filepath=(out_glb if from_exported_glb else src_glb))
    for act in list(bpy.data.actions):
        bpy.data.actions.remove(act)

    body_obj = None
    eye_objs = []
    old_arm = None
    if from_exported_glb:
        meshes = [o for o in bpy.context.scene.objects if o.type == "MESH" and len(o.data.vertices) > 50]
        body_obj = max(meshes, key=lambda o: len(o.data.vertices))
        for o in list(bpy.context.scene.objects):
            if o != body_obj:
                bpy.data.objects.remove(o, do_unlink=True)
        if body_obj.animation_data:
            body_obj.animation_data_clear()
        bpy.context.view_layer.objects.active = body_obj
        body_obj.parent = None
        bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
    else:
        for o in list(bpy.context.scene.objects):
            if o.type == "ARMATURE":
                old_arm = o
            elif o.type == "MESH":
                nm = o.name.lower()
                if "body" in nm:
                    body_obj = o
                elif "eye" in nm:
                    eye_objs.append(o)
                else:
                    bpy.data.objects.remove(o, do_unlink=True)
            else:
                bpy.data.objects.remove(o, do_unlink=True)
        for o in [body_obj] + eye_objs:
            bpy.context.view_layer.objects.active = o
            bpy.ops.object.select_all(action="DESELECT")
            o.select_set(True)
            for m in list(o.modifiers):
                try:
                    bpy.ops.object.modifier_apply(modifier=m.name)
                except Exception:
                    o.modifiers.remove(m)
            o.parent = None
            bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
        if old_arm is not None:
            bpy.data.objects.remove(old_arm, do_unlink=True)
        bpy.context.view_layer.objects.active = body_obj
        mod_base = body_obj.modifiers.get("Dec")
        if mod_base:
            bpy.ops.object.modifier_apply(modifier="Dec")
        rot_m = Euler((0.0, 0.0, math.radians(90.0)), "XYZ").to_matrix()
        all_z = [v.co.z for v in body_obj.data.vertices]
        mn_z = min(all_z)
        scale_f = 1.72 / max(max(all_z) - mn_z, 0.1)
        for o in [body_obj] + eye_objs:
            for v in o.data.vertices:
                c = rot_m @ v.co
                v.co = Vector((c.x * scale_f, c.y * scale_f, (c.z - mn_z) * scale_f))
        bm_w = bmesh.new()
        bm_w.from_mesh(body_obj.data)
        bmesh.ops.remove_doubles(bm_w, verts=bm_w.verts[:], dist=0.0018)
        bmesh.ops.holes_fill(bm_w, edges=[e for e in bm_w.edges if e.is_boundary], sides=12)
        bmesh.ops.recalc_face_normals(bm_w, faces=bm_w.faces[:])
        bm_w.to_mesh(body_obj.data)
        bm_w.free()
        bpy.context.view_layer.objects.active = body_obj
        mod = body_obj.modifiers.new("Dec", "DECIMATE")
        mod.ratio = 0.42
        bpy.ops.object.modifier_apply(modifier="Dec")
        for eo in eye_objs:
            bpy.context.view_layer.objects.active = eo
            m = eo.modifiers.new("Dec", "DECIMATE")
            m.ratio = 0.35
            bpy.ops.object.modifier_apply(modifier="Dec")

    extracted_eye_specs = None
    if from_exported_glb:
        eye_idxs = {i for i, m in enumerate(body_obj.data.materials) if m and "eye" in m.name.lower()}
        hair_idxs = {i for i, m in enumerate(body_obj.data.materials) if m and "hair" in m.name.lower()}
        l_pts, r_pts = [], []
        for f in body_obj.data.polygons:
            if f.material_index in eye_idxs:
                for vi in f.vertices:
                    co = body_obj.data.vertices[vi].co
                    (l_pts if co.y > 0 else r_pts).append(co.copy())
        if l_pts and r_pts:
            lc = sum(l_pts, Vector()) / len(l_pts)
            rc = sum(r_pts, Vector()) / len(r_pts)
            er = max(0.011, min(0.016, (max(p.z for p in l_pts) - min(p.z for p in l_pts)) * 0.5))
            extracted_eye_specs = (lc, rc, er)
        else:
            extracted_eye_specs = (Vector((0.094, 0.029, 1.615)), Vector((0.094, -0.029, 1.616)), 0.013)

        vg_al = body_obj.vertex_groups.new(name="_arm_l")
        vg_ar = body_obj.vertex_groups.new(name="_arm_r")
        l_arm_ids = {body_obj.vertex_groups[g].index for g in ("upperarm_l", "forearm_l", "hand_l") if g in body_obj.vertex_groups}
        r_arm_ids = {body_obj.vertex_groups[g].index for g in ("upperarm_r", "forearm_r", "hand_r") if g in body_obj.vertex_groups}
        for v in body_obj.data.vertices:
            wl = sum(g.weight for g in v.groups if g.group in l_arm_ids)
            wr = sum(g.weight for g in v.groups if g.group in r_arm_ids)
            if wl > 0.25 or (v.co.z > 0.84 and v.co.y > 0.175):
                vg_al.add([v.index], 1.0, "REPLACE")
            elif wr > 0.25 or (v.co.z > 0.84 and v.co.y < -0.175):
                vg_ar.add([v.index], 1.0, "REPLACE")

        arm_l_g = vg_al.index
        arm_r_g = vg_ar.index
        wrist_centers = {}
        for side_s, grp_i in ((1.0, arm_l_g), (-1.0, arm_r_g)):
            wpts = [
                v.co.copy() for v in body_obj.data.vertices
                if any(g.group == grp_i for g in v.groups) and 0.825 <= v.co.z <= 0.860
            ]
            wrist_centers[side_s] = (sum(wpts, Vector()) / len(wpts)) if wpts else Vector((0.02, side_s * 0.255, 0.842))

        bm_strip = bmesh.new()
        bm_strip.from_mesh(body_obj.data)
        df_st = bm_strip.verts.layers.deform.verify()
        del_faces = [f for f in bm_strip.faces if f.material_index in eye_idxs or f.material_index in hair_idxs]
        if del_faces:
            bmesh.ops.delete(bm_strip, geom=del_faces, context="FACES")
        del_vs = [
            v for v in bm_strip.verts
            if (v.co.z < 0.935 and arm_l_g not in v[df_st] and arm_r_g not in v[df_st])
            or ((arm_l_g in v[df_st] or arm_r_g in v[df_st]) and v.co.z < 0.835)
        ]
        if del_vs:
            bmesh.ops.delete(bm_strip, geom=del_vs, context="VERTS")
        b_open = [e for e in bm_strip.edges if e.is_boundary]
        if b_open:
            bmesh.ops.holes_fill(bm_strip, edges=b_open, sides=32)
        for f in bm_strip.faces:
            f.material_index = 0
        bmesh.ops.recalc_face_normals(bm_strip, faces=bm_strip.faces[:])
        bm_strip.to_mesh(body_obj.data)
        bm_strip.free()

        if len(body_obj.data.polygons) > 4600:
            bpy.context.view_layer.objects.active = body_obj
            m_dec = body_obj.modifiers.new("DecUpper", "DECIMATE")
            m_dec.ratio = 4400.0 / float(len(body_obj.data.polygons))
            bpy.ops.object.modifier_apply(modifier="DecUpper")
    else:
        vg_al = body_obj.vertex_groups.new(name="_arm_l")
        vg_ar = body_obj.vertex_groups.new(name="_arm_r")
        for v in body_obj.data.vertices:
            if v.co.z > 0.85 and v.co.y > 0.175:
                vg_al.add([v.index], 1.0, "REPLACE")
            elif v.co.z > 0.85 and v.co.y < -0.175:
                vg_ar.add([v.index], 1.0, "REPLACE")
        for side_s in (1.0, -1.0):
            pivot = Vector((0.0, side_s * 0.175, 1.38))
            ang = -side_s * math.radians(40.5)
            for v in body_obj.data.vertices:
                ay = v.co.y * side_s
                if ay > 0.165 and v.co.z > 0.85:
                    t = max(0.0, min(1.0, (ay - 0.165) / 0.12))
                    t = t * t * (3.0 - 2.0 * t)
                    r_cur = Matrix.Rotation(ang * t, 3, "X")
                    v.co = pivot + r_cur @ (v.co - pivot)
        wrist_centers = {}
        for side_s in (1.0, -1.0):
            wpts = [v.co.copy() for v in body_obj.data.vertices if v.co.y * side_s > 0.18 and 0.82 <= v.co.z <= 0.86]
            wrist_centers[side_s] = (sum(wpts, Vector()) / len(wpts)) if wpts else Vector((0.02, side_s * 0.255, 0.842))

    bm_s = bmesh.new()
    bm_s.from_mesh(body_obj.data)
    arm_l_g = body_obj.vertex_groups["_arm_l"].index if "_arm_l" in body_obj.vertex_groups else -1
    arm_r_g = body_obj.vertex_groups["_arm_r"].index if "_arm_r" in body_obj.vertex_groups else -1
    df_s = bm_s.verts.layers.deform.verify()
    uv_s = bm_s.loops.layers.uv.verify()
    waist_z = 0.94
    ankle_z = 0.095
    neck_z = 1.43
    if from_exported_glb:
        _add_person_legs_and_shoes(bm_s, uv_s, waist_z, ankle_z)
        _add_articulated_hand(bm_s, uv_s, wrist_centers[1.0], 1.0, arm_l_g, df_s)
        _add_articulated_hand(bm_s, uv_s, wrist_centers[-1.0], -1.0, arm_r_g, df_s)
    else:
        non_hand_verts = [
            v for v in bm_s.verts
            if (abs(v.co.y) < 0.21 or v.co.z > 0.96)
            and (v.co.z > 1.25 or (arm_l_g not in v[df_s] and arm_r_g not in v[df_s]))
        ]
        bmesh.ops.remove_doubles(bm_s, verts=non_hand_verts, dist=0.0028)
        del_low = [v for v in bm_s.verts if v.co.z < 0.935 and arm_l_g not in v[df_s] and arm_r_g not in v[df_s]]
        if del_low:
            bmesh.ops.delete(bm_s, geom=del_low, context="VERTS")
        del_h = [v for v in bm_s.verts if (arm_l_g in v[df_s] or arm_r_g in v[df_s]) and v.co.z < 0.835]
        if del_h:
            bmesh.ops.delete(bm_s, geom=del_h, context="VERTS")
        b_edges = [e for e in bm_s.edges if e.is_boundary]
        if b_edges:
            bmesh.ops.holes_fill(bm_s, edges=b_edges, sides=64)
        _add_person_legs_and_shoes(bm_s, uv_s, waist_z, ankle_z)
        _add_articulated_hand(bm_s, uv_s, wrist_centers[1.0], 1.0, arm_l_g, df_s)
        _add_articulated_hand(bm_s, uv_s, wrist_centers[-1.0], -1.0, arm_r_g, df_s)

    bm_s.verts.ensure_lookup_table()
    bm_s.normal_update()
    for v in bm_s.verts:
        p = v.co
        if 1.630 <= p.z <= 1.648 and abs(p.y) <= 0.044 and p.x > 0.095:
            v.co.x += 0.005 * smoothstep(0.095, 0.115, p.x)
        if 1.618 <= p.z <= 1.636 and 0.016 <= abs(p.y) <= 0.042 and p.x > 0.098:
            v.co.x += 0.004 * smoothstep(0.098, 0.115, p.x)
            v.co.z -= 0.002
        if 1.600 <= p.z <= 1.618 and 0.016 <= abs(p.y) <= 0.042 and p.x > 0.098:
            v.co.x -= 0.002
        if 1.576 <= p.z <= 1.632 and abs(p.y) <= 0.014 and p.x > 0.105:
            v.co.x += 0.0045 * smoothstep(0.105, 0.130, p.x)
        if 1.536 <= p.z <= 1.556 and abs(p.y) <= 0.020 and p.x > 0.100:
            lip_k = (1.0 - abs(p.z - 1.546) / 0.010) * smoothstep(0.020, 0.008, abs(p.y))
            v.co.x += 0.0018 * lip_k

    bmesh.ops.recalc_face_normals(bm_s, faces=bm_s.faces[:])
    bm_s.to_mesh(body_obj.data)
    bm_s.free()


    def make_skin_face_mat():
        sz = 1024
        base = np.full((sz, sz, 3), 0.96, dtype=np.float32)
        fine = fur_layers(sz, 101, stretch_u=28, stretch_v=28)[0]
        base *= (0.95 + 0.05 * fine[..., None])
        us = np.linspace(0.0, 1.0, sz, dtype=np.float32)[None, :]
        vs = np.linspace(0.0, 1.0, sz, dtype=np.float32)[:, None]
        brow_l = np.exp(-((us - 0.61) * 18.0) ** 2 - ((vs - 0.735) * 42.0) ** 2)
        brow_r = np.exp(-((us - 0.39) * 18.0) ** 2 - ((vs - 0.735) * 42.0) ** 2)
        brows = np.clip(brow_l + brow_r, 0.0, 1.0)
        sock_l = np.exp(-((us - 0.61) * 20.0) ** 2 - ((vs - 0.665) * 34.0) ** 2)
        sock_r = np.exp(-((us - 0.39) * 20.0) ** 2 - ((vs - 0.665) * 34.0) ** 2)
        socks = np.clip(sock_l + sock_r, 0.0, 1.0)
        nos_l = np.exp(-((us - 0.53) * 32.0) ** 2 - ((vs - 0.56) * 36.0) ** 2)
        nos_r = np.exp(-((us - 0.47) * 32.0) ** 2 - ((vs - 0.56) * 36.0) ** 2)
        nostrils = np.clip(nos_l + nos_r, 0.0, 1.0)
        cheek_l = np.exp(-((us - 0.65) * 10.0) ** 2 - ((vs - 0.54) * 14.0) ** 2)
        cheek_r = np.exp(-((us - 0.35) * 10.0) ** 2 - ((vs - 0.54) * 14.0) ** 2)
        cheeks = np.clip(cheek_l + cheek_r, 0.0, 1.0)
        lips = np.exp(-((us - 0.50) * 16.0) ** 2 - ((vs - 0.42) * 34.0) ** 2)
        face_mask = smoothstep(0.22, 0.30, us) * smoothstep(0.78, 0.70, us) * smoothstep(0.18, 0.26, vs)
        base -= brows[..., None] * face_mask[..., None] * np.array([0.52, 0.56, 0.60], dtype=np.float32)
        base -= socks[..., None] * face_mask[..., None] * np.array([0.14, 0.17, 0.19], dtype=np.float32)
        base -= nostrils[..., None] * face_mask[..., None] * np.array([0.12, 0.14, 0.15], dtype=np.float32)
        base += cheeks[..., None] * face_mask[..., None] * np.array([0.05, -0.03, -0.04], dtype=np.float32)
        base -= lips[..., None] * face_mask[..., None] * np.array([0.02, 0.11, 0.12], dtype=np.float32)
        alb = np.concatenate([np.clip(base, 0.15, 1.0), np.ones((sz, sz, 1), dtype=np.float32)], axis=-1)
        nrm = height_to_normal(fine, strength=0.6)
        rgh_v = np.clip(0.66 + (0.5 - fine) * 0.08, 0.52, 0.78)
        rgh = np.stack([rgh_v, rgh_v, rgh_v, np.ones_like(rgh_v)], axis=-1).astype(np.float32)
        m = build_pbr_material("skin", alb, nrm, rgh, rough_val=0.66, normal_str=0.30)
        m.use_backface_culling = True
        return m

    def make_cloth_mat(name, base_val, rough, n_strength, scale_u, scale_v, has_placket=False):
        sz = 1024
        noise = fur_layers(sz, abs(hash(name)) % 997, stretch_u=scale_u, stretch_v=scale_v)[0]
        h = np.clip(noise, 0.0, 1.0)
        shade = base_val * (0.93 + 0.09 * h)
        us = np.linspace(0.0, 1.0, sz, dtype=np.float32)[None, :]
        vs = np.linspace(0.0, 1.0, sz, dtype=np.float32)[:, None]
        if has_placket:
            seam = np.exp(-((us - 0.50) * 32.0) ** 2) * smoothstep(0.35, 0.55, vs)
            shade *= (1.0 - 0.14 * seam)
            hem = np.exp(-((vs - 0.06) * 28.0) ** 2)
            shade *= (1.0 - 0.10 * hem)
        else:
            seam_l = np.exp(-((us - 0.25) * 28.0) ** 2) + np.exp(-((us - 0.75) * 28.0) ** 2)
            shade *= (1.0 - 0.10 * np.clip(seam_l, 0.0, 1.0))
        alb = np.stack([shade, shade, shade, np.ones_like(shade)], axis=-1).astype(np.float32)
        nrm = height_to_normal(h, strength=n_strength)
        rgh_v = np.clip(rough + (0.5 - h) * 0.08, 0.25, 0.96)
        rgh = np.stack([rgh_v, rgh_v, rgh_v, np.ones_like(rgh_v)], axis=-1).astype(np.float32)
        m = build_pbr_material(name, alb, nrm, rgh, rough_val=rough, normal_str=0.38)
        m.use_backface_culling = True
        return m

    mat_skin   = make_skin_face_mat()
    mat_top    = make_cloth_mat("clothing_top", 0.90, 0.84, 1.2, 80, 80, has_placket=True)
    mat_bot    = make_cloth_mat("clothing_bottom", 0.88, 0.86, 1.4, 80, 80, has_placket=False)
    mat_hair   = make_cloth_mat("hair", 0.84, 0.86, 3.8, 32, 180, has_placket=False)
    mat_shoes  = make_cloth_mat("shoes", 0.22, 0.44, 1.0, 24, 24, has_placket=False)
    mat_eye    = build_eye_material("eye", (0.28, 0.46, 0.62), sclera=True, slit_pupil=False)
    mat_eye.use_backface_culling = True
    mat_top.use_backface_culling = False
    mat_bot.use_backface_culling = False
    mat_hair.use_backface_culling = False

    body_obj.data.materials.clear()
    for m in (mat_skin, mat_top, mat_bot, mat_shoes, mat_hair):
        body_obj.data.materials.append(m)

    bm = bmesh.new()
    bm.from_mesh(body_obj.data)
    uv_layer = bm.loops.layers.uv.verify()
    arm_dir_l = Vector((0.0, 0.76, -0.65)).normalized()
    arm_dir_r = Vector((0.0, -0.76, -0.65)).normalized()
    cuff_l_pt = Vector((0.0, 0.175, 1.38)) + arm_dir_l * 0.215
    cuff_r_pt = Vector((0.0, -0.175, 1.38)) + arm_dir_r * 0.215
    collar_co = Vector((0.0, 0.0, 1.454))
    collar_no = Vector((0.32, 0.0, 1.0)).normalized()
    planes = [
        ((0, 0, ankle_z), (0, 0, 1)),
        ((0, 0, waist_z), (0, 0, 1)),
        (collar_co, collar_no),
        (cuff_l_pt, arm_dir_l),
        (cuff_r_pt, arm_dir_r),
    ]
    for p_co, p_no in planes:
        bmesh.ops.bisect_plane(bm, geom=bm.verts[:] + bm.edges[:] + bm.faces[:], plane_co=p_co, plane_no=p_no)
    tri_faces = [f for f in bm.faces if any(abs(v.co.y) < 0.21 or v.co.z > 0.96 for v in f.verts)]
    if tri_faces:
        bmesh.ops.triangulate(bm, faces=tri_faces)
    bm.faces.ensure_lookup_table()
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces[:])
    arm_grp_idxs = {body_obj.vertex_groups[nm].index for nm in ("_arm_l", "_arm_r") if nm in body_obj.vertex_groups}
    dform_layer = bm.verts.layers.deform.verify()
    for f in bm.faces:
        c = f.calc_center_median()
        f.smooth = True
        in_cuff_l = (c - cuff_l_pt).dot(arm_dir_l) <= 0.0 if c.y > 0.16 else True
        in_cuff_r = (c - cuff_r_pt).dot(arm_dir_r) <= 0.0 if c.y < -0.16 else True
        below_neck = (c - collar_co).dot(collar_no) <= 0.0
        is_arm_f = any(gi in v[dform_layer] and v[dform_layer][gi] > 0.25 for v in f.verts for gi in arm_grp_idxs)
        if is_arm_f:
            slot = 1 if (in_cuff_l and in_cuff_r and c.z > waist_z) else 0
        elif c.z < ankle_z:
            slot = 3
        elif c.z <= waist_z:
            slot = 2
        elif c.z > waist_z and below_neck:
            slot = 1
        else:
            slot = 0
        f.material_index = slot
        for lp in f.loops:
            p = lp.vert.co
            if slot == 0:
                if p.z > 1.43 and p.x > -0.02:
                    ang_f = math.atan2(p.y, max(p.x, 0.02))
                    u = 0.50 + ang_f / 2.2
                    v = (p.z - 1.44) / 0.25
                    lp[uv_layer].uv = (max(0.15, min(0.85, u)), max(0.08, min(0.92, v)))
                else:
                    lp[uv_layer].uv = (0.08, 0.08)
            elif slot == 1:
                lp[uv_layer].uv = (max(0.02, min(0.98, p.y * 1.45 + 0.5)), max(0.02, min(0.98, (p.z - 0.88) / 0.58)))
            elif slot == 2:
                lp[uv_layer].uv = (max(0.02, min(0.98, (p.y + 0.25) * 2.0)), max(0.02, min(0.98, p.z / 1.0)))
            else:
                lp[uv_layer].uv = (max(0.02, min(0.98, p.x * 2.6 + 0.5)), max(0.02, min(0.98, p.z * 3.0 + 0.05)))

    for _ in range(2):
        flips = []
        for f in bm.faces:
            nbr_slots = [nf.material_index for e in f.edges for nf in e.link_faces if nf != f]
            if nbr_slots:
                best_s = max(set(nbr_slots), key=nbr_slots.count)
                if best_s != f.material_index and nbr_slots.count(best_s) >= len(nbr_slots):
                    flips.append((f, best_s))
        for f, bs in flips:
            f.material_index = bs

    scalp_sm = [v for v in bm.verts if v.co.z > 1.565 and v.co.x < 0.095]
    if scalp_sm:
        for _ in range(4):
            bmesh.ops.smooth_vert(bm, verts=scalp_sm, factor=0.50, use_axis_x=True, use_axis_y=True, use_axis_z=True)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces[:])
    bvh_head = BVHTree.FromBMesh(bm)
    skull_ctr = Vector((0.022, 0.0, 1.608))
    def hair_phi_max(th):
        cx_u = math.cos(th); cy_u = math.sin(th)
        f_front = smoothstep(-0.25, 0.55, cx_u)
        f_ear = math.exp(-((cx_u - 0.02) / 0.24) ** 2) * smoothstep(0.66, 0.90, abs(cy_u))
        sideburn = 0.12 * math.exp(-((cx_u - 0.30) / 0.16) ** 2) * smoothstep(0.58, 0.88, abs(cy_u))
        part_wave = 0.020 * math.sin((cy_u - 0.22) * 3.0) * f_front
        return math.pi * (0.58 - 0.22 * f_front - 0.05 * f_ear) + sideburn + part_wave

    def hair_ray_dir(phi, th):
        return Vector((math.sin(phi) * math.cos(th), math.sin(phi) * math.sin(th), math.cos(phi))).normalized()

    nu_h, nv_h = 48, 16
    rim_min_z = [math.cos(hair_phi_max((2.0 * math.pi * iu) / nu_h)) for iu in range(nu_h)]
    hair_samples = []
    for iv in range(nv_h + 1):
        row_s = []
        for iu in range(nu_h):
            th = (2.0 * math.pi * iu) / nu_h
            phi = math.pi * 0.02 + (iv / nv_h) * (hair_phi_max(th) - math.pi * 0.02)
            d_ray = hair_ray_dir(phi, th)
            loc, _, _, _ = bvh_head.ray_cast(skull_ctr, d_ray, 0.26)
            cranium_pt = skull_ctr + Vector((d_ray.x * 0.088, d_ray.y * 0.075, d_ray.z * 0.072))
            base_pt = loc.lerp(cranium_pt, 0.45) if loc is not None else cranium_pt
            if abs(base_pt.y) > 0.080:
                base_pt.y = math.copysign(0.080, base_pt.y)
            row_s.append((phi, d_ray, base_pt))
        hair_samples.append(row_s)

    for v in bm.verts:
        if v.co.z > 1.560 and v.co.x < 0.092:
            dv = v.co - skull_ctr
            if dv.length > 0.03:
                d_v = dv.normalized()
                th_v = math.atan2(d_v.y, d_v.x) % (2.0 * math.pi)
                iu_f = (th_v / (2.0 * math.pi)) * nu_h
                iu0 = int(iu_f) % nu_h
                iu1 = (iu0 + 1) % nu_h
                t_iu = iu_f - int(iu_f)
                min_dz = rim_min_z[iu0] * (1.0 - t_iu) + rim_min_z[iu1] * t_iu
                if d_v.z > min_dz - 0.03:
                    k_rec = smoothstep(min_dz - 0.03, min_dz + 0.08, d_v.z)
                    v.co -= d_v * (0.022 * k_rec)

    hair_faces = []
    h_rings = []
    for iv in range(nv_h + 1):
        ring = []
        for iu in range(nu_h):
            th = (2.0 * math.pi * iu) / nu_h
            phi, d_ray, base_pt = hair_samples[iv][iu]
            taper_rim = smoothstep(float(nv_h), float(nv_h) * 0.48, float(iv))
            crown_vol = 0.014 * smoothstep(math.pi * 0.52, math.pi * 0.04, phi) * (0.78 + 0.22 * math.cos(th))
            thick = 0.005 + (0.014 + crown_vol) * taper_rim
            ridge = 0.0018 * (0.5 + 0.5 * math.sin(th * 6.0 + phi * 3.0)) * math.sin(phi) * taper_rim
            pt = base_pt + d_ray * (thick + ridge)
            v = bm.verts.new(pt)
            ring.append((v, iu / float(nu_h), iv / float(nv_h)))
        h_rings.append(ring)
    for iv in range(nv_h):
        r0, r1 = h_rings[iv], h_rings[iv + 1]
        for iu in range(nu_h):
            iun = (iu + 1) % nu_h
            f = bm.faces.new((r0[iu][0], r1[iu][0], r1[iun][0], r0[iun][0]))
            f.material_index = 4
            f.smooth = True
            for lp, pt in zip(f.loops, (r0[iu], r1[iu], r1[iun], r0[iun])):
                lp[uv_layer].uv = (pt[1], pt[2])
            hair_faces.append(f)
    top_pole = bm.verts.new((sum((pt[0].co for pt in h_rings[0]), Vector()) / len(h_rings[0])) + Vector((0.0, 0.0, 0.002)))
    for iu in range(nu_h):
        iun = (iu + 1) % nu_h
        f = bm.faces.new((top_pole, h_rings[0][iu][0], h_rings[0][iun][0]))
        f.material_index = 4
        f.smooth = True
        for lp in f.loops:
            lp[uv_layer].uv = (0.5, 0.05)
        hair_faces.append(f)
    bot_pole = bm.verts.new(skull_ctr)
    for iu in range(nu_h):
        iun = (iu + 1) % nu_h
        f = bm.faces.new((h_rings[-1][iu][0], bot_pole, h_rings[-1][iun][0]))
        f.material_index = 4
        f.smooth = True
        for lp in f.loops:
            lp[uv_layer].uv = (0.5, 0.95)
        hair_faces.append(f)
    bmesh.ops.recalc_face_normals(bm, faces=hair_faces)

    bm.normal_update()
    seam_edges = [
        e for e in bm.edges
        if len(e.link_faces) == 2
        and e.link_faces[0].material_index != e.link_faces[1].material_index
    ]
    seam_verts_set = {v for e in seam_edges for v in e.verts}
    seam_ring = set(seam_verts_set)
    for sv in seam_verts_set:
        for se in sv.link_edges:
            seam_ring.add(se.other_vert(sv))
    if seam_ring:
        for _ in range(3):
            bmesh.ops.smooth_vert(bm, verts=list(seam_ring), factor=0.45, use_axis_x=True, use_axis_y=True, use_axis_z=True)
    bm.normal_update()
    for v in list(bm.verts):
        if v.link_faces:
            mats = {f.material_index for f in v.link_faces}
            if mats == {1}:
                hem_k = smoothstep(waist_z, waist_z + 0.06, v.co.z)
                col_k = smoothstep(1.45, 1.41, v.co.z)
                cuff_k = smoothstep(0.32, 0.24, abs(v.co.y)) if abs(v.co.y) > 0.22 else 1.0
                v.co += v.normal * (0.0045 * hem_k * col_k * cuff_k)
            elif mats == {2}:
                v.co += v.normal * (0.005 * smoothstep(waist_z + 0.01, waist_z - 0.05, v.co.z) * smoothstep(ankle_z - 0.01, ankle_z + 0.05, v.co.z))
            elif mats == {3}:
                v.co += v.normal * (0.003 * smoothstep(ankle_z + 0.01, ankle_z - 0.04, v.co.z))
    sh_fix = [v for v in bm.verts if 1.24 < v.co.z < 1.45 and 0.08 < abs(v.co.y) < 0.25]
    if sh_fix:
        for _ in range(4):
            bmesh.ops.smooth_vert(bm, verts=sh_fix, factor=0.50, use_axis_x=True, use_axis_y=True, use_axis_z=True)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces[:])

    bm.to_mesh(body_obj.data)
    bm.free()

    for eo in eye_objs:
        eo.data.materials.clear()
        eo.data.materials.append(mat_eye)
        bm_e = bmesh.new()
        bm_e.from_mesh(eo.data)
        uv_e = bm_e.loops.layers.uv.verify()
        ec = sum((v.co for v in bm_e.verts), Vector()) / max(len(bm_e.verts), 1)
        for v in bm_e.verts:
            v.co = ec + (v.co - ec) * 0.88 + Vector((0.001, 0.0, 0.0))
        ec.x += 0.001
        for f in bm_e.faces:
            f.smooth = True
            for lp in f.loops:
                d = (lp.vert.co - ec).normalized()
                ang = math.acos(max(-1.0, min(1.0, d.x)))
                phi = math.atan2(d.z, d.y)
                rr = (ang / math.pi) * 0.95
                lp[uv_e].uv = (max(0.02, min(0.98, 0.5 + rr * math.cos(phi) * 0.5)), max(0.02, min(0.98, 0.5 + rr * math.sin(phi) * 0.5)))
        bm_e.to_mesh(eo.data)
        bm_e.free()

    if eye_objs:
        bpy.ops.object.select_all(action="DESELECT")
        for o in [body_obj] + eye_objs:
            o.select_set(True)
        bpy.context.view_layer.objects.active = body_obj
        bpy.ops.object.join()
    elif extracted_eye_specs is not None:
        lc_e, rc_e, r_e = extracted_eye_specs
        add_uv_sphere_eyes(
            body_obj,
            None,
            lc_e + Vector((0.005, 0.0, 0.0)),
            rc_e + Vector((0.005, 0.0, 0.0)),
            Vector((1.0, 0.14, 0.0)).normalized(),
            Vector((1.0, -0.14, 0.0)).normalized(),
            r_e,
            mat_eye,
            embed_frac=0.40,
            gaze_override=(Vector((1.0, 0.0, 0.0)), Vector((1.0, 0.0, 0.0))),
        )
    person_obj = body_obj
    person_obj.name = "person"
    uv_all = person_obj.data.uv_layers.active
    if uv_all is not None:
        for luv in uv_all.data:
            luv.uv.x = max(0.015, min(0.985, luv.uv.x))
            luv.uv.y = max(0.015, min(0.985, luv.uv.y))
    for m in person_obj.data.materials:
        if m:
            m.name = re.sub(r"\.\d{3}$", "", m.name)

    pvs = [v.co.copy() for v in person_obj.data.vertices]
    def bp_avg(z0, z1, y0=-9, y1=9, fallback=(0,0,0)):
        pts = [v for v in pvs if z0 <= v.z <= z1 and y0 <= v.y <= y1]
        return sum(pts, Vector()) / len(pts) if pts else Vector(fallback)

    hip_c   = bp_avg(0.86, 0.98, -0.14, 0.14, (0, 0, 0.92))
    sp_c    = bp_avg(1.04, 1.14, -0.14, 0.14, (0, 0, 1.09))
    ch_c    = bp_avg(1.22, 1.32, -0.14, 0.14, (0, 0, 1.26))
    nk_c    = bp_avg(1.38, 1.46, -0.08, 0.08, (0, 0, 1.41))
    hd_c    = bp_avg(1.48, 1.58, -0.09, 0.09, (0, 0, 1.52))
    hd_top  = Vector((hd_c.x, 0.0, 1.64))

    def leg_col(is_l):
        y0, y1 = (0.01, 0.25) if is_l else (-0.25, -0.01)
        th = bp_avg(0.84, 0.94, y0, y1, (0, 0.09 if is_l else -0.09, 0.89))
        kn = bp_avg(0.45, 0.52, y0, y1, (0, 0.09 if is_l else -0.09, 0.48))
        an = bp_avg(0.05, 0.10, y0, y1, (0, 0.09 if is_l else -0.09, 0.07))
        toe = Vector((an.x + 0.14, an.y, an.z))
        return th, kn, an, toe

    def arm_col(is_l):
        s_y = 1.0 if is_l else -1.0
        sh = bp_avg(1.33, 1.42, (0.16 if is_l else -0.24), (0.24 if is_l else -0.16), (0.0, s_y * 0.20, 1.37))
        pts_arm = sorted([v for v in pvs if v.z > 0.68 and v.y * s_y > 0.19], key=lambda v: v.z)
        hn = (sum(pts_arm[:6], Vector()) / min(len(pts_arm), 6)) if pts_arm else Vector((0.02, s_y * 0.24, 0.72))
        def snap_near(guess):
            near = [v for v in pvs if v.y * s_y > 0.18 and (v - guess).length < 0.08]
            return (sum(near, Vector()) / len(near)) if near else guess
        el = snap_near(sh.lerp(hn, 0.45))
        wr = snap_near(sh.lerp(hn, 0.83))
        return sh, el, wr, hn

    th_l, kn_l, an_l, toe_l = leg_col(True)
    th_r, kn_r, an_r, toe_r = leg_col(False)
    sh_l, el_l, wr_l, hn_l  = arm_col(True)
    sh_r, el_r, wr_r, hn_r  = arm_col(False)

    bones = [
        {"name": "root",       "parent_name": None,         "head": hip_c, "tail": sp_c - hip_c},
        {"name": "spine",      "parent_name": "root",       "head": sp_c,  "tail": ch_c - sp_c},
        {"name": "chest",      "parent_name": "spine",      "head": ch_c,  "tail": nk_c - ch_c},
        {"name": "neck",       "parent_name": "chest",      "head": nk_c,  "tail": hd_c - nk_c},
        {"name": "head",       "parent_name": "neck",       "head": hd_c,  "tail": hd_top - hd_c},
        {"name": "upperarm_l", "parent_name": "chest",      "head": sh_l,  "tail": el_l - sh_l},
        {"name": "forearm_l",  "parent_name": "upperarm_l", "head": el_l,  "tail": wr_l - el_l},
        {"name": "hand_l",     "parent_name": "forearm_l",  "head": wr_l,  "tail": hn_l - wr_l},
        {"name": "upperarm_r", "parent_name": "chest",      "head": sh_r,  "tail": el_r - sh_r},
        {"name": "forearm_r",  "parent_name": "upperarm_r", "head": el_r,  "tail": wr_r - el_r},
        {"name": "hand_r",     "parent_name": "forearm_r",  "head": wr_r,  "tail": hn_r - wr_r},
        {"name": "thigh_l",    "parent_name": "root",       "head": th_l,  "tail": kn_l - th_l},
        {"name": "shin_l",     "parent_name": "thigh_l",    "head": kn_l,  "tail": an_l - kn_l},
        {"name": "foot_l",     "parent_name": "shin_l",     "head": an_l,  "tail": toe_l - an_l},
        {"name": "thigh_r",    "parent_name": "root",       "head": th_r,  "tail": kn_r - th_r},
        {"name": "shin_r",     "parent_name": "thigh_r",    "head": kn_r,  "tail": an_r - kn_r},
        {"name": "foot_r",     "parent_name": "shin_r",     "head": an_r,  "tail": toe_r - an_r},
    ]
    by_name = {b["name"]: i for i, b in enumerate(bones)}
    arm_obj = create_armature(bones)

    n_v = len(person_obj.data.vertices)
    v_coords = np.array([[v.co.x, v.co.y, v.co.z] for v in person_obj.data.vertices], dtype=np.float32)
    arm_l_idx = person_obj.vertex_groups["_arm_l"].index if "_arm_l" in person_obj.vertex_groups else -1
    arm_r_idx = person_obj.vertex_groups["_arm_r"].index if "_arm_r" in person_obj.vertex_groups else -1
    v_arm = np.zeros(n_v, dtype=np.int8)
    for vi in range(n_v):
        for g in person_obj.data.vertices[vi].groups:
            if g.group == arm_l_idx and g.weight > 0.25:
                v_arm[vi] = 1
            elif g.group == arm_r_idx and g.weight > 0.25:
                v_arm[vi] = -1

    pos_to_uid = {}; v_to_uid = np.empty(n_v, dtype=np.int32); uid_coords = []
    for vi in range(n_v):
        k = (round(float(v_coords[vi,0]),5), round(float(v_coords[vi,1]),5), round(float(v_coords[vi,2]),5))
        uid = pos_to_uid.get(k)
        if uid is None:
            uid = len(uid_coords); pos_to_uid[k] = uid; uid_coords.append(v_coords[vi])
        v_to_uid[vi] = uid
    n_u = len(uid_coords)
    uid_arm = np.zeros(n_u, dtype=np.int8)
    for vi in range(n_v):
        if v_arm[vi] != 0:
            uid_arm[v_to_uid[vi]] = v_arm[vi]
    adj_sets = [set() for _ in range(n_u)]
    for e in person_obj.data.edges:
        ua, ub = int(v_to_uid[e.vertices[0]]), int(v_to_uid[e.vertices[1]])
        if ua != ub:
            if uid_arm[ua] != uid_arm[ub] and (uid_coords[ua][2] < 1.22 or uid_coords[ub][2] < 1.22):
                continue
            if uid_coords[ua][2] < 0.86 and (uid_coords[ua][1] >= 0.0) != (uid_coords[ub][1] >= 0.0):
                continue
            adj_sets[ua].add(ub); adj_sets[ub].add(ua)
    adj = [[(ub, float(np.linalg.norm(uid_coords[ua] - uid_coords[ub]))) for ub in adj_sets[ua]] for ua in range(n_u)]

    def proj_t(p, a, b):
        ab = b - a
        l2 = ab.dot(ab)
        if l2 < 1e-8:
            return 0.0
        return max(0.0, min(1.0, (p - a).dot(ab) / l2))

    kn_z = 0.5 * (kn_l.z + kn_r.z)
    an_z = 0.5 * (an_l.z + an_r.z)
    hip_z = hip_c.z
    u_arr = np.zeros((n_u, len(bones)), dtype=np.float32)
    for ui in range(n_u):
        p = Vector(uid_coords[ui])
        ua = int(uid_arm[ui])
        if ua != 0:
            sfx = "_l" if ua == 1 else "_r"
            sh, el, wr, hn = (sh_l, el_l, wr_l, hn_l) if ua == 1 else (sh_r, el_r, wr_r, hn_r)
            d_el = (p - el).dot((el - sh).normalized())
            d_wr = (p - wr).dot((wr - el).normalized())
            if d_el < 0.0:
                w_el = smoothstep(-0.07, 0.07, d_el)
                u_arr[ui, by_name["upperarm" + sfx]] = 1.0 - w_el
                u_arr[ui, by_name["forearm" + sfx]] = w_el
            elif d_wr < 0.0:
                w_el = smoothstep(-0.07, 0.07, d_el)
                w_wr = smoothstep(-0.05, 0.05, d_wr)
                u_arr[ui, by_name["upperarm" + sfx]] = 1.0 - w_el
                u_arr[ui, by_name["forearm" + sfx]] = max(0.0, w_el - w_wr)
                u_arr[ui, by_name["hand" + sfx]] = w_wr
            else:
                w_wr = smoothstep(-0.05, 0.05, d_wr)
                u_arr[ui, by_name["forearm" + sfx]] = 1.0 - w_wr
                u_arr[ui, by_name["hand" + sfx]] = w_wr
            sh_blend = smoothstep(0.24, 0.16, abs(p.y)) * smoothstep(1.25, 1.37, p.z)
            if sh_blend > 1e-4:
                u_arr[ui] *= (1.0 - sh_blend * 0.55)
                u_arr[ui, by_name["chest"]] += sh_blend * 0.55
        else:
            side = "_l" if p.y >= 0.0 else "_r"
            if p.z <= an_z - 0.015:
                u_arr[ui, by_name["foot" + side]] = 1.0
            elif p.z <= kn_z - 0.19:
                wf = 1.0 - smoothstep(an_z - 0.015, an_z + 0.18, p.z)
                u_arr[ui, by_name["foot" + side]] = wf
                u_arr[ui, by_name["shin" + side]] = 1.0 - wf
            elif p.z <= kn_z + 0.21:
                wt = smoothstep(kn_z - 0.21, kn_z + 0.21, p.z)
                u_arr[ui, by_name["shin" + side]] = 1.0 - wt
                u_arr[ui, by_name["thigh" + side]] = wt
            elif p.z <= hip_z - 0.19:
                u_arr[ui, by_name["thigh" + side]] = 1.0
            elif p.z <= hip_z + 0.11:
                wr = smoothstep(hip_z - 0.19, hip_z + 0.11, p.z)
                crotch_r = smoothstep(0.055, 0.0, abs(p.y)) * 0.55
                wr_tot = max(wr, crotch_r)
                u_arr[ui, by_name["root"]] = wr_tot
                u_arr[ui, by_name["thigh" + side]] = 1.0 - wr_tot
            elif p.z <= sp_c.z:
                ws = smoothstep(hip_z - 0.02, sp_c.z + 0.04, p.z)
                u_arr[ui, by_name["root"]] = 1.0 - ws
                u_arr[ui, by_name["spine"]] = ws
            elif p.z <= ch_c.z:
                wc = smoothstep(sp_c.z - 0.02, ch_c.z - 0.03, p.z)
                u_arr[ui, by_name["spine"]] = 1.0 - wc
                u_arr[ui, by_name["chest"]] = wc
            elif p.z <= nk_c.z:
                wn = smoothstep(ch_c.z + 0.05, nk_c.z + 0.02, p.z)
                u_arr[ui, by_name["chest"]] = 1.0 - wn
                u_arr[ui, by_name["neck"]] = wn
            elif p.z <= hd_c.z + 0.05:
                wh = smoothstep(nk_c.z - 0.02, hd_c.z + 0.05, p.z)
                u_arr[ui, by_name["neck"]] = 1.0 - wh
                u_arr[ui, by_name["head"]] = wh
            else:
                u_arr[ui, by_name["head"]] = 1.0
            if p.z > 1.22 and abs(p.y) > 0.14:
                w_arm = smoothstep(0.14, 0.23, abs(p.y)) * smoothstep(1.22, 1.36, p.z) * 0.42
                if w_arm > 1e-4:
                    u_arr[ui] *= (1.0 - w_arm)
                    u_arr[ui, by_name["upperarm_l" if p.y >= 0.0 else "upperarm_r"]] += w_arm
    for _ in range(5):
        nxt = u_arr * 0.56
        for ui in range(n_u):
            if adj[ui]:
                nxt[ui] += (sum(u_arr[nb] for nb, _ in adj[ui]) / len(adj[ui])) * 0.44
            else:
                nxt[ui] = u_arr[ui]
        u_arr = nxt
    for ui in range(n_u):
        p = Vector(uid_coords[ui])
        ua = int(uid_arm[ui])
        if ua == 0:
            for bi, b in enumerate(bones):
                bn = b["name"]
                if ("arm" in bn or "hand" in bn) and (p.z < 1.20 or "forearm" in bn or "hand" in bn):
                    u_arr[ui, bi] = 0.0
        else:
            for bi, b in enumerate(bones):
                bn = b["name"]
                if "thigh" in bn or "shin" in bn or "foot" in bn or (ua == 1 and bn.endswith("_r")) or (ua == -1 and bn.endswith("_l")):
                    u_arr[ui, bi] = 0.0
        if p.y >= 0.004:
            for bi, b in enumerate(bones):
                if b["name"].endswith("_r"):
                    u_arr[ui, bi] = 0.0
        elif p.y <= -0.004:
            for bi, b in enumerate(bones):
                if b["name"].endswith("_l"):
                    u_arr[ui, bi] = 0.0
        if p.z < an_z - 0.03:
            u_arr[ui] = 0.0
            u_arr[ui, by_name["foot_l" if p.y >= 0.0 else "foot_r"]] = 1.0
            continue
        if p.z > hd_c.z + 0.025:
            u_arr[ui] = 0.0
            u_arr[ui, by_name["head"]] = 1.0
            continue
        if p.z < kn_z - 0.12:
            for bi, b in enumerate(bones):
                if "thigh" in b["name"]:
                    u_arr[ui, bi] = 0.0
        if p.z > hip_z + 0.09:
            for bi, b in enumerate(bones):
                if "thigh" in b["name"] or "shin" in b["name"] or "foot" in b["name"]:
                    u_arr[ui, bi] = 0.0
        s = float(u_arr[ui].sum())
        if s > 1e-6:
            u_arr[ui] /= s
        else:
            u_arr[ui, by_name["chest" if p.z > 1.1 else "root"]] = 1.0
    person_obj.vertex_groups.clear()
    vgs = [person_obj.vertex_groups.new(name=b["name"]) for b in bones]
    for vi in range(n_v):
        row = u_arr[v_to_uid[vi]]; idx = np.argsort(-row)[:4]
        vals = [(int(i), float(row[i])) for i in idx if row[i] > 1e-4] or [(0, 1.0)]
        tot = sum(w for _, w in vals)
        for bi, w in vals: vgs[bi].add([vi], w / tot, "REPLACE")

    person_obj.parent = arm_obj
    mod = person_obj.modifiers.new("Armature", "ARMATURE")
    mod.object = arm_obj

    used_imgs = set()
    for m in person_obj.data.materials:
        if m and m.use_nodes:
            for n in m.node_tree.nodes:
                if n.type == "TEX_IMAGE" and n.image:
                    used_imgs.add(n.image.name)
    for im in list(bpy.data.images):
        if im.name not in used_imgs:
            bpy.data.images.remove(im)

    author_animations("person", arm_obj, person_obj, "biped", bones, by_name, 1.72)

    while len(person_obj.data.color_attributes) > 0:
        person_obj.data.color_attributes.remove(person_obj.data.color_attributes[0])
    person_obj.data.validate(clean_customdata=False)

    bpy.ops.object.select_all(action="DESELECT")
    arm_obj.select_set(True)
    person_obj.select_set(True)
    bpy.context.view_layer.objects.active = arm_obj
    bpy.ops.export_scene.gltf(
        filepath=out_glb,
        export_format="GLB",
        use_selection=True,
        export_yup=True,
        export_texcoords=True,
        export_normals=True,
        export_tangents=False,
        export_materials="EXPORT",
        export_image_format="AUTO",
        export_skins=True,
        export_influence_nb=4,
        export_all_influences=False,
        export_def_bones=False,
        export_leaf_bone=False,
        export_animations=True,
        export_nla_strips=True,
        export_animation_mode="ACTIONS",
        export_anim_slide_to_zero=True,
        export_reset_pose_bones=True,
        export_rest_position_armature=True,
        export_optimize_animation_size=False,
        export_apply=False,
    )
    tris = sum(len(p.vertices) - 2 for p in person_obj.data.polygons)
    print(f"PERSON EXPORTED tris={tris} bytes={os.path.getsize(out_glb)} mats={[m.name for m in person_obj.data.materials]}")


def main():
    only = set(sys.argv[sys.argv.index("--") + 1:]) if "--" in sys.argv else None
    for sp in TRANSFORMS:
        if only is None or sp in only:
            rig_species(sp)
    if only is None or "person" in only:
        build_person(os.path.join(SRC_DIR, "person.glb"), os.path.join(OUT_DIR, "person.glb"))

if __name__ == "__main__":
    main()
