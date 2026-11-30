import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
EXE = Path(os.environ.get("MAPGEN_EXE", ROOT / "target" / "release" / "mapgen.exe"))
HOMES = ("house", "terrace")


def main():
    total = {}
    for path in sys.argv[1:]:
        a = json.load(open(path))
        homes = [b for p in a["properties"] for b in p["buildings"] if b["kind"] in HOMES]
        with tempfile.TemporaryDirectory() as d:
            out = Path(d) / "m.json"
            subprocess.run([str(EXE), "homes", path, str(out)], check=True)
            built = {tuple(h["at"]): h for h in json.load(open(out))}
        for b in homes:
            at = tuple(round(sum(c) / len(b["footprint"]), 1) for c in zip(*b["footprint"]))
            m = min(built.values(), key=lambda h: abs(h["at"][0] - at[0]) + abs(h["at"][1] - at[1]))
            for k, v in (("wall", b["wall"]), ("year", b["year_built"]), ("roof", b["roof"]["material"] if b["roof"]["material"] != "other" else None), ("storeys", b["storeys"]), ("garage", b.get("garage"))):
                t = total.setdefault(k, [0, 0, 0])
                t[0] += 1
                if v is None:
                    continue
                t[1] += 1
                got = m[k]
                t[2] += got == v if k in ("wall", "roof") else bool(got) if k == "garage" else got is not None and abs(got - v) < 0.6
    for k, (n, known, kept) in total.items():
        print(f"{k:8s} homes {n:4d}  in description {known / n:4.0%}  of those, right in map {kept / max(known, 1):4.0%}")


if __name__ == "__main__":
    main()
