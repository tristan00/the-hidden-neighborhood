//! Interiors as the map states them (`Map.interiors`, made by fill/interior): each level's room
//! floors in their finish, the inner walls as boxes along their centre lines from floor to ceiling
//! with the doors' openings left out (a lintel over each), and stairs as one block a tread from the
//! foot to the head along the walking line, a handrail on one side and the floor above left open
//! over it (the stairwell). Furniture is a prop and drawn with the things
//! (render_things). Values in defs/render/interior.toml.

use crate::look;
use map::gx;
use map::layers::{Interior, Level, Stair};
use map::schema::Building;
use render_kit::plane::{dir, polygons};
use render_kit::{Builder, Paint, Pt, Rgb};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    floor: BTreeMap<String, Rgb>,
    pub trim: crate::inside::Trim,
    pub wall: Rgb,
    stair: Rgb,
    finish: f64,
    handrail: Rgb,
    handrail_height: f64,
    handrail_size: f64,
}

pub fn draw(b: &mut Builder, bl: &Building, it: &Interior, defs: &crate::Defs) {
    let d = &defs.interior;
    let under = crate::inside::Under::of(bl, defs);
    for (li, lvl) in it.levels.iter().enumerate() {
        let z = bl.base + lvl.z;
        // the stairwell: the floor is open over every stair that climbs to this level
        let wells: Vec<gx::Rings> = it.levels.iter().flat_map(|l| &l.stairs).filter(|s| s.to_level == li && s.kind != "hatch").map(stair_plan).collect();
        floors(b, lvl, z, &wells, d);
        walls(b, lvl, z, d);
        for s in lvl.stairs.iter().filter(|s| s.kind != "hatch") {
            stair(b, s, z, d);
        }
        crate::inside::rooms(b, lvl, z, under.as_ref(), d.wall, &d.trim);
        crate::inside::doors(b, lvl, z, &d.trim);
        crate::inside::stairs(b, bl, it, li, z, d.handrail_height, &d.trim);
        if let (Some(u), "attic") = (under.as_ref(), lvl.kind.as_str()) {
            crate::inside::attic(b, bl, lvl, z, u, &d.trim);
        }
    }
    if let Some(ground) = it.levels.iter().find(|l| l.kind != "basement" && l.kind != "crawlspace") {
        crate::inside::mats(b, bl, bl.base + ground.z, &d.trim);
    }
    crate::inside::linings(b, bl, &d.trim);
}

/// a stair's plan: its walking line widened by its width
pub fn stair_plan(s: &Stair) -> gx::Rings {
    let mut path = vec![s.from];
    path.extend(s.via.iter().copied());
    path.push(s.to);
    let legs: Vec<_> = path.windows(2).map(|w| gx::strip(&[gx::P { x: w[0][0], y: w[0][1] }, gx::P { x: w[1][0], y: w[1][1] }], s.width / 2.0, s.width / 2.0)).collect();
    gx::rings_of(&gx::union_all(&legs))
}

fn floors(b: &mut Builder, lvl: &Level, z: f64, wells: &[gx::Rings], d: &Def) {
    let holes = gx::union_all(&wells.iter().map(gx::poly_of).collect::<Vec<_>>());
    for r in &lvl.rooms {
        // each finish its own material (floorboards, tile, carpet: GAM76), its grain along the
        // room's longest wall (VIS-102)
        let finish = if r.floor.is_empty() || !d.floor.contains_key(&r.floor) { "unknown" } else { r.floor.as_str() };
        let long = r.rings.first().and_then(|ring| ring.windows(2).filter_map(|w| dir(w[0], w[1])).max_by(|a, b| a.1.total_cmp(&b.1))).map_or([1.0, 0.0], |x| x.0);
        let paint = Paint::new(&format!("floor/{finish}"), look(&[], &d.floor, finish)).along(long);
        let rings = if wells.is_empty() { r.rings.clone() } else { gx::rings_of(&gx::minus(&gx::poly_of(&r.rings), &holes)) };
        for poly in polygons(&rings) {
            b.prism(&poly, z - d.finish, z, &paint);
        }
    }
}

/// the inner walls, each segment cut where a door of the level stands on it
fn walls(b: &mut Builder, lvl: &Level, z: f64, d: &Def) {
    let paint = Paint::new("inner_wall", d.wall);
    let top = z + lvl.height;
    for w in &lvl.walls {
        for seg in w.line.windows(2) {
            let (a, c) = (seg[0], seg[1]);
            let Some((u, len)) = dir(a, c) else { continue };
            let at = |s: f64| -> Pt { [a[0] + u[0] * s, a[1] + u[1] * s] };
            // the doors on this segment, as spans along it, and their heads
            let mut cuts: Vec<(f64, f64, f64)> = lvl
                .doors
                .iter()
                .filter(|dr| render_kit::plane::seg_dist(dr.p, a, c) <= w.thickness)
                .map(|dr| {
                    let s = (dr.p[0] - a[0]) * u[0] + (dr.p[1] - a[1]) * u[1];
                    (s - dr.width / 2.0, s + dr.width / 2.0, if dr.height > 0.0 { z + dr.height } else { top })
                })
                .collect();
            cuts.sort_by(|x, y| x.0.total_cmp(&y.0));
            let mut from = 0.0;
            for (lo, hi, head) in cuts {
                let (lo, hi) = (lo.max(0.0), hi.min(len));
                if lo > from {
                    b.bar(at(from), at(lo), w.thickness, z, top, &paint);
                }
                if hi > lo && head < top {
                    b.bar(at(lo), at(hi), w.thickness, head, top, &paint);
                }
                from = from.max(hi);
            }
            if len > from {
                b.bar(at(from), at(len), w.thickness, z, top, &paint);
            }
        }
    }
}

/// a stair's flights: a block per tread, each one riser higher, along the walking line
fn stair(b: &mut Builder, s: &Stair, z: f64, d: &Def) {
    let paint = Paint::new("stair", d.stair);
    let mut path = vec![s.from];
    path.extend(s.via.iter().copied());
    path.push(s.to);
    let legs: Vec<(Pt, Pt, f64)> = path.windows(2).filter_map(|w| dir(w[0], w[1]).map(|(_, l)| (w[0], w[1], l))).collect();
    let total: f64 = legs.iter().map(|l| l.2).sum();
    if s.risers == 0 || total <= 0.0 {
        return;
    }
    let going = total / s.risers as f64;
    let mut k = 0;
    for (a, c, len) in legs {
        let Some((u, _)) = dir(a, c) else { continue };
        let n = ((len / going).round() as usize).max(1);
        let g = len / n as f64;
        let k0 = k;
        for j in 0..n {
            let m = (j as f64 + 0.5) * g;
            k += 1;
            b.boxy([a[0] + u[0] * m, a[1] + u[1] * m], u, g, s.width, z, z + s.rise * k.min(s.risers) as f64, &paint);
        }
        // a handrail on the flight's left, at the rail height over the nosings (IRC R311.7.8)
        if n > 1 {
            let side = [-u[1] * s.width / 2.0, u[0] * s.width / 2.0];
            let at = |m: f64, step: usize| -> [f64; 3] { [a[0] + u[0] * m + side[0], a[1] + u[1] * m + side[1], z + s.rise * step.min(s.risers) as f64 + d.handrail_height] };
            let (p0, p1) = (at(g / 2.0, k0 + 1), at(len - g / 2.0, k));
            let up = |p: [f64; 3]| [p[0], p[1], p[2] + d.handrail_size];
            b.loft(&[(p0, up(p0)), (p1, up(p1))], true, &Paint::new("stair", d.handrail));
        }
    }
}
