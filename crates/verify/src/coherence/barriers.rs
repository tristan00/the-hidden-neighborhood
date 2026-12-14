//! Barriers: off carriageways, sidewalks and water; not across garage aprons; ends that hold on
//! something; no stubs; fenced lots without unexplained gaps; a gate wherever one crosses a walk or
//! a drive.

use super::grid::{DRIVE, WALK};
use super::scene::{at, at_poly, pt, pts, Scene};
use super::{Check, Def};
use map::claims::matches;
use map::grid::Mask;
use map::gx::{self, P};
use map::schema::Barrier;
use geo::{BoundingRect, Contains, Distance, Euclidean, Intersects, MultiPolygon};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BarriersDef {
    /// barrier kinds that may stand across a carriageway
    pub on_road: String,
    /// barrier kinds that are planted (a row standing alone is no fault)
    pub planted: String,
    /// the depth (m) in front of a garage door a car stands on
    pub apron: f64,
    /// a barrier with a free end shorter than this (m) is a stub
    pub stub: f64,
    /// a barrier this close (m) to a lot line runs along it
    pub lot_line_reach: f64,
    /// street classes behind lots: an open lot side onto one is not explained by it
    pub rear_classes: String,
    /// surface kinds people walk across lot lines on, and those vehicles drive across them on
    pub walks: String,
    pub drives: String,
    /// clear width (m) of a walk: a part of a walk or drive narrower than this is no way through
    pub walk_clear: f64,
}

pub(crate) fn checks(s: &Scene, d: &Def) -> Vec<Check> {
    vec![off_carriageways(s, d), off_sidewalks_and_water(s, d), aprons(s, d), ends(s, d), lot_gaps(s, d), gates(s, d)]
}

/// points along a barrier every `step` m, outside its gates: (distance along, point)
fn samples(b: &Barrier, step: f64) -> Vec<(f64, P)> {
    let l = pts(&b.line);
    let len = gx::length(&l);
    let n = (len / step).ceil().max(1.0) as usize;
    (0..n).map(|k| len * (k as f64 + 0.5) / n as f64).filter(|at| !b.gates.iter().any(|g| *at >= g.from && *at <= g.to)).map(|at| (at, gx::along(&l, at).0)).collect()
}

/// a barrier stated or seen stands (its `inferred` marks attributes, not the barrier): its flag
/// points at the surface it disagrees with
fn observed(b: &Barrier) -> bool {
    b.filled_by.is_empty()
}

/// barriers off carriageways, gates and bridge decks aside
fn off_carriageways(s: &Scene, d: &Def) -> Check {
    let c = &d.common;
    let mut k = Check::new("barriers off carriageways", format!("hard: more than {} m outside its gates deeper than {} m inside a carriageway", c.overlap_len, c.stand_slack));
    for (i, b) in s.map.barriers.iter().enumerate() {
        k.tested += 1;
        if matches(Some(&b.kind), &d.barriers.on_road) {
            continue;
        }
        let len = gx::length(&pts(&b.line));
        let n = (len / c.sample).ceil().max(1.0) as f64;
        let on = samples(b, c.sample).iter().filter(|(_, p)| s.deep.contains(&geo::Point(*p)) && !s.decks.contains(&geo::Point(*p))).count() as f64 * len / n;
        if on > c.overlap_len {
            k.failed.push(format!("{} {i} ({}) {:.1} m on a carriageway", b.kind, b.source, on));
        }
    }
    k
}

/// barriers off sidewalks and out of water (beyond the standing slack inside their edge)
fn off_sidewalks_and_water(s: &Scene, d: &Def) -> Check {
    let c = &d.common;
    let mut k = Check::new("barriers off sidewalks and water", format!("hard (filled) / soft (stated or seen): more than {} m deeper than {} m inside a sidewalk band or water", c.overlap_len, c.stand_slack));
    let walks = gx::union_all(&s.sidewalks.iter().map(|x| geo::Buffer::buffer(&x.2, -c.stand_slack)).collect::<Vec<_>>());
    let water = gx::union_all(&s.map.surfaces.iter().filter(|f| matches(Some(&f.kind), &c.water_surfaces)).map(|f| geo::Buffer::buffer(&gx::poly_of(&f.rings), -c.stand_slack)).collect::<Vec<_>>());
    for (i, b) in s.map.barriers.iter().enumerate() {
        k.tested += 1;
        let len = gx::length(&pts(&b.line));
        let step = len / (len / c.sample).ceil().max(1.0);
        let ss = samples(b, c.sample);
        for (what, m) in [("a sidewalk", &walks), ("water", &water)] {
            let hits: Vec<P> = ss.iter().filter(|(_, p)| m.contains(&geo::Point(*p)) && !s.decks.contains(&geo::Point(*p))).map(|x| x.1).collect();
            let on = hits.len() as f64 * step;
            if on > c.overlap_len {
                let txt = format!("{} {i} ({}) {:.1} m on {what} at {}", b.kind, b.source, on, at(hits[0]));
                if observed(b) { k.flagged.push(txt) } else { k.failed.push(txt) }
            }
        }
    }
    k
}

/// no barrier across the apron in front of a garage door (a vehicle gate aside)
fn aprons(s: &Scene, d: &Def) -> Check {
    let (c, bd) = (&d.common, &d.barriers);
    let mut k = Check::new("barriers clear of garage aprons", format!("hard (inferred doors) / soft (stated doors): a barrier crosses the {} m in front of a garage door outside its vehicle gates", bd.apron));
    for b in &s.map.buildings {
        for door in b.doors.iter().filter(|x| matches(Some(&x.kind), &c.garage_doors)) {
            let p = pt(door.p);
            if !s.inside(p) {
                continue;
            }
            k.tested += 1;
            let q = gx::add(p, gx::mul(pt(door.dir), bd.apron));
            for (i, f) in s.map.barriers.iter().enumerate() {
                let l = pts(&f.line);
                let mut along = 0.0;
                for w in l.windows(2) {
                    if let Some((_, u)) = gx::seg_cross(p, q, w[0], w[1]) {
                        let at_ = along + u * gx::dist(w[0], w[1]);
                        if !f.gates.iter().any(|g| g.vehicle && at_ >= g.from && at_ <= g.to) {
                            let txt = format!("{} {i} ({}) crosses the apron of building {}'s garage door at {}", f.kind, f.source, b.id, at(p));
                            if door.inferred || !door.filled_by.is_empty() { k.failed.push(txt) } else { k.flagged.push(txt) }
                        }
                    }
                    along += gx::dist(w[0], w[1]);
                }
            }
        }
    }
    k
}

/// each barrier end holds on something: another barrier, a building, a street's land, a drive or
/// walk, water, a lot corner or the map's edge. A short barrier with a free end is a stub (fails);
/// other free ends, and barriers free at both ends, are flagged (a planted row standing alone aside)
fn ends(s: &Scene, d: &Def) -> Check {
    let (c, bd) = (&d.common, &d.barriers);
    let mut k = Check::new("barrier ends hold on something", format!("hard: a free-ended barrier shorter than {} m; soft: a free end ({} m reach)", bd.stub, c.touch));
    let lines: Vec<Vec<P>> = s.map.barriers.iter().map(|b| pts(&b.line)).collect();
    let corners: Vec<P> = s.map.lots.iter().flat_map(|l| l.rings.iter().flatten()).map(|q| pt(*q)).collect();
    let water = gx::union_all(&s.map.surfaces.iter().filter(|f| matches(Some(&f.kind), &c.water_surfaces)).map(|f| gx::poly_of(&f.rings)).collect::<Vec<_>>());
    let held = |i: usize, p: P| {
        let pp = geo::Point(p);
        p.x.abs() >= s.half - c.touch
            || p.y.abs() >= s.half - c.touch
            || lines.iter().enumerate().any(|(j, l)| j != i && l.len() >= 2 && gx::line_dist(p, l) <= c.touch)
            || Euclidean.distance(&pp, &s.blds) <= c.touch
            || Euclidean.distance(&pp, &s.outer) <= c.touch
            || Euclidean.distance(&pp, &water) <= c.touch
            || corners.iter().any(|q| gx::dist(*q, p) <= c.touch)
            || near_bits(s, p, c.touch, DRIVE | WALK)
    };
    let (mut free, mut lone) = (0, 0);
    for (i, b) in s.map.barriers.iter().enumerate() {
        let l = &lines[i];
        if l.len() < 2 {
            continue;
        }
        k.tested += 1;
        let loose: Vec<P> = [l[0], l[l.len() - 1]].into_iter().filter(|p| !held(i, *p)).collect();
        let len = gx::length(l);
        free += loose.len();
        if loose.is_empty() {
            continue;
        }
        let txt = format!("{} {i} ({}, {:.1} m) {} at {}", b.kind, b.source, len, if loose.len() == 2 { "free at both ends" } else { "has a free end" }, at(loose[0]));
        if len < bd.stub {
            k.failed.push(txt);
        } else if loose.len() == 2 && matches(Some(&b.kind), &bd.planted) {
            continue;
        } else {
            lone += (loose.len() == 2) as usize;
            k.flagged.push(txt);
        }
    }
    k.info.push(format!("{free} free ends, {lone} barriers free at both ends"));
    k
}

/// whether any grid cell within `r` of `p` carries one of `bits`
fn near_bits(s: &Scene, p: P, r: f64, bits: u16) -> bool {
    let g = &s.grid;
    let n = (r / g.cell).ceil() as i64;
    (-n..=n).any(|dx| (-n..=n).any(|dy| g.at(P { x: p.x + dx as f64 * g.cell, y: p.y + dy as f64 * g.cell }).is_some_and(|k| g.bits[k] & bits != 0)))
}

/// a fenced lot with a house: along its line, every stretch between two fenced stretches is
/// explained (a building, a street other than a rear lane, a drive or walk crossing, water, the
/// map's edge). The open side of a fenced garden can be the truth: flagged, never failed
fn lot_gaps(s: &Scene, d: &Def) -> Check {
    let (c, bd) = (&d.common, &d.barriers);
    let mut k = Check::new("fenced lots have no unexplained gap", format!("soft: an open stretch between two barriers along a house lot's line ({} m reach), explained by nothing", bd.lot_line_reach));
    let lines: Vec<(&Barrier, Vec<P>)> = s.map.barriers.iter().map(|b| (b, pts(&b.line))).collect();
    let front = gx::union_all(&s.map.streets.iter().filter(|t| !matches(Some(&t.class), &bd.rear_classes)).map(|t| gx::strip(&pts(&t.line), t.half[0] + t.verge[0] + t.sidewalk[0], t.half[1] + t.verge[1] + t.sidewalk[1])).collect::<Vec<_>>());
    let water = gx::union_all(&s.map.surfaces.iter().filter(|f| matches(Some(&f.kind), &c.water_surfaces)).map(|f| gx::poly_of(&f.rings)).collect::<Vec<_>>());
    for (li, l) in s.map.lots.iter().enumerate().filter(|(_, l)| l.house.is_some()) {
        let Some(r) = l.rings.first() else { continue };
        let ring = pts(r);
        let near: Vec<&(&Barrier, Vec<P>)> = {
            let bb = s.lot_polys[li].bounding_rect();
            lines.iter().filter(|(_, bl)| bl.len() >= 2 && bb.is_some_and(|bb| geo::LineString::new(bl.clone()).bounding_rect().is_some_and(|r| r.intersects(&bb)))).collect()
        };
        let len = gx::length(&ring);
        let n = (len / c.sample).ceil().max(1.0) as usize;
        let lot = &s.lot_polys[li];
        let (blds, front, water) = (gx::parts_near(&s.blds, lot), gx::parts_near(&front, lot), gx::parts_near(&water, lot));
        let mut marks = vec![];
        for j in 0..n {
            let p = gx::along(&ring, len * (j as f64 + 0.5) / n as f64).0;
            let pp = geo::Point(p);
            let fenced = near.iter().any(|(_, bl)| gx::line_dist(p, bl) <= bd.lot_line_reach);
            let explained = !s.inside(p)
                || p.x.abs() >= s.half - c.touch
                || p.y.abs() >= s.half - c.touch
                || Euclidean.distance(&pp, &blds) <= c.touch
                || Euclidean.distance(&pp, &front) <= c.touch
                || Euclidean.distance(&pp, &water) <= c.touch
                || near_bits(s, p, c.touch, DRIVE | WALK);
            marks.push(if fenced { b'F' } else if explained { b'X' } else { b'O' });
        }
        if !marks.contains(&b'F') {
            continue;
        }
        k.tested += 1;
        if !marks.contains(&b'O') {
            continue;
        }
        // runs around the ring, starting at a fenced sample
        let s0 = marks.iter().position(|m| *m == b'F').unwrap_or(0);
        let mut runs: Vec<(u8, usize, usize)> = vec![];
        for j in 0..n {
            let i = (s0 + j) % n;
            match runs.last_mut() {
                Some(r) if r.0 == marks[i] => r.1 += 1,
                _ => runs.push((marks[i], 1, i)),
            }
        }
        let gap = (0..runs.len()).find(|&j| runs[j].0 == b'O' && runs[(j + runs.len() - 1) % runs.len()].0 == b'F' && runs[(j + 1) % runs.len()].0 == b'F');
        if let Some(j) = gap {
            let p = gx::along(&ring, len * (runs[j].2 as f64 + 0.5) / n as f64).0;
            k.flagged.push(format!("lot {} at {}: {:.0} m open between barriers at {}", l.id, at_poly(&s.lot_polys[li]), runs[j].1 as f64 * len / n as f64, at(p)));
        }
    }
    k
}

/// a barrier never cuts a walk or a drive in two without a gate: the surface less the barrier's
/// line (outside its gates; for a drive, outside its vehicle gates) falls into two parts each at
/// least a clear walk wide
fn gates(s: &Scene, d: &Def) -> Check {
    let bd = &d.barriers;
    let mut k = Check::new("barriers across walks and drives have a gate", format!("hard: a barrier splits a {} or {} surface into parts at least {} m wide", bd.walks, bd.drives, bd.walk_clear));
    let cell = s.grid.cell;
    let lines: Vec<(usize, &Barrier, Vec<P>)> = s.map.barriers.iter().enumerate().map(|(i, b)| (i, b, pts(&b.line))).filter(|x| x.2.len() >= 2).collect();
    for (fi, f) in s.map.surfaces.iter().enumerate() {
        let drive = matches(Some(&f.kind), &bd.drives);
        if !drive && !matches(Some(&f.kind), &bd.walks) {
            continue;
        }
        let m: MultiPolygon = gx::poly_of(&f.rings);
        let Some(bb) = m.bounding_rect() else { continue };
        k.tested += 1;
        let crossing: Vec<&(usize, &Barrier, Vec<P>)> = lines.iter().filter(|(_, _, l)| geo::LineString::new(l.clone()).intersects(&m)).collect();
        if crossing.is_empty() {
            continue;
        }
        let margin = bd.walk_clear + cell;
        let (x0, y0) = (bb.min().x - margin, bb.min().y - margin);
        let nx = ((bb.width() + 2.0 * margin) / cell).ceil() as usize;
        let ny = ((bb.height() + 2.0 * margin) / cell).ceil() as usize;
        let mut mask = Mask::empty(nx, ny, x0, y0, cell);
        mask.fill(&m, true);
        let before = mask.shrink(bd.walk_clear / 2.0).parts().len();
        for (_, b, l) in &crossing {
            let len = gx::length(l);
            let steps = (len / (cell * 0.5)).ceil().max(1.0) as usize;
            for j in 0..=steps {
                let at_ = len * j as f64 / steps as f64;
                if b.gates.iter().any(|g| (!drive || g.vehicle) && at_ >= g.from && at_ <= g.to) {
                    continue;
                }
                let p = gx::along(l, at_).0;
                let (i, jj) = (((p.x - x0) / cell) as i64, ((p.y - y0) / cell) as i64);
                if i >= 0 && jj >= 0 && (i as usize) < nx && (jj as usize) < ny {
                    mask.v[jj as usize * nx + i as usize] = false;
                }
            }
        }
        let after = mask.shrink(bd.walk_clear / 2.0).parts().len();
        if after > before {
            let names: Vec<String> = crossing.iter().map(|(i, b, _)| format!("{} {i} ({})", b.kind, b.source)).collect();
            k.failed.push(format!("{} surface {fi} at {} cut by {} with no gate", f.kind, at_poly(&m), names.join(", ")));
        }
    }
    k
}
