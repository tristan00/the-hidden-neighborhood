//! Ground surfaces, each kind in its layer, its palette colour and its material (asphalt, paving,
//! grass, water, ...: defs/render/surfaces.toml, so the material table can give each its look), in
//! the unstated colour where neither table has the kind. A raised surface (a sidewalk behind a
//! kerb) shows its edge down to the ground. Every surface lies on the ground with its smooth normals
//! (water at the level the terrain gives over it); one the table sinks lies `sunk` under the ground
//! with a `rim` round it where the table gives one (a pool's coping). Asphalt near a street whose
//! source states its smoothness is drawn worn by it.

use super::layers::Layers;
use super::palette::Palette;
use anyhow::Result;
use map::schema::Map;
use render_kit::plane::{grow, open_ring, polygons, triangulate};
use render_kit::{Builder, Paint, Pt, Rgb};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct Kind {
    material: String,
    sunk: f64,
    /// a rim this wide, this high over the ground, in this colour
    rim: [f64; 2],
    rim_colour: Rgb,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    unstated: Rgb,
    kind: BTreeMap<String, Kind>,
    wear: Wear,
}

/// road wear by the smoothness a street's source states (VIS-122, STR099): a surface of `kinds`
/// takes the nearest street within `reach` (m) and is drawn `share[smoothness]` of the way to `worn`
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wear {
    kinds: Vec<String>,
    reach: f64,
    worn: Rgb,
    share: BTreeMap<String, f64>,
}

/// the smoothness of the nearest street within reach of p that states one
fn smoothness(map: &Map, p: [f64; 2], reach: f64) -> Option<&str> {
    let seg = |a: [f64; 2], b: [f64; 2]| {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l2 = dx * dx + dy * dy;
        let t = if l2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
        ((a[0] + dx * t - p[0]).powi(2) + (a[1] + dy * t - p[1]).powi(2)).sqrt()
    };
    map.streets
        .iter()
        .filter_map(|st| Some((st.attrs.get("smoothness")?, st.line.windows(2).map(|w| seg(w[0], w[1])).fold(f64::INFINITY, f64::min))))
        .filter(|(_, d)| *d <= reach)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(s, _)| s.as_str())
}

fn mix(a: Rgb, b: Rgb, t: f64) -> Rgb {
    let c = |x: u8, y: u8| (x as f64 + (y as f64 - x as f64) * t.clamp(0.0, 1.0)).round() as u8;
    [c(a[0], b[0]), c(a[1], b[1]), c(a[2], b[2])]
}

/// triangulates `poly` and subdivides any triangle that spans terrain curvature so ground surfaces
/// conform tightly to the underlying terrain grid instead of letting terrain humps poke through
fn cap_on_ground(b: &mut Builder, poly: &[&Vec<Pt>], dz: f64, paint: &Paint) {
    let Some(g) = b.ground().cloned() else {
        b.cap(poly, &|_| dz, paint);
        return;
    };
    let cell = g.cell.max(0.5);
    let min_edge = cell * 0.75;
    let force_edge = cell * 1.5;
    let err_tol = 0.00025;
    let (pts, tris) = triangulate(poly);
    let mut stack: Vec<(Pt, Pt, Pt, u8)> = Vec::with_capacity(tris.len() / 3);
    for t in tris.chunks(3) {
        stack.push((pts[t[0] as usize], pts[t[1] as usize], pts[t[2] as usize], 0));
    }
    let mid = |p: Pt, q: Pt| -> Pt { [(p[0] + q[0]) * 0.5, (p[1] + q[1]) * 0.5] };
    let dist = |p: Pt, q: Pt| -> f64 { (q[0] - p[0]).hypot(q[1] - p[1]) };
    while let Some((a, c, e, depth)) = stack.pop() {
        let (l_ac, l_ce, l_ea) = (dist(a, c), dist(c, e), dist(e, a));
        let max_l = l_ac.max(l_ce).max(l_ea);
        let split = depth < 8 && max_l > min_edge && (max_l > force_edge || {
            let (za, zc, ze) = (g.at(a), g.at(c), g.at(e));
            let m_ac = mid(a, c);
            let m_ce = mid(c, e);
            let m_ea = mid(e, a);
            let cent = [(a[0] + c[0] + e[0]) / 3.0, (a[1] + c[1] + e[1]) / 3.0];
            (0.5 * (za + zc) - g.at(m_ac)).abs() > err_tol
                || (0.5 * (zc + ze) - g.at(m_ce)).abs() > err_tol
                || (0.5 * (ze + za) - g.at(m_ea)).abs() > err_tol
                || ((za + zc + ze) / 3.0 - g.at(cent)).abs() > err_tol
        });
        if split {
            if l_ac >= l_ce && l_ac >= l_ea {
                let m = mid(a, c);
                stack.push((a, m, e, depth + 1));
                stack.push((m, c, e, depth + 1));
            } else if l_ce >= l_ea {
                let m = mid(c, e);
                stack.push((a, c, m, depth + 1));
                stack.push((a, m, e, depth + 1));
            } else {
                let m = mid(e, a);
                stack.push((a, c, m, depth + 1));
                stack.push((m, c, e, depth + 1));
            }
        } else {
            b.tri([a[0], a[1], dz], [c[0], c[1], dz], [e[0], e[1], dz], paint);
        }
    }
}

/// subdivides long ring edges to follow terrain curvature on raised-surface side walls
fn densify_ring(ring: &[Pt], max_step: f64) -> Vec<Pt> {
    let n = ring.len();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let (a, c) = (ring[i], ring[(i + 1) % n]);
        out.push(a);
        let len = (c[0] - a[0]).hypot(c[1] - a[1]);
        if len > max_step {
            let steps = (len / max_step).ceil() as usize;
            for k in 1..steps {
                let t = k as f64 / steps as f64;
                out.push([a[0] + (c[0] - a[0]) * t, a[1] + (c[1] - a[1]) * t]);
            }
        }
    }
    out
}

pub fn draw(b: &mut Builder, map: &Map, pal: &Palette, lay: &Layers) -> Result<()> {
    let d: Def = map::defs::load("render/surfaces")?;
    let none = Kind { material: "ground".into(), ..Default::default() };
    let wall_step = b.ground().map(|g| g.cell.max(0.5));
    for s in &map.surfaces {
        let k = d.kind.get(&s.kind).unwrap_or(&none);
        let mut colour = match (pal.surface.get(&s.kind), d.kind.contains_key(&s.kind)) {
            (Some(c), true) => *c,
            _ => d.unstated,
        };
        if d.wear.kinds.contains(&s.kind) {
            let ring = s.rings.first().map(|r| r.as_slice()).unwrap_or(&[]);
            if !ring.is_empty() {
                let n = ring.len() as f64;
                let c = ring.iter().fold([0.0, 0.0], |a, q| [a[0] + q[0] / n, a[1] + q[1] / n]);
                if let Some(share) = smoothness(map, c, d.wear.reach).and_then(|x| d.wear.share.get(x)) {
                    colour = mix(colour, d.wear.worn, *share);
                }
            }
        }
        let paint = Paint::new(&k.material, colour);
        let z = lay.of(&s.kind);
        for poly in polygons(&s.rings) {
            b.smooth(true);
            cap_on_ground(b, &poly, z + s.lift - k.sunk, &paint);
            if k.rim[0] > 0.0 {
                let outer = grow(open_ring(poly[0]), k.rim[0]);
                let inner: Vec<_> = poly[0].iter().rev().copied().collect();
                cap_on_ground(b, &[&outer, &inner], z + k.rim[1], &Paint::new("concrete", k.rim_colour));
            }
            b.smooth(false);
            if s.lift > 0.0 {
                for ring in &poly {
                    let open = open_ring(ring);
                    if let Some(step) = wall_step {
                        let dense = densify_ring(open, step);
                        b.walls(&dense, 0.0, &|_| z + s.lift, &paint);
                    } else {
                        b.walls(open, 0.0, &|_| z + s.lift, &paint);
                    }
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use render_kit::Grid;

    #[test]
    fn road_cap_subdivides_over_convex_terrain_hump() {
        // 40 m x 10 m road strip over a 2 m terrain grid with a +0.15 m convex crown in the middle
        let (nx, ny, cell) = (25, 11, 2.0);
        let mut z = vec![0.0f32; nx * ny];
        for j in 0..ny {
            for i in 0..nx {
                let x = -24.0 + i as f64 * cell;
                let hump = (1.0 - (x / 20.0).powi(2)).max(0.0) * 0.15;
                z[j * nx + i] = hump as f32;
            }
        }
        let grid = Grid { x0: -24.0, y0: -10.0, cell, nx, ny, z: z.into() };
        let mut b = Builder::new(Some(grid.clone()));
        let road = vec![[-20.0, -4.0], [20.0, -4.0], [20.0, 4.0], [-20.0, 4.0], [-20.0, -4.0]];
        cap_on_ground(&mut b, &[&road], 0.015, &Paint::new("asphalt", [97, 97, 97]));
        let pieces = b.finish();
        let mesh = &pieces[0].mesh;
        assert!(mesh.positions.len() > 20, "expected subdivided road triangles, got {} verts", mesh.positions.len());
        // every vertex near x=0 must sit above the 0.15 m hump, not at z=0.015
        let mid_max_z = mesh.positions.iter().filter(|p| p[0].abs() < 2.5).map(|p| p[2]).fold(f32::NEG_INFINITY, f32::max);
        assert!(mid_max_z > 0.15, "expected road mesh to rise over terrain crown (>0.15 m), got {mid_max_z}");
    }
}
