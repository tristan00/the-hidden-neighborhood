use super::{Args, Host, Shape, Site, Sites};
use crate::common::{line, p, ring_area};
use geo::{Contains, Distance, Euclidean, Intersects, MultiPolygon, Point, Polygon};
use map::gx::{self, P};
use map::layers::Stair;
use map::schema::Map;

#[derive(Clone, Debug)]
pub struct WindowSpan {
    pub lo: f64,
    pub hi: f64,
    pub sill: f64,
}

#[derive(Clone, Debug)]
pub struct WallSpan {
    pub a: P,
    pub b: P,
    pub u: P,
    pub n: P,
    pub len: f64,
    pub exterior: bool,
    pub blocked: Vec<(f64, f64)>,
    pub windows: Vec<WindowSpan>,
}

#[derive(Clone, Copy, Debug)]
pub struct PlacedBox {
    pub c: P,
    pub face: P,
    pub lat: P,
    pub hw: f64,
    pub hd: f64,
    pub z0: f64,
    pub z1: f64,
    pub rug: bool,
    pub ceiling: bool,
}

pub struct RoomScope {
    pub interior: usize,
    pub level: usize,
    pub room_idx: usize,
    pub group: usize,
    pub z: f64,
    pub ceil_z: f64,
    pub kind: String,
    pub level_kind: String,
    pub class: String,
    pub use_: String,
    pub category: String,
    pub unit: bool,
    pub area: f64,
    pub poly: MultiPolygon,
    pub ring: Vec<P>,
    pub walls: Vec<WallSpan>,
    pub floor_block: MultiPolygon,
    pub door_zones: Vec<PlacedBox>,
    pub occupied: Vec<PlacedBox>,
    pub primary_axis: P,
    pub max_run: f64,
}

fn matches_vals(vals: &[String], v: &str) -> bool {
    let mut has_pos = false;
    let mut pos_ok = false;
    for x in vals {
        if let Some(neg) = x.strip_prefix('!') {
            if neg == v {
                return false;
            }
        } else {
            has_pos = true;
            if x == v || (x == "*" && !v.is_empty()) {
                pos_ok = true;
            }
        }
    }
    !has_pos || pos_ok
}

fn seg_dist(q: P, a: P, b: P) -> (f64, f64) {
    let ab = gx::sub(b, a);
    let len2 = gx::dot(ab, ab);
    if len2 <= 1e-12 {
        return (gx::dist(q, a), 0.0);
    }
    let t = (gx::dot(gx::sub(q, a), ab) / len2).clamp(0.0, 1.0);
    let proj = gx::add(a, gx::mul(ab, t));
    (gx::dist(q, proj), t * len2.sqrt())
}

fn has_wall_backing(a: P, b: P, segs: &[(P, P)], max_d: f64) -> bool {
    let len = gx::dist(a, b);
    if len <= 1e-4 {
        return false;
    }
    let u = gx::norm(gx::sub(b, a));
    let samples = [0.25, 0.5, 0.75];
    let mut hits = 0;
    for t in samples {
        let q = gx::add(a, gx::mul(gx::sub(b, a), t));
        let ok = segs.iter().any(|&(p0, p1)| {
            let sl = gx::dist(p0, p1);
            if sl <= 1e-4 {
                return false;
            }
            let su = gx::norm(gx::sub(p1, p0));
            gx::dot(u, su).abs() >= 0.90 && seg_dist(q, p0, p1).0 <= max_d
        });
        if ok {
            hits += 1;
        }
    }
    hits >= 2
}

fn stair_foot(s: &Stair) -> MultiPolygon {
    let mut path = vec![p(s.from)];
    path.extend(s.via.iter().map(|&q| p(q)));
    path.push(p(s.to));
    let legs: Vec<_> = path.windows(2).map(|w| gx::strip(w, s.width * 0.5 + 0.15, s.width * 0.5 + 0.15)).collect();
    gx::union_all(&legs)
}

fn box_poly(c: P, face: P, hw: f64, hd: f64) -> Polygon {
    let lat = gx::perp(face);
    let c0 = gx::add(gx::add(c, gx::mul(lat, hw)), gx::mul(face, hd));
    let c1 = gx::add(gx::sub(c, gx::mul(lat, hw)), gx::mul(face, hd));
    let c2 = gx::sub(gx::sub(c, gx::mul(lat, hw)), gx::mul(face, hd));
    let c3 = gx::sub(gx::add(c, gx::mul(lat, hw)), gx::mul(face, hd));
    Polygon::new(geo::LineString::from(vec![c0, c1, c2, c3, c0]), vec![])
}

fn obb_overlap(a: &PlacedBox, b: &PlacedBox, pad: f64) -> bool {
    let d = gx::sub(b.c, a.c);
    for ax in [a.lat, a.face, b.lat, b.face] {
        let ra = (gx::dot(a.lat, ax) * a.hw).abs() + (gx::dot(a.face, ax) * a.hd).abs();
        let rb = (gx::dot(b.lat, ax) * b.hw).abs() + (gx::dot(b.face, ax) * b.hd).abs();
        if gx::dot(d, ax).abs() + pad >= ra + rb {
            return false;
        }
    }
    true
}

fn free_intervals(len: f64, cuts: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut sorted = cuts.to_vec();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = vec![];
    let mut cur = 0.0;
    for (lo, hi) in sorted {
        let lo = lo.clamp(0.0, len);
        let hi = hi.clamp(0.0, len);
        if lo > cur + 0.05 {
            out.push((cur, lo));
        }
        cur = cur.max(hi);
    }
    if len > cur + 0.05 {
        out.push((cur, len));
    }
    out
}

fn best_interior_point(poly: &MultiPolygon, ring: &[P], avoid: &MultiPolygon) -> Option<P> {
    if poly.0.is_empty() {
        return None;
    }
    let (mut lo, mut hi) = (ring[0], ring[0]);
    for &q in ring {
        lo = P { x: lo.x.min(q.x), y: lo.y.min(q.y) };
        hi = P { x: hi.x.max(q.x), y: hi.y.max(q.y) };
    }
    let w = (hi.x - lo.x).max(0.2);
    let h = (hi.y - lo.y).max(0.2);
    let step = (w.min(h) / 7.0).clamp(0.25, 0.75);
    let mut best: Option<(P, f64)> = None;
    let mut y = lo.y + step * 0.5;
    while y < hi.y {
        let mut x = lo.x + step * 0.5;
        while x < hi.x {
            let q = P { x, y };
            let gp = Point::from(q);
            if poly.contains(&gp) {
                let mut d = ring.windows(2).map(|w| seg_dist(q, w[0], w[1]).0).fold(f64::INFINITY, f64::min);
                if !avoid.0.is_empty() {
                    if avoid.contains(&gp) {
                        d = -1.0;
                    } else {
                        d = d.min(Euclidean.distance(&gp, avoid));
                    }
                }
                if best.is_none_or(|b| d > b.1) {
                    best = Some((q, d));
                }
            }
            x += step;
        }
        y += step;
    }
    best.filter(|b| b.1 > 0.0).map(|b| b.0)
}

impl RoomScope {
    pub fn build(m: &Map, ii: usize, li: usize, ri: usize, group: usize) -> Option<Self> {
        let it = m.interiors.get(ii)?;
        let lvl = it.levels.get(li)?;
        let room = lvl.rooms.get(ri)?;
        let b = m.buildings.get(it.building)?;
        if room.rings.first().is_none_or(|r| r.len() < 4) {
            return None;
        }
        let ring = line(&room.rings[0]);
        let area = ring_area(&ring).abs();
        let poly = gx::poly_of(&room.rings);
        let z = b.base + lvl.z;
        let ceil_z = lvl.height.max(2.0);
        let outer_segs: Vec<(P, P)> = b
            .rings
            .iter()
            .filter(|r| r.len() >= 2)
            .flat_map(|r| line(r).windows(2).map(|w| (w[0], w[1])).collect::<Vec<_>>())
            .collect();
        let inner_segs: Vec<(P, P)> = lvl
            .walls
            .iter()
            .filter(|w| w.line.len() >= 2)
            .flat_map(|w| line(&w.line).windows(2).map(|s| (s[0], s[1])).collect::<Vec<_>>())
            .collect();
        let mut doors: Vec<(P, f64)> = vec![];
        for d in &lvl.doors {
            if d.rooms.contains(&ri) || Euclidean.distance(&Point::from(p(d.p)), &poly) <= 0.35 {
                doors.push((p(d.p), d.width.max(0.75)));
            }
        }
        for d in &b.doors {
            let dp = p(d.p);
            if Euclidean.distance(&Point::from(dp), &poly) <= 0.65 && z <= b.base + d.height + 0.25 && z + ceil_z >= b.base - 0.25 {
                doors.push((dp, d.width.max(0.8)));
            }
        }
        let mut wall_openings: Vec<(P, f64, f64, bool)> = vec![];
        for o in &b.openings {
            if o.part.is_some() {
                continue;
            }
            let r_pts = match b.rings.get(o.ring) {
                Some(r) if r.len() >= 2 => line(r),
                _ => continue,
            };
            let (Some(&ea), Some(&eb)) = (r_pts.get(o.edge), r_pts.get(o.edge + 1)) else { continue };
            let el = gx::dist(ea, eb);
            if el <= 1e-4 {
                continue;
            }
            let op = gx::add(ea, gx::mul(gx::norm(gx::sub(eb, ea)), o.along));
            if o.sill + o.height < lvl.z - 0.1 || o.sill > lvl.z + lvl.height + 0.1 {
                continue;
            }
            let portal = matches!(o.kind.as_str(), "door" | "garage_door" | "shopfront") || o.sill - lvl.z < 0.35;
            wall_openings.push((op, o.width, o.sill - lvl.z, portal));
        }
        let ccw = ring.windows(2).map(|w| gx::cross(w[0], w[1])).sum::<f64>() > 0.0;
        let mut walls = vec![];
        let mut door_zones = vec![];
        let mut portals: Vec<P> = vec![];
        for (dp, dw) in &doors {
            if let Some((best_n, _)) = ring
                .windows(2)
                .filter_map(|w| {
                    let (a, c) = (w[0], w[1]);
                    let len = gx::dist(a, c);
                    if len <= 1e-4 {
                        return None;
                    }
                    let u = gx::norm(gx::sub(c, a));
                    let n = if ccw { gx::perp(u) } else { gx::mul(gx::perp(u), -1.0) };
                    let d = seg_dist(*dp, a, c).0;
                    Some((n, d))
                })
                .min_by(|x, y| x.1.total_cmp(&y.1))
            {
                let swing = (*dw).max(0.85) + 0.15;
                let center = gx::add(*dp, gx::mul(best_n, swing * 0.45));
                door_zones.push(PlacedBox {
                    c: center,
                    face: best_n,
                    lat: gx::perp(best_n),
                    hw: *dw * 0.5 + 0.18,
                    hd: swing * 0.55,
                    z0: 0.0,
                    z1: 2.2,
                    rug: false,
                    ceiling: false,
                });
                let portal = gx::add(*dp, gx::mul(best_n, 0.45));
                if poly.contains(&Point::from(portal)) {
                    portals.push(portal);
                } else if poly.contains(&Point::from(*dp)) {
                    portals.push(*dp);
                }
            }
        }
        for w in ring.windows(2) {
            let (a, c) = (w[0], w[1]);
            let len = gx::dist(a, c);
            if len < 0.35 {
                continue;
            }
            let u = gx::norm(gx::sub(c, a));
            let n = if ccw { gx::perp(u) } else { gx::mul(gx::perp(u), -1.0) };
            let exterior = has_wall_backing(a, c, &outer_segs, 0.45);
            let interior_backed = has_wall_backing(a, c, &inner_segs, 0.30);
            if !exterior && !interior_backed {
                continue;
            }
            let mut blocked = vec![];
            for (dp, dw) in &doors {
                let (d, s) = seg_dist(*dp, a, c);
                if d <= 0.65 {
                    let pad = *dw * 0.5 + 0.35;
                    blocked.push((s - pad, s + pad));
                }
            }
            let mut windows = vec![];
            for &(op, ow, osill, portal) in &wall_openings {
                let (d, s) = seg_dist(op, a, c);
                if d <= 0.65 {
                    let hw = ow * 0.5 + 0.14;
                    if portal {
                        blocked.push((s - hw - 0.25, s + hw + 0.25));
                    } else {
                        windows.push(WindowSpan { lo: s - hw, hi: s + hw, sill: osill.max(0.0) });
                    }
                }
            }
            walls.push(WallSpan { a, b: c, u, n, len, exterior, blocked, windows });
        }
        let mut block_polys: Vec<MultiPolygon> = vec![];
        for s in &lvl.stairs {
            let fp = stair_foot(s);
            let inter = gx::inter(&fp, &poly);
            if !inter.0.is_empty() {
                block_polys.push(inter);
                let sp = p(s.from);
                if poly.contains(&Point::from(sp)) {
                    portals.push(sp);
                }
            }
        }
        for other in &it.levels {
            for s in other.stairs.iter().filter(|s| s.to_level == li) {
                let fp = stair_foot(s);
                let inter = gx::inter(&fp, &poly);
                if !inter.0.is_empty() {
                    block_polys.push(inter);
                    let sp = p(s.to);
                    if poly.contains(&Point::from(sp)) {
                        portals.push(sp);
                    }
                }
            }
        }
        let pivot = best_interior_point(&poly, &ring, &MultiPolygon(vec![]));
        if portals.len() >= 2 {
            let mut connected = vec![portals[0]];
            for &pt in &portals[1..] {
                let nearest = *connected.iter().min_by(|x, y| gx::dist(**x, pt).total_cmp(&gx::dist(**y, pt))).unwrap();
                let direct_inside = (1..=8).all(|k| {
                    let t = k as f64 / 9.0;
                    poly.contains(&Point::from(gx::add(nearest, gx::mul(gx::sub(pt, nearest), t))))
                });
                if direct_inside {
                    block_polys.push(gx::strip(&[nearest, pt], 0.36, 0.36));
                } else if let Some(piv) = pivot {
                    block_polys.push(gx::strip(&[nearest, piv, pt], 0.36, 0.36));
                }
                connected.push(pt);
            }
        }
        let floor_block = if block_polys.is_empty() { MultiPolygon(vec![]) } else { gx::union_all(&block_polys) };
        let max_run = walls
            .iter()
            .flat_map(|w| free_intervals(w.len, &w.blocked).into_iter().map(|(lo, hi)| hi - lo))
            .fold(0.0, f64::max);
        let primary_axis = walls
            .iter()
            .max_by(|a, c| a.len.total_cmp(&c.len))
            .map(|w| w.n)
            .unwrap_or(P { x: 1.0, y: 0.0 });
        Some(RoomScope {
            interior: ii,
            level: li,
            room_idx: ri,
            group,
            z,
            ceil_z,
            kind: room.kind.clone(),
            level_kind: lvl.kind.clone(),
            class: b.class.clone(),
            use_: b.use_.clone(),
            category: b.business.first().map(|x| x.category.clone()).unwrap_or_default(),
            unit: room.unit.is_some(),
            area,
            poly,
            ring,
            walls,
            floor_block,
            door_zones,
            occupied: vec![],
            primary_axis,
            max_run,
        })
    }

    pub fn host(&self) -> Host {
        Host::Room { interior: self.interior, level: self.level, room: self.room_idx }
    }

    pub fn matches_when(&self, when: &std::collections::BTreeMap<String, Vec<String>>, large: f64, run: f64) -> bool {
        let large_str = if self.area >= large { "yes" } else { "no" };
        let fits_str = if self.max_run >= run + 0.5 { "yes" } else { "no" };
        let unit_str = if self.unit { "yes" } else { "no" };
        when.iter().all(|(k, vals)| {
            let v = match k.as_str() {
                "kind" => self.kind.as_str(),
                "level" => self.level_kind.as_str(),
                "class" => self.class.as_str(),
                "use" => self.use_.as_str(),
                "category" => self.category.as_str(),
                "unit" => unit_str,
                "large" => large_str,
                "fits" => fits_str,
                _ => "",
            };
            matches_vals(vals, v)
        })
    }

    pub fn populate_tags(&self, s: Site, large: f64, run: f64) -> Site {
        s.tag("kind", self.kind.clone())
            .tag("level", self.level_kind.clone())
            .tag("class", self.class.clone())
            .tag("use", self.use_.clone())
            .tag("category", self.category.clone())
            .tag("unit", if self.unit { "yes" } else { "no" })
            .tag("large", if self.area >= large { "yes" } else { "no" })
            .tag("fits", if self.max_run >= run + 0.5 { "yes" } else { "no" })
    }

    pub fn fits_box(&self, c: P, face: P, w: f64, d: f64, z0: f64, z1: f64, rug: bool, ceiling: bool) -> bool {
        if z1 > self.ceil_z + 0.05 {
            return false;
        }
        let hw = w * 0.5;
        let hd = d * 0.5;
        let lat = gx::perp(face);
        let bp = box_poly(c, face, hw.max(0.05), hd.max(0.05));
        if !self.poly.contains(&bp) {
            return false;
        }
        let cand = PlacedBox { c, face, lat, hw, hd, z0, z1, rug, ceiling };
        if !ceiling && !rug {
            if !self.floor_block.0.is_empty() && self.floor_block.intersects(&bp) {
                return false;
            }
            if self.door_zones.iter().any(|dz| obb_overlap(&cand, dz, 0.0)) {
                return false;
            }
        }
        if !ceiling {
            for wspan in &self.walls {
                for win in &wspan.windows {
                    if z1 > win.sill - 0.05 {
                        let (dist, s) = seg_dist(c, wspan.a, wspan.b);
                        let along_span = (gx::dot(lat, wspan.u) * hw).abs() + (gx::dot(face, wspan.u) * hd).abs();
                        let depth_span = (gx::dot(lat, wspan.n) * hw).abs() + (gx::dot(face, wspan.n) * hd).abs();
                        if dist - depth_span < 0.48 && s + along_span > win.lo - 0.12 && s - along_span < win.hi + 0.12 {
                            return false;
                        }
                    }
                }
            }
        }
        for prev in &self.occupied {
            if prev.ceiling != ceiling {
                continue;
            }
            if (rug || prev.rug) && prev.z1 != z1 {
                continue;
            }
            if obb_overlap(&cand, prev, 0.02) {
                return false;
            }
        }
        true
    }

    pub fn record(&mut self, c: P, face: P, w: f64, d: f64, z0: f64, z1: f64, rug: bool, ceiling: bool) {
        self.occupied.push(PlacedBox { c, face, lat: gx::perp(face), hw: w * 0.5, hd: d * 0.5, z0, z1, rug, ceiling });
    }

    pub fn solve_wall(&self, w: f64, d: f64, z0: f64, z1: f64, offset: f64, clear: f64, min_run: f64, prefer_opposite: bool, rug: bool) -> Option<(P, P)> {
        let mut best: Option<(P, P, f64)> = None;
        let wall_off = offset.max(d * 0.5 + 0.02);
        let hw = w * 0.5;
        let extra = (clear * 0.2).clamp(0.05, 0.25);
        for wspan in &self.walls {
            let mut cuts = wspan.blocked.clone();
            if clear > 0.0 {
                for dz in &self.door_zones {
                    let (dist, s) = seg_dist(dz.c, wspan.a, wspan.b);
                    if dist < clear {
                        cuts.push((s - dz.hw - extra, s + dz.hw + extra));
                    }
                }
            }
            for (lo, hi) in free_intervals(wspan.len, &cuts) {
                let run = hi - lo;
                if run < w.max(min_run) + 0.04 {
                    continue;
                }
                let start = lo + hw + 0.02;
                let end = hi - hw - 0.02;
                if end < start {
                    continue;
                }
                let mut candidates = vec![0.5 * (start + end)];
                let span = end - start;
                if span > 0.35 {
                    let steps = (span / 0.35).ceil() as usize;
                    for k in 0..=steps {
                        candidates.push(start + span * (k as f64 / steps as f64));
                    }
                }
                for s in candidates {
                    let c = gx::add(gx::add(wspan.a, gx::mul(wspan.u, s)), gx::mul(wspan.n, wall_off));
                    if !self.fits_box(c, wspan.n, w, d, z0, z1, rug, false) {
                        continue;
                    }
                    let mid = 0.5 * (start + end);
                    let mut score = run * 2.0 - (s - mid).abs() * 0.15;
                    if wspan.exterior {
                        score += 0.5;
                    }
                    let under_win = wspan.windows.iter().any(|win| z1 <= win.sill - 0.05 && s + hw > win.lo && s - hw < win.hi);
                    if under_win {
                        score += 1.0;
                    }
                    if let Some(first_wall) = self.occupied.iter().find(|p| !p.ceiling && !p.rug) {
                        let dp = gx::dot(wspan.n, first_wall.face);
                        if prefer_opposite {
                            score -= dp * 4.0;
                        } else if dp > 0.85 {
                            score -= 1.2;
                        } else if dp.abs() < 0.3 {
                            score += 0.8;
                        }
                    }
                    if best.is_none_or(|b| score > b.2) {
                        best = Some((c, wspan.n, score));
                    }
                }
            }
        }
        best.map(|x| (x.0, x.1))
    }

    pub fn solve_corner(&self, w: f64, d: f64, z0: f64, z1: f64, offset: f64) -> Option<(P, P)> {
        let n = self.ring.len().saturating_sub(1);
        if n < 3 {
            return None;
        }
        let ccw = self.ring.windows(2).map(|w| gx::cross(w[0], w[1])).sum::<f64>() > 0.0;
        let off = offset.max((w * w + d * d).sqrt() * 0.5 + 0.03);
        let mut best: Option<(P, P, f64)> = None;
        for k in 0..n {
            let (prev, v, next) = (self.ring[(k + n - 1) % n], self.ring[k], self.ring[k + 1]);
            let (u0, u1) = (gx::norm(gx::sub(v, prev)), gx::norm(gx::sub(next, v)));
            if (gx::cross(u0, u1) > 0.0) != ccw {
                continue;
            }
            let dir = gx::norm(gx::sub(u1, u0));
            let c = gx::add(v, gx::mul(dir, off));
            if self.fits_box(c, dir, w, d, z0, z1, false, false) {
                let d_door = self.door_zones.iter().map(|dz| gx::dist(c, dz.c)).fold(f64::INFINITY, f64::min);
                if best.is_none_or(|b| d_door > b.2) {
                    best = Some((c, dir, d_door));
                }
            }
        }
        best.map(|x| (x.0, x.1))
    }

    pub fn solve_centre(&self, w: f64, d: f64, z0: f64, z1: f64, ceiling: bool) -> Option<(P, P)> {
        let p0 = if ceiling {
            best_interior_point(&self.poly, &self.ring, &MultiPolygon(vec![]))
        } else {
            best_interior_point(&self.poly, &self.ring, &self.floor_block)
        }?;
        if self.fits_box(p0, self.primary_axis, w, d, z0, z1, false, ceiling) {
            return Some((p0, self.primary_axis));
        }
        let perp = gx::perp(self.primary_axis);
        if self.fits_box(p0, perp, w, d, z0, z1, false, ceiling) {
            return Some((p0, perp));
        }
        None
    }

    pub fn solve_grid(&self, dx: f64, dy: f64, margin: f64, w: f64, d: f64, z0: f64, z1: f64) -> Vec<(P, P)> {
        if dx <= 0.0 || dy <= 0.0 {
            return vec![];
        }
        let v = self.primary_axis;
        let u = gx::perp(v);
        let o = self.ring[0];
        let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for &q in &self.ring {
            let dp = gx::sub(q, o);
            for (k, ax) in [u, v].iter().enumerate() {
                lo[k] = lo[k].min(gx::dot(dp, *ax));
                hi[k] = hi[k].max(gx::dot(dp, *ax));
            }
        }
        let mut out = vec![];
        let mut y = lo[1] + margin + dy * 0.5;
        while y <= hi[1] - margin - dy * 0.5 {
            let mut x = lo[0] + margin + dx * 0.5;
            while x <= hi[0] - margin - dx * 0.5 {
                let c = gx::add(o, gx::add(gx::mul(u, x), gx::mul(v, y)));
                let near_wall = self.ring.windows(2).any(|e| seg_dist(c, e[0], e[1]).0 < margin * 0.55);
                if !near_wall && self.fits_box(c, v, w, d, z0, z1, false, false) {
                    out.push((c, v));
                }
                x += dx;
            }
            y += dy;
        }
        out
    }
}

pub fn sites(m: &Map, a: &Args) -> Option<Sites> {
    if !matches!(a.name, "room_wall" | "room_centre" | "room_corner" | "room_grid") {
        return None;
    }
    let clear = a.f("clear").unwrap_or(0.0);
    let large = a.f("large").unwrap_or(f64::INFINITY);
    let run = a.f("run").unwrap_or(0.0);
    let mut group = 0usize;
    let mut list = vec![];
    for (ii, it) in m.interiors.iter().enumerate() {
        for (li, lvl) in it.levels.iter().enumerate() {
            for ri in 0..lvl.rooms.len() {
                let Some(scope) = RoomScope::build(m, ii, li, ri, group) else { continue };
                group += 1;
                if a.when.is_some_and(|w| !scope.matches_when(w, large, run)) {
                    continue;
                }
                let mut emit_pt = |c: P, dir: P| {
                    let mut s = Site::new(c, dir, scope.group, 1.0);
                    if a.need_tags || a.when.is_none() {
                        s = scope.populate_tags(s, large, run);
                    }
                    s.z = scope.z;
                    s.host = scope.host();
                    list.push(s);
                };
                match a.name {
                    "room_wall" => {
                        if let Some((c, dir)) = scope.solve_wall(0.6, 0.4, 0.0, 0.8, a.offset, clear, run, a.f("opposite").is_some(), false) {
                            emit_pt(c, dir);
                        }
                    }
                    "room_centre" => {
                        if let Some((c, dir)) = scope.solve_centre(0.6, 0.6, 0.0, 0.8, false) {
                            emit_pt(c, dir);
                        }
                    }
                    "room_corner" => {
                        if let Some((c, dir)) = scope.solve_corner(0.6, 0.6, 0.0, 0.8, a.offset) {
                            emit_pt(c, dir);
                        }
                    }
                    _ => {
                        for (c, dir) in scope.solve_grid(a.f("dx").unwrap_or(0.0), a.f("dy").unwrap_or(0.0), a.f("margin").unwrap_or(0.0), 0.6, 0.6, 0.0, 0.8) {
                            emit_pt(c, dir);
                        }
                    }
                }
            }
        }
    }
    Some(Sites { shape: Shape::Point, list })
}
