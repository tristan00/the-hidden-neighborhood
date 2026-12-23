import json
from pathlib import Path

from .session import ROOT

MEMORY_DIR = ROOT / "out" / "demo_pilot" / "memory"


class Memory:
    def __init__(self, world, path=None, keep=True):
        self.path = Path(path) if path else MEMORY_DIR / f"{world.name}.json"
        self.keep = keep
        self.data = {"map": world.map_id, "tries": {}, "facts": {}}
        try:
            old = json.loads(self.path.read_text(encoding="utf-8"))
            if old.get("map") == world.map_id:
                self.data = old
        except (OSError, ValueError):
            pass
        self.run = {}

    def save(self):
        if not self.keep:
            return
        self.path.parent.mkdir(parents=True, exist_ok=True)
        tmp = self.path.with_suffix(".tmp")
        tmp.write_text(json.dumps(self.data, indent=1), encoding="utf-8")
        tmp.replace(self.path)

    def note(self, kind, ident, ok, **why):
        key = f"{kind}:{ident}"
        rec = self.data["tries"].setdefault(key, {"ok": 0, "fail": 0})
        rec["ok" if ok else "fail"] += 1
        if why:
            rec["last"] = why
        self.run[key] = bool(ok)
        self.save()

    def weight(self, kind, ident, fail_m=30.0, ok_m=8.0):
        key = f"{kind}:{ident}"
        if self.run.get(key) is False:
            return 1.0e6
        rec = self.data["tries"].get(key)
        if not rec:
            return 0.0
        return fail_m * min(3, max(0, rec["fail"] - rec["ok"])) - (ok_m if rec["ok"] > rec["fail"] else 0.0)

    def fact(self, name, value=None):
        if value is not None:
            self.data["facts"][name] = value
            self.save()
        return self.data["facts"].get(name)
