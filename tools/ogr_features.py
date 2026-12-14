"""Features of any file GDAL reads (GeoPackage, shapefile, GML, FlatGeobuf), local or remote, over a
lon/lat box: `python ogr_features.py '<json>' <out.json>` with {"path", "layer", "box": [w, s, e, n]}.

A remote file is read through GDAL's virtual file systems (/vsicurl/ by HTTP range, /vsizip/ for a
member of a zip), so a national GeoPackage costs only the pages its spatial index points to. The box
is carried into the file's own coordinate system (corners and edge midpoints), the features whose
bounds meet it are read, and each is written back in lon/lat (EPSG:4326) as GeoJSON."""
import json
import sys

import fiona
from fiona.transform import transform, transform_geom

# corners and edge midpoints of the box, so a box carried into a projected system keeps its extent
STEPS = (0.0, 0.5, 1.0)


def main(arg, out):
    a = json.loads(arg)
    w, s, e, n = a["box"]
    feats = []
    with fiona.open(a["path"], layer=a.get("layer") or None) as src:
        crs = src.crs_wkt or "EPSG:4326"
        xs = [w + (e - w) * t for t in STEPS for _ in STEPS]
        ys = [s + (n - s) * u for _ in STEPS for u in STEPS]
        X, Y = transform("EPSG:4326", crs, xs, ys)
        for f in src.filter(bbox=(min(X), min(Y), max(X), max(Y))):
            if f.geometry is None:
                continue
            g = transform_geom(crs, "EPSG:4326", f.geometry)
            feats.append({"type": "Feature", "id": f.id, "geometry": dict(g), "properties": dict(f.properties)})
    with open(out, "w", encoding="utf-8") as fh:
        json.dump(feats, fh, default=str)
    print(len(feats))


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
