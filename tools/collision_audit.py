import argparse
import json
import math
import os
import subprocess
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SIZE = 400.0


def bbox(lat, lon, size=SIZE):
    ky = 6371008.8 * math.pi / 180
    kx = ky * math.cos(math.radians(lat))
    dl, dn = size / 2 / ky, size / 2 / kx
    return f"{lat - dl:.7f},{lon - dn:.7f},{lat + dl:.7f},{lon + dn:.7f}"


def main():
    p = argparse.ArgumentParser()
    p.add_argument("places", type=Path)
    p.add_argument("out", type=Path)
    p.add_argument("--only", nargs="*")
    p.add_argument("--exe", type=Path, default=ROOT / "target" / "release" / "hidden_neighborhood.exe")
    p.add_argument("--data", type=Path, default=os.environ.get("HIDDEN_NEIGHBORHOOD_DATA") or os.environ.get("URBAN_LIFE_DATA"))
    a = p.parse_args()
    a.out.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, HIDDEN_NEIGHBORHOOD_DATA=str(a.data))
    total, speed, head = defaultdict(lambda: None), [], None
    for place in json.loads(a.places.read_text(encoding="utf-8")):
        key, (lat, lon) = place["key"], place["centre"]
        stored = Path(a.data) / "areas" / f"{lat:.5f}_{lon:.5f}_{SIZE:.0f}.json"
        if a.only and key not in a.only or not stored.exists():
            continue
        out = a.out / f"{key}.tsv"
        r = subprocess.run([str(a.exe), "--sandbox", "--bbox", bbox(lat, lon), "--hour", "14", "--day-of-year", "160", "--collision", str(out)], capture_output=True, text=True, encoding="utf-8", errors="replace", env=env, cwd=ROOT)
        if r.returncode:
            print(key, "failed", (r.stdout + r.stderr)[-600:])
            continue
        lines = [l for l in r.stdout.splitlines() if l.startswith("audit:")]
        print(key, *lines[1:], sep="\n  ")
        speed.append(lines[1])
        rows = out.read_text(encoding="utf-8").splitlines()
        head = rows[0].split("\t")
        for row in rows[1:]:
            c = row.split("\t")
            if len(c) != len(head):
                break
            had = total[c[0]]
            v = [float(x) for x in c[1:]]
            total[c[0]] = v if had is None else [max(x, y) if i == 1 else x + y for i, (x, y) in enumerate(zip(had, v))]
            if c[0] == "all":
                break
    if head:
        table = [head] + [[k] + [f"{x:g}" for x in v] for k, v in sorted(total.items(), key=lambda kv: (kv[0] == "all", kv[0]))]
        text = "\n".join("\t".join(r) for r in table)
        (a.out / "total.tsv").write_text(text + "\n", encoding="utf-8")
        wide = [max(len(r[i]) for r in table) for i in range(len(head))]
        for r in table:
            print("  ".join(x.ljust(w) for x, w in zip(r, wide)))


main()
