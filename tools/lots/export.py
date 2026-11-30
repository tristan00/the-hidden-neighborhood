import struct
import sys
from pathlib import Path

import numpy as np
import torch

sys.path.insert(0, str(Path(__file__).parent))


def fold(conv, bn=None):
    w = conv.weight.detach().float()
    if bn is None:
        return w.cpu().numpy(), conv.bias.detach().float().cpu().numpy()
    s = bn.weight.detach() / torch.sqrt(bn.running_var + bn.eps)
    return (w * s[:, None, None, None]).cpu().numpy(), (bn.bias.detach() - bn.running_mean * s).cpu().numpy()


def layers(m):
    out = [fold(m.full[0], m.full[1]), fold(m.full[3], m.full[4]), fold(m.stem[0], m.stem[1])]
    for layer in (m.l1, m.l2, m.l3, m.l4):
        for b in layer:
            out += [fold(b.conv1, b.bn1), fold(b.conv2, b.bn2)]
            if b.downsample is not None:
                out.append(fold(b.downsample[0], b.downsample[1]))
    for u in m.u:
        out += [fold(u.conv[0], u.conv[1]), fold(u.conv[3], u.conv[4])]
    return out + [fold(m.head)]


def quantise(w):
    s = np.abs(w.reshape(len(w), -1)).max(1) / 127.0
    s = np.maximum(s, 1e-12)
    return np.clip(np.round(w / s[:, None, None, None]), -127, 127).astype(np.int8), s.astype("<f4")


def export(m, path):
    ls = layers(m)
    dec = [u.conv[0].out_channels for u in m.u]
    blob = [struct.pack("<8I", m.full[0].in_channels, m.full[0].out_channels, m.head.out_channels, *dec)]
    for w, b in ls:
        q, s = quantise(w)
        blob += [s.tobytes(), b.astype("<f4").tobytes(), q.tobytes()]
    data = b"".join(blob)
    Path(path).write_bytes(data)
    return len(data)


def quantised(m):
    for mod in m.modules():
        if isinstance(mod, torch.nn.Conv2d):
            q, s = quantise(mod.weight.detach().cpu().numpy())
            mod.weight.data = torch.from_numpy(q.astype(np.float32) * s[:, None, None, None]).to(mod.weight.device)
    return m


if __name__ == "__main__":
    from net import RUNS, UNet

    name, out = sys.argv[1:3]
    m = UNet(int(sys.argv[3]) if len(sys.argv) > 3 else 3, pretrained=False)
    m.load_state_dict(torch.load(RUNS / name / "model.pt", map_location="cpu"))
    print(export(m.eval(), out) / 1e6, "MB")
