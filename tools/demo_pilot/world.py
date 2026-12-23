import hashlib
import json
import math
from pathlib import Path

BIN_THINGS = ("home_bin", "trash_can", "street_bin")
ROAD_CLASSES = ("residential", "tertiary", "secondary", "primary", "living_street", "link")
LANE_CLASSES = ("alley", "service", "pedestrian", "footway", "path")


def seg_near(p, a, b):
    vx, vy = b[0] - a[0], b[1] - a[1]
    t = max(0.0, min(1.0, ((p[0] - a[0]) * vx + (p[1] - a[1]) * vy) / ((vx * vx + vy * vy) or 1.0)))
    q = [a[0] + vx * t, a[1] + vy * t]
    return math.hypot(p[0] - q[0], p[1] - q[1]), q


def ring_has(ring, p):
    hit = False
    for (ax, ay), (bx, by) in zip(ring, ring[1:] + ring[:1]):
        if (ay > p[1]) != (by > p[1]) and p[0] < (bx - ax) * (p[1] - ay) / ((by - ay) or 1e-9) + ax:
            hit = not hit
    return hit


def _seg_hit(a, b, c, d):
    def cross(o, p, q):
        return (p[0] - o[0]) * (q[1] - o[1]) - (p[1] - o[1]) * (q[0] - o[0])
    d1, d2 = cross(c, d, a), cross(c, d, b)
    d3, d4 = cross(a, b, c), cross(a, b, d)
    return ((d1 > 0) != (d2 > 0)) and ((d3 > 0) != (d4 > 0))


class World:
    def __init__(self, map_json):
        raw = Path(map_json).read_bytes()
        self.map_id = hashlib.md5(raw).hexdigest()[:16]
        self.name = Path(map_json).parent.name
        m = json.loads(raw.decode("utf-8"))
        self.segs = []
        self.polys = []
        self.buildings = []
        for bi, b in enumerate(m.get("buildings", [])):
            rings = b.get("rings") or []
            if rings and len(rings[0]) >= 3:
                ring = rings[0]
                if ring[0] == ring[-1]:
                    ring = ring[:-1]
                self.polys.append(ring)
                self.segs += list(zip(ring, ring[1:] + ring[:1]))
                pipes = [(e["p"], e.get("dir") or [0.0, 0.0], (e.get("size") or [0, 0, 0])[2]) for e in b.get("elements") or [] if e.get("kind") == "downpipe"]
                self.buildings.append({"i": bi, "kind": b.get("kind"), "ring": ring, "eave": b.get("eave") or 0.0, "pipes": pipes,
                                       "c": [sum(q[0] for q in ring) / len(ring), sum(q[1] for q in ring) / len(ring)]})
        self.lanes = [(s["line"], s.get("name") or s.get("class")) for s in m.get("streets", []) if s.get("class") in LANE_CLASSES and len(s.get("line") or []) >= 2]
        self.tree_list = m.get("trees", [])
        self.barriers = [{"i": i, "line": r["line"], "height": r.get("height", 0), "gates": r.get("gates") or []} for i, r in enumerate(m.get("barriers", []))
                         if r.get("kind") != "hedge" and len(r.get("line") or []) >= 2]
        self.dens = []
        self.kingdoms = []
        self.things = []
        self.roads = []
        for s in m.get("streets", []):
            if s.get("class") in ROAD_CLASSES and len(s.get("line") or []) >= 2:
                half = max(s.get("half") or [3.0])
                line = s["line"]
                xs = [q[0] for q in line]
                ys = [q[1] for q in line]
                self.roads.append((line, half, s.get("name") or s.get("class"), (min(xs) - half, min(ys) - half, max(xs) + half, max(ys) + half)))
        self.walls = list(self.segs)
        self.wall_boxes = [(min(a[0], b[0]), min(a[1], b[1]), max(a[0], b[0]), max(a[1], b[1])) for a, b in self.walls]
        self.fences = []
        for r in m.get("barriers", []):
            line = r.get("line") or []
            if r.get("height", 0) >= 0.6 and r.get("see_through", 0) < 0.5:
                self.segs += list(zip(line, line[1:]))
            if r.get("height", 0) >= 0.6 and r.get("kind") != "hedge":
                self.fences += [(a, b, r.get("height", 0)) for a, b in zip(line, line[1:])]
        self.hedges = [(a, b) for r in m.get("barriers", []) if r.get("kind") == "hedge" for a, b in zip(r.get("line") or [], (r.get("line") or [])[1:])]
        self.blobs = []
        self.trees = []
        self.trunks = []
        for t in m.get("trees", []):
            if t.get("height", 0) >= 1.5:
                self.blobs.append((t["p"][0], t["p"][1], max(0.25, t.get("trunk", 0.3) * 0.5 + 0.15)))
                self.trees.append((t["p"][0], t["p"][1], t.get("height", 0)))
                if t.get("height", 0) >= 6.0 and t.get("trunk", 0) >= 0.25:
                    self.trunks.append((t["p"][0], t["p"][1], t.get("crown_base", 3.0)))
        for pr in m.get("props", []):
            if pr.get("kind") in ("bin", "wheelie_bin"):
                self.blobs.append((pr["p"][0], pr["p"][1], 0.45))
            elif pr.get("kind") in ("car", "truck", "van", "dumpster") and pr.get("height", 0) >= 0.8:
                ln = float((pr.get("attrs") or {}).get("length", 4.0) or 4.0)
                yaw = pr.get("yaw", 0.0)
                for k in (-0.33, 0.0, 0.33):
                    self.blobs.append((pr["p"][0] + math.cos(yaw) * ln * k, pr["p"][1] + math.sin(yaw) * ln * k, 1.0 if ln > 2.5 else 0.5))
        game = Path(map_json).parent / "game.json"
        if game.exists():
            g = json.loads(game.read_text(encoding="utf-8"))
            self.dens = g.get("dens", [])
            self.kingdoms = g.get("kingdoms", [])
            self.things = g.get("things", [])
            for t in g.get("things", []):
                if t.get("kind") in BIN_THINGS:
                    self.blobs.append((t["p"][0], t["p"][1], 0.45))
        self.boxes = [(min(a[0], b[0]), min(a[1], b[1]), max(a[0], b[0]), max(a[1], b[1])) for a, b in self.segs]
        self.leafy = []
        for sh in m.get("shrubs", []):
            ring = (sh.get("rings") or [[]])[0]
            if sh.get("height", 0) >= 0.9 and len(ring) >= 3:
                self.leafy += list(zip(ring, ring[1:] + ring[:1]))
        self.leafy_boxes = [(min(a[0], b[0]), min(a[1], b[1]), max(a[0], b[0]), max(a[1], b[1])) for a, b in self.leafy]

    def clear(self, a, b):
        x0, y0, x1, y1 = min(a[0], b[0]), min(a[1], b[1]), max(a[0], b[0]), max(a[1], b[1])
        for (c, d), (bx0, by0, bx1, by1) in zip(self.segs, self.boxes):
            if bx1 < x0 or bx0 > x1 or by1 < y0 or by0 > y1:
                continue
            if _seg_hit(a, b, c, d):
                return False
        return True

    def road_at(self, p):
        for line, half, name, (x0, y0, x1, y1) in self.roads:
            if not (x0 <= p[0] <= x1 and y0 <= p[1] <= y1):
                continue
            for a, b in zip(line, line[1:]):
                vx, vy = b[0] - a[0], b[1] - a[1]
                t = max(0.0, min(1.0, ((p[0] - a[0]) * vx + (p[1] - a[1]) * vy) / ((vx * vx + vy * vy) or 1.0)))
                if math.hypot(p[0] - a[0] - vx * t, p[1] - a[1] - vy * t) <= half:
                    return name
        return None

    def fence_near(self, p, within):
        best = None
        for c, d, h in self.fences:
            vx, vy = d[0] - c[0], d[1] - c[1]
            ll = vx * vx + vy * vy
            if ll < 1.0:
                continue
            t = max(0.15, min(0.85, ((p[0] - c[0]) * vx + (p[1] - c[1]) * vy) / ll))
            q = [c[0] + vx * t, c[1] + vy * t]
            dq = math.hypot(p[0] - q[0], p[1] - q[1])
            if dq <= within and (best is None or dq < best[0]):
                ln = math.sqrt(ll)
                n = [-vy / ln, vx / ln]
                if (p[0] - q[0]) * n[0] + (p[1] - q[1]) * n[1] > 0.0:
                    n = [-n[0], -n[1]]
                best = (dq, q, n)
        return best

    def open_view(self, a, b):
        x0, y0, x1, y1 = min(a[0], b[0]), min(a[1], b[1]), max(a[0], b[0]), max(a[1], b[1])
        for (c, d), (bx0, by0, bx1, by1) in zip(self.walls, self.wall_boxes):
            if bx1 < x0 or bx0 > x1 or by1 < y0 or by0 > y1:
                continue
            if _seg_hit(a, b, c, d):
                return False
        return True

    def fence_hit(self, a, b):
        best = None
        for c, d, h in self.fences:
            if not _seg_hit(a, b, c, d):
                continue
            rx, ry = b[0] - a[0], b[1] - a[1]
            sx, sy = d[0] - c[0], d[1] - c[1]
            den = rx * sy - ry * sx
            if abs(den) < 1e-9:
                continue
            t = ((c[0] - a[0]) * sy - (c[1] - a[1]) * sx) / den
            if best is None or t < best[0]:
                best = (t, [a[0] + rx * t, a[1] + ry * t], (c, d), h)
        return best

    def screened(self, a, b):
        x0, y0, x1, y1 = min(a[0], b[0]), min(a[1], b[1]), max(a[0], b[0]), max(a[1], b[1])
        for (c, d), (bx0, by0, bx1, by1) in zip(self.leafy, self.leafy_boxes):
            if bx1 < x0 or bx0 > x1 or by1 < y0 or by0 > y1:
                continue
            if _seg_hit(a, b, c, d):
                return True
        return False

    def view(self, a, b, pad=0.2, leaves=False):
        if not self.clear(a, b):
            return False
        if leaves and self.screened(a, b):
            return False
        dx, dy = b[0] - a[0], b[1] - a[1]
        ll = dx * dx + dy * dy
        if ll < 1e-6:
            return True
        for cx, cy, r in self.blobs:
            if abs(cx - a[0]) > 40 and abs(cx - b[0]) > 40:
                continue
            t = max(0.0, min(1.0, ((cx - a[0]) * dx + (cy - a[1]) * dy) / ll))
            qx, qy = a[0] + dx * t, a[1] + dy * t
            if (qx - cx) ** 2 + (qy - cy) ** 2 < (r + pad) ** 2:
                return False
        return True

    def inside(self, p):
        for ring in self.polys:
            xs = [q[0] for q in ring]
            ys = [q[1] for q in ring]
            if not (min(xs) <= p[0] <= max(xs) and min(ys) <= p[1] <= max(ys)):
                continue
            if ring_has(ring, p):
                return True
        return False

    def lane_near(self, p, within):
        out = []
        for line, name in self.lanes:
            best = min((seg_near(p, a, b) for a, b in zip(line, line[1:])), key=lambda v: v[0])
            if best[0] <= within:
                out.append((best[0], best[1], line, name))
        return sorted(out, key=lambda v: v[0])

    def road_within(self, p, m):
        for line, half, name, (x0, y0, x1, y1) in self.roads:
            if not (x0 - m <= p[0] <= x1 + m and y0 - m <= p[1] <= y1 + m):
                continue
            if min(seg_near(p, a, b)[0] for a, b in zip(line, line[1:])) <= half + m:
                return name
        return None

    def road_point(self, p, within):
        best = None
        for line, half, name, (x0, y0, x1, y1) in self.roads:
            if not (x0 - within <= p[0] <= x1 + within and y0 - within <= p[1] <= y1 + within):
                continue
            dq, q = min((seg_near(p, a, b) for a, b in zip(line, line[1:])), key=lambda v: v[0])
            if dq <= within and (best is None or dq < best[0]):
                best = (dq, q, name)
        return best

    def cover_dist(self, p, cap=6.0):
        best = cap
        for (c, e), (x0, y0, x1, y1) in zip(self.segs, self.boxes):
            if x1 < p[0] - cap or x0 > p[0] + cap or y1 < p[1] - cap or y0 > p[1] + cap:
                continue
            best = min(best, seg_near(p, c, e)[0])
        return best

    def rays(self, p, reach=28.0, n=24):
        return [self.clear(p, [p[0] + math.sin(math.radians(k * 360.0 / n)) * reach, p[1] + math.cos(math.radians(k * 360.0 / n)) * reach]) for k in range(n)]

    def open_bearing(self, p, reach=28.0, n=24):
        open_ = self.rays(p, reach, n)
        if all(open_) or not any(open_):
            return None
        best = (0, 0)
        start = next(k for k in range(n) if not open_[k])
        run = 0
        for j in range(1, n + 1):
            k = (start + j) % n
            if open_[k]:
                run += 1
                if run > best[0]:
                    best = (run, k)
            else:
                run = 0
        return ((best[1] - (best[0] - 1) / 2.0) * 360.0 / n) % 360.0

    def hedge_between(self, a, b):
        return any(_seg_hit(a, b, c, e) for c, e in self.hedges)

    def free(self, p, pad=0.35, skip=None, skip_r=0.0):
        if self.inside(p):
            return False
        for cx, cy, r in self.blobs:
            if skip and (cx - skip[0]) ** 2 + (cy - skip[1]) ** 2 <= skip_r * skip_r:
                continue
            if (p[0] - cx) ** 2 + (p[1] - cy) ** 2 < (r + pad) ** 2:
                return False
        return True

    def tree_at(self, p, m=1.0):
        near = [t for t in self.trees if (p[0] - t[0]) ** 2 + (p[1] - t[1]) ** 2 <= m * m]
        return min(near, key=lambda t: (p[0] - t[0]) ** 2 + (p[1] - t[1]) ** 2) if near else None

    def blocked(self, p, pad=0.4):
        return any((p[0] - cx) ** 2 + (p[1] - cy) ** 2 < (r + pad) ** 2 for cx, cy, r in self.blobs)

    def open_spot(self, centre, frm, m, step=20.0):
        base = math.degrees(math.atan2(frm[0] - centre[0], frm[1] - centre[1]))
        for k in range(0, int(180 / step) + 1):
            for sgn in ((1,) if k == 0 else (1, -1)):
                b = math.radians(base + sgn * k * step)
                q = [centre[0] + math.sin(b) * m, centre[1] + math.cos(b) * m]
                if not self.inside(q) and self.view(centre, q) and not self.blocked(q):
                    return q
        return None
