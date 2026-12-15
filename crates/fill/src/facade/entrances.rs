//! Entrances the map does not hold: the door of a building with none, a second exit where the
//! building code allows only one for fewer dwellings or storeys than it has, a back door where the
//! place's own mapped houses show one, and loading doors on an industrial building with none. Each
//! goes on a run of the ground body's outline not against another building, and is marked filled.

use super::spec::{AddedDoor, Spec};
use super::walls::{self, add, dot, len, mul, sub, Body, Index, Run};
use super::{centroid, door_target, unit, FILLED_BY};
use map::schema::{Door, Map, Pt};

/// where the doors go: the building's ground body, its runs, and which of them are open (long
/// enough for a door and not against a neighbour at door height)
pub struct Ground<'a> {
    pub runs: Vec<Run<'a>>,
    open: Vec<bool>,
    /// whether the run's midpoint and front clearance lie inside the map square
    inside_map: Vec<bool>,
    /// whether the run's midpoint is backed by interior room depth (not a thin wing opened away)
    deep: Vec<bool>,
    /// indices of outer rings (non-hole rings) on the ground body
    outer_rings: Vec<usize>,
}

/// whether segment p-q crosses any barrier in `map` outside its gate spans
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
                // start clear of quantization drift between merged `b.rings` and indexed `b.parts`;
                // any neighbour closer than `party` was already rejected by `index.against` above
                let ray_start = spec.neighbour.party * 0.5;
                for off in [-door_half, 0.0, door_half] {
                    let base = add(p, mul(ax, off));
                    let start = add(base, mul(o, ray_start));
                    let end = add(base, mul(o, clear));
                    // reject runs facing straight into another ring or concave wing of this building
                    if walls::inside(body.rings, start) || walls::inside(body.rings, end) {
                        return false;
                    }
                    // check against all volumes (including concave wings of this building)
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

    /// a door in the middle of the open run facing `target` most squarely (optionally restricted to
    /// one outer ring), preferring runs inside the map square and backed by interior room depth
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

/// the share of the place's houses with mapped entrances that have one facing away from their
/// street (the side a back door is on)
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

/// the doors to add to building `bi`, whose doors (mapped or added) are `doors`
pub fn added(spec: &Spec, map: &Map, bi: usize, g: &Ground, doors: &[Door], back_share: f64, ground_area: f64) -> Vec<Door> {
    let b = &map.buildings[bi];
    let mut out: Vec<Door> = vec![];
    let target = door_target(map, bi);
    // the door of a building with none, plus an entrance for every disconnected outer ring of a
    // multipolygon building that has no door yet
    if doors.is_empty() {
        let size = spec.added_door.get(&b.class).unwrap_or(&spec.added_door["default"]);
        if let Some(d) = target.and_then(|t| g.facing(spec, t, size, 1.0)) {
            out.push(d);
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
    // a second exit: more dwellings a storey, or more storeys, than one exit may serve
    let ex = &spec.exits;
    let entries: Vec<Door> = all(&out).into_iter().filter(|d| spec.door(&d.kind).leaf != "sectional").collect();
    let per_storey = b.units.map(|u| f64::from(u) / b.levels.max(1.0));
    if ex.classes.contains(&b.class) && ex.eras.iter().any(|e| e == spec.era(b.year)) && entries.len() == 1 && (per_storey.is_some_and(|u| u > ex.single_units) || b.levels > ex.single_storeys) {
        let first = entries[0].p;
        // at least the stated share of the outline's diagonal from the first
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
    // a back door, facing away from the street, where the place's mapped houses show one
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
    // loading doors on an industrial building with none: one a dock area of floor, a dock spacing
    // apart, centred on the longest open run
    let ind = &spec.industrial;
    if ind.classes.contains(&b.class) && !all(&out).iter().any(|d| d.kind == ind.door.kind) {
        let want = (ground_area / ind.dock_area).floor();
        if let Some(k) = (0..g.runs.len()).filter(|&k| g.fits(k, ind.door.width, spec)).max_by(|&x, &y| g.runs[x].len().total_cmp(&g.runs[y].len())) {
            let l = g.runs[k].len();
            let fit = ((l - ind.door.width - 2.0 * spec.pier) / ind.dock_spacing).floor() + 1.0;
            let n = want.min(fit);
            for q in 0..n as usize {
                let s = l / 2.0 + (q as f64 - (n - 1.0) / 2.0) * ind.dock_spacing;
                out.push(g.door(k, s, &ind.door));
            }
        }
    }
    out
}
