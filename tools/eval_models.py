import argparse
import glob
import io
import json
import math
import os
import re
import struct
import subprocess
import sys
import tomllib
from pathlib import Path

import numpy as np

if "--blender-render" not in sys.argv:
    from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
MODELS_DIR = ROOT / "assets" / "models"
BLENDER_EXE = Path(r"C:\Program Files\Blender Foundation\Blender 5.3\blender.exe")

CTYPES = {
    5120: np.int8,
    5121: np.uint8,
    5122: np.int16,
    5123: np.uint16,
    5125: np.uint32,
    5126: np.float32,
}
NCOMP = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}

BASE_REQUIRED_CLIPS = [
    "idle",
    "walk",
    "run",
    "crouch",
    "climb",
    "climb_down",
    "jump",
    "eat",
    "sleep",
    "swim",
    "warn",
    "attack",
    "hit",
    "sit",
]

SPECIES_EXTRA_CLIPS = {
    "carrion_crow": ["fly", "perch"],
    "feral_pigeon": ["fly", "perch"],
    "house_sparrow": ["fly", "perch"],
    "european_hedgehog": ["curl"],
    "virginia_opossum": ["play_dead"],
    "striped_skunk": ["spray"],
}

STRUCTURAL_BONE_ALLOW_ZERO = {"root", "shoulder_l", "shoulder_r"}
ATTACHMENT_SOCKET_EXACT = {"mouth"}
ATTACHMENT_SOCKET_PREFIXES = ("hand_", "grip_", "socket_", "carry_")


def is_attachment_socket(name: str) -> bool:
    return name in ATTACHMENT_SOCKET_EXACT or name.startswith(ATTACHMENT_SOCKET_PREFIXES)


def material_binds_texture(mat: dict) -> bool:
    pbr = mat.get("pbrMetallicRoughness", {})
    if any(k in pbr for k in ("baseColorTexture", "metallicRoughnessTexture")):
        return True
    if any(k in mat for k in ("normalTexture", "occlusionTexture", "emissiveTexture")):
        return True
    return False

STUDIO_KEY_NON_CHARS = [
    "flora/fern",
    "flora/log",
    "flora/tree_fan_palm_0",
    "flora/tree_weeping_0",
    "flora/rock_pile",
    "props/wheelie_bin",
    "props/wheelie_bin_open",
    "vehicles/box",
    "vehicles/bus",
    "vehicles/tram",
    "vehicles/suv",
    "furniture/bathtub",
    "furniture/rug",
    "furniture/shower",
    "furniture/toilet",
]


def read_glb(path: Path):
    data = path.read_bytes()
    if len(data) < 12 or data[:4] != b"glTF":
        raise ValueError(f"Invalid GLB header: {path}")
    off = 12
    gltf = {}
    blob = b""
    while off + 8 <= len(data):
        clen, ctype = struct.unpack("<II", data[off : off + 8])
        chunk = data[off + 8 : off + 8 + clen]
        if ctype == 0x4E4F534A:
            gltf = json.loads(chunk.decode("utf-8"))
        elif ctype == 0x004E4942:
            blob = chunk
        off += 8 + clen
    return gltf, blob


def read_accessor(gltf, blob: bytes, idx: int):
    acc = gltf["accessors"][idx]
    bv = gltf["bufferViews"][acc["bufferView"]]
    off = bv.get("byteOffset", 0) + acc.get("byteOffset", 0)
    dt = np.dtype(CTYPES[acc["componentType"]])
    nc = NCOMP[acc["type"]]
    cnt = acc["count"]
    stride = bv.get("byteStride", dt.itemsize * nc)
    if stride == dt.itemsize * nc:
        raw = np.frombuffer(blob, dtype=dt, count=cnt * nc, offset=off)
        arr = raw.reshape(cnt, nc) if nc > 1 else raw
    else:
        arr = np.vstack(
            [np.frombuffer(blob, dtype=dt, count=nc, offset=off + i * stride) for i in range(cnt)]
        )
        if nc == 1:
            arr = arr.reshape(cnt)
    if acc.get("normalized"):
        if dt == np.uint8:
            arr = arr.astype(np.float32) / 255.0
        elif dt == np.uint16:
            arr = arr.astype(np.float32) / 65535.0
    elif dt == np.float32:
        arr = arr.astype(np.float32)
    return arr


def quat_to_mat(q):
    x, y, z, w = float(q[0]), float(q[1]), float(q[2]), float(q[3])
    return np.array(
        [
            [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w), 0.0],
            [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w), 0.0],
            [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y), 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
        dtype=np.float64,
    )


def trs_mat(t, r, s):
    m = quat_to_mat(r)
    m[:3, 0] *= float(s[0])
    m[:3, 1] *= float(s[1])
    m[:3, 2] *= float(s[2])
    m[:3, 3] = t
    return m


def sample_track(ts, vs, t, is_quat=False):
    if len(ts) == 0:
        return None
    if len(ts) == 1 or t <= ts[0]:
        return vs[0].astype(np.float64)
    if t >= ts[-1]:
        return vs[-1].astype(np.float64)
    hi = int(np.searchsorted(ts, t, side="left"))
    hi = max(1, min(len(ts) - 1, hi))
    lo = hi - 1
    span = max(float(ts[hi] - ts[lo]), 1e-6)
    u = max(0.0, min(1.0, float(t - ts[lo]) / span))
    a = vs[lo].astype(np.float64)
    b = vs[hi].astype(np.float64)
    if is_quat:
        if float(np.dot(a, b)) < 0.0:
            b = -b
        out = (1.0 - u) * a + u * b
        n = float(np.linalg.norm(out))
        return out / max(n, 1e-8)
    return (1.0 - u) * a + u * b


def load_species_speeds():
    sp_toml = tomllib.loads((ROOT / "defs/sim/species.toml").read_text(encoding="utf-8"))
    bd_toml = tomllib.loads((ROOT / "defs/sim/body.toml").read_text(encoding="utf-8"))
    g = float(bd_toml["gravity"])
    fr_walk = float(bd_toml["froude_walk"])
    fr_run = float(bd_toml["froude_run"])
    fr_sneak = float(bd_toml["froude_sneak"])
    out = {}
    p = sp_toml["person"]
    p_h = 1.68
    p_hip = float(p["hip_share"]) * p_h
    out["person"] = {
        "walk": math.sqrt(fr_walk * 0.45 * g * p_hip),
        "run": math.sqrt(fr_run * g * p_hip),
        "sneak": math.sqrt(fr_sneak * 0.45 * g * p_hip),
        "length_m": p_h,
    }
    for name, k in sp_toml["kind"].items():
        hip = float(k["hip_m"])
        walk = math.sqrt(fr_walk * g * hip)
        run = max(float(k["run_mps"]), walk)
        sneak = math.sqrt(fr_sneak * g * hip)
        out[name] = {
            "walk": walk,
            "run": run,
            "sneak": sneak,
            "length_m": float(k["length_m"]),
        }
    return out


def eval_figure_rig_and_anim(gltf, blob: bytes, stem: str, sp_speeds: dict):
    skins = gltf.get("skins", [])
    if not skins:
        return {}
    sk = skins[0]
    jnodes = sk["joints"]
    n2j = {ni: i for i, ni in enumerate(jnodes)}
    jnames = [gltf["nodes"][ni].get("name", f"j_{i}") for i, ni in enumerate(jnodes)]
    n_joints = len(jnodes)
    parents = [None] * n_joints
    for pi, ni in enumerate(jnodes):
        for ch in gltf["nodes"][ni].get("children", []):
            if ch in n2j:
                parents[n2j[ch]] = pi

    rest = []
    for ni in jnodes:
        nd = gltf["nodes"][ni]
        tr = np.array(nd.get("translation", [0.0, 0.0, 0.0]), dtype=np.float64)
        rq = np.array(nd.get("rotation", [0.0, 0.0, 0.0, 1.0]), dtype=np.float64)
        sc = np.array(nd.get("scale", [1.0, 1.0, 1.0]), dtype=np.float64)
        rest.append((tr, rq, sc))

    any_counts = np.zeros(n_joints, dtype=np.int64)
    multi_blended = 0
    total_skinned_verts = 0
    for mesh in gltf.get("meshes", []):
        for prim in mesh.get("primitives", []):
            attrs = prim.get("attributes", {})
            if "JOINTS_0" not in attrs or "WEIGHTS_0" not in attrs:
                continue
            j_arr = read_accessor(gltf, blob, attrs["JOINTS_0"])
            w_arr = read_accessor(gltf, blob, attrs["WEIGHTS_0"])
            n_v = len(w_arr)
            total_skinned_verts += n_v
            mask = (w_arr > 1e-4) & (j_arr >= 0) & (j_arr < n_joints)
            if np.any(mask):
                np.add.at(any_counts, j_arr[mask].astype(np.int64), 1)
            multi_blended += int(np.sum(np.sum(w_arr > 0.05, axis=1) >= 2))

    has_children = [
        any(ch in n2j for ch in gltf["nodes"][ni].get("children", []))
        for ni in jnodes
    ]
    blended_pct = (100.0 * multi_blended / total_skinned_verts) if total_skinned_verts > 0 else 0.0
    dead_bones = [jnames[i] for i in range(n_joints) if any_counts[i] == 0]
    unintended_dead = [
        jnames[i]
        for i in range(n_joints)
        if any_counts[i] == 0
        and jnames[i] not in STRUCTURAL_BONE_ALLOW_ZERO
        and not has_children[i]
        and not is_attachment_socket(jnames[i])
    ]

    anims = {a.get("name", f"clip_{idx}"): a for idx, a in enumerate(gltf.get("animations", []))}
    req = list(BASE_REQUIRED_CLIPS) + SPECIES_EXTRA_CLIPS.get(stem, [])
    missing_clips = [c for c in req if c not in anims]

    feet = [i for i, nm in enumerate(jnames) if any(tok in nm for tok in ("foot", "paw"))]

    def fk_sample(an, t):
        chans = {}
        for ch in an.get("channels", []):
            ji = n2j.get(ch["target"].get("node"))
            if ji is None:
                continue
            smp = an["samplers"][ch["sampler"]]
            ts = read_accessor(gltf, blob, smp["input"])
            vs = read_accessor(gltf, blob, smp["output"])
            chans.setdefault(ji, {})[ch["target"]["path"]] = (ts, vs)
        wm = [None] * n_joints
        for ji in range(n_joints):
            tr, rq, sc = rest[ji][0].copy(), rest[ji][1].copy(), rest[ji][2].copy()
            c = chans.get(ji, {})
            if "translation" in c:
                v = sample_track(c["translation"][0], c["translation"][1], t, False)
                if v is not None:
                    tr = v
            if "rotation" in c:
                v = sample_track(c["rotation"][0], c["rotation"][1], t, True)
                if v is not None:
                    rq = v
            if "scale" in c:
                v = sample_track(c["scale"][0], c["scale"][1], t, False)
                if v is not None:
                    sc = v
            lm = trs_mat(tr, rq, sc)
            p = parents[ji]
            wm[ji] = lm if p is None else wm[p] @ lm
        return wm

    def fast_chan_table(an):
        chans = {}
        dur = 0.0
        for ch in an.get("channels", []):
            ji = n2j.get(ch["target"].get("node"))
            if ji is None:
                continue
            smp = an["samplers"][ch["sampler"]]
            ts = read_accessor(gltf, blob, smp["input"])
            vs = read_accessor(gltf, blob, smp["output"])
            if len(ts) > 0:
                dur = max(dur, float(ts[-1]))
            chans.setdefault(ji, {})[ch["target"]["path"]] = (ts, vs)
        return chans, dur

    def eval_clip_frames(an, n_frames=32):
        chans, dur = fast_chan_table(an)
        if dur <= 1e-4:
            return None, 0.0
        pos = np.zeros((n_frames, n_joints, 3), dtype=np.float64)
        for k in range(n_frames):
            t = (k / float(n_frames)) * dur
            wm = [None] * n_joints
            for ji in range(n_joints):
                tr, rq, sc = rest[ji][0].copy(), rest[ji][1].copy(), rest[ji][2].copy()
                c = chans.get(ji, {})
                if "translation" in c:
                    v = sample_track(c["translation"][0], c["translation"][1], t, False)
                    if v is not None:
                        tr = v
                if "rotation" in c:
                    v = sample_track(c["rotation"][0], c["rotation"][1], t, True)
                    if v is not None:
                        rq = v
                if "scale" in c:
                    v = sample_track(c["scale"][0], c["scale"][1], t, False)
                    if v is not None:
                        sc = v
                lm = trs_mat(tr, rq, sc)
                p = parents[ji]
                wm[ji] = lm if p is None else wm[p] @ lm
                pos[k, ji] = wm[ji][:3, 3]
        return pos, dur

    min_joint_y_all = float("inf")
    for cname, an in anims.items():
        pos, dur = eval_clip_frames(an, 16)
        if pos is not None:
            min_joint_y_all = min(min_joint_y_all, float(pos[:, :, 1].min()))

    locomotion = {}
    sim_sp = sp_speeds.get(stem, {})
    for cname in ("walk", "run", "crouch"):
        if cname not in anims or not feet:
            continue
        pos, dur = eval_clip_frames(anims[cname], 32)
        if pos is None or dur <= 1e-4:
            continue
        dt = dur / 32.0
        fpos = pos[:, feet, :]
        dx_per_foot = fpos[:, :, 0].max(axis=0) - fpos[:, :, 0].min(axis=0)
        max_dx = float(dx_per_foot.max())
        unit50 = 2.0 * max_dx / dur
        stance_vxs = []
        stance_v_means = []
        duty_est = []
        min_y_clip = float(fpos[:, :, 1].min())
        for fi in range(len(feet)):
            ys = fpos[:, fi, 1]
            xs = fpos[:, fi, 0]
            ymin = float(ys.min())
            ymax = float(ys.max())
            thr = ymin + 0.15 * max(ymax - ymin, 1e-4)
            in_st = ys <= thr
            duty_est.append(float(np.mean(in_st)))
            vxs = []
            for k in range(32):
                kn = (k + 1) % 32
                if in_st[k] and in_st[kn]:
                    vx = -(xs[kn] - xs[k]) / dt
                    vxs.append(vx)
            if vxs:
                m_vx = float(np.mean(vxs))
                stance_v_means.append(m_vx)
                if m_vx > 1e-4:
                    for vx in vxs:
                        stance_vxs.append(abs(vx - m_vx) / m_vx * 100.0)
        mean_duty = float(np.mean(duty_est)) if duty_est else 0.5
        mean_vx_all = float(np.mean([v for v in stance_v_means if v > 0])) if stance_v_means else unit50
        max_drift_pct = float(max(stance_vxs)) if stance_vxs else 100.0
        unit_duty = max_dx / max(mean_duty * dur, 1e-4)
        sim_key = "sneak" if cname == "crouch" else cname
        sim_mps = sim_sp.get(sim_key)
        rate_vs_duty = (sim_mps / unit_duty) if (sim_mps and unit_duty > 1e-4) else None
        rate_vs_unit50 = (sim_mps / unit50) if (sim_mps and unit50 > 1e-4) else None
        locomotion[cname] = {
            "dur_s": round(dur, 4),
            "max_dx_m": round(max_dx, 4),
            "duty": round(mean_duty, 3),
            "unit50_mps": round(unit50, 4),
            "unit_duty_mps": round(unit_duty, 4),
            "mean_stance_vx_mps": round(mean_vx_all, 4),
            "stance_drift_pct": round(max_drift_pct, 2),
            "sim_speed_mps": round(sim_mps, 3) if sim_mps else None,
            "rate_vs_duty": round(rate_vs_duty, 3) if rate_vs_duty else None,
            "rate_vs_unit50": round(rate_vs_unit50, 3) if rate_vs_unit50 else None,
            "min_foot_y_m": round(min_y_clip, 4),
        }

    return {
        "joints": n_joints,
        "clips": sorted(anims.keys()),
        "missing_clips": missing_clips,
        "skin_blended_pct": round(blended_pct, 2),
        "dead_bones": dead_bones,
        "unintended_dead_bones": unintended_dead,
        "min_joint_y_m": round(min_joint_y_all, 4) if math.isfinite(min_joint_y_all) else None,
        "locomotion": locomotion,
    }


def eval_glb(path: Path, cat: str, sp_speeds: dict):
    gltf, blob = read_glb(path)
    stem = path.stem
    tris = 0
    verts = 0
    has_uv = False
    missing_textured_uv = False
    gltf_mats = gltf.get("materials", [])
    bmin = np.array([float("inf")] * 3, dtype=np.float64)
    bmax = np.array([float("-inf")] * 3, dtype=np.float64)

    for mesh in gltf.get("meshes", []):
        for prim in mesh.get("primitives", []):
            attrs = prim.get("attributes", {})
            if "POSITION" in attrs:
                pos = read_accessor(gltf, blob, attrs["POSITION"]).astype(np.float64)
                verts += len(pos)
                if len(pos) > 0:
                    bmin = np.minimum(bmin, pos.min(axis=0))
                    bmax = np.maximum(bmax, pos.max(axis=0))
            if "indices" in prim:
                idx = read_accessor(gltf, blob, prim["indices"])
                tris += len(idx) // 3
            elif "POSITION" in attrs:
                tris += len(pos) // 3
            mat_idx = prim.get("material")
            binds_tex = (
                mat_idx is not None
                and 0 <= mat_idx < len(gltf_mats)
                and material_binds_texture(gltf_mats[mat_idx])
            )
            if "TEXCOORD_0" in attrs:
                has_uv = True
            elif binds_tex:
                missing_textured_uv = True

    dims = (bmax - bmin).tolist() if np.all(np.isfinite(bmin)) else [0.0, 0.0, 0.0]
    mats = [m.get("name", "") for m in gltf.get("materials", [])]
    bad_eye_mats = [
        m for m in mats
        if "eye" in m.lower() and (re.search(r"\.\d{3}$", m) or (m.lower() != "eye" and not m.lower().endswith("_eye")))
    ]

    imgs = gltf.get("images", [])
    img_dims = []
    img_formats = []
    for im in imgs:
        bvi = im.get("bufferView")
        if bvi is not None:
            bv = gltf["bufferViews"][bvi]
            off = bv.get("byteOffset", 0)
            ln = bv["byteLength"]
            raw = blob[off : off + ln]
            try:
                pil_im = Image.open(io.BytesIO(raw))
                img_dims.append(min(pil_im.size))
                img_formats.append(pil_im.format or im.get("mimeType", ""))
            except Exception:
                img_formats.append(im.get("mimeType", "err"))
        else:
            img_formats.append(im.get("mimeType", "ext"))

    entry = {
        "rel": f"{cat}/{path.name}",
        "cat": cat,
        "name": stem,
        "bytes": path.stat().st_size,
        "tris": int(tris),
        "verts": int(verts),
        "has_uv": bool(has_uv),
        "missing_textured_uv": bool(missing_textured_uv),
        "imgs": len(imgs),
        "min_img_dim": int(min(img_dims)) if img_dims else 0,
        "img_formats": sorted(set(img_formats)),
        "materials": mats,
        "bad_eye_mats": bad_eye_mats,
        "bbox_min": [round(float(x), 4) for x in bmin] if np.all(np.isfinite(bmin)) else [0.0, 0.0, 0.0],
        "bbox_max": [round(float(x), 4) for x in bmax] if np.all(np.isfinite(bmax)) else [0.0, 0.0, 0.0],
        "dims": [round(float(x), 4) for x in dims],
    }

    if cat == "figures":
        entry["figure"] = eval_figure_rig_and_anim(gltf, blob, stem, sp_speeds)

    issues = []
    warnings = []
    if missing_textured_uv:
        issues.append("missing_uv")
    if bad_eye_mats:
        issues.append(f"bad_eye_mats:{bad_eye_mats}")

    if cat == "figures":
        fig = entry["figure"]
        if fig.get("missing_clips"):
            issues.append(f"missing_clips:{fig['missing_clips']}")
        if fig.get("unintended_dead_bones"):
            issues.append(f"dead_bones:{fig['unintended_dead_bones']}")
        for lk in ("walk", "run", "crouch"):
            lm = fig.get("locomotion", {}).get(lk)
            if lm and lm["stance_drift_pct"] > 10.0:
                warnings.append(f"{lk}_drift:{lm['stance_drift_pct']}%")
    elif cat == "vehicles":
        if entry["imgs"] < 1:
            issues.append("no_images")
    elif cat == "furniture":
        if entry["imgs"] < 1:
            issues.append("no_images")
    elif cat == "flora":
        if stem == "fern":
            if dims[0] > 1.30 or dims[2] > 1.30 or dims[1] < 0.35 or dims[1] > 0.75:
                issues.append(f"fern_dims:{entry['dims']}")
    elif cat == "props":
        if stem == "wheelie_bin" and not (1.00 <= dims[1] <= 1.14):
            issues.append(f"wheelie_bin_height:{dims[1]}")
        elif stem == "wheelie_bin_open" and not (1.35 <= dims[1] <= 1.65):
            issues.append(f"wheelie_bin_open_height:{dims[1]}")

    entry["issues"] = issues
    entry["warnings"] = warnings
    entry["passed"] = len(issues) == 0
    return entry


def render_studio_turntables(out_dir: Path):
    out_dir.mkdir(parents=True, exist_ok=True)
    targets = []
    for p in sorted((MODELS_DIR / "figures").glob("*.glb")):
        targets.append(f"figures/{p.stem}")
    for rel in STUDIO_KEY_NON_CHARS:
        if (MODELS_DIR / f"{rel}.glb").exists():
            targets.append(rel)

    cmd = [
        str(BLENDER_EXE),
        "-b",
        "--factory-startup",
        "--python",
        str(Path(__file__).resolve()),
        "--",
        "--blender-render",
        str(out_dir.resolve()),
        *targets,
    ]
    subprocess.run(cmd, check=True)
    angles = ["front", "side", "three_quarter", "back"]
    for rel in targets:
        slug = rel.replace("/", "_")
        tiles = []
        for tag in angles:
            p = out_dir / f"_tmp_{slug}_{tag}.png"
            if p.exists():
                tiles.append((tag, Image.open(p).convert("RGB")))
                p.unlink(missing_ok=True)
        if not tiles:
            continue
        sheet = Image.new("RGB", (960, 960), (14, 15, 18))
        dr = ImageDraw.Draw(sheet)
        for idx, (tag, im) in enumerate(tiles):
            px = (idx % 2) * 480
            py = (idx // 2) * 480
            sheet.paste(im, (px, py))
            dr.text((px + 12, py + 12), f"{rel} [{tag}]", fill=(230, 230, 230))
        sheet_path = out_dir / f"{slug}.png"
        sheet.save(sheet_path)
        print(f"STUDIO {sheet_path.name}")


def blender_render_worker(argv):
    import bpy
    from mathutils import Vector

    out_dir = Path(argv[0])
    targets = argv[1:]

    def setup_scene():
        bpy.ops.wm.read_factory_settings(use_empty=True)
        sc = bpy.context.scene
        sc.render.engine = "BLENDER_EEVEE"
        sc.render.resolution_x = 480
        sc.render.resolution_y = 480
        sc.render.resolution_percentage = 100
        sc.render.image_settings.file_format = "PNG"

        world = bpy.data.worlds.new("StudioWorld")
        sc.world = world
        world.use_nodes = True
        bg = world.node_tree.nodes.get("Background")
        if bg:
            bg.inputs[0].default_value = (0.045, 0.048, 0.055, 1.0)
            bg.inputs[1].default_value = 0.7

        for nm, loc, rot_d, energy, sz in [
            ("Key", (3.5, -3.5, 4.0), (50, 0, 45), 420.0, 3.5),
            ("Fill", (-3.5, -2.0, 2.5), (65, 0, -55), 240.0, 4.5),
            ("Rim", (0.0, 4.0, 3.5), (125, 0, 0), 300.0, 3.5),
        ]:
            ld = bpy.data.lights.new(nm, type="AREA")
            ld.energy = energy
            ld.size = sz
            lo = bpy.data.objects.new(nm, ld)
            lo.location = loc
            lo.rotation_euler = tuple(math.radians(a) for a in rot_d)
            sc.collection.objects.link(lo)

        cam_d = bpy.data.cameras.new("Cam")
        cam_d.lens = 50.0
        cam_o = bpy.data.objects.new("Cam", cam_d)
        sc.collection.objects.link(cam_o)
        sc.camera = cam_o
        return sc, cam_o

    for rel in targets:
        glb_path = MODELS_DIR / f"{rel}.glb"
        if not glb_path.exists():
            continue
        sc, cam_o = setup_scene()
        bpy.ops.import_scene.gltf(filepath=str(glb_path))

        meshes = [
            o for o in bpy.context.scene.objects
            if o.type == "MESH" and "icosphere" not in o.name.lower() and o.visible_get()
        ]
        if not meshes:
            continue

        arm = next((o for o in bpy.context.scene.objects if o.type == "ARMATURE"), None)
        if arm and arm.animation_data:
            idle_act = bpy.data.actions.get("idle")
            if idle_act:
                arm.animation_data.action = idle_act
                sc.frame_set(1)
        bpy.context.view_layer.update()

        deps = bpy.context.evaluated_depsgraph_get()
        mn = Vector((1e9, 1e9, 1e9))
        mx = Vector((-1e9, -1e9, -1e9))
        for mobj in meshes:
            ev = mobj.evaluated_get(deps)
            me = ev.to_mesh()
            mw = ev.matrix_world
            for v in me.vertices:
                p = mw @ v.co
                mn.x = min(mn.x, p.x)
                mn.y = min(mn.y, p.y)
                mn.z = min(mn.z, p.z)
                mx.x = max(mx.x, p.x)
                mx.y = max(mx.y, p.y)
                mx.z = max(mx.z, p.z)
            ev.to_mesh_clear()

        center = (mn + mx) * 0.5
        span = max((mx - mn).length, 0.25)
        dist = span * 1.45

        bpy.ops.mesh.primitive_plane_add(size=max(span * 4.0, 2.0), location=(center.x, center.y, mn.z - 0.002))
        floor = bpy.context.active_object
        fmat = bpy.data.materials.new("StudioFloor")
        fmat.use_nodes = True
        bsdf = fmat.node_tree.nodes["Principled BSDF"]
        bsdf.inputs["Base Color"].default_value = (0.08, 0.085, 0.095, 1.0)
        bsdf.inputs["Roughness"].default_value = 0.85
        floor.data.materials.append(fmat)

        angles = [("front", 0.0, 14.0), ("side", 90.0, 14.0), ("three_quarter", 42.0, 22.0), ("back", 180.0, 18.0)]
        for tag, az_d, el_d in angles:
            az = math.radians(az_d)
            el = math.radians(el_d)
            cam_o.location = (
                center.x + dist * math.cos(el) * math.cos(az),
                center.y + dist * math.cos(el) * math.sin(az),
                center.z + dist * math.sin(el),
            )
            direction = center - cam_o.location
            cam_o.rotation_euler = direction.to_track_quat("-Z", "Y").to_euler()
            tmp_png = out_dir / f"_tmp_{rel.replace('/', '_')}_{tag}.png"
            sc.render.filepath = str(tmp_png)
            bpy.ops.render.render(write_still=True)


def main():
    if "--blender-render" in sys.argv:
        idx = sys.argv.index("--blender-render")
        blender_render_worker(sys.argv[idx + 1 :])
        return

    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default=str(ROOT / "out" / "wave4_models_eval.json"))
    ap.add_argument("--baseline", default=None)
    ap.add_argument("--render", action="store_true")
    ap.add_argument("--studio-dir", default=str(ROOT / "out" / "studio_eval"))
    args = ap.parse_args()

    sp_speeds = load_species_speeds()
    results = []
    for cat in sorted(os.listdir(MODELS_DIR)):
        cdir = MODELS_DIR / cat
        if not cdir.is_dir():
            continue
        for p in sorted(cdir.glob("*.glb")):
            results.append(eval_glb(p, cat, sp_speeds))

    passed = sum(1 for r in results if r["passed"])
    failed = [r["rel"] for r in results if not r["passed"]]

    fig_rows = [r for r in results if r["cat"] == "figures"]
    summary = {
        "total_glbs": len(results),
        "passed_glbs": passed,
        "failed_glbs": len(failed),
        "failed_list": failed,
        "figures_count": len(fig_rows),
        "figures_passed": sum(1 for r in fig_rows if r["passed"]),
        "bad_eye_mats_count": sum(len(r["bad_eye_mats"]) for r in fig_rows),
        "missing_uv_count": sum(1 for r in results if r["missing_textured_uv"]),
        "no_img_vehicles": [r["name"] for r in results if r["cat"] == "vehicles" and r["imgs"] == 0],
        "no_img_furniture": [r["name"] for r in results if r["cat"] == "furniture" and r["imgs"] == 0],
        "min_skin_blended_pct": min((r["figure"]["skin_blended_pct"] for r in fig_rows), default=0.0),
        "max_walk_drift_pct": max(
            (r["figure"]["locomotion"]["walk"]["stance_drift_pct"] for r in fig_rows if "walk" in r["figure"].get("locomotion", {})),
            default=0.0,
        ),
        "max_run_drift_pct": max(
            (r["figure"]["locomotion"]["run"]["stance_drift_pct"] for r in fig_rows if "run" in r["figure"].get("locomotion", {})),
            default=0.0,
        ),
    }

    payload = {"summary": summary, "assets": results}

    if args.baseline and Path(args.baseline).exists():
        base = json.loads(Path(args.baseline).read_text(encoding="utf-8"))
        base_map = {a["rel"]: a for a in base.get("assets", [])}
        diffs = {}
        for cur in results:
            b = base_map.get(cur["rel"])
            if not b or cur["passed"] == b["passed"] and cur["issues"] == b["issues"]:
                continue
            diffs[cur["rel"]] = {
                "before_passed": b["passed"],
                "after_passed": cur["passed"],
                "before_issues": b["issues"],
                "after_issues": cur["issues"],
            }
        payload["before_summary"] = base.get("summary")
        payload["before_vs_after_changed"] = diffs

    if args.render:
        render_studio_turntables(Path(args.studio_dir))
        payload["studio_dir"] = str(Path(args.studio_dir))

    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(payload, indent=2), encoding="utf-8")
    print(json.dumps(summary, indent=2))


if __name__ == "__main__":
    main()
