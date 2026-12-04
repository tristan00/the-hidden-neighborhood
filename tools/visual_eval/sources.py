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


def _quality_ok(path: Path) -> bool:
    img = cv2.imread(str(path))
    if img is None or min(img.shape[:2]) < 240:
        return False
    gray = cv2.cvtColor(img, cv2.COLOR_BGR2GRAY)
    mean_lum = float(gray.mean())
    sharp = float(cv2.Laplacian(gray, cv2.CV_64F).var())
    return 30.0 <= mean_lum <= 235.0 and sharp >= 35.0


def _equirect_to_perspective(img: np.ndarray, hfov_deg: float = 75.0, out_w: int = 1024, out_h: int = 768) -> np.ndarray:
    h_in, w_in = img.shape[:2]
    f = 0.5 * out_w / math.tan(math.radians(hfov_deg * 0.5))
    xs = (np.arange(out_w, dtype=np.float32) - out_w * 0.5) / f
    ys = (out_h * 0.5 - np.arange(out_h, dtype=np.float32)) / f
    xv, yv = np.meshgrid(xs, ys)
    zv = np.ones_like(xv)
    lon = np.arctan2(xv, zv)
    lat = np.arctan2(yv, np.hypot(xv, zv))
    map_x = ((lon / (2.0 * math.pi) + 0.5) * w_in).astype(np.float32)
    map_y = ((0.5 - lat / math.pi) * h_in).astype(np.float32)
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
        r = requests.get(url, timeout=timeout, headers={"User-Agent": "urban-life-visual-eval/0.1"})
        if r.status_code != 200 or len(r.content) < 2048:
            return False
        dst.write_bytes(r.content)
        return True
    except Exception:
        return False


def snap_site_to_street(site: dict[str, Any], radius_deg: float = 0.04) -> dict[str, Any]:
    lat0, lon0 = site["lat"], site["lon"]
    blocked = holdout_guard.FORBIDDEN + holdout_guard.EVAL_SITES
    try:
        r = requests.get(
            "https://api.panoramax.xyz/api/search",
            params={"bbox": f"{lon0 - radius_deg:.5f},{lat0 - radius_deg:.5f},{lon0 + radius_deg:.5f},{lat0 + radius_deg:.5f}", "limit": 15},
            timeout=15,
        )
        if not r.ok:
            return site
        for feat in r.json().get("features", []):
            geom = (feat.get("geometry") or {}).get("coordinates")
            props = feat.get("properties") or {}
            if not geom or props.get("view:azimuth") is None:
                continue
            lat, lon = float(geom[1]), float(geom[0])
            if all(holdout_guard.haversine_km(lat, lon, fl, fn) >= 10.0 for fl, fn, _ in blocked):
                snapped = dict(site)
                snapped["lat"] = round(lat, 6)
                snapped["lon"] = round(lon, 6)
                return snapped
    except Exception:
        pass
    return site


def fetch_street_photos(
    site: dict[str, Any],
    out_dir: Path,
    max_photos: int = 4,
) -> list[PhotoRecord]:
    s, w, n, e = bbox_for(site["lat"], site["lon"], site["size_m"] * 0.8)
    out: list[PhotoRecord] = []
    seen_xy: list[tuple[float, float]] = []

    def accept(
        pid: str,
        lat: float,
        lon: float,
        heading: float,
        url: str,
        captured: str,
        src: str,
        hfov_deg: float = 72.0,
        is_pano: bool = False,
    ) -> None:
        if len(out) >= max_photos:
            return
        if any(math.hypot((lat - a) * 111320, (lon - b) * 111320 * math.cos(math.radians(lat))) < 20.0 for a, b in seen_xy):
            return
        dst = out_dir / site["id"] / "street_real" / f"{src}_{pid}.jpg"
        if not _download(url, dst):
            dst.unlink(missing_ok=True)
            return
        if is_pano:
            raw = cv2.imread(str(dst))
            if raw is None or raw.shape[1] < 800:
                dst.unlink(missing_ok=True)
                return
            crop = _equirect_to_perspective(raw, hfov_deg=75.0, out_w=1024, out_h=768)
            cv2.imwrite(str(dst), crop, [int(cv2.IMWRITE_JPEG_QUALITY), 92])
            hfov_deg = 75.0
        if not _quality_ok(dst):
            dst.unlink(missing_ok=True)
            return
        im = cv2.imread(str(dst))
        h_px, w_px = im.shape[:2]
        vfov = _vfov_from_hfov(hfov_deg, w_px, h_px)
        seen_xy.append((lat, lon))
        out.append(
            PhotoRecord(
                id=f"{site['id']}__{src}_{pid}",
                site_id=site["id"],
                mode="street",
                split=site["split"],
                region=site["region"],
                lat=lat,
                lon=lon,
                heading_deg=float(heading) % 360.0,
                fov_deg=round(vfov, 1),
                captured_at=captured,
                image_path=str(dst),
                source=src,
                meta={"form": site["form"], "climate": site["climate"]},
            )
        )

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
                timeout=25,
            )
            if r.ok:
                for row in r.json().get("data", []):
                    geom = (row.get("computed_geometry") or {}).get("coordinates")
                    ang = row.get("computed_compass_angle")
                    url = row.get("thumb_1024_url")
                    if geom and ang is not None and url:
                        accept(str(row["id"]), float(geom[1]), float(geom[0]), float(ang), url, str(row.get("captured_at", "")), "mapillary", is_pano=bool(row.get("is_pano")))
        except Exception:
            pass

    if len(out) < max_photos:
        try:
            r = requests.get(
                "https://api.panoramax.xyz/api/search",
                params={"bbox": f"{w:.6f},{s:.6f},{e:.6f},{n:.6f}", "limit": 40},
                timeout=25,
            )
            if r.ok:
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
                        accept(
                            str(feat.get("id", len(out)))[:16],
                            float(geom[1]),
                            float(geom[0]),
                            float(ang),
                            url,
                            str(props.get("datetime", "")),
                            "panoramax",
                            hfov_deg=72.0 if is_pano else fov_raw,
                            is_pano=is_pano,
                        )
        except Exception:
            pass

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
        meta={"form": site["form"], "climate": site["climate"], "size_m": site["size_m"]},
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
