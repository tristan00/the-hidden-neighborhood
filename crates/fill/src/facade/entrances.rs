use super::spec::{AddedDoor, Spec};
use super::walls::{self, add, dot, len, mul, sub, Body, Index, Run};
use super::{centroid, door_target, unit, FILLED_BY};
use map::schema::{Door, Map, Pt};

pub struct Ground<'a> {
    pub runs: Vec<Run<'a>>,
    open: Vec<bool>,
    inside_map: Vec<bool>,
    deep: Vec<bool>,
    outer_rings: Vec<usize>,
}

fn hits_barrier(map: &Map, p: Pt, q: Pt) -> bool {
    for bar in &map.barriers {
        let mut along = 0.0;
        for w in bar.line.windows(2) {
            let slen = len(sub(w[1], w[0]));
            if let Some((_, u)) = walls::crossing(p, q, w[0], w[1]) {
                let at = along + u * slen;
                let in_gate = bar.gates.iter().any(|g| at >= g.from && at <= g.to);
                if !in_gate {
                    return true;
                }
            }
            along += slen;
        }
    }
    false
}

impl<'a> Ground<'a> {
    pub fn new(spec: &Spec, map: &Map, index: &Index, bi: usize, body: &Body<'a>, height: f64) -> Ground<'a> {
        let runs = walls::runs(body, spec.run_turn);
        let clear = spec.neighbour.door_clearance + spec.neighbour.party;
        let eps = 1.0 / map::units::decimal_scale(map::gx::gd().decimals);
        let half = map.meta.half_size;
        let is_hole = walls::ring_is_hole(body.rings);
        let outer_rings: Vec<usize> = (0..body.rings.len()).filter(|&ri| !is_hole[ri]).collect();
        let in_map = |p: Pt, o: Pt| {
            let far = add(p, mul(o, clear));
            p[0].abs().max(p[1].abs()) <= half - eps && far[0].abs().max(far[1].abs()) <= half - eps
        };
        let mut inside_map = Vec::with_capacity(runs.len());
        let mut deep = Vec::with_capacity(runs.len());
        let open = runs
            .iter()
            .map(|r| {
                let (p, ax, o, _, _) = r.at(r.len() / 2.0);
                inside_map.push(in_map(p, o));
                let dc = spec.neighbour.door_clearance;
                deep.push(
                    [-dc, 0.0, dc].into_iter().all(|s| walls::inside(body.rings, add(add(p, mul(ax, s)), mul(o, -dc))))
                        && walls::inside(body.rings, add(p, mul(o, -dc * 2.0))),
                );
                if is_hole.get(r.ring).copied().unwrap_or(true) {
                    return false;
                }
                if index.against(bi, body.part, add(p, mul(o, spec.neighbour.party)), body.base, body.base + height) {
                    return false;
                }
                let door_half = spec.added_door.get(&map.buildings[bi].class).unwrap_or(&spec.added_door["default"]).width * 0.5;
                let ray_start = spec.neighbour.party * 0.5;
                for off in [-door_half, 0.0, door_half] {
                    let base = add(p, mul(ax, off));
                    let start = add(base, mul(o, ray_start));
                    let end = add(base, mul(o, clear));
                    if walls::inside(body.rings, start) || walls::inside(body.rings, end) {
                        return false;
                    }
                    if index.hit_any(start, end, body.base, body.base + height).is_some() {
                        return false;
                    }
                    if hits_barrier(map, add(base, mul(o, eps)), end) {
                        return false;
                    }
                }
                true
            })
            .collect();
        Ground { runs, open, inside_map, deep, outer_rings }
    }

    fn fits(&self, k: usize, width: f64, spec: &Spec) -> bool {
        self.open[k] && self.runs[k].len() >= width + 2.0 * spec.pier
    }

    fn door(&self, k: usize, s: f64, size: &AddedDoor) -> Door {
        let (p, _, o, _, _) = self.runs[k].at(s);
        Door { p, dir: o, width: size.width, height: size.height, kind: size.kind.clone(), inferred: true, filled_by: FILLED_BY.into() }
    }

    fn facing_ring(&self, spec: &Spec, target: Pt, size: &AddedDoor, sign: f64, ring: Option<usize>) -> Option<Door> {
        (0..self.runs.len())
            .filter(|&k| self.fits(k, size.width, spec) && ring.is_none_or(|ri| self.runs[k].ring == ri))
            .map(|k| {
                let r = &self.runs[k];
                let (p, _, o, _, _) = r.at(r.len() / 2.0);
                (k, self.inside_map[k], self.deep[k], sign * dot(o, unit(sub(target, p))))
            })
            .max_by(|a, b| a.1.cmp(&b.1).then(a.2.cmp(&b.2)).then(a.3.total_cmp(&b.3)))
            .map(|(k, _, _, _)| self.door(k, self.runs[k].len() / 2.0, size))
    }

    fn facing(&self, spec: &Spec, target: Pt, size: &AddedDoor, sign: f64) -> Option<Door> {
        self.facing_ring(spec, target, size, sign, None)
    }
}

pub fn back_share(spec: &Spec, map: &Map) -> f64 {
    let (mut with, mut back) = (0usize, 0usize);
    for (bi, b) in map.buildings.iter().enumerate() {
        let mapped: Vec<&Door> = b.doors.iter().filter(|d| d.filled_by.is_empty()).collect();
        if !spec.back_door.classes.contains(&b.class) || mapped.is_empty() {
            continue;
        }
        let Some(street) = door_target(map, bi) else { continue };
        let toward = unit(sub(street, centroid(&b.rings)));
        with += 1;
        back += usize::from(mapped.iter().any(|d| dot(d.dir, toward) < 0.0));
    }
    if with == 0 { 0.0 } else { back as f64 / with as f64 }
}

pub fn added(spec: &Spec, map: &Map, index: &Index, bi: usize, g: &Ground, doors: &[Door], back_share: f64, ground_area: f64) -> Vec<Door> {
    let b = &map.buildings[bi];
    let mut out: Vec<Door> = vec![];
    let target = door_target(map, bi);
    let is_shop_b = b.shop || !b.business.is_empty() || spec.shopfront.front_only.contains(&b.class) || matches!(b.kind.as_str(), "retail" | "commercial" | "shop" | "supermarket" | "kiosk");
    let commercial_strip = is_shop_b && !matches!(b.class.as_str(), "house" | "apartments") && b.use_ != "residential";
    let main_size = if is_shop_b && b.class != "house" {
        spec.added_door.get("commercial").or_else(|| spec.added_door.get(&b.class)).unwrap_or(&spec.added_door["default"])
    } else {
        spec.added_door.get(&b.class).unwrap_or(&spec.added_door["default"])
    };
    if doors.is_empty() {
        if let Some(d) = target.and_then(|t| g.facing(spec, t, main_size, 1.0)) {
            out.push(d);
        }
    }
    if commercial_strip {
        if let Some(t) = target {
            let existing: Vec<Door> = doors.iter().chain(out.iter()).cloned().collect();
            for (k, run) in g.runs.iter().enumerate() {
                if !g.fits(k, main_size.width, spec) || !g.inside_map[k] {
                    continue;
                }
                let (mid, _, o, _, _) = run.at(run.len() * 0.5);
                if dot(o, unit(sub(t, mid))) <= 0.25 {
                    continue;
                }
                let (lo, hi) = run.straight_span(run.len() * 0.5, spec.shopfront.fascia_depth * 0.5);
                let span = hi - lo;
                if span < 12.0 {
                    continue;
                }
                let n_bays = ((span / 8.0).floor() as usize).clamp(2, 4);
                for qi in 0..n_bays {
                    let s = lo + (qi as f64 + 0.5) * span / n_bays as f64;
                    if s < main_size.width * 0.5 + spec.pier || s > run.len() - main_size.width * 0.5 - spec.pier {
                        continue;
                    }
                    let cand = g.door(k, s, main_size);
                    if existing.iter().chain(out.iter()).any(|d| len(sub(d.p, cand.p)) < 4.0) {
                        continue;
                    }
                    out.push(cand);
                }
            }
        }
    }
    if g.outer_rings.len() > 1 {
        let size = spec.added_door.get(&b.class).unwrap_or(&spec.added_door["default"]);
        let eps = 1.0 / map::units::decimal_scale(map::gx::gd().decimals);
        for &ri in &g.outer_rings {
            let ring_has_door = doors.iter().chain(out.iter()).any(|dr| {
                b.rings.get(ri).is_some_and(|ring| {
                    let r = walls::open(ring);
                    (0..r.len()).any(|i| len(sub(walls::closest(dr.p, r[i], r[(i + 1) % r.len()]).0, dr.p)) <= eps)
                })
            });
            if !ring_has_door {
                if let Some(d) = target.and_then(|t| g.facing_ring(spec, t, size, 1.0, Some(ri))) {
                    out.push(d);
                }
            }
        }
    }
    let all = |out: &[Door]| doors.iter().chain(out.iter()).cloned().collect::<Vec<Door>>();
    let ex = &spec.exits;
    let entries: Vec<Door> = all(&out).into_iter().filter(|d| spec.door(&d.kind).leaf != "sectional").collect();
    let per_storey = b.units.map(|u| f64::from(u) / b.levels.max(1.0));
    if ex.classes.contains(&b.class) && ex.eras.iter().any(|e| e == spec.era(b.year)) && entries.len() == 1 && (per_storey.is_some_and(|u| u > ex.single_units) || b.levels > ex.single_storeys) {
        let first = entries[0].p;
        let r = walls::open(&b.rings[0]);
        let bb = walls::bbox(std::slice::from_ref(&b.rings[0]));
        let apart = ex.apart * len([bb[2] - bb[0], bb[3] - bb[1]]);
        let size = spec.added_door.get(&b.class).unwrap_or(&spec.added_door["default"]);
        let best = (0..g.runs.len())
            .filter(|&k| g.fits(k, size.width, spec))
            .flat_map(|k| {
                let l = g.runs[k].len();
                let m = size.width / 2.0 + spec.pier;
                let in_map = g.inside_map[k];
                [m, l / 2.0, l - m].map(|s| (k, s, in_map, len(sub(g.runs[k].at(s).0, first))))
            })
            .filter(|x| x.3 >= apart)
            .max_by(|a, b| a.2.cmp(&b.2).then(a.3.total_cmp(&b.3)));
        if let (Some((k, s, _, _)), false) = (best, r.is_empty()) {
            out.push(g.door(k, s, size));
        }
    }
    let bd = &spec.back_door;
    if bd.classes.contains(&b.class) && back_share >= 0.5 {
        let size = AddedDoor { kind: bd.kind.clone(), ..spec.added_door.get(&b.class).unwrap_or(&spec.added_door["default"]).clone() };
        let c = centroid(&b.rings);
        let has_back = |ds: &[Door], toward: Pt| ds.iter().any(|d| dot(d.dir, toward) < 0.0);
        if let Some(t) = target {
            let toward = unit(sub(t, c));
            if !has_back(&all(&out), toward) {
                out.extend(g.facing(spec, t, &size, -1.0).filter(|d| dot(d.dir, toward) < 0.0));
            }
        }
    }
    let ind = &spec.industrial;
    if ind.classes.contains(&b.class) && !all(&out).iter().any(|d| d.kind == ind.door.kind) {
        let want = (ground_area / ind.dock_area).floor() as usize;
        let existing = all(&out);
        let mut best = Vec::new();
        let mut best_score = 0.0;
        for (k, run) in g.runs.iter().enumerate().filter(|(k, _)| g.fits(*k, ind.door.width, spec)) {
            let count = ((run.len() - ind.door.width - 2.0 * spec.pier) / ind.dock_spacing).floor() as usize + 1;
            let mut candidates = Vec::new();
            for q in 0..count {
                let s = run.len() * 0.5 + (q as f64 - (count - 1) as f64 * 0.5) * ind.dock_spacing;
                let door = g.door(k, s, &ind.door);
                if existing.iter().any(|d| len(sub(d.p, door.p)) < 0.5 * (d.width + door.width) + spec.pier) {
                    continue;
                }
                if let Some(score) = apron(map, index, &door) {
                    candidates.push((score, (s - run.len() * 0.5).abs(), door));
                }
            }
            candidates.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.total_cmp(&b.1)));
            candidates.truncate(want);
            let score: f64 = candidates.iter().map(|x| x.0).sum();
            if score > best_score {
                best_score = score;
                best = candidates;
            }
        }
        out.extend(best.into_iter().map(|x| x.2));
    }
    out
}

fn apron(map: &Map, index: &Index, door: &Door) -> Option<f64> {
    let axis = [-door.dir[1], door.dir[0]];
    let end = add(door.p, mul(door.dir, 8.0));
    if map.meta.half_size > 0.0 && end[0].abs().max(end[1].abs()) > map.meta.half_size {
        return None;
    }
    if map.trees.iter().any(|tree| len(sub(tree.p, walls::closest(tree.p, door.p, end).0)) < door.width * 0.5 + 0.25) {
        return None;
    }
    for off in [-0.5, 0.0, 0.5] {
        let delta = mul(axis, off * door.width);
        let start = add(add(door.p, delta), mul(door.dir, 0.15));
        let stop = add(end, delta);
        if index.hit_any(start, stop, 0.0, door.height).is_some() || hits_barrier(map, start, stop) {
            return None;
        }
        if map.rails.iter().any(|r| r.line.windows(2).any(|w| walls::crossing(start, stop, w[0], w[1]).is_some())) {
            return None;
        }
        if let Some(t) = &map.terrain {
            let z = t.at(start);
            if [0.35, 0.7, 1.0].iter().any(|f| (t.at(add(start, mul(sub(stop, start), *f))) - z).abs() > 0.35 + f * 0.8) {
                return None;
            }
        }
    }
    let mut score = 1.0;
    for d in [2.0, 4.0, 6.0, 8.0] {
        let p = add(door.p, mul(door.dir, d));
        if map.shrubs.iter().any(|sh| walls::inside(&sh.rings, p)) {
            return None;
        }
        if map.surfaces.iter().any(|s| matches!(s.kind.as_str(), "asphalt" | "concrete" | "driveway" | "parking" | "gravel" | "paved") && walls::inside(&s.rings, p)) {
            score += 0.5;
        }
    }
    Some(score)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loading_apron_cannot_cross_a_fence_or_rail_line() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut m = Map::default();
        let index = Index::new(&m.buildings);
        let door = Door { p: [0., 0.], dir: [0., 1.], width: 2.74, height: 3.05, kind: "loading".into(), inferred: true, filled_by: FILLED_BY.into() };
        assert!(apron(&m, &index, &door).is_some());
        let line = vec![[-4., 6.], [4., 6.]];
        m.barriers.push(map::schema::Barrier { line: line.clone(), ..Default::default() });
        assert!(apron(&m, &index, &door).is_none());
        m.barriers.clear();
        m.rails.push(map::schema::Rail { kind: "rail".into(), line, gauge: 1.435, in_street: false, inferred: false });
        assert!(apron(&m, &index, &door).is_none());
    }
}
