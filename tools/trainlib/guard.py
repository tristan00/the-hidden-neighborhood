"""The holdout guard and the split (SRC170, SRC171).

No training site lies within `holdout_km` of a test place (defs/places.toml): every number the
project reports about a place depends on its data never having been trained on. Development sites
go whole to train, val or test by a hash of their id, so tiles of one 500 m square never straddle
two splits and the split does not change when sites are added.
"""
import hashlib
import math

from . import defs

SPLITS = ("train", "val", "test")


def km(a, b, radius):
    la1, lo1, la2, lo2 = map(math.radians, (a[0], a[1], b[0], b[1]))
    h = math.sin((la2 - la1) / 2) ** 2 + math.cos(la1) * math.cos(la2) * math.sin((lo2 - lo1) / 2) ** 2
    return 2 * radius * math.asin(math.sqrt(h))


def held_out(lat, lon, places=None):
    """the test place within the guard distance of a point, or None"""
    g = defs.setup()["guard"]
    for p in places if places is not None else defs.places():
        if km((lat, lon), (p["lat"], p["lon"]), g["earth_radius_km"]) < g["holdout_km"]:
            return p["id"]
    return None


def split_of(site_id):
    s = defs.setup()["split"]
    u = int(hashlib.sha256(site_id.encode()).hexdigest()[:8], 16) / float(1 << 32)
    if u < s["test_share"]:
        return "test"
    if u < s["test_share"] + s["val_share"]:
        return "val"
    return "train"


def training_sites():
    """development sites outside the guard, with their split; and the ones the guard removed"""
    places = defs.places()
    keep, removed = [], []
    for s in defs.sites():
        near = held_out(s["lat"], s["lon"], places)
        if near:
            removed.append((s["id"], near))
        else:
            keep.append(dict(s, split=split_of(s["id"])))
    return keep, removed
