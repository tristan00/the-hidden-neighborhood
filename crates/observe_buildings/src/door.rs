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
}

/// nearest point on a building's outline, and the outward normal there
fn on_wall(poly: &geo::MultiPolygon, p: P) -> Option<(P, P, f64)> {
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
    // shop fronts face the nearest street
    let outer = w.net.outer.clone();
    let home = w.bld.iter().filter(|b| b.b.shop && map::claims::matches(Some(&b.b.class), &d.home_classes)).count();
    w.ledger.observe("businesses run from a house or outbuilding (no shop front)", home);
    for b in w.bld.iter_mut().filter(|b| b.b.shop && b.b.doors.is_empty() && !map::claims::matches(Some(&b.b.class), &d.home_classes)) {
        let Some(c) = geo::Centroid::centroid(&b.poly).map(|p| p.0) else { continue };
        let mut idx = gx::SegIndex::new();
        idx.add_mp(&gx::parts_near(&outer, &geo::Buffer::buffer(&b.poly, d.shop_reach)), 0);
        let Some((q, _, _)) = idx.near(c, d.shop_reach) else { continue };
        if let Some((p, n, _)) = on_wall(&b.poly, q) {
            let (wd, ht) = size("shop");
            b.b.doors.push(Door { p: gx::round_pt(p), dir: [n.x, n.y], width: wd, height: ht, kind: "shop".into(), inferred: true, filled_by: String::new() });
            shops += 1;
        }
    }
    w.ledger.observe("doors from mapped entrances", mapped);
    w.ledger.infer("front doors where an observed walk meets the house", walk_doors);
    w.ledger.infer("front doors on the wall facing the frontage", front_doors);
    w.ledger.infer("garage doors where an observed drive meets a building", garages);
    w.ledger.infer("shop doors on the wall facing the street", shops);
    Ok(())
}
