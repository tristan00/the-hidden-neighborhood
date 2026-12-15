//! Yards (LOT33): a lot's open land split by its place around the main building, in the building's
//! frame (its front faces the frontage): front (between the front wall's line and the street), back
//! (behind the rear wall's line), side (beside the building). Each yard records its open depth from
//! the building to the lot line. The lot records which side of the building its drive runs on, seen
//! from the street, and whether an outbuilding (a garage, a shed) stands apart from the house. Fill and the game read these to
//! orient plans, back doors and yard objects toward the observed yards.

use map::gx::{self, P};
use map::schema::Yard;
use observe::world::World;
use anyhow::Result;
use geo::{Area, BoundingRect, Contains};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    cell: f64,
    /// yards smaller than this (m2) are not recorded
    min_area: f64,
    smooth: f64,
    /// building classes standing apart from the house on a lot (garages, sheds)
    outbuilding_classes: String,
}

/// the role of a point around a building frame: front, back or side
pub(super) fn role(c: P, n: P, d_front: f64, d_back: f64, p: P) -> &'static str {
    let s = gx::dot(gx::sub(p, c), n);
    if s > d_front {
        "front"
    } else if s < -d_back {
        "back"
    } else {
        "side"
    }
}

pub fn run(w: &mut World) -> Result<()> {
    use rayon::prelude::*;
    let d: Def = w.def("yard")?;
    let blds = gx::union_all(&w.bld.iter().map(|b| b.poly.clone()).collect::<Vec<_>>());
    let blds_idx = gx::PolyBoxes::of(&blds);
    let per_lot: Vec<Option<(Vec<Yard>, Option<&'static str>, bool)>> = w
        .lots
        .par_iter()
        .map(|lot| {
            let (Some(h), Some(f)) = (lot.house, lot.frame) else { return None };
            let hp = &w.bld[h].poly;
            let t = gx::perp(f.n);
            let ring: Vec<P> = hp.0.iter().flat_map(|p| p.exterior().0.clone()).collect();
            let d_back = ring.iter().map(|p| -gx::dot(gx::sub(*p, f.c), f.n)).fold(0.0, f64::max);
            let (u0, u1) = ring.iter().map(|p| gx::dot(gx::sub(*p, f.c), t)).fold((f64::MAX, f64::MIN), |m, u| (m.0.min(u), m.1.max(u)));
            let open = gx::minus(&lot.poly, &blds_idx.near(&lot.poly));
            let r = open.bounding_rect()?;
            let c = d.cell;
            let (nx, ny) = (((r.width()) / c).ceil() as usize, ((r.height()) / c).ceil() as usize);
            let at = |i: usize, j: usize| P { x: r.min().x + (i as f64 + 0.5) * c, y: r.min().y + (j as f64 + 0.5) * c };
            let mut yards = vec![];
            for name in ["front", "back", "side"] {
                let reg = gx::grid_region(nx, ny, r.min().x, r.min().y, c, |i, j| role(f.c, f.n, f.d_front, d_back, at(i, j)) == name);
                let y = gx::clean(geo::Simplify::simplify(&gx::inter(&reg, &open), d.smooth));
                if y.unsigned_area() < d.min_area {
                    continue;
                }
                let pts: Vec<P> = y.0.iter().flat_map(|p| p.exterior().0.clone()).collect();
                let depth = match name {
                    "front" => pts.iter().map(|p| gx::dot(gx::sub(*p, f.c), f.n) - f.d_front).fold(0.0, f64::max),
                    "back" => pts.iter().map(|p| -gx::dot(gx::sub(*p, f.c), f.n) - d_back).fold(0.0, f64::max),
                    _ => pts.iter().map(|p| { let u = gx::dot(gx::sub(*p, f.c), t); (u - u1).max(u0 - u) }).fold(0.0, f64::max),
                };
                yards.push(Yard { role: name.into(), rings: gx::rings_of(&y), depth });
            }
            // the drive's side of the house, seen from the street (facing the house: the street behind)
            let drive_side = lot.drive.as_ref().and_then(|dr| {
                let r = dr.bounding_rect()?;
                let mid = P { x: (r.min().x + r.max().x) / 2.0, y: (r.min().y + r.max().y) / 2.0 };
                let u = gx::dot(gx::sub(mid, f.c), t);
                // t is the frame's left normal of n (n toward the street): seen from the street, left and right swap
                Some(if u > u1 { "right" } else if u < u0 { "left" } else { "front" })
            });
            let det = lot.rec.buildings.iter().any(|&b| b != h && map::claims::matches(Some(&w.bld[b].b.class), &d.outbuilding_classes) && w.bld[b].poly.0.iter().all(|p| !hp.contains(p)));
            Some((yards, drive_side, det))
        })
        .collect();
    let (mut n_yards, mut sided, mut garages) = (0, 0, 0);
    for (li, res) in per_lot.into_iter().enumerate() {
        let Some((yards, drive_side, det)) = res else { continue };
        n_yards += yards.len();
        w.lots[li].rec.yards = yards;
        if let Some(side) = drive_side {
            w.lots[li].rec.facts.insert("drive_side".into(), side.into());
            sided += 1;
        }
        if det {
            w.lots[li].rec.facts.insert("outbuilding".into(), "detached".into());
            garages += 1;
        }
    }
    w.ledger.observe("yards (front, back, side) around lots' main buildings", n_yards);
    w.ledger.observe("lots whose drive's side of the house is seen", sided);
    w.ledger.observe("lots with a detached outbuilding (garage, shed)", garages);
    Ok(())
}
