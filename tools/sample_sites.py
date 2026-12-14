# Reproducible sampler of the 1,000 development sites. The steps live in tools/sites/, one module per job.
# Settings: defs/sites.toml. Output: defs/site_list.toml, verify/sites_rejections.md. Caches: out/cache/sites/.
#
# usage: python tools/sample_sites.py <step> [--budget-s S] [--sites N]
#   fetch    download the bulk sources (GHSL 1 km grids, Natural Earth, Koppen); resumable
#   grid     per country: the candidate 1 km cells with their GHSL values, unit and derived variables
#   quotas   print the unit x type quota table (largest-remainder / controlled rounding)
#   pools    print the candidate pool size per unit x type (no network)
#   draw     draw the sites cell by cell; square checks from WorldCover and OSM (Overpass), all answers cached
#   traits   per chosen site: relief (Terrarium), distance to coast (Natural Earth), Koppen class
#   photos   per chosen site: street photos over the square (Panoramax), as plain counts; --sites N fetches at most
#            N missing listings in this run (a test)
#   write    write defs/site_list.toml and verify/sites_rejections.md, print the summary and check it
#   all      every step in order, as far as the time budget allows
# Each step stops cleanly when the time budget runs out (exit code 3) and resumes from its caches on the next run.
# The draw is deterministic: the same defs and the same cached answers give the same list.

import sys, time, argparse

from sites import common
from sites.common import OutOfTime, FetchError, INCOMPLETE
from sites.fetch import step_fetch
from sites.quotas import step_quotas
from sites.grid import step_grid, step_pools
from sites.draw import step_draw
from sites.traits import step_traits
from sites.photos import step_photos
from sites.write import step_write

STEPS = {"fetch": step_fetch, "grid": step_grid, "quotas": step_quotas, "pools": step_pools, "draw": step_draw,
         "traits": step_traits, "photos": step_photos, "write": step_write}
ORDER = ["fetch", "grid", "draw", "traits", "photos", "write"]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("step", choices=list(STEPS) + ["all"])
    ap.add_argument("--budget-s", type=float, default=None)
    ap.add_argument("--sites", type=int, default=None, help="photos step: fetch at most this many missing listings")
    a = ap.parse_args()
    if a.budget_s is not None:
        common.STATE["budget"] = a.budget_s
    steps = ORDER if a.step == "all" else [a.step]
    try:
        for s in steps:
            STEPS[s](a)
    except OutOfTime:
        print(f"[{a.step}] time budget reached after {time.time() - common.T0:.0f} s; run again to continue", flush=True)
        sys.exit(INCOMPLETE)
    except FetchError as e:
        print(f"FETCH ERROR: {e}", flush=True)
        sys.exit(2)


if __name__ == "__main__":
    main()
