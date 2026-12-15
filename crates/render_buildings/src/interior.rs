//! Interiors as the map states them (`Map.interiors`, made by fill/interior): each level's room
//! floors in their finish, the inner walls as boxes along their centre lines from floor to ceiling
//! with the doors' openings left out (a lintel over each), and stairs as one block a tread from the
//! foot to the head along the walking line, a handrail on one side and the floor above left open
//! over it (the stairwell). Furniture is a prop and drawn with the things
//! (render_things). Values in defs/render/interior.toml.

use crate::look;
use anyhow::{anyhow, Result};
use map::gx;
use map::layers::{Interior, Level, Stair};
use map::schema::Building;
use render_kit::parts::{Kit, Thing};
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

pub fn draw(b: &mut Builder, bl: &Building, it: &Interior, defs: &crate::Defs, kit: &Kit, unknown_furniture: &mut BTreeMap<String, usize>) -> Result<()> {
    let d = &defs.interior;
    let under = crate::inside::Under::of(bl, defs);
    for (li, lvl) in it.levels.iter().enumerate() {
        let z = bl.base + lvl.z;
        // the stairwell: the floor is open over every stair that climbs to this level
        let wells: Vec<gx::Rings> = it.levels.iter().flat_map(|l| &l.stairs).filter(|s| s.to_level == li && s.kind != "hatch").map(stair_plan).collect();
        floors(b, lvl, z, &wells, under.as_ref(), d);
        walls(b, lvl, z, under.as_ref(), d);
        for s in lvl.stairs.iter().filter(|s| s.kind != "hatch") {
            stair(b, s, z, under.as_ref(), d);
        }
        crate::inside::rooms(b, lvl, z, under.as_ref(), d.wall, &d.trim);
        crate::inside::doors(b, lvl, z, under.as_ref(), &d.trim);
        crate::inside::stairs(b, bl, it, li, z, d.handrail_height, under.as_ref(), &d.trim);
        furniture(b, lvl, z, under.as_ref(), kit, unknown_furniture, d)?;
        if let (Some(u), "attic") = (under.as_ref(), lvl.kind.as_str()) {
            crate::inside::attic(b, bl, lvl, z, u, &d.trim);
        }
    }
    if let Some(ground) = it.levels.iter().find(|l| l.kind != "basement" && l.kind != "crawlspace") {
        crate::inside::mats(b, bl, bl.base + ground.z, &d.trim);
    }
    crate::inside::linings(b, bl, under.as_ref(), &d.trim);
    Ok(())
}

/// interior furniture drawn in the building's stand and clipped cleanly beneath `under` so no
/// piece floats outside multi-part setbacks or pokes through sloped roofs
fn furniture(b: &mut Builder, lvl: &Level, floor: f64, under: Option<&crate::inside::Under>, kit: &Kit, unknown: &mut BTreeMap<String, usize>, d: &Def) -> Result<()> {
    for p in &lvl.furniture {
        let mut size = [0.0, 0.0, p.height];
        let mut nums = BTreeMap::new();
        for (k, v) in &p.attrs {
            if let Ok(x) = v.trim().parse::<f64>() {
                match k.as_str() {
                    "width" | "w" => size[0] = x,
                    "depth" | "d" => size[1] = x,
                    "h" => {}
                    _ => {
                        nums.insert(k.clone(), x);
                    }
                }
            }
        }
        let def_size = kit.table.kind.get(&p.kind).map_or([0.6, 0.6, 0.8], |k| k.size);
        let fw = if size[0] > 0.0 { size[0] } else { def_size[0] };
        let fd = if size[1] > 0.0 { size[1] } else { def_size[1] };
        let fh = if p.height > 0.0 { p.height } else { def_size[2] };
        let half = (fw.hypot(fd) * 0.5).max(0.15);
        let ceiling_mount = p.attrs.get("mount").is_some_and(|m| m == "ceiling");
        let z = if ceiling_mount {
            let max_ceil = under.and_then(|u| u.cap(p.p, d.trim.roof_depth)).map_or(floor + lvl.height, |c| c.min(floor + lvl.height));
            let z = max_ceil - fh;
            if z < floor + 1.4 {
                continue;
            }
            z
        } else {
            if let Some(u) = under {
                if !u.fits(p.p, half, half, floor + fh, d.trim.roof_depth) {
                    continue;
                }
            }
            floor
        };
        let t = Thing { p: p.p, out: [p.yaw.sin(), p.yaw.cos()], z, size, nums, attrs: &p.attrs, colour: p.attrs.get("colour").and_then(|c| map::colour::parse(c)), text: "" };
        if !kit.draw(b, &p.kind, &t).map_err(|e| anyhow!("defs/render/parts.toml {e}"))? {
            *unknown.entry(p.kind.clone()).or_default() += 1;
        }
    }
    Ok(())
}

/// a stair's plan: its walking line widened by its width
pub fn stair_plan(s: &Stair) -> gx::Rings {
    let mut path = vec![s.from];
    path.extend(s.via.iter().copied());
    path.push(s.to);
    let legs: Vec<_> = path.windows(2).map(|w| gx::strip(&[gx::P { x: w[0][0], y: w[0][1] }, gx::P { x: w[1][0], y: w[1][1] }], s.width / 2.0, s.width / 2.0)).collect();
    gx::rings_of(&gx::union_all(&legs))
}

fn floors(b: &mut Builder, lvl: &Level, z: f64, wells: &[gx::Rings], under: Option<&crate::inside::Under>, d: &Def) {
    let holes = gx::union_all(&wells.iter().map(gx::poly_of).collect::<Vec<_>>());
    for r in &lvl.rooms {
        // each finish its own material (floorboards, tile, carpet: GAM76), its grain along the
        // room's longest wall (VIS-102)
        let finish = if r.floor.is_empty() || !d.floor.contains_key(&r.floor) { "unknown" } else { r.floor.as_str() };
        let long = r.rings.first().and_then(|ring| ring.windows(2).filter_map(|w| dir(w[0], w[1])).max_by(|a, b| a.1.total_cmp(&b.1))).map_or([1.0, 0.0], |x| x.0);
        let paint = Paint::new(&format!("floor/{finish}"), look(&[], &d.floor, finish)).along(long);
        let rings = if wells.is_empty() { r.rings.clone() } else { gx::rings_of(&gx::minus(&gx::poly_of(&r.rings), &holes)) };
        if let Some(u) = under.filter(|u| z > u.eave() - d.trim.roof_depth) {
            for ([p0, p1, p2], _) in u.clip_rings(&rings, z, d.trim.roof_depth) {
                b.tri([p0[0], p0[1], z], [p1[0], p1[1], z], [p2[0], p2[1], z], &paint);
                b.tri([p0[0], p0[1], z - d.finish], [p2[0], p2[1], z - d.finish], [p1[0], p1[1], z - d.finish], &paint);
            }
        } else {
            for poly in polygons(&rings) {
                b.prism(&poly, z - d.finish, z, &paint);
            }
        }
    }
}

/// a wall segment from `a` to `c` with thickness `thick`, flat foot `z0`, and sloped top `ta..tb`
#[allow(clippy::too_many_arguments)]
fn wall_block(b: &mut Builder, a: Pt, c: Pt, thick: f64, z0: f64, ta: f64, tb: f64, paint: &Paint) {
    if (ta - tb).abs() <= 1e-4 {
        if ta > z0 {
            b.bar(a, c, thick, z0, ta, paint);
        }
        return;
    }
    let Some((u, _)) = dir(a, c) else { return };
    let v = [-u[1] * thick / 2.0, u[0] * thick / 2.0];
    let (a0, a1) = ([a[0] - v[0], a[1] - v[1]], [a[0] + v[0], a[1] + v[1]]);
    let (c0, c1) = ([c[0] - v[0], c[1] - v[1]], [c[0] + v[0], c[1] + v[1]]);
    b.quad([a0[0], a0[1], z0], [c0[0], c0[1], z0], [c0[0], c0[1], tb], [a0[0], a0[1], ta], paint);
    b.quad([c1[0], c1[1], z0], [a1[0], a1[1], z0], [a1[0], a1[1], ta], [c1[0], c1[1], tb], paint);
    b.quad([a0[0], a0[1], ta], [c0[0], c0[1], tb], [c1[0], c1[1], tb], [a1[0], a1[1], ta], paint);
    if ta > z0 {
        b.quad([a1[0], a1[1], z0], [a0[0], a0[1], z0], [a0[0], a0[1], ta], [a1[0], a1[1], ta], paint);
    }
    if tb > z0 {
        b.quad([c0[0], c0[1], z0], [c1[0], c1[1], z0], [c1[0], c1[1], tb], [c0[0], c0[1], tb], paint);
    }
}

/// the inner walls, each segment cut where a door of the level stands on it and clipped under pitched roofs
fn walls(b: &mut Builder, lvl: &Level, z: f64, under: Option<&crate::inside::Under>, d: &Def) {
    let paint = Paint::new("inner_wall", d.wall);
    let top = z + lvl.height;
    let draw_span = |b: &mut Builder, a: Pt, c: Pt, thick: f64, z0: f64, z1: f64| {
        if let Some(u) = under.filter(|u| z1 > u.eave() - d.trim.roof_depth) {
            for (pa, pb, ta, tb) in u.wall_spans(a, c, z0, z1, d.trim.roof_depth) {
                wall_block(b, pa, pb, thick, z0, ta, tb, &paint);
            }
        } else {
            b.bar(a, c, thick, z0, z1, &paint);
        }
    };
    for w in &lvl.walls {
        for seg in w.line.windows(2) {
            let (a, c) = (seg[0], seg[1]);
            let Some((u, len)) = dir(a, c) else { continue };
            let at = |s: f64| -> Pt { [a[0] + u[0] * s, a[1] + u[1] * s] };
            // the doors on this segment, as spans along it, and their heads
            let (x0, x1) = (a[0].min(c[0]) - w.thickness, a[0].max(c[0]) + w.thickness);
            let (y0, y1) = (a[1].min(c[1]) - w.thickness, a[1].max(c[1]) + w.thickness);
            let mut cuts: Vec<(f64, f64, f64)> = lvl
                .doors
                .iter()
                .filter(|dr| dr.p[0] >= x0 && dr.p[0] <= x1 && dr.p[1] >= y0 && dr.p[1] <= y1 && render_kit::plane::seg_dist(dr.p, a, c) <= w.thickness)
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
                    draw_span(b, at(from), at(lo), w.thickness, z, top);
                }
                if hi > lo && head < top {
                    draw_span(b, at(lo), at(hi), w.thickness, head, top);
                }
                from = from.max(hi);
            }
            if len > from {
                draw_span(b, at(from), at(len), w.thickness, z, top);
            }
        }
    }
}

/// a stair's flights: a block per tread, each one riser higher, along the walking line
fn stair(b: &mut Builder, s: &Stair, z: f64, under: Option<&crate::inside::Under>, d: &Def) {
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
    let cap = |p: Pt| under.and_then(|u| u.cap(p, d.trim.roof_depth));
    for (a, c, len) in legs {
        let Some((u, _)) = dir(a, c) else { continue };
        let n = ((len / going).round() as usize).max(1);
        let g = len / n as f64;
        let k0 = k;
        for j in 0..n {
            let m = (j as f64 + 0.5) * g;
            k += 1;
            let p = [a[0] + u[0] * m, a[1] + u[1] * m];
            let tread_top = z + s.rise * k.min(s.risers) as f64;
            if cap(p).is_some_and(|c| tread_top > c) {
                continue;
            }
            b.boxy(p, u, g, s.width, z, tread_top, &paint);
        }
        // a handrail on the flight's left, at the rail height over the nosings (IRC R311.7.8)
        if n > 1 {
            let side = [-u[1] * s.width / 2.0, u[0] * s.width / 2.0];
            let at = |m: f64, step: usize| -> [f64; 3] { [a[0] + u[0] * m + side[0], a[1] + u[1] * m + side[1], z + s.rise * step.min(s.risers) as f64 + d.handrail_height] };
            let (p0, p1) = (at(g / 2.0, k0 + 1), at(len - g / 2.0, k));
            if cap([p0[0], p0[1]]).is_none_or(|c| p0[2] + d.handrail_size <= c) && cap([p1[0], p1[1]]).is_none_or(|c| p1[2] + d.handrail_size <= c) {
                let up = |p: [f64; 3]| [p[0], p[1], p[2] + d.handrail_size];
                b.loft(&[(p0, up(p0)), (p1, up(p1))], true, &Paint::new("stair", d.handrail));
            }
        }
    }
}
