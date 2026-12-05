import csv
import json
import math
import os
import sys
from dataclasses import asdict, dataclass, field
from pathlib import Path
from typing import Any

import cv2
import numpy as np
import requests

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
import holdout_guard


@dataclass
class PhotoRecord:
    id: str
    site_id: str
    mode: str
    split: str
    region: str
    lat: float | None = None
    lon: float | None = None
    heading_deg: float | None = None
    pitch_deg: float = 0.0
    fov_deg: float = 55.0
    captured_at: str = ""
    room_type: str = ""
    image_path: str = ""
    source: str = ""
    meta: dict[str, Any] = field(default_factory=dict)

    def to_dict(self) -> dict[str, Any]:
        return asdict(self)


def bbox_for(lat: float, lon: float, size_m: float) -> tuple[float, float, float, float]:
    ky = 6371008.8 * math.pi / 180.0
    kx = ky * math.cos(math.radians(lat))
    dlat = (size_m * 0.5) / ky
    dlon = (size_m * 0.5) / kx
    return (lat - dlat, lon - dlon, lat + dlat, lon + dlon)


def _static_blocked() -> list[tuple[float, float, str]]:
    return [x for x in holdout_guard.FORBIDDEN if not x[2].startswith("area_")] + holdout_guard.EVAL_SITES


def _quality_ok(path: Path) -> bool:
    img = cv2.imread(str(path))
    if img is None or min(img.shape[:2]) < 240:
        return False
    gray = cv2.cvtColor(img, cv2.COLOR_BGR2GRAY)
    mean_lum = float(gray.mean())
    sharp = float(cv2.Laplacian(gray, cv2.CV_64F).var())
    return 30.0 <= mean_lum <= 235.0 and sharp >= 35.0


def _equirect_to_perspective(
    img: np.ndarray,
    hfov_deg: float = 75.0,
    yaw_offset_deg: float = 0.0,
    pitch_offset_deg: float = 0.0,
    out_w: int = 1024,
    out_h: int = 768,
) -> np.ndarray:
    h_in, w_in = img.shape[:2]
    f = 0.5 * out_w / math.tan(math.radians(hfov_deg * 0.5))
    xs = (np.arange(out_w, dtype=np.float32) - out_w * 0.5) / f
    ys = (out_h * 0.5 - np.arange(out_h, dtype=np.float32)) / f
    xv, yv = np.meshgrid(xs, ys)
    zv = np.ones_like(xv)
    if pitch_offset_deg != 0.0:
        cp = math.cos(math.radians(pitch_offset_deg))
        sp = math.sin(math.radians(pitch_offset_deg))
        yv, zv = yv * cp + zv * sp, -yv * sp + zv * cp
    lon = np.arctan2(xv, zv) + math.radians(yaw_offset_deg)
    lat = np.arctan2(yv, np.hypot(xv, zv))
    map_x = (((lon / (2.0 * math.pi) + 0.5) % 1.0) * w_in).astype(np.float32)
    map_y = (np.clip(0.5 - lat / math.pi, 0.0, 1.0) * (h_in - 1)).astype(np.float32)
    return cv2.remap(img, map_x, map_y, interpolation=cv2.INTER_LINEAR, borderMode=cv2.BORDER_WRAP)


def _vfov_from_hfov(hfov_deg: float, w: int, h: int) -> float:
    aspect = max(w, 1) / max(h, 1)
    vfov = 2.0 * math.degrees(math.atan(math.tan(math.radians(hfov_deg * 0.5)) / aspect))
    return float(min(max(vfov, 25.0), 95.0))


def _download(url: str, dst: Path, timeout: int = 30) -> bool:
    if dst.exists() and dst.stat().st_size > 2048:
        return True
    dst.parent.mkdir(parents=True, exist_ok=True)
    try:
        r = requests.get(url, timeout=timeout, headers={"User-Agent": "hidden-neighborhood-visual-eval/0.2"})
        if r.status_code != 200 or len(r.content) < 2048:
            return False
        dst.write_bytes(r.content)
        return True
    except Exception:
        return False


def _search_panoramax(s: float, w: float, n: float, e: float, limit: int = 60) -> list[dict[str, Any]]:
    out: list[dict[str, Any]] = []
    try:
        r = requests.get(
            "https://api.panoramax.xyz/api/search",
            params={"bbox": f"{w:.6f},{s:.6f},{e:.6f},{n:.6f}", "limit": limit},
            timeout=20,
        )
        if not r.ok:
            return out
        for feat in r.json().get("features", []):
            props = feat.get("properties") or {}
            io = props.get("pers:interior_orientation") or {}
            fov_raw = float(io.get("field_of_view") or 72.0)
            is_pano = fov_raw >= 180.0
            geom = (feat.get("geometry") or {}).get("coordinates")
            ang = props.get("view:azimuth")
            assets = feat.get("assets") or {}
            url = (assets.get("sd") or assets.get("hd") or {}).get("href")
            if geom and ang is not None and url:
                out.append(
                    {
                        "pid": str(feat.get("id", len(out)))[:16],
                        "lat": float(geom[1]),
                        "lon": float(geom[0]),
                        "heading": float(ang) % 360.0,
                        "url": url,
                        "captured": str(props.get("datetime", "")),
                        "src": "panoramax",
                        "hfov_deg": 75.0 if is_pano else max(45.0, min(fov_raw, 110.0)),
                        "is_pano": is_pano,
                    }
                )
    except Exception:
        pass
    return out


def _search_kartaview(lat: float, lon: float, radius_m: int = 450, limit: int = 60) -> list[dict[str, Any]]:
    out: list[dict[str, Any]] = []
    try:
        r = requests.get(
            "https://api.kartaview.org/2.0/photo/",
            params={"lat": round(lat, 6), "lng": round(lon, 6), "radius": min(max(radius_m, 50), 500), "itemsPerPage": limit},
            timeout=20,
        )
        if not r.ok:
            return out
        rows = (r.json().get("result") or {}).get("data") or []
        for row in rows:
            if row.get("visibility") not in (None, "public"):
                continue
            lat_v = row.get("matchLat") or row.get("lat")
            lon_v = row.get("matchLng") or row.get("lng")
            url = row.get("imageProcUrl") or row.get("imageLthUrl")
            h_raw = row.get("heading")
            hdr_raw = row.get("headers")
            try:
                lat_f = float(lat_v)
                lon_f = float(lon_v)
                h_f = float(h_raw) if h_raw not in (None, "", "0", 0) else float(hdr_raw)
            except (TypeError, ValueError):
                continue
            if not url or not math.isfinite(h_f):
                continue
            proj = str(row.get("projection") or "").upper()
            is_pano = proj == "SPHERE"
            fov_v = float(row.get("fieldOfView") or 0.0)
            hfov = 75.0 if is_pano else (fov_v if 45.0 <= fov_v <= 110.0 else 72.0)
            out.append(
                {
                    "pid": str(row.get("id", len(out))),
                    "lat": lat_f,
                    "lon": lon_f,
                    "heading": h_f % 360.0,
                    "url": str(url),
                    "captured": str(row.get("shotDate", "")),
                    "src": "kartaview",
                    "hfov_deg": hfov,
                    "is_pano": is_pano,
                }
            )
    except Exception:
        pass
    return out


def _pick_cluster_center(
    cands: list[dict[str, Any]],
    blocked: list[tuple[float, float, str]],
    size_m: float = 250.0,
) -> tuple[float, float] | None:
    valid = [
        c
        for c in cands
        if all(holdout_guard.haversine_km(c["lat"], c["lon"], fl, fn) >= 10.0 for fl, fn, _ in blocked)
    ]
    if not valid:
        return None
    half = size_m * 0.42
    best_score = -1.0
    best_pt: tuple[float, float] | None = None
    for c in valid:
        lat0, lon0 = c["lat"], c["lon"]
        ky = 111320.0
        kx = ky * math.cos(math.radians(lat0))
        near = [
            o
            for o in valid
            if abs((o["lat"] - lat0) * ky) <= half and abs((o["lon"] - lon0) * kx) <= half
        ]
        headings = {int(o["heading"] // 45) for o in near}
        panos = sum(1 for o in near if o["is_pano"])
        score = len(near) + 1.5 * len(headings) + 3.5 * panos
        if score > best_score:
            best_score = score
            lat_c = sum(o["lat"] for o in near) / len(near)
            lon_c = sum(o["lon"] for o in near) / len(near)
            best_pt = (round(lat_c, 6), round(lon_c, 6))
    return best_pt


def snap_site_to_street(site: dict[str, Any], radius_deg: float = 0.015) -> dict[str, Any]:
    lat0, lon0 = float(site["lat"]), float(site["lon"])
    blocked = _static_blocked()
    cands = _search_panoramax(lat0 - radius_deg, lon0 - radius_deg, lat0 + radius_deg, lon0 + radius_deg, limit=80)
    if len(cands) < 6:
        cands.extend(_search_kartaview(lat0, lon0, radius_m=500, limit=60))
        if len(cands) < 4:
            for dlat, dlon in ((0.004, 0.0), (-0.004, 0.0), (0.0, 0.005), (0.0, -0.005)):
                cands.extend(_search_kartaview(lat0 + dlat, lon0 + dlon, radius_m=450, limit=30))
                if len(cands) >= 12:
                    break
    pt = _pick_cluster_center(cands, blocked, size_m=float(site.get("size_m", 250.0)))
    if pt is not None:
        snapped = dict(site)
        snapped["lat"], snapped["lon"] = pt
        return snapped
    return site


def parse_capture_time(captured: str, lon: float) -> tuple[int | None, float | None]:
    s = str(captured or "").strip()
    if not s:
        return None, None
    from datetime import datetime, timezone

    dt: datetime | None = None
    if s.isdigit():
        val = int(s)
        if val > 10_000_000_000:
            val /= 1000.0
        dt = datetime.fromtimestamp(val, tz=timezone.utc)
    else:
        for fmt in ("%Y-%m-%dT%H:%M:%S%z", "%Y-%m-%dT%H:%M:%S.%f%z", "%Y-%m-%dT%H:%M:%S", "%Y-%m-%d %H:%M:%S", "%Y-%m-%d"):
            try:
                norm = s.replace("Z", "+00:00") if s.endswith("Z") else s
                dt = datetime.strptime(norm, fmt)
                break
            except ValueError:
                continue
    if dt is None:
        return None, None
    doy = int(dt.timetuple().tm_yday)
    if dt.hour == 0 and dt.minute == 0 and dt.second == 0 and len(s) <= 10:
        return doy, None
    if dt.tzinfo is not None:
        utc = dt.astimezone(timezone.utc)
        local_h = (utc.hour + utc.minute / 60.0 + lon / 15.0) % 24.0
    else:
        local_h = dt.hour + dt.minute / 60.0
    if not (6.5 <= local_h <= 19.5):
        local_h = None
    return doy, round(local_h, 2) if local_h is not None else None


def _ang_diff(a: float, b: float) -> float:
    d = abs((a - b) % 360.0)
    return min(d, 360.0 - d)


def fetch_street_photos(
    site: dict[str, Any],
    out_dir: Path,
    max_photos: int = 4,
    vary_angles: bool = True,
) -> list[PhotoRecord]:
    s, w, n, e = bbox_for(site["lat"], site["lon"], site["size_m"] * 0.82)
    out: list[PhotoRecord] = []
    seen_poses: list[tuple[float, float, float, float]] = []

    def accept_pose(
        pid: str,
        lat: float,
        lon: float,
        heading: float,
        url: str,
        captured: str,
        src: str,
        hfov_deg: float = 72.0,
        is_pano: bool = False,
        yaw_offset: float = 0.0,
        pitch_up_deg: float = 0.0,
    ) -> bool:
        if len(out) >= max_photos:
            return False
        final_heading = (float(heading) + yaw_offset) % 360.0
        for a, b, h0, pu0 in seen_poses:
            dist_m = math.hypot((lat - a) * 111320, (lon - b) * 111320 * math.cos(math.radians(lat)))
            if dist_m < 14.0 and _ang_diff(final_heading, h0) < 35.0 and abs(pitch_up_deg - pu0) < 8.0:
                return False
        suffix = ("" if yaw_offset == 0.0 else f"_y{int(yaw_offset)}") + ("" if pitch_up_deg == 0.0 else f"_p{int(pitch_up_deg)}")
        raw_dst = out_dir / site["id"] / "street_real" / f"{src}_{pid}_raw.jpg" if is_pano else out_dir / site["id"] / "street_real" / f"{src}_{pid}.jpg"
        dst = out_dir / site["id"] / "street_real" / f"{src}_{pid}{suffix}.jpg"
        if not dst.exists():
            if not _download(url, raw_dst):
                raw_dst.unlink(missing_ok=True)
                return False
            if is_pano:
                raw = cv2.imread(str(raw_dst))
                if raw is None or raw.shape[1] < 800:
                    raw_dst.unlink(missing_ok=True)
                    return False
                crop = _equirect_to_perspective(raw, hfov_deg=75.0, yaw_offset_deg=yaw_offset, pitch_offset_deg=pitch_up_deg, out_w=1024, out_h=768)
                cv2.imwrite(str(dst), crop, [int(cv2.IMWRITE_JPEG_QUALITY), 92])
                hfov_deg = 75.0
        if not _quality_ok(dst):
            dst.unlink(missing_ok=True)
            return False
        im = cv2.imread(str(dst))
        h_px, w_px = im.shape[:2]
        vfov = _vfov_from_hfov(hfov_deg, w_px, h_px)
        seen_poses.append((lat, lon, final_heading, pitch_up_deg))
        meta = {
            "form": site.get("form", ""),
            "climate": site.get("climate", ""),
            "place_type": site.get("place_type", site.get("form", "")),
            "country_hint": site.get("country", ""),
            "yaw_offset": yaw_offset,
            "pitch_up_deg": pitch_up_deg,
            "is_pano": is_pano,
        }
        out.append(
            PhotoRecord(
                id=f"{site['id']}__{src}_{pid}{suffix}",
                site_id=site["id"],
                mode="street",
                split=site["split"],
                region=site["region"],
                lat=lat,
                lon=lon,
                heading_deg=round(final_heading, 1),
                pitch_deg=round(-pitch_up_deg, 1),
                fov_deg=round(vfov, 1),
                captured_at=captured,
                image_path=str(dst),
                source=src,
                meta=meta,
            )
        )
        return True

    cands: list[dict[str, Any]] = []
    tok = os.environ.get("MAPILLARY_TOKEN", "").strip()
    if tok:
        try:
            r = requests.get(
                "https://graph.mapillary.com/images",
                params={
                    "access_token": tok,
                    "bbox": f"{w:.6f},{s:.6f},{e:.6f},{n:.6f}",
                    "fields": "id,computed_geometry,computed_compass_angle,thumb_1024_url,captured_at,is_pano",
                    "limit": 40,
                },
                timeout=20,
            )
            if r.ok:
                for row in r.json().get("data", []):
                    geom = (row.get("computed_geometry") or {}).get("coordinates")
                    ang = row.get("computed_compass_angle")
                    url = row.get("thumb_1024_url")
                    if geom and ang is not None and url:
                        cands.append(
                            {
                                "pid": str(row["id"]),
                                "lat": float(geom[1]),
                                "lon": float(geom[0]),
                                "heading": float(ang) % 360.0,
                                "url": url,
                                "captured": str(row.get("captured_at", "")),
                                "src": "mapillary",
                                "hfov_deg": 75.0 if row.get("is_pano") else 72.0,
                                "is_pano": bool(row.get("is_pano")),
                            }
                        )
        except Exception:
            pass

    cands.extend(_search_panoramax(s, w, n, e, limit=50))
    if len(cands) < max_photos * 2:
        kv = _search_kartaview(site["lat"], site["lon"], radius_m=int(site["size_m"] * 0.45), limit=60)
        for row in kv:
            if s <= row["lat"] <= n and w <= row["lon"] <= e:
                cands.append(row)

    cands.sort(key=lambda c: (0 if c["is_pano"] else 1, 0 if c["src"] == "panoramax" else 1))
    has_pano = any(c["is_pano"] for c in cands)
    reserve_oblique = min(4, max(3, max_photos - 2)) if (vary_angles and has_pano and max_photos >= 4) else (max_photos - 1 if (vary_angles and has_pano and max_photos > 1) else 0)
    forward_cap = max(1, max_photos - reserve_oblique)
    used_panos: list[dict[str, Any]] = []
    for c in cands:
        if len(out) >= forward_cap:
            break
        if accept_pose(c["pid"], c["lat"], c["lon"], c["heading"], c["url"], c["captured"], c["src"], c["hfov_deg"], c["is_pano"], 0.0):
            if c["is_pano"]:
                used_panos.append(c)

    if vary_angles and len(out) < max_photos:
        pano_pool = used_panos + [c for c in cands if c["is_pano"] and c not in used_panos]
        oblique_specs = [(55.0, 0.0), (-55.0, 0.0), (90.0, 0.0), (-90.0, 0.0), (65.0, 12.0), (-65.0, 12.0)]
        for k, (yaw, pu) in enumerate(oblique_specs):
            if len(out) >= max_photos or not pano_pool:
                break
            c = pano_pool[k % len(pano_pool)]
            accept_pose(c["pid"], c["lat"], c["lon"], c["heading"], c["url"], c["captured"], c["src"], c["hfov_deg"], True, yaw, pu)
        for yaw, pu in oblique_specs:
            for c in pano_pool:
                if len(out) >= max_photos:
                    break
                accept_pose(c["pid"], c["lat"], c["lon"], c["heading"], c["url"], c["captured"], c["src"], c["hfov_deg"], True, yaw, pu)

    for c in cands:
        if len(out) >= max_photos:
            break
        accept_pose(c["pid"], c["lat"], c["lon"], c["heading"], c["url"], c["captured"], c["src"], c["hfov_deg"], c["is_pano"], 0.0)

    for p in (out_dir / site["id"] / "street_real").glob("*_raw.jpg") if (out_dir / site["id"] / "street_real").exists() else []:
        p.unlink(missing_ok=True)
    return out


def fetch_aerial_photo(site: dict[str, Any], out_dir: Path, px: int = 1024) -> PhotoRecord | None:
    s, w, n, e = bbox_for(site["lat"], site["lon"], site["size_m"])
    dst = out_dir / site["id"] / "aerial_real.jpg"
    url = (
        "https://services.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/export"
        f"?bbox={w:.7f},{s:.7f},{e:.7f},{n:.7f}&bboxSR=4326&imageSR=4326&size={px},{px}&format=jpg&f=image"
    )
    if not _download(url, dst, timeout=45):
        return None
    return PhotoRecord(
        id=f"{site['id']}__aerial",
        site_id=site["id"],
        mode="aerial",
        split=site["split"],
        region=site["region"],
        lat=site["lat"],
        lon=site["lon"],
        image_path=str(dst),
        source="esri_world_imagery",
        meta={
            "form": site.get("form", ""),
            "climate": site.get("climate", ""),
            "place_type": site.get("place_type", site.get("form", "")),
            "country_hint": site.get("country", ""),
            "size_m": site["size_m"],
        },
    )


def load_interior_dataset(root: str | Path, split: str = "discovery", limit: int = 200) -> list[PhotoRecord]:
    base = Path(root)
    out: list[PhotoRecord] = []
    if not base.exists():
        return out
    exts = {".jpg", ".jpeg", ".png", ".webp"}
    for p in sorted(base.rglob("*")):
        if p.suffix.lower() not in exts:
            continue
        room = p.parent.name.lower()
        out.append(
            PhotoRecord(
                id=f"ref_interior__{room}__{p.stem}",
                site_id="open_interior",
                mode="interior_ref",
                split=split,
                region="global_ref",
                room_type=room,
                image_path=str(p),
                source=base.name,
            )
        )
        if len(out) >= limit:
            break
    return out


def load_realestate_dataset(manifest_path: str | Path, split: str = "discovery", limit: int = 500) -> list[PhotoRecord]:
    p = Path(manifest_path)
    if not p.exists():
        return []
    rows: list[dict[str, Any]] = []
    if p.suffix.lower() == ".jsonl":
        rows = [json.loads(l) for l in p.read_text(encoding="utf-8").splitlines() if l.strip()]
    elif p.suffix.lower() == ".json":
        rows = json.loads(p.read_text(encoding="utf-8"))
    elif p.suffix.lower() == ".csv":
        with open(p, encoding="utf-8", newline="") as f:
            rows = list(csv.DictReader(f))
    out: list[PhotoRecord] = []
    for i, r in enumerate(rows[:limit]):
        img = r.get("image_path") or r.get("path") or ""
        if not img or not Path(img).exists():
            continue
        out.append(
            PhotoRecord(
                id=str(r.get("id", f"re_{i}")),
                site_id=str(r.get("listing_id", r.get("site_id", f"listing_{i}"))),
                mode=str(r.get("mode", "realestate")),
                split=str(r.get("split", split)),
                region=str(r.get("region", "realestate")),
                lat=float(r["lat"]) if r.get("lat") not in (None, "") else None,
                lon=float(r["lon"]) if r.get("lon") not in (None, "") else None,
                room_type=str(r.get("room_type", "")),
                image_path=str(img),
                source=str(r.get("source", p.stem)),
                meta={k: v for k, v in r.items() if k not in ("image_path", "path")},
            )
        )
    return out
