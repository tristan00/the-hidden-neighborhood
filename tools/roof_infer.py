import json
import sys
import time
from pathlib import Path

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F

sys.path.insert(0, str(Path(__file__).resolve().parent))

from model_runner import emit_ml_stats, reset_peak_vram, unload_cuda
from roof_model import dequantize_state_dict, encode_crop, extract_crop, load_compact


class _LayerNorm2d(nn.Module):
    def __init__(self, c, eps=1e-6):
        super().__init__()
        self.weight = nn.Parameter(torch.ones(c))
        self.bias = nn.Parameter(torch.zeros(c))
        self.eps = eps

    def forward(self, x):
        return F.layer_norm(x.permute(0, 2, 3, 1), (self.weight.shape[0],), self.weight, self.bias, self.eps).permute(0, 3, 1, 2)


class _Mlp(nn.Module):
    def __init__(self, dim):
        super().__init__()
        self.fc1 = nn.Conv2d(dim, dim * 4, 1)
        self.fc2 = nn.Conv2d(dim * 4, dim, 1)

    def forward(self, x):
        return self.fc2(F.gelu(self.fc1(x)))


class _Block(nn.Module):
    def __init__(self, dim):
        super().__init__()
        self.conv_dw = nn.Conv2d(dim, dim, 7, padding=3, groups=dim)
        self.norm = _LayerNorm2d(dim)
        self.mlp = _Mlp(dim)
        self.gamma = nn.Parameter(torch.ones(dim))

    def forward(self, x):
        r = x
        x = self.mlp(self.norm(self.conv_dw(x)))
        return r + x * self.gamma.view(1, -1, 1, 1)


class _Stage(nn.Module):
    def __init__(self, in_dim, out_dim, depth, downsample):
        super().__init__()
        self.downsample = nn.Sequential(_LayerNorm2d(in_dim), nn.Conv2d(in_dim, out_dim, 2, stride=2)) if downsample else nn.Identity()
        self.blocks = nn.Sequential(*[_Block(out_dim) for _ in range(depth)])

    def forward(self, x):
        return self.blocks(self.downsample(x))


class _Head(nn.Module):
    def __init__(self, dim):
        super().__init__()
        self.norm = nn.LayerNorm(dim, eps=1e-6)

    def forward(self, x):
        return self.norm(x.mean((-2, -1)))


class _ConvNeXtAtto(nn.Module):
    def __init__(self, in_chans):
        super().__init__()
        dims = (40, 80, 160, 320)
        depths = (2, 2, 6, 2)
        self.stem = nn.Sequential(nn.Conv2d(in_chans, dims[0], 4, stride=4), _LayerNorm2d(dims[0]))
        stages = []
        prev = dims[0]
        for i, (d, dim) in enumerate(zip(depths, dims)):
            stages.append(_Stage(prev, dim, d, i > 0))
            prev = dim
        self.stages = nn.Sequential(*stages)
        self.head = _Head(dims[-1])

    def forward(self, x):
        return self.head(self.stages(self.stem(x)))


class _FastRoofNet(nn.Module):
    def __init__(self, in_chans, num_shapes, num_mats, feat_dim, shape_feat_dim):
        super().__init__()
        self.backbone = _ConvNeXtAtto(in_chans)
        self.shape_fc = nn.Sequential(nn.Linear(320 + shape_feat_dim, 160), nn.LayerNorm(160), nn.SiLU(inplace=True), nn.Dropout(0.30))
        self.mat_fc = nn.Sequential(nn.Linear(320 + feat_dim, 128), nn.LayerNorm(128), nn.SiLU(inplace=True), nn.Dropout(0.30))
        self.shape_head = nn.Linear(160, num_shapes)
        self.mat_head = nn.Linear(128, num_mats)
        self.solar_head = nn.Linear(160, 1)

    def forward(self, x, feats):
        v = self.backbone(x)
        hs = self.shape_fc(torch.cat([v, feats[:, :self.shape_fc[0].in_features - 320]], dim=1))
        hm = self.mat_fc(torch.cat([v, feats], dim=1))
        return self.shape_head(hs), self.mat_head(hm), self.solar_head(hs).squeeze(-1)


def _load_model(weights_path, dev):
    ckpt = torch.load(weights_path, map_location="cpu", weights_only=True)
    if ckpt.get("backbone") != "convnext_atto.d2_in1k":
        return load_compact(weights_path, dev)
    model = _FastRoofNet(
        int(ckpt.get("in_chans", 5)),
        len(ckpt["shapes"]),
        len(ckpt["materials"]),
        int(ckpt.get("feat_dim", 24)),
        int(ckpt.get("shape_feat_dim", 15)),
    )
    sd = dequantize_state_dict(ckpt["q_state_dict"]) if "q_state_dict" in ckpt else {
        k: (v.float() if v.is_floating_point() else v) for k, v in ckpt["state_dict"].items()
    }
    model.load_state_dict(sd)
    return model.to(dev).eval(), ckpt


def main():
    t0 = time.perf_counter()
    rgb_path = sys.argv[1]
    w = int(sys.argv[2])
    h = int(sys.argv[3])
    lat0 = float(sys.argv[4])
    lon0 = float(sys.argv[5])
    merc = json.loads(sys.argv[6])
    bld_path = sys.argv[7]
    weights_path = sys.argv[8]
    out_path = sys.argv[9]

    raw = np.fromfile(rgb_path, dtype=np.uint8)
    if raw.size != w * h * 3:
        raise SystemExit(f"rgb input size {raw.size} != {w}x{h}x3")
    img = raw.reshape(h, w, 3)
    blds = json.loads(Path(bld_path).read_text(encoding="utf-8"))

    dev = "cpu"
    reset_peak_vram(dev)
    model, ckpt = _load_model(weights_path, dev)
    shapes = ckpt["shapes"]
    mats = ckpt["materials"]
    crop_size = int(ckpt["crop_size"])
    crop_pad = float(ckpt["crop_pad"])
    shape_temp = max(float(ckpt.get("shape_temp", 1.0)), 1e-3)
    mat_temp = max(float(ckpt.get("mat_temp", 1.0)), 1e-3)
    solar_temp = max(float(ckpt.get("solar_temp", 1.0)), 1e-3)

    merc_box = [float(merc[0]), float(merc[1]), float(merc[2]), float(merc[3])]

    ids = []
    xs = []
    gs = []
    for b in blds:
        res = extract_crop(img, b.get("outer") or [], b.get("holes") or [], lat0, lon0, merc_box, crop_size=crop_size, pad=crop_pad)
        if res is None:
            continue
        crop, mask, feats = res
        x, g = encode_crop(crop, mask, feats)
        ids.append(int(b["i"]))
        xs.append(x)
        gs.append(g)

    preds = []
    t_inf0 = time.perf_counter()
    bs = 64
    with torch.inference_mode():
        for start in range(0, len(xs), bs):
            bx = torch.from_numpy(np.stack(xs[start:start + bs]))
            bg = torch.from_numpy(np.stack(gs[start:start + bs]))
            sl, ml, soll = model(bx, bg)
            s_probs = torch.softmax(sl.float() / shape_temp, dim=-1).numpy()
            m_probs = torch.softmax(ml.float() / mat_temp, dim=-1).numpy()
            sol_probs = torch.sigmoid(soll.float() / solar_temp).numpy()
            for k in range(len(s_probs)):
                si = int(np.argmax(s_probs[k]))
                mi = int(np.argmax(m_probs[k]))
                preds.append({
                    "i": ids[start + k],
                    "shape": shapes[si],
                    "shape_p": round(float(s_probs[k, si]), 4),
                    "material": mats[mi],
                    "mat_p": round(float(m_probs[k, mi]), 4),
                    "solar_p": round(float(sol_probs[k]), 4),
                })

    infer_s = time.perf_counter() - t_inf0
    Path(out_path).write_text(json.dumps(preds), encoding="utf-8")
    unload_cuda(model)
    emit_ml_stats({
        "wall_s": round(time.perf_counter() - t0, 3),
        "infer_s": round(infer_s, 3),
        "peak_vram_mb": 0.0,
        "tiles_or_photos": len(xs),
        "batch_size": bs,
        "cache_hit": False,
    })


if __name__ == "__main__":
    main()
