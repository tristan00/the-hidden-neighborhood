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
    let buildings = &c.map.buildings;
    let tallies: Vec<Tally> = its
        .par_iter_mut()
        .map(|it| -> Result<Tally> {
            let mut t = Tally::default();
            let b = &buildings[it.building];
            let Some(f) = Frame::of(b) else { return Ok(t) };
            // single source of truth for an integral/detached garage: a garage door on the shell
            let drive = garage_door_at(b).map(|(q, n)| (f.local(q), [n[0] * f.u[0] + n[1] * f.u[1], n[0] * f.v[0] + n[1] * f.v[1]]));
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
    let (_, mut layout) = d.layout_of(b);
    if drive.is_none() && layout.ground.iter().any(|s| s.kind == d.garage.kind) {
        let fb = d.layout_of_class.get(&b.class).map_or("rooms", String::as_str);
        layout = &d.layout[fb];
    }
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
    // the stair hall: beside the entry hall on the entrance storey, the same place on every storey;
    // a multi-part floor (e.g. a two-wing multipolygon building) gets one stair core per part
    let climbs = storeys.len() > 1 || it.levels.iter().any(|l| l.kind == "basement");
    let ground_sk = partition::skeleton(&floors[first], entry, wants[0].len(), p, depth_row);
    let cores: Vec<MultiPolygon> = if climbs {
        let dz = it.levels[first].height + levels_def.slab;
        let hlen = stairs::hall_len(dz, sd);
        if floors[first].0.len() <= 1 {
            let csk = if depth_row { partition::skeleton(&floors[first], entry, usize::MAX, p, false) } else { ground_sk };
            partition::core(&floors[first], &csk, entry, hlen, p).into_iter().collect()
        } else {
            let entries: Vec<Pt> = b.doors.iter().map(|dr| f.local(dr.p)).collect();
            floors[first]
                .0
                .iter()
                .filter_map(|poly| {
                    let mp = gx::mp(poly.clone());
                    let part_entry = entries
                        .iter()
                        .copied()
                        .min_by(|a, c| {
                            use geo::{Distance, Euclidean, Point};
                            Euclidean.distance(&mp, &Point::new(a[0], a[1])).total_cmp(&Euclidean.distance(&mp, &Point::new(c[0], c[1])))
                        });
                    let csk = partition::skeleton(&mp, part_entry, usize::MAX, p, false);
                    partition::core(&mp, &csk, part_entry, hlen, p)
                })
                .collect()
        }
    } else {
        vec![]
    };
    t.cores += cores.len();
    let core_unit = house.then_some(0);
    // an integral or detached garage directly behind a shell's garage door
    let garage = drive.and_then(|(c, n)| {
        if !house {
            // a detached garage / outbuilding with a garage door: its ground floor is a garage
            return (!floors[first].0.is_empty()).then(|| floors[first].clone());
        }
        let a = [-n[1], n[0]];
        let g = &d.garage;
        let corner = |s: f64, t: f64| geo::Coord { x: c[0] + a[0] * s + n[0] * t, y: c[1] + a[1] * s + n[1] * t };
        let quad = |s0: f64, s1: f64, dep: f64| gx::mp(geo::Polygon::new(geo::LineString(vec![corner(s0, 0.0), corner(s1, 0.0), corner(s1, dep), corner(s0, dep), corner(s0, 0.0)]), vec![]));
        let far = floors[first].0.iter().flat_map(|q| q.exterior().0.iter()).map(|q| gx::dist(*q, corner(0.0, 0.0))).fold(0.0, f64::max);
        let s_of = |q: &geo::Coord| (q.x - c[0]) * a[0] + (q.y - c[1]) * a[1];
        // try full depth, then half depth for shallow wings so a building with a garage door gets a garage room
        for dep in [g.depth, (g.depth * 0.5).max(p.sliver * 2.0)] {
            let band = gx::inter(&quad(-far, far, dep), &floors[first]);
            if band.0.is_empty() {
                continue;
            }
            let along: Vec<f64> = band.0.iter().flat_map(|q| q.exterior().0.iter()).map(s_of).collect();
            let (lo, hi) = (along.iter().cloned().fold(0.0, f64::min), along.iter().cloned().fold(0.0, f64::max));
            let s0 = if -g.width / 2.0 - lo < p.entry { lo } else { -g.width / 2.0 };
            let s1 = if hi - g.width / 2.0 < p.entry { hi } else { g.width / 2.0 };
            let rect = quad(s0, s1, dep);
            let inside = gx::inter(&rect, &floors[first]);
            if inside.0.len() == 1 && geom::area(&inside) >= p.sliver * p.sliver {
                if dep == g.depth && geom::area(&rect) - geom::area(&inside) > p.sliver * g.depth {
                    continue;
                }
                return Some(inside);
            }
        }
        None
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
            let mut fixed: Vec<Piece> = cores.iter().map(|c| gx::inter(c, &floors[li])).filter(|c| geom::area(c) > p.sliver * p.sliver).map(|c| Piece { kind: d.corridor_kind.clone(), poly: c, unit: core_unit }).collect();
            if let Some(g) = garage.as_ref().filter(|_| li == first) {
                let taken = gx::union_all(&fixed.iter().map(|x| x.poly.clone()).collect::<Vec<_>>());
                fixed.push(Piece { kind: d.garage.kind.clone(), poly: gx::minus(g, &taken), unit: core_unit });
            }
            let e = entry.filter(|_| li == first);
            let (mut pieces, left) = partition::plan(&floors[li], sk, e, e.is_some() && !depth_row, fixed, w, p, d, &d.corridor_kind);
            t.left += left.len();
            if flats {
                // split multi-polygon pieces into single polygons before access::join so adjacency
                // reflects true geometric connectivity (never bridging disconnected wings/islands)
                pieces = pieces
                    .into_iter()
                    .flat_map(|pc| {
                        let (kind, unit) = (pc.kind, pc.unit);
                        let mut parts: Vec<MultiPolygon> = pc.poly.0.into_iter().map(gx::mp).collect();
                        parts.sort_by(|a, c| geom::area(c).total_cmp(&geom::area(a)));
                        parts.into_iter().enumerate().map(move |(j, mp)| {
                            if j == 0 || unit.is_none() {
                                Piece { kind: kind.clone(), poly: mp, unit }
                            } else {
                                Piece { kind: d.corridor_kind.clone(), poly: mp, unit: None }
                            }
                        })
                    })
                    .collect();
                // one shared-hall root per disconnected floor polygon (preferring its stair core,
                // else the largest shared hall in that polygon)
                let shared_in = |q: &MultiPolygon| {
                    pieces
                        .iter()
                        .enumerate()
                        .filter(|(_, pc)| pc.unit.is_none())
                        .map(|(idx, pc)| (idx, geom::area(&gx::inter(&pc.poly, q))))
                        .filter(|(_, a)| *a > 0.0)
                        .max_by(|a, c| a.1.total_cmp(&c.1))
                        .map(|x| x.0)
                };
                let mut access_roots: Vec<usize> = vec![];
                for part in &floors[li].0 {
                    let part_mp = gx::mp(part.clone());
                    let r = cores
                        .iter()
                        .map(|c| gx::inter(c, &part_mp))
                        .filter(|c| geom::area(c) > 0.0)
                        .find_map(|c| shared_in(&c))
                        .or_else(|| shared_in(&part_mp));
                    if let Some(r) = r {
                        if !access_roots.contains(&r) {
                            access_roots.push(r);
                        }
                    }
                }
                if !access_roots.is_empty() {
                    t.no_access += access::join(&mut pieces, &d.corridor_kind, &access_roots, p.entry, p.sliver / 2.0, levels_def.miter_min_angle);
                }
                pieces = units(pieces, b, d, fp, p, t)?;
            }
            pieces
        };
        let lvl = &mut it.levels[li];
        // explode multi-polygon pieces into single-polygon rooms and merge ultra-thin boolean
        // slivers (narrower than twice a wall's thickness) into their adjacent room so no 5 cm
        // sliver becomes an unreachable phantom room
        let mut flat: Vec<Piece> = pieces
            .into_iter()
            .flat_map(|pc| {
                let (kind, unit) = (pc.kind, pc.unit);
                pc.poly.0.into_iter().map(move |q| Piece { kind: kind.clone(), poly: gx::mp(q), unit })
            })
            .filter(|pc| geom::area(&pc.poly) > 0.0)
            .collect();
        merge_thin_slivers(&mut flat, (d.wall * 2.5).max(0.3));
        lvl.rooms = flat
            .into_iter()
            .filter(|pc| !pc.poly.0.is_empty())
            .map(|pc| Room { floor: d.floor_of(&pc.kind), kind: pc.kind, rings: gx::rings_of(&f.to_world(&pc.poly)), unit: pc.unit, filled_by: NAME.into() })
            .filter(|r| !r.rings.is_empty())
            .collect();
        t.rooms += lvl.rooms.len();
        let outline = gx::poly_of(&lvl.outline);
        lvl.walls = walls(&lvl.rooms, &outline).into_iter().map(|s| InnerWall { line: s.to_vec(), thickness: d.wall, filled_by: NAME.into() }).collect();
    }
    Ok(())
}

/// merge degenerate thin sliver polygons (width < `min_thick`, where width ≈ 2 * area / perimeter)
/// into their touching neighbor (preferring the same dwelling), dropping any unmergeable sliver
fn merge_thin_slivers(pieces: &mut Vec<Piece>, min_thick: f64) {
    use geo::{Distance, Euclidean, Length};
    if pieces.len() < 2 {
        return;
    }
    let is_sliver = |m: &MultiPolygon| -> bool {
        let a = geom::area(m);
        if a <= 0.0 {
            return true;
        }
        let per: f64 = m.0.iter().map(|q| Euclidean.length(q.exterior())).sum();
        per > 0.0 && (2.0 * a / per) < min_thick
    };
    let mut bbs: Vec<[f64; 4]> = pieces.iter().map(|pc| geom::bbox(&pc.poly)).collect();
    let mut slivers: Vec<bool> = pieces.iter().map(|pc| is_sliver(&pc.poly)).collect();
    let tol = 0.05;
    for i in 0..pieces.len() {
        if !slivers[i] {
            continue;
        }
        let u_i = pieces[i].unit;
        let bi = bbs[i];
        let best = (0..pieces.len())
            .filter(|&j| {
                j != i
                    && !pieces[j].poly.0.is_empty()
                    && !slivers[j]
                    && bbs[j][2] + tol >= bi[0]
                    && bi[2] + tol >= bbs[j][0]
                    && bbs[j][3] + tol >= bi[1]
                    && bi[3] + tol >= bbs[j][1]
            })
            .filter_map(|j| {
                let dist = Euclidean.distance(&pieces[i].poly, &pieces[j].poly);
                (dist <= tol).then_some((j, pieces[j].unit == u_i, dist))
            })
            .min_by(|a, b| b.1.cmp(&a.1).then(a.2.total_cmp(&b.2)))
            .map(|x| x.0);
        if let Some(j) = best {
            let merged = gx::union_all(&[pieces[j].poly.clone(), pieces[i].poly.clone()]);
            if merged.0.len() == 1 {
                bbs[j] = geom::bbox(&merged);
                slivers[j] = is_sliver(&merged);
                pieces[j].poly = merged;
                pieces[i].poly = MultiPolygon(vec![]);
                slivers[i] = false;
                continue;
            }
        }
        // drop any remaining degenerate thin sliver that could not merge cleanly (a 1-20 cm
        // strip can never hold a room or door)
        pieces[i].poly = MultiPolygon(vec![]);
        slivers[i] = false;
    }
    pieces.retain(|pc| !pc.poly.0.is_empty());
}

/// position and inward normal of a building's garage door (from `b.doors` or `b.openings`)
fn garage_door_at(b: &Building) -> Option<(Pt, Pt)> {
    if let Some(dr) = b.doors.iter().find(|x| x.kind == "garage") {
        return Some((dr.p, [-dr.dir[0], -dr.dir[1]]));
    }
    let op = b.openings.iter().find(|o| o.kind == "garage_door")?;
    let r = b.rings.get(op.ring)?;
    let (a, z) = (gx::P { x: r.get(op.edge)?[0], y: r.get(op.edge)?[1] }, gx::P { x: r.get(op.edge + 1)?[0], y: r.get(op.edge + 1)?[1] });
    let u = gx::norm(gx::sub(z, a));
    let on = gx::add(a, gx::mul(u, op.along));
    let area: f64 = r.windows(2).map(|w| w[0][0] * w[1][1] - w[1][0] * w[0][1]).sum();
    // inward normal: left of CCW edge, right of CW edge
    let nrm = if area > 0.0 { gx::perp(u) } else { gx::mul(gx::perp(u), -1.0) };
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
    let edge = MultiLineString(unit.0.iter().flat_map(|q| std::iter::once(q.exterior().clone()).chain(q.interiors().iter().cloned())).collect());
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
    // cut dwellings in parallel so multi-unit mega-blocks work-steal across cores instead of straggling
    let hall_share = fp.kind(&d.corridor_kind)?.area_p50 / fp.dwelling.median_area;
    let res: Vec<(Vec<Piece>, usize, usize)> = pieces
        .into_par_iter()
        .map(|pc| -> Result<(Vec<Piece>, usize, usize)> {
            if pc.kind != "unit" {
                return Ok((vec![pc], 0, 0));
            }
            let u = pc.unit.unwrap_or_default();
            let e = door_of(&pc.poly, &shared_near).unwrap_or_else(|| {
                let bb = geom::bbox(&pc.poly);
                [(bb[0] + bb[2]) / 2.0, bb[1]]
            });
            let w = programme::dwelling(geom::area(&pc.poly) * (1.0 - hall_share), fp, d, b, u)?;
            let usk = partition::skeleton(&pc.poly, Some(e), w.len(), p, false);
            let (rooms, left) = partition::plan(&pc.poly, usk, Some(e), true, vec![], w, p, d, &d.corridor_kind);
            Ok((rooms.into_iter().map(|r| Piece { unit: Some(u), ..r }).collect(), left.len(), 1))
        })
        .collect::<Result<_>>()?;
    for (pcs, left_n, dw_n) in res {
        t.left += left_n;
        t.dwellings += dw_n;
        out.extend(pcs);
    }
    Ok(out)
}

/// the lines where rooms meet away from the outer walls: every room edge split at every room
/// corner lying on it, each piece kept once, those along the level's outline dropped
pub(super) fn walls(rooms: &[Room], outline: &MultiPolygon) -> Vec<[Pt; 2]> {
    let tol = 1.0 / map::units::decimal_scale(gx::gd().decimals);
    let rings: Vec<&Vec<Pt>> = rooms.iter().flat_map(|r| r.rings.iter()).collect();
    let key = |p: Pt| ((p[0] / tol).round() as i64, (p[1] / tol).round() as i64);
    let mut corner_keys = map::gx::GridMap::default();
    let mut corners: Vec<Pt> = Vec::new();
    for r in &rings {
        for &p in r.iter() {
            if corner_keys.insert(key(p), ()).is_none() {
                corners.push(p);
            }
        }
    }
    let border: Vec<([f64; 4], Vec<gx::P>)> = gx::rings_of(outline)
        .iter()
        .map(|r| {
            let pts: Vec<gx::P> = r.iter().map(|p| gx::P { x: p[0], y: p[1] }).collect();
            let bb = pts.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)]);
            (bb, pts)
        })
        .collect();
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
