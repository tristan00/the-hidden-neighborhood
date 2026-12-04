import json
import math
import os
import subprocess
import time
from pathlib import Path
from typing import Any

from sources import PhotoRecord, parse_capture_time

ROOT = Path(__file__).resolve().parents[2]


def _exe(name: str) -> Path:
    rel = ROOT / "target" / "release" / f"{name}.exe"
    if rel.exists():
        return rel
    return ROOT / "target" / "debug" / f"{name}.exe"


def _point_in_poly(x: float, y: float, poly: list[Any]) -> bool:
    n = len(poly)
    if n < 3:
        return False
    inside = False
    j = n - 1
    for i in range(n):
        xi, yi = float(poly[i][0]), float(poly[i][1])
        xj, yj = float(poly[j][0]), float(poly[j][1])
        if ((yi > y) != (yj > y)) and (x < (xj - xi) * (y - yi) / ((yj - yi) or 1e-9) + xi):
            inside = not inside
        j = i
    return inside


def _nearest_on_seg(x: float, y: float, ax: float, ay: float, bx: float, by: float) -> tuple[float, float, float]:
    dx, dy = bx - ax, by - ay
    l2 = dx * dx + dy * dy
    t = 0.0 if l2 < 1e-9 else max(0.0, min(1.0, ((x - ax) * dx + (y - ay) * dy) / l2))
    qx, qy = ax + t * dx, ay + t * dy
    return qx, qy, math.hypot(x - qx, y - qy)


def _load_area_geom(area_path: Path) -> tuple[list[list[Any]], list[list[Any]]]:
    data = json.loads(area_path.read_text(encoding="utf-8"))
    polys: list[list[Any]] = []
    for b in data.get("buildings") or []:
        fp = b.get("footprint") or []
        if len(fp) >= 3:
            polys.append(fp)
    for p in data.get("properties") or []:
        for b in p.get("buildings") or []:
            fp = b.get("footprint") or []
            if len(fp) >= 3:
                polys.append(fp)
    roads: list[list[Any]] = []
    for st in data.get("streets") or []:
        pts = st.get("points") or []
        if len(pts) >= 2:
            roads.append(pts)
    return polys, roads


def _snap_outside_buildings(x: float, y: float, polys: list[list[Any]], roads: list[list[Any]], size_m: float) -> tuple[float, float]:
    def blocked(px: float, py: float) -> bool:
        for poly in polys:
            if _point_in_poly(px, py, poly):
                return True
            n = len(poly)
            for i in range(n):
                _, _, d = _nearest_on_seg(px, py, float(poly[i][0]), float(poly[i][1]), float(poly[(i + 1) % n][0]), float(poly[(i + 1) % n][1]))
                if d < 0.7:
                    return True
        return False

    if not blocked(x, y):
        return x, y
    best: tuple[float, float, float] | None = None
    for pts in roads:
        for i in range(len(pts) - 1):
            qx, qy, d = _nearest_on_seg(x, y, float(pts[i][0]), float(pts[i][1]), float(pts[i + 1][0]), float(pts[i + 1][1]))
            if d <= 12.0 and not blocked(qx, qy) and (best is None or d < best[2]):
                best = (qx, qy, d)
    if best is not None:
        return max(2.0, min(size_m - 2.0, best[0])), max(2.0, min(size_m - 2.0, best[1]))
    return x, y


def _project_xy(lat0: float, lon0: float, size_m: float, lat: float, lon: float) -> tuple[float, float]:
    ky = 6371008.8 * math.pi / 180.0
    kx = ky * math.cos(math.radians(lat0))
    x = size_m * 0.5 + (lon - lon0) * kx
    y = size_m * 0.5 + (lat - lat0) * ky
    return x, y


def ensure_area(site: dict[str, Any], work_dir: Path) -> Path:
    area_path = work_dir / site["id"] / "area.json"
    if area_path.exists() and area_path.stat().st_size > 1000:
        return area_path
    area_path.parent.mkdir(parents=True, exist_ok=True)
    desc = _exe("area_describer")
    subprocess.run(
        [str(desc), str(site["lat"]), str(site["lon"]), str(int(site["size_m"])), str(area_path)],
        check=True,
        timeout=180,
    )
    return area_path


def extract_area_provenance(area_path: Path) -> dict[str, Any]:
    data = json.loads(area_path.read_text(encoding="utf-8"))
    place = data.get("place") or {}
    known = data.get("known") or {}
    attr = str(place.get("attribution") or "")
    attr_lo = attr.lower()
    props = data.get("properties") or []
    blds = list(data.get("buildings") or [])
    for p in props:
        blds.extend(p.get("buildings") or [])
    n_blds = len(blds)
    n_lod2 = sum(1 for b in blds if b.get("roof_faces"))
    n_meas_h = sum(1 for b in blds if (b.get("ridge_m") or b.get("eave_m")) and not b.get("height_modelled"))
    n_obs_wall = sum(1 for b in blds if b.get("wall") and not b.get("wall_modelled"))
    n_obs_roof = sum(1 for b in blds if b.get("roof_material") and not b.get("roof_material_modelled"))
    n_trees = len(data.get("trees") or []) + sum(len((p.get("yard") or {}).get("trees") or []) for p in props)
    n_barriers = len(data.get("barriers") or []) + sum(len((p.get("yard") or {}).get("barriers") or []) for p in props)
    elev = known.get("elevation") or "none"
    demo = data.get("demographics") or {}
    eco = data.get("ecology") or {}
    return {
        "country": place.get("country") or "",
        "region_tag": place.get("region") or "",
        "attribution": attr,
        "elevation_tier": str(elev),
        "has_lidar_cloud": elev in ("cloud", "dense_cloud"),
        "has_raster_dem": elev == "raster",
        "has_lot_lines": bool(known.get("lot_lines")),
        "has_yards": bool(known.get("yards")),
        "has_objects": bool(known.get("objects")),
        "has_trees_seen": bool(known.get("trees")),
        "has_street_surfaces": bool(known.get("street_surfaces")),
        "has_public_trees": bool(known.get("public_trees")),
        "fixtures_known_count": len(known.get("fixtures") or []),
        "has_overture": "overture" in attr_lo,
        "has_bag3d": "bag" in attr_lo or "3dbag" in attr_lo,
        "has_bavaria": "bayern" in attr_lo or "bavaria" in attr_lo or "ldbv" in attr_lo,
        "has_bgt": "bgt" in attr_lo or "pdok" in attr_lo,
        "has_naip": "naip" in attr_lo or "usda" in attr_lo,
        "has_usgs_3dep": "usgs" in attr_lo or "3dep" in attr_lo or "ept" in attr_lo,
        "has_ea_uk": "environment agency" in attr_lo or "defra" in attr_lo or "hmlr" in attr_lo,
        "has_ign_fr": "ign" in attr_lo or "bd topo" in attr_lo,
        "has_fine_imagery": "yard details from" in attr_lo,
        "has_canopy_height": "canopy height" in attr_lo,
        "has_gtfs_transit": "gtfs" in attr_lo or "transit" in attr_lo,
        "has_lod2_roofs": n_lod2 > 0,
        "buildings_count": n_blds,
        "lod2_buildings": n_lod2,
        "measured_height_buildings": n_meas_h,
        "obs_wall_buildings": n_obs_wall,
        "obs_roof_buildings": n_obs_roof,
        "properties_count": len(props),
        "streets_count": len(data.get("streets") or []),
        "trees_count": n_trees,
        "barriers_count": n_barriers,
        "businesses_count": len(data.get("businesses") or []),
        "demographics_observed": bool(demo) and not bool(demo.get("modelled", False)),
        "ecology_observed": bool(eco) and not bool(eco.get("modelled", False)),
    }


def adaptive_size_m(street_photos: list[PhotoRecord], default_size: float = 250.0) -> float:
    pts = [(p.lat, p.lon) for p in street_photos if p.lat is not None and p.lon is not None]
    if len(pts) < 2:
        return default_size
    lat0 = sum(a for a, _ in pts) / len(pts)
    ky = 6371008.8 * math.pi / 180.0
    kx = ky * math.cos(math.radians(lat0))
    span = max(math.hypot((a - c) * ky, (b - d) * kx) for a, b in pts for c, d in pts)
    raw = max(200.0, min(350.0, span + 180.0))
    return float(int(round(raw / 50.0)) * 50)


def render_site(
    site: dict[str, Any],
    street_photos: list[PhotoRecord],
    aerial_photo: PhotoRecord | None,
    work_dir: Path,
    max_interior_rooms: int = 2,
) -> dict[str, Any]:
    sdir = work_dir / site["id"]
    sdir.mkdir(parents=True, exist_ok=True)
    timing: dict[str, float] = {}
    t0 = time.perf_counter()
    area_path = ensure_area(site, work_dir)
    timing["area_describer_s"] = round(time.perf_counter() - t0, 3)
    prov = extract_area_provenance(area_path)
    (sdir / "provenance.json").write_text(json.dumps(prov, indent=2), encoding="utf-8")

    mapgen = _exe("mapgen")
    client = _exe("urban_life")

    interiors_json = sdir / "interiors.json"
    coherence_json = sdir / "coherence.json"
    floorplan_png = sdir / "floorplans.png"
    interiors_err = ""
    t0 = time.perf_counter()
    if max_interior_rooms > 0 and (not interiors_json.exists() or not coherence_json.exists()):
        r = subprocess.run([str(mapgen), "coherence", str(area_path), str(sdir)], capture_output=True, text=True, timeout=120)
        if r.returncode != 0:
            interiors_err = (r.stderr or r.stdout or f"exit {r.returncode}").strip()[:300]
            interiors_json.unlink(missing_ok=True)
            coherence_json.unlink(missing_ok=True)
    timing["mapgen_s"] = round(time.perf_counter() - t0, 3)

    coherence_data: dict[str, Any] = json.loads(coherence_json.read_text(encoding="utf-8")) if coherence_json.exists() else {}
    raw_rooms: list[dict[str, Any]] = json.loads(interiors_json.read_text(encoding="utf-8")) if interiors_json.exists() else []
    rooms: list[dict[str, Any]] = []
    if max_interior_rooms > 0 and raw_rooms:
        priority = {"living room": 0, "kitchen": 1, "bedroom": 2, "bathroom": 3, "dining room": 4, "hallway": 5}
        ordered = sorted(
            [r for r in raw_rooms if float(r.get("area_m2", 0.0)) >= 6.0],
            key=lambda x: (priority.get(str(x.get("kind", "")).lower(), 9), -float(x.get("area_m2", 0.0))),
        )
        seen_kinds: set[str] = set()
        for r in ordered:
            k = str(r.get("kind", "")).lower()
            if k not in seen_kinds:
                rooms.append(r)
                seen_kinds.add(k)
            if len(rooms) >= max_interior_rooms:
                break
        if len(rooms) < max_interior_rooms:
            for r in ordered:
                if r not in rooms:
                    rooms.append(r)
                if len(rooms) >= max_interior_rooms:
                    break

    base_meta = {
        "site_id": site["id"],
        "split": site["split"],
        "group": site.get("place_type") or site["region"],
        "region": site["region"],
        "country": site.get("country") or prov.get("country") or "",
        "place_type": site.get("place_type") or site.get("form") or "",
        "form": site.get("form", ""),
        "climate": site.get("climate", ""),
        "provenance": prov,
    }

    bld_polys, road_lines = _load_area_geom(area_path)
    shots_by_doy: dict[int | None, list[dict[str, Any]]] = {}
    street_pairs: list[dict[str, Any]] = []
    for p in street_photos:
        assert p.lat is not None and p.lon is not None and p.heading_deg is not None
        x, y = _project_xy(site["lat"], site["lon"], site["size_m"], p.lat, p.lon)
        if not (2.0 <= x <= site["size_m"] - 2.0 and 2.0 <= y <= site["size_m"] - 2.0):
            continue
        x, y = _snap_outside_buildings(x, y, bld_polys, road_lines, float(site["size_m"]))
        doy, local_h = parse_capture_time(p.captured_at, p.lon)
        doy_bucket = min(365, ((doy - 1) // 20) * 20 + 10) if doy is not None else None
        hour = local_h if local_h is not None else 13.0
        out_png = sdir / "street_render" / f"{Path(p.image_path).stem}.png"
        if not out_png.exists():
            shots_by_doy.setdefault(doy_bucket, []).append(
                {
                    "out": str(out_png),
                    "x": round(x, 2),
                    "y": round(y, 2),
                    "eye": 1.8,
                    "heading": round(p.heading_deg, 1),
                    "pitch": round(p.pitch_deg, 1),
                    "fov": round(p.fov_deg, 1),
                    "abs_z": False,
                    "hour": hour,
                }
            )
        street_pairs.append(
            {
                "id": p.id,
                "path_a": p.image_path,
                "path_b": str(out_png),
                "meta": {
                    **base_meta,
                    "mode": "street",
                    "source": p.source,
                    "yaw_offset": p.meta.get("yaw_offset", 0.0),
                    "day_of_year": doy,
                    "local_hour": hour,
                },
            }
        )

    aerial_pair: dict[str, Any] | None = None
    if aerial_photo is not None:
        out_ov = sdir / "aerial_render.png"
        if not out_ov.exists():
            half = site["size_m"] * 0.5
            eye_h = half / math.tan(math.radians(27.5))
            shots_by_doy.setdefault(None, []).append(
                {
                    "out": str(out_ov),
                    "x": round(half, 2),
                    "y": round(half, 2),
                    "eye": round(eye_h, 2),
                    "heading": 0.0,
                    "pitch": 90.0,
                    "fov": 55.0,
                    "abs_z": False,
                    "hour": 12.5,
                }
            )
        aerial_pair = {
            "id": aerial_photo.id,
            "path_a": aerial_photo.image_path,
            "path_b": str(out_ov),
            "meta": {**base_meta, "mode": "aerial"},
        }

    interior_singles: list[dict[str, Any]] = []
    for i, r in enumerate(rooms):
        safe_kind = str(r["kind"]).replace(" ", "_")
        out_in = sdir / "interior_render" / f"b{r['building']}_r{r['room']}_{safe_kind}.png"
        if not out_in.exists():
            shots_by_doy.setdefault(None, []).append(
                {
                    "out": str(out_in),
                    "x": float(r["x"]),
                    "y": float(r["y"]),
                    "eye": float(r["z"]),
                    "heading": float(r["heading"]),
                    "pitch": 5.0,
                    "fov": 72.0,
                    "abs_z": True,
                    "hour": 13.0,
                }
            )
        interior_singles.append(
            {
                "id": f"{site['id']}__int_{i}_{r['kind']}",
                "path": str(out_in),
                "meta": {**base_meta, "mode": "interior", "room_type": r["kind"], "area_m2": r["area_m2"]},
            }
        )
    if max_interior_rooms > 0 and floorplan_png.exists():
        interior_singles.append(
            {
                "id": f"{site['id']}__floorplans",
                "path": str(floorplan_png),
                "meta": {**base_meta, "mode": "floorplan", "room_type": "floorplan"},
            }
        )

    coherence_bundles: list[dict[str, Any]] = []
    for hero in (coherence_data.get("heroes") or [])[:1]:
        bi = int(hero["building"])
        plan_png = sdir / f"building_{bi}_plan.png"
        ext_png = sdir / "coherence" / f"b{bi}_exterior.png"
        ec = hero.get("ext_cam") or {}
        if not ext_png.exists() and ec:
            shots_by_doy.setdefault(None, []).append(
                {
                    "out": str(ext_png),
                    "x": float(ec["x"]),
                    "y": float(ec["y"]),
                    "eye": float(ec.get("eye", 1.7)),
                    "heading": float(ec["heading"]),
                    "pitch": float(ec.get("pitch", -5.0)),
                    "fov": 65.0,
                    "abs_z": False,
                    "hour": 13.0,
                }
            )
        b_rooms = sorted(
            [r for r in raw_rooms if int(r["building"]) == bi and float(r.get("area_m2", 0.0)) >= 6.0],
            key=lambda x: -float(x.get("area_m2", 0.0)),
        )[:2]
        room_pngs: list[Path] = []
        for rm in b_rooms:
            safe_k = str(rm["kind"]).replace(" ", "_")
            rp = sdir / "interior_render" / f"b{rm['building']}_r{rm['room']}_{safe_k}.png"
            if not rp.exists() and not any(s["out"] == str(rp) for bs in shots_by_doy.values() for s in bs):
                shots_by_doy.setdefault(None, []).append(
                    {
                        "out": str(rp),
                        "x": float(rm["x"]),
                        "y": float(rm["y"]),
                        "eye": float(rm["z"]),
                        "heading": float(rm["heading"]),
                        "pitch": 5.0,
                        "fov": 72.0,
                        "abs_z": True,
                        "hour": 13.0,
                    }
                )
            room_pngs.append(rp)
        if plan_png.exists() and room_pngs:
            coherence_bundles.append(
                {
                    "id": f"{site['id']}__coh_b{bi}",
                    "paths": [str(ext_png), str(plan_png)] + [str(p) for p in room_pngs],
                    "meta": {**base_meta, "mode": "coherence", "building": bi, "hero_audit": hero},
                }
            )

    env = dict(os.environ)
    t0 = time.perf_counter()
    total_shots = sum(len(v) for v in shots_by_doy.values())
    for bi, (doy_bucket, batch_shots) in enumerate(shots_by_doy.items()):
        if not batch_shots:
            continue
        manifest = sdir / (f"shots_d{doy_bucket}.json" if doy_bucket is not None else f"shots_{bi}.json")
        manifest.write_text(json.dumps(batch_shots, indent=2), encoding="utf-8")
        cmd = [
            str(client),
            "--sandbox",
            "--map",
            str(area_path),
            "--shot-manifest",
            str(manifest),
            "--capture-size",
            "1024,768",
            "--no-vsync",
            "--quit-after",
            "120",
        ]
        if doy_bucket is not None:
            cmd.extend(["--day-of-year", str(doy_bucket)])
        subprocess.run(cmd, check=True, env=env, timeout=180)
    timing["urban_life_s"] = round(time.perf_counter() - t0, 3)
    timing["shots_rendered"] = total_shots

    prov["interiors_error"] = interiors_err
    prov["coherence_audit"] = {k: v for k, v in coherence_data.items() if k != "heroes"}
    (sdir / "provenance.json").write_text(json.dumps(prov, indent=2), encoding="utf-8")

    return {
        "site_id": site["id"],
        "provenance": prov,
        "timing": timing,
        "street_pairs": [p for p in street_pairs if Path(p["path_b"]).exists()],
        "aerial_pair": aerial_pair if aerial_pair and Path(aerial_pair["path_b"]).exists() else None,
        "interior_singles": [x for x in interior_singles if Path(x["path"]).exists()],
        "coherence_bundles": [b for b in coherence_bundles if all(Path(p).exists() for p in b["paths"])],
    }
