"""Crop a `mapgen area-preview` PNG (2 px per metre, north up) round a map point and draw a labelled metre grid,
so route waypoints (`--route "X,Y ..."`, map metres from the SW corner) can be read off it. Optionally draws a
route over it.

Usage: python tools/route_grid.py PREVIEW.png OUT.png [--centre X,Y] [--half M] [--step M] [--route "X,Y X,Y ..."]
"""
import argparse

from PIL import Image, ImageDraw

PX_PER_M = 2.0


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("preview")
    ap.add_argument("out")
    ap.add_argument("--centre", default=None)
    ap.add_argument("--half", type=float, default=110.0)
    ap.add_argument("--step", type=float, default=20.0)
    ap.add_argument("--route", default="")
    ap.add_argument("--scale", type=int, default=3)
    a = ap.parse_args()
    im = Image.open(a.preview).convert("RGB")
    size_m = im.width / PX_PER_M
    cx, cy = (size_m / 2, size_m / 2) if a.centre is None else map(float, a.centre.split(","))

    def px(x, y):
        return (x * PX_PER_M, (size_m - y) * PX_PER_M)

    x0, y0 = cx - a.half, cy - a.half
    x1, y1 = cx + a.half, cy + a.half
    l, t = px(x0, y1)
    r, b = px(x1, y0)
    crop = im.crop((int(l), int(t), int(r), int(b))).resize((int(r - l) * a.scale, int(b - t) * a.scale), Image.NEAREST)
    d = ImageDraw.Draw(crop)
    k = PX_PER_M * a.scale

    def cpx(x, y):
        return ((x - x0) * k, (y1 - y) * k)

    g = (int(x0 // a.step) + 1) * a.step
    while g < x1:
        X, _ = cpx(g, 0)
        d.line([(X, 0), (X, crop.height)], fill=(255, 255, 255), width=1)
        d.text((X + 2, 2), f"{g:.0f}", fill=(255, 255, 0))
        g += a.step
    g = (int(y0 // a.step) + 1) * a.step
    while g < y1:
        _, Y = cpx(0, g)
        d.line([(0, Y), (crop.width, Y)], fill=(255, 255, 255), width=1)
        d.text((2, Y + 2), f"{g:.0f}", fill=(255, 255, 0))
        g += a.step
    pts = []
    for tok in a.route.replace(";", " ").split():
        tok = tok.rstrip("rR")
        x, y = map(float, tok.split(","))
        pts.append(cpx(x, y))
    if len(pts) > 1:
        d.line(pts, fill=(255, 0, 255), width=3)
    for i, p in enumerate(pts):
        d.ellipse([p[0] - 6, p[1] - 6, p[0] + 6, p[1] + 6], outline=(255, 0, 255), width=3)
        d.text((p[0] + 8, p[1] - 8), str(i), fill=(255, 0, 255))
    crop.save(a.out)


if __name__ == "__main__":
    main()
