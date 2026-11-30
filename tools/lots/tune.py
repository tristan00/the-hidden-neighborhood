import itertools
import json
import re
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).parent))
import harness
import score
from common import DATA, areas

SRC = harness.ROOT / "crates" / "area_describer" / "src" / "partition.rs"


def setconst(name, v):
    s = SRC.read_text(encoding="utf-8")
    SRC.write_text(re.sub(rf"(const {name}: \w+ = )[^;]+;", rf"\g<1>{v};", s), encoding="utf-8", newline="\n")


def run(tag, todo):
    d = DATA / "scores" / tag
    with ThreadPoolExecutor(8) as ex:
        list(ex.map(lambda a: harness.run("lots", a, 400, d / f"{a.id}.json", d / f"{a.id}.bin"), todo))
    res = [score.score(a, json.load(open(d / f"{a.id}.json"))).out() for a in todo]
    return {k: round(float(np.mean([r[k] for r in res])), 4) for k in ("pq", "bf1", "right", "half")}


if __name__ == "__main__":
    tag, split = sys.argv[1:3]
    todo = [a for a in areas(split) if (DATA / "scores" / tag / f"{a.id}.bin").exists()]
    grid = [g.split("=") for g in sys.argv[3:]]
    for combo in itertools.product(*[v.split(",") for _, v in grid]):
        for (k, _), v in zip(grid, combo):
            setconst(k, v)
        harness.build()
        print(dict(zip([k for k, _ in grid], combo)), run(tag, todo), flush=True)
