"""Augmentation (SRC149): the eight dihedral turns, photometric gain/offset and blur on photo bands,
and modality dropout: a model must work with whatever inputs a site has (no NIR or lidar in many
countries), so input groups are zeroed with the probabilities the model file gives, and a channel
absent from a site stays exactly zero (EVL-101)."""
import torch
import torch.nn.functional as F


def dihedral(t, k):
    """turn k in 0..7 of the last two axes"""
    t = torch.rot90(t, k % 4, dims=(-2, -1))
    return t.flip(-1) if k >= 4 else t


def apply(x, groups, cfg, gen):
    """x: C x H x W float bytes, changed in place"""
    drop = cfg.get("dropout", {})
    for g, p in drop.items():
        if g in groups and torch.rand(1, generator=gen).item() < p:
            x[groups[g]] = 0
    ph = cfg.get("photometric")
    idx = groups.get("_photometric", [])
    if ph and idx:
        lo, hi = ph["gain"]
        for i in idx:
            real = x[i] > 0
            if real.any():
                gain = lo + (hi - lo) * torch.rand(1, generator=gen).item()
                off = (torch.rand(1, generator=gen).item() - 0.5) * 2 * ph["offset"]
                x[i] = torch.where(real, (x[i] * gain + off).clamp(1, 255), x[i])
        if torch.rand(1, generator=gen).item() < ph["blur"]:
            x[idx] = F.avg_pool2d(x[idx][None], 3, 1, 1)[0]
    return x
