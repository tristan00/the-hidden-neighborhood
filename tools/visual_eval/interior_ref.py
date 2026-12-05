import io
import json
import os
import re
from pathlib import Path
from typing import Any

import pyarrow.parquet as pq
import requests
from PIL import Image

ROOM_PATTERNS: list[tuple[str, re.Pattern[str]]] = [
    ("kitchen", re.compile(r"\bkitchen\b", re.I)),
    ("bathroom", re.compile(r"\b(?:bathroom|bath\s*room|washroom|shower|toilet)\b", re.I)),
    ("bedroom", re.compile(r"\b(?:bedroom|bed\s*room|master\s*suite)\b", re.I)),
    ("dining room", re.compile(r"\b(?:dining\s*room|dining\s*area|dining)\b", re.I)),
    ("living room", re.compile(r"\b(?:living\s*room|lounge|family\s*room|sitting\s*room)\b", re.I)),
    ("hallway", re.compile(r"\b(?:hallway|foyer|entryway|corridor|vestibule)\b", re.I)),
]

HF_PARQUETS: list[tuple[str, str, str, str]] = [
    ("MohamedAli77/interior-rooms", "data/train-00000-of-00001.parquet", "full_room", "caption"),
    ("jashu66/realestate-image-dataset", "data/train-00000-of-00001.parquet", "Image", "Caption"),
    ("jashu66/realestate-image-dataset", "data/test-00000-of-00001.parquet", "Image", "Caption"),
    ("hammer888/interior_style_dataset", "data/train-00000-of-00003-78c50153d52a30d7.parquet", "image", "text"),
]


def _classify_room(text: str) -> str | None:
    s = str(text or "")
    for name, rx in ROOM_PATTERNS:
        if rx.search(s):
            return name
    return None


def _decode_pil(val: Any) -> Image.Image | None:
    if isinstance(val, dict):
        b = val.get("bytes")
        if b:
            return Image.open(io.BytesIO(b)).convert("RGB")
        p = val.get("path")
        if p and Path(p).exists():
            return Image.open(p).convert("RGB")
    if isinstance(val, (bytes, bytearray)):
        return Image.open(io.BytesIO(val)).convert("RGB")
    return None


def ensure_interior_reference(
    ref_dir: Path,
    per_room: int = 30,
) -> Path:
    manifest_path = ref_dir / "manifest.json"
    if manifest_path.exists():
        rows = json.loads(manifest_path.read_text(encoding="utf-8"))
        if len(rows) >= per_room * 3 and all(Path(r["path"]).exists() for r in rows[:10]):
            return manifest_path

    ref_dir.mkdir(parents=True, exist_ok=True)
    raw_dir = ref_dir / "_parquets"
    raw_dir.mkdir(parents=True, exist_ok=True)
    img_dir = ref_dir / "images"
    img_dir.mkdir(parents=True, exist_ok=True)

    counts: dict[str, int] = {k: 0 for k, _ in ROOM_PATTERNS}
    records: list[dict[str, Any]] = []

    for repo, rel, img_col, txt_col in HF_PARQUETS:
        if all(c >= per_room for c in counts.values()):
            break
        local_pq = raw_dir / f"{repo.replace('/', '_')}__{Path(rel).name}"
        if not local_pq.exists():
            url = f"https://huggingface.co/datasets/{repo}/resolve/main/{rel}"
            r = requests.get(url, timeout=120, stream=True)
            if not r.ok:
                continue
            with open(local_pq, "wb") as f:
                for chunk in r.iter_content(chunk_size=1 << 20):
                    if chunk:
                        f.write(chunk)
        tbl = pq.read_table(local_pq, columns=[img_col, txt_col])
        imgs = tbl.column(img_col).to_pylist()
        txts = tbl.column(txt_col).to_pylist()
        for idx, (iv, tv) in enumerate(zip(imgs, txts)):
            room = _classify_room(str(tv or ""))
            if room is None or counts[room] >= per_room:
                continue
            im = _decode_pil(iv)
            if im is None or min(im.size) < 200:
                continue
            im.thumbnail((1024, 1024), Image.BICUBIC)
            safe = room.replace(" ", "_")
            fname = f"{safe}_{counts[room]:03d}_{repo.split('/')[0]}_{idx}.jpg"
            dst = img_dir / fname
            im.save(dst, format="JPEG", quality=90)
            counts[room] += 1
            records.append(
                {
                    "id": f"ref_int__{safe}_{counts[room]:03d}",
                    "path": str(dst),
                    "meta": {
                        "mode": "interior_ref",
                        "room_type": room,
                        "source": repo,
                        "caption": str(tv or "")[:200],
                    },
                }
            )
            if all(c >= per_room for c in counts.values()):
                break

    manifest_path.write_text(json.dumps(records, indent=2), encoding="utf-8")
    return manifest_path


if __name__ == "__main__":
    p = ensure_interior_reference(Path(os.environ.get("HIDDEN_NEIGHBORHOOD_DATA") or os.environ.get("URBAN_LIFE_DATA") or r"D:\hidden_neighborhood_data") / "interior_reference", per_room=30)
    rows = json.loads(p.read_text(encoding="utf-8"))
    from collections import Counter
    print("Cached real interior reference:", len(rows), dict(Counter(r["meta"]["room_type"] for r in rows)))
