//! fill/interior/rooms: each level of each interior cut into rooms, in the building's plan frame
//! (its front door's wall). The programme comes from the building's layout (defs/fill/interior/
//! rooms.toml): a house is one dwelling over its storeys, sized from the floor-plan corpus by its
//! floor area; flats are dwellings off a shared corridor, each then cut like a small house; shops,
//! offices, schools and halls get the rooms their layout lists. Basements, crawlspaces and attics
//! are one open room. A stair hall is kept at the same place on every storey of a building with a
//! stair; inner walls are the lines where rooms meet away from the outer walls.

use super::access;
use super::partition::{self, Params, Piece, Skeleton};
use super::programme::{self, Def, Want};
use super::{geom, stairs, FloorPlans, Frame};
use crate::Ctx;
use anyhow::Result;
use geo::MultiPolygon;
use map::gx;
use map::layers::{InnerWall, Interior, Room};
use map::schema::{Building, Pt};
use rayon::prelude::*;
use std::collections::BTreeSet;

pub const NAME: &str = "interior/rooms";

/// the sizes plans are cut to, from the corpus
pub fn params(d: &Def, fp: &FloorPlans) -> Result<Params> {
    Ok(Params { corridor: fp.kind(&d.corridor_kind)?.width_p50, depth: fp.kind(&d.depth_kind)?.short_p10, entry: fp.door.inner_p50 + 2.0 * d.door_side, sliver: fp.kind(&d.sliver_kind)?.short_p10, max_depth: f64::INFINITY, rect_fill: d.rect_fill })
}

/// counts for the ledger
#[derive(Default)]
struct Tally {
    rooms: usize,
    dwellings: usize,
    left: usize,
    cores: usize,
    no_access: usize,
    garages: usize,
}

pub fn run(c: &mut Ctx) -> Result<()> {
    let d = Def::load()?;
    let fp = FloorPlans::load()?;
    let sd: stairs::Def = super::connect::Def::load()?.stair;
    let levels_def = super::levels::Def::load()?;
    let p = params(&d, &fp)?;
    let mut its = std::mem::take(&mut c.map.interiors);
    let drives: Vec<([f64; 4], MultiPolygon)> = c
        .map
        .surfaces
        .iter()
        .filter(|s| s.filled_by.is_empty() && d.garage.drive.contains(&s.kind))
        .map(|s| {
            let poly = gx::poly_of(&s.rings);
            (geom::bbox(&poly), poly)
        })
        .collect();
    // a lot whose garage stands apart has its car there: no garage inside its house
    let detached: std::collections::BTreeSet<usize> = c.map.lots.iter().filter(|l| l.buildings.iter().any(|k| c.map.buildings.get(*k).is_some_and(|g| d.layout_of(g).0 == d.garage.detached))).flat_map(|l| l.buildings.iter().copied()).collect();
    let buildings = &c.map.buildings;
    let tallies: Vec<Tally> = its
        .par_iter_mut()
        .map(|it| -> Result<Tally> {
            let mut t = Tally::default();
            let b = &buildings[it.building];
            let Some(f) = Frame::of(b) else { return Ok(t) };
            let drive = if detached.contains(&it.building) { None } else { drive_at(b, &drives, d.garage.reach) }.map(|(q, n)| (f.local(q), [n[0] * f.u[0] + n[1] * f.u[1], n[0] * f.v[0] + n[1] * f.v[1]]));
            plan_building(it, b, &f, drive, &d, &fp, &sd, &levels_def, &p, &mut t)?;
            Ok(t)
        })
        .collect::<Result<_>>()?;
    let mut t = Tally::default();
    for x in tallies {
        t.rooms += x.rooms;
        t.dwellings += x.dwellings;
        t.left += x.left;
        t.cores += x.cores;
        t.no_access += x.no_access;
        t.garages += x.garages;
    }
    c.map.interiors = its;
    c.ledger.infer("interiors: rooms (fill/interior/rooms)", t.rooms);
    c.ledger.infer("interiors: dwellings laid out from the floor-plan corpus", t.dwellings);
    c.ledger.infer("interiors: stair halls kept on every storey", t.cores);
    c.ledger.infer("interiors: integral garages where a mapped drive meets a house", t.garages);
    if t.no_access > 0 {
        c.ledger.gap("interiors: dwellings no shared hall could be cut to", format!("{}", t.no_access));
    }
    if t.left > 0 {
        c.ledger.gap("interiors: rooms of a programme no strip had floor left for", format!("{}", t.left));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn plan_building(it: &mut Interior, b: &Building, f: &Frame, drive: Option<(Pt, Pt)>, d: &Def, fp: &FloorPlans, sd: &stairs::Def, levels_def: &super::levels::Def, p: &Params, t: &mut Tally) -> Result<()> {
    let (_, layout) = d.layout_of(b);
    // rooms lit from one side are kept within a multiple of the storey's clear height deep
    let tall = it.levels.iter().filter(|l| l.kind == "storey").map(|l| l.height).fold(0.0, f64::max);
    let p = &Params { max_depth: d.max_depth_per_height * tall, ..*p };
    let floors: Vec<MultiPolygon> = it.levels.iter().map(|l| f.to_local(&gx::poly_of(&l.outline))).collect();
    let storeys: Vec<usize> = (0..it.levels.len()).filter(|i| it.levels[*i].kind == "storey").collect();
    let Some(&first) = storeys.first() else { return Ok(()) };
    let entry: Option<Pt> = b.doors.first().map(|dr| f.local(dr.p));
    let hall_share = fp.kind(&d.corridor_kind)?.area_p50 / fp.dwelling.median_area;
    let house = layout.dwelling.as_deref() == Some("building");
    let flats = layout.dwelling.as_deref() == Some("storey");
    let business = !b.business.is_empty() || b.shop;
    let depth_row = layout.row.as_deref() == Some("depth");
    // what each storey asks for
    let caps: Vec<f64> = storeys.iter().map(|i| geom::area(&floors[*i]) * (1.0 - hall_share)).collect();
    let mut wants: Vec<Vec<Want>> = if house {
        t.dwellings += 1;
        programme::house(&caps, fp, d, b)?
    } else {
        let mut v = vec![];
        let mut next_unit = 0;
        for (k, i) in storeys.iter().enumerate() {
            let entrance = *i == first;
            let shop_below = entrance && business && layout.ground_with_business.is_some();
            if flats && !shop_below {
                // with no corridor only one dwelling a storey can reach the stair hall
                let n = if partition::skeleton(&floors[first], entry, usize::MAX, p, depth_row).mode == partition::Mode::Row { 1 } else { units_on(b, storeys.len(), caps[k], fp) };
                v.push((0..n).map(|u| Want { kind: "unit".into(), area: caps[k] / n as f64, side: programme::Side::Any, unit: Some(next_unit + u), min_side: 0.0 }).collect());
                next_unit += n;
                continue;
            }
            let l = match (shop_below, &layout.ground_with_business) {
                (true, Some(name)) => &d.layout[name],
                _ => layout,
            };
            let specs = if entrance || l.upper.is_empty() { &l.ground } else { &l.upper };
            v.push(programme::of_specs(specs, caps[k], fp, None)?);
        }
        v
    };
    // the stair hall: beside the entry hall on the entrance storey, the same place on every storey
    let climbs = storeys.len() > 1 || it.levels.iter().any(|l| l.kind == "basement");
    let ground_sk = partition::skeleton(&floors[first], entry, wants[0].len(), p, depth_row);
    let core = if climbs {
        let dz = it.levels[first].height + levels_def.slab;
        // laid out as a corridor plan even where the entrance storey is one row (a shop's)
        let csk = if depth_row { partition::skeleton(&floors[first], entry, usize::MAX, p, false) } else { ground_sk };
        partition::core(&floors[first], &csk, entry, stairs::hall_len(dz, sd), p)
    } else {
        None
    };
    t.cores += core.is_some() as usize;
    let core_unit = house.then_some(0);
    // an integral garage where a drive meets a house's wall, if it fits whole in the ground floor
    let garage = drive.filter(|_| house).and_then(|(c, n)| {
        let a = [-n[1], n[0]];
        let g = &d.garage;
        let corner = |s: f64, t: f64| geo::Coord { x: c[0] + a[0] * s + n[0] * t, y: c[1] + a[1] * s + n[1] * t };
        let quad = |s0: f64, s1: f64| gx::mp(geo::Polygon::new(geo::LineString(vec![corner(s0, 0.0), corner(s1, 0.0), corner(s1, g.depth), corner(s0, g.depth), corner(s0, 0.0)]), vec![]));
        // the floor's reach either side within the garage's depth: a strip left beside the garage
        // narrower than a hall is the garage's
        let far = floors[first].0.iter().flat_map(|q| q.exterior().0.iter()).map(|q| gx::dist(*q, corner(0.0, 0.0))).fold(0.0, f64::max);
        let s_of = |q: &geo::Coord| (q.x - c[0]) * a[0] + (q.y - c[1]) * a[1];
        let band = gx::inter(&quad(-far, far), &floors[first]);
        let along: Vec<f64> = band.0.iter().flat_map(|q| q.exterior().0.iter()).map(s_of).collect();
        let (lo, hi) = (along.iter().cloned().fold(0.0, f64::min), along.iter().cloned().fold(0.0, f64::max));
        let s0 = if -g.width / 2.0 - lo < p.entry { lo } else { -g.width / 2.0 };
        let s1 = if hi - g.width / 2.0 < p.entry { hi } else { g.width / 2.0 };
        let rect = quad(s0, s1);
        let inside = gx::inter(&rect, &floors[first]);
        (geom::area(&rect) - geom::area(&inside) <= p.sliver * g.depth && inside.0.len() == 1).then_some(inside)
    });
    t.garages += garage.is_some() as usize;
    for li in 0..it.levels.len() {
        let kind = it.levels[li].kind.clone();
        let pieces: Vec<Piece> = if kind != "storey" {
            vec![Piece { kind: kind.clone(), poly: floors[li].clone(), unit: None }]
        } else {
            let k = storeys.iter().position(|i| *i == li).unwrap_or_default();
            let w = std::mem::take(&mut wants[k]);
            let sk: Skeleton = if li == first || !crosses(&floors[li], &ground_sk) { partition::skeleton(&floors[li], entry.filter(|_| li == first), w.len(), p, depth_row) } else { ground_sk };
            let mut fixed: Vec<Piece> = core.iter().map(|c| gx::inter(c, &floors[li])).filter(|c| geom::area(c) > p.sliver * p.sliver).map(|c| Piece { kind: d.corridor_kind.clone(), poly: c, unit: core_unit }).collect();
            if let Some(g) = garage.as_ref().filter(|_| li == first) {
                let taken = gx::union_all(&fixed.iter().map(|x| x.poly.clone()).collect::<Vec<_>>());
                fixed.push(Piece { kind: d.garage.kind.clone(), poly: gx::minus(g, &taken), unit: core_unit });
            }
            let e = entry.filter(|_| li == first);
            let (mut pieces, left) = partition::plan(&floors[li], sk, e, e.is_some() && !depth_row, fixed, w, p, d, &d.corridor_kind);
            t.left += left.len();
            if flats {
                // every dwelling off the halls the stair hall (else the entry's hall) joins
                let shared_at = |q: &MultiPolygon| pieces.iter().enumerate().filter(|(_, pc)| pc.unit.is_none()).max_by(|a, c| geom::area(&gx::inter(&a.1.poly, q)).total_cmp(&geom::area(&gx::inter(&c.1.poly, q)))).map(|x| x.0);
                let root = core.as_ref().and_then(shared_at).or_else(|| pieces.iter().enumerate().filter(|(_, pc)| pc.unit.is_none()).max_by(|a, c| geom::area(&a.1.poly).total_cmp(&geom::area(&c.1.poly))).map(|x| x.0));
                if let Some(root) = root {
                    t.no_access += access::join(&mut pieces, &d.corridor_kind, root, p.entry, p.sliver / 2.0, levels_def.miter_min_angle);
                }
                pieces = units(pieces, b, d, fp, p, t)?;
            }
            pieces
        };
        let lvl = &mut it.levels[li];
        // a piece in several parts is that many rooms: a room is one floor
        lvl.rooms = pieces
            .into_iter()
            .flat_map(|pc| {
                let (kind, unit) = (pc.kind, pc.unit);
                pc.poly.0.into_iter().map(move |q| Room { floor: d.floor_of(&kind), kind: kind.clone(), rings: gx::rings_of(&f.to_world(&gx::mp(q))), unit, filled_by: NAME.into() })
            })
            .filter(|r| !r.rings.is_empty())
            .collect();
        t.rooms += lvl.rooms.len();
        let outline = gx::poly_of(&lvl.outline);
        lvl.walls = walls(&lvl.rooms, &outline).into_iter().map(|s| InnerWall { line: s.to_vec(), thickness: d.wall, filled_by: NAME.into() }).collect();
    }
    Ok(())
}

/// where a mapped drive meets a building's outer wall: the wall point nearest the drive and the
/// wall's inward normal
fn drive_at(b: &Building, drives: &[([f64; 4], MultiPolygon)], reach: f64) -> Option<(Pt, Pt)> {
    let ring: Vec<gx::P> = b.rings.first()?.iter().map(|q| gx::P { x: q[0], y: q[1] }).collect();
    if ring.len() < 4 {
        return None;
    }
    let (mut bx0, mut by0, mut bx1, mut by1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for q in &ring {
        bx0 = bx0.min(q.x);
        by0 = by0.min(q.y);
        bx1 = bx1.max(q.x);
        by1 = by1.max(q.y);
    }
    let n = (ring.len() - 1) as f64;
    let ctr = ring[..ring.len() - 1].iter().fold(gx::P { x: 0.0, y: 0.0 }, |s, q| gx::add(s, gx::mul(*q, 1.0 / n)));
    // the drive's corners within reach of the wall, on the wall nearest them: the garage stands
    // across the middle of where they meet it
    let mut near: Vec<(f64, gx::P, usize)> = vec![];
    for (db, dr) in drives {
        if db[2] + reach < bx0 || db[0] - reach > bx1 || db[3] + reach < by0 || db[1] - reach > by1 {
            continue;
        }
        for q in dr.0.iter().flat_map(|p| p.exterior().0.iter()) {
            let (on, _, edge) = gx::line_closest(*q, &ring);
            let dist = gx::dist(on, *q);
            if dist <= reach {
                near.push((dist, on, edge));
            }
        }
    }
    let edge = near.iter().min_by(|a, b| a.0.total_cmp(&b.0))?.2;
    let at: Vec<gx::P> = near.iter().filter(|x| x.2 == edge).map(|x| x.1).collect();
    let on = gx::mul(at.iter().fold(gx::P { x: 0.0, y: 0.0 }, |s, q| gx::add(s, *q)), 1.0 / at.len() as f64);
    let u = gx::norm(gx::sub(ring[edge + 1], ring[edge]));
    let mut nrm = gx::perp(u);
    if gx::dot(nrm, gx::sub(ctr, on)) < 0.0 {
        nrm = gx::mul(nrm, -1.0);
    }
    Some(([on.x, on.y], [nrm.x, nrm.y]))
}

/// whether the ground storey's corridor band crosses this floor (else it is laid out on its own)
fn crosses(floor: &MultiPolygon, sk: &Skeleton) -> bool {
    match sk.corridor {
        None => true,
        Some((lo, hi)) => !geom::band(floor, 1 - sk.axis, lo, hi).0.is_empty(),
    }
}

/// dwellings on a storey of flats: the stated count shared over the storeys, else as many as the
/// corpus's median dwelling fits
fn units_on(b: &Building, storeys: usize, cap: f64, fp: &FloorPlans) -> usize {
    match b.units {
        Some(u) if u > 0 => (u as usize).div_ceil(storeys).max(1),
        _ => ((cap / fp.dwelling.median_area).round() as usize).max(1),
    }
}

/// where a dwelling's door is: the middle of the longest stretch of its edge along the pre-buffered shared halls
fn door_of(unit: &MultiPolygon, shared_near: &MultiPolygon) -> Option<Pt> {
    use geo::{BooleanOps, Euclidean, InterpolatableLine, Length, MultiLineString};
    if shared_near.0.is_empty() {
        return None;
    }
    let edge = MultiLineString(unit.0.iter().map(|q| q.exterior().clone()).collect());
    let along = shared_near.clip(&edge, false);
    let best = along.0.iter().max_by(|a, c| Euclidean.length(*a).total_cmp(&Euclidean.length(*c)))?;
    let m = best.point_at_ratio_from_start(&Euclidean, 0.5)?;
    Some([m.x(), m.y()])
}

/// each dwelling piece of a storey of flats cut into its rooms, entered from the shared halls
fn units(pieces: Vec<Piece>, b: &Building, d: &Def, fp: &FloorPlans, p: &Params, t: &mut Tally) -> Result<Vec<Piece>> {
    use geo::algorithm::buffer::{BufferStyle, LineJoin};
    use geo::Buffer;
    let shared = gx::union_all(&pieces.iter().filter(|pc| pc.unit.is_none()).map(|pc| pc.poly.clone()).collect::<Vec<_>>());
    let shared_near = if shared.0.is_empty() {
        MultiPolygon(vec![])
    } else {
        shared.buffer_with_style(BufferStyle::new(p.sliver / 2.0).line_join(LineJoin::Bevel))
    };
    let mut out = vec![];
    for pc in pieces {
        if pc.kind != "unit" {
            out.push(pc);
            continue;
        }
        let u = pc.unit.unwrap_or_default();
        let e = door_of(&pc.poly, &shared_near).unwrap_or_else(|| {
            let bb = geom::bbox(&pc.poly);
            [(bb[0] + bb[2]) / 2.0, bb[1]]
        });
        let w = programme::dwelling(geom::area(&pc.poly) * (1.0 - fp.kind(&d.corridor_kind)?.area_p50 / fp.dwelling.median_area), fp, d, b, u)?;
        let usk = partition::skeleton(&pc.poly, Some(e), w.len(), p, false);
        let (rooms, left) = partition::plan(&pc.poly, usk, Some(e), true, vec![], w, p, d, &d.corridor_kind);
        t.left += left.len();
        t.dwellings += 1;
        out.extend(rooms.into_iter().map(|r| Piece { unit: Some(u), ..r }));
    }
    Ok(out)
}

/// the lines where rooms meet away from the outer walls: every room edge split at every room
/// corner lying on it, each piece kept once, those along the level's outline dropped
pub(super) fn walls(rooms: &[Room], outline: &MultiPolygon) -> Vec<[Pt; 2]> {
    let tol = 1.0 / map::units::decimal_scale(gx::gd().decimals);
    let rings: Vec<&Vec<Pt>> = rooms.iter().flat_map(|r| r.rings.iter()).collect();
    let corners: Vec<Pt> = rings.iter().flat_map(|r| r.iter().copied()).collect();
    let border: Vec<([f64; 4], Vec<gx::P>)> = gx::rings_of(outline)
        .iter()
        .map(|r| {
            let pts: Vec<gx::P> = r.iter().map(|p| gx::P { x: p[0], y: p[1] }).collect();
            let bb = pts.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)]);
            (bb, pts)
        })
        .collect();
    let key = |p: Pt| ((p[0] / tol).round() as i64, (p[1] / tol).round() as i64);
    let mut seen = BTreeSet::new();
    let mut out = vec![];
    for r in rings {
        for e in r.windows(2) {
            let (a, b) = (gx::P { x: e[0][0], y: e[0][1] }, gx::P { x: e[1][0], y: e[1][1] });
            let l = gx::dist(a, b);
            if l <= tol {
                continue;
            }
            let (ex0, ex1) = (a.x.min(b.x) - tol, a.x.max(b.x) + tol);
            let (ey0, ey1) = (a.y.min(b.y) - tol, a.y.max(b.y) + tol);
            let mut ts: Vec<f64> = corners
                .iter()
                .filter_map(|c| {
                    if c[0] < ex0 || c[0] > ex1 || c[1] < ey0 || c[1] > ey1 {
                        return None;
                    }
                    let q = gx::P { x: c[0], y: c[1] };
                    let (on, t) = gx::seg_closest(q, a, b);
                    (gx::dist(q, on) < tol && t * l > tol && (1.0 - t) * l > tol).then_some(t)
                })
                .collect();
            ts.push(0.0);
            ts.push(1.0);
            ts.sort_by(f64::total_cmp);
            for w in ts.windows(2) {
                let (p, q) = (gx::lerp(a, b, w[0]), gx::lerp(a, b, w[1]));
                if gx::dist(p, q) <= tol {
                    continue;
                }
                let m = gx::lerp(p, q, 0.5);
                if border.iter().any(|(bb, ring)| m.x >= bb[0] - tol && m.x <= bb[2] + tol && m.y >= bb[1] - tol && m.y <= bb[3] + tol && gx::line_dist(m, ring) < tol) {
                    continue;
                }
                let (kp, kq) = (key([p.x, p.y]), key([q.x, q.y]));
                if seen.insert(if kp < kq { (kp, kq) } else { (kq, kp) }) {
                    out.push([gx::round_pt(p), gx::round_pt(q)]);
                }
            }
        }
    }
    out
}
