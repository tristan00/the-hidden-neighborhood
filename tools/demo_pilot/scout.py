import math

from .session import bearing, dist
from .world import ring_has, seg_near

LOW_ROOFS = ("garage", "outbuilding", "shed", "carport", "hut")
TREE_DENS = ("hollow", "drey")


def unit(a, b):
    d = dist(a, b) or 1.0
    return [(b[0] - a[0]) / d, (b[1] - a[1]) / d]


def detour(a, via, b):
    return dist(a, via) + dist(via, b) - dist(a, b)


def off(p, n, m):
    return [p[0] + n[0] * m, p[1] + n[1] * m]


class Scout:
    def __init__(self, world, memory):
        self.w = world
        self.mem = memory

    def kingdom_at(self, p):
        w = self.w
        for i, k in enumerate(w.kingdoms):
            for ring in k.get("rings") or []:
                outer = ring[0] if ring and isinstance(ring[0][0], (list, tuple)) else ring
                if len(outer) >= 3 and ring_has(outer, p):
                    return i
        seats = [(dist(p, w.dens[k["seat"]]["p"]), i) for i, k in enumerate(w.kingdoms) if k.get("seat") is not None]
        return min(seats)[1] if seats else None

    def seat(self, k):
        den = self.w.dens[self.w.kingdoms[k]["seat"]]
        return {"den": self.w.kingdoms[k]["seat"], "p": list(den["p"]), "facing": den.get("facing") or [0.0, 0.0], "name": self.w.kingdoms[k].get("name")}

    def stand_by(self, target, frm, m, facing=None, clear_r=0.7):
        w = self.w
        base = bearing(target, off(target, facing, 1.0)) if facing and (facing[0] or facing[1]) else bearing(target, frm)
        for k in range(0, 10):
            for sgn in ((1,) if k == 0 else (1, -1)):
                b = math.radians(base + sgn * k * 20.0)
                q = [target[0] + math.sin(b) * m, target[1] + math.cos(b) * m]
                if w.free(q, skip=target, skip_r=clear_r) and not w.fence_hit(target, q) and w.open_view(off(target, unit(target, q), 0.3), q):
                    return q
        return off(target, unit(target, frm), m)

    def den_near(self, p, m=2.5):
        best = min(self.w.dens, key=lambda d: dist(d["p"], p), default=None)
        return best if best and dist(best["p"], p) <= m else None

    def burrows(self, p, vacant, species="", kinds=("earth", "sett"), within=90.0):
        out = []
        for v in vacant:
            if v.get("kind") not in kinds or dist(p, v["p"]) > within:
                continue
            kin = (self.w.dens[v["idx"]].get("species") or "") if v["idx"] < len(self.w.dens) else ""
            own = bool(kin) and (kin in species or species in kin)
            cost = dist(p, v["p"]) + (0.0 if own else 40.0) + self.mem.weight("den", v["idx"])
            out.append({"idx": v["idx"], "p": list(v["p"]), "facing": v.get("facing") or [0.0, 1.0], "kind": v["kind"], "cost": cost})
        return sorted((c for c in out if c["cost"] < 1.0e5), key=lambda c: c["cost"])

    def ring(self, c, radii, step=30.0, start=0.0):
        for m in radii:
            k = 0.0
            while k < 360.0 - 1e-6:
                b = math.radians(start + k)
                yield [c[0] + math.sin(b) * m, c[1] + math.cos(b) * m]
                k += step

    def hides(self, pos, lo=4.0, hi=13.0, n=16):
        w = self.w
        out = []
        for q in self.ring(pos, (lo, (lo + hi) * 0.5, hi)):
            if w.free(q) and w.clear(pos, q) and not w.road_within(q, 2.5):
                out.append((w.cover_dist(q), q))
        return [q for _, q in sorted(out, key=lambda v: v[0])[:n]]

    def pile_spots(self, mouth, den_p, n=3, lo=1.8, hi=3.2, gap=1.1):
        w = self.w
        f = unit(den_p, mouth)
        sides = {1: [], -1: []}
        for q in self.ring(mouth, (lo, (lo + hi) * 0.5, hi), start=bearing(den_p, mouth)):
            v = [q[0] - mouth[0], q[1] - mouth[1]]
            x = v[0] * f[1] - v[1] * f[0]
            if abs(x) < 1.0 or dist(q, den_p) < 1.8:
                continue
            side = sides[1 if x > 0 else -1]
            if not w.free(q) or not w.clear(mouth, q) or w.road_within(q, 3.0) or any(dist(q, o) < gap for o in side):
                continue
            side.append(q)
        room = lambda qs: sum(w.cover_dist(q) for q in qs[:n]) / max(1, len(qs[:n])) + (2.0 if len(qs) >= n else 0.0)
        return max(sides.values(), key=room)[:n]

    def bolt_face(self, den_p, facing, mouth, reach=(5.0, 7.0, 9.0)):
        w = self.w
        chamber = off(den_p, facing, -1.4)
        best = None
        for q in self.ring(chamber, reach, step=15.0):
            v = unit(chamber, q)
            if v[0] * facing[0] + v[1] * facing[1] > 0.3 or not w.free(q, pad=0.6) or w.road_within(q, 4.5) or dist(q, mouth) < 3.0:
                continue
            if any(seg_near(d["p"], chamber, q)[0] < 3.0 and dist(d["p"], den_p) > 0.5 for d in w.dens):
                continue
            score = (3.0 if w.hedge_between(mouth, q) else 0.0) + (1.5 if w.cover_dist(q) >= 1.5 else 0.0) - 0.1 * dist(chamber, q) + (v[0] * -facing[0] + v[1] * -facing[1]) * 0.5
            if best is None or score > best[0]:
                best = (score, q)
        return best[1] if best else off(den_p, facing, -8.0)

    def vantages(self, pos, lo=2.5, hi=6.0, watch=None, keep_m=5.0, shy_m=12.0, avoid=()):
        w = self.w
        out = []
        m = lo
        while m <= hi + 1e-6:
            for k in range(12):
                b = math.radians(k * 30.0)
                q = [pos[0] + math.sin(b) * m, pos[1] + math.cos(b) * m]
                if not w.free(q) or not w.clear(pos, q) or w.road_within(q, keep_m) or any(dist(q, a) < 3.0 for a in avoid if a):
                    continue
                if watch and dist(q, watch) < shy_m:
                    continue
                score = sum(w.rays(q, 14.0)) + (8.0 if watch and w.view(q, watch) else 0.0) + max(0.0, 2.0 - w.cover_dist(q)) * 2.0
                out.append((score, q))
            m += 1.5
        return [q for _, q in sorted(out, key=lambda v: -v[0])]

    def perches(self, p, toward=None, within=45.0, lane_m=16.0, min_eave=1.7, max_eave=4.3):
        w = self.w
        out = []
        for b in w.buildings:
            if b["kind"] not in LOW_ROOFS or not min_eave <= b["eave"] <= max_eave or dist(p, b["c"]) > within + 10.0:
                continue
            lanes = w.lane_near(b["c"], lane_m)
            for pi, (pp, dr, h) in enumerate(b["pipes"]):
                if not (dr[0] or dr[1]):
                    continue
                stand = off(pp, dr, 0.98)
                if dist(p, stand) > within or not w.free(stand) or w.fence_hit(pp, off(pp, dr, 1.7)) or not w.open_view(off(pp, dr, 0.2), off(pp, dr, 1.7)):
                    continue
                roof = off(pp, dr, -1.5)
                if not ring_has(b["ring"], roof):
                    roof = [(pp[0] + b["c"][0]) * 0.5, (pp[1] + b["c"][1]) * 0.5]
                ident = f"b{b['i']}p{pi}"
                cost = dist(p, stand) + (lanes[0][0] * 0.5 if lanes else 30.0) + (0.4 * detour(p, stand, toward) if toward else 0.0)
                cost += (10.0 if w.fence_hit(p, stand) else 0.0) + self.mem.weight("perch", ident)
                out.append({"id": ident, "cost": cost, "pipe": list(pp), "stand": stand, "top": max(1.2, (h or b["eave"]) - 0.14), "roof": roof, "ring": b["ring"], "c": b["c"],
                            "lanes": [ln[2] for ln in lanes], "lane_at": lanes[0][1] if lanes else None})
        return sorted((c for c in out if c["cost"] < 1.0e5), key=lambda c: c["cost"])

    def descent(self, perch, toward=None):
        w = self.w
        ring, c = perch["ring"], perch["c"]
        best = None
        for a, b in zip(ring, ring[1:] + ring[:1]):
            ln = dist(a, b)
            if ln < 1.6:
                continue
            mid = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5]
            n = [-(b[1] - a[1]) / ln, (b[0] - a[0]) / ln]
            if (mid[0] - c[0]) * n[0] + (mid[1] - c[1]) * n[1] < 0.0:
                n = [-n[0], -n[1]]
            land = off(mid, n, 1.5)
            if not w.free(land, pad=0.5) or w.fence_hit(mid, off(mid, n, 2.4)) or w.road_at(land) or not w.open_view(off(mid, n, 0.15), off(mid, n, 2.4)):
                continue
            cost = (dist(land, toward) if toward else 0.0) + (8.0 if w.lane_near(land, 3.0) else 0.0)
            if best is None or cost < best[0]:
                best = (cost, {"inn": off(mid, n, -0.7), "out": off(mid, n, 1.6), "land": land})
        if best:
            return best[1]
        n = unit(perch["roof"], perch["stand"])
        return {"inn": perch["roof"], "out": off(perch["stand"], n, 0.8), "land": perch["stand"]}

    def fence_hops(self, p, goal, within=35.0, min_h=1.1, max_h=2.4):
        w = self.w
        out = []
        for br in w.barriers:
            if not min_h <= br["height"] <= max_h:
                continue
            run = 0.0
            for a, b in zip(br["line"], br["line"][1:]):
                ln = dist(a, b)
                if ln >= 2.4 and seg_near(p, a, b)[0] <= within:
                    n0 = [-(b[1] - a[1]) / ln, (b[0] - a[0]) / ln]
                    for k in range(int((ln - 2.0) // 1.5) + 1):
                        t = 1.0 + k * 1.5
                        if any(g.get("from", 0.0) - 0.7 <= run + t <= g.get("to", 0.0) + 0.7 for g in br["gates"]):
                            continue
                        q = [a[0] + (b[0] - a[0]) * t / ln, a[1] + (b[1] - a[1]) * t / ln]
                        n = n0 if (q[0] - p[0]) * n0[0] + (q[1] - p[1]) * n0[1] > 0.0 else [-n0[0], -n0[1]]
                        near, far = off(q, n, -1.1), off(q, n, 1.3)
                        if dist(p, near) > within or dist(far, goal) >= dist(near, goal):
                            continue
                        if not w.free(near) or not w.free(far) or not w.open_view(near, far) or w.road_at(near) or w.road_at(far):
                            continue
                        ident = f"f{br['i']}@{round(q[0])},{round(q[1])}"
                        cost = detour(p, near, goal) + 0.3 * dist(p, near) + (12.0 if w.fence_hit(p, near) or not w.open_view(p, near) else 0.0) + self.mem.weight("hop", ident)
                        out.append({"id": ident, "cost": cost, "near": near, "far": far, "height": br["height"]})
                run += ln
        return sorted((c for c in out if c["cost"] < 1.0e5), key=lambda c: c["cost"])

    def tree_dens(self, p, toward=None, within=120.0, kinds=TREE_DENS, vacant=None, road_m=7.0):
        w = self.w
        out = []
        for di, den in enumerate(w.dens):
            src = str(den.get("from") or "")
            if den.get("kind") not in kinds or not src.startswith("tree:"):
                continue
            ti = int(src.split(":")[1])
            if ti >= len(w.tree_list):
                continue
            tree = w.tree_list[ti]
            trunk = tree["p"]
            d = dist(p, trunk)
            if d > within or tree.get("height", 0) < 5.0 or tree.get("trunk", 0) < 0.2:
                continue
            if vacant is not None and d <= 85.0 and di not in vacant:
                continue
            cost = d + (0.5 * detour(p, trunk, toward) if toward else 0.0) + (35.0 if w.road_within(trunk, road_m) else 0.0) + kinds.index(den["kind"]) * 8.0 + self.mem.weight("den", di)
            out.append({"id": di, "cost": cost, "trunk": list(trunk), "z": den.get("z", 0.0), "kind": den["kind"], "height": tree.get("height", 0.0)})
        return sorted((c for c in out if c["cost"] < 1.0e5), key=lambda c: c["cost"])

    def thing_at(self, p, kinds=None, m=0.8):
        best = None
        for ti, t in enumerate(self.w.things):
            if kinds and t.get("kind") not in kinds:
                continue
            d = dist(p, t["p"])
            if d <= m and (best is None or d < best[0]):
                best = (d, ti)
        return best[1] if best else None

    def foods(self, p, toward=None, kinds=("home_bin", "pet_bowl"), within=90.0, rank=False):
        w = self.w
        out = []
        for ti, t in enumerate(w.things):
            if t.get("kind") not in kinds or (t.get("stock") or 0) <= 0:
                continue
            d = dist(p, t["p"])
            if d > within or w.inside(t["p"]):
                continue
            cost = d + (0.6 * detour(p, t["p"], toward) if toward else 0.0) + (15.0 * kinds.index(t["kind"]) if rank else 0.0) + (20.0 if w.road_within(t["p"], 2.0) else 0.0) + self.mem.weight("food", ti)
            out.append({"id": ti, "cost": cost, "p": list(t["p"]), "kind": t["kind"]})
        return sorted((c for c in out if c["cost"] < 1.0e5), key=lambda c: c["cost"])
