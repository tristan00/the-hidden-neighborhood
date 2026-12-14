//! Heights and the ground in 3D: kerb heights, drives meeting the carriageway at a lowered kerb,
//! kerbs stopping at junctions, street grades and cross-falls, dead ends with a turning head,
//! buildings sitting on their ground, garden slopes held by a wall.

use super::scene::{at, at_poly, pt, pts, Scene};
use super::{Check, Def};
use map::claims::matches;
use map::gx::{self, P};
use map::schema::Terrain;
use geo::{Contains, Distance, Euclidean};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct HeightsDef {
    /// a kerb's upstand above this (m) fails
    pub kerb_max: f64,
    /// street grade along the centreline: hard and soft bounds (rise over run)
    pub grade: [f64; 2],
    /// street cross-fall from one carriageway edge to the other: hard and soft bounds
    pub cross_fall: [f64; 2],
    /// a dead end longer than this (m) needs a turning head
    pub turnaround_after: f64,
    /// prop kinds that are turning heads
    pub turning: String,
    /// a building's wall buried or standing clear of the ground by more than this share of a storey:
    /// hard and soft bounds
    pub storeys: [f64; 2],
    /// garden slope (rise over run) no wall holds: hard and soft bounds
    pub garden_slope: [f64; 2],
    /// barrier kinds that hold a slope
    pub retaining: String,
}

pub(crate) fn checks(s: &Scene, d: &Def) -> Vec<Check> {
    let mut out = vec![kerbs(s, d), drive_kerbs(s, d), kerbs_at_junctions(s, d), dead_ends(s, d)];
    out.extend(grades(s, d));
    out.push(building_ground(s, d));
    out.push(garden_slopes(s, d));
    out
}

/// points along a line every `step` m (both ends included)
fn along(l: &[P], step: f64) -> Vec<(P, P)> {
    let len = gx::length(l);
    let n = (len / step).ceil().max(1.0) as usize;
    (0..=n).map(|i| gx::along(l, len * i as f64 / n as f64)).collect()
}

/// kerbs stand between the carriageway and the verge: never below the carriageway, never taller
/// than the bound; a raised surface never below the ground
fn kerbs(s: &Scene, d: &Def) -> Check {
    let h = &d.heights;
    let mut k = Check::new("kerbs within height bounds", format!("hard: a kerb below the carriageway or taller than {} m; a surface lifted below the ground", h.kerb_max));
    for (i, c) in s.map.curbs.iter().enumerate() {
        k.tested += 1;
        if c.height < 0.0 || c.height > h.kerb_max {
            k.failed.push(format!("kerb {i} at {} is {:.3} m high", c.line.first().map(|q| at(pt(*q))).unwrap_or_default(), c.height));
        }
    }
    for (i, f) in s.map.surfaces.iter().enumerate().filter(|(_, f)| f.lift < 0.0) {
        k.failed.push(format!("{} surface {i} at {} lifted {:.3} m", f.kind, at_poly(&gx::poly_of(&f.rings)), f.lift));
    }
    k
}

/// a drive meets the carriageway where the kerb is lowered: a kerb point is at a drive's mouth when
/// the drive lies straight across from it, within the verge and sidewalk of the street beside it
fn drive_kerbs(s: &Scene, d: &Def) -> Check {
    let (c, st) = (&d.common, &d.streets);
    let mut k = Check::new("drives meet the carriageway at a lowered kerb", format!("hard (inferred kerbs) / soft (stated): more than {} m of raised kerb straight across the verge and sidewalk (plus {} m) from a driveway", c.overlap_len, c.touch));
    let g = &s.grid;
    let mut drive = vec![u32::MAX; g.n * g.n];
    let drives: Vec<usize> = s.map.surfaces.iter().enumerate().filter(|(_, f)| matches(Some(&f.kind), &st.driveway)).map(|(i, _)| i).collect();
    for (j, &i) in drives.iter().enumerate() {
        g.cells(&s.map.surfaces[i].rings, |x| drive[x] = j as u32);
    }
    // the widest verge and sidewalk of any street: how far a drive's mouth may lie from its kerb
    let reach = s.map.streets.iter().flat_map(|t| [t.verge[0] + t.sidewalk[0], t.verge[1] + t.sidewalk[1]]).fold(0.0, f64::max) + c.touch;
    let n = (reach / g.cell).ceil() as usize;
    let mut raised = vec![(0usize, false); drives.len()];
    for cb in s.map.curbs.iter().filter(|cb| !cb.lowered) {
        for (p, u) in along(&pts(&cb.line), g.cell) {
            let nrm = gx::perp(u);
            let hit = (0..=n).flat_map(|t| [1.0, -1.0].map(|sg| gx::add(p, gx::mul(nrm, sg * t as f64 * g.cell)))).find_map(|q| g.at(q).map(|x| drive[x]).filter(|j| *j != u32::MAX));
            if let Some(j) = hit {
                raised[j as usize].0 += 1;
                raised[j as usize].1 |= cb.inferred;
            }
        }
    }
    for (j, &i) in drives.iter().enumerate() {
        k.tested += 1;
        let len = raised[j].0 as f64 * g.cell;
        if len > c.overlap_len {
            let txt = format!("driveway {i} at {} meets {:.1} m of raised kerb", at_poly(&gx::poly_of(&s.map.surfaces[i].rings)), len);
            if raised[j].1 { k.failed.push(txt) } else { k.flagged.push(txt) }
        }
    }
    k
}

/// no raised kerb runs across a carriageway (a junction's mouth)
fn kerbs_at_junctions(s: &Scene, d: &Def) -> Check {
    let c = &d.common;
    let mut k = Check::new("kerbs stay off carriageways", format!("hard: more than {} m of raised kerb deeper than {} m inside a carriageway", c.overlap_len, c.stand_slack));
    let step = s.grid.cell;
    for (i, cb) in s.map.curbs.iter().enumerate().filter(|(_, cb)| !cb.lowered) {
        k.tested += 1;
        let hits: Vec<P> = along(&pts(&cb.line), step).into_iter().map(|x| x.0).filter(|p| s.deep.contains(&geo::Point(*p))).collect();
        if hits.len() as f64 * step > c.overlap_len {
            k.failed.push(format!("kerb {i} runs {:.1} m inside a carriageway at {}", hits.len() as f64 * step, at(hits[0])));
        }
    }
    k
}

/// a dead end longer than the bound has a turning head (flagged: the map may not model them)
fn dead_ends(s: &Scene, d: &Def) -> Check {
    let (c, h) = (&d.common, &d.heights);
    let mut k = Check::new("long dead ends have a turning head", format!("soft: a dead end of a street over {} m long with no {} at its end", h.turnaround_after, h.turning));
    let streets = &s.map.streets;
    for (i, t) in streets.iter().enumerate().filter(|(_, t)| t.lanes > 0 && !matches(Some(&t.class), &c.walk_classes)) {
        let l = pts(&t.line);
        if l.len() < 2 || gx::length(&l) <= h.turnaround_after {
            continue;
        }
        for e in [l[0], l[l.len() - 1]] {
            let w = t.half[0].max(t.half[1]);
            if e.x.abs() >= s.half - w || e.y.abs() >= s.half - w {
                continue;
            }
            let joined = streets.iter().enumerate().any(|(j, _)| j != i && Euclidean.distance(&geo::Point(e), &s.strips[j]) <= c.touch);
            if joined {
                continue;
            }
            k.tested += 1;
            let head = s.map.props.iter().any(|p| matches(Some(&p.kind), &h.turning) && gx::dist(pt(p.p), e) <= w + c.touch);
            if !head {
                k.flagged.push(format!("street {} {} ({}) ends at {} with no turning head", t.id, t.name, t.class, at(e)));
            }
        }
    }
    k
}

/// grades along and across each street with traffic lanes, from the map's terrain, measured over
/// one terrain cell (the terrain is flat on each cell's triangles: its own slope)
fn grades(s: &Scene, d: &Def) -> Vec<Check> {
    let h = &d.heights;
    let mut along_k = Check::new("streets within grade bounds", format!("hard: steeper than {} along; soft: steeper than {}", h.grade[0], h.grade[1]));
    let mut across_k = Check::new("streets within cross-fall bounds", format!("hard: falling more than {} across the carriageway; soft: more than {}", h.cross_fall[0], h.cross_fall[1]));
    let Some(tr) = &s.map.terrain else {
        along_k.info.push("no terrain in the map".into());
        across_k.info.push("no terrain in the map".into());
        return vec![along_k, across_k];
    };
    for t in s.map.streets.iter().filter(|t| !t.bridge && t.lanes > 0) {
        let l = pts(&t.line);
        let pts_: Vec<(P, P)> = along(&l, tr.cell).into_iter().filter(|(p, _)| s.inside(*p) && !s.decks.contains(&geo::Point(*p))).collect();
        if pts_.len() < 2 {
            continue;
        }
        along_k.tested += 1;
        across_k.tested += 1;
        let (mut g_worst, mut g_at, mut x_worst, mut x_at) = (0.0f64, pts_[0].0, 0.0f64, pts_[0].0);
        for w in pts_.windows(2) {
            let run = gx::dist(w[0].0, w[1].0);
            if run > 0.0 {
                let g = (tr.at([w[1].0.x, w[1].0.y]) - tr.at([w[0].0.x, w[0].0.y])).abs() / run;
                if g > g_worst {
                    (g_worst, g_at) = (g, w[0].0);
                }
            }
        }
        for (p, u) in &pts_ {
            let n = gx::perp(*u);
            let (a, b) = (gx::add(*p, gx::mul(n, t.half[0])), gx::add(*p, gx::mul(n, -t.half[1])));
            let wd = t.half[0] + t.half[1];
            if wd > 0.0 {
                let x = (tr.at([a.x, a.y]) - tr.at([b.x, b.y])).abs() / wd;
                if x > x_worst {
                    (x_worst, x_at) = (x, *p);
                }
            }
        }
        let grade = |k: &mut Check, v: f64, b: [f64; 2], what: &str, q: P| {
            let txt = format!("street {} {} ({}) {} {:.2} at {}", t.id, t.name, t.class, what, v, at(q));
            if v > b[0] {
                k.failed.push(txt);
            } else if v > b[1] {
                k.flagged.push(txt);
            }
        };
        grade(&mut along_k, g_worst, h.grade, "climbs", g_at);
        grade(&mut across_k, x_worst, h.cross_fall, "falls across", x_at);
    }
    vec![along_k, across_k]
}

/// the ground under a building's walls, sampled one terrain cell apart
fn wall_ground(tr: &Terrain, rings: &[Vec<[f64; 2]>]) -> Vec<f64> {
    rings.iter().flat_map(|r| along(&pts(r), tr.cell)).map(|(p, _)| tr.at([p.x, p.y])).collect()
}

/// a building stands on the mean ground under its walls: no wall is buried, nor stands clear of the
/// ground, by more than the bound share of one of its storeys (unless storeys below ground are
/// stated, which a buried wall then shows)
fn building_ground(s: &Scene, d: &Def) -> Check {
    let h = &d.heights;
    let mut k = Check::new("buildings sit on their ground", format!("hard: a wall buried or clear of the ground by more than {} storey; soft: more than {}", h.storeys[0], h.storeys[1]));
    let Some(tr) = &s.map.terrain else {
        k.info.push("no terrain in the map".into());
        return k;
    };
    for (bi, b) in s.map.buildings.iter().enumerate() {
        if !s.inside(pt(b.rings.first().and_then(|r| r.first()).copied().unwrap_or([s.half * 2.0, 0.0]))) {
            continue;
        }
        let gs = wall_ground(tr, &b.rings);
        if gs.is_empty() || b.eave <= b.base {
            continue;
        }
        k.tested += 1;
        let mean = gs.iter().sum::<f64>() / gs.len() as f64;
        let (lo, hi) = gs.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, z), v| (a.min(*v), z.max(*v)));
        let storey = (b.eave - b.base) / b.levels.max(1.0);
        let below = b.levels_underground.unwrap_or(0.0) > 0.0;
        let buried = hi - mean;
        let clear = mean - lo;
        let mut judge = |v: f64, what: &str| {
            let txt = format!("building {} ({}) at {}: a wall {what} by {:.1} m (storey {:.1} m)", b.id, b.class, at_poly(&s.bpolys[bi]), v, storey);
            if v > h.storeys[0] * storey {
                k.failed.push(txt);
            } else if v > h.storeys[1] * storey {
                k.flagged.push(txt);
            }
        };
        if !below {
            judge(buried, "buried");
        }
        judge(clear, "clear of the ground");
    }
    k
}

/// the ground of a house lot is no steeper than the bound where no wall or building holds it: per
/// terrain cell, the slope of the cell's ground, held when a retaining barrier or a building lies
/// within one cell
fn garden_slopes(s: &Scene, d: &Def) -> Check {
    let h = &d.heights;
    let mut k = Check::new("garden slopes are held by a wall", format!("hard: ground steeper than {} with no wall or building within a terrain cell; soft: steeper than {}", h.garden_slope[0], h.garden_slope[1]));
    let Some(tr) = &s.map.terrain else {
        k.info.push("no terrain in the map".into());
        return k;
    };
    let walls: Vec<Vec<P>> = s.map.barriers.iter().filter(|b| matches(Some(&b.kind), &h.retaining)).map(|b| pts(&b.line)).collect();
    let z = |i: usize, j: usize| tr.z[j * tr.nx + i] as f64;
    for (li, l) in s.map.lots.iter().enumerate().filter(|(_, l)| l.house.is_some()) {
        let m = &s.lot_polys[li];
        let Some(bb) = geo::BoundingRect::bounding_rect(m) else { continue };
        let blds = gx::parts_near(&s.blds, m);
        let (i0, i1) = (((bb.min().x - tr.x0) / tr.cell).floor().max(0.0) as usize, (((bb.max().x - tr.x0) / tr.cell).ceil() as usize).min(tr.nx - 1));
        let (j0, j1) = (((bb.min().y - tr.y0) / tr.cell).floor().max(0.0) as usize, (((bb.max().y - tr.y0) / tr.cell).ceil() as usize).min(tr.ny - 1));
        let mut worst: Option<(f64, P)> = None;
        let mut any = false;
        for j in j0..j1 {
            for i in i0..i1 {
                let p = P { x: tr.x0 + (i as f64 + 0.5) * tr.cell, y: tr.y0 + (j as f64 + 0.5) * tr.cell };
                if !m.contains(&geo::Point(p)) || blds.contains(&geo::Point(p)) {
                    continue;
                }
                any = true;
                let gx_ = (z(i + 1, j) + z(i + 1, j + 1) - z(i, j) - z(i, j + 1)) / (2.0 * tr.cell);
                let gy_ = (z(i, j + 1) + z(i + 1, j + 1) - z(i, j) - z(i + 1, j)) / (2.0 * tr.cell);
                let slope = gx_.hypot(gy_);
                if slope <= h.garden_slope[1] || worst.is_some_and(|w| w.0 >= slope) {
                    continue;
                }
                let held = Euclidean.distance(&geo::Point(p), &blds) <= tr.cell || walls.iter().any(|w| w.len() >= 2 && gx::line_dist(p, w) <= tr.cell);
                if !held {
                    worst = Some((slope, p));
                }
            }
        }
        if !any {
            continue;
        }
        k.tested += 1;
        if let Some((v, p)) = worst {
            let txt = format!("lot {} at {}: ground slope {:.2} at {} with no wall", l.id, at_poly(m), v, at(p));
            if v > h.garden_slope[0] { k.failed.push(txt) } else { k.flagged.push(txt) }
        }
    }
    k
}
