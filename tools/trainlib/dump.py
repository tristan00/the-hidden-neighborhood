"""`mapmaker dump`: what the sources give over a site (every raster on one north-up grid, every claim
in local metres), fetched by the same manifests and cache as a build. See crates/cli/src/dump.rs."""
import hashlib
import json
import os
import subprocess

import numpy as np

from . import defs


def grid_key(px, sources):
    """dumps are kept per site, grid cell size and set of sources"""
    h = hashlib.sha256(",".join(sorted(sources)).encode()).hexdigest()[:8]
    return f"{px:g}m_{h}"


def dump_dir(site, px, sources):
    return defs.data_dir("dump", grid_key(px, sources), site)


def run(site, px, sources, half, timeout, place=False):
    """dump one development site (or a test place, place=True: only for end-to-end checks, never
    for training) unless already dumped; returns (dir, error or None)"""
    d = dump_dir(site, px, sources)
    if os.path.exists(os.path.join(d, "place.json")):
        return d, None
    exe = defs.path(defs.setup()["mapmaker"])
    if not os.path.exists(exe):
        raise SystemExit(f"{exe} missing: cargo build --release --offline -p cli")
    cmd = [exe, "dump", "--place" if place else "--site", site, "--px", f"{px}", "--half", f"{half}", "--sources", ",".join(sources), "--out", d]
    try:
        r = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout, env={**os.environ, "MAPMAKER_ROOT": defs.ROOT})
    except subprocess.TimeoutExpired:
        return d, f"timed out after {timeout} s"
    if r.returncode != 0:
        tail = " | ".join(l for l in r.stderr.strip().splitlines()[-3:])
        return d, tail or f"exit {r.returncode}"
    return d, None


class Dump:
    """one dumped site: rasters by name, claims, and the grid"""

    def __init__(self, d):
        self.dir = d
        self.place = json.load(open(os.path.join(d, "place.json")))
        self.n = self.place["n"]
        self.px = self.place["px"]
        self.half = self.place["half"]
        self.rasters = {r["name"]: r for r in json.load(open(os.path.join(d, "rasters.json")))}
        self._claims = None
        self._cache = {}

    @property
    def claims(self):
        if self._claims is None:
            self._claims = json.load(open(os.path.join(self.dir, "claims.json"), encoding="utf-8"))
        return self._claims

    def band(self, raster, band):
        """one band, n x n float32 (NaN outside the raster), or None when the site has no such raster"""
        r = self.rasters.get(raster)
        if r is None or band not in r["bands"]:
            return None
        if raster not in self._cache:
            a = np.fromfile(os.path.join(self.dir, r["file"]), dtype="<f4")
            self._cache[raster] = a.reshape(len(r["bands"]), self.n, self.n)
        return self._cache[raster][r["bands"].index(band)]

    def sources(self):
        """ids of the sources that answered here with claims"""
        return sorted({c["source"] for c in self.claims})
