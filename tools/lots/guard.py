import json
import math
from pathlib import Path

HELD = Path(__file__).resolve().parents[2] / "target" / "n10" / "all_places.json"
KM = 5.0


def _points(j):
    if isinstance(j, dict):
        lat, lon = j.get("lat"), j.get("lon", j.get("lng"))
        if isinstance(lat, (int, float)) and isinstance(lon, (int, float)):
            yield lat, lon
        for v in j.values():
            yield from _points(v)
    elif isinstance(j, list):
        if len(j) >= 2 and all(isinstance(v, (int, float)) for v in j[:2]):
            yield j[0], j[1]
        for v in j:
            yield from _points(v)


def km(a, b):
    p, q = math.radians(a[0]), math.radians(b[0])
    h = math.sin((q - p) / 2) ** 2 + math.cos(p) * math.cos(q) * math.sin(math.radians(b[1] - a[1]) / 2) ** 2
    return 12742 * math.asin(math.sqrt(h))


_held = list(_points(json.loads(HELD.read_text(encoding="utf-8-sig"))))
assert len(_held) > 0


def clear(lat, lon, half_m):
    return all(km((lat, lon), p) - half_m * 1.4143 / 1000 >= KM for p in _held + [(37.672, -121.756)])
