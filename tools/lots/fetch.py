import argparse
import io
import json
import pickle
import re
import sys
import time
from pathlib import Path

import numpy as np
from PIL import Image
from shapely.geometry import shape
from shapely.ops import transform

sys.path.insert(0, str(Path(__file__).parent))
import guard
import overture
from common import RES, areas, get

Image.MAX_IMAGE_PIXELS = None
STAC = "https://planetarycomputer.microsoft.com/api/stac/v1/search"
CROP = "https://planetarycomputer.microsoft.com/api/data/v1/item/bbox"

ARCGIS = {
    "us_ma": ("https://services1.arcgis.com/hGdibHYSPO59RG1h/arcgis/rest/services/Massachusetts_Property_Tax_Parcels/FeatureServer/0", "USE_CODE"),
    "us_wa": ("https://services.arcgis.com/jsIt88o09Q0r1j8h/arcgis/rest/services/Current_Parcels/FeatureServer/0", "LANDUSE_CD"),
    "us_fl": ("https://services9.arcgis.com/Gh9awoU677aKree0/arcgis/rest/services/Florida_Statewide_Cadastral/FeatureServer/0", "DOR_UC"),
    "us_nc": ("https://services.nconemap.gov/secure/rest/services/NC1Map_Parcels/MapServer/1", "objectid"),
    "us_nj": ("https://services2.arcgis.com/XVOqAjTOJ5P6ngMu/arcgis/rest/services/Parcels_Composite_NJ_WM/FeatureServer/0", "PROP_CLASS"),
    "us_va": ("https://vginmaps.vdem.virginia.gov/arcgis/rest/services/VA_Base_Layers/VA_Parcels/FeatureServer/0", "OBJECTID"),
    "us_maricopa": ("https://gis.mcassessor.maricopa.gov/arcgis/rest/services/Parcels/MapServer/0", "OBJECTID"),
    "us_pima": ("https://gisdata.pima.gov/arcgis1/rest/services/GISOpenData/LandRecords/MapServer/12", "OBJECTID"),
    "us_oh": ("https://gis.franklincountyohio.gov/hosting/rest/services/ParcelFeatures/Parcel_Features/MapServer/0", "OBJECTID"),
    "us_phila": ("https://services.arcgis.com/fLeGjb7u4uXqeF9q/arcgis/rest/services/PWD_PARCELS/FeatureServer/0", "objectid"),
    "us_allegheny": ("https://gisdata.alleghenycounty.us/arcgis/rest/services/OPENDATA/Parcels/MapServer/0", "OBJECTID"),
    "us_or": ("https://services2.arcgis.com/McQ0OlIABe29rJJy/arcgis/rest/services/Taxlots_(Public)/FeatureServer/3", "LANDUSE"),
    "us_in": ("https://gisdata.in.gov/server/rest/services/Hosted/Parcel_Boundaries_of_Indiana_Current/FeatureServer/0", "objectid"),
    "us_ca": ("https://bz1uwWPKUInZBK94.svcs5.arcgis.com/bz1uwWPKUInZBK94/arcgis/rest/services/CA_Statewide_Parcels_Public_view/FeatureServer/0", "OBJECTID"),
    "us_tx_collin": ("https://services2.arcgis.com/uXyoacYrZTPTKD3R/arcgis/rest/services/CCAD_Parcel_Feature_Set/FeatureServer/4", "imprvClassCd"),
    "us_tx_travis": ("https://taxmaps.traviscountytx.gov/arcgis/rest/services/Parcels/FeatureServer/0", "land_state_cd"),
    "us_co": ("https://gis.colorado.gov/public/rest/services/Address_and_Parcel/Colorado_Public_Parcels/FeatureServer/0", "landUseDsc"),
    "us_mn": ("https://gis.ramseycountymn.gov/server/rest/services/Cadastral/CAD_AttributedParcelPoly_ViewOnly/FeatureServer/0", "LandUseCode"),
    "us_wi": ("https://services3.arcgis.com/n6uYoouQZW75n5WI/arcgis/rest/services/Wisconsin_Statewide_Parcels_DB/FeatureServer/0", "PROPCLASS"),
    "us_clark": ("https://maps.clarkcountynv.gov/arcgis/rest/services/GISMO/AssessorMap/MapServer/1", "PARCELTYPE"),
    "us_md": ("https://mdgeodata.md.gov/imap/rest/services/PlanningCadastre/MD_ParcelBoundaries/MapServer/0", "OBJECTID"),
    "ca_london": ("https://maps.london.ca/server/rest/services/OpenData/OpenData_BaseMaps/MapServer/53", "GIS_ID"),
    "us_ct": ("https://services3.arcgis.com/3FL1kr7L4LvwA2Kb/arcgis/rest/services/Connecticut_CAMA_and_Parcel_Layer_2025/FeatureServer/0", "OBJECTID"),
    "us_ut": ("https://services1.arcgis.com/99lidPhWCzftIe9K/arcgis/rest/services/Parcels_Utah_LIR/FeatureServer/0", "PROP_CLASS"),
    "us_saltlake": ("https://services1.arcgis.com/99lidPhWCzftIe9K/arcgis/rest/services/Parcels_SaltLake_LIR/FeatureServer/0", "PROP_CLASS"),
    "us_washington": ("https://services1.arcgis.com/99lidPhWCzftIe9K/arcgis/rest/services/Parcels_Washington_LIR/FeatureServer/0", "PROP_CLASS"),
    "us_navajo": ("https://services.arcgis.com/cghC2lEIpJ2TRrs5/arcgis/rest/services/Parcels/FeatureServer/0", "OBJECTID"),
    "us_adams": ("https://services3.arcgis.com/4PNQOtAivErR7nbT/arcgis/rest/services/Parcels/FeatureServer/0", "OBJECTID"),
    "us_siouxfalls": ("https://gis.siouxfalls.gov/arcgis/rest/services/Data/Property/MapServer/1", "OBJECTID"),
    "us_johnscreek": ("https://services1.arcgis.com/bqfNVPUK3HOnCFmA/arcgis/rest/services/Parcels/FeatureServer/0", "OBJECTID"),
    "us_manteca": ("https://services5.arcgis.com/apvcu8kifKuj4Ua8/arcgis/rest/services/Parcels/FeatureServer/21", "OBJECTID"),
    "nz": ("https://services.arcgis.com/xdsHIIxuCWByZiCB/arcgis/rest/services/LINZ_NZ_Primary_Parcels/FeatureServer/0", "parcel_intent"),
    "ie": ("https://services-eu1.arcgis.com/FH5XCsx8rYXqnjF5/arcgis/rest/services/Cadastral_Parcels_Freehold/FeatureServer/12", "OBJECTID"),
    "dc": ("https://maps2.dcgis.dc.gov/dcgis/rest/services/DCGIS_DATA/Property_and_Land_WebMercator/FeatureServer/40", "OBJECTID"),
    "ca_bc": ("https://maps.gov.bc.ca/arcgis/rest/services/whse/bcgw_pub_whse_cadastre/MapServer/0", "PARCEL_CLASS"),
    "ca_toronto": ("https://gis.toronto.ca/arcgis/rest/services/cot_geospatial27/MapServer/36", "FEATURE_TYPE"),
    "au_nsw": ("https://portal.spatial.nsw.gov.au/server/rest/services/NSW_Land_Parcel_Property_Theme/FeatureServer/8", "classsubtype"),
    "au_qld": ("https://spatial-gis.information.qld.gov.au/arcgis/rest/services/PlanningCadastre/LandParcelPropertyFramework/MapServer/8", "parcel_typ"),
    "au_vic": ("https://services-ap1.arcgis.com/P744lA0wf4LlBZ84/arcgis/rest/services/Vicmap_Parcel/FeatureServer/0", "parcel_road"),
}
SOCRATA = {
    "us_denver": ("data.colorado.gov/resource/tsdg-z9uy", "the_geom"),
    "us_batonrouge": ("data.brla.gov/resource/ei2c-krsr", "the_geom"),
    "us_dallas": ("www.dallasopendata.com/resource/77mr-n8tf", "the_geom"),
    "us_la": ("data.lacity.org/resource/qyra-qm2s", "the_geom"),
    "us_cambridge": ("data.cambridgema.gov/resource/c392-hjk3", "the_geom"),
    "us_cook": ("datacatalog.cookcountyil.gov/resource/2yvh-uwrw", "the_geom"),
    "us_sf": ("data.sfgov.org/resource/acdm-wktn", "shape", "active = true"),
    "ca_winnipeg": ("data.winnipeg.ca/resource/d4mq-wa44", "geometry"),
}
WFS = {
    "nl": ("https://service.pdok.nl/kadaster/kadastralekaart/wfs/v5_0", "kadastralekaart:Perceel", "application/json"),
    "fr": ("https://data.geopf.fr/wfs/ows", "CADASTRALPARCELS.PARCELLAIRE_EXPRESS:parcelle", "application/json"),
    "be": ("https://geo.api.vlaanderen.be/GRB/wfs", "GRB:ADP", "application/json"),
    "ee": ("https://gsavalik.envir.ee/geoserver/kataster/ows", "kataster:ky_kehtiv", "application/json"),
    "lu": ("https://wms.inspire.geoportail.lu/geoserver/cp/wfs", "cp:CP.CadastralParcel", "application/json"),
    "ch": ("https://wfs.geodienste.ch/av_0/deu", "RESF", "application/json; subtype=geojson"),
    "de_nw": ("https://www.wfs.nrw.de/geobasis/wfs_nw_alkis_vereinfacht", "ave:Flurstueck", None),
    "pl": ("https://mapy.geoportal.gov.pl/wss/service/PZGIK/EGIB/WFS/UslugaZbiorcza", "ms:dzialki", "application/json"),
    "es": ("https://ovc.catastro.meh.es/INSPIRE/wfsCP.aspx", "cp:CadastralParcel", None),
}
KEEP = ("USE_CODE", "classsubtype", "FEATURE_TYPE", "parcel_typ", "parcel_road", "parcel_intent", "PARCELTYPE", "DOR_UC", "LANDUSE")


def _pages(src, bb):
    s, w, n, e = bb
    if src in ARCGIS:
        url, field = ARCGIS[src]
        off = 0
        while True:
            q = {"where": "1=1", "geometry": f"{w:.6},{s:.6},{e:.6},{n:.6}", "geometryType": "esriGeometryEnvelope", "inSR": 4326,
                 "spatialRel": "esriSpatialRelIntersects", "outFields": field, "outSR": 4326, "geometryPrecision": 7, "resultOffset": off,
                 "resultRecordCount": 1000, "f": "geojson"}
            q["geometry"] = f"{w:.6f},{s:.6f},{e:.6f},{n:.6f}"
            j = json.loads(get(url + "/query", q, check=_features))
            fs = j["features"]
            yield fs
            if not fs or not (j.get("exceededTransferLimit") or (j.get("properties") or {}).get("exceededTransferLimit") or len(fs) >= 1000):
                return
            off += len(fs)
    if src in SOCRATA:
        path, geom, *more = SOCRATA[src]
        ring = ", ".join(f"{x:.6f} {y:.6f}" for x, y in ((w, s), (e, s), (e, n), (w, n), (w, s)))
        where = " AND ".join([f"intersects({geom}, 'POLYGON (({ring}))')", *more])
        for off in range(0, 100_000, 5000):
            fs = json.loads(get(f"https://{path}.geojson", {"$select": geom, "$where": where, "$order": ":id", "$limit": 5000, "$offset": off}, check=_features))["features"]
            yield fs
            if len(fs) < 5000:
                return
    url, typ, fmt = WFS[src]
    off = 0
    while True:
        q = {"SERVICE": "WFS", "VERSION": "2.0.0", "REQUEST": "GetFeature", "TYPENAMES": typ, "SRSNAME": "EPSG:4326",
             "BBOX": f"{s:.6f},{w:.6f},{n:.6f},{e:.6f},urn:ogc:def:crs:EPSG::4326", "COUNT": 1000, "STARTINDEX": off}
        if fmt is None:
            if src != "es":
                q = {**q, "SRSNAME": "urn:ogc:def:crs:EPSG::4326", "COUNT": 5000}
            t = get(url, q, check=lambda b: b.index(b"FeatureCollection")).decode("latin-1")
            out = []
            for m in re.finditer(r"<gml:exterior>.*?<gml:posList[^>]*>([^<]+)<", t, re.S):
                v = [float(x) for x in m.group(1).split()]
                k = int(abs(v[0] - s) < 0.1)
                if len(v) >= 8:
                    out.append({"geometry": {"type": "Polygon", "coordinates": [[(v[i + k], v[i + 1 - k]) for i in range(0, len(v), 2)]]}, "properties": {}})
            yield out
            return
        q["OUTPUTFORMAT"] = fmt
        fs = json.loads(get(url, q, check=_features))["features"]
        yield fs
        if len(fs) < 1000:
            return
        off += len(fs)


def _features(b):
    if "features" not in json.loads(b):
        raise ValueError("no features")


def fetch_parcels(a):
    refetch = a.old and a.parcels == "nl"
    out = a.dir / ("parcels_full.pkl" if a.parcels in WFS else "parcels.pkl")
    if out.exists() or a.old and not refetch or a.parcels == "nyc":
        return "have"
    seen, polys = set(), []
    for _, _, bb in a.chunks(250 if a.parcels in WFS else 1000):
        for fs in _pages(a.parcels, bb):
            for f in fs:
                if not f.get("geometry"):
                    continue
                g = shape(f["geometry"])
                if g.is_empty or g.wkb in seen:
                    continue
                seen.add(g.wkb)
                g = transform(lambda x, y, z=None: a.to_local(x, y), g if g.is_valid else g.buffer(0))
                if g.is_empty:
                    continue
                polys.append((g, {k: v for k, v in (f.get("properties") or {}).items() if k in KEEP}))
    inside = sum(1 for g, _ in polys if not g.is_empty and 0 <= g.centroid.x <= a.size and 0 <= g.centroid.y <= a.size)
    if inside < 100:
        raise RuntimeError(f"only {inside} parcels inside")
    pickle.dump(polys, open(out, "wb"))
    return f"{len(polys)} parcels"


def _img(b, n, mode="RGB"):
    im = Image.open(io.BytesIO(b)).convert(mode)
    return np.asarray(im if im.size == (n, n) else im.resize((n, n), Image.BILINEAR))


def _is_img(b):
    Image.open(io.BytesIO(b)).verify()


def _wms(url, layer, bb, n, fmt="image/jpeg", style="", ver="1.3.0"):
    s, w, nn, e = bb
    return get(url, {"SERVICE": "WMS", "VERSION": ver, "REQUEST": "GetMap", "LAYERS": layer, "STYLES": style, "CRS": "EPSG:4326",
                     "BBOX": f"{s:.7f},{w:.7f},{nn:.7f},{e:.7f}", "WIDTH": n, "HEIGHT": n, "FORMAT": fmt}, check=_is_img if "tif" not in fmt else None)


def _stac(coll, bb):
    s, w, n, e = bb
    j = json.loads(get(STAC, {"collections": coll, "bbox": f"{w:.6f},{s:.6f},{e:.6f},{n:.6f}", "limit": 100}, check=_features))
    return j["features"]


def _naip(bb, n):
    s, w, nn, e = bb
    items = _stac("naip", bb)
    year = max(i["properties"]["datetime"][:4] for i in items)
    img = np.zeros((n, n, 4), np.uint8)
    for it in [i for i in items if i["properties"]["datetime"][:4] == year]:
        url = f"{CROP}/{w:.7f},{s:.7f},{e:.7f},{nn:.7f}/{n}x{n}.jpg"
        q = {"collection": "naip", "item": it["id"], "assets": "image"}
        rgb = _img(get(url, {**q, "asset_bidx": "image|1,2,3"}, check=_is_img), n)
        nir = _img(get(url, {**q, "asset_bidx": "image|4"}, check=_is_img), n, "L")
        x = np.dstack([rgb, nir])
        hole = img[..., :3].sum(2) < 10
        img[hole] = x[hole]
        if (img[..., :3].sum(2) >= 10).all():
            break
    return img


def _arc(url, bb, n, bands=None):
    s, w, nn, e = bb
    server = "ImageServer" in url
    wpx = max(1, round(n * (e - w) / (nn - s)))
    q = {"bbox": f"{w:.7f},{s:.7f},{e:.7f},{nn:.7f}", "bboxSR": 4326, "imageSR": 4326, "size": f"{wpx},{n}", "format": "jpg", "f": "image"}
    if bands:
        q["bandIds"] = bands
    return get(url + ("/exportImage" if server else "/export"), q, check=_is_img)


ONT = "https://ws.geoservices.lrc.gov.on.ca/arcgis5/rest/services/AerialImagery/GEO_Imagery_Data_Service_2023to2027/ImageServer"
QLD = "https://spatial-img.information.qld.gov.au/arcgis/rest/services/Basemaps/LatestStateProgram_AllUsers/ImageServer"
WMS = {
    "nl": (("https://service.pdok.nl/hwh/luchtfotorgb/wms/v1_0", "Actueel_orthoHR"), ("https://service.pdok.nl/hwh/luchtfotocir/wms/v1_0", "Actueel_orthoHRIR")),
    "fr": (("https://data.geopf.fr/wms-r/wms", "ORTHOIMAGERY.ORTHOPHOTOS"), ("https://data.geopf.fr/wms-r/wms", "ORTHOIMAGERY.ORTHOPHOTOS.IRC")),
    "nw": (("https://www.wms.nrw.de/geobasis/wms_nw_dop", "nw_dop_rgb"), ("https://www.wms.nrw.de/geobasis/wms_nw_dop", "nw_dop_cir")),
    "ch": (("https://wms.geo.admin.ch/", "ch.swisstopo.swissimage"), None),
    "be": (("https://geo.api.vlaanderen.be/OMWRGBMRVL/wms", "Ortho"), None),
    "es": (("https://www.ign.es/wms-inspire/pnoa-ma", "OI.OrthoimageCoverage"), None),
    "pl": (("https://mapy.geoportal.gov.pl/wss/service/PZGIK/ORTO/WMS/StandardResolution", "Raster"), None),
    "ee": (("https://kaart.maaamet.ee/wms/fotokaart", "EESTIFOTO"), None),
    "lu": (("https://wmsinspire.geoportail.lu/geoserver/oi/wms", "ortho_2023"), None),
}


def _photo(a, bb, n):
    if a.photo == "naip":
        return _naip(bb, n)
    if a.photo == "qld":
        return np.dstack([_img(_arc(QLD, bb, n), n), np.zeros((n, n, 1), np.uint8)])
    if a.photo == "on":
        return np.dstack([_img(_arc(ONT, bb, n, "0,1,2"), n), _img(_arc(ONT, bb, n, "3,0,1"), n)[..., :1]])
    rgb, cir = WMS[a.photo]
    x = np.zeros((n, n, 3), np.uint8) if a.old else _img(_wms(*rgb, bb, n), n)
    nir = _img(_wms(*cir, bb, n), n)[..., :1] if cir else np.zeros((n, n, 1), np.uint8)
    return np.dstack([x, nir])


def fetch_photo(a):
    out = a.dir / "rgbn.npy"
    if out.exists() or a.photo in ("-", "property", "nsw"):
        return "have"
    img = np.zeros((a.px, a.px, 4), np.uint8)
    k = int(1000 / RES)
    for c, r, bb in a.chunks():
        img[r * k:(r + 1) * k, c * k:(c + 1) * k] = _photo(a, bb, k)
    np.save(out, img)
    return f"photo mean {img[..., :3].mean():.0f} nir {img[..., 3].mean():.0f}"


def _tiff(b):
    import tifffile

    v = tifffile.imread(io.BytesIO(b)).astype(np.float32)
    if v.ndim == 3:
        v = v[..., 0] if v.shape[-1] < v.shape[0] else v[0]
    v[(v < -1000) | (v > 10000)] = np.nan
    return v


def fetch_elev(a):
    out = a.dir / "hag.npy"
    if out.exists() or a.elev in ("-", "property", "nl", "fr"):
        return "have"
    n = int(a.size / 2)
    bb = a.bbox()
    s, w, nn, e = bb
    if a.elev == "ca":
        v = []
        for ident in ("dsm", "dtm"):
            b = get("https://datacube.services.geo.ca/wrapper/ogc/elevation-hrdem-mosaic", {
                "SERVICE": "WCS", "VERSION": "1.1.1", "REQUEST": "GetCoverage", "FORMAT": "image/geotiff", "IDENTIFIER": ident,
                "BOUNDINGBOX": f"{s:.7f},{w:.7f},{nn:.7f},{e:.7f},urn:ogc:def:crs:EPSG::4326", "GRIDBASECRS": "urn:ogc:def:crs:EPSG::4326",
                "GRIDCS": "urn:ogc:def:crs:EPSG::4326", "GRIDTYPE": "urn:ogc:def:method:WCS:1.1:2dSimpleGrid", "GRIDORIGIN": f"{nn:.7f},{w:.7f}",
                "GRIDOFFSETS": f"{-(nn - s) / n:.9f},{(e - w) / n:.9f}"})
            i = b.find(b"II*\x00")
            v.append(np.asarray(Image.fromarray(_tiff(b[i:])).resize((n, n), Image.BILINEAR)))
        nd = v[0] - v[1]
    else:
        nd = np.full((n, n), np.nan, np.float32)
        items = sorted(_stac("3dep-lidar-hag", bb), key=lambda i: i["properties"].get("datetime") or i["properties"].get("end_datetime") or "", reverse=True)
        for it in items:
            if np.isfinite(nd).mean() > 0.97:
                break
            try:
                v = _tiff(get(f"{CROP}/{w:.7f},{s:.7f},{e:.7f},{nn:.7f}/{n}x{n}.tif", {"collection": "3dep-lidar-hag", "item": it["id"], "assets": "data"}, tries=2, check=_tiff))
            except RuntimeError:
                continue
            k = ~np.isfinite(nd) & np.isfinite(v) & (v != -9999)
            nd[k] = v[k]
    if not np.isfinite(nd).any():
        return "none"
    np.save(out, nd.astype(np.float16))
    return f"hag valid {np.isfinite(nd).mean():.0%} p90 {np.nanpercentile(nd, 90):.1f}"



def fetch_buildings(a):
    out = a.dir / "overture.json"
    if out.exists():
        return "have"
    v = overture.buildings(a)
    json.dump(v, open(out, "w"))
    return f"{len(v)} buildings"


def fetch_vectors(a):
    out = a.dir / "osm.json"
    if out.exists():
        return "have"
    v = overture.vectors(a)
    json.dump(v, open(out, "w"), separators=(",", ":"))
    return f"{len(v['elements'])} ways"


STEPS = {"parcels": fetch_parcels, "photo": fetch_photo, "elev": fetch_elev, "buildings": fetch_buildings, "vectors": fetch_vectors}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("steps")
    ap.add_argument("--area")
    ap.add_argument("--split")
    args = ap.parse_args()
    steps = list(STEPS) if args.steps == "all" else args.steps.split(",")
    for a in sorted(areas(args.split, args.area), key=lambda a: a.old):
        if not guard.clear(a.lat, a.lon, a.size / 2):
            print("skipped, near a held-out square:", a.id, flush=True)
            continue
        for st in steps:
            t = time.time()
            try:
                msg = STEPS[st](a)
            except (Exception, SystemExit) as e:
                msg = f"FAILED {type(e).__name__}: {str(e)[:160]}"
            if msg != "have":
                print(f"{a.id:22s} {st:9s} {time.time() - t:5.0f}s {msg}", flush=True)


if __name__ == "__main__":
    main()
