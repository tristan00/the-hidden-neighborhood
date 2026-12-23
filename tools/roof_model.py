import math

import cv2
import numpy as np
import torch
import torch.nn as nn

ROOF_SHAPES = ["flat", "gabled", "hipped", "pyramidal", "skillion", "half-hipped"]
ROOF_MATERIALS = ["tile", "asphalt", "slate", "metal", "concrete"]
BACKBONE_NAME = "convnext_atto.d2_in1k"
CROP_SIZE = 128
CROP_PAD = 1.38
IN_CHANS = 5
MERC_R = 6378137.0
IMAGENET_MEAN = np.array([0.485, 0.456, 0.406], dtype=np.float32)
IMAGENET_STD = np.array([0.229, 0.224, 0.225], dtype=np.float32)
SHAPE_FEAT_DIM = 15
FEAT_DIM = 24


def proj_scales(lat0):
    p = math.radians(lat0)
    mlat = 111132.92 - 559.82 * math.cos(2.0 * p) + 1.175 * math.cos(4.0 * p)
    mlon = 111412.84 * math.cos(p) - 93.5 * math.cos(3.0 * p) + 0.118 * math.cos(5.0 * p)
    return mlat, mlon


def local_to_pixel(pts_xy, lat0, lon0, merc_box, w, h):
    mlat, mlon = proj_scales(lat0)
    mw, ms, me, mn = merc_box
    pts = np.asarray(pts_xy, dtype=np.float64)
    lat = lat0 + pts[:, 1] / mlat
    lon = lon0 + pts[:, 0] / mlon
    mx = MERC_R * np.radians(lon)
    my = MERC_R * np.log(np.tan(np.pi / 4.0 + np.radians(lat) / 2.0))
    px = (mx - mw) / (me - mw) * w
    py = (mn - my) / (mn - ms) * h
    return np.stack([px, py], axis=1).astype(np.float32)


def obb_from_ring(ring_xy):
    pts = np.asarray(ring_xy, dtype=np.float32)
    if len(pts) < 3:
        return None
    (cx, cy), (bw, bh), angle_deg = cv2.minAreaRect(pts)
    if bw < 0.5 or bh < 0.5:
        return None
    rad = math.radians(angle_deg)
    ux, uy = math.cos(rad), math.sin(rad)
    if bw >= bh:
        hl, hs = bw * 0.5, bh * 0.5
    else:
        hl, hs = bh * 0.5, bw * 0.5
        ux, uy = -uy, ux
    return float(cx), float(cy), float(ux), float(uy), float(hl), float(hs)


def ring_area_abs(pts_xy):
    pts = np.asarray(pts_xy, dtype=np.float64)
    if len(pts) < 3:
        return 0.0
    x, y = pts[:, 0], pts[:, 1]
    return float(0.5 * abs(np.dot(x, np.roll(y, -1)) - np.dot(y, np.roll(x, -1))))


def compute_roof_features(crop_rgb, mask, geom7):
    m = mask > 0
    if int(m.sum()) < 16:
        return np.concatenate([geom7, np.zeros(FEAT_DIM - 7, dtype=np.float32)])
    eroded = cv2.erode(mask, np.ones((3, 3), np.uint8)) > 0
    core = eroded if int(eroded.sum()) >= 12 else m
    f = crop_rgb.astype(np.float32)
    lum = 0.299 * f[:, :, 0] + 0.587 * f[:, :, 1] + 0.114 * f[:, :, 2]
    ys, xs = np.nonzero(core)
    lv = lum[ys, xs]
    l_mean = float(lv.mean())
    l_std = float(lv.std())
    denom = max(l_std, 5.0)
    bg_m = ~m
    bg_luma = float(lum[bg_m].mean()) if int(bg_m.sum()) >= 16 else l_mean
    bg_luma_diff = float(np.clip((l_mean - bg_luma) / 60.0, -2.0, 2.0))
    xc = xs.astype(np.float32) - float(xs.mean())
    yc = ys.astype(np.float32) - float(ys.mean())
    l_norm = lv - l_mean
    xl, xr = l_norm[xc < 0], l_norm[xc >= 0]
    yt, yb = l_norm[yc < 0], l_norm[yc >= 0]
    x_split = abs(float(xl.mean()) - float(xr.mean())) / denom if len(xl) >= 4 and len(xr) >= 4 else 0.0
    y_split = abs(float(yt.mean()) - float(yb.mean())) / denom if len(yt) >= 4 and len(yb) >= 4 else 0.0
    ss_tot = float(np.dot(l_norm, l_norm)) + 1e-4
    x_r2 = (float(np.dot(xc, l_norm)) ** 2) / (float(np.dot(xc, xc)) * ss_tot + 1e-4)
    y_r2 = (float(np.dot(yc, l_norm)) ** 2) / (float(np.dot(yc, yc)) * ss_tot + 1e-4)
    dist = cv2.distanceTransform(mask, cv2.DIST_L2, 3)[ys, xs]
    d_med = float(np.median(dist))
    outer = lv[dist <= d_med]
    inner = lv[dist > d_med]
    ec_diff = abs(float(outer.mean()) - float(inner.mean())) / denom if len(outer) >= 4 and len(inner) >= 4 else 0.0
    ridge_top = l_norm[(yc < 0) & (yc >= -4.0)]
    ridge_bot = l_norm[(yc >= 0) & (yc < 4.0)]
    ridge_step = abs(float(ridge_top.mean()) - float(ridge_bot.mean())) / denom if len(ridge_top) >= 4 and len(ridge_bot) >= 4 else 0.0
    gx = cv2.Sobel(lum, cv2.CV_32F, 1, 0, ksize=3)
    gy = cv2.Sobel(lum, cv2.CV_32F, 0, 1, ksize=3)
    agx = float(np.abs(gx[core]).mean())
    agy = float(np.abs(gy[core]).mean())
    g_ratio = math.tanh(math.log((agx + 0.5) / (agy + 0.5)))
    g_energy = min((agx + agy) / 120.0, 2.0)
    rgb_core = f[core] / 255.0
    mr, mg, mb = float(rgb_core[:, 0].mean()), float(rgb_core[:, 1].mean()), float(rgb_core[:, 2].mean())
    cmax = rgb_core.max(axis=1)
    cmin = rgb_core.min(axis=1)
    sat = float(((cmax - cmin) / np.maximum(cmax, 1e-3)).mean())
    rmb = mr - mb
    lap = cv2.Laplacian(lum, cv2.CV_32F, ksize=3)
    lap_std = min(float(lap[core].std()) / 60.0, 2.0)
    inv_feats = np.array([
        min(x_split, 3.0) / 3.0,
        min(y_split, 3.0) / 3.0,
        min(x_r2, 1.0),
        min(y_r2, 1.0),
        min(ec_diff, 3.0) / 3.0,
        min(ridge_step, 3.0) / 3.0,
        g_ratio,
        g_energy,
    ], dtype=np.float32)
    tex_feats = np.array([
        min(l_std / 60.0, 2.0),
        mr,
        mg,
        mb,
        sat,
        rmb,
        lap_std,
        bg_luma_diff,
        float(l_mean / 255.0),
    ], dtype=np.float32)
    return np.concatenate([geom7, inv_feats, tex_feats])


def extract_crop(img_rgb, outer_rings_xy, hole_rings_xy, lat0, lon0, merc_box, crop_size=CROP_SIZE, pad=CROP_PAD, angle_jitter_deg=0.0):
    h, w = img_rgb.shape[:2]
    if not outer_rings_xy:
        return None
    all_pts = np.vstack([np.asarray(r, dtype=np.float32) for r in outer_rings_xy if len(r) >= 3])
    obb = obb_from_ring(all_pts)
    if obb is None:
        return None
    cx, cy, ux, uy, hl, hs = obb
    if angle_jitter_deg != 0.0:
        ja = math.radians(angle_jitter_deg)
        ca, sa = math.cos(ja), math.sin(ja)
        ux, uy = ux * ca - uy * sa, ux * sa + uy * ca
    half_side = max(hl, hs, 2.5) * pad
    area = sum(ring_area_abs(r) for r in outer_rings_xy) - sum(ring_area_abs(r) for r in hole_rings_xy)
    area = max(area, 1.0)
    obb_area = max(4.0 * hl * hs, 1.0)
    hull = cv2.convexHull(all_pts)
    hull_area = max(float(cv2.contourArea(hull)), area)
    aspect = max(hl / max(hs, 0.25), 1.0)
    squareness = math.exp(-((aspect - 1.0) ** 2) / 0.25)
    pixel_m = (merc_box[2] - merc_box[0]) / max(w, 1) * math.cos(math.radians(lat0))
    geom = np.array([
        math.log1p(area) / 6.0,
        min(aspect, 8.0) / 8.0,
        min(max(2.0 * hs, 1.0), 40.0) / 40.0,
        min(max(area / obb_area, 0.0), 1.0),
        min(max(area / hull_area, 0.0), 1.0),
        squareness,
        math.log1p(max(pixel_m, 0.02) * 10.0) / 3.0,
    ], dtype=np.float32)
    vx, vy = -uy, ux
    corners_local = np.array([
        [cx - ux * half_side + vx * half_side, cy - uy * half_side + vy * half_side],
        [cx + ux * half_side + vx * half_side, cy + uy * half_side + vy * half_side],
        [cx - ux * half_side - vx * half_side, cy - uy * half_side - vy * half_side],
    ], dtype=np.float32)
    src_tri = local_to_pixel(corners_local, lat0, lon0, merc_box, w, h)
    p4 = src_tri[1] + src_tri[2] - src_tri[0]
    xs_c = [src_tri[0, 0], src_tri[1, 0], src_tri[2, 0], p4[0]]
    ys_c = [src_tri[0, 1], src_tri[1, 1], src_tri[2, 1], p4[1]]
    x0 = max(0, int(math.floor(min(xs_c))) - 8)
    y0 = max(0, int(math.floor(min(ys_c))) - 8)
    x1 = min(w, int(math.ceil(max(xs_c))) + 8)
    y1 = min(h, int(math.ceil(max(ys_c))) + 8)
    if x1 <= x0 + 2 or y1 <= y0 + 2:
        return None
    roi = img_rgb[y0:y1, x0:x1]
    span_px = float(np.linalg.norm(src_tri[1] - src_tri[0]))
    scale = span_px / float(crop_size)
    if scale > 1.35:
        sig = min(0.45 * scale, 2.5)
        roi = cv2.GaussianBlur(roi, (0, 0), sigmaX=sig, sigmaY=sig)
    src_tri_roi = src_tri - np.array([[float(x0), float(y0)]], dtype=np.float32)
    dst_tri = np.array([
        [0.0, 0.0],
        [float(crop_size - 1), 0.0],
        [0.0, float(crop_size - 1)],
    ], dtype=np.float32)
    mat_roi = cv2.getAffineTransform(src_tri_roi, dst_tri)
    crop = cv2.warpAffine(roi, mat_roi, (crop_size, crop_size), flags=cv2.INTER_LINEAR, borderMode=cv2.BORDER_REFLECT_101)
    mat_full = cv2.getAffineTransform(src_tri, dst_tri)
    mask = np.zeros((crop_size, crop_size), dtype=np.uint8)
    for rings, val in ((outer_rings_xy, 1), (hole_rings_xy, 0)):
        pxs = []
        for r in rings:
            if len(r) < 3:
                continue
            p = local_to_pixel(r, lat0, lon0, merc_box, w, h)
            ones = np.ones((len(p), 1), dtype=np.float32)
            tp = (np.hstack([p, ones]) @ mat_full.T).round().astype(np.int32)
            pxs.append(tp)
        if pxs:
            cv2.fillPoly(mask, pxs, val)
    feats = compute_roof_features(crop, mask, geom)
    return crop, mask, feats


def encode_crop(crop_rgb, mask, feats):
    rgb = (crop_rgb.astype(np.float32) / 255.0 - IMAGENET_MEAN) / IMAGENET_STD
    m = mask.astype(np.float32)
    d_in = cv2.distanceTransform(mask, cv2.DIST_L2, 5)
    d_max = max(float(d_in.max()), 1.0)
    d_out = cv2.distanceTransform((1 - mask).astype(np.uint8), cv2.DIST_L2, 5)
    sdf = np.where(mask > 0, d_in / d_max, -np.minimum(d_out / d_max, 1.0)).astype(np.float32)
    m_ch = (m * 2.0 - 1.0).astype(np.float32)
    x = np.concatenate([rgb.transpose(2, 0, 1), m_ch[None], sdf[None]], axis=0).astype(np.float32)
    return x, feats.astype(np.float32)


def init_nch_conv1(model, in_chans):
    with torch.no_grad():
        for m in model.backbone.modules():
            if isinstance(m, nn.Conv2d) and m.in_channels == in_chans:
                m.weight[:, :3] *= (float(in_chans) / 3.0)
                m.weight[:, 3:] = 0.0
                break


class RoofNet(nn.Module):
    def __init__(self, backbone_name=BACKBONE_NAME, pretrained=False, in_chans=IN_CHANS, num_shapes=len(ROOF_SHAPES), num_mats=len(ROOF_MATERIALS), feat_dim=FEAT_DIM, shape_feat_dim=SHAPE_FEAT_DIM):
        super().__init__()
        import timm
        self.backbone_name = backbone_name
        self.in_chans = in_chans
        self.shape_feat_dim = shape_feat_dim
        self.backbone = timm.create_model(backbone_name, pretrained=pretrained, in_chans=in_chans, num_classes=0, drop_rate=0.25)
        if pretrained and in_chans > 3:
            init_nch_conv1(self, in_chans)
        with torch.no_grad():
            bdim = int(self.backbone(torch.zeros(2, in_chans, CROP_SIZE, CROP_SIZE)).shape[1])
        self.shape_fc = nn.Sequential(
            nn.Linear(bdim + shape_feat_dim, 160),
            nn.LayerNorm(160),
            nn.SiLU(inplace=True),
            nn.Dropout(0.30),
        )
        self.mat_fc = nn.Sequential(
            nn.Linear(bdim + feat_dim, 128),
            nn.LayerNorm(128),
            nn.SiLU(inplace=True),
            nn.Dropout(0.30),
        )
        self.shape_head = nn.Linear(160, num_shapes)
        self.mat_head = nn.Linear(128, num_mats)
        self.solar_head = nn.Linear(160, 1)

    def forward(self, x, feats):
        v = self.backbone(x)
        hs = self.shape_fc(torch.cat([v, feats[:, :self.shape_feat_dim]], dim=1))
        hm = self.mat_fc(torch.cat([v, feats], dim=1))
        return self.shape_head(hs), self.mat_head(hm), self.solar_head(hs).squeeze(-1)


def quantize_state_dict(model):
    qsd = {}
    for k, v in model.state_dict().items():
        t = v.detach().cpu()
        if t.is_floating_point() and t.ndim >= 2 and t.numel() >= 512:
            flat = t.float().reshape(t.shape[0], -1)
            mx = flat.abs().amax(dim=1, keepdim=True).clamp(min=1e-8)
            scale = (mx / 127.0).half()
            q = torch.round(flat / scale.float()).clamp(-127, 127).to(torch.int8).reshape(t.shape)
            qsd[k] = (q, scale.squeeze(1))
        elif t.is_floating_point():
            qsd[k] = t.half()
        else:
            qsd[k] = t
    return qsd


def dequantize_state_dict(qsd):
    sd = {}
    for k, v in qsd.items():
        if isinstance(v, (tuple, list)):
            q, scale = v
            view_shape = [q.shape[0]] + [1] * (q.ndim - 1)
            sd[k] = q.float() * scale.float().view(view_shape)
        elif isinstance(v, torch.Tensor) and v.is_floating_point():
            sd[k] = v.float()
        else:
            sd[k] = v
    return sd


def save_compact(model, path, shape_temp=1.0, mat_temp=1.0, solar_temp=1.0):
    torch.save({
        "q_state_dict": quantize_state_dict(model),
        "backbone": model.backbone_name,
        "in_chans": model.in_chans,
        "shapes": ROOF_SHAPES,
        "materials": ROOF_MATERIALS,
        "crop_size": CROP_SIZE,
        "crop_pad": CROP_PAD,
        "feat_dim": FEAT_DIM,
        "shape_feat_dim": model.shape_feat_dim,
        "shape_temp": float(shape_temp),
        "mat_temp": float(mat_temp),
        "solar_temp": float(solar_temp),
    }, path)


def load_compact(path, device):
    ckpt = torch.load(path, map_location="cpu", weights_only=True)
    model = RoofNet(
        backbone_name=ckpt["backbone"],
        pretrained=False,
        in_chans=int(ckpt.get("in_chans", IN_CHANS)),
        num_shapes=len(ckpt["shapes"]),
        num_mats=len(ckpt["materials"]),
        feat_dim=int(ckpt.get("feat_dim", FEAT_DIM)),
        shape_feat_dim=int(ckpt.get("shape_feat_dim", SHAPE_FEAT_DIM)),
    )
    if "q_state_dict" in ckpt:
        sd = dequantize_state_dict(ckpt["q_state_dict"])
    else:
        sd = {k: (v.float() if v.is_floating_point() else v) for k, v in ckpt["state_dict"].items()}
    model.load_state_dict(sd)
    return model.to(device).eval(), ckpt
