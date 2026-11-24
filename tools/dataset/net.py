"""HTTP for the dataset: per-host concurrency limits, hard timeouts, one short retry, an on-disk cache.

Nothing here waits for long. A request has a connect timeout and a read timeout, and a 429 or 5xx gets one retry
after a short pause. Adapters must give up and report a failure rather than wait out a rate limit.
"""

import hashlib
import json
import os
import threading
import time
from pathlib import Path
from urllib.parse import urlparse

import requests

UA = {"User-Agent": "urban-life-homes-dataset/0.1 (research prototype)"}

# Requests in flight per host. The OSM API asks for modest use; the registers answer fast and in parallel.
HOST_LIMITS = {
    "api.openstreetmap.org": 2,
    "power.larc.nasa.gov": 2,
    "api.censusreporter.org": 2,
    "geocoding.geo.census.gov": 3,
    "api.postcodes.io": 3,
    "www.nomisweb.co.uk": 2,
}
DEFAULT_LIMIT = 4

_locks = threading.Lock()
_sems: dict[str, threading.Semaphore] = {}
_tls = threading.local()

CACHE_DIR: Path | None = None


def set_cache(path: Path) -> None:
    global CACHE_DIR
    CACHE_DIR = path
    path.mkdir(parents=True, exist_ok=True)


def _sem(host: str) -> threading.Semaphore:
    with _locks:
        if host not in _sems:
            _sems[host] = threading.Semaphore(HOST_LIMITS.get(host, DEFAULT_LIMIT))
        return _sems[host]


def _session() -> requests.Session:
    s = getattr(_tls, "s", None)
    if s is None:
        s = requests.Session()
        s.headers.update(UA)
        _tls.s = s
    return s


class SourceError(Exception):
    pass


def fetch(url: str, params: dict | None = None, *, data: dict | None = None, timeout: float = 25, deadline: float | None = None, kind: str = "json"):
    """GET (or POST with `data`) `url`; the parsed JSON, or the text with kind='text'. Cached by URL and parameters.

    `deadline` (a time.time() value) caps the read timeout so an adapter never runs past its budget.
    """
    key_src = url + "|" + json.dumps(params or {}, sort_keys=True) + "|" + json.dumps(data or {}, sort_keys=True)
    key = hashlib.sha1(key_src.encode()).hexdigest()
    path = CACHE_DIR / key[:2] / key if CACHE_DIR else None
    if path and path.exists():
        with open(path, encoding="utf-8", newline="") as f:  # exactly the bytes the server sent
            text = f.read()
        return json.loads(text) if kind == "json" else text
    host = urlparse(url).netloc
    last = None
    for attempt in range(2):
        left = timeout if deadline is None else min(timeout, deadline - time.time())
        if left < 2:
            raise SourceError(f"{host}: out of time")
        with _sem(host):
            try:
                r = _session().request("POST" if data else "GET", url, params=params, data=data, timeout=(min(8, left), left))
            except requests.RequestException as e:
                last = f"{host}: {type(e).__name__}"
                continue
        if r.status_code in (429, 500, 502, 503, 504) and attempt == 0:
            last = f"{host}: HTTP {r.status_code}"
            time.sleep(1.5)
            continue
        if r.status_code >= 400:
            raise SourceError(f"{host}: HTTP {r.status_code}")
        text = r.text
        if path:
            path.parent.mkdir(parents=True, exist_ok=True)
            tmp = path.with_suffix(f".{os.getpid()}.{threading.get_ident()}.tmp")
            with open(tmp, "w", encoding="utf-8", newline="") as f:
                f.write(text)
            os.replace(tmp, path)
        return json.loads(text) if kind == "json" else text
    raise SourceError(last or f"{host}: failed")
