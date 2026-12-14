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
    let d: Def = w.def("yard")?;
    let blds = gx::union_all(&w.bld.iter().map(|b| b.poly.clone()).collect::<Vec<_>>());
    let (mut n_yards, mut sided, mut garages) = (0, 0, 0);
    for li in 0..w.lots.len() {
        let (Some(h), Some(f)) = (w.lots[li].house, w.lots[li].frame) else { continue };
        let hp = &w.bld[h].poly;
        let t = gx::perp(f.n);
        let ring: Vec<P> = hp.0.iter().flat_map(|p| p.exterior().0.clone()).collect();
        let d_back = ring.iter().map(|p| -gx::dot(gx::sub(*p, f.c), f.n)).fold(0.0, f64::max);
        let (u0, u1) = ring.iter().map(|p| gx::dot(gx::sub(*p, f.c), t)).fold((f64::MAX, f64::MIN), |m, u| (m.0.min(u), m.1.max(u)));
        let open = gx::minus(&w.lots[li].poly, &blds);
        let Some(r) = open.bounding_rect() else { continue };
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
        n_yards += yards.len();
        w.lots[li].rec.yards = yards;
        // the drive's side of the house, seen from the street (facing the house: the street behind)
        if let Some(dr) = &w.lots[li].drive {
            let Some(r) = dr.bounding_rect() else { continue };
            let mid = P { x: (r.min().x + r.max().x) / 2.0, y: (r.min().y + r.max().y) / 2.0 };
            let u = gx::dot(gx::sub(mid, f.c), t);
            // t is the frame's left normal of n (n toward the street): seen from the street, left and right swap
            let side = if u > u1 { "right" } else if u < u0 { "left" } else { "front" };
            w.lots[li].rec.facts.insert("drive_side".into(), side.into());
            sided += 1;
        }
        let det = w.lots[li].rec.buildings.iter().any(|&b| b != h && map::claims::matches(Some(&w.bld[b].b.class), &d.outbuilding_classes) && w.bld[b].poly.0.iter().all(|p| !hp.contains(p)));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_around_a_house_facing_north() {
        let (c, n) = (P { x: 0.0, y: 0.0 }, P { x: 0.0, y: 1.0 });
        assert_eq!(role(c, n, 5.0, 5.0, P { x: 0.0, y: 8.0 }), "front");
        assert_eq!(role(c, n, 5.0, 5.0, P { x: 3.0, y: -9.0 }), "back");
        assert_eq!(role(c, n, 5.0, 5.0, P { x: 9.0, y: 0.0 }), "side");
    }
}
