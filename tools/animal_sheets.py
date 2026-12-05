import argparse
import subprocess
import sys
from pathlib import Path

from PIL import Image, ImageDraw

SHOTS = ["side", "threequarter", "front", "rear", "face", "profile", "play", "play34", "walk", "walk2", "run", "run2", "crouch", "jump", "climb", "wingtop", "wingside", "wingbelow"]

a = argparse.ArgumentParser()
a.add_argument("--exe", default=str(Path("target/release/hidden_neighborhood.exe").resolve()))
a.add_argument("--out", default="review")
a.add_argument("--animal")
a.add_argument("--hour", default="14.5")
a.add_argument("--tile", type=int, default=560)
a.add_argument("--only", help="comma separated shots")
args = a.parse_args()

out = Path(args.out)
raw = out / "shots"
cmd = [args.exe, "--studio", str(raw), "--hour", args.hour, "--capture-size", "1280,960", "--no-vsync"]
run = subprocess.run(cmd + (["--animal", args.animal] if args.animal else []), capture_output=True, text=True, timeout=900)
print("\n".join(l for l in (run.stdout + run.stderr).splitlines() if l.startswith("studio:") or "panic" in l))
if run.returncode:
    sys.exit(run.returncode)
names = sorted({p.name.rsplit("-", 1)[0] for p in raw.glob("*.png")})
if args.animal:
    names = [n for n in names if any(n.endswith(o) for o in args.animal.split(","))]
w, h = args.tile, args.tile * 3 // 4
for n in names:
    tiles = [(s, raw / f"{n}-{s}.png") for s in (args.only.split(",") if args.only else SHOTS)]
    tiles = [(s, p) for s, p in tiles if p.exists()]
    cols = 4 if len(tiles) > 4 else 2 if len(tiles) > 1 else 1
    sheet = Image.new("RGB", (w * cols, h * -(-len(tiles) // cols)), (30, 30, 30))
    draw = ImageDraw.Draw(sheet)
    for k, (s, p) in enumerate(tiles):
        im = Image.open(p).convert("RGB")
        if s.startswith("play"):
            x, y = (im.width - w) // 2, (im.height - h) // 2
            im = im.crop((x, y, x + w, y + h))
        else:
            im = im.resize((w, h), Image.LANCZOS)
        at = (k % cols * w, k // cols * h)
        sheet.paste(im, at)
        draw.text((at[0] + 6, at[1] + 4), f"{n} {s}", fill=(255, 255, 255))
    sheet.save(out / f"{n}.png")
