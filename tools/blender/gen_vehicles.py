import math, os, sys
import bpy, bmesh
import numpy as np
from mathutils import Vector, Matrix, Euler
from mathutils.bvhtree import BVHTree

ROOT_DIR = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
OUT_DIR = os.path.join(ROOT_DIR, "assets", "models", "vehicles")

SPECS = {
    "saloon":    ("vulcar.glb",    180.0, 4.72, 9000, True,  "cad",  1.44),
    "hatchback": ("hatchback.glb", 180.0, 4.10, 9000, True,  "cad",  1.54),
    "suv":       ("suv.glb",       180.0, 4.68, 9200, True,  "cad",  1.66),
    "pickup":    ("pickup.glb",    180.0, 5.25, 9000, True,  "cad",  1.88),
    "van":       ("van.glb",       180.0, 5.30, 9000, True,  "cad",  2.24),
    "bicycle":   ("bicycle.glb",     0.0, 1.78, 8200, False, "cad",  1.06),
    "box":       ("box_clean",       0.0, 6.60, 8200, False, "box",  3.10),
    "bus":       ("bus_clean",       0.0, 11.8, 9000, False, "bus",  3.55),
    "tram":      ("tram_clean",      0.0, 13.8, 9200, False, "tram", 3.85),
}

PAINT_COLORS = {k: (0.96, 0.96, 0.96, 1.0) for k in SPECS}


def _veh_noise(sz, gh, gw, seed):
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


def _veh_nrm(h, strength=2.2):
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


def _pack_veh_img(name, rgba, colorspace="sRGB"):
    old = bpy.data.images.get(name)
    if old is not None:
        bpy.data.images.remove(old)
    h, w, _ = rgba.shape
    img = bpy.data.images.new(name, width=w, height=h, alpha=True, float_buffer=False)
    img.colorspace_settings.name = colorspace
    img.pixels.foreach_set(np.clip(rgba, 0.0, 1.0).astype(np.float32).ravel())
    img.pack()
    return img


def make_mat(name, rgba, metallic=0.0, rough=0.45, alpha=1.0, emit=None, emit_s=0.0, coat=0.0, tex_kind=None):
    m = bpy.data.materials.get(name)
    if m is not None:
        return m
    m = bpy.data.materials.new(name=name)
    m.use_nodes = True
    nt = m.node_tree
    bsdf = nt.nodes["Principled BSDF"]
    bsdf.inputs["Base Color"].default_value = rgba
    bsdf.inputs["Metallic"].default_value = metallic
    bsdf.inputs["Roughness"].default_value = rough
    bsdf.inputs["Alpha"].default_value = alpha
    if coat > 0.0 and "Coat Weight" in bsdf.inputs:
        bsdf.inputs["Coat Weight"].default_value = coat
    if emit is not None and emit_s > 0.0:
        bsdf.inputs["Emission Color"].default_value = emit
        bsdf.inputs["Emission Strength"].default_value = emit_s
    if tex_kind is not None:
        sz = 256
        us = np.linspace(0.0, 1.0, sz, endpoint=False, dtype=np.float32)[None, :]
        vs = np.linspace(0.0, 1.0, sz, endpoint=False, dtype=np.float32)[:, None]
        if tex_kind == "paint":
            flake = _veh_noise(sz, 96, 96, 11) * 0.5 + _veh_noise(sz, 32, 32, 12) * 0.5
            seam_u = np.exp(-((np.minimum(us % 0.5, 0.5 - (us % 0.5))) / 0.012) ** 2)
            seam_v = np.exp(-((np.minimum(vs % 0.5, 0.5 - (vs % 0.5))) / 0.012) ** 2)
            seam = np.clip(seam_u + seam_v, 0.0, 1.0)
            h = np.clip(0.86 + 0.14 * flake - 0.35 * seam, 0.0, 1.0)
            shade = (0.94 + 0.07 * flake) * (1.0 - 0.14 * seam)
            rgh_v = np.clip(rough + (0.5 - flake) * 0.06 + 0.12 * seam, 0.08, 0.92)
            n_str = 1.6
        elif tex_kind == "tyre":
            rib = 0.5 + 0.5 * np.sin(us * 28.0 * math.pi)
            tread = 0.5 + 0.5 * np.sin((vs * 36.0 + np.abs(us - 0.5) * 8.0) * math.pi)
            grain = _veh_noise(sz, 64, 64, 21)
            h = np.clip(0.45 * rib + 0.35 * tread + 0.20 * grain, 0.0, 1.0)
            shade = 0.78 + 0.34 * h
            rgh_v = np.clip(rough + (0.5 - h) * 0.12, 0.55, 0.96)
            n_str = 3.8
        else:
            grain = _veh_noise(sz, 48, 48, 31) * 0.65 + _veh_noise(sz, 96, 96, 32) * 0.35
            h = grain
            shade = 0.86 + 0.24 * h
            rgh_v = np.clip(rough + (0.5 - h) * 0.12, 0.18, 0.95)
            n_str = 2.0
        alb = np.empty((sz, sz, 4), dtype=np.float32)
        alb[:, :, 0] = np.clip(rgba[0] * shade, 0.0, 1.0)
        alb[:, :, 1] = np.clip(rgba[1] * shade, 0.0, 1.0)
        alb[:, :, 2] = np.clip(rgba[2] * shade, 0.0, 1.0)
        alb[:, :, 3] = 1.0
        rgh = np.stack([rgh_v, rgh_v, rgh_v, np.ones_like(rgh_v)], axis=-1).astype(np.float32)
        nrm = _veh_nrm(h, strength=n_str)

        ta = nt.nodes.new("ShaderNodeTexImage")
        ta.image = _pack_veh_img(name + "_alb", alb, "sRGB")
        nt.links.new(ta.outputs["Color"], bsdf.inputs["Base Color"])

        tr = nt.nodes.new("ShaderNodeTexImage")
        tr.image = _pack_veh_img(name + "_rgh", rgh, "Non-Color")
        nt.links.new(tr.outputs["Color"], bsdf.inputs["Roughness"])

        tn = nt.nodes.new("ShaderNodeTexImage")
        tn.image = _pack_veh_img(name + "_nrm", nrm, "Non-Color")
        nm = nt.nodes.new("ShaderNodeNormalMap")
        nm.inputs["Strength"].default_value = 0.65
        nt.links.new(tn.outputs["Color"], nm.inputs["Color"])
        nt.links.new(nm.outputs["Normal"], bsdf.inputs["Normal"])
    m.use_backface_culling = (alpha >= 0.99)
    return m

def build_canon_mats(vname):
    rough_p = 0.28 if vname == "bus" else 0.20
    coat_p = 0.45 if vname == "bus" else 0.68
    mat_paint = make_mat("body_paint", PAINT_COLORS[vname], metallic=0.18 if vname == "bus" else 0.22, rough=rough_p, coat=coat_p, tex_kind="paint")
    g_alpha = 0.88 if vname in ("bus", "tram", "van") else 0.82
    mat_glass = make_mat("glass", (0.014, 0.024, 0.042, 1.0), metallic=0.16, rough=0.04, alpha=g_alpha, coat=0.95)
    mat_tyre  = make_mat("tyre", (0.06, 0.06, 0.065, 1.0), metallic=0.0, rough=0.84, tex_kind="tyre")
    mat_rim   = make_mat("rim", (0.76, 0.78, 0.82, 1.0), metallic=0.92, rough=0.22)
    mat_disc  = make_mat("brake_disc", (0.28, 0.29, 0.31, 1.0), metallic=0.82, rough=0.36)
    mat_trim  = make_mat("trim", (0.08, 0.085, 0.095, 1.0), metallic=0.15, rough=0.55, tex_kind="trim")
    mat_chrom = make_mat("chrome", (0.86, 0.88, 0.90, 1.0), metallic=0.96, rough=0.12)
    mat_inter = make_mat("interior", (0.07, 0.07, 0.08, 1.0), metallic=0.0, rough=0.88)
    mat_hl    = make_mat("emissive_headlight", (0.86, 0.90, 0.96, 1.0), metallic=0.35, rough=0.08, emit=(0.98, 0.95, 0.84, 1.0), emit_s=1.2)
    mat_tl    = make_mat("emissive_taillight", (0.92, 0.08, 0.06, 1.0), rough=0.14, emit=(0.95, 0.08, 0.05, 1.0), emit_s=2.4)
    canon_map = {
        "body_paint": mat_paint, "glass": mat_glass, "tyre": mat_tyre, "rim": mat_rim,
        "brake_disc": mat_disc, "trim": mat_trim, "chrome": mat_chrom, "interior": mat_inter,
        "emissive_headlight": mat_hl, "emissive_taillight": mat_tl,
    }
    return canon_map, list(canon_map.keys()), list(canon_map.values())

def _sample_mat_stats(m):
    if m is None or not m.use_nodes:
        return (0.4, 0.4, 0.4), 0.5, 1.0, 0.0
    bsdf = next((nd for nd in m.node_tree.nodes if nd.type == "BSDF_PRINCIPLED"), None)
    if not bsdf:
        return (0.4, 0.4, 0.4), 0.5, 1.0, 0.0
    a = float(bsdf.inputs["Alpha"].default_value)
    met = float(bsdf.inputs["Metallic"].default_value)
    rgh = float(bsdf.inputs["Roughness"].default_value)
    col = tuple(float(c) for c in bsdf.inputs["Base Color"].default_value[:3])
    if bsdf.inputs["Base Color"].is_linked:
        lk = bsdf.inputs["Base Color"].links[0].from_node
        if lk.type == "TEX_IMAGE" and lk.image and lk.image.size[0] > 0:
            px = np.array(lk.image.pixels[:], dtype=np.float32)
            if len(px) >= 4:
                px = px.reshape(-1, 4)
                step = max(1, len(px) // 512)
                med = np.median(px[::step, :3], axis=0)
                col = (float(med[0]), float(med[1]), float(med[2]))
    if bsdf.inputs["Roughness"].is_linked:
        lk = bsdf.inputs["Roughness"].links[0].from_node
        if lk.type == "TEX_IMAGE" and lk.image and lk.image.size[0] > 0:
            px = np.array(lk.image.pixels[:], dtype=np.float32)
            if len(px) >= 4:
                px = px.reshape(-1, 4)
                step = max(1, len(px) // 512)
                rgh = float(np.median(px[::step, 0]))
    return col, rgh, a, met

def classify_poly(vname, m, poly_center, min_v, max_v, stats_cache):
    if m is None:
        return "trim"
    n = m.name.lower()
    dy = max(max_v.y - min_v.y, 0.1)
    dz = max(max_v.z - min_v.z, 0.1)
    fz = (poly_center.z - min_v.z) / dz
    fy = (poly_center.y - (min_v.y + max_v.y) * 0.5) / (0.5 * dy)
    fx = abs(poly_center.x) / max(0.5 * (max_v.x - min_v.x), 0.1)

    if vname == "bicycle":
        if "tire" in n: return "tyre"
        if "shine" in n or "chrome" in n: return "chrome"
        if "body" in n: return "body_paint"
        return "trim"

    if vname == "saloon":
        if "material.001" in n or "cube.032" in n:
            return "glass"
        if "cube.012" in n:
            return "trim"
        if ("cube.013" in n or "cube.033" in n) and fy > 0.35:
            return "emissive_headlight"
        if "cube.020" in n and fy < -0.75 and fz > 0.50:
            return "emissive_taillight"
        if "black button" in n or "gril" in n or "plastic" in n or "defaultmaterial" in n or "cube.034" in n:
            return "trim"

    if vname == "hatchback":
        if "material.003" in n or "glass" in n or "wind" in n:
            return "glass"
        if "material.007" in n or "material.005" in n:
            return "emissive_taillight"
        if "material.004" in n or "weis" in n:
            return "emissive_headlight"
        if "material.012" in n:
            return "chrome"
        if any(k in n for k in ("cromium", "material.009", "material.010", "material.011", "material.015", "car rubber", "plane.001", "plane.008", "cube.021", "cube.023", "cube.044", "cube.054", "cube.055", "cube.056", "cylinder.003", "cylinder.004")):
            return "trim"
        if n == "material" or n.startswith("material_unique") or n == "none":
            return "body_paint"

    if vname == "suv":
        if "plane.067" in n:
            return "emissive_headlight"
        if "backlights" in n:
            return "emissive_taillight" if (fy < -0.74 and 0.44 < fz < 0.70 and 0.26 < fx < 0.90) else "trim"
        if "plane.044" in n or "cylinder.004" in n:
            return "trim"
        if "plastic.reflective" in n:
            return "emissive_headlight" if (fy > 0.88 and 0.25 < fz < 0.56) else "trim"
        if any(k in n for k in ("plastic.black", "plastic.grey", "metal-darker")):
            return "trim"
        if "metal-gray" in n or "plate" in n:
            return "chrome"
        if "plane.002" in n:
            if (0.02 < fy < 0.56 and fz > 0.64 and fx < 0.66) or (-0.94 < fy < -0.52 and fz > 0.68 and fx < 0.56) or (-0.60 < fy < 0.28 and 0.67 < fz < 0.90 and 0.60 < fx < 0.96) or (-0.42 < fy < 0.16 and fz > 0.91 and fx < 0.50):
                return "glass"
            return "trim"
        if any(k in n for k in ("plane.077", "plane.091", "plane.085", "plane.007", "plane.059")):
            if fy < -0.75 and 0.55 < fz < 0.68 and 0.28 < fx < 0.86:
                return "emissive_taillight"
            return "body_paint"

    if any(k in n for k in ("glass", "window", "windshield", "windscreen", "windsheild", "sunroof", "vitre", "transp")):
        return "glass"
    if any(k in n for k in ("taillight", "tail_light", "stop", "brakelight", "rear_light", "reverselight", "backlight")):
        return "emissive_taillight"
    if any(k in n for k in ("headlight", "head_light", "beam", "frontlight", "runninglight", "foglight")):
        return "emissive_headlight"
    if "light" in n or "lamp" in n or "emission" in n or "turn signal" in n or "turnsignal" in n:
        return "emissive_taillight" if fy < -0.25 else "emissive_headlight"
    if any(k in n for k in ("chrome", "cromo", "mirror", "reflect", "exhaust", "tailpipe", "lettering")):
        return "chrome"
    if any(k in n for k in ("interior", "seat", "dash", "console", "cabin", "carpet")):
        return "interior"
    if vname == "pickup":
        if any(k in n for k in ("undercarriage", "plastic", "rubber")):
            return "trim"
        if fz < 0.25 and abs(fy) > 0.82:
            return "trim"
        if fy > 0.88 and fx < 0.48 and fz < 0.52:
            return "trim"
        if -0.88 < fy < -0.10 and fx < 0.72 and fz < 0.62:
            return "trim"
        return "body_paint"
    if any(k in n for k in ("plastic", "rubber", "grille", "gril", "bumper", "black", "trim", "dark", "vent", "chassis", "under", "underbody", "metal black")):
        return "trim"

    if m.name not in stats_cache:
        stats_cache[m.name] = _sample_mat_stats(m)
    col, rgh, a, met = stats_cache[m.name]
    lum = 0.299 * col[0] + 0.587 * col[1] + 0.114 * col[2]

    if a < 0.90:
        return "glass"
    if 0.50 <= fz <= 0.95 and rgh < 0.20 and lum < 0.16 and abs(fy) < 0.72 and fx < 0.88:
        return "glass"
    if fy < -0.58 and col[0] > 0.40 and col[1] < 0.22 and col[2] < 0.22:
        return "emissive_taillight"
    if fy > 0.65 and lum > 0.72 and rgh < 0.25 and fz < 0.62:
        return "emissive_headlight"
    if lum < 0.14 and rgh > 0.35:
        return "trim"
    if met > 0.80 and lum > 0.55:
        return "chrome"
    return "body_paint"

def build_clean_wheels(wheels_info, mat_tyre, mat_rim, mat_disc, n_spokes=5):
    bm = bmesh.new()
    for cx, cy, cz, rad, wid in wheels_info:
        r_out = rad
        r_in = rad * 0.62
        r_hub = r_in * 0.28
        hw = wid * 0.5
        segs = 32
        rings = [
            (-hw * 0.94, r_in),
            (-hw * 1.00, r_in + (r_out - r_in) * 0.48),
            (-hw * 0.86, r_out * 0.985),
            (-hw * 0.58, r_out),
            ( hw * 0.58, r_out),
            ( hw * 0.86, r_out * 0.985),
            ( hw * 1.00, r_in + (r_out - r_in) * 0.48),
            ( hw * 0.94, r_in),
        ]
        ring_verts = []
        for x_off, rr in rings:
            rv = []
            for s in range(segs):
                a = (2.0 * math.pi * s) / segs
                rv.append(bm.verts.new((cx + x_off, cy + rr * math.cos(a), cz + rr * math.sin(a))))
            ring_verts.append(rv)
        for ri in range(len(ring_verts) - 1):
            r0, r1 = ring_verts[ri], ring_verts[ri + 1]
            for s in range(segs):
                sn = (s + 1) % segs
                f = bm.faces.new((r0[s], r0[sn], r1[sn], r1[s]))
                f.material_index = 0
                f.smooth = True

        sgn = 1.0 if cx >= 0 else -1.0
        x_lip = cx + sgn * hw * 0.92
        x_barrel = cx + sgn * hw * 0.28
        x_disc = cx + sgn * hw * 0.16
        x_hub = cx + sgn * hw * 0.84

        lip_r = [bm.verts.new((x_lip, cy + r_in * 1.01 * math.cos(2*math.pi*s/segs), cz + r_in * 1.01 * math.sin(2*math.pi*s/segs))) for s in range(segs)]
        bar_r = [bm.verts.new((x_barrel, cy + r_in * 0.94 * math.cos(2*math.pi*s/segs), cz + r_in * 0.94 * math.sin(2*math.pi*s/segs))) for s in range(segs)]
        disc_r = [bm.verts.new((x_disc, cy + r_in * 0.86 * math.cos(2*math.pi*s/segs), cz + r_in * 0.86 * math.sin(2*math.pi*s/segs))) for s in range(segs)]
        disc_c = bm.verts.new((x_disc, cy, cz))
        for s in range(segs):
            sn = (s + 1) % segs
            p1 = (lip_r[s], lip_r[sn], bar_r[sn], bar_r[s]) if sgn > 0 else (lip_r[sn], lip_r[s], bar_r[s], bar_r[sn])
            f_bar = bm.faces.new(p1)
            f_bar.material_index = 1
            f_bar.smooth = True
            p2 = (disc_r[s], disc_r[sn], disc_c) if sgn > 0 else (disc_r[sn], disc_r[s], disc_c)
            f_d = bm.faces.new(p2)
            f_d.material_index = 2
            f_d.smooth = True

        hub_f = [bm.verts.new((x_hub, cy + r_hub * math.cos(2*math.pi*s/16), cz + r_hub * math.sin(2*math.pi*s/16))) for s in range(16)]
        hub_b = [bm.verts.new((x_disc + sgn * hw * 0.12, cy + r_hub * 1.15 * math.cos(2*math.pi*s/16), cz + r_hub * 1.15 * math.sin(2*math.pi*s/16))) for s in range(16)]
        hub_c = bm.verts.new((x_hub + sgn * hw * 0.04, cy, cz))
        for s in range(16):
            sn = (s + 1) % 16
            pf = (hub_f[s], hub_f[sn], hub_c) if sgn > 0 else (hub_f[sn], hub_f[s], hub_c)
            ff = bm.faces.new(pf)
            ff.material_index = 1
            ff.smooth = True
            ps = (hub_b[s], hub_b[sn], hub_f[sn], hub_f[s]) if sgn > 0 else (hub_b[sn], hub_b[s], hub_f[s], hub_f[sn])
            fs = bm.faces.new(ps)
            fs.material_index = 1
            fs.smooth = True

        n_lugs = n_spokes
        for li in range(n_lugs):
            lang = (2.0 * math.pi * (li + 0.5)) / n_lugs
            ly = cy + r_hub * 0.56 * math.cos(lang)
            lz = cz + r_hub * 0.56 * math.sin(lang)
            lx = x_hub + sgn * hw * 0.06
            m_lug = Matrix.Translation((lx, ly, lz)) @ Matrix.Rotation(math.pi * 0.5, 4, "Y")
            res_l = bmesh.ops.create_cone(bm, cap_ends=True, cap_tris=True, segments=6, radius1=r_hub * 0.14, radius2=r_hub * 0.11, depth=hw * 0.10, matrix=m_lug)
            lset = set(res_l["verts"])
            for f in bm.faces:
                if all(v in lset for v in f.verts):
                    f.material_index = 1
                    f.smooth = False

        sp_w_in = r_hub * 0.42
        sp_w_out = r_in * 0.12
        sp_d = hw * 0.17
        for k in range(n_spokes):
            ang = (2.0 * math.pi * k) / n_spokes
            dy = math.cos(ang); dz = math.sin(ang)
            ty = -dz; tz = dy
            p0 = Vector((x_hub - sgn * hw * 0.12, cy + dy * r_hub * 0.85, cz + dz * r_hub * 0.85))
            p1 = Vector((x_lip - sgn * hw * 0.06, cy + dy * r_in * 0.96, cz + dz * r_in * 0.96))
            q_ring = [
                bm.verts.new((p0.x + sgn * sp_d, p0.y - ty * sp_w_in, p0.z - tz * sp_w_in)),
                bm.verts.new((p0.x + sgn * sp_d, p0.y + ty * sp_w_in, p0.z + tz * sp_w_in)),
                bm.verts.new((p0.x - sgn * sp_d, p0.y + ty * sp_w_in, p0.z + tz * sp_w_in)),
                bm.verts.new((p0.x - sgn * sp_d, p0.y - ty * sp_w_in, p0.z - tz * sp_w_in)),
            ]
            o_ring = [
                bm.verts.new((p1.x + sgn * sp_d, p1.y - ty * sp_w_out, p1.z - tz * sp_w_out)),
                bm.verts.new((p1.x + sgn * sp_d, p1.y + ty * sp_w_out, p1.z + tz * sp_w_out)),
                bm.verts.new((p1.x - sgn * sp_d, p1.y + ty * sp_w_out, p1.z + tz * sp_w_out)),
                bm.verts.new((p1.x - sgn * sp_d, p1.y - ty * sp_w_out, p1.z - tz * sp_w_out)),
            ]
            for j in range(4):
                jn = (j + 1) % 4
                pts = (q_ring[j], q_ring[jn], o_ring[jn], o_ring[j]) if sgn > 0 else (q_ring[jn], q_ring[j], o_ring[j], o_ring[jn])
                fsp = bm.faces.new(pts)
                fsp.material_index = 1

        back_c = bm.verts.new((cx - sgn * hw * 0.60, cy, cz))
        back_r = [bm.verts.new((cx - sgn * hw * 0.92, cy + r_in * math.cos(2*math.pi*s/segs), cz + r_in * math.sin(2*math.pi*s/segs))) for s in range(segs)]
        for s in range(segs):
            sn = (s + 1) % segs
            pts = (back_r[sn], back_r[s], back_c) if sgn > 0 else (back_r[s], back_r[sn], back_c)
            fb = bm.faces.new(pts)
            fb.material_index = 2

    me = bpy.data.meshes.new("CleanWheels")
    bm.to_mesh(me); bm.free()
    me.materials.append(mat_tyre); me.materials.append(mat_rim); me.materials.append(mat_disc)
    obj = bpy.data.objects.new("CleanWheels", me)
    bpy.context.scene.collection.objects.link(obj)
    return obj

def build_clean_interior(min_v, max_v, is_pickup=False, is_van=False):
    bm = bmesh.new()
    dx = max_v.x - min_v.x; dy = max_v.y - min_v.y; dz = max_v.z - min_v.z
    y_front = 0.08 * dy
    y_rear = -0.10 * dy if is_pickup else -0.18 * dy
    z_floor = min_v.z + dz * 0.24
    sx = dx * 0.17; sw = dx * 0.15

    def add_box(cx, cy, cz, wx, wy, wz):
        m = Matrix.Translation((cx, cy, cz)) @ Matrix.Diagonal((wx, wy, wz, 1.0))
        bmesh.ops.create_cube(bm, size=1.0, matrix=m)

    cab_len = dy * (0.28 if is_pickup else (0.58 if is_van else 0.38))
    cab_cy = dy * (0.10 if is_pickup else (-0.02 if is_van else -0.02))
    add_box(0.0, 0.0, min_v.z + dz * 0.20, dx * 0.76, dy * 0.72, dz * 0.14)
    add_box(0.0, cab_cy, z_floor + dz * 0.12, dx * 0.70, cab_len * 0.96, dz * 0.22)
    for sd in (-1.0, 1.0):
        add_box(sd * dx * 0.32, cab_cy, z_floor + dz * 0.16, dx * 0.05, cab_len * 0.88, dz * 0.22)
    add_box(0.0, y_front + dy * 0.12, z_floor + dz * 0.20, dx * 0.66, dy * 0.11, dz * 0.20)
    add_box(-sx * 0.95, y_front + dy * 0.07, z_floor + dz * 0.32, dx * 0.16, dy * 0.03, dz * 0.10)
    add_box(-sx, y_front, z_floor + dz * 0.09, sw, dy * 0.09, dz * 0.09)
    add_box( sx, y_front, z_floor + dz * 0.09, sw, dy * 0.09, dz * 0.09)
    add_box(-sx, y_front - dy * 0.05, z_floor + dz * 0.27, sw, dy * 0.045, dz * 0.26)
    add_box( sx, y_front - dy * 0.05, z_floor + dz * 0.27, sw, dy * 0.045, dz * 0.26)
    add_box(-sx, y_front - dy * 0.06, z_floor + dz * 0.43, sw * 0.64, dy * 0.035, dz * 0.10)
    add_box( sx, y_front - dy * 0.06, z_floor + dz * 0.43, sw * 0.64, dy * 0.035, dz * 0.10)
    add_box(0.0, cab_cy - cab_len * 0.14, z_floor + dz * 0.28, dx * 0.54, cab_len * 0.52, dz * 0.28)
    if is_pickup:
        add_box(0.0, y_rear - dy * 0.04, z_floor + dz * 0.26, dx * 0.64, dy * 0.05, dz * 0.34)
    elif is_van:
        add_box(0.0, -dy * 0.02, z_floor + dz * 0.32, dx * 0.68, dy * 0.06, dz * 0.42)
    else:
        add_box(0.0, y_rear, z_floor + dz * 0.09, dx * 0.60, dy * 0.09, dz * 0.09)
        add_box(0.0, y_rear - dy * 0.05, z_floor + dz * 0.24, dx * 0.60, dy * 0.05, dz * 0.24)
        add_box(0.0, y_rear - dy * 0.10, z_floor + dz * 0.28, dx * 0.62, dy * 0.14, dz * 0.10)

    me = bpy.data.meshes.new("CleanInterior")
    bm.to_mesh(me); bm.free()
    return me


def _glaze_headlights(bm, hl_idx, trim_idx, glass_idx, conformal=False):
    hl_faces = [f for f in bm.faces if f.material_index == hl_idx]
    if not hl_faces:
        return
    if conformal:
        bm.normal_update()
        max_y = max(v.co.y for f in hl_faces for v in f.verts)
        hl_front = [f for f in hl_faces if f.calc_center_median().y > max_y * 0.45]
        if not hl_front:
            return
        vert_map = {}
        for f in hl_front:
            for v in f.verts:
                if v not in vert_map:
                    n = v.normal.normalized() if v.normal.length > 1e-4 else Vector((0.0, 1.0, 0.0))
                    vert_map[v] = bm.verts.new(v.co + n * 0.005)
        for f in hl_front:
            try:
                nf = bm.faces.new([vert_map[v] for v in f.verts])
                nf.material_index = glass_idx
                nf.smooth = True
            except ValueError:
                pass
        for v in vert_map:
            n = v.normal.normalized() if v.normal.length > 1e-4 else Vector((0.0, 1.0, 0.0))
            v.co -= n * 0.004
        return
    hl_set = set(hl_faces)
    seen = set()
    comps = []
    for f0 in hl_faces:
        if f0 in seen:
            continue
        q = [f0]
        seen.add(f0)
        comp = []
        while q:
            cur = q.pop()
            comp.append(cur)
            for v in cur.verts:
                for nf in v.link_faces:
                    if nf in hl_set and nf not in seen:
                        seen.add(nf)
                        q.append(nf)
        comps.append(comp)
    max_y = max(v.co.y for f in hl_faces for v in f.verts)
    for comp in comps:
        pts = [v.co for f in comp for v in f.verts]
        x0, x1 = min(p.x for p in pts), max(p.x for p in pts)
        y0, y1 = min(p.y for p in pts), max(p.y for p in pts)
        z0, z1 = min(p.z for p in pts), max(p.z for p in pts)
        wx, wy, wz = x1 - x0, y1 - y0, z1 - z0
        if y1 < max_y * 0.55 or wx > 0.48 or wz > 0.28 or wx < 0.04 or wz < 0.03:
            continue
        for v in {v for f in comp for v in f.verts}:
            v.co.y -= 0.010
        cx, cy, cz = 0.5 * (x0 + x1), y1 - 0.002, 0.5 * (z0 + z1)
        _add_cuboid(bm, cx, cy - 0.008, cz, wx + 0.018, max(0.018, wy * 0.5), wz + 0.014, trim_idx, bevel=0.006)
        _add_cuboid(bm, cx, cy + 0.006, cz, wx + 0.004, 0.012, wz + 0.004, glass_idx, bevel=0.004, smooth=True)

def extract_wheels_clusters(objs, mn_all, mx_all):
    dx_a = mx_all.x - mn_all.x
    wheel_pts = []
    wheel_objs = []
    for o in list(objs):
        nm = o.name.lower()
        mat_hit = any(ms.material and any(k in ms.material.name.lower() for k in ("wheel", "tire", "tyre", "rim", "rueda", "felge", "reifen")) for ms in o.material_slots) and not any(k in nm for k in ("cube.057", "cube.002", "cube.024", "circle"))
        is_w = (any(k in nm for k in ("wheel", "tire", "tyre", "rim", "rueda", "felge", "reifen")) or mat_hit) and (min((o.matrix_world @ v.co).z for v in o.data.vertices) < 0.35 if len(o.data.vertices) > 0 else False)
        if not is_w and len(o.data.vertices) > 0:
            vs = [o.matrix_world @ v.co for v in o.data.vertices]
            ox0, ox1 = min(v.x for v in vs), max(v.x for v in vs)
            oy0, oy1 = min(v.y for v in vs), max(v.y for v in vs)
            oz0, oz1 = min(v.z for v in vs), max(v.z for v in vs)
            single_w = (ox1 - ox0) < 0.45 and max(abs(ox0), abs(ox1)) > dx_a * 0.30
            pair_w = (ox1 - ox0) > dx_a * 0.65 and not any(abs(v.x) < dx_a * 0.22 for v in vs) and max(abs(ox0), abs(ox1)) > dx_a * 0.42
            if oz0 < mn_all.z + 0.14 and oz1 < mn_all.z + 1.15 and (oz1 - oz0) > 0.30 and (oy1 - oy0) < 1.15 and (single_w or pair_w):
                is_w = True
        if is_w:
            mw = o.matrix_world
            wheel_pts.extend([mw @ v.co for v in o.data.vertices])
            wheel_objs.append(o)
    for o in wheel_objs:
        bpy.data.objects.remove(o, do_unlink=True)

    for o in [x for x in bpy.context.scene.objects if x.type == "MESH"]:
        bm = bmesh.new()
        bm.from_mesh(o.data)
        mw = o.matrix_world
        del_f = []
        for f in bm.faces:
            m = o.data.materials[f.material_index] if f.material_index < len(o.data.materials) else None
            mn = m.name.lower() if m else ""
            fc_w = mw @ f.calc_center_median()
            if fc_w.z < 0.55 and abs(fc_w.x) > dx_a * 0.25 and any(k in mn for k in ("wheel", "tire", "tyre", "rim", "rueda", "caliper", "disc", "brake", "felge", "reifen")):
                for v in f.verts:
                    wheel_pts.append(mw @ v.co)
                del_f.append(f)
        if del_f:
            bmesh.ops.delete(bm, geom=del_f, context="FACES")
            bm.to_mesh(o.data)
        bm.free()

    if not wheel_pts:
        return []
    pts = np.array([[p.x, p.y, p.z] for p in wheel_pts], dtype=np.float32)
    mn = pts.min(axis=0); mx = pts.max(axis=0)
    mid_x = 0.5 * (mn[0] + mx[0])
    clusters = []
    for side_pts in (pts[pts[:, 0] > mid_x], pts[pts[:, 0] <= mid_x]):
        if len(side_pts) < 10:
            continue
        y0, y1 = side_pts[:, 1].min(), side_pts[:, 1].max()
        front_p = side_pts[side_pts[:, 1] > 0.5 * (y0 + y1)]
        rear_p  = side_pts[side_pts[:, 1] <= 0.5 * (y0 + y1)]
        for sub in (front_p, rear_p):
            if len(sub) < 6:
                continue
            if sub[:, 1].max() - sub[:, 1].min() > 1.65 * (sub[:, 2].max() - sub[:, 2].min()):
                ym = 0.5 * (sub[:, 1].min() + sub[:, 1].max())
                groups = [sub[sub[:, 1] > ym], sub[sub[:, 1] <= ym]]
            else:
                groups = [sub]
            for g in groups:
                if len(g) < 6:
                    continue
                rad = 0.5 * float(g[:, 2].max() - g[:, 2].min())
                wid = min(0.32, max(0.18, float(g[:, 0].max() - g[:, 0].min())))
                cx = float(0.5 * (g[:, 0].min() + g[:, 0].max()))
                cy = float(0.5 * (g[:, 1].min() + g[:, 1].max()))
                cz = float(g[:, 2].min() + rad)
                clusters.append((cx, cy, cz, rad, wid))

    for wcx, wcy, wcz, wrad, wwid in clusters:
        for o in [x for x in bpy.context.scene.objects if x.type == "MESH"]:
            bm = bmesh.new()
            bm.from_mesh(o.data)
            mw = o.matrix_world
            del_f = []
            for f in bm.faces:
                fc = mw @ f.calc_center_median()
                if abs(fc.x - wcx) < wwid * 0.72 and math.hypot(fc.y - wcy, fc.z - wcz) < wrad * 0.88:
                    del_f.append(f)
            if del_f:
                bmesh.ops.delete(bm, geom=del_f, context="FACES")
                bm.to_mesh(o.data)
            bm.free()

    out = []
    half_x = 0.5 * (mx_all.x - mn_all.x)
    low_xs = [abs((o.matrix_world @ v.co).x) for o in bpy.context.scene.objects if o.type == "MESH" for v in o.data.vertices if 0.25 < (o.matrix_world @ v.co).z < 0.80]
    fender_half_x = max(low_xs) if low_xs else half_x
    for cx, cy, cz, rad, wid in clusters:
        rad = min(rad, 0.36) if half_x < 1.1 else min(rad, 0.48)
        target_ax = (fender_half_x - wid * 0.40) if fender_half_x > 0.65 else abs(cx)
        out.append((math.copysign(target_ax, cx), cy, max(rad, cz), rad, wid))
    return out

def _add_cuboid(bm, cx, cy, cz, wx, wy, wz, mat_idx, bevel=0.0, bevel_segs=2, rot=None, smooth=False):
    bm_t = bmesh.new()
    bmesh.ops.create_cube(bm_t, size=1.0)
    for v in bm_t.verts:
        v.co.x *= wx; v.co.y *= wy; v.co.z *= wz
    if bevel > 0.0:
        bmesh.ops.bevel(bm_t, geom=bm_t.edges[:], offset=bevel, segments=bevel_segs, affect="EDGES", clamp_overlap=True)
    m_xform = Matrix.Translation((cx, cy, cz))
    if rot is not None:
        m_xform = m_xform @ Euler(rot, "XYZ").to_matrix().to_4x4()
    bmesh.ops.transform(bm_t, matrix=m_xform, verts=bm_t.verts[:])
    for f in bm_t.faces:
        f.material_index = mat_idx
        f.smooth = smooth
    me_t = bpy.data.meshes.new("_tmp_cuboid")
    bm_t.to_mesh(me_t); bm_t.free()
    bm.from_mesh(me_t)
    bpy.data.meshes.remove(me_t)

def _add_strut(bm, p0, p1, w, d, mat_idx, bevel=0.015):
    v0 = Vector(p0)
    v1 = Vector(p1)
    dv = v1 - v0
    ln = dv.length
    if ln < 1e-4:
        return
    z_ax = dv.normalized()
    ref = Vector((1.0, 0.0, 0.0)) if abs(z_ax.x) < 0.85 else Vector((0.0, 1.0, 0.0))
    y_ax = z_ax.cross(ref).normalized()
    x_ax = y_ax.cross(z_ax).normalized()
    rot_m = Matrix((x_ax, y_ax, z_ax)).transposed().to_4x4()
    ctr = 0.5 * (v0 + v1)
    bm_t = bmesh.new()
    bmesh.ops.create_cube(bm_t, size=1.0)
    for v in bm_t.verts:
        v.co.x *= w; v.co.y *= d; v.co.z *= (ln + 0.04)
    if bevel > 0.0:
        bmesh.ops.bevel(bm_t, geom=bm_t.edges[:], offset=bevel, segments=2, affect="EDGES", clamp_overlap=True)
    bmesh.ops.transform(bm_t, matrix=Matrix.Translation(ctr) @ rot_m, verts=bm_t.verts[:])
    for f in bm_t.faces:
        f.material_index = mat_idx
        f.smooth = True
    me_t = bpy.data.meshes.new("_tmp_strut")
    bm_t.to_mesh(me_t); bm_t.free()
    bm.from_mesh(me_t)
    bpy.data.meshes.remove(me_t)


def _add_loft(bm, stations, mat_idx, cap_start=True, cap_end=True, smooth=True):
    rings = []
    for prof in stations:
        rings.append([bm.verts.new(p) for p in prof])
    n_p = len(rings[0])
    for i in range(len(rings) - 1):
        r0, r1 = rings[i], rings[i + 1]
        for j in range(n_p):
            jn = (j + 1) % n_p
            f = bm.faces.new((r0[j], r0[jn], r1[jn], r1[j]))
            f.material_index = mat_idx
            f.smooth = smooth
    if cap_start and len(rings) > 0:
        f0 = bm.faces.new(list(reversed(rings[0])))
        f0.material_index = mat_idx
        f0.smooth = False
    if cap_end and len(rings) > 0:
        f1 = bm.faces.new(rings[-1])
        f1.material_index = mat_idx
        f1.smooth = False

def _rounded_rect_ring(y, x_half, z_bot, z_top, ch_side=0.10, ch_top=0.14, pinch_top=0.06, front_taper=0.0):
    xh = x_half - front_taper
    xt = xh - pinch_top
    pts = [
        (-xh + ch_side, y, z_bot),
        ( xh - ch_side, y, z_bot),
        ( xh,           y, z_bot + ch_side),
        ( xh,           y, z_top - ch_top * 1.4),
        ( xt,           y, z_top - ch_top * 0.4),
        ( xt - ch_top,  y, z_top),
        (-xt + ch_top,  y, z_top),
        (-xt,           y, z_top - ch_top * 0.4),
        (-xh,           y, z_top - ch_top * 1.4),
        (-xh,           y, z_bot + ch_side),
    ]
    return pts

def _add_wheel_arch_well(bm, sx, wy, wrad, wwid, mat_trim):
    r_arch = wrad * 1.18
    x_out = sx + math.copysign(0.015, sx)
    x_in = sx - math.copysign(wwid * 1.50, sx)
    segs = 24
    v_out = []
    v_in = []
    for i in range(segs + 1):
        ang = -0.24 + (math.pi + 0.48) * (i / segs)
        py = wy + r_arch * math.cos(ang)
        pz = max(wrad * 0.20, wrad + r_arch * math.sin(ang) * 0.96)
        v_out.append(bm.verts.new((x_out, py, pz)))
        v_in.append(bm.verts.new((x_in, py, pz)))
    for i in range(segs):
        pts = (v_out[i], v_out[i + 1], v_in[i + 1], v_in[i]) if sx > 0 else (v_out[i + 1], v_out[i], v_in[i], v_in[i + 1])
        f = bm.faces.new(pts)
        f.material_index = mat_trim
        f.smooth = True
    c_in = bm.verts.new((x_in, wy, wrad * 0.72))
    for i in range(segs):
        pts = (v_in[i], v_in[i + 1], c_in) if sx > 0 else (v_in[i + 1], v_in[i], c_in)
        f = bm.faces.new(pts)
        f.material_index = mat_trim
        f.smooth = False
    fb = bm.faces.new((v_in[-1], v_in[0], c_in) if sx > 0 else (v_in[0], v_in[-1], c_in))
    fb.material_index = mat_trim
    fb.smooth = False

def build_box_clean(canon_keys, canon_list):
    bm = bmesh.new()
    mi = {k: canon_keys.index(k) for k in canon_keys}
    hx = 1.18
    by0, by1 = -3.28, 1.38
    bz0, bz1 = 0.92, 3.08
    cy0, cy1 = 1.42, 3.26
    cx = 1.08
    cz0, cz1 = 0.56, 2.54

    _add_cuboid(bm, 0.0, 0.5*(by0 + by1), 0.5*(bz0 + bz1), hx*2.0, by1 - by0, bz1 - bz0, mi["body_paint"], bevel=0.05, bevel_segs=2, smooth=False)
    for sx in (-1.0, 1.0):
        _add_cuboid(bm, sx*(hx - 0.01), 0.5*(by0 + by1), bz1 - 0.02, 0.06, by1 - by0 + 0.02, 0.07, mi["chrome"], bevel=0.015)
        _add_cuboid(bm, sx*(hx - 0.01), 0.5*(by0 + by1), bz0 + 0.02, 0.06, by1 - by0 + 0.02, 0.07, mi["chrome"], bevel=0.015)
        for ry in (-2.9, -2.1, -1.3, -0.5, 0.3, 1.1):
            _add_cuboid(bm, sx*(hx + 0.004), ry, 0.5*(bz0 + bz1), 0.016, 0.045, (bz1 - bz0)*0.88, mi["body_paint"], bevel=0.004)
            _add_cuboid(bm, sx*(hx - 0.015), ry, bz1 - 0.05, 0.03, 0.08, 0.035, mi["emissive_taillight"] if ry < -1.0 else mi["emissive_headlight"])
    _add_cuboid(bm, 0.0, by0 + 0.015, 0.5*(bz0 + bz1), hx*1.82, 0.04, (bz1 - bz0)*0.88, mi["trim"], bevel=0.01)
    _add_cuboid(bm, 0.0, by0 + 0.002, 0.5*(bz0 + bz1), hx*1.68, 0.03, (bz1 - bz0)*0.82, mi["chrome"], bevel=0.006)
    n_slats = 12
    sh_z0 = bz0 + 0.14
    sh_h = (bz1 - bz0) * 0.80 / n_slats
    for sz in range(n_slats):
        cz_s = sh_z0 + (sz + 0.5) * sh_h
        _add_cuboid(bm, 0.0, by0 - 0.006, cz_s, hx*1.66, 0.020, sh_h * 0.82, mi["body_paint"], bevel=0.004)
    _add_cuboid(bm, 0.0, by0 - 0.014, sh_z0 + 0.06, 0.36, 0.022, 0.04, mi["chrome"], bevel=0.005)

    for sx in (-0.42, 0.42):
        _add_cuboid(bm, sx, 0.5*(by0 + cy1 - 0.12), 0.72, 0.14, cy1 - by0 - 0.18, 0.24, mi["trim"], bevel=0.01)
    for sx in (-0.86, 0.86):
        _add_cuboid(bm, sx, 0.20, 0.66, 0.36, 0.95, 0.34, mi["trim"], bevel=0.03)
    _add_cuboid(bm, 0.0, by0 - 0.05, 0.52, hx*1.92, 0.14, 0.14, mi["trim"], bevel=0.02)
    for sx in (-1.0, 1.0):
        _add_cuboid(bm, sx*0.82, by0 - 0.04, 0.72, 0.32, 0.06, 0.12, mi["emissive_taillight"], bevel=0.01)

    cab_stations = [
        _rounded_rect_ring(cy0,        cx,        cz0, cz1,       ch_side=0.06, ch_top=0.14, pinch_top=0.06, front_taper=0.00),
        _rounded_rect_ring(cy1 - 0.44, cx,        cz0, cz1,       ch_side=0.06, ch_top=0.14, pinch_top=0.06, front_taper=0.00),
        _rounded_rect_ring(cy1 - 0.20, cx - 0.02, cz0, 1.48,      ch_side=0.06, ch_top=0.10, pinch_top=0.02, front_taper=0.02),
        _rounded_rect_ring(cy1,        cx - 0.06, cz0 + 0.04, 1.38, ch_side=0.08, ch_top=0.12, pinch_top=0.04, front_taper=0.05),
    ]
    _add_loft(bm, cab_stations, mi["body_paint"], cap_start=True, cap_end=True, smooth=True)

    _add_cuboid(bm, 0.0, 0.5*(cy0 + cy1 - 0.22), 1.98, cx*1.86, cy1 - cy0 - 0.28, 1.00, mi["interior"])
    ws_y0, ws_y1 = cy1 - 0.42, cy1 - 0.16
    ws_z0, ws_z1 = 1.46, 2.40
    ws_dy = ws_y1 - ws_y0
    ws_dz = ws_z1 - ws_z0
    ws_ang = math.atan2(ws_dy, ws_dz)
    ws_len = math.hypot(ws_dy, ws_dz)
    rot_ws = (ws_ang, 0.0, 0.0)
    _add_cuboid(bm, 0.0, 0.5*(ws_y0 + ws_y1) + 0.02, 0.5*(ws_z0 + ws_z1), (cx - 0.08)*2.0, 0.08, ws_len + 0.08, mi["trim"], bevel=0.02, rot=rot_ws)
    _add_cuboid(bm, 0.0, 0.5*(ws_y0 + ws_y1) + 0.04, 0.5*(ws_z0 + ws_z1), (cx - 0.14)*2.0, 0.06, ws_len * 0.88, mi["glass"], bevel=0.01, rot=rot_ws)
    _add_cuboid(bm, 0.0, 0.5*(cy0 + cy1 - 0.34), cz1 - 0.02, cx*1.90, cy1 - cy0 - 0.32, 0.14, mi["body_paint"], bevel=0.05, smooth=True)
    for sx in (-1.0, 1.0):
        _add_cuboid(bm, sx*(cx - 0.03), 0.5*(cy0 + cy1 - 0.32), 1.94, 0.08, cy1 - cy0 - 0.42, 0.82, mi["trim"], bevel=0.01)
        _add_cuboid(bm, sx*(cx - 0.015), 0.5*(cy0 + cy1 - 0.34), 1.94, 0.06, cy1 - cy0 - 0.50, 0.72, mi["glass"], bevel=0.008)
        _add_cuboid(bm, sx*(cx + 0.12), cy1 - 0.32, 1.88, 0.06, 0.14, 0.42, mi["trim"], bevel=0.015)
        _add_cuboid(bm, sx*(cx + 0.05), cy1 - 0.32, 1.88, 0.16, 0.03, 0.03, mi["trim"])
        _add_cuboid(bm, sx*0.80, cy1 - 0.015, 0.88, 0.30, 0.05, 0.16, mi["emissive_headlight"], bevel=0.01)
        _add_cuboid(bm, sx*0.80, cy1 - 0.004, 0.88, 0.34, 0.04, 0.19, mi["trim"], bevel=0.01)
        _add_cuboid(bm, sx*0.80, cy1 + 0.014, 0.88, 0.32, 0.02, 0.17, mi["glass"], bevel=0.008, smooth=True)
        _add_cuboid(bm, sx*0.92, cy1 - 0.48, 0.72, 0.26, 0.86, 0.44, mi["trim"], bevel=0.03)
    _add_cuboid(bm, 0.0, cy1 + 0.02, 0.62, cx*2.02, 0.16, 0.24, mi["trim"], bevel=0.04)
    _add_cuboid(bm, 0.0, cy1 + 0.015, 0.96, 1.18, 0.06, 0.34, mi["trim"], bevel=0.015)
    for gz in (0.86, 0.96, 1.06):
        _add_cuboid(bm, 0.0, cy1 + 0.03, gz, 1.10, 0.03, 0.025, mi["chrome"])

    bmesh.ops.recalc_face_normals(bm, faces=bm.faces[:])
    bmesh.ops.triangulate(bm, faces=bm.faces[:])
    me = bpy.data.meshes.new("box")
    bm.to_mesh(me); bm.free()
    for cm in canon_list:
        me.materials.append(cm)
    obj = bpy.data.objects.new("box", me)
    bpy.context.scene.collection.objects.link(obj)

    wheels = [
        (-1.02,  2.42, 0.44, 0.44, 0.28),
        ( 1.02,  2.42, 0.44, 0.44, 0.28),
        (-1.00, -1.68, 0.44, 0.44, 0.36),
        ( 1.00, -1.68, 0.44, 0.44, 0.36),
    ]
    w_obj = build_clean_wheels(wheels, canon_list[mi["tyre"]], canon_list[mi["rim"]], canon_list[mi["brake_disc"]], n_spokes=6)
    return obj, [w_obj]

def build_bus_clean(canon_keys, canon_list):
    bm = bmesh.new()
    mi = {k: canon_keys.index(k) for k in canon_keys}
    hx = 1.24
    hy = 5.88
    z_bot = 0.38
    z_sill1 = 1.22
    z_top1 = 1.98
    z_sill2 = 2.24
    z_top2 = 3.04
    z_roof = 3.52

    belt_stations = [
        _rounded_rect_ring(-hy,        hx,        z_bot, z_sill1, ch_side=0.06, ch_top=0.04, pinch_top=0.01, front_taper=0.06),
        _rounded_rect_ring(-hy + 0.35, hx,        z_bot, z_sill1, ch_side=0.06, ch_top=0.04, pinch_top=0.01, front_taper=0.00),
        _rounded_rect_ring( hy - 0.50, hx,        z_bot, z_sill1, ch_side=0.06, ch_top=0.04, pinch_top=0.01, front_taper=0.00),
        _rounded_rect_ring( hy,        hx,        z_bot + 0.04, z_sill1, ch_side=0.08, ch_top=0.06, pinch_top=0.02, front_taper=0.10),
    ]
    _add_loft(bm, belt_stations, mi["body_paint"], cap_start=True, cap_end=True, smooth=True)

    mid_stations = [
        _rounded_rect_ring(-hy,        hx, z_top1, z_sill2, ch_side=0.02, ch_top=0.02, pinch_top=0.01, front_taper=0.05),
        _rounded_rect_ring(-hy + 0.35, hx, z_top1, z_sill2, ch_side=0.02, ch_top=0.02, pinch_top=0.01, front_taper=0.00),
        _rounded_rect_ring( hy - 0.50, hx, z_top1, z_sill2, ch_side=0.02, ch_top=0.02, pinch_top=0.01, front_taper=0.00),
        _rounded_rect_ring( hy - 0.04, hx, z_top1, z_sill2, ch_side=0.02, ch_top=0.02, pinch_top=0.01, front_taper=0.08),
    ]
    _add_loft(bm, mid_stations, mi["body_paint"], cap_start=True, cap_end=True, smooth=True)

    roof_stations = [
        _rounded_rect_ring(-hy,        hx, z_top2, z_roof, ch_side=0.03, ch_top=0.22, pinch_top=0.14, front_taper=0.06),
        _rounded_rect_ring(-hy + 0.45, hx, z_top2, z_roof, ch_side=0.03, ch_top=0.22, pinch_top=0.14, front_taper=0.00),
        _rounded_rect_ring( hy - 0.65, hx, z_top2, z_roof, ch_side=0.03, ch_top=0.22, pinch_top=0.14, front_taper=0.00),
        _rounded_rect_ring( hy - 0.16, hx, z_top2, z_roof - 0.04, ch_side=0.04, ch_top=0.20, pinch_top=0.16, front_taper=0.10),
    ]
    _add_loft(bm, roof_stations, mi["body_paint"], cap_start=True, cap_end=True, smooth=True)

    _add_cuboid(bm, 0.0, 0.0, z_bot + 0.07, hx*2.04, hy*1.98, 0.14, mi["trim"], bevel=0.02)
    _add_cuboid(bm, 0.0,  hy + 0.02, z_bot + 0.12, hx*1.92, 0.18, 0.24, mi["trim"], bevel=0.04)
    _add_cuboid(bm, 0.0, -hy - 0.02, z_bot + 0.12, hx*1.94, 0.18, 0.24, mi["trim"], bevel=0.04)
    for ay in (-2.5, 0.4, 3.2):
        _add_cuboid(bm, 0.0, ay, z_roof + 0.08, 1.38, 1.60, 0.16, mi["trim"], bevel=0.03)

    _add_cuboid(bm, 0.0, -0.04, z_sill1 - 0.04, (hx - 0.14)*2.0, (hy - 0.14)*2.0, 0.16, mi["interior"])
    _add_cuboid(bm, 0.0, -0.04, z_sill2 - 0.04, (hx - 0.14)*2.0, (hy - 0.14)*2.0, 0.16, mi["interior"])
    _add_cuboid(bm, 0.0, -0.04, z_top2 + 0.01,  (hx - 0.18)*2.0, (hy - 0.18)*2.0, 0.10, mi["interior"])
    _add_cuboid(bm, 0.0, -hy + 0.10, 0.5*(z_sill1 + z_top1), (hx - 0.14)*2.0, 0.16, z_top1 - z_sill1 + 0.06, mi["body_paint"])
    _add_cuboid(bm, 0.0, -hy + 0.12, 0.5*(z_sill2 + z_top2), (hx - 0.14)*2.0, 0.18, z_top2 - z_sill2 + 0.06, mi["interior"])
    _add_cuboid(bm, 0.0, -0.08, 0.5*(z_sill1 + z_top2), (hx - 0.34)*2.0, (hy - 0.44)*2.0, (z_top2 - z_sill1)*0.94, mi["interior"])
    _add_cuboid(bm, 0.0,  0.0, 0.5*(z_sill1 + z_top1), 0.36, (hy - 0.32)*2.0, z_top1 - z_sill1 - 0.04, mi["interior"])
    for z_deck in (z_sill1 - 0.02, z_sill2 - 0.02):
        for r_idx in range(10):
            sy = -4.8 + r_idx * 1.05
            for sx in (-0.68, 0.68):
                _add_cuboid(bm, sx, sy, z_deck + 0.22, 0.56, 0.42, 0.14, mi["interior"], bevel=0.02)
                _add_cuboid(bm, sx, sy - 0.16, z_deck + 0.52, 0.54, 0.10, 0.52, mi["interior"], bevel=0.02)

    for sx in (-1.0, 1.0):
        _add_cuboid(bm, sx*(hx - 0.095), 0.0, 0.5*(z_sill1 + z_top1), 0.025, (hy - 0.24)*2.0, z_top1 - z_sill1 + 0.02, mi["glass"])
        _add_cuboid(bm, sx*(hx - 0.095), -0.06, 0.5*(z_sill2 + z_top2), 0.025, (hy - 0.28)*2.0, z_top2 - z_sill2 + 0.02, mi["glass"])
        pillar_ys = [-5.70, -4.40, -3.05, -1.70, -0.35, 1.00, 2.35, 3.70, 5.05, 5.72]
        for py in pillar_ys:
            pw = 0.34 if abs(py) > 5.4 else 0.20
            _add_cuboid(bm, sx*(hx - 0.045), py, 0.5*(z_sill1 + z_top1), 0.09, pw, z_top1 - z_sill1 + 0.02, mi["trim"], bevel=0.012)
            _add_cuboid(bm, sx*(hx - 0.045), py, 0.5*(z_sill2 + z_top2), 0.09, pw, z_top2 - z_sill2 + 0.02, mi["trim"], bevel=0.012)
        _add_cuboid(bm, sx*(hx - 0.02), -0.04, z_sill1 + 0.015, 0.07, (hy - 0.12)*2.0, 0.045, mi["trim"])
        _add_cuboid(bm, sx*(hx - 0.02), -0.04, z_top1  - 0.015, 0.07, (hy - 0.12)*2.0, 0.045, mi["trim"])
        _add_cuboid(bm, sx*(hx - 0.02), -0.08, z_sill2 + 0.015, 0.07, (hy - 0.16)*2.0, 0.045, mi["trim"])
        _add_cuboid(bm, sx*(hx - 0.02), -0.08, z_top2  - 0.015, 0.07, (hy - 0.16)*2.0, 0.045, mi["trim"])
        _add_cuboid(bm, sx*(hx + 0.12), hy - 0.12, 1.84, 0.06, 0.12, 0.38, mi["trim"], bevel=0.015)
        _add_cuboid(bm, sx*0.84, hy - 0.03, 0.72, 0.30, 0.06, 0.14, mi["emissive_headlight"], bevel=0.012)
        _add_cuboid(bm, sx*0.84, hy - 0.01, 0.72, 0.35, 0.04, 0.18, mi["trim"], bevel=0.012)
        _add_cuboid(bm, sx*0.84, hy + 0.01, 0.72, 0.32, 0.02, 0.15, mi["glass"], bevel=0.008, smooth=True)
        _add_cuboid(bm, sx*0.86, -hy - 0.01, 0.76, 0.32, 0.06, 0.18, mi["emissive_taillight"], bevel=0.015)

    _add_cuboid(bm, 0.0, hy - 0.01, 0.5*(z_sill1 + z_top1), (hx - 0.08)*2.0, 0.05, z_top1 - z_sill1 + 0.04, mi["trim"], bevel=0.015)
    _add_cuboid(bm, 0.0, hy + 0.01, 0.5*(z_sill1 + z_top1), (hx - 0.12)*2.0, 0.04, z_top1 - z_sill1 + 0.01, mi["glass"])
    _add_cuboid(bm, 0.0, hy - 0.04, 0.5*(z_sill2 + z_top2), (hx - 0.10)*2.0, 0.05, z_top2 - z_sill2 + 0.04, mi["trim"], bevel=0.015, rot=(0.08, 0.0, 0.0))
    _add_cuboid(bm, 0.0, hy - 0.02, 0.5*(z_sill2 + z_top2), (hx - 0.14)*2.0, 0.04, z_top2 - z_sill2 + 0.01, mi["glass"], rot=(0.08, 0.0, 0.0))
    _add_cuboid(bm, 0.0, hy - 0.12, 0.5*(z_sill1 + z_top2), (hx - 0.12)*2.0, 0.16, z_top2 - z_sill1, mi["interior"])
    _add_cuboid(bm, 0.0, hy + 0.015, 2.11, 1.48, 0.06, 0.22, mi["trim"], bevel=0.015)
    _add_cuboid(bm, 0.0, hy + 0.01, 0.72, 1.06, 0.04, 0.24, mi["chrome"], bevel=0.01)
    for gz in (0.64, 0.72, 0.80):
        _add_cuboid(bm, 0.0, hy + 0.025, gz, 0.98, 0.03, 0.025, mi["trim"])
    _add_cuboid(bm, 0.0, -hy + 0.06, 0.5*(z_sill2 + z_top2), (hx - 0.14)*2.0, 0.04, z_top2 - z_sill2 - 0.04, mi["glass"])

    wheels = [
        (-1.12,  3.50, 0.56, 0.56, 0.34),
        ( 1.12,  3.50, 0.56, 0.56, 0.34),
        (-1.12, -2.55, 0.56, 0.56, 0.34),
        ( 1.12, -2.55, 0.56, 0.56, 0.34),
        (-1.12, -3.72, 0.56, 0.56, 0.34),
        ( 1.12, -3.72, 0.56, 0.56, 0.34),
    ]
    for wx, wy, wz, wr, ww in wheels:
        _add_wheel_arch_well(bm, wx, wy, wr * 1.06, ww * 1.10, mi["trim"])

    bmesh.ops.recalc_face_normals(bm, faces=bm.faces[:])
    bmesh.ops.triangulate(bm, faces=bm.faces[:])
    me = bpy.data.meshes.new("bus")
    bm.to_mesh(me); bm.free()
    for cm in canon_list:
        me.materials.append(cm)
    obj = bpy.data.objects.new("bus", me)
    bpy.context.scene.collection.objects.link(obj)
    w_obj = build_clean_wheels(wheels, canon_list[mi["tyre"]], canon_list[mi["rim"]], canon_list[mi["brake_disc"]], n_spokes=6)
    return obj, [w_obj]

def build_tram_clean(canon_keys, canon_list):
    bm = bmesh.new()
    mi = {k: canon_keys.index(k) for k in canon_keys}
    hx = 1.24
    hy = 6.75
    z0 = 0.40
    z_belt = 1.18
    z_top = 2.44
    z_roof = 3.22

    lower_stations = [
        _rounded_rect_ring(-hy,        hx, z0, z_belt, ch_side=0.06, ch_top=0.04, pinch_top=0.02, front_taper=0.22),
        _rounded_rect_ring(-hy + 0.70, hx, z0, z_belt, ch_side=0.06, ch_top=0.04, pinch_top=0.02, front_taper=0.00),
        _rounded_rect_ring( hy - 0.70, hx, z0, z_belt, ch_side=0.06, ch_top=0.04, pinch_top=0.02, front_taper=0.00),
        _rounded_rect_ring( hy,        hx, z0, z_belt, ch_side=0.06, ch_top=0.04, pinch_top=0.02, front_taper=0.22),
    ]
    _add_loft(bm, lower_stations, mi["body_paint"], cap_start=True, cap_end=True, smooth=True)

    upper_stations = [
        _rounded_rect_ring(-hy + 0.16, hx, z_top, z_roof, ch_side=0.03, ch_top=0.22, pinch_top=0.14, front_taper=0.20),
        _rounded_rect_ring(-hy + 0.75, hx, z_top, z_roof, ch_side=0.03, ch_top=0.22, pinch_top=0.14, front_taper=0.00),
        _rounded_rect_ring( hy - 0.75, hx, z_top, z_roof, ch_side=0.03, ch_top=0.22, pinch_top=0.14, front_taper=0.00),
        _rounded_rect_ring( hy - 0.16, hx, z_top, z_roof, ch_side=0.03, ch_top=0.22, pinch_top=0.14, front_taper=0.20),
    ]
    _add_loft(bm, upper_stations, mi["body_paint"], cap_start=True, cap_end=True, smooth=True)

    _add_cuboid(bm, 0.0, 0.0, 0.44, hx*1.92, (hy - 0.12)*2.0, 0.14, mi["trim"], bevel=0.02)
    _add_cuboid(bm, 0.0, 0.0, 1.12, (hx - 0.14)*2.0, (hy - 0.25)*2.0, 0.14, mi["interior"])
    _add_cuboid(bm, 0.0, 0.0, z_top + 0.02, (hx - 0.18)*2.0, (hy - 0.30)*2.0, 0.10, mi["interior"])
    _add_cuboid(bm, 0.0, 0.0, 0.5*(z_belt + z_top), (hx - 0.34)*2.0, (hy - 0.72)*2.0, (z_top - z_belt)*0.94, mi["interior"])
    for si in range(9):
        sy = -4.6 + si * 1.15
        for sx in (-0.70, 0.70):
            _add_cuboid(bm, sx, sy, 1.36, 0.48, 0.44, 0.16, mi["interior"], bevel=0.02)
            _add_cuboid(bm, sx, sy - 0.16, 1.66, 0.46, 0.10, 0.52, mi["interior"], bevel=0.02)
    for ey in (-hy + 0.65, hy - 0.65):
        _add_cuboid(bm, 0.0, ey, 1.50, 1.40, 0.28, 0.70, mi["interior"], bevel=0.02)

    for sx in (-1.0, 1.0):
        _add_cuboid(bm, sx*(hx - 0.03), 0.0, 0.52, 0.06, 3.2, 0.14, mi["body_paint"], bevel=0.02)
    for by in (-3.8, 3.8):
        _add_cuboid(bm, 0.0, by, 0.28, 2.02, 2.35, 0.24, mi["trim"], bevel=0.03)
        _add_cuboid(bm, 0.0, by, 0.42, 2.18, 2.50, 0.14, mi["trim"], bevel=0.03)
        for ay in (by - 0.72, by + 0.72):
            _add_cuboid(bm, 0.0, ay, 0.30, 1.76, 0.20, 0.18, mi["trim"])
            for sx in (-0.90, 0.90):
                m_ax = Matrix.Translation((sx, ay, 0.30)) @ Matrix.Rotation(math.pi * 0.5, 4, "Y")
                res_w = bmesh.ops.create_cone(bm, cap_ends=True, cap_tris=True, segments=20, radius1=0.30, radius2=0.30, depth=0.16, matrix=m_ax)
                wset = set(res_w["verts"])
                for f in bm.faces:
                    if all(v in wset for v in f.verts):
                        f.material_index = mi["brake_disc"]
                        f.smooth = True
                _add_cuboid(bm, sx + (0.09 if sx > 0 else -0.09), ay, 0.30, 0.09, 0.24, 0.22, mi["trim"], bevel=0.02)

    for sx in (-1.0, 1.0):
        _add_cuboid(bm, sx*(hx - 0.08), 0.0, 0.5*(z_belt + z_top), 0.03, (hy - 0.22)*2.0, z_top - z_belt + 0.02, mi["glass"])
        _add_cuboid(bm, sx*(hx - 0.02), 0.0, z_belt + 0.02, 0.07, (hy - 0.14)*2.0, 0.05, mi["trim"])
        _add_cuboid(bm, sx*(hx - 0.02), 0.0, z_top  - 0.02, 0.07, (hy - 0.14)*2.0, 0.05, mi["trim"])
        for bi in range(8):
            py = -hy + 0.50 + bi * ((hy - 0.50)*2.0 / 7.0)
            pw = 0.26 if bi in (0, 3, 4, 7) else 0.18
            _add_cuboid(bm, sx*(hx - 0.045), py, 0.5*(z_belt + z_top), 0.08, pw, z_top - z_belt + 0.02, mi["trim"], bevel=0.015)

    for ey_s in (-1.0, 1.0):
        ey = ey_s * hy
        rot_w = (-ey_s * 0.13, 0.0, 0.0)
        _add_cuboid(bm, 0.0, ey - ey_s*0.21, 0.5*(z_belt + z_top), (hx - 0.20)*2.0, 0.05, z_top - z_belt + 0.04, mi["trim"], bevel=0.015, rot=rot_w)
        _add_cuboid(bm, 0.0, ey - ey_s*0.18, 0.5*(z_belt + z_top), (hx - 0.26)*2.0, 0.04, z_top - z_belt + 0.01, mi["glass"], rot=rot_w)
        _add_cuboid(bm, 0.0, ey - ey_s*0.34, 0.5*(z_belt + z_top), (hx - 0.18)*2.0, 0.20, z_top - z_belt, mi["interior"])
        b_stations = [
            _rounded_rect_ring(ey - ey_s*0.36, hx + 0.02, z0 - 0.01, z0 + 0.24, ch_side=0.04, ch_top=0.04, pinch_top=0.01, front_taper=0.06),
            _rounded_rect_ring(ey + ey_s*0.04, hx + 0.02, z0 - 0.01, z0 + 0.24, ch_side=0.04, ch_top=0.04, pinch_top=0.01, front_taper=0.22),
        ]
        if ey_s < 0:
            b_stations = [b_stations[1], b_stations[0]]
        _add_loft(bm, b_stations, mi["trim"], cap_start=True, cap_end=True, smooth=True)
        _add_cuboid(bm, 0.0, ey - ey_s*0.18, z_top + 0.16, 1.32, 0.08, 0.20, mi["trim"], bevel=0.02)
        for sx in (-1.0, 1.0):
            _add_strut(bm, (sx*(hx - 0.11), ey - ey_s*0.21, z_belt + 0.03), (sx*(hx - 0.15), ey - ey_s*0.24, z_top + 0.02), 0.15, 0.15, mi["trim"], bevel=0.02)
            _add_cuboid(bm, sx*0.72, ey - ey_s*0.01, z0 + 0.42, 0.24, 0.05, 0.12, mi["emissive_headlight"] if ey_s > 0 else mi["emissive_taillight"], bevel=0.012)
            _add_cuboid(bm, sx*0.72, ey + ey_s*0.01, z0 + 0.42, 0.28, 0.04, 0.15, mi["trim"], bevel=0.012)
            _add_cuboid(bm, sx*0.72, ey + ey_s*0.028, z0 + 0.42, 0.25, 0.02, 0.13, mi["glass"], bevel=0.008, smooth=True)

    for pod_y in (-3.4, 3.4):
        _add_cuboid(bm, 0.0, pod_y, z_roof + 0.12, 1.36, 1.85, 0.22, mi["trim"], bevel=0.04)
    _add_cuboid(bm, 0.0, 0.0, z_roof + 0.08, 1.15, 1.40, 0.14, mi["trim"], bevel=0.02)
    _add_cuboid(bm, 0.0, -0.35, z_roof + 0.36, 0.06, 0.90, 0.05, mi["chrome"], rot=(0.55, 0.0, 0.0))
    _add_cuboid(bm, 0.0,  0.10, z_roof + 0.72, 0.06, 0.90, 0.05, mi["chrome"], rot=(-0.55, 0.0, 0.0))
    _add_cuboid(bm, 0.0, -0.30, z_roof + 0.94, 1.32, 0.14, 0.04, mi["chrome"], bevel=0.01)

    bmesh.ops.recalc_face_normals(bm, faces=bm.faces[:])
    bmesh.ops.triangulate(bm, faces=bm.faces[:])
    me = bpy.data.meshes.new("tram")
    bm.to_mesh(me); bm.free()
    for cm in canon_list:
        me.materials.append(cm)
    obj = bpy.data.objects.new("tram", me)
    bpy.context.scene.collection.objects.link(obj)
    return obj, []

def finalize_export(vname, body, extra_objs):
    if extra_objs:
        bpy.ops.object.select_all(action="DESELECT")
        body.select_set(True)
        for xo in extra_objs:
            xo.select_set(True)
        bpy.context.view_layer.objects.active = body
        bpy.ops.object.join()

    mn_z_final = min(v.co.z for v in body.data.vertices)
    if abs(mn_z_final) > 1e-4:
        for v in body.data.vertices:
            v.co.z -= mn_z_final
    bpy.context.view_layer.objects.active = body
    es = body.modifiers.new("EdgeSplit", "EDGE_SPLIT")
    es.split_angle = math.radians(24.0 if vname in ("bus", "box", "tram") else 38.0)
    bpy.ops.object.modifier_apply(modifier="EdgeSplit")

    bm_uv = bmesh.new()
    bm_uv.from_mesh(body.data)
    uv_l = bm_uv.loops.layers.uv.verify()
    vs_uv = [v.co for v in bm_uv.verts]
    mn_u = Vector((min(v.x for v in vs_uv), min(v.y for v in vs_uv), min(v.z for v in vs_uv)))
    mx_u = Vector((max(v.x for v in vs_uv), max(v.y for v in vs_uv), max(v.z for v in vs_uv)))
    span = Vector((max(mx_u.x - mn_u.x, 0.1), max(mx_u.y - mn_u.y, 0.1), max(mx_u.z - mn_u.z, 0.1)))
    for f in bm_uv.faces:
        n = f.normal
        ax, ay, az = abs(n.x), abs(n.y), abs(n.z)
        for lp in f.loops:
            co = lp.vert.co
            if az >= ax and az >= ay:
                u_v, v_v = (co.x - mn_u.x) / span.x, (co.y - mn_u.y) / span.y
            elif ax >= ay:
                u_v, v_v = (co.y - mn_u.y) / span.y, (co.z - mn_u.z) / span.z
            else:
                u_v, v_v = (co.x - mn_u.x) / span.x, (co.z - mn_u.z) / span.z
            lp[uv_l].uv = (max(0.02, min(0.98, 0.04 + 0.92 * u_v)), max(0.02, min(0.98, 0.04 + 0.92 * v_v)))
    bm_uv.to_mesh(body.data)
    bm_uv.free()

    while len(body.data.color_attributes) > 0:
        body.data.color_attributes.remove(body.data.color_attributes[0])
    used_imgs = set()
    for m in body.data.materials:
        if m and m.use_nodes:
            for nd in m.node_tree.nodes:
                if nd.type == "TEX_IMAGE" and nd.image:
                    used_imgs.add(nd.image.name)
    for im in list(bpy.data.images):
        if im.name not in used_imgs:
            bpy.data.images.remove(im)

    os.makedirs(OUT_DIR, exist_ok=True)
    out_glb = os.path.join(OUT_DIR, f"{vname}.glb")
    bpy.ops.object.select_all(action="DESELECT")
    body.select_set(True)
    bpy.ops.export_scene.gltf(
        filepath=out_glb,
        export_format="GLB",
        use_selection=True,
        export_yup=True,
        export_texcoords=True,
        export_normals=True,
        export_materials="EXPORT",
        export_image_format="AUTO",
    )
    tris = sum(max(1, len(p.vertices) - 2) for p in body.data.polygons)
    print(f"VEHICLE {vname:10s} tris={tris:6d} bytes={os.path.getsize(out_glb):7d}")

def build_vehicle(vname, src_dir):
    src_fn, yaw_deg, target_y, target_tris, rep_wheels, mode, target_max_z = SPECS[vname]
    bpy.ops.wm.read_factory_settings(use_empty=True)
    canon_map, canon_keys, canon_list = build_canon_mats(vname)

    if mode == "box":
        body, extras = build_box_clean(canon_keys, canon_list)
        finalize_export(vname, body, extras)
        return
    if mode == "bus":
        body, extras = build_bus_clean(canon_keys, canon_list)
        if extras:
            bpy.ops.object.select_all(action="DESELECT")
            body.select_set(True)
            for xo in extras:
                xo.select_set(True)
            bpy.context.view_layer.objects.active = body
            bpy.ops.object.join()
            extras = []
        cur_tris = sum(max(1, len(p.vertices) - 2) for p in body.data.polygons)
        if cur_tris > target_tris:
            mod = body.modifiers.new("DecBus", "DECIMATE")
            mod.ratio = float(target_tris - 250) / float(cur_tris)
            mod.use_collapse_triangulate = True
            if hasattr(mod, "delimit"):
                try:
                    mod.delimit = {"MATERIAL"}
                except Exception:
                    pass
            bpy.context.view_layer.objects.active = body
            bpy.ops.object.modifier_apply(modifier="DecBus")
        finalize_export(vname, body, extras)
        return
    if mode == "tram":
        body, extras = build_tram_clean(canon_keys, canon_list)
        finalize_export(vname, body, extras)
        return

    raw_path = os.path.join(src_dir, src_fn)
    out_path = os.path.join(OUT_DIR, f"{vname}.glb")
    if not os.path.exists(raw_path):
        bpy.ops.import_scene.gltf(filepath=out_path)
        meshes = [o for o in bpy.context.scene.objects if o.type == "MESH" and len(o.data.polygons) > 0]
        bpy.ops.object.select_all(action="DESELECT")
        for o in meshes:
            o.select_set(True)
            o.parent = None
        bpy.context.view_layer.objects.active = meshes[0]
        if len(meshes) > 1:
            bpy.ops.object.join()
        body = bpy.context.view_layer.objects.active
        bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
        face_targets = []
        for f in body.data.polygons:
            m = body.data.materials[f.material_index] if f.material_index < len(body.data.materials) else None
            mn = m.name.lower().split(".")[0] if m else "trim"
            face_targets.append(canon_keys.index(mn) if mn in canon_keys else canon_keys.index("trim"))
        body.data.materials.clear()
        for cm in canon_list:
            body.data.materials.append(cm)
        for f, ti in zip(body.data.polygons, face_targets):
            f.material_index = ti
        cur_tris = sum(max(1, len(p.vertices) - 2) for p in body.data.polygons)
        if cur_tris > target_tris:
            mod = body.modifiers.new("Dec", "DECIMATE")
            mod.ratio = float(target_tris - 180) / float(cur_tris)
            mod.use_collapse_triangulate = True
            bpy.context.view_layer.objects.active = body
            bpy.ops.object.modifier_apply(modifier="Dec")
        finalize_export(vname, body, [])
        return

    bpy.ops.import_scene.gltf(filepath=raw_path)
    drop_kw = (
        "bolt", "screw", "nut", "caliper", "disc", "brake", "suspension", "spring",
        "exhaust", "transmission", "axle", "engine", "wiper", "emblem", "logo", "badge", "text",
        "liner", "inner", "carpet", "floor", "seat", "dash", "console", "shell", "doorpanel",
        "rearview", "rearshelf", "ceiling", "stalk", "pedal", "knob", "speedo", "vent",
        "wheelhub", "infotainment", "leafcatcher", "camera", "circle.001", "circle.002",
        "circle.003", "circle.004",
    )
    if vname != "bicycle":
        drop_kw += ("chain",)
    if vname == "suv":
        drop_kw += ("plane.038", "plane.062")
    if vname == "hatchback":
        drop_kw += ("plane.001", "plane.008", "cube.025", "cube.026", "cube.027", "cube.028", "cube.029", "cube.030", "cube.036", "cube.037", "cube.038", "cube.039", "cube.040", "cube.041", "cube.042", "cube.043", "cube.045", "cube.048", "cube.049", "cube.050", "cube.051")

    for o in list(bpy.context.scene.objects):
        if o.type != "MESH":
            bpy.data.objects.remove(o, do_unlink=True)
            continue
        if o.data.users > 1:
            o.data = o.data.copy()
        while len(o.data.color_attributes) > 0:
            o.data.color_attributes.remove(o.data.color_attributes[0])
        o.select_set(True)
    bpy.context.view_layer.objects.active = next((o for o in bpy.context.scene.objects if o.type == "MESH"), None)
    bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)

    for o in list(bpy.context.scene.objects):
        if o.type == "MESH" and (any(k in o.name.lower() for k in drop_kw) or len(o.data.polygons) == 0):
            bpy.data.objects.remove(o, do_unlink=True)

    rot_m = Euler((0.0, 0.0, math.radians(yaw_deg)), "XYZ").to_matrix()
    meshes = [o for o in bpy.context.scene.objects if o.type == "MESH"]
    all_pts = [rot_m @ v.co for o in meshes for v in o.data.vertices]
    mn = Vector((min(p.x for p in all_pts), min(p.y for p in all_pts), min(p.z for p in all_pts)))
    mx = Vector((max(p.x for p in all_pts), max(p.y for p in all_pts), max(p.z for p in all_pts)))

    scale_y = target_y / max(mx.y - mn.y, 0.1)
    scale_xz = min(scale_y, target_max_z / max(mx.z - mn.z, 0.1)) if vname in ("saloon", "hatchback", "suv") else scale_y
    ctr_x = 0.5 * (mn.x + mx.x)
    ctr_y = 0.5 * (mn.y + mx.y)
    for o in meshes:
        for v in o.data.vertices:
            c = rot_m @ v.co
            v.co = Vector(((c.x - ctr_x) * scale_xz, (c.y - ctr_y) * scale_y, (c.z - mn.z) * scale_xz))

    mn_a = Vector((min(v.co.x for o in meshes for v in o.data.vertices), min(v.co.y for o in meshes for v in o.data.vertices), min(v.co.z for o in meshes for v in o.data.vertices)))
    mx_a = Vector((max(v.co.x for o in meshes for v in o.data.vertices), max(v.co.y for o in meshes for v in o.data.vertices), max(v.co.z for o in meshes for v in o.data.vertices)))
    wheels = extract_wheels_clusters(meshes, mn_a, mx_a) if rep_wheels else []
    meshes = [o for o in bpy.context.scene.objects if o.type == "MESH" and len(o.data.polygons) > 0]

    stats_cache = {}
    for o in meshes:
        if vname in ("hatchback", "saloon") or (vname == "suv" and "plane.002" not in o.name.lower()):
            bm_w = bmesh.new()
            bm_w.from_mesh(o.data)
            bmesh.ops.remove_doubles(bm_w, verts=bm_w.verts[:], dist=0.0006 if vname == "saloon" else 0.0014)
            bm_w.normal_update()
            if vname in ("hatchback", "saloon"):
                bmesh.ops.recalc_face_normals(bm_w, faces=bm_w.faces[:])
            bm_w.to_mesh(o.data)
            bm_w.free()
        if vname == "suv" and "cube.023" in o.name.lower():
            for v in o.data.vertices:
                if v.co.z < 0.92 and abs(v.co.y) < 1.98:
                    v.co.x *= 0.975
                    v.co.y *= 0.985
        if vname == "suv" and any(k in o.name.lower() for k in ("plane.044", "cube.023", "plane.038", "plane.062", "plane.091")):
            if len(o.data.polygons) > 6000:
                m_pre = o.modifiers.new("PreDec", "DECIMATE")
                m_pre.ratio = 550.0 / len(o.data.polygons)
                bpy.context.view_layer.objects.active = o
                bpy.ops.object.modifier_apply(modifier="PreDec")
        elif (vname == "suv" and "plane.077" in o.name.lower() and len(o.data.polygons) > 4500) or (vname == "hatchback" and ("cube.021" in o.name.lower() or "cube.044" in o.name.lower() or "cube.057" in o.name.lower()) and len(o.data.polygons) > 12000):
            target_pre = 4200.0 if vname == "suv" else 1800.0
            m_pre = o.modifiers.new("PreDec", "DECIMATE")
            m_pre.ratio = target_pre / len(o.data.polygons)
            bpy.context.view_layer.objects.active = o
            bpy.ops.object.modifier_apply(modifier="PreDec")
        if vname == "pickup" and "undercarriage" in o.name.lower():
            for v in o.data.vertices:
                v.co.x *= 0.94
                v.co.z -= 0.04
        old_mats = list(o.data.materials)
        if vname == "suv" and "plane.002" in o.name.lower():
            bm_p2 = bmesh.new()
            bm_p2.from_mesh(o.data)
            bmesh.ops.remove_doubles(bm_p2, verts=bm_p2.verts[:], dist=1e-5)
            bm_p2.faces.ensure_lookup_table()
            seen_f = set()
            comp_kind = [None] * len(bm_p2.faces)
            for f0 in bm_p2.faces:
                if f0.index in seen_f:
                    continue
                q = [f0]
                seen_f.add(f0.index)
                comp = []
                while q:
                    cur = q.pop()
                    comp.append(cur)
                    for e in cur.edges:
                        for nf in e.link_faces:
                            if nf.index not in seen_f:
                                seen_f.add(nf.index)
                                q.append(nf)
                pts = [f.calc_center_median() for f in comp]
                c_area = sum(f.calc_area() for f in comp)
                cx_mn = min(p.x for p in pts); cx_mx = max(p.x for p in pts)
                cy_mn = min(p.y for p in pts); cy_mx = max(p.y for p in pts)
                cz_mn = min(p.z for p in pts); cz_mx = max(p.z for p in pts)
                c_mid_x = 0.5 * (cx_mn + cx_mx)
                side_x = min(abs(cx_mn), abs(cx_mx))
                is_glass = (
                    (abs(c_mid_x) < 0.16 and cz_mn > 1.32 and c_area > 1.2)
                    or (abs(c_mid_x) < 0.16 and cy_mn > 0.15 and cy_mx < 1.45 and cz_mn > 0.80 and c_area > 0.9)
                    or (abs(c_mid_x) < 0.16 and cy_mx < -1.35 and cz_mn > 0.95 and c_area > 0.7)
                    or (cz_mn > 0.98 and side_x > 0.56 and c_area > 0.18)
                    or (cz_mn > 1.12 and side_x > 0.62 and cy_mx < -0.90 and c_area > 0.051)
                )
                is_trim = (not is_glass) and (c_area < 0.18 or cz_mx < 0.56)
                for f in comp:
                    fc = f.calc_center_median()
                    if is_glass:
                        comp_kind[f.index] = "glass"
                    elif is_trim or fc.z < 0.40 or (fc.y > 2.02 and abs(fc.x) < 0.52 and 0.40 < fc.z < 0.82) or (fc.y < -2.02 and cz_mx < 1.08):
                        comp_kind[f.index] = "trim"
                    else:
                        comp_kind[f.index] = "body_paint"
            bm_p2.to_mesh(o.data)
            bm_p2.free()
            new_indices = [canon_keys.index(k) for k in comp_kind]
        else:
            new_indices = []
            for p in o.data.polygons:
                m = old_mats[p.material_index] if p.material_index < len(old_mats) else None
                new_indices.append(canon_keys.index(classify_poly(vname, m, p.center, mn_a, mx_a, stats_cache)))
        o.data.materials.clear()
        for cm in canon_list:
            o.data.materials.append(cm)
        for p, ni in zip(o.data.polygons, new_indices):
            p.material_index = ni
            p.use_smooth = True

        if vname != "bicycle":
            bm_cl = bmesh.new()
            bm_cl.from_mesh(o.data)
            int_idx = canon_keys.index("interior")
            del_int = [f for f in bm_cl.faces if f.material_index == int_idx]
            if del_int:
                bmesh.ops.delete(bm_cl, geom=del_int, context="FACES")
            bm_cl.to_mesh(o.data)
            bm_cl.free()

    bpy.ops.object.select_all(action="DESELECT")
    for o in meshes:
        o.select_set(True)
    bpy.context.view_layer.objects.active = meshes[0]
    if len(meshes) > 1:
        bpy.ops.object.join()
    body = bpy.context.view_layer.objects.active
    body.name = vname

    wheel_tris_est = len(wheels) * 620
    inter_tris_est = 250 if rep_wheels and vname != "bicycle" else 0
    body_budget = max(4400, target_tris - wheel_tris_est - inter_tris_est)
    if vname in ("saloon", "hatchback"):
        bm_cln = bmesh.new()
        bm_cln.from_mesh(body.data)
        bmesh.ops.remove_doubles(bm_cln, verts=bm_cln.verts[:], dist=0.0006 if vname == "saloon" else 0.0008)
        bm_cln.to_mesh(body.data)
        bm_cln.free()
    total_raw_tris = sum(len(p.vertices) - 2 for p in body.data.polygons)
    if total_raw_tris > body_budget:
        if total_raw_tris > 120000 and vname not in ("suv", "hatchback", "saloon"):
            mod_p = body.modifiers.new("Planar", "DECIMATE")
            mod_p.decimate_type = "DISSOLVE"
            mod_p.angle_limit = math.radians(6.0)
            mod_p.delimit = {"MATERIAL"}
            bpy.context.view_layer.objects.active = body
            bpy.ops.object.modifier_apply(modifier="Planar")
            total_raw_tris = sum(len(p.vertices) - 2 for p in body.data.polygons)
        if total_raw_tris > body_budget:
            mod = body.modifiers.new("Dec", "DECIMATE")
            mod.ratio = float(body_budget) / total_raw_tris
            mod.use_collapse_triangulate = True
            if hasattr(mod, "delimit"):
                try:
                    mod.delimit = {"MATERIAL"}
                except Exception:
                    pass
            bpy.context.view_layer.objects.active = body
            bpy.ops.object.modifier_apply(modifier="Dec")

    if vname not in ("saloon", "suv", "pickup", "van"):
        bm = bmesh.new()
        bm.from_mesh(body.data)
        bm.faces.ensure_lookup_table()
        bvh = BVHTree.FromBMesh(bm)
        dirs = [Vector((1,0,0)),Vector((-1,0,0)),Vector((0,1,0)),Vector((0,-1,0)),Vector((0,0,1)),Vector((0,0,-1))]
        for f in bm.faces:
            fc = f.calc_center_median()
            fn = f.normal
            if vname == "hatchback":
                hit_pos = bvh.ray_cast(fc + fn * 0.004, fn, 5.0)[0]
                hit_neg = bvh.ray_cast(fc - fn * 0.004, -fn, 5.0)[0]
                if hit_pos is not None and hit_neg is None:
                    f.normal_flip()
            elif vname == "suv":
                out_dir = Vector((fc.x, fc.y * 0.45 if abs(fc.y) > 1.2 else 0.0, fc.z - 0.72))
                if fc.z > 0.45 and f.material_index in (0, 1) and out_dir.dot(fn) < -0.05:
                    f.normal_flip()
            else:
                out_v = sum(1 for d in dirs if d.dot(fn) > 0.1 and bvh.ray_cast(fc + fn * 0.004, d, 5.0)[0] is None)
                in_v  = sum(1 for d in dirs if d.dot(-fn) > 0.1 and bvh.ray_cast(fc - fn * 0.004, d, 5.0)[0] is None)
                if out_v == 0 and in_v >= 4:
                    f.normal_flip()
            f.smooth = True
        bm.to_mesh(body.data)
        bm.free()

    extra_objs = []
    if wheels:
        if vname == "pickup":
            for v in body.data.vertices:
                v.co.z -= 0.08
        w_min_z = min(cz - rad for _, _, cz, rad, _ in wheels)
        if abs(w_min_z) > 1e-4:
            for v in body.data.vertices:
                v.co.z -= w_min_z
            wheels = [(cx, cy, cz - w_min_z, rad, wid) for cx, cy, cz, rad, wid in wheels]
        bm_w = bmesh.new()
        bm_w.from_mesh(body.data)
        trim_idx = canon_keys.index("trim")
        hl_idx = canon_keys.index("emissive_headlight")
        glass_idx = canon_keys.index("glass")
        for wx, wy, wz, wr, ww in wheels:
            if vname == "suv":
                r_lip = wr * 1.15
                for v in bm_w.verts:
                    if abs(v.co.x - wx) < ww * 0.95 and v.co.z < wz + r_lip * 1.18:
                        dy_w = v.co.y - wy
                        dz_w = v.co.z - wz
                        rr = math.hypot(dy_w, dz_w)
                        if 0.65 * wr < rr < r_lip * 1.06 and rr > 1e-4:
                            k_s = r_lip / rr
                            v.co.y = wy + dy_w * k_s
                            v.co.z = max(0.02, wz + dz_w * k_s)
            _add_wheel_arch_well(bm_w, wx, wy, wr * 1.06, ww * 1.10, trim_idx)
        if vname != "saloon":
            _glaze_headlights(bm_w, hl_idx, trim_idx, glass_idx, conformal=(vname in ("hatchback", "suv")))
        bm_w.to_mesh(body.data)
        bm_w.free()
        extra_objs.append(build_clean_wheels(wheels, canon_list[canon_keys.index("tyre")], canon_list[canon_keys.index("rim")], canon_list[canon_keys.index("brake_disc")], n_spokes=6 if vname == "van" else 5))

    vs_b = [v.co for v in body.data.vertices]
    mn_b = Vector((min(v.x for v in vs_b), min(v.y for v in vs_b), min(v.z for v in vs_b)))
    mx_b = Vector((max(v.x for v in vs_b), max(v.y for v in vs_b), max(v.z for v in vs_b)))
    if inter_tris_est > 0:
        me_in = build_clean_interior(mn_b, mx_b, is_pickup=(vname == "pickup"), is_van=(vname == "van"))
        me_in.materials.append(canon_list[canon_keys.index("interior")])
        o_in = bpy.data.objects.new("Interior", me_in)
        bpy.context.scene.collection.objects.link(o_in)
        extra_objs.append(o_in)

    finalize_export(vname, body, extra_objs)

def main():
    args = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    bk_dir = os.environ.get("BK_VEHICLES_DIR", os.environ.get("VEHICLE_SRC_DIR", os.path.join(ROOT_DIR, "assets_src", "vehicles")))
    only = set(args) if args else None
    for nm in SPECS:
        if only is None or nm in only:
            build_vehicle(nm, bk_dir)

if __name__ == "__main__":
    main()
