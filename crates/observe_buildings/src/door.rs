//! Doors: mapped entrances on a building's outline first. A house with none gets its front door
//! where its walk meets it (the walk is observed; the door there is inferred), else in the middle
//! of the wall facing its frontage (inferred). A drive meeting a building ends at a garage door
//! (inferred, as wide as the drive's contact). A building with a shop gets its door on the wall
//! facing the street.

use map::gx::{self, P};
use map::schema::Door;
use observe::world::World;
use anyhow::Result;
use geo::BooleanOps;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Size {
    width: f64,
    height: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// a mapped entrance this close to an outline is on it
    snap: f64,
    /// a walk or drive this close to a wall meets it
    touch: f64,
    /// manoeuvring clearance (m) in front of an inferred door: avoid walls blocked within this
    clearance: f64,
    size: BTreeMap<String, Size>,
    max_garage: f64,
    /// a shop's street is within this distance
    shop_reach: f64,
    /// a business in a building of these classes is run from home: no shop front
    home_classes: String,
    /// a store this large (m2 of footprint) faces its car park
    big_store: f64,
    /// a car park within this distance (m) of a large store is its own
    park_reach: f64,
    /// the claim kind of mapped car parks
    parking_kind: String,
}

/// nearest point on a building's outline, and the outward normal there
pub(crate) fn on_wall(poly: &geo::MultiPolygon, p: P) -> Option<(P, P, f64)> {
    let mut best: Option<(P, P, f64)> = None;
    for pg in &poly.0 {
        let pg = geo::Orient::orient(pg, geo::orient::Direction::Default);
        for s in pg.exterior().0.windows(2) {
            let (q, _) = gx::seg_closest(p, s[0], s[1]);
            let dd = gx::dist(p, q);
            if best.is_none_or(|b| dd < b.2) {
                // counter-clockwise exterior: outward is to the right of the edge direction
                let t = gx::norm(gx::sub(s[1], s[0]));
                best = Some((q, gx::mul(gx::perp(t), -1.0), dd));
            }
        }
    }
    best
}

/// precomputed spatial context shared across door clearance checks
struct ClearCtx<'a> {
    bld_bbs: &'a [Option<geo::Rect>],
    water: &'a [(geo::MultiPolygon, geo::Rect)],
    barriers: &'a gx::SegIndex,
}

/// whether the clearance box from `q` outward along `n` across `width` for `clearance` stays clear
/// of all buildings (including concave wings of `bi`), mapped barriers, and water
fn front_clear(w: &World, q: P, n: P, width: f64, clearance: f64, ctx: &ClearCtx<'_>) -> bool {
    let eps = 1.0 / map::units::decimal_scale(gx::gd().decimals);
    let side = gx::perp(n);
    let half_w = width * 0.5;
    for s in [-half_w, 0.0, half_w] {
        let base = gx::add(q, gx::mul(side, s));
        if ctx.barriers.ray(gx::add(base, gx::mul(n, eps)), n, clearance - eps).is_some() {
            return false;
        }
    }
    let start = gx::add(q, gx::mul(n, eps));
    let far = gx::add(q, gx::mul(n, clearance));
    let box_poly = gx::strip(&[start, far], half_w, half_w);
    let Some(box_bb) = geo::BoundingRect::bounding_rect(&box_poly) else { return true };
    let overlaps = |a: &geo::Rect, b: &geo::Rect| !(a.max().x < b.min().x || b.max().x < a.min().x || a.max().y < b.min().y || b.max().y < a.min().y);
    for (o, bb) in w.bld.iter().zip(ctx.bld_bbs) {
        if bb.is_some_and(|r| overlaps(&r, &box_bb)) && geo::Intersects::intersects(&o.poly, &box_poly) {
            return false;
        }
    }
    for (wp, bb) in ctx.water {
        if overlaps(bb, &box_bb) && geo::Intersects::intersects(wp, &box_poly) {
            return false;
        }
    }
    true
}

/// nearest point on building `bi`'s outline to `target` whose front clearance is unblocked,
/// preferring walls inside the map square and backed by habitable room depth (not thin wings that
/// interior opening drops); falls back to `on_wall` when every wall is blocked
fn clear_wall(w: &World, bi: usize, target: P, width: f64, clearance: f64, ctx: &ClearCtx<'_>) -> Option<(P, P, f64)> {
    let poly = &w.bld[bi].poly;
    // Rank candidates by (inside_map, deep_enough, -distance): a wall backed by >= 2.8 m inside
    // the building survives interior wall inset + habitable-width opening.
    const DEEP_CHECK: f64 = 2.8;
    let mut best: Option<(bool, bool, P, P, f64)> = None;
    for pg in &poly.0 {
        let pg = geo::Orient::orient(pg, geo::orient::Direction::Default);
        for s in pg.exterior().0.windows(2) {
            let t = gx::norm(gx::sub(s[1], s[0]));
            let n = gx::mul(gx::perp(t), -1.0);
            let (q, _) = gx::seg_closest(target, s[0], s[1]);
            for cand in [q, gx::lerp(s[0], s[1], 0.5)] {
                let dd = gx::dist(target, cand);
                let far = gx::add(cand, gx::mul(n, clearance));
                let in_map = cand.x.abs().max(cand.y.abs()) <= w.half - 0.1 && far.x.abs().max(far.y.abs()) <= w.half - 0.1;
                let deep = geo::Contains::contains(poly, &geo::Point(gx::sub(cand, gx::mul(n, DEEP_CHECK * 0.5))))
                    && geo::Contains::contains(poly, &geo::Point(gx::sub(cand, gx::mul(n, DEEP_CHECK))));
                let better = match best {
                    None => true,
                    Some((bi_in, bi_deep, _, _, bd)) => (in_map, deep) > (bi_in, bi_deep) || ((in_map, deep) == (bi_in, bi_deep) && dd < bd),
                };
                if !better {
                    continue;
                }
                if front_clear(w, cand, n, width, clearance, ctx) {
                    best = Some((in_map, deep, cand, n, dd));
                }
            }
        }
    }
    best.map(|(_, _, q, n, d)| (q, n, d)).or_else(|| on_wall(poly, target))
}

pub fn run(w: &mut World) -> Result<()> {
    use rayon::prelude::*;
    let d: Def = w.def("door")?;
    let size = |k: &str| d.size.get(k).map(|s| (s.width, s.height)).expect("door.toml sizes door, garage, shop");
    let barriers = {
        let mut idx = gx::SegIndex::new();
        for (i, c) in w.facts.get("barrier").iter().enumerate() {
            if let Some(l) = c.line() {
                idx.add_line(l, i);
            }
        }
        idx
    };
    let bld_bbs: Vec<Option<geo::Rect>> = w.bld.iter().map(|b| geo::BoundingRect::bounding_rect(&b.poly)).collect();
    let water_polys: Vec<(geo::MultiPolygon, geo::Rect)> = w
        .map
        .water
        .iter()
        .filter_map(|wt| {
            let wp = gx::poly_of(&wt.rings);
            let bb = geo::BoundingRect::bounding_rect(&wp)?;
            Some((wp, bb))
        })
        .collect();
    let entrances: Vec<(P, String)> = w.facts.get("entrance").iter().filter_map(|c| Some((c.point()?, c.s("type").unwrap_or("yes").to_string()))).collect();
    let (mut mapped, mut walk_doors, mut front_doors, mut garages, mut shops) = (0, 0, 0, 0, 0);
    let (door_wd, door_ht) = size("door");
    let mapped_per_bld: Vec<Vec<Door>> = w
        .bld
        .par_iter()
        .zip(&bld_bbs)
        .map(|(b, bb)| {
            let mut out = Vec::new();
            let Some(r) = bb else { return out };
            for (p, kind) in &entrances {
                if p.x < r.min().x - d.snap || p.x > r.max().x + d.snap || p.y < r.min().y - d.snap || p.y > r.max().y + d.snap {
                    continue;
                }
                if let Some((q, n, dd)) = on_wall(&b.poly, *p) {
                    if dd <= d.snap {
                        out.push(Door { p: gx::round_pt(q), dir: [n.x, n.y], width: door_wd, height: door_ht, kind: kind.clone(), inferred: false, filled_by: String::new() });
                    }
                }
            }
            out
        })
        .collect();
    for (b, ds) in w.bld.iter_mut().zip(mapped_per_bld) {
        mapped += ds.len();
        b.b.doors.extend(ds);
    }
    let ctx = ClearCtx { bld_bbs: &bld_bbs, water: &water_polys, barriers: &barriers };
    let (gar_wmin, gar_ht) = size("garage");
    let lot_doors: Vec<(Option<(usize, Door, bool)>, Vec<(usize, Door)>)> = (0..w.lots.len())
        .into_par_iter()
        .map(|li| {
            let lot = &w.lots[li];
            let Some(h) = lot.house else { return (None, vec![]) };
            let mut front = None;
            if !w.bld[h].b.open && w.bld[h].b.doors.is_empty() {
                let walk_contact = lot.walk.as_ref().map(|wk| gx::inter(wk, &geo::Buffer::buffer(&w.bld[h].poly, d.touch))).filter(|c| !c.0.is_empty());
                let (target, is_walk) = match (walk_contact, lot.frame) {
                    (Some(c), _) => (geo::Centroid::centroid(&c).map(|p| p.0), true),
                    (None, Some(f)) => (Some(gx::add(f.c, gx::mul(f.n, f.d_front))), false),
                    _ => (None, false),
                };
                if let Some(t) = target {
                    if let Some((q, n, _)) = clear_wall(w, h, t, door_wd, d.clearance, &ctx) {
                        front = Some((h, Door { p: gx::round_pt(q), dir: [n.x, n.y], width: door_wd, height: door_ht, kind: "front".into(), inferred: true, filled_by: String::new() }, is_walk));
                    }
                }
            }
            let mut gar = Vec::new();
            if let Some(drive) = &lot.drive {
                for &bi in &lot.rec.buildings {
                    if w.bld[bi].b.open {
                        continue;
                    }
                    let contact = drive.intersection(&geo::Buffer::buffer(&w.bld[bi].poly, d.touch));
                    if contact.0.is_empty() {
                        continue;
                    }
                    let Some(c) = geo::Centroid::centroid(&contact).map(|p| p.0) else { continue };
                    let Some((q, n, _)) = on_wall(&w.bld[bi].poly, c) else { continue };
                    // verify the drive actually extends in front of the wall along its outward normal
                    // (not merely grazing a side corner or running behind a wall)
                    let opens_on_drive = [0.4, 0.8, 1.2].iter().any(|&dist| {
                        let probe = gx::add(q, gx::mul(n, dist));
                        geo::Contains::contains(drive, &geo::Point(probe))
                    });
                    if !opens_on_drive {
                        continue;
                    }
                    let t = gx::perp(n);
                    let ss: Vec<f64> = contact.0.iter().flat_map(|p| p.exterior().0.iter().map(|v| gx::dot(gx::sub(*v, q), t))).collect();
                    let span = ss.iter().cloned().fold(f64::MIN, f64::max) - ss.iter().cloned().fold(f64::MAX, f64::min);
                    if span < gar_wmin {
                        continue;
                    }
                    let gw = span.min(d.max_garage);
                    // avoid overlapping an inferred front door on the same wall
                    if let Some((fh, ref mut fdr, _)) = front {
                        if fh == bi {
                            let fn_ = P { x: fdr.dir[0], y: fdr.dir[1] };
                            let fp = P { x: fdr.p[0], y: fdr.p[1] };
                            let same_face = gx::dot(fn_, n) > 0.85 && gx::dot(gx::sub(fp, q), n).abs() < 0.6;
                            let along = gx::dot(gx::sub(fp, q), t);
                            let need = (fdr.width + gw) * 0.5 + 0.35;
                            if same_face && along.abs() < need {
                                let side = if along >= 0.0 { 1.0 } else { -1.0 };
                                let shifted = gx::add(q, gx::mul(t, side * need));
                                if let Some((sq, sn, sd)) = on_wall(&w.bld[bi].poly, shifted) {
                                    if sd < 0.35 && gx::dot(sn, n) > 0.85 && front_clear(w, sq, sn, fdr.width, d.clearance, &ctx) {
                                        fdr.p = gx::round_pt(sq);
                                        fdr.dir = [sn.x, sn.y];
                                    }
                                }
                            }
                        }
                    }
                    gar.push((bi, Door { p: gx::round_pt(q), dir: [n.x, n.y], width: gw, height: gar_ht, kind: "garage".into(), inferred: true, filled_by: String::new() }));
                }
            }
            (front, gar)
        })
        .collect();
    for (front, gar) in lot_doors {
        if let Some((h, dr, is_walk)) = front {
            if w.bld[h].b.doors.is_empty() {
                w.bld[h].b.doors.push(dr);
                if is_walk {
                    walk_doors += 1;
                } else {
                    front_doors += 1;
                }
            }
        }
        for (bi, dr) in gar {
            w.bld[bi].b.doors.push(dr);
            garages += 1;
        }
    }
    // shop fronts: one door per business on the walls facing the street, a large store's toward its car park
    let outer_idx = {
        let mut idx = gx::SegIndex::new();
        idx.add_mp(&w.net.outer, 0);
        idx
    };
    let parks: Vec<(geo::MultiPolygon, Option<geo::Rect>)> = w.facts.get(&d.parking_kind).iter().filter_map(|c| {
        let a = c.area()?;
        Some((a.clone(), geo::BoundingRect::bounding_rect(a)))
    }).collect();
    let home = w.bld.iter().filter(|b| b.b.shop && map::claims::matches(Some(&b.b.class), &d.home_classes)).count();
    w.ledger.observe("businesses run from a house or outbuilding (no shop front)", home);
    let (wd, ht) = size("shop");
    let (mut at_poi, mut to_park) = (0, 0);
    let shop_res: Vec<(usize, Vec<Door>, usize, usize, usize)> = (0..w.bld.len())
        .into_par_iter()
        .filter_map(|bi| {
            if w.bld[bi].b.open || !w.bld[bi].b.shop || map::claims::matches(Some(&w.bld[bi].b.class), &d.home_classes) || !w.bld[bi].b.doors.is_empty() {
                return None;
            }
            let poly = &w.bld[bi].poly;
            let area = geo::Area::unsigned_area(poly);
            if area >= d.big_store {
                let grown = geo::Buffer::buffer(poly, d.park_reach);
                let gbb = geo::BoundingRect::bounding_rect(&grown);
                let park = parks
                    .iter()
                    .filter(|(p, bb)| gbb.zip(*bb).is_some_and(|(a, b)| !(a.max().x < b.min().x || b.max().x < a.min().x || a.max().y < b.min().y || b.max().y < a.min().y)) && geo::Intersects::intersects(p, &grown))
                    .max_by(|x, y| geo::Area::unsigned_area(&x.0).total_cmp(&geo::Area::unsigned_area(&y.0)));
                if let Some((pk, _)) = park {
                    let best = geo::Centroid::centroid(pk).and_then(|c| clear_wall(w, bi, c.0, wd, d.clearance, &ctx));
                    if let Some((q, n, _)) = best {
                        return Some((bi, vec![Door { p: gx::round_pt(q), dir: [n.x, n.y], width: wd, height: ht, kind: "shop".into(), inferred: true, filled_by: String::new() }], 0, 1, 0));
                    }
                }
            }
            let mut facing: Vec<(P, P, P)> = vec![];
            for pg in &poly.0 {
                let pg = geo::Orient::orient(pg, geo::orient::Direction::Default);
                for s in pg.exterior().0.windows(2) {
                    let (a, c) = (s[0], s[1]);
                    if gx::dist(a, c) < wd {
                        continue;
                    }
                    let n = gx::mul(gx::perp(gx::norm(gx::sub(c, a))), -1.0);
                    let mid = gx::lerp(a, c, 0.5);
                    if let Some((q, _, _)) = outer_idx.near(mid, d.shop_reach) {
                        if gx::dot(gx::sub(q, mid), n) > 0.0 {
                            facing.push((a, c, n));
                        }
                    }
                }
            }
            let mut doors: Vec<(P, P)> = vec![];
            let biz_pts: Vec<P> = w.bld[bi].b.business.iter().filter_map(|z| z.p.map(|p| P { x: p[0], y: p[1] })).collect();
            for pz in biz_pts {
                let mut cands: Vec<(P, P, f64)> = facing
                    .iter()
                    .map(|(a, c, n)| {
                        let l = gx::dist(*a, *c);
                        let t = gx::norm(gx::sub(*c, *a));
                        let s = gx::dot(gx::sub(pz, *a), t).clamp(wd / 2.0, l - wd / 2.0);
                        let q = gx::add(*a, gx::mul(t, s));
                        (q, *n, gx::dist(q, pz))
                    })
                    .collect();
                cands.sort_by(|x, y| x.2.total_cmp(&y.2));
                let Some((q, n, _)) = cands.into_iter().find(|(q, n, _)| front_clear(w, *q, *n, wd, d.clearance, &ctx)) else {
                    continue;
                };
                if doors.iter().all(|(o, _)| gx::dist(*o, q) >= wd) {
                    doors.push((q, n));
                }
            }
            let (mut l_poi, mut l_shop) = (0, 0);
            if doors.is_empty() {
                let Some(c) = geo::Centroid::centroid(poly).map(|p| p.0) else { return None };
                let Some((q, _, _)) = outer_idx.near(c, d.shop_reach) else { return None };
                if let Some((p, n, _)) = clear_wall(w, bi, q, wd, d.clearance, &ctx) {
                    doors.push((p, n));
                    l_shop = 1;
                }
            } else {
                l_poi = doors.len();
            }
            let out = doors.into_iter().map(|(p, n)| Door { p: gx::round_pt(p), dir: [n.x, n.y], width: wd, height: ht, kind: "shop".into(), inferred: true, filled_by: String::new() }).collect();
            Some((bi, out, l_poi, 0, l_shop))
        })
        .collect();
    for (bi, ds, lp, ltp, ls) in shop_res {
        w.bld[bi].b.doors.extend(ds);
        at_poi += lp;
        to_park += ltp;
        shops += ls;
    }
    w.ledger.infer("shop doors on a street-facing wall where the business's mapped point projects", at_poi);
    w.ledger.infer("large-store doors on the wall facing its car park", to_park);
    w.ledger.observe("doors from mapped entrances", mapped);
    w.ledger.infer("front doors where an observed walk meets the house", walk_doors);
    w.ledger.infer("front doors on the wall facing the frontage", front_doors);
    w.ledger.infer("garage doors where an observed drive meets a building", garages);
    w.ledger.infer("shop doors on the wall facing the street", shops);
    Ok(())
}
