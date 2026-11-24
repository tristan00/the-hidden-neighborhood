"""U-Net on a torchvision ResNet encoder with a full-resolution branch (copied from tools/lots/train.py)."""

import torch
import torch.nn as nn
import torch.nn.functional as F
import torchvision

DMAX = 10.0  # metres: cap of the distance-to-lot-line target


class Up(nn.Module):
    def __init__(self, cin, cskip, cout):
        super().__init__()
        self.conv = nn.Sequential(
            nn.Conv2d(cin + cskip, cout, 3, padding=1, bias=False), nn.BatchNorm2d(cout), nn.ReLU(inplace=True),
            nn.Conv2d(cout, cout, 3, padding=1, bias=False), nn.BatchNorm2d(cout), nn.ReLU(inplace=True))

    def forward(self, x, skip):
        x = F.interpolate(x, size=skip.shape[-2:], mode="bilinear", align_corners=False)
        return self.conv(torch.cat([x, skip], 1))


class UNet(nn.Module):
    """U-Net on a torchvision ResNet encoder, with a full-resolution branch so 1 m lines survive."""

    def __init__(self, in_ch, enc="resnet34", pretrained=True, n_cls=3):
        super().__init__()
        m = getattr(torchvision.models, enc)(weights="DEFAULT" if pretrained else None)
        if in_ch != 3:
            w = m.conv1.weight.data
            conv = nn.Conv2d(in_ch, 64, 7, 2, 3, bias=False)
            conv.weight.data = w.mean(1, keepdim=True).repeat(1, in_ch, 1, 1) * (3 / in_ch) if pretrained else conv.weight.data
            m.conv1 = conv
        self.stem = nn.Sequential(m.conv1, m.bn1, m.relu)  # 1/2, 64
        self.pool = m.maxpool
        self.l1, self.l2, self.l3, self.l4 = m.layer1, m.layer2, m.layer3, m.layer4
        ch = [64] + [self._out(l) for l in (self.l1, self.l2, self.l3, self.l4)]
        self.full = nn.Sequential(nn.Conv2d(in_ch, 32, 3, padding=1, bias=False), nn.BatchNorm2d(32), nn.ReLU(inplace=True),
                                  nn.Conv2d(32, 32, 3, padding=1, bias=False), nn.BatchNorm2d(32), nn.ReLU(inplace=True))
        self.u4 = Up(ch[4], ch[3], 256)
        self.u3 = Up(256, ch[2], 128)
        self.u2 = Up(128, ch[1], 64)
        self.u1 = Up(64, ch[0], 64)
        self.u0 = Up(64, 32, 32)
        self.head = nn.Conv2d(32, n_cls, 1)

    @staticmethod
    def _out(layer):
        last = layer[-1]
        return (last.conv3 if hasattr(last, "conv3") else last.conv2).out_channels

    def forward(self, x):
        f0 = self.full(x)
        s = self.stem(x)
        e1 = self.l1(self.pool(s))
        e2 = self.l2(e1)
        e3 = self.l3(e2)
        e4 = self.l4(e3)
        d = self.u4(e4, e3)
        d = self.u3(d, e2)
        d = self.u2(d, e1)
        d = self.u1(d, s)
        d = self.u0(d, f0)
        return self.head(d)
