//! Interiors as the map states them (`Map.interiors`, made by fill/interior): each level's room
//! floors in their finish, the inner walls as boxes along their centre lines from floor to ceiling
//! with the doors' openings left out (a lintel over each), and stairs as one block a tread from the
//! foot to the head along the walking line. Furniture is a prop and drawn with the things
//! (render_things). Values in defs/render/interior.toml.

use crate::look;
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
    wall: Rgb,
    stair: Rgb,
    finish: f64,
}

pub fn draw(b: &mut Builder, bl: &Building, it: &Interior, d: &Def) {
    for lvl in &it.levels {
        let z = bl.base + lvl.z;
        floors(b, lvl, z, d);
        walls(b, lvl, z, d);
        for s in lvl.stairs.iter().filter(|s| s.kind != "hatch") {
            stair(b, s, z, d);
        }
    }
}

fn floors(b: &mut Builder, lvl: &Level, z: f64, d: &Def) {
    for r in &lvl.rooms {
        let paint = Paint::new("floor", look(&[], &d.floor, if r.floor.is_empty() { "unknown" } else { &r.floor }));
        for poly in polygons(&r.rings) {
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
        for j in 0..n {
            let m = (j as f64 + 0.5) * g;
            k += 1;
            b.boxy([a[0] + u[0] * m, a[1] + u[1] * m], u, g, s.width, z, z + s.rise * k.min(s.risers) as f64, &paint);
        }
    }
}
