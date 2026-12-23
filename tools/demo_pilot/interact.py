import time

from .settler import SLOT_KEY


class Interact:
    def rc_prompt(self, words, st=None):
        st = st or self.s.state() or {}
        words = tuple(w.lower() for w in words)
        for p in st.get("gaze_prompts", []) + st.get("prompts", []):
            if p["label"].lower().startswith(words):
                return p
        return None

    def rc_press(self, words, after=1500, saw="use"):
        p = self.rc_prompt(words)
        if not p:
            return None
        self.s.key(SLOT_KEY.get(p.get("slot"), "E"), hold=140, after=after, saw=saw)
        return p["label"]

    def rc_pick(self, words, aid=None, aim=None, ms=1700, tag="pick"):
        words = tuple(w.lower() for w in words)
        labels = []
        for attempt in range(3):
            if aid is not None:
                x = self.s.animal(aid)
                if not x:
                    return None, labels
                if x["dist"] < self.route.get("focus_min_m", 1.7):
                    self.a.turn_to(x["p"], ms=220)
                    self.s.hold("S", 500, saw=f"{tag}_back_off")
                    x = self.s.animal(aid) or x
                self.a.turn_to(x["p"], ms=260)
                self.s.view(pitch=(-14.0, -24.0, -6.0)[attempt % 3], ms=160)
            elif aim is not None:
                self.a.turn_to(aim, ms=300)
            self.s.cmd([{"op": "hold", "keys": "RMB", "ms": int(ms)}], saw=f"{tag}_menu", wait=False)
            t0 = time.time()
            while time.time() - t0 < ms / 1000.0 - 0.35:
                got = [f["label"] for f in (self.s.state() or {}).get("focus_actions", [])]
                if got:
                    labels = got
                time.sleep(0.12)
            time.sleep(max(0.0, ms / 1000.0 - (time.time() - t0)) + 0.08)
            idx = next((i for i, lb in enumerate(labels) if lb.lower().startswith(words)), None)
            self.s.mark("focus_menu", labels=labels, want=list(words), idx=idx, attempt=attempt)
            if idx is not None:
                self.s.cmd([{"op": "hold", "keys": f"RMB+{idx + 1}+E", "ms": 700}], saw=tag)
                return labels[idx], labels
            if labels:
                break
        return None, labels
