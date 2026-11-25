"""Truth for scoring and training (never a model input): register buildings with storeys and roof shapes, and the
yard surfaces and objects that some registers map. Raw answers per place in DATA/places/<id>/:

  reg_buildings.pkl   [(footprint, {...register fields...})]   per source, see SOURCES
  reg_yard.pkl        [(geom, {"src": ..., "kind": ...})]       BGT (NL), AV land cover and single objects (CH), BD TOPO hedges (FR)

python tools/property/registers.py [--place ID]
"""

import argparse
import io
import json
import pickle
import re
import sys
import time
import traceback
import warnings
import zipfile
from pathlib import Path

import numpy as np
from shapely.geometry import Polygon, shape
from shapely.ops import transform

sys.path.insert(0, str(Path(__file__).parent))
from common import DATA, Place, get, places  # noqa: E402
from fetch import _arcgis, _dedupe_local, _gml_wfs, _wfs_json, proj  # noqa: E402


def _ogc_items(p, base, coll):
    """OGC API Features items in the place (CRS84), following `next` links."""
    s, w, n, e = p.bbox()
    url, q, feats = f"{base}/collections/{coll}/items", {"bbox": f"{w:.7},{s:.7},{e:.7},{n:.7}", "limit": 1000, "f": "json"}, []
    while url:
        j = json.loads(get(url, q, check=json.loads, timeout=180))
        feats += j.get("features") or []
        nxt = [l["href"] for l in j.get("links", []) if l.get("rel") == "next"]
        url, q = (nxt[0], None) if nxt else (None, None)
    return _dedupe_local(p, feats)


# ---------------------------------------------------------------------------------------------------- per place
def needham(p):
    b = _arcgis("https://services1.arcgis.com/hGdibHYSPO59RG1h/arcgis/rest/services/Building_Structures/FeatureServer/0", p,
                "STRUCT_ID,SOURCE,SOURCEDATE,AREA_SQ_FT")
    for _, a in b:
        a["src"] = "massgis_structures"
    return b, []


BGT = {  # collection -> attribute holding its kind
    "scheiding_lijn": "type", "scheiding_vlak": "type", "overigescheiding": "type", "vegetatieobject_lijn": "type",
    "vegetatieobject_vlak": "type", "vegetatieobject_punt": "type", "begroeidterreindeel": "fysiek_voorkomen",
    "onbegroeidterreindeel": "fysiek_voorkomen", "waterdeel": "type", "overigbouwwerk": "type", "kunstwerkdeel_vlak": "type",
}


def houten(p):
    b = _wfs_json("https://data.3dbag.nl/api/BAG3D/wfs", "BAG3D:lod22", p)
    for _, a in b:
        a["src"] = "3dbag"
    yard = []
    for coll, key in BGT.items():
        for g, a in _ogc_items(p, "https://api.pdok.nl/lv/bgt/ogc/v1", coll):
            kind = a.get(key) or a.get("bgt_type") or a.get("plus_type") or a.get("type")
            yard.append((g, {"src": f"bgt:{coll}", "kind": kind, "plus": a.get("plus_type") or a.get("plus_fysiek_voorkomen"),
                             "on_ground": a.get("optalud") or a.get("relatieve_hoogteligging")}))
    return b, yard


def uster(p):
    av = "https://geodienste.ch/db/av_0/deu"
    lc = _gml_wfs(av, "ms:LCSF", p, 2056)
    yard = [(g, {"src": "av:LCSF", "kind": a.get("Art")}) for g, a in lc]
    for t in ("ms:SOSF", "ms:SOLI", "ms:SOPT"):
        yard += [(g, {"src": f"av:{t[3:]}", "kind": a.get("Art")}) for g, a in _gml_wfs(av, t, p, 2056)]
    b = [(g, {"src": "av", "kind": "Gebaeude"}) for g, a in lc if a.get("Art") == "Gebaeude"]
    b += _gwr(p)
    b += _swissbuildings(p)
    return b, yard


def _gwr(p):
    """GWR building points (storeys, class, year), paged by LV95 boxes of 250 m."""
    f = proj(2056)
    s, w, n, e = p.bbox()
    xs, ys = f(np.array([w, e, w, e]), np.array([s, s, n, n]))
    out, seen = [], set()
    from pyproj import Transformer
    from shapely.geometry import Point

    back = Transformer.from_crs(2056, 4326, always_xy=True)
    for gx in np.arange(min(xs), max(xs), 250):
        for gy in np.arange(min(ys), max(ys), 250):
            box = f"{gx:.1f},{gy:.1f},{gx + 250:.1f},{gy + 250:.1f}"
            off = 0
            while True:
                j = json.loads(get("https://api3.geo.admin.ch/rest/services/ech/MapServer/identify",
                                   {"geometryType": "esriGeometryEnvelope", "geometry": box, "sr": 2056, "imageDisplay": "500,500,96",
                                    "mapExtent": box, "tolerance": 0, "layers": "all:ch.bfs.gebaeude_wohnungs_register",
                                    "returnGeometry": "false", "limit": 200, "offset": off}, check=json.loads))
                rs = j.get("results") or []
                for r in rs:
                    a = r["attributes"]
                    if a.get("egid") in seen or a.get("gkode") is None:
                        continue
                    seen.add(a["egid"])
                    lon, lat = back.transform(a["gkode"], a["gkodn"])
                    keep = {k: a.get(k) for k in ("egid", "gbauj", "gkat", "gklas", "gastw", "ganzwhg", "garea", "gstat")}
                    out.append((Point(*p.to_local(lon, lat)), {"src": "gwr", **keep}))
                if len(rs) < 200:
                    break
                off += 200
    return out


def _citygml(p, docs, epsg, src):
    """CityGML 1.0 or 2.0 documents (bytes): per Building / BuildingPart its footprint (ground surfaces, else the roof
    faces' outline), roof faces in local metres with absolute z, and roofType / measuredHeight / storeys / function
    where given. Swiss files carry 3-D faces without a roofType; truth.py derives one from the faces."""
    from lxml import etree
    from pyproj import Transformer
    from shapely.ops import unary_union

    back = Transformer.from_crs(epsg, 4326, always_xy=True)

    def loc(v):
        lon, lat = back.transform(v[:, 0], v[:, 1])
        x, y = p.to_local(np.asarray(lon), np.asarray(lat))
        return np.stack([x, y, v[:, 2]], 1)

    out = []
    for doc in docs:
        root = etree.fromstring(doc)
        ns = {etree.QName(el).namespace for el in root.iter() if isinstance(el.tag, str) and "citygml/building" in el.tag}
        for bns in ns:
            B = "{%s}" % bns
            for bl in root.iter(B + "Building", B + "BuildingPart"):
                a = {"src": src, "id": bl.get("{http://www.opengis.net/gml}id"), "part": bl.tag.endswith("Part"),
                     "has_parts": bl.find(f"{B}consistsOfBuildingPart") is not None}
                for k in ("roofType", "measuredHeight", "storeysAboveGround", "function", "class", "yearOfConstruction"):
                    el = bl.find(B + k)
                    if el is not None:
                        a[k] = el.text

                def faces(kind):
                    res = []
                    for sf in bl.findall(f"{B}boundedBy/{B}{kind}"):
                        for pl in sf.iter("{http://www.opengis.net/gml}posList"):
                            v = np.array(pl.text.split(), float)
                            if len(v) % 3 == 0 and len(v) >= 9:
                                res.append(loc(v.reshape(-1, 3)))
                    return res

                grounds, roofs = faces("GroundSurface"), faces("RoofSurface")
                polys = [Polygon(f[:, :2]).buffer(0) for f in (grounds or roofs) if len(f) >= 3]
                polys = [q for q in polys if q.area > 0.05]
                if not polys:
                    continue
                a["roof_faces"] = roofs
                a["ground_z"] = float(np.median(np.concatenate(grounds)[:, 2])) if grounds else None
                out.append((unary_union(polys), a))
    return out


def _lod2_nrw(p):
    f = proj(25832)
    s, w, n, e = p.bbox()
    xs, ys = f(np.array([w, e, w, e]), np.array([s, s, n, n]))
    listing = get("https://www.opengeodata.nrw.de/produkte/geobasis/3dg/lod2_gml/lod2_gml/").decode("utf-8")
    names = set(re.findall(r'file name="([^"]+\.gml)"', listing))
    docs = []
    for X in range(int(min(xs) // 1000), int(max(xs) // 1000) + 1):
        for Y in range(int(min(ys) // 1000), int(max(ys) // 1000) + 1):
            nm = f"LoD2_32_{X}_{Y}_1_NW.gml"
            if nm in names:
                docs.append(get(f"https://www.opengeodata.nrw.de/produkte/geobasis/3dg/lod2_gml/lod2_gml/{nm}", timeout=300))
    return _citygml(p, docs, 25832, "nrw_lod2")


def _swissbuildings(p):
    """swissBUILDINGS3D 3.0, newest CityGML release of each map sheet over the place."""
    s, w, n, e = p.bbox()
    j = json.loads(get("https://data.geo.admin.ch/api/stac/v0.9/collections/ch.swisstopo.swissbuildings3d_3_0/items",
                       {"bbox": f"{w},{s},{e},{n}", "limit": 100}))
    docs = []
    for f in j["features"]:
        for k, a in f["assets"].items():
            if k.endswith("citygml.zip"):
                z = zipfile.ZipFile(io.BytesIO(get(a["href"], timeout=900)))
                docs += [z.read(nm) for nm in z.namelist() if nm.lower().endswith((".gml", ".xml"))]
    return _citygml(p, docs, 2056, "swissbuildings3d")


def hiltrup(p):
    b = _lod2_nrw(p)
    b += [(g, {"src": "alkis", **a}) for g, a in _gml_wfs("https://www.wfs.nrw.de/geobasis/wfs_nw_alkis_vereinfacht", "ave:GebaeudeBauwerk", p, 25832)]
    return b, []


def tournefeuille(p):
    b = _wfs_json("https://data.geopf.fr/wfs/ows", "BDTOPO_V3:batiment", p)
    keep = ("nature", "usage_1", "usage_2", "nombre_d_etages", "nombre_de_logements", "hauteur", "materiaux_des_murs",
            "materiaux_de_la_toiture", "date_d_apparition", "altitude_minimale_toit", "altitude_maximale_toit", "altitude_minimale_sol")
    b = [(g, {"src": "bdtopo", **{k: a.get(k) for k in keep}}) for g, a in b]
    yard = [(g, {"src": "bdtopo:haie", "kind": "hedge"}) for g, a in _wfs_json("https://data.geopf.fr/wfs/ows", "BDTOPO_V3:haie", p)]
    yard += [(g, {"src": "bdtopo:construction_surfacique", "kind": a.get("nature")})
             for g, a in _wfs_json("https://data.geopf.fr/wfs/ows", "BDTOPO_V3:construction_surfacique", p)]
    return b, yard


SOURCES = {"needham_us": needham, "houten_nl": houten, "uster_ch": uster, "hiltrup_de": hiltrup, "tournefeuille_fr": tournefeuille}


def main():
    warnings.filterwarnings("ignore")
    ap = argparse.ArgumentParser()
    ap.add_argument("--place")
    a = ap.parse_args()
    for p in places(a.place):
        out = p.dir / "reg_buildings.pkl"
        if out.exists():
            print(p.id, "cached")
            continue
        t0 = time.time()
        try:
            b, y = SOURCES[p.kind](p)
            pickle.dump(b, open(out, "wb"))
            pickle.dump(y, open(p.dir / "reg_yard.pkl", "wb"))
            from collections import Counter

            print(f"{p.id:18s} {time.time() - t0:6.1f}s  buildings {len(b)} {dict(Counter(x['src'] for _, x in b))}; "
                  f"yard {len(y)} {dict(Counter(x['kind'] for _, x in y).most_common(12))}", flush=True)
        except Exception as ex:  # noqa: BLE001
            traceback.print_exc()
            print(p.id, "FAILED", ex)


if __name__ == "__main__":
    main()
