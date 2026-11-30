import io
import json
import pickle
import random
import re
import sys
from pathlib import Path

import cv2
import numpy as np
from PIL import Image

sys.path.insert(0, str(Path(__file__).parent))
from data import N, RES, ROOT, get, guard
from targets import A

REPO = Path(__file__).resolve().parents[2]
PX = 640
GRID = N // PX
DISC = {"trampoline": 1.3, "hottub": 0.8, "planter": 0.5, "playset": 1.0}
TAGS = {"trampoline": '"playground"="trampoline"', "hottub": '"leisure"="hot_tub"', "planter": '"man_made"="planter"', "playset": '"leisure"="playground"]["access"="private"'}
EACH = 196
KY = 111320.0


def services():
    for r in json.load(open(REPO / "crates/area_describer/models/photos.json")):
        yield r[1:5], r[5]
    src = (REPO / "crates/area_describer/src/imagery.rs").read_text()
    src = src[src.index("pub const SHARP"):src.index("pub const PROVIDERS")]
    for box, url in re.findall(r'covers: \(([^)]*)\),\s*rgb: Request::ArcGis \{\s*url: "([^"]+)"', src):
        yield list(map(float, box.split(","))), url


def centres(kind):
    f = ROOT / f"osm_{kind}.json"
    if not f.exists():
        q = f"[out:json][timeout:170];way[{TAGS[kind]}](24,-125,50,-66);out center;"
        b = get("https://overpass-api.de/api/interpreter", data={"data": q}, headers={"User-Agent": "map-research/1.0", "Accept": "application/json"}, check=lambda b: json.loads(b)["elements"][0])
        f.write_text(json.dumps([[e["center"]["lat"], e["center"]["lon"]] for e in json.loads(b)["elements"] if "center" in e]))
    return json.loads(f.read_text())


def picture(url, lat, lon, half):
    dy, dx = half / KY, half / (KY * np.cos(np.radians(lat)))
    q = {"bbox": f"{lon - dx:.7f},{lat - dy:.7f},{lon + dx:.7f},{lat + dy:.7f}", "bboxSR": 4326, "imageSR": 4326, "size": f"{PX},{PX}", "format": "png", "f": "image", "adjustAspectRatio": "false", "transparent": "false"}
    server = url.endswith("ImageServer")
    b = get(url + ("/exportImage" if server else "/export"), {**q, **({"bandIds": "0,1,2"} if server else {})}, tries=1, check=lambda b: Image.open(io.BytesIO(b)).verify())
    return np.asarray(Image.open(io.BytesIO(b)).convert("RGB").resize((PX, PX)))


def patches(kind, places):
    known = list(services())
    random.Random(1).shuffle(places[kind])
    dead, made = set(), 0
    for lat, lon in places[kind]:
        urls = [u for b, u in known if b[0] <= lat <= b[2] and b[1] <= lon <= b[3] and u not in dead]
        if not urls or not guard.clear(lat, lon, 100):
            continue
        im = None
        for u in urls:
            try:
                v = picture(u, lat, lon, PX * RES / 2)
            except (RuntimeError, SystemExit) as e:
                if isinstance(e, SystemExit):
                    dead.add(u)
                continue
            if v.std() > 12 and (v.sum(2) == 0).mean() < 0.05 and (v.min(2) == 255).mean() < 0.2:
                im = v
                break
        if im is None:
            continue
        t = np.zeros((PX, PX), np.int32)
        for k in places:
            for la, lo in places[k]:
                x, y = (lo - lon) * KY * np.cos(np.radians(lat)) / RES + PX / 2, (lat - la) * KY / RES + PX / 2
                if 0 <= x < PX and 0 <= y < PX:
                    cv2.circle(t, (round(x), round(y)), round(DISC[k] / RES), A[k], -1)
        yield im, t
        made += 1
        if made >= EACH:
            return


def main():
    places = {k: [tuple(p) for p in centres(k)] for k in DISC}
    all_ = []
    for k in DISC:
        got = list(patches(k, {q: list(v) for q, v in places.items()}))
        print(k, len(places[k]), "known", len(got), "photographed", flush=True)
        all_ += got
    random.Random(2).shuffle(all_)
    pickle.dump(all_, open(ROOT / "patches.pkl", "wb"))
    for i in range(0, len(all_), GRID * GRID):
        photo, t = np.zeros((N, N, 4), np.uint8), np.zeros((N, N), np.int32)
        for j, (im, lab) in enumerate(all_[i:i + GRID * GRID]):
            r, c = j // GRID * PX, j % GRID * PX
            photo[r:r + PX, c:c + PX, :3], t[r:r + PX, c:c + PX] = im, lab
        d = ROOT / f"sp_{i // (GRID * GRID)}"
        d.mkdir(exist_ok=True)
        np.save(d / "photo.npy", photo)
        z = np.zeros((N, N), np.uint8)
        np.savez_compressed(d / "y.npz", t=t, lines=np.zeros((1, N, N), np.uint8), points=np.zeros((1, N, N), np.uint8), solar=z, building=z, road=z, house=z.astype(np.uint16), attr=np.full((1, 6), -1, np.int8), known=np.array([], "<U10"))


if __name__ == "__main__":
    main()
