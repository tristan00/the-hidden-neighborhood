"""Contact sheets for `tools/capture_cameras.ps1`, and the photo-vs-map comparison for each place.

Usage: python tools/audit_sheet.py [DIR=<data folder>/tmp/audit-ca] [PLACE ...]

Per place it writes into DIR/<place>/:
  sheet-<hour>.png   the nine route pictures of one hour, labelled with time and camera
  sheet-modes.png    one row per hour: the same three moments (third, first, free) side by side
  compare-wide.png   NAIP photo | 2D map, 176 m round the address
  compare.png        NAIP photo | 2D map | 3D overhead, 98 m round the overhead point (what the 90 m overhead camera sees) (needs DIR/<place>-aerial.png
                     from `mapgen aerial`, DIR/<place>-map.png from `mapgen area-preview`, DIR/<place>/overhead.png)
"""
import glob
import os
import re
import sys

from PIL import Image, ImageDraw, ImageFont

TILE = (480, 270)


def font(size):
    for f in ("C:/Windows/Fonts/segoeuib.ttf", "C:/Windows/Fonts/arialbd.ttf"):
        if os.path.exists(f):
            return ImageFont.truetype(f, size)
    return ImageFont.load_default()


def label(im, text, size=18):
    d = ImageDraw.Draw(im)
    f = font(size)
    w = d.textlength(text, font=f)
    d.rectangle([0, 0, w + 10, size + 8], fill=(0, 0, 0))
    d.text((5, 2), text, fill=(255, 255, 255), font=f)


def shots(pdir):
    out = {}
    for f in glob.glob(os.path.join(pdir, "*-*-*.png")):
        m = re.match(r"([\d.]+)-(\d+)-(third|first|free)\.png$", os.path.basename(f))
        if m:
            out.setdefault(m.group(1), []).append((int(m.group(2)), m.group(3), f))
    for v in out.values():
        v.sort()
    return dict(sorted(out.items(), key=lambda kv: float(kv[0])))


def hour_name(h):
    h = float(h)
    return f"{int(h):02d}:{int(round((h % 1) * 60)):02d}"


def sheets(pdir, place):
    by_hour = shots(pdir)
    for h, items in by_hour.items():
        cols = 3
        rows = (len(items) + cols - 1) // cols
        sheet = Image.new("RGB", (TILE[0] * cols, TILE[1] * rows), (20, 20, 20))
        for i, (t, mode, f) in enumerate(items):
            im = Image.open(f).convert("RGB").resize(TILE, Image.LANCZOS)
            label(im, f"{place} {hour_name(h)}  t={t}s  {mode}")
            sheet.paste(im, ((i % cols) * TILE[0], (i // cols) * TILE[1]))
        sheet.save(os.path.join(pdir, f"sheet-{h}.png"))
    # The same three moments (one of each camera) at every hour.
    if by_hour:
        pick = [x for x in next(iter(by_hour.values()))][3:6]
        sheet = Image.new("RGB", (TILE[0] * 3, TILE[1] * len(by_hour)), (20, 20, 20))
        for r, (h, items) in enumerate(by_hour.items()):
            for c, (t, mode, _) in enumerate(pick):
                f = next((x[2] for x in items if x[0] == t), None)
                if not f:
                    continue
                im = Image.open(f).convert("RGB").resize(TILE, Image.LANCZOS)
                label(im, f"{hour_name(h)}  {mode}")
                sheet.paste(im, (c * TILE[0], r * TILE[1]))
        sheet.save(os.path.join(pdir, "sheet-modes.png"))


def compare(root, place, half_m=49.0, px=560, wide=False):
    aerial = os.path.join(root, f"{place}-aerial.png")
    mapp = os.path.join(root, f"{place}-map.png")
    over = os.path.join(root, place, "overhead.png")
    panels = []
    for path, name in ((aerial, "NAIP photo"), (mapp, "generated map (2D)")):
        if not os.path.exists(path):
            continue
        im = Image.open(path).convert("RGB")
        k = im.width / 800.0  # pixels per metre over the 800 m box
        # Centred where the overhead camera looked (the route's first point), else on the address.
        cx, cy = 400.0, 400.0
        at = os.path.join(root, place, "overhead-at.txt")
        if os.path.exists(at) and not wide:
            cx, cy = map(float, open(at).read().strip().split(","))
        px_c, py_c = cx * k, (800.0 - cy) * k
        box = (int(px_c - half_m * k), int(py_c - half_m * k), int(px_c + half_m * k), int(py_c + half_m * k))
        im = im.crop(box).resize((px, px), Image.LANCZOS)
        d = ImageDraw.Draw(im)
        ax, ay = (400.0 - cx + half_m) / (2 * half_m) * px, (cy - 400.0 + half_m) / (2 * half_m) * px  # the address
        d.ellipse([ax - 6, ay - 6, ax + 6, ay + 6], outline=(255, 0, 255), width=3)
        label(im, f"{place}: {name}, {2 * half_m:.0f} m")
        panels.append(im)
    if os.path.exists(over) and not wide:
        im = Image.open(over).convert("RGB")
        s = min(im.width, im.height)
        im = im.crop(((im.width - s) // 2, (im.height - s) // 2, (im.width + s) // 2, (im.height + s) // 2)).resize((px, px), Image.LANCZOS)
        label(im, f"{place}: 3D overhead, noon")
        panels.append(im)
    if panels:
        sheet = Image.new("RGB", (px * len(panels), px), (20, 20, 20))
        for i, p in enumerate(panels):
            sheet.paste(p, (i * px, 0))
        sheet.save(os.path.join(root, place, "compare-wide.png" if wide else "compare.png"))


def main():
    root = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.environ.get("URBAN_LIFE_DATA") or os.path.join(os.environ.get("LOCALAPPDATA", os.path.expanduser("~")), "urban_life"), "tmp", "audit-ca")
    places = sys.argv[2:] or [d for d in sorted(os.listdir(root)) if os.path.isdir(os.path.join(root, d))]
    for p in places:
        pdir = os.path.join(root, p)
        os.makedirs(pdir, exist_ok=True)
        sheets(pdir, p)
        compare(root, p)
        compare(root, p, half_m=88.0, wide=True)
        print(f"{p}: sheets written")


if __name__ == "__main__":
    main()
