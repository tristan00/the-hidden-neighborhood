"""Run a list of training runs one after another (one GPU), skipping any whose metrics.json exists.

  python tools/lots/runq.py "photo_base: --source photo" "osm_base: --source osm" ...

Stop between runs by creating DATA/STOP; the run in progress is killed with the queue process tree.
"""

import shlex
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from common import DATA  # noqa: E402

HERE = Path(__file__).parent


def main():
    for spec in sys.argv[1:]:
        name, _, rest = spec.partition(":")
        name = name.strip()
        if (DATA / "STOP").exists():
            print("STOP file: stopping", flush=True)
            return
        if (DATA / "runs" / name / "metrics.json").exists():
            print(f"{name}: done already", flush=True)
            continue
        t = time.time()
        log = DATA / "runs" / f"{name}.log"
        log.parent.mkdir(parents=True, exist_ok=True)
        with open(log, "w") as f:
            r = subprocess.run([sys.executable, str(HERE / "train.py"), "--name", name, *shlex.split(rest)], stdout=f, stderr=subprocess.STDOUT)
        tail = log.read_text().strip().splitlines()[-1:] if log.exists() else []
        print(f"{name}: exit {r.returncode} in {time.time() - t:.0f}s | {tail[0][:400] if tail else ''}", flush=True)


if __name__ == "__main__":
    main()
