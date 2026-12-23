import argparse
import csv
import glob
import json
import os
import sys
import tomllib
import urllib.error
import urllib.request
from collections import defaultdict
from urllib.parse import parse_qs, urlsplit

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
KEYED_PARAMS = {"token", "apikey", "api_key", "access_token", "subscription-key", "auth"}
KEYED_HEADERS = {"authorization", "x-api-key", "api-key", "apikey", "x-auth-token"}


def collect_urls(obj, out):
    if isinstance(obj, str) and (obj.startswith("http://") or obj.startswith("https://")):
        out.append(obj)
    elif isinstance(obj, list):
        for item in obj:
            collect_urls(item, out)
    elif isinstance(obj, dict):
        for val in obj.values():
            collect_urls(val, out)


def has_keyed_auth(params):
    if not isinstance(params, dict):
        return False
    headers = params.get("headers")
    if isinstance(headers, dict):
        for k, v in headers.items():
            if k.lower() in KEYED_HEADERS:
                return True
            if isinstance(v, str) and v.lower().startswith("bearer "):
                return True
    urls = []
    collect_urls(params, urls)
    for u in urls:
        qs = parse_qs(urlsplit(u).query)
        for k, vals in qs.items():
            if k.lower() in KEYED_PARAMS and any(v and not v.startswith("{") for v in vals):
                return True
    return False


def load_left_out():
    path = os.path.join(ROOT, "defs", "sources_left_out.toml")
    if not os.path.isfile(path):
        return [], set()
    with open(path, "rb") as f:
        data = tomllib.load(f)
    entries = data.get("source", [])
    keyed_hosts = {
        e.get("host", "").lower()
        for e in entries
        if not e.get("written", False) and e.get("kind") == "keyed" and " " not in e.get("host", "")
    }
    return entries, keyed_hosts


def load_manifests(subdir="sources"):
    out = []
    for p in sorted(glob.glob(os.path.join(ROOT, subdir, "*.json"))):
        try:
            with open(p, encoding="utf-8") as f:
                m = json.load(f)
                m["_path"] = p
                out.append(m)
        except Exception:
            continue
    return out


def probe_url(url, timeout):
    clean = url.replace("{", "%7B").replace("}", "%7D")
    for method in ("HEAD", "GET"):
        try:
            req = urllib.request.Request(clean, method=method, headers={"User-Agent": "mapmaker-catalogue-sweep"})
            with urllib.request.urlopen(req, timeout=timeout) as r:
                return str(r.status)
        except urllib.error.HTTPError as e:
            if method == "HEAD" and e.code in (403, 405, 501):
                continue
            return str(e.code)
        except Exception as e:
            return type(e).__name__
    return "refused"


def summarize_sites(sites_path):
    if not sites_path or not os.path.isfile(sites_path):
        return {}
    with open(sites_path, encoding="utf-8") as f:
        data = json.load(f)
    counts = defaultdict(int)
    for s in data.get("sites", []):
        counts[s.get("country", "")] += 1
    return dict(counts)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--probe", action="store_true")
    ap.add_argument("--timeout", type=float, default=10.0)
    ap.add_argument("--sites", default="")
    ap.add_argument("--out", default=os.path.join(ROOT, "out", "probe", "catalogue_sweep.tsv"))
    a = ap.parse_args()

    active = load_manifests("sources")
    blocked = load_manifests(os.path.join("sources", "blocked"))
    left_out, keyed_hosts = load_left_out()
    blocked_urls = set()
    for m in blocked:
        urls = []
        collect_urls(m.get("params", {}), urls)
        blocked_urls.update(urls)

    rows = []
    for status_label, items in (("active", active), ("blocked", blocked)):
        for m in items:
            urls = []
            collect_urls(m.get("params", {}), urls)
            primary = urls[0] if urls else ""
            host = urlsplit(primary).netloc.lower() if primary else ""
            keyless = not has_keyed_auth(m.get("params", {})) and not (host in keyed_hosts and "SLIP_Public_Services" not in primary) and primary not in blocked_urls
            probe_res = "not_probed"
            if a.probe and primary and keyless and "{" not in primary:
                probe_res = probe_url(primary, a.timeout)
            rows.append([
                status_label,
                m.get("id", ""),
                m.get("role", ""),
                m.get("adapter", ""),
                ",".join(m.get("countries", [])),
                m.get("provides") or "",
                "yes" if keyless else "no",
                primary,
                probe_res,
            ])

    for e in left_out:
        rows.append([
            f"left_out:{e.get('kind', '')}",
            e.get("id", ""),
            "",
            "",
            "",
            "",
            "no" if e.get("kind") == "keyed" else "refused",
            e.get("host", ""),
            e.get("reply", ""),
        ])

    out_dir = os.path.dirname(a.out)
    if out_dir:
        os.makedirs(out_dir, exist_ok=True)
    with open(a.out, "w", newline="", encoding="utf-8") as f:
        w = csv.writer(f, delimiter="\t", lineterminator="\n")
        w.writerow(["status", "id", "role", "adapter", "countries", "provides", "keyless", "endpoint", "probe_status"])
        w.writerows(rows)

    site_counts = summarize_sites(a.sites)
    non_keyless = sum(1 for r in rows if r[0] == "active" and r[6] == "no")
    print(f"{len(active)} active, {len(blocked)} blocked, {len(left_out)} left_out, {non_keyless} active_non_keyless; sites={len(site_counts)} countries; written to {a.out}", file=sys.stderr)


if __name__ == "__main__":
    main()
