import json
import math
import os
import subprocess
from pathlib import Path
from typing import Any

from sources import PhotoRecord, bbox_for

ROOT = Path(__file__).resolve().parents[2]


def _exe(name: str) -> Path:
    rel = ROOT / "target" / "release" / f"{name}.exe"
    if rel.exists():
        return rel
    return ROOT / "target" / "debug" / f"{name}.exe"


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
    )
    return area_path


def render_site(
    site: dict[str, Any],
    street_photos: list[PhotoRecord],
    aerial_photo: PhotoRecord | None,
    work_dir: Path,
    max_interior_rooms: int = 4,
) -> dict[str, Any]:
    sdir = work_dir / site["id"]
    sdir.mkdir(parents=True, exist_ok=True)
    area_path = ensure_area(site, work_dir)
    mapgen = _exe("mapgen")
    client = _exe("urban_life")

    interiors_json = sdir / "interiors.json"
    if not interiors_json.exists():
        subprocess.run([str(mapgen), "interiors", str(area_path), str(interiors_json)], check=True)
    floorplan_png = sdir / "floorplans.png"
    if not floorplan_png.exists():
        subprocess.run([str(mapgen), "rooms", str(area_path), str(floorplan_png), "--count", "4"], check=False)

    rooms: list[dict[str, Any]] = []
    if interiors_json.exists():
        raw_rooms = json.loads(interiors_json.read_text(encoding="utf-8"))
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

    shots: list[dict[str, Any]] = []
    street_pairs: list[dict[str, Any]] = []
    for p in street_photos:
        assert p.lat is not None and p.lon is not None and p.heading_deg is not None
        x, y = _project_xy(site["lat"], site["lon"], site["size_m"], p.lat, p.lon)
        if not (2.0 <= x <= site["size_m"] - 2.0 and 2.0 <= y <= site["size_m"] - 2.0):
            continue
        out_png = sdir / "street_render" / f"{Path(p.image_path).stem}.png"
        if not out_png.exists():
            shots.append(
                {
                    "out": str(out_png),
                    "x": round(x, 2),
                    "y": round(y, 2),
                    "eye": 1.8,
                    "heading": round(p.heading_deg, 1),
                    "pitch": round(p.pitch_deg, 1),
                    "fov": round(p.fov_deg, 1),
                    "abs_z": False,
                    "hour": 13.0,
                }
            )
        street_pairs.append(
            {
                "id": p.id,
                "path_a": p.image_path,
                "path_b": str(out_png),
                "meta": {
                    "site_id": site["id"],
                    "mode": "street",
                    "split": site["split"],
                    "group": site["region"],
                    "region": site["region"],
                    "form": site["form"],
                    "climate": site["climate"],
                    "source": p.source,
                },
            }
        )

    aerial_pair: dict[str, Any] | None = None
    if aerial_photo is not None:
        out_ov = sdir / "aerial_render.png"
        if not out_ov.exists():
            half = site["size_m"] * 0.5
            eye_h = half / math.tan(math.radians(27.5))
            shots.append(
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
            "meta": {
                "site_id": site["id"],
                "mode": "aerial",
                "split": site["split"],
                "group": site["region"],
                "region": site["region"],
                "form": site["form"],
                "climate": site["climate"],
            },
        }

    interior_singles: list[dict[str, Any]] = []
    for i, r in enumerate(rooms):
        safe_kind = str(r["kind"]).replace(" ", "_")
        out_in = sdir / "interior_render" / f"b{r['building']}_r{r['room']}_{safe_kind}.png"
        if not out_in.exists():
            shots.append(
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
                "meta": {
                    "site_id": site["id"],
                    "mode": "interior",
                    "split": site["split"],
                    "group": site["region"],
                    "region": site["region"],
                    "room_type": r["kind"],
                    "area_m2": r["area_m2"],
                },
            }
        )
    if floorplan_png.exists():
        interior_singles.append(
            {
                "id": f"{site['id']}__floorplans",
                "path": str(floorplan_png),
                "meta": {
                    "site_id": site["id"],
                    "mode": "floorplan",
                    "split": site["split"],
                    "group": site["region"],
                    "region": site["region"],
                    "room_type": "floorplan",
                },
            }
        )

    if shots:
        manifest = sdir / "shots.json"
        manifest.write_text(json.dumps(shots, indent=2), encoding="utf-8")
        s, w, n, e = bbox_for(site["lat"], site["lon"], site["size_m"])
        bbox_str = f"{s:.7f},{w:.7f},{n:.7f},{e:.7f}"
        env = dict(os.environ)
        subprocess.run(
            [
                str(client),
                "--sandbox",
                "--bbox",
                bbox_str,
                "--shot-manifest",
                str(manifest),
                "--capture-size",
                "1024,768",
                "--no-vsync",
                "--quit-after",
                "120",
            ],
            check=True,
            env=env,
        )

    return {
        "site_id": site["id"],
        "street_pairs": [p for p in street_pairs if Path(p["path_b"]).exists()],
        "aerial_pair": aerial_pair if aerial_pair and Path(aerial_pair["path_b"]).exists() else None,
        "interior_singles": [x for x in interior_singles if Path(x["path"]).exists()],
    }
