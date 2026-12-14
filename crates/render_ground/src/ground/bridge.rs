//! Bridges (defs/render/bridges.toml). Where the map gives the deck's height along its centreline
//! (lidar, or the way's layer and a clearance), the deck is a slab at that height over the ground,
//! with the parapet or railing the map states along its sides. Where it gives none, the deck is
//! drawn where the map puts it, on the ground over every layer, with a dark line round it, showing
//! the bridge is there and its height unknown.

use super::layers::Layers;
use anyhow::Result;
use map::schema::{Bridge, Map};
use render_kit::plane::{dir, open_ring, polygons};
use render_kit::{Builder, Paint, Pt, Rgb};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    unstated: Rgb,
    /// the outline drawn round a deck of unknown height: its width (m) and colour
    edge: f64,
    edge_colour: Rgb,
    /// depth of the deck's structure under its surface (m)
    thickness: f64,
    /// a solid parapet's thickness (m); a railing's top rail and post (m) and post spacing (m)
    parapet_thickness: f64,
    rail: f64,
    post_spacing: f64,
    /// an outline edge carries the parapet when it runs within this angle (degrees) of the deck's
    /// centreline: the sides, not the ends where the way goes on
    side_angle: f64,
}

/// the deck's surface height at a point: the centreline's heights at the nearest point on it
fn deck_at(br: &Bridge, base: &dyn Fn(Pt) -> f64, p: Pt) -> f64 {
    let mut best = (f64::MAX, 0.0);
    for (i, s) in br.line.windows(2).enumerate() {
        let (a, b) = (s[0], s[1]);
        let d = [b[0] - a[0], b[1] - a[1]];
        let l2 = d[0] * d[0] + d[1] * d[1];
        let t = if l2 > 0.0 { (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / l2).clamp(0.0, 1.0) } else { 0.0 };
        let q = [a[0] + d[0] * t, a[1] + d[1] * t];
        let dist = (p[0] - q[0]).hypot(p[1] - q[1]);
        if dist < best.0 {
            let (za, zb) = (base(a) + br.deck[i], base(b) + br.deck[i + 1]);
            best = (dist, za + t * (zb - za));
        }
    }
    best.1
}

/// whether a bridge's deck has heights the map gives
fn is_raised(br: &Bridge) -> bool {
    br.line.len() >= 2 && br.deck.len() == br.line.len()
}

/// the height (absolute) of the raised deck a point lies on, if it lies on one: what runs over a
/// bridge (its track) stands on the deck
pub fn deck_under(map: &Map, ground: Option<&render_kit::Grid>, p: Pt) -> Option<f64> {
    let base = |q: Pt| ground.map_or(0.0, |g| g.at(q));
    map.bridges.iter().find(|br| is_raised(br) && render_kit::plane::inside(&br.rings, p)).map(|br| deck_at(br, &base, p))
}

/// the centreline's direction nearest a point
fn along(line: &[Pt], p: Pt) -> Option<Pt> {
    render_kit::plane::line_near(line, p).map(|(_, _, u)| u)
}

pub fn draw(b: &mut Builder, map: &Map, lay: &Layers) -> Result<()> {
    let d: Def = map::defs::load("render/bridges")?;
    let (deck, edge) = (Paint::new("bridge", d.unstated), Paint::new("bridge", d.edge_colour));
    let top = lay.top();
    for br in &map.bridges {
        if is_raised(br) {
            raised(b, br, &d, &deck);
            continue;
        }
        for poly in polygons(&br.rings) {
            b.cap(&poly, &|_| top, &deck);
            for ring in &poly {
                for s in ring.windows(2) {
                    b.ribbon(s[0], s[1], d.edge, top + lay.step, &edge);
                }
            }
        }
    }
    b.stand(None);
    Ok(())
}

/// a deck at the map's heights: its surface, underside and edges, and what runs along its sides
fn raised(b: &mut Builder, br: &Bridge, d: &Def, paint: &Paint) {
    let ground = b.ground().cloned();
    let base = |p: Pt| ground.as_ref().map_or(0.0, |g| g.at(p));
    let z = |p: Pt| deck_at(br, &base, p);
    // heights here are absolute: lifted by nothing over the terrain, not draped on it
    b.stand(Some(0.0));
    let cos_side = d.side_angle.to_radians().cos();
    for poly in polygons(&br.rings) {
        b.cap(&poly, &z, paint);
        b.cap(&poly, &|p| z(p) - d.thickness, paint);
        for ring in &poly {
            let ring = open_ring(ring);
            for i in 0..ring.len() {
                let (p, q) = (ring[i], ring[(i + 1) % ring.len()]);
                let (zp, zq) = (z(p), z(q));
                b.quad([p[0], p[1], zp - d.thickness], [q[0], q[1], zq - d.thickness], [q[0], q[1], zq], [p[0], p[1], zp], paint);
                let Some((u, len)) = dir(p, q) else { continue };
                let mid = [(p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0];
                let side = along(&br.line, mid).is_some_and(|c| (u[0] * c[0] + u[1] * c[1]).abs() >= cos_side);
                if side && br.parapet_height > 0.0 {
                    guard(b, br, d, (p, zp), zq, u, len, paint);
                }
            }
        }
    }
}

/// a parapet (a solid wall) or a railing (top rail and posts) along one side edge
#[allow(clippy::too_many_arguments)]
fn guard(b: &mut Builder, br: &Bridge, d: &Def, (p, zp): (Pt, f64), zq: f64, u: Pt, len: f64, paint: &Paint) {
    let h = br.parapet_height;
    let at = |t: f64| [p[0] + u[0] * t, p[1] + u[1] * t, zp + (zq - zp) * t / len];
    let solid = br.parapet == "parapet";
    let (w, top) = if solid { (d.parapet_thickness, h) } else { (d.rail, d.rail) };
    let n = [-u[1] * w / 2.0, u[0] * w / 2.0];
    let (a, e) = (at(0.0), at(len));
    // the wall (or top rail): a band from h - top to h over the deck, both faces and its top
    let pt = |c: [f64; 3], s: f64, dz: f64| [c[0] + n[0] * s, c[1] + n[1] * s, c[2] + dz];
    for s in [-1.0, 1.0] {
        b.quad(pt(a, s, h - top), pt(e, s, h - top), pt(e, s, h), pt(a, s, h), paint);
        b.quad(pt(a, s, h - top), pt(a, s, h), pt(e, s, h), pt(e, s, h - top), paint);
    }
    b.quad(pt(a, -1.0, h), pt(e, -1.0, h), pt(e, 1.0, h), pt(a, 1.0, h), paint);
    if !solid {
        let posts = (len / d.post_spacing).ceil().max(1.0) as usize;
        for i in 0..=posts {
            let c = at(len * i as f64 / posts as f64);
            b.boxy([c[0], c[1]], u, d.rail, d.rail, c[2], c[2] + h, paint);
        }
    }
}
