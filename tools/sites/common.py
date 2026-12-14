"""What every step of the site sampler shares: the defs (defs/sites.toml), the cache folder, the time budget, HTTP
with retries and resumable downloads, the download ledger, and the unit / type / macro-region tables."""
import os, json, time, tomllib, threading
import requests

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
DEFS = os.path.join(ROOT, "defs", "sites.toml")
# exit code of a run that stopped at the time budget (it resumes from its caches on the next run)
INCOMPLETE = 3


class OutOfTime(Exception):
    pass


class FetchError(Exception):
    pass


def load_defs():
    with open(DEFS, "rb") as f:
        return tomllib.load(f)


D = load_defs()
CACHE = os.path.join(ROOT, D["run"]["cache_dir"])
T0 = time.time()
# the run's time budget (seconds from T0); the command line may replace it
STATE = {"budget": float(D["run"]["budget_s"])}


def out_of_time(reserve=0.0):
    return time.time() - T0 > STATE["budget"] - reserve


def check_time():
    if out_of_time():
        raise OutOfTime()


def cpath(*parts):
    p = os.path.join(CACHE, *parts)
    os.makedirs(os.path.dirname(p), exist_ok=True)
    return p


TYPES = list(D["types"].keys())
MACROS = list(D["macro"].keys())
UNITS = D["unit"]
UNIT_IDS = [u["id"] for u in UNITS]
COUNTRIES = D["country"]

# --- HTTP -----------------------------------------------------------------------------------------
SESSION = requests.Session()
SESSION.headers["User-Agent"] = D["http"]["user_agent"]
TIMEOUT = (D["http"]["connect_s"], D["http"]["read_s"])
LEDGER_LOCK = threading.Lock()


def ledger_add(kind, url, nbytes):
    with LEDGER_LOCK:
        ledger = cpath("downloads.json")
        led = json.load(open(ledger)) if os.path.exists(ledger) else {}
        e = led.setdefault(kind, {"requests": 0, "bytes": 0})
        e["requests"] += 1
        e["bytes"] += int(nbytes)
        tmp = ledger + ".tmp"
        json.dump(led, open(tmp, "w"), indent=1)
        os.replace(tmp, ledger)


def http_get(url, kind, params=None):
    """GET with retries; returns bytes. Any final failure raises FetchError."""
    last = None
    for a in range(D["http"]["attempts"]):
        try:
            r = SESSION.get(url, params=params, timeout=TIMEOUT)
            if r.status_code == 200:
                ledger_add(kind, url, len(r.content))
                return r.content
            last = f"HTTP {r.status_code}: {r.text[:200]!r}"
            if r.status_code == 404:
                break
        except requests.RequestException as e:
            last = repr(e)
        time.sleep(D["http"]["retry_wait_s"])
    raise FetchError(f"{url}: {last}")


def download(url, dest, kind):
    """Resumable streamed download of one file to dest. Raises OutOfTime when the budget ends mid-file."""
    if os.path.exists(dest):
        return
    h = SESSION.head(url, timeout=TIMEOUT, allow_redirects=True)
    if h.status_code != 200:
        raise FetchError(f"{url}: HEAD HTTP {h.status_code}")
    total = int(h.headers.get("Content-Length", "0"))
    if total > D["http"]["max_bulk_bytes"]:
        raise FetchError(f"{url}: {total} bytes is over the bulk download limit {D['http']['max_bulk_bytes']}")
    part = dest + ".part"
    have = os.path.getsize(part) if os.path.exists(part) else 0
    while have < total or total == 0:
        check_time()
        hdr = {"Range": f"bytes={have}-{min(total, have + D['http']['chunk_bytes'] * 16) - 1}"} if total else {}
        r = SESSION.get(url, headers=hdr, timeout=TIMEOUT, stream=True)
        if r.status_code not in (200, 206):
            raise FetchError(f"{url}: HTTP {r.status_code}")
        if r.status_code == 200 and have:
            raise FetchError(f"{url}: server ignored the Range request")
        got = 0
        with open(part, "ab") as f:
            for chunk in r.iter_content(D["http"]["chunk_bytes"]):
                f.write(chunk)
                got += len(chunk)
                if out_of_time():
                    break
        ledger_add(kind, url, got)
        have = os.path.getsize(part)
        if total == 0:
            break
        if out_of_time() and have < total:
            raise OutOfTime()
    if total and have != total:
        raise FetchError(f"{url}: got {have} of {total} bytes")
    os.replace(part, dest)


def bulk_sources():
    s = D["sources"]
    out = []
    for k in ("smod", "pop", "built_2020", "built_1975", "built_1980", "built_nres_2020", "volume_2020", "volume_nres_2020"):
        out.append(("ghsl_" + k, s["ghsl"][k]))
    for k in ("admin0", "admin1", "coastline"):
        out.append(("ne_" + k, s["natural_earth"][k]))
    out.append(("koppen", s["koppen"]["url"]))
    return out


def bulk_path(name):
    url = dict(bulk_sources())[name]
    return cpath("bulk", name, os.path.basename(url))
