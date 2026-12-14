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

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("door")?;
    let size = |k: &str| d.size.get(k).map(|s| (s.width, s.height)).expect("door.toml sizes door, garage, shop");
    let entrances: Vec<(P, String)> = w.facts.get("entrance").iter().filter_map(|c| Some((c.point()?, c.s("type").unwrap_or("yes").to_string()))).collect();
    let (mut mapped, mut walk_doors, mut front_doors, mut garages, mut shops) = (0, 0, 0, 0, 0);
    for b in w.bld.iter_mut() {
        for (p, kind) in &entrances {
            if let Some((q, n, dd)) = on_wall(&b.poly, *p) {
                if dd <= d.snap {
                    let (wd, ht) = size("door");
                    b.b.doors.push(Door { p: gx::round_pt(q), dir: [n.x, n.y], width: wd, height: ht, kind: kind.clone(), inferred: false, filled_by: String::new() });
                    mapped += 1;
                }
            }
        }
    }
    for li in 0..w.lots.len() {
        let lot = &w.lots[li];
        let Some(h) = lot.house else { continue };
        if w.bld[h].b.doors.is_empty() {
            let walk_contact = lot.walk.as_ref().map(|wk| gx::inter(wk, &geo::Buffer::buffer(&w.bld[h].poly, d.touch))).filter(|c| !c.0.is_empty());
            let (target, how) = match (walk_contact, lot.frame) {
                (Some(c), _) => (geo::Centroid::centroid(&c).map(|p| p.0), "walk"),
                (None, Some(f)) => (Some(gx::add(f.c, gx::mul(f.n, f.d_front))), "front"),
                _ => (None, ""),
            };
            if let Some(t) = target {
                if let Some((q, n, _)) = on_wall(&w.bld[h].poly, t) {
                    let (wd, ht) = size("door");
                    w.bld[h].b.doors.push(Door { p: gx::round_pt(q), dir: [n.x, n.y], width: wd, height: ht, kind: "front".into(), inferred: true, filled_by: String::new() });
                    if how == "walk" {
                        walk_doors += 1;
                    } else {
                        front_doors += 1;
                    }
                }
            }
        }
        // garage doors where the drive meets a building of this lot
        if let Some(drive) = lot.drive.clone() {
            let bs = lot.rec.buildings.clone();
            for bi in bs {
                let contact = drive.intersection(&geo::Buffer::buffer(&w.bld[bi].poly, d.touch));
                if contact.0.is_empty() {
                    continue;
                }
                let Some(c) = geo::Centroid::centroid(&contact).map(|p| p.0) else { continue };
                let Some((q, n, _)) = on_wall(&w.bld[bi].poly, c) else { continue };
                // the contact's extent along the wall
                let t = gx::perp(n);
                let ss: Vec<f64> = contact.0.iter().flat_map(|p| p.exterior().0.iter().map(|v| gx::dot(gx::sub(*v, q), t))).collect();
                let span = ss.iter().cloned().fold(f64::MIN, f64::max) - ss.iter().cloned().fold(f64::MAX, f64::min);
                let (wmin, ht) = size("garage");
                if span < wmin {
                    continue;
                }
                w.bld[bi].b.doors.push(Door { p: gx::round_pt(q), dir: [n.x, n.y], width: span.min(d.max_garage), height: ht, kind: "garage".into(), inferred: true, filled_by: String::new() });
                garages += 1;
            }
        }
    }
    // shop fronts: one door per business on the walls facing the street, a large store's toward its car park
    let outer = w.net.outer.clone();
    let parks: Vec<geo::MultiPolygon> = w.facts.get(&d.parking_kind).iter().filter_map(|c| c.area().cloned()).collect();
    let home = w.bld.iter().filter(|b| b.b.shop && map::claims::matches(Some(&b.b.class), &d.home_classes)).count();
    w.ledger.observe("businesses run from a house or outbuilding (no shop front)", home);
    let (wd, ht) = size("shop");
    let (mut at_poi, mut to_park) = (0, 0);
    for b in w.bld.iter_mut().filter(|b| b.b.shop && !map::claims::matches(Some(&b.b.class), &d.home_classes)) {
        if !b.b.doors.is_empty() {
            continue;
        }
        let area = geo::Area::unsigned_area(&b.poly);
        if area >= d.big_store {
            let grown = geo::Buffer::buffer(&b.poly, d.park_reach);
            let park = parks.iter().filter(|p| geo::Intersects::intersects(*p, &grown)).max_by(|x, y| geo::Area::unsigned_area(*x).total_cmp(&geo::Area::unsigned_area(*y)));
            if let Some(pk) = park {
                // the outline point nearest the car park's middle
                let best = geo::Centroid::centroid(pk).and_then(|c| on_wall(&b.poly, c.0));
                if let Some((q, n, _)) = best {
                    b.b.doors.push(Door { p: gx::round_pt(q), dir: [n.x, n.y], width: wd, height: ht, kind: "shop".into(), inferred: true, filled_by: String::new() });
                    to_park += 1;
                    continue;
                }
            }
        }
        let mut idx = gx::SegIndex::new();
        idx.add_mp(&gx::parts_near(&outer, &geo::Buffer::buffer(&b.poly, d.shop_reach)), 0);
        // the walls facing the street: their middle within reach of it, their outside toward it
        let mut facing: Vec<(P, P, P)> = vec![];
        for pg in &b.poly.0 {
            let pg = geo::Orient::orient(pg, geo::orient::Direction::Default);
            for s in pg.exterior().0.windows(2) {
                let (a, c) = (s[0], s[1]);
                if gx::dist(a, c) < wd {
                    continue;
                }
                let n = gx::mul(gx::perp(gx::norm(gx::sub(c, a))), -1.0);
                let mid = gx::lerp(a, c, 0.5);
                if let Some((q, _, _)) = idx.near(mid, d.shop_reach) {
                    if gx::dot(gx::sub(q, mid), n) > 0.0 {
                        facing.push((a, c, n));
                    }
                }
            }
        }
        let mut doors: Vec<(P, P)> = vec![];
        for z in &b.b.business {
            let Some(pz) = z.p.map(|p| P { x: p[0], y: p[1] }) else { continue };
            let Some((q, n, _)) = facing
                .iter()
                .map(|(a, c, n)| {
                    // the projection, kept half a door from the wall's ends
                    let l = gx::dist(*a, *c);
                    let t = gx::norm(gx::sub(*c, *a));
                    let s = gx::dot(gx::sub(pz, *a), t).clamp(wd / 2.0, l - wd / 2.0);
                    let q = gx::add(*a, gx::mul(t, s));
                    (q, *n, gx::dist(q, pz))
                })
                .min_by(|x, y| x.2.total_cmp(&y.2))
            else {
                continue;
            };
            if doors.iter().all(|(o, _)| gx::dist(*o, q) >= wd) {
                doors.push((q, n));
            }
        }
        if doors.is_empty() {
            let Some(c) = geo::Centroid::centroid(&b.poly).map(|p| p.0) else { continue };
            let Some((q, _, _)) = idx.near(c, d.shop_reach) else { continue };
            if let Some((p, n, _)) = on_wall(&b.poly, q) {
                doors.push((p, n));
                shops += 1;
            }
        } else {
            at_poi += doors.len();
        }
        for (p, n) in doors {
            b.b.doors.push(Door { p: gx::round_pt(p), dir: [n.x, n.y], width: wd, height: ht, kind: "shop".into(), inferred: true, filled_by: String::new() });
        }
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

#[cfg(test)]
mod tests {
    use crate::tests_util::{point, rect, world};
    use serde_json::json;

    /// two businesses in one shop row get a door each on the street wall, where their points project;
    /// a large store faces its car park, not the street
    #[test]
    fn each_business_gets_its_door() {
        let mut w = world(vec![
            rect("building", "row", 0.0, 0.0, 20.0, 15.0, &[("type", json!("retail"))]),
            point("shop", "a", 4.0, 5.0, &[("name", json!("A"))]),
            point("shop", "b", 15.0, 9.0, &[("name", json!("B"))]),
            rect("building", "big", 40.0, 0.0, 70.0, 30.0, &[("type", json!("supermarket"))]),
            point("shop", "c", 55.0, 15.0, &[("name", json!("C"))]),
            rect("parking", "park", 75.0, 0.0, 95.0, 30.0, &[]),
        ]);
        w.net.outer = map::gx::mp(map::gx::rect_poly(-50.0, -20.0, 150.0, -5.0));
        for c in ["building", "business", "door"] {
            crate::run(c, &mut w).unwrap().unwrap();
        }
        let row = &w.bld.iter().find(|b| b.claim.fid == "row").unwrap().b;
        let mut xs: Vec<[f64; 2]> = row.doors.iter().map(|d| d.p).collect();
        xs.sort_by(|a, b| a[0].total_cmp(&b[0]));
        assert_eq!(xs, vec![[4.0, 0.0], [15.0, 0.0]], "{:?}", row.doors);
        let big = &w.bld.iter().find(|b| b.claim.fid == "big").unwrap().b;
        assert_eq!(big.doors.len(), 1);
        assert_eq!(big.doors[0].p[0], 70.0);
        assert_eq!(big.doors[0].dir, [1.0, 0.0]);
    }
}
