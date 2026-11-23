"""Run `mapgen sources` (which source covers what, then the map built from them) for the test places.

Usage: python tools/probe_sources.py [--streams N] [--size M] [NAME ...]
Writes, under the data folder (`URBAN_LIFE_DATA` or %LOCALAPPDATA%\\urban_life): tmp/probe/<name>.txt (the probe's
output) and tmp/probe/<name>-map.png (the 2D map). Prints one line per place as it finishes.
"""
import os
import subprocess
import sys
import threading
from concurrent.futures import ThreadPoolExecutor

sys.path.insert(0, os.path.dirname(__file__))
from pick_test_places import TEST_PLACES  # noqa: E402


def data_dir():
    d = os.environ.get("URBAN_LIFE_DATA")
    if d:
        return d
    return os.path.join(os.environ.get("LOCALAPPDATA") or os.path.expanduser("~/.local/share"), "urban_life")


def main():
    args = sys.argv[1:]
    streams, size, names = 3, "800", []
    while args:
        a = args.pop(0)
        if a == "--streams":
            streams = int(args.pop(0))
        elif a == "--size":
            size = args.pop(0)
        else:
            names.append(a)
    places = [p for p in TEST_PLACES if not names or p[0] in names]
    out = os.path.join(data_dir(), "tmp", "probe")
    os.makedirs(out, exist_ok=True)
    exe = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", "target", "release", "mapgen.exe"))
    lock = threading.Lock()

    def run(p):
        name, region, lat, lon, _ = p
        log = os.path.join(out, f"{name}.txt")
        png = os.path.join(out, f"{name}-map.png")
        r = subprocess.run([exe, "sources", str(lat), str(lon), size, os.path.join(data_dir(), "cache"), png],
                           capture_output=True, text=True, encoding="utf-8", errors="replace")
        with open(log, "w", encoding="utf-8") as f:
            f.write(r.stdout + "\n--- stderr ---\n" + r.stderr)
        with lock:
            print(f"{name} ({region}): exit {r.returncode}", flush=True)

    with ThreadPoolExecutor(streams) as ex:
        list(ex.map(run, places))


if __name__ == "__main__":
    main()
