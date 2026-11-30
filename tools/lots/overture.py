import gzip
import json
import math
import struct

from common import get

RASTER_LEISURE = {"park", "pitch", "playground", "garden", "common", "recreation_ground", "dog_park", "nature_reserve", "golf_course", "track", "stadium", "schoolyard"}
LANDUSE = {"residential", "industrial", "commercial", "retail", "railway", "cemetery", "farmland", "farmyard", "orchard", "vineyard", "allotments", "meadow", "grass",
           "village_green", "plant_nursery", "greenhouse_horticulture", "construction", "quarry", "landfill", "brownfield", "greenfield", "forest"}
NATURAL = {"wood", "scrub", "grassland", "heath", "wetland", "beach", "sand", "bare_rock", "rock"}


def _varint(b, i):
    v = k = 0
    while True:
        c = b[i]
        i += 1
        v |= (c & 127) << k
        k += 7
        if c < 128:
            return v, i


def _packed(b):
    i, out = 0, []
    while i < len(b):
        v, i = _varint(b, i)
        out.append(v)
    return out


def _fields(b):
    i = 0
    while i < len(b):
        k, i = _varint(b, i)
        t = k & 7
        if t == 0:
            v, i = _varint(b, i)
        elif t == 2:
            n, i = _varint(b, i)
            v, i = b[i:i + n], i + n
        else:
            n = 8 if t == 1 else 4
            v, i = b[i:i + n], i + n
        yield k >> 3, v


def _dir(b):
    b = gzip.decompress(b)
    n, i = _varint(b, 0)
    cols = []
    for _ in range(4):
        col = []
        for _ in range(n):
            v, i = _varint(b, i)
            col.append(v)
        cols.append(col)
    ids, off, t = [], [], 0
    for k in range(n):
        t += cols[0][k]
        ids.append(t)
        off.append(off[-1] + cols[2][k - 1] if cols[3][k] == 0 and k else cols[3][k] - 1)
    return list(zip(ids, cols[1], cols[2], off))


def _tile_id(z, x, y):
    acc, d, n = ((1 << (2 * z)) - 1) // 3, 0, 1 << z
    s = n // 2
    while s > 0:
        rx, ry = int(x & s > 0), int(y & s > 0)
        d += s * s * ((3 * rx) ^ ry)
        if ry == 0:
            if rx:
                x, y = n - 1 - x, n - 1 - y
            x, y = y, x
        s //= 2
    return acc + d


def _value(v):
    no, x = next(iter(_fields(v)))
    if no == 1:
        return x.decode()
    if no in (2, 3):
        return struct.unpack("<f" if no == 2 else "<d", x)[0]
    return (x >> 1) ^ -(x & 1) if no == 6 else x


def _mvt(b):
    for no, lb in _fields(b):
        if no != 3:
            continue
        name, ext, feats, keys, vals = "", 4096, [], [], []
        for k, v in _fields(lb):
            if k == 1:
                name = v.decode()
            elif k == 2:
                feats.append(v)
            elif k == 3:
                keys.append(v.decode())
            elif k == 4:
                vals.append(_value(v))
            elif k == 5:
                ext = v
        for fb in feats:
            tags, geom, typ = [], [], 0
            for k, v in _fields(fb):
                if k == 2:
                    tags = _packed(v)
                elif k == 3:
                    typ = v
                elif k == 4:
                    geom = _packed(v)
            pr = {keys[tags[i]]: vals[tags[i + 1]] for i in range(0, len(tags), 2)}
            parts, i, x, y = [], 0, 0, 0
            while i < len(geom):
                cmd, cnt = geom[i] & 7, geom[i] >> 3
                i += 1
                if cmd == 7:
                    parts[-1].append(parts[-1][0])
                    continue
                for _ in range(cnt):
                    x += (geom[i] >> 1) ^ -(geom[i] & 1)
                    y += (geom[i + 1] >> 1) ^ -(geom[i + 1] & 1)
                    i += 2
                    if cmd == 1:
                        parts.append([])
                    parts[-1].append((x, y))
            yield name, pr, typ, parts, ext


_pm = {}


def _range(url, off, n):
    return get(url, headers={"Range": f"bytes={off}-{off + n - 1}"})


def tiles(a, theme):
    if theme not in _pm:
        rel = json.loads(get("https://stac.overturemaps.org/catalog.json"))["latest"]
        url = f"https://tiles.overturemaps.org/{rel}/{theme}.pmtiles"
        b = _range(url, 0, 16384)
        u = struct.unpack("<8Q", b[8:72])
        _pm[theme] = (url, _dir(b[u[0]:u[0] + u[1]]), u[4], u[6], b[101])
    url, root, leaf, data, z = _pm[theme]
    s, w, n, e = a.bbox()
    k = 1 << z

    def tx(lon):
        return (lon + 180) / 360 * k

    def ty(lat):
        return (1 - math.asinh(math.tan(math.radians(lat))) / math.pi) / 2 * k

    for x in range(int(tx(w)), int(tx(e)) + 1):
        for y in range(int(ty(n)), int(ty(s)) + 1):
            tid, ents, hit = _tile_id(z, x, y), root, None
            for _ in range(4):
                c = [q for q in ents if q[0] <= tid]
                if not c:
                    break
                q = c[-1]
                if q[1] == 0:
                    ents = _dir(_range(url, leaf + q[3], q[2]))
                    continue
                hit = q if tid - q[0] < q[1] else None
                break
            if not hit:
                continue
            for name, pr, typ, parts, ext in _mvt(gzip.decompress(_range(url, data + hit[3], hit[2]))):
                yield name, pr, typ, [[(math.degrees(math.atan(math.sinh(math.pi * (1 - 2 * (y + q[1] / ext) / k)))), (x + q[0] / ext) / k * 360 - 180)
                                       for q in part] for part in parts]


def buildings(a):
    s, w, n, e = a.bbox()
    out = {}
    for name, pr, typ, parts in tiles(a, "buildings"):
        if name != "building" or typ != 3 or not parts:
            continue
        ring = parts[0][:-1]
        if len(ring) < 3 or str(pr.get("is_underground")) in ("1", "true", "yes"):
            continue
        cy, cx = sum(q[0] for q in ring) / len(ring), sum(q[1] for q in ring) / len(ring)
        if not (s <= cy <= n and w <= cx <= e):
            continue
        key = str(pr.get("id") or ring[0])
        floors = pr.get("num_floors")
        rec = {"ring": ring, "source": str(pr.get("@geometry_source", "")), "class": str(pr.get("class", "")), "subtype": str(pr.get("subtype", "")),
               "floors": floors if isinstance(floors, (int, float)) else 0, "roof": str(pr.get("roof_shape") or "")}
        if key not in out or len(ring) > len(out[key]["ring"]):
            out[key] = rec
    return list(out.values())


def _tags(layer, pr, typ):
    cls, sub, sc = str(pr.get("class") or ""), str(pr.get("subtype") or ""), str(pr.get("subclass") or "")
    if layer == "segment" and typ == 2:
        if sub == "rail":
            return {"railway": cls if cls in ("tram", "light_rail", "subway", "narrow_gauge", "funicular", "monorail") else "rail"}
        if sub != "road":
            return None
        t = {"highway": cls if cls and cls != "unknown" else "unclassified"}
        if sc in ("sidewalk", "crosswalk"):
            t["footway"] = "sidewalk" if sc == "sidewalk" else "crossing"
        elif sc in ("driveway", "alley", "parking_aisle"):
            t["service"] = sc
        return t
    if layer == "water":
        if typ == 3:
            return {"leisure": "swimming_pool"} if cls == "swimming_pool" else {"natural": "water"}
        return {"waterway": cls} if typ == 2 and cls in ("river", "stream", "canal", "drain", "ditch") else None
    if layer == "infrastructure":
        if cls in ("fence", "wall", "hedge", "retaining_wall", "city_wall", "guard_rail"):
            return {"barrier": cls}
        return {"amenity": "parking"} if cls == "parking" and typ == 3 else None
    if layer in ("land_use", "land") and typ == 3:
        if cls in RASTER_LEISURE:
            return {"leisure": cls}
        if cls in LANDUSE:
            return {"landuse": cls}
        if cls in NATURAL or cls == "shrub":
            return {"natural": "scrub" if cls == "shrub" else cls}
        if sub == "agriculture":
            return {"landuse": "farmland"}
        if sub == "forest":
            return {"natural": "wood"}
        if sub == "grass":
            return {"landuse": "grass"}
    return None


def vectors(a):
    els = []
    for theme in ("transportation", "base"):
        for layer, pr, typ, parts in tiles(a, theme):
            t = _tags(layer, pr, typ)
            if t:
                for part in parts[:1] if typ == 3 else parts:
                    els.append({"type": "way", "id": len(els) + 1, "tags": t, "geometry": [{"lat": round(q[0], 7), "lon": round(q[1], 7)} for q in part]})
    return {"elements": els}
