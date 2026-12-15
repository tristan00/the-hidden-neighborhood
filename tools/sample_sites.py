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
