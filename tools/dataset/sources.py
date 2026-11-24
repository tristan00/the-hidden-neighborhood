"""Source adapters for the homes dataset.

Each adapter takes a Place and returns a Result: buildings (with geometry in local metres, raw attributes and
harmonised fields), lots, boundary lines, point features (pools, trees) and place-level figures. Adapters only
report what their source states. Nothing is guessed or filled in, and a missing value stays missing.

Harmonised fields (any may be absent):
    kind            house | house_detached | house_semi | house_terrace | two_family | small_multi | apartments |
                    residential | manufactured | outbuilding | non_residential
    storeys         full storeys above ground, roof storeys not counted (OSM building:levels convention)
    storeys_register  storeys as 3D BAG and the Swiss GWR count them: about one more than `storeys` (the attic floor)
    year_built      the building's own construction year
    roof_shape      flat | gabled | hipped | pitched | ... (OSM vocabulary; `pitched` where only "not flat" is known)
    roof_material   tile | slate | metal | concrete | asphalt_shingle | ...
    wall_material   facade: brick | stone | concrete | wood | render | masonry | metal | glass | ...
    structure       structural frame (US NSI): wood | masonry | concrete | steel | manufactured
    foundation      slab | crawlspace | basement | pier | pile | fill | solid_wall
    height_m        measured or registered height
    dwellings       dwelling units in the building
    living_area_m2  (assessor)
    party_wall_m2   (3D BAG)
"""

import math
import re
import threading
import time
from dataclasses import dataclass, field

from pyproj import Transformer
from shapely import wkb as shapely_wkb
from shapely.geometry import LineString, Point, Polygon, box, shape
from shapely.ops import transform as shp_transform

from net import SourceError, fetch


# ------------------------------------------------------------------------------------------------ place and results


@dataclass
class Place:
    id: str
    lat: float
    lon: float
    country: str
    region: str = ""
    half: float = 200.0  # half the square's side, metres

    @property
    def kx(self):
        return 111320.0 * math.cos(math.radians(self.lat))

    ky = 110574.0

    def local(self, lon, lat):
        return ((lon - self.lon) * self.kx, (lat - self.lat) * self.ky)

    def bbox(self):
        """(south, west, north, east) in degrees."""
        dlat = self.half / self.ky
        dlon = self.half / self.kx
        return (self.lat - dlat, self.lon - dlon, self.lat + dlat, self.lon + dlon)

    def square(self):
        return box(-self.half, -self.half, self.half, self.half)

    def to_local(self, geom_wgs84):
        return shp_transform(lambda x, y, z=None: self.local(x, y), geom_wgs84)


@dataclass
class Result:
    buildings: list = field(default_factory=list)  # {src, id, geom, raw, harm}
    lots: list = field(default_factory=list)  # {src, geom, raw, harm}
    lines: list = field(default_factory=list)  # {src, kind, subtype, length_m}
    features: list = field(default_factory=list)  # {src, kind, geom, raw}
    place: dict = field(default_factory=dict)  # figures about the whole place
    notes: list = field(default_factory=list)


_tr_cache: dict = {}
_tr_lock = threading.Lock()


def from_crs(epsg: int):
    """A function (x, y) -> (lon, lat) from EPSG:`epsg`."""
    with _tr_lock:
        if epsg not in _tr_cache:
            _tr_cache[epsg] = Transformer.from_crs(epsg, 4326, always_xy=True)
        tr = _tr_cache[epsg]
    return tr.transform


def to_crs(epsg: int, lon, lat):
    with _tr_lock:
        key = ("to", epsg)
        if key not in _tr_cache:
            _tr_cache[key] = Transformer.from_crs(4326, epsg, always_xy=True)
        tr = _tr_cache[key]
    return tr.transform(lon, lat)


def grid_bbox(p: Place, epsg: int):
    s, w, n, e = p.bbox()
    xs, ys = zip(*[to_crs(epsg, lo, la) for la, lo in [(s, w), (s, e), (n, w), (n, e)]])
    return min(xs), min(ys), max(xs), max(ys)


def num(v):
    try:
        f = float(v)
    except (TypeError, ValueError):
        return None
    if not math.isfinite(f) or f <= -99990:
        return None
    return f


def year(v, lo=1600, hi=2027):
    if v is None:
        return None
    m = re.search(r"(1[6-9]\d\d|20[0-2]\d)", str(v))
    if not m:
        return None
    y = int(m.group(1))
    return y if lo <= y <= hi else None


def clean(d: dict) -> dict:
    return {k: v for k, v in d.items() if v is not None and v != ""}


# ------------------------------------------------------------------------------------------------ vocabularies

OSM_KIND = {
    "house": "house", "detached": "house_detached", "bungalow": "house_detached", "villa": "house_detached",
    "cabin": "house_detached", "farm": "house_detached", "semidetached_house": "house_semi",
    "terrace": "house_terrace", "townhouse": "house_terrace", "apartments": "apartments", "dormitory": "apartments",
    "residential": "residential", "static_caravan": "manufactured", "houseboat": "residential",
    "garage": "outbuilding", "garages": "outbuilding", "shed": "outbuilding", "carport": "outbuilding",
    "hut": "outbuilding", "greenhouse": "outbuilding", "roof": "outbuilding", "outbuilding": "outbuilding",
    "allotment_house": "outbuilding", "boathouse": "outbuilding", "barn": "outbuilding", "stable": "outbuilding",
}
NON_RES = {
    "commercial", "retail", "industrial", "office", "school", "church", "warehouse", "public", "hospital",
    "university", "kindergarten", "supermarket", "hotel", "civic", "government", "train_station", "chapel",
    "college", "sports_hall", "fire_station", "service", "transportation", "mosque", "synagogue", "temple",
    "parking", "kiosk", "manufacture", "factory", "religious", "sports_centre", "stadium", "museum",
}


def osm_kind(v):
    if not v or v == "yes":
        return None
    v = v.lower()
    if v in OSM_KIND:
        return OSM_KIND[v]
    if v in NON_RES:
        return "non_residential"
    return None


ROOF_SHAPE = {
    "flat": "flat", "gabled": "gabled", "hipped": "hipped", "half-hipped": "half_hipped", "half_hipped": "half_hipped",
    "pyramidal": "pyramidal", "gambrel": "gambrel", "mansard": "mansard", "skillion": "skillion", "shed": "skillion",
    "lean_to": "skillion", "dome": "dome", "round": "round", "saltbox": "saltbox", "sawtooth": "sawtooth",
    "butterfly": "butterfly", "side_hipped": "hipped", "cross_gabled": "gabled", "dutch": "half_hipped",
    "onion": "dome", "cone": "pyramidal", "many": "complex", "complex": "complex", "pitched": "pitched",
    "gable": "gabled", "hip": "hipped",
}


def roof_shape(v):
    if not v:
        return None
    return ROOF_SHAPE.get(v.strip().lower().replace(" ", "_"), "other")


def roof_material(v):
    if not v:
        return None
    s = v.strip().lower()
    for keys, out in [
        (("tile", "tuile", "clay"), "tile"), (("slate", "ardoise"), "slate"),
        (("asphalt", "shingle", "bitum"), "asphalt_shingle"), (("zinc", "metal", "copper", "tole", "tôle", "steel", "alu"), "metal"),
        (("concrete", "beton", "béton"), "concrete"), (("tar", "roofing_felt", "felt"), "tar_paper"),
        (("gravel",), "gravel"), (("glass", "verre"), "glass"), (("grass", "green", "vegetat"), "grass"),
        (("thatch",), "thatch"), (("eternit", "fibre", "fiber"), "fibre_cement"), (("wood",), "wood"),
        (("stone", "pierre"), "stone"),
    ]:
        if any(k in s for k in keys):
            return out
    if "indetermin" in s or s in ("autre", "autres", "other"):
        return None
    return "other"


def wall_material(v):
    if not v:
        return None
    s = v.strip().lower()
    for keys, out in [
        (("brick", "brique"), "brick"), (("stone", "pierre", "meuli"), "stone"), (("concrete", "beton", "béton"), "concrete"),
        (("timber", "wood", "bois", "log"), "wood"), (("plaster", "render", "stucco", "enduit"), "render"),
        (("cement_block", "block", "agglo", "masonry"), "masonry"), (("metal", "steel", "alu"), "metal"),
        (("glass", "verre"), "glass"), (("vinyl",), "vinyl"),
    ]:
        if any(k in s for k in keys):
            return out
    if "indetermin" in s:
        return None
    return "other"


# ------------------------------------------------------------------------------------------------ OpenStreetMap


def osm(p: Place, deadline: float) -> Result:
    """OSM API map call for the square: buildings with their tags, fences/walls/hedges, pools, trees."""
    s, w, n, e = p.bbox()
    j = fetch(f"https://api.openstreetmap.org/api/0.6/map.json?bbox={w:.6f},{s:.6f},{e:.6f},{n:.6f}", timeout=40, deadline=deadline)
    nodes = {}
    ways = []
    for el in j.get("elements", []):
        if el["type"] == "node":
            nodes[el["id"]] = el
        elif el["type"] == "way":
            ways.append(el)
    sq = p.square()
    r = Result()

    def coords(way):
        out = []
        for nid in way.get("nodes", []):
            nd = nodes.get(nid)
            if nd is None:
                return None
            out.append(p.local(nd["lon"], nd["lat"]))
        return out

    barrier_tagged = 0
    for wy in ways:
        t = wy.get("tags", {})
        if "building" in t:
            c = coords(wy)
            if not c or len(c) < 4:
                continue
            poly = Polygon(c)
            if not poly.is_valid:
                poly = poly.buffer(0)
            if poly.is_empty or not poly.representative_point().within(sq):
                continue
            r.buildings.append({
                "src": "osm", "id": f"w{wy['id']}", "geom": poly,
                "raw": {k: v for k, v in t.items() if k.startswith(("building", "roof", "start_date", "height", "construction_date", "material"))},
                "harm": clean({
                    "kind": osm_kind(t.get("building")),
                    "storeys": num(t.get("building:levels")),
                    "year_built": year(t.get("start_date") or t.get("construction_date") or t.get("building:year")),
                    "roof_shape": roof_shape(t.get("roof:shape")),
                    "roof_material": roof_material(t.get("roof:material")),
                    "wall_material": wall_material(t.get("building:material") or t.get("building:facade:material")),
                    "height_m": num(str(t.get("height", "")).replace("m", "").strip() or None),
                    "roof_colour": t.get("roof:colour"),
                    "wall_colour": t.get("building:colour"),
                }),
            })
        elif "barrier" in t or t.get("natural") == "hedge":
            c = coords(wy)
            if not c or len(c) < 2:
                continue
            ln = LineString(c).intersection(sq)
            if ln.is_empty:
                continue
            kind = t.get("barrier", "hedge")
            barrier_tagged += 1
            r.lines.append({
                "src": "osm",
                "kind": {"fence": "fence", "wall": "wall", "hedge": "hedge", "retaining_wall": "retaining_wall", "city_wall": "wall"}.get(kind, "other"),
                "subtype": t.get("fence_type") or t.get("wall") or t.get("material") or kind,
                "height_m": num(t.get("height")),
                "length_m": round(ln.length, 1),
            })
        elif t.get("leisure") == "swimming_pool":
            c = coords(wy)
            if c and len(c) >= 4:
                pg = Polygon(c)
                if pg.is_valid and pg.representative_point().within(sq):
                    r.features.append({"src": "osm", "kind": "pool", "geom": pg.representative_point(), "area_m2": round(pg.area, 1), "raw": clean({"access": t.get("access"), "location": t.get("location")})})
    for nd in nodes.values():
        t = nd.get("tags") or {}
        pt = Point(p.local(nd["lon"], nd["lat"]))
        if not pt.within(sq):
            continue
        if t.get("natural") == "tree":
            r.features.append({"src": "osm", "kind": "tree", "geom": pt, "raw": {}})
        elif t.get("leisure") == "swimming_pool":
            r.features.append({"src": "osm", "kind": "pool", "geom": pt, "raw": clean({"access": t.get("access")})})
    tagged = sum(1 for b in r.buildings if set(b["harm"]) - {"kind"})
    r.place = {"osm_buildings": len(r.buildings), "osm_buildings_with_detail": tagged, "osm_barrier_ways": barrier_tagged}
    return r


# ------------------------------------------------------------------------------------------------ Overture (non-OSM footprints)

_duck = None
_duck_lock = threading.Lock()
OVERTURE_RELEASE = None


def _overture_release(deadline):
    global OVERTURE_RELEASE
    if OVERTURE_RELEASE is None:
        cat = fetch("https://stac.overturemaps.org/catalog.json", timeout=15, deadline=deadline)
        OVERTURE_RELEASE = cat["latest"]
    return OVERTURE_RELEASE


_overture_files = None


def overture(p: Place, deadline: float) -> Result:
    """Overture buildings that do not come from OSM (Microsoft, Google, Esri community footprints and attributes).
    OSM-derived Overture features are skipped: the OSM adapter reads OSM directly. Overture's STAC index gives each
    GeoParquet file's bounding box, so a place reads only the file(s) over it (about a second)."""
    global _duck, _overture_files
    import duckdb

    rel = _overture_release(deadline)
    with _duck_lock:
        if _duck is None:
            _duck = duckdb.connect()
            _duck.sql("INSTALL httpfs; LOAD httpfs; SET s3_region='us-west-2'; SET enable_http_metadata_cache=true;")
        if _overture_files is None:
            _overture_files = _duck.sql(
                f"SELECT bbox, assets.aws.alternate.s3.href FROM read_parquet('https://stac.overturemaps.org/{rel}/collections.parquet') WHERE collection = 'building'"
            ).fetchall()
        cur = _duck.cursor()
    s, w, n, e = p.bbox()
    files = [h for b, h in _overture_files if b["xmin"] <= e and b["xmax"] >= w and b["ymin"] <= n and b["ymax"] >= s]
    if not files:
        return Result(place={"overture_by_dataset": {}})
    q = f"""SELECT id, subtype, class, height, num_floors, roof_shape, roof_material, facade_material,
                   sources[1].dataset AS src, geometry
            FROM read_parquet({files!r})
            WHERE bbox.xmin < {e} AND bbox.xmax > {w} AND bbox.ymin < {n} AND bbox.ymax > {s}"""
    rows = cur.execute(q).fetchall()
    cols = [d[0] for d in cur.description]
    sq = p.square()
    r = Result()
    by_src: dict = {}
    for row in rows:
        d = dict(zip(cols, row))
        by_src[d["src"]] = by_src.get(d["src"], 0) + 1
        if d["src"] == "OpenStreetMap":
            continue
        g = d["geometry"]
        geom = shapely_wkb.loads(bytes(g)) if isinstance(g, (bytes, bytearray, memoryview)) else None
        if geom is None:
            continue
        geom = p.to_local(geom)
        if geom.geom_type == "MultiPolygon":
            geom = max(geom.geoms, key=lambda x: x.area)
        if not geom.representative_point().within(sq):
            continue
        r.buildings.append({
            "src": "overture", "id": d["id"], "geom": geom,
            "raw": clean({"dataset": d["src"], "subtype": d["subtype"], "class": d["class"]}),
            "harm": clean({
                "kind": osm_kind(d["class"]) or ("outbuilding" if d["subtype"] == "outbuilding" else None),
                "storeys": num(d["num_floors"]), "height_m": num(d["height"]),
                "roof_shape": roof_shape(d["roof_shape"]), "roof_material": roof_material(d["roof_material"]),
                "wall_material": wall_material(d["facade_material"]),
            }),
        })
    r.place = {"overture_by_dataset": by_src}
    return r


# ------------------------------------------------------------------------------------------------ climate (everywhere)


def koppen(t, pm, north):
    """Koppen-Geiger class (Peel et al. 2007) from monthly mean temperature (C) and precipitation (mm)."""
    mat = sum(t) / 12
    map_ = sum(pm)
    tcold, thot = min(t), max(t)
    summer = list(range(3, 9)) if north else [0, 1, 2, 9, 10, 11]
    winter = [m for m in range(12) if m not in summer]
    psum = sum(pm[m] for m in summer)
    pth = 2 * mat if (map_ - psum) >= 0.7 * map_ else (2 * mat + 28 if psum >= 0.7 * map_ else 2 * mat + 14)
    if thot < 10:
        return "ET" if thot > 0 else "EF"
    if map_ < 10 * pth:
        return ("BW" if map_ < 5 * pth else "BS") + ("h" if mat >= 18 else "k")
    if tcold >= 18:
        pdry = min(pm)
        return "Af" if pdry >= 60 else ("Am" if pdry >= 100 - map_ / 25 else "Aw")
    first = "C" if tcold > 0 else "D"
    psdry, pswet = min(pm[m] for m in summer), max(pm[m] for m in summer)
    pwdry, pwwet = min(pm[m] for m in winter), max(pm[m] for m in winter)
    second = "s" if (psdry < 40 and psdry < pwwet / 3) else ("w" if pwdry < pswet / 10 else "f")
    warm = sum(1 for x in t if x >= 10)
    third = "a" if thot >= 22 else ("b" if warm >= 4 else ("d" if first == "D" and tcold < -38 else "c"))
    return first + second + third


MONTHS = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"]
DAYS = [31, 28.25, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]


def climate(p: Place, deadline: float) -> Result:
    """NASA POWER climatology (MERRA-2 reanalysis, observation-based, 0.5 degree): monthly means, one small request."""
    j = fetch(
        "https://power.larc.nasa.gov/api/temporal/climatology/point",
        {"parameters": "T2M,T2M_MAX,T2M_MIN,PRECTOTCORR,FROST_DAYS", "community": "RE", "longitude": round(p.lon, 3), "latitude": round(p.lat, 3), "format": "JSON"},
        timeout=30, deadline=deadline,
    )
    par = j["properties"]["parameter"]
    t = [par["T2M"][m] for m in MONTHS]
    pm = [par["PRECTOTCORR"][m] * d for m, d in zip(MONTHS, DAYS)]
    r = Result()
    r.place = {
        "koppen": koppen(t, pm, p.lat >= 0),
        "t_mean_c": round(par["T2M"]["ANN"], 1),
        "t_coldest_month_c": round(min(t), 1),
        "t_warmest_month_c": round(max(t), 1),
        "t_max_warmest_c": round(max(par["T2M_MAX"][m] for m in MONTHS), 1),
        "precip_mm": round(sum(pm)),
        "frost_days": round(sum(par.get("FROST_DAYS", {}).get(m, 0) or 0 for m in MONTHS), 1) if "FROST_DAYS" in par else None,
    }
    r.place = clean(r.place)
    return r


# ------------------------------------------------------------------------------------------------ United States

NSI_FOUND = {"C": "crawlspace", "B": "basement", "S": "slab", "P": "pier", "I": "pile", "F": "fill", "W": "solid_wall"}
NSI_STRUCT = {"W": "wood", "M": "masonry", "C": "concrete", "S": "steel", "H": "manufactured"}


def nsi_kind(occ):
    if not occ:
        return None
    if occ.startswith("RES1"):
        return "house"
    if occ.startswith("RES2"):
        return "manufactured"
    if occ.startswith("RES3A"):
        return "two_family"
    if occ.startswith("RES3B"):
        return "small_multi"
    if occ.startswith("RES3"):
        return "apartments"
    return "non_residential"


def us_nsi(p: Place, deadline: float) -> Result:
    """USACE National Structure Inventory: per structure occupancy, storeys, structure type, foundation.
    `med_yr_blt` is the census block's median, kept apart from year_built."""
    s, w, n, e = p.bbox()
    ring = f"{w},{s},{w},{n},{e},{n},{e},{s},{w},{s}"
    j = fetch(f"https://nsi.sec.usace.army.mil/nsiapi/structures?bbox={ring}&fmt=fc", timeout=30, deadline=deadline)
    r = Result()
    sq = p.square()
    for f in j.get("features", []):
        pr = f["properties"]
        pt = Point(p.local(pr["x"], pr["y"]))
        if not pt.within(sq):
            continue
        r.buildings.append({
            "src": "us_nsi", "id": str(pr.get("fd_id")), "geom": pt,
            "raw": clean({k: pr.get(k) for k in ("occtype", "bldgtype", "found_type", "num_story", "med_yr_blt", "sqft", "resunits", "source", "ftprntsrc")}),
            "harm": clean({
                "kind": nsi_kind(pr.get("occtype")),
                "storeys": num(pr.get("num_story")) or None,
                "structure": NSI_STRUCT.get(pr.get("bldgtype")),
                "foundation": NSI_FOUND.get(pr.get("found_type")),
                "dwellings": num(pr.get("resunits")) or None,
                "block_median_year": year(pr.get("med_yr_blt")),
            }),
        })
    return r


def _arcgis_geojson(layer, fields, p: Place, deadline, max_pages=10):
    s, w, n, e = p.bbox()
    out = []
    offset = 0
    for _ in range(max_pages):
        j = fetch(f"{layer}/query", {
            "where": "1=1", "geometry": f"{w:.6f},{s:.6f},{e:.6f},{n:.6f}", "geometryType": "esriGeometryEnvelope",
            "inSR": 4326, "spatialRel": "esriSpatialRelIntersects", "outFields": fields, "returnGeometry": "true",
            "outSR": 4326, "resultOffset": offset, "resultRecordCount": 1000, "f": "geojson",
        }, timeout=30, deadline=deadline)
        if "error" in j:
            raise SourceError(str(j["error"])[:200])
        feats = j.get("features", [])
        out.extend(feats)
        more = j.get("exceededTransferLimit") or (j.get("properties") or {}).get("exceededTransferLimit")
        if not feats or not more:
            break
        offset += len(feats)
    return out


FEMA = "https://services2.arcgis.com/FiaPA4ga0iQKduv3/arcgis/rest/services/USA_Structures_View/FeatureServer/0"


def us_fema(p: Place, deadline: float) -> Result:
    """FEMA USA Structures: footprints of every US structure over 40 m2 with occupancy and a measured height."""
    r = Result()
    sq = p.square()
    for f in _arcgis_geojson(FEMA, "BUILD_ID,OCC_CLS,PRIM_OCC,OUTBLDG,HEIGHT,SQMETERS,SOURCE,IMAGE_DATE", p, deadline):
        if not f.get("geometry"):
            continue
        g = p.to_local(shape(f["geometry"]))
        if g.geom_type == "MultiPolygon":
            g = max(g.geoms, key=lambda x: x.area)
        if g.is_empty or not g.representative_point().within(sq):
            continue
        pr = f.get("properties", {})
        occ = (pr.get("PRIM_OCC") or "").lower()
        kind = None
        if pr.get("OUTBLDG") in ("Y", "Yes", 1, "1"):
            kind = "outbuilding"
        elif "single family" in occ:
            kind = "house"
        elif "multi" in occ:
            kind = "apartments"
        elif "manufactured" in occ or "mobile" in occ:
            kind = "manufactured"
        elif (pr.get("OCC_CLS") or "") not in ("", "Residential", "Unclassified"):
            kind = "non_residential"
        r.buildings.append({
            "src": "us_fema", "id": str(pr.get("BUILD_ID")), "geom": g,
            "raw": clean({k: pr.get(k) for k in ("OCC_CLS", "PRIM_OCC", "OUTBLDG", "HEIGHT", "SOURCE", "IMAGE_DATE")}),
            "harm": clean({"kind": kind, "height_m": num(pr.get("HEIGHT")) or None}),
        })
    return r


# Statewide parcel layers with building fields: (name, (s, w, n, e), layer, {harmonised: field}). Owner fields are
# never requested.
SQFT = 0.09290304
PARCEL_LAYERS = [
    ("fl_dor", (24.4, -87.7, 31.1, -79.8), "https://services9.arcgis.com/Gh9awoU677aKree0/arcgis/rest/services/Florida_Statewide_Cadastral/FeatureServer/0",
     {"year_built": "ACT_YR_BLT", "effective_year": "EFF_YR_BLT", "use_code": "DOR_UC", "dwellings": "NO_RES_UNT", "living_sqft": "TOT_LVG_AR", "lot_sqft": "LND_SQFOOT", "extra_features_value": "SPEC_FEAT_"}),
    ("nj_modiv", (38.9, -75.6, 41.4, -73.9), "https://services2.arcgis.com/XVOqAjTOJ5P6ngMu/arcgis/rest/services/Parcels_Composite_NJ_WM/FeatureServer/0",
     {"year_built": "YR_CONSTR", "use_code": "PROP_CLASS", "building_desc": "BLDG_DESC", "dwellings": "DWELL", "lot_acres": "CALC_ACRE"}),
    ("ny_parcels", (40.5, -79.8, 45.1, -71.8), "https://services6.arcgis.com/EbVsqZ18sv1kVJ3k/arcgis/rest/services/NYS_Tax_Parcels_Public/FeatureServer/1",
     {"year_built": "YR_BLT", "use_code": "PROP_CLASS", "style": "BLDG_STYLE_DESC", "living_sqft": "SQFT_LIVING", "lot_acres": "ACRES"}),
    ("ct_cama", (40.9, -73.8, 42.1, -71.7), "https://services3.arcgis.com/3FL1kr7L4LvwA2Kb/arcgis/rest/services/Connecticut_CAMA_and_Parcel_Layer_2025/FeatureServer/0",
     {"year_built": "AYB", "effective_year": "EYB", "style": "Model", "use_code": "State_Use_Description", "living_sqft": "Living_Area", "lot_acres": "Land_Acres"}),
    ("nc_parcels", (33.8, -84.4, 36.6, -75.4), "https://services.nconemap.gov/secure/rest/services/NC1Map_Parcels/MapServer/1",
     {"year_built": "structyear", "use_code": "parusedesc", "lot_acres": "gisacres"}),
]


def us_parcels(p: Place, deadline: float) -> Result:
    r = Result()
    for name, (s, w, n, e), url, fields in PARCEL_LAYERS:
        if not (s <= p.lat <= n and w <= p.lon <= e):
            continue
        try:
            feats = _arcgis_geojson(url, ",".join(fields.values()), p, deadline)
        except SourceError as ex:
            r.notes.append(f"{name}: {ex}")
            continue
        for f in feats:
            if not f.get("geometry"):
                continue
            g = p.to_local(shape(f["geometry"]))
            if g.is_empty:
                continue
            pr = f.get("properties", {})
            v = {k: pr.get(src) for k, src in fields.items()}
            lot_m2 = num(v.get("lot_sqft")) * SQFT if num(v.get("lot_sqft")) else (num(v.get("lot_acres")) * 4046.86 if num(v.get("lot_acres")) else None)
            r.lots.append({
                "src": name, "geom": g if g.is_valid else g.buffer(0),
                "raw": clean({k: (str(x).strip() if isinstance(x, str) else x) for k, x in v.items()}),
                "harm": clean({
                    "year_built": year(v.get("year_built")),
                    "lot_m2": round(lot_m2) if lot_m2 else None,
                    "living_area_m2": round(num(v["living_sqft"]) * SQFT) if num(v.get("living_sqft")) else None,
                    "dwellings": num(v.get("dwellings")) or None,
                    "style": (v.get("style") or v.get("building_desc") or None),
                    "use": str(v.get("use_code")).strip() if v.get("use_code") not in (None, "") else None,
                }),
            })
    if not r.lots and r.notes:
        raise SourceError("; ".join(r.notes))
    return r


ACS = "B01003,B19013,B25003,B25024,B25034,B25035,B25077"


def us_census(p: Place, deadline: float) -> Result:
    """Census tract (Census Bureau geocoder) and its ACS 5-year figures (Census Reporter)."""
    g = fetch("https://geocoding.geo.census.gov/geocoder/geographies/coordinates",
              {"x": p.lon, "y": p.lat, "benchmark": "Public_AR_Current", "vintage": "Current_Current", "layers": "Census Tracts", "format": "json"},
              timeout=20, deadline=deadline)
    tract = g["result"]["geographies"]["Census Tracts"][0]
    geoid, land = tract["GEOID"], float(tract.get("AREALAND") or 0)
    geo = f"14000US{geoid}"
    j = fetch("https://api.censusreporter.org/1.0/data/show/latest", {"table_ids": ACS, "geo_ids": geo}, timeout=25, deadline=deadline)
    d = j["data"][geo]

    def est(t, c):
        return num(((d.get(t) or {}).get("estimate") or {}).get(f"{t}{c:03d}"))

    def share(t, cols):
        tot = est(t, 1)
        return round(sum(est(t, c) or 0 for c in cols) / tot, 3) if tot else None

    pop = est("B01003", 1)
    r = Result()
    r.place = clean({
        "census_area": geo, "census_release": j.get("release", {}).get("id"),
        "density_per_km2": round(pop / (land / 1e6)) if pop and land else None,
        "median_income": est("B19013", 1), "median_home_value": est("B25077", 1),
        "census_median_year_built": est("B25035", 1),
        "owner_share": share("B25003", [2]),
        "share_detached": share("B25024", [2]), "share_attached": share("B25024", [3]),
        "share_2_4_units": share("B25024", [4, 5]), "share_5plus_units": share("B25024", [6, 7, 8, 9]),
        "share_mobile": share("B25024", [10]),
        "share_built_pre1940": share("B25034", [11]), "share_built_2000_on": share("B25034", [2, 3, 4]),
    })
    return r


# ------------------------------------------------------------------------------------------------ Netherlands


def _ogc_items(url, p: Place, deadline, extra=None, max_pages=10):
    s, w, n, e = p.bbox()
    params = {"bbox": f"{w:.6f},{s:.6f},{e:.6f},{n:.6f}", "f": "json", "limit": 1000, **(extra or {})}
    out = []
    for _ in range(max_pages):
        j = fetch(url, params, timeout=30, deadline=deadline)
        out.extend(j.get("features", []))
        nxt = next((l["href"] for l in j.get("links", []) if l.get("rel") == "next"), None)
        if not nxt:
            break
        url, params = nxt, None
    return out


def nl_bag(p: Place, deadline: float) -> Result:
    """BAG building register: footprint, year built, use, dwelling count."""
    r = Result()
    sq = p.square()
    for f in _ogc_items("https://api.pdok.nl/kadaster/bag/ogc/v2/collections/pand/items", p, deadline):
        pr = f["properties"]
        st = pr.get("status", "")
        if "gesloopt" in st or "niet gerealiseerd" in st or "ingetrokken" in st:
            continue
        g = p.to_local(shape(f["geometry"]))
        if g.is_empty or not g.representative_point().within(sq):
            continue
        use = pr.get("gebruiksdoel") or ""
        dw = num(pr.get("aantal_verblijfsobjecten"))
        kind = None
        if use:
            if "woonfunctie" in use:
                kind = "house" if (dw == 1 and use == "woonfunctie") else ("apartments" if dw and dw > 1 else "residential")
            else:
                kind = "non_residential"
        elif g.area < 40:
            kind = "outbuilding"  # BAG panden without units are mostly sheds and garages
        r.buildings.append({
            "src": "nl_bag", "id": str(pr.get("identificatie")), "geom": g,
            "raw": clean({"bouwjaar": pr.get("bouwjaar"), "gebruiksdoel": use, "aantal_verblijfsobjecten": dw, "status": st}),
            "harm": clean({"kind": kind, "year_built": year(pr.get("bouwjaar"), lo=1200), "dwellings": dw if kind and kind != "outbuilding" else None}),
        })
    return r


def nl_3dbag(p: Place, deadline: float) -> Result:
    """3D BAG (from AHN LiDAR): roof type, storeys estimate, heights, party-wall area. Matched to BAG by id."""
    x0, y0, x1, y1 = grid_bbox(p, 28992)
    url = f"https://api.3dbag.nl/collections/pand/items?bbox={x0:.0f},{y0:.0f},{x1:.0f},{y1:.0f}&limit=100"
    tolonlat = from_crs(28992)
    r = Result()
    sq = p.square()
    for _ in range(30):
        j = fetch(url, timeout=30, deadline=deadline)
        tr = (j.get("metadata") or {}).get("transform") or {}
        sc, tl = tr.get("scale", [1, 1, 1]), tr.get("translate", [0, 0, 0])
        for f in j.get("features", []):
            ft = f.get("feature", f)
            vs = ft.get("vertices") or []
            ftr = ft.get("transform") or {}
            fsc, ftl = ftr.get("scale", sc), ftr.get("translate", tl)
            if not vs:
                continue
            xs = [v[0] * fsc[0] + ftl[0] for v in vs]
            ys = [v[1] * fsc[1] + ftl[1] for v in vs]
            lon, lat = tolonlat(sum(xs) / len(xs), sum(ys) / len(ys))
            pt = Point(p.local(lon, lat))
            if not pt.within(sq):
                continue
            for oid, o in (ft.get("CityObjects") or {}).items():
                if o.get("type") != "Building":
                    continue
                a = o.get("attributes", {})
                dak = (a.get("b3_dak_type") or "").lower()
                rs = "flat" if dak in ("horizontal", "multiple horizontal", "only horizontal") else ("pitched" if dak == "slanted" else None)
                h = None
                if num(a.get("b3_h_dak_70p")) is not None and num(a.get("b3_h_maaiveld")) is not None:
                    h = round(num(a["b3_h_dak_70p"]) - num(a["b3_h_maaiveld"]), 1)
                r.buildings.append({
                    "src": "nl_3dbag", "id": oid.replace("NL.IMBAG.Pand.", ""), "geom": pt,
                    "raw": clean({k: a.get(k) for k in ("b3_dak_type", "b3_bouwlagen", "b3_h_dak_70p", "b3_h_maaiveld", "b3_opp_scheidingsmuur", "b3_kwaliteitsindicator")}),
                    "harm": clean({"roof_shape": rs, "storeys_register": num(a.get("b3_bouwlagen")), "height_m": h, "party_wall_m2": num(a.get("b3_opp_scheidingsmuur"))}),
                })
        nxt = next((l["href"] for l in j.get("links", []) if l.get("rel") == "next"), None)
        if not nxt:
            break
        url = nxt
    return r


def nl_bgt(p: Place, deadline: float) -> Result:
    """BGT large-scale base map: fences, walls (scheiding) and hedges as lines."""
    r = Result()
    sq = p.square()
    for coll, default in [("overigescheiding", "fence"), ("scheiding_lijn", "wall"), ("vegetatieobject_lijn", "hedge")]:
        for f in _ogc_items(f"https://api.pdok.nl/lv/bgt/ogc/v1/collections/{coll}/items", p, deadline):
            pr = f["properties"]
            if pr.get("eind_registratie"):
                continue
            sub = pr.get("plus_type") or pr.get("type") or default
            if coll == "vegetatieobject_lijn" and "haag" not in str(sub):
                continue
            g = p.to_local(shape(f["geometry"])).intersection(sq)
            if g.is_empty or g.length == 0:
                continue
            kind = default
            s = str(sub).lower()
            if "hek" in s or "schutting" in s or "fence" in s:
                kind = "fence"
            elif "muur" in s or "kademuur" in s:
                kind = "wall"
            r.lines.append({"src": "nl_bgt", "kind": kind, "subtype": sub, "length_m": round(g.length, 1)})
    return r


def nl_cbs(p: Place, deadline: float) -> Result:
    j = fetch("https://api.pdok.nl/cbs/wijken-en-buurten-2023/ogc/v1/collections/buurten/items",
              {"bbox": f"{p.lon:.6f},{p.lat:.6f},{p.lon + 1e-5:.6f},{p.lat + 1e-5:.6f}", "f": "json", "limit": 1}, timeout=25, deadline=deadline)
    f = (j.get("features") or [None])[0]
    if not f:
        raise SourceError("no neighbourhood")
    pr = f["properties"]
    pct = lambda k: round(num(pr.get(k)) / 100, 3) if num(pr.get(k)) is not None else None
    r = Result()
    r.place = clean({
        "census_area": pr.get("buurtcode"), "density_per_km2": num(pr.get("bevolkingsdichtheid_inwoners_per_km2")),
        "share_single_family": pct("percentage_eengezinswoning"), "share_multi_family": pct("percentage_meergezinswoning"),
        "owner_share": pct("percentage_koopwoningen"), "share_built_2000_on": pct("percentage_bouwjaarklasse_vanaf_2000"),
        "median_home_value": (num(pr.get("gemiddelde_woningwaarde")) or 0) * 1000 or None,
    })
    return r


# ------------------------------------------------------------------------------------------------ France


def fr_bdtopo(p: Place, deadline: float) -> Result:
    """IGN BD TOPO buildings: footprint, use, storeys, dwellings, height."""
    s, w, n, e = p.bbox()
    j = fetch("https://data.geopf.fr/wfs/ows", {
        "SERVICE": "WFS", "VERSION": "2.0.0", "REQUEST": "GetFeature", "TYPENAMES": "BDTOPO_V3:batiment",
        "BBOX": f"{s:.6f},{w:.6f},{n:.6f},{e:.6f},urn:ogc:def:crs:EPSG::4326", "outputFormat": "application/json", "COUNT": 5000,
    }, timeout=30, deadline=deadline)
    r = Result()
    sq = p.square()
    for f in j.get("features", []):
        pr = f["properties"]
        if not f.get("geometry"):
            continue
        g = p.to_local(shape(f["geometry"]))
        if g.geom_type == "MultiPolygon":
            g = max(g.geoms, key=lambda x: x.area)
        if g.is_empty or not g.representative_point().within(sq):
            continue
        use = pr.get("usage_1") or ""
        dw = num(pr.get("nombre_de_logements"))
        kind = None
        if use == "Résidentiel":
            kind = "house" if dw == 1 else ("apartments" if dw and dw > 1 else "residential")
        elif use == "Annexe" or pr.get("construction_legere"):
            kind = "outbuilding"
        elif use and use != "Indifférencié":
            kind = "non_residential"
        r.buildings.append({
            "src": "fr_bdtopo", "id": pr.get("cleabs"), "geom": g,
            "raw": clean({k: pr.get(k) for k in ("usage_1", "nature", "nombre_de_logements", "nombre_d_etages", "materiaux_des_murs", "materiaux_de_la_toiture", "hauteur")}),
            "harm": clean({"kind": kind, "storeys": num(pr.get("nombre_d_etages")), "dwellings": dw, "height_m": num(pr.get("hauteur"))}),
        })
    return r


def fr_bdnb(p: Place, deadline: float) -> Result:
    """BDNB building groups (open API): year built, wall and roof materials, storeys, dwellings."""
    x0, y0, x1, y1 = grid_bbox(p, 2154)
    tolonlat = from_crs(2154)
    r = Result()
    sq = p.square()
    offset = 0
    for _ in range(10):
        rows = fetch("https://api.bdnb.io/v1/bdnb/donnees/batiment_groupe_complet/bbox", {
            "xmin": round(x0), "ymin": round(y0), "xmax": round(x1), "ymax": round(y1), "limit": 500, "offset": offset,
            "select": "batiment_groupe_id,annee_construction,mat_mur_txt,mat_toit_txt,nb_niveau,nb_log,usage_niveau_1_txt,hauteur_mean,geom_groupe",
        }, timeout=30, deadline=deadline)
        for row in rows:
            gj = row.get("geom_groupe")
            if not gj:
                continue
            g = shape(gj)
            g = shp_transform(lambda x, y, z=None: p.local(*tolonlat(x, y)), g)
            if g.geom_type == "MultiPolygon":
                g = max(g.geoms, key=lambda x: x.area)
            if g.is_empty or not g.representative_point().within(sq):
                continue
            use = row.get("usage_niveau_1_txt") or ""
            kind = "house" if "individuel" in use else ("apartments" if "collectif" in use else ("non_residential" if use and "sidentiel" not in use else None))
            r.buildings.append({
                "src": "fr_bdnb", "id": row.get("batiment_groupe_id"), "geom": g.representative_point(),
                "raw": clean({k: row.get(k) for k in ("annee_construction", "mat_mur_txt", "mat_toit_txt", "nb_niveau", "nb_log", "usage_niveau_1_txt")}),
                "harm": clean({
                    "kind": kind, "year_built": year(row.get("annee_construction"), lo=1000),
                    "wall_material": wall_material(row.get("mat_mur_txt")), "roof_material": roof_material(row.get("mat_toit_txt")),
                    "storeys": num(row.get("nb_niveau")), "dwellings": num(row.get("nb_log")),
                }),
            })
        if len(rows) < 500:
            break
        offset += 500
    return r


# ------------------------------------------------------------------------------------------------ Switzerland

GWR_KIND = {1110: "house", 1121: "two_family", 1122: "apartments", 1130: "residential"}


def ch_gwr(p: Place, deadline: float) -> Result:
    """Federal building and dwelling register: year built, class, storeys, dwellings (points at the building)."""
    x0, y0, x1, y1 = grid_bbox(p, 2056)
    tolonlat = from_crs(2056)
    r = Result()
    sq = p.square()
    offset = 0
    for _ in range(15):
        j = fetch("https://api3.geo.admin.ch/rest/services/ech/MapServer/identify", {
            "geometryType": "esriGeometryEnvelope", "geometry": f"{x0:.0f},{y0:.0f},{x1:.0f},{y1:.0f}", "sr": 2056,
            "layers": "all:ch.bfs.gebaeude_wohnungs_register", "tolerance": 0, "returnGeometry": "false", "limit": 200, "offset": offset,
        }, timeout=30, deadline=deadline)
        rows = j.get("results", [])
        for row in rows:
            a = row.get("attributes", {})
            if a.get("gstat") not in (1004, None):  # existing buildings only
                continue
            if num(a.get("gkode")) is None:
                continue
            pt = Point(p.local(*tolonlat(a["gkode"], a["gkodn"])))
            if not pt.within(sq):
                continue
            kl = int(a["gklas"]) if num(a.get("gklas")) else None
            kind = GWR_KIND.get(kl) or (("outbuilding" if kl in (1242, 1252, 1271, 1272, 1278) else "non_residential") if kl else None)
            r.buildings.append({
                "src": "ch_gwr", "id": str(a.get("egid")), "geom": pt,
                "raw": clean({k: a.get(k) for k in ("gbauj", "gbaup", "gkat", "gklas", "gastw", "ganzwhg", "garea")}),
                "harm": clean({"kind": kind, "year_built": year(a.get("gbauj"), lo=1000), "storeys_register": num(a.get("gastw")), "dwellings": num(a.get("ganzwhg"))}),
            })
        if len(rows) < 200:
            break
        offset += 200
    return r


# ------------------------------------------------------------------------------------------------ census elsewhere


def _csv(text):
    import csv
    import io
    text = text.replace("\r\r\n", "\n")  # caches written before the newline fix
    return [row for row in csv.reader(io.StringIO(text)) if row]


def gb_census(p: Place, deadline: float) -> Result:
    """Census 2021 (England and Wales) for the output areas under the square: accommodation type and tenure."""
    oas = []
    s, w, n, e = p.bbox()
    for i in range(3):
        for k in range(3):
            la, lo = s + (n - s) * (0.17 + 0.33 * i), w + (e - w) * (0.17 + 0.33 * k)
            try:
                j = fetch("https://api.postcodes.io/postcodes", {"lon": round(lo, 6), "lat": round(la, 6), "limit": 1, "radius": 200}, timeout=15, deadline=deadline)
            except SourceError:
                continue
            res = j.get("result") or []
            oa = res[0].get("codes", {}).get("oa21") if res else None
            if oa and oa not in oas:
                oas.append(oa)
    if not oas:
        raise SourceError("no output area under the square")
    r = Result()
    r.place["census_area"] = " ".join(oas)
    tot = {}
    for table in ("NM_2062_1", "NM_2072_1"):
        rows = _csv(fetch(f"https://www.nomisweb.co.uk/api/v01/dataset/{table}.data.csv", {"date": "latest", "geography": ",".join(oas), "measures": 20100}, timeout=30, deadline=deadline, kind="text"))
        h = rows[0]
        nc = next(i for i, c in enumerate(h) if c.startswith("C2021_") and c.endswith("_NAME"))
        vc = h.index("OBS_VALUE")
        for row in rows[1:]:
            tot[row[nc]] = tot.get(row[nc], 0) + (num(row[vc]) or 0)
    acc_total = tot.get("Total: All households") or sum(v for k, v in tot.items() if k.startswith(("Detached", "Semi", "Terraced", "In a purpose", "Part of", "In a commercial", "A caravan")))
    def share(prefix):
        v = sum(val for k, val in tot.items() if k.startswith(prefix))
        return round(v / acc_total, 3) if acc_total else None
    r.place.update(clean({
        "share_detached": share("Detached"), "share_semi": share("Semi-detached"), "share_terrace": share("Terraced"),
        "share_flats": round((share("In a purpose-built") or 0) + (share("Part of a converted") or 0) + (share("Part of another converted") or 0), 3),
        "owner_share": share("Owned"),
    }))
    r.place["census_raw"] = {k: v for k, v in tot.items()}
    return r


def ca_census(p: Place, deadline: float) -> Result:
    """Census 2021 profile of the point's dissemination area (StatCan)."""
    j = fetch("https://geo.statcan.gc.ca/geo_wa/rest/services/2021/Digital_boundary_files/MapServer/12/query",
              {"geometry": f"{p.lon:.6f},{p.lat:.6f}", "geometryType": "esriGeometryPoint", "inSR": 4326, "outFields": "DAUID", "returnGeometry": "false", "f": "json"},
              timeout=25, deadline=deadline)
    feats = j.get("features") or []
    if not feats:
        raise SourceError("no dissemination area")
    da = feats[0]["attributes"]["DAUID"]
    rows = _csv(fetch(f"https://api.statcan.gc.ca/census-recensement/profile/sdmx/rest/data/STC_CP,DF_DA/A5.2021S0512{da}.1..", {"format": "csv"}, timeout=30, deadline=deadline, kind="text"))
    h = rows[0]
    ci, si, vi = h.index("CHARACTERISTIC"), h.index("STATISTIC"), h.index("OBS_VALUE")
    v = {}
    for row in rows[1:]:
        if row[si] == "1" and row[ci] not in v:
            v[row[ci]] = num(row[vi])
    tot = v.get("41")
    sh = lambda *codes: round(sum(v.get(c) or 0 for c in codes) / tot, 3) if tot else None
    built_tot = sum(v.get(str(c)) or 0 for c in range(1427, 1435))
    r = Result()
    r.place = clean({
        "census_area": f"DA {da}", "density_per_km2": v.get("6"), "median_income": v.get("229"),
        "share_detached": sh("42"), "share_semi": sh("43"), "share_terrace": sh("44"), "share_flats": sh("45", "46", "47"),
        "owner_share": round(v["1401"] / (v["1401"] + v["1402"]), 3) if v.get("1401") and v.get("1402") is not None else None,
        "share_built_pre1961": round((v.get("1427") or 0) / built_tot, 3) if built_tot else None,
        "share_built_2001_on": round(sum(v.get(str(c)) or 0 for c in range(1431, 1435)) / built_tot, 3) if built_tot else None,
    })
    return r


def au_census(p: Place, deadline: float) -> Result:
    """Census 2021 for the point's SA2 (ABS): dwelling structure."""
    j = fetch("https://geo.abs.gov.au/arcgis/rest/services/ASGS2021/SA1/MapServer/0/query",
              {"geometry": f"{p.lon:.6f},{p.lat:.6f}", "geometryType": "esriGeometryPoint", "inSR": 4326, "outFields": "sa2_code_2021", "returnGeometry": "false", "f": "json"},
              timeout=25, deadline=deadline)
    feats = j.get("features") or []
    if not feats:
        raise SourceError("no SA2")
    sa2 = feats[0]["attributes"]["sa2_code_2021"]
    rows = _csv(fetch(f"https://data.api.abs.gov.au/rest/data/C21_G36_SA2/..{sa2}.SA2.", {"format": "csvfilewithlabels"}, timeout=30, deadline=deadline, kind="text"))
    # The table mixes persons (SUM=P) and dwellings (SUM=D), and totals with their parts: keep dwellings, by code.
    h = rows[0]
    ci, si, vi = h.index("DWTSTRD"), h.index("SUM"), h.index("OBS_VALUE")
    v = {row[ci]: num(row[vi]) or 0 for row in rows[1:] if row[si] == "D"}
    stated = sum(v.get(c, 0) for c in ("11", "2", "3", "9"))
    sh = lambda c: round(v.get(c, 0) / stated, 3) if stated else None
    r = Result()
    r.place = clean({"census_area": f"SA2 {sa2}", "share_detached": sh("11"), "share_semi_terrace": sh("2"), "share_flats": sh("3")})
    r.place["census_raw"] = v
    return r


def fi_paavo(p: Place, deadline: float) -> Result:
    """Statistics Finland Paavo: the postal area's housing figures."""
    j = fetch("https://geo.stat.fi/geoserver/postialue/wfs", {
        "service": "WFS", "version": "2.0.0", "request": "GetFeature", "typeNames": "postialue:pno_tilasto_2024",
        "outputFormat": "application/json", "count": 1, "srsName": "EPSG:4326",
        "bbox": f"{p.lat:.6f},{p.lon:.6f},{p.lat + 1e-5:.6f},{p.lon + 1e-5:.6f},urn:ogc:def:crs:EPSG::4326",
    }, timeout=25, deadline=deadline)
    f = (j.get("features") or [None])[0]
    if not f:
        raise SourceError("no postal area")
    pr = f["properties"]
    dw = num(pr.get("ra_asunn"))
    r = Result()
    r.place = clean({
        "census_area": f"postal {pr.get('postinumeroalue')}",
        "share_houses": round(num(pr.get("ra_pt_as")) / dw, 3) if dw and num(pr.get("ra_pt_as")) is not None else None,
        "share_flats": round(num(pr.get("ra_kt_as")) / dw, 3) if dw and num(pr.get("ra_kt_as")) is not None else None,
        "median_income": num(pr.get("hr_mtu")),
        "owner_share": round(num(pr.get("te_omis_as")) / num(pr.get("te_taly")), 3) if num(pr.get("te_taly")) and num(pr.get("te_omis_as")) is not None else None,
    })
    return r


# ------------------------------------------------------------------------------------------------ registry

def _in(lat, lon, s, w, n, e):
    return s <= lat <= n and w <= lon <= e


# (name, countries ("*" = everywhere), extra coverage test, function, time budget in seconds)
ADAPTERS = [
    ("osm", "*", None, osm, 60),
    ("overture", "*", None, overture, 60),
    ("climate", "*", None, climate, 40),
    ("us_nsi", "US", None, us_nsi, 40),
    ("us_fema", "US", None, us_fema, 40),
    ("us_parcels", "US", lambda la, lo: any(_in(la, lo, *a) for _, a, _, _ in PARCEL_LAYERS), us_parcels, 50),
    ("us_census", "US", None, us_census, 40),
    ("nl_bag", "NL", None, nl_bag, 40),
    ("nl_3dbag", "NL", None, nl_3dbag, 50),
    ("nl_bgt", "NL", None, nl_bgt, 40),
    ("nl_cbs", "NL", None, nl_cbs, 30),
    ("fr_bdtopo", "FR", None, fr_bdtopo, 40),
    ("fr_bdnb", "FR", None, fr_bdnb, 40),
    ("ch_gwr", "CH LI", None, ch_gwr, 40),
    ("gb_census", "GB", lambda la, lo: lat_lon_england_wales(la, lo), gb_census, 40),
    ("ca_census", "CA", None, ca_census, 40),
    ("au_census", "AU", None, au_census, 40),
    ("fi_paavo", "FI", None, fi_paavo, 30),
]


def lat_lon_england_wales(lat, lon):
    return _in(lat, lon, 49.9, -6.4, 55.9, 1.8) and not (lat > 54.6 and lon < -2.7)  # not Scotland's west


def applicable(place: Place):
    for name, countries, test, fn, budget in ADAPTERS:
        if countries != "*" and place.country not in countries.split():
            continue
        if test and not test(place.lat, place.lon):
            continue
        yield name, fn, budget
