"""The source and model catalogues as a backlog (SRC124): every endpoint the dataset catalogues list
(verify/source_catalogue.md, the sources earlier versions used; verify/catalogue_datasets.md, the
1,132 keyless datasets harvested in the lost period) and every model the model catalogue lists
(verify/catalogue_models.md, 1,745 open-weights models on the Hugging Face hub), whether a manifest
in sources/ or a model file in defs/models already reads it (a dataset by host and first path
segment, a model by its hub id), and, with --probe, whether it answers now. Writes a TSV: catalogue,
section, id, endpoint, covered_by, status. ArcGIS layers may also be found at build time by the
catalogue-search manifests (sources/*arcgis*), which name no fixed layer.

usage: python -I tools/catalogue_sweep.py [--probe] [--timeout S] [--out FILE]

Nothing is fetched without --probe; a probe is one HEAD (GET where HEAD is refused) per endpoint,
the status code or the error kept, never retried. The backlog is what to write a manifest for next:
rows with no covering manifest that answered.
"""
import argparse
import csv
import glob
import json
import os
import re
import sys
import urllib.error
import urllib.request
from urllib.parse import urlsplit

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
URL = re.compile(r"https?://[^\s|`<>)\]]+")


HUB = "https://huggingface.co/"
# a model catalogue row: | n | org/name | ... (the hub id in the second cell)
HUB_ID = re.compile(r"^[A-Za-z0-9][\w.-]*/[\w.-]+$")


def models(md):
    """(section, row id, hub url) for every model row of the model catalogue"""
    section = ""
    for line in open(md, encoding="utf-8"):
        if line.startswith("## "):
            section = line[3:].strip()
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        if line.startswith("|") and len(cells) > 1 and HUB_ID.match(cells[1]):
            yield section, cells[0], HUB + cells[1]


def endpoints(md):
    """(section, row id, url) for every url in the catalogue's table rows"""
    section = ""
    for line in open(md, encoding="utf-8"):
        if line.startswith("## "):
            section = line[3:].strip()
        if not line.startswith("|") or line.startswith("|---"):
            continue
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        for u in URL.findall(line):
            yield section, cells[0] if cells else "", u.rstrip(".,;'\"")


def manifest_texts():
    """(id, text) of every source manifest and model file"""
    out = []
    for f in glob.glob(os.path.join(ROOT, "sources", "*.json")) + glob.glob(os.path.join(ROOT, "defs", "models", "*.toml")):
        try:
            out.append((os.path.splitext(os.path.basename(f))[0], open(f, encoding="utf-8").read()))
        except OSError:
            continue
    return out


def manifest_urls(texts):
    """every url any manifest names, with the manifest's id"""
    return [(mid, u) for mid, text in texts for u in URL.findall(text)]


def covered(url, known, texts):
    """the manifests reading the same host under the same first path segment; for a model, the
    manifests and model files naming its hub id"""
    if url.startswith(HUB):
        hub_id = url[len(HUB):]
        return ",".join(sorted(mid for mid, text in texts if hub_id in text))
    s = urlsplit(url)
    head = s.path.strip("/").split("/")[0]
    hits = sorted({m for m, u in known if urlsplit(u).netloc == s.netloc and urlsplit(u).path.strip("/").split("/")[0] == head})
    return ",".join(hits)


def probe(url, timeout):
    if url.startswith(HUB):
        # the hub's model API answers 200 for a public model, 401/404 for a gated or gone one
        url = HUB + "api/models/" + url[len(HUB):]
    for method in ("HEAD", "GET"):
        try:
            req = urllib.request.Request(url.replace("{", "%7B").replace("}", "%7D"), method=method, headers={"User-Agent": "mapmaker-catalogue-sweep"})
            with urllib.request.urlopen(req, timeout=timeout) as r:
                return str(r.status)
        except urllib.error.HTTPError as e:
            if method == "HEAD" and e.code in (403, 405, 501):
                continue
            return str(e.code)
        except Exception as e:  # noqa: BLE001 - every failure is a status in the backlog
            return type(e).__name__
    return "refused"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--probe", action="store_true")
    ap.add_argument("--timeout", type=float, default=20.0, help="seconds per request (the catalogue's own checks used 20 s)")
    ap.add_argument("--out", default=os.path.join(ROOT, "verify", "catalogue_backlog.tsv"))
    a = ap.parse_args()
    texts = manifest_texts()
    known = manifest_urls(texts)
    v = os.path.join(ROOT, "verify")
    found = [(c, row) for c in ("source_catalogue.md", "catalogue_datasets.md") for row in endpoints(os.path.join(v, c))]
    found += [("catalogue_models.md", row) for row in models(os.path.join(v, "catalogue_models.md"))]
    rows = []
    for cat, (section, rid, url) in found:
        rows.append([cat, section, rid, url, covered(url, known, texts), probe(url, a.timeout) if a.probe else "not probed"])
    with open(a.out, "w", newline="", encoding="utf-8") as f:
        w = csv.writer(f, delimiter="\t", lineterminator="\n")
        w.writerow(["catalogue", "section", "id", "endpoint", "covered_by", "status"])
        w.writerows(rows)
    open_rows = sum(1 for r in rows if not r[4])
    print(f"{len(rows)} endpoints, {open_rows} with no manifest; written to {a.out}", file=sys.stderr)


if __name__ == "__main__":
    main()
