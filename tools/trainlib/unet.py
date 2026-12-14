"""The small U-Net every image model uses (D3: it trains on a CPU). The input is the byte tensor
the channels give (C x H x W, 0-255 as float); normalisation is inside the model, so an exported
model reads bytes and its consumer needs no table."""
import torch
import torch.nn as nn
import torch.nn.functional as F


def block(cin, cout):
    return nn.Sequential(
        nn.Conv2d(cin, cout, 3, padding=1, bias=False), nn.BatchNorm2d(cout), nn.ReLU(inplace=True),
        nn.Conv2d(cout, cout, 3, padding=1, bias=False), nn.BatchNorm2d(cout), nn.ReLU(inplace=True))


class UNet(nn.Module):
    def __init__(self, mean, std, n_out, base, levels):
        super().__init__()
        c_in = len(mean)
        self.register_buffer("mean", torch.tensor(mean, dtype=torch.float32).view(1, c_in, 1, 1))
        self.register_buffer("std", torch.tensor(std, dtype=torch.float32).view(1, c_in, 1, 1))
        widths = [base << i for i in range(levels + 1)]
        self.down = nn.ModuleList([block(c_in, widths[0])] + [block(widths[i], widths[i + 1]) for i in range(levels)])
        self.up = nn.ModuleList([block(widths[i + 1] + widths[i], widths[i]) for i in reversed(range(levels))])
        self.head = nn.Conv2d(widths[0], n_out, 1)
        self.levels = levels

    def forward(self, x):
        x = (x / 255.0 - self.mean) / self.std
        skips = []
        for i, d in enumerate(self.down):
            x = d(x if i == 0 else F.max_pool2d(x, 2))
            skips.append(x)
        x = skips.pop()
        for u in self.up:
            s = skips.pop()
            x = u(torch.cat([F.interpolate(x, size=s.shape[-2:], mode="nearest"), s], 1))
        return self.head(x)

    @property
    def multiple(self):
        """input sides must be a multiple of this"""
        return 1 << self.levels


def build(m):
    """the model a model file describes"""
    n_out = m["arch"]["outputs"] if m["task"] == "partition" else len(m["class"]) + len(m.get("mark", []))
    return UNet([i["mean"] for i in m["input"]], [i["std"] for i in m["input"]], n_out, m["arch"]["base"], m["arch"]["levels"])
