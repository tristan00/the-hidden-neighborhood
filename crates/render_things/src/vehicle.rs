//! A car, van, bus or tram drawn as a parametric body: cross-sections along its length from the
//! body form's profile (defs/render/vehicles.toml [body]), scaled to the vehicle's own length,
//! width and height; the lower body in its colour, the cabin above the belt line glazed under a roof
//! in its colour, wheels at the form's axles. Only vehicles the map or the game layer holds are
//! drawn: nothing here places one.

use anyhow::{ensure, Result};
use render_kit::{Builder, Paint, Pt, Rgb, P3};
use serde::Deserialize;
use std::collections::BTreeMap;

/// a vehicle to draw: where its middle stands, the compass bearing it heads (radians), its size
/// and its body form
pub struct Vehicle {
    pub p: Pt,
    pub heading: f64,
    pub length: f64,
    pub width: f64,
    pub height: f64,
    pub body: String,
    pub colour: Rgb,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    /// the form drawn for a vehicle whose body the table lacks
    unstated: String,
    glass: Rgb,
    tyre: Rgb,
    /// sides of a wheel
    sides: usize,
    /// prop kinds drawn as vehicles, the body by length, the height and colour where unstated
    pub props: Vec<String>,
    by_length: Vec<(f64, String)>,
    longer: String,
    height: f64,
    colour: Rgb,
    body: BTreeMap<String, Body>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Body {
    /// cross-sections from the rear to the front: [share of the length, sill and top as shares of
    /// the height, width as a share of the width]
    stations: Vec<[f64; 4]>,
    /// the belt line (share of the height): glazing above it
    belt: f64,
    /// axles as shares of the length from the rear; wheel radius as a share of the height
    axles: Vec<f64>,
    wheel: f64,
}

impl Def {
    pub fn load() -> Result<Def> {
        let d: Def = map::defs::load("render/vehicles")?;
        for b in std::iter::once(&d.unstated).chain(d.by_length.iter().map(|(_, b)| b)).chain([&d.longer]) {
            ensure!(d.body.contains_key(b), "defs/render/vehicles.toml: no [body.{b}]");
        }
        for (n, b) in &d.body {
            ensure!(b.stations.len() >= 2 && b.stations.windows(2).all(|w| w[1][0] > w[0][0]), "defs/render/vehicles.toml: [body.{n}] needs stations of rising share");
        }
        Ok(d)
    }

    /// a vehicle of a size (length, width, height) at a place and compass heading (radians), the
    /// body by its length, in the unstated colour (a moving vehicle of the game's traffic)
    pub fn of(&self, p: Pt, heading: f64, size: [f64; 3]) -> Vehicle {
        let body = self.by_length.iter().find(|(l, _)| size[0] < *l).map_or(&self.longer, |(_, b)| b).clone();
        Vehicle { p, heading, length: size[0], width: size[1], height: size[2], body, colour: self.colour }
    }
}

/// the map's observed vehicles (props of the kinds `props` names) as vehicles: measured length and
/// width, facing the prop's yaw, the body by length
pub fn from_props(map: &map::schema::Map, d: &Def) -> Vec<Vehicle> {
    let num = |p: &map::schema::Prop, k: &str| p.attrs.get(k).and_then(|v| v.trim().parse::<f64>().ok());
    map.props
        .iter()
        .filter(|p| d.props.contains(&p.kind))
        .filter_map(|p| {
            let (length, width) = (num(p, "length")?, num(p, "width")?);
            let body = d.by_length.iter().find(|(l, _)| length < *l).map_or(&d.longer, |(_, b)| b).clone();
            let colour = p.attrs.get("colour").and_then(|c| map::colour::parse(c)).unwrap_or(d.colour);
            Some(Vehicle { p: p.p, heading: p.yaw, length, width, height: if p.height > 0.0 { p.height } else { d.height }, body, colour })
        })
        .collect()
}

pub fn draw(b: &mut Builder, list: &[Vehicle], d: &Def) {
    for v in list {
        b.stand(b.ground().map(|g| g.at(v.p)));
        one(b, v, d);
    }
    b.stand(None);
}

fn one(b: &mut Builder, v: &Vehicle, d: &Def) {
    let body = d.body.get(&v.body).unwrap_or(&d.body[&d.unstated]);
    let fwd = [v.heading.sin(), v.heading.cos()];
    let side = [fwd[1], -fwd[0]];
    // a point at a share along the length, an offset across, a height
    let at = |s: f64, x: f64, z: f64| -> P3 { [v.p[0] + fwd[0] * (s - 0.5) * v.length + side[0] * x, v.p[1] + fwd[1] * (s - 0.5) * v.length + side[1] * x, z] };
    let paint = Paint::new("vehicle", v.colour);
    let glass = Paint::new("glass", d.glass);
    let belt = body.belt * v.height;
    // a band of the body between two heights (clipped to each section's sill and top): its sides,
    // its top and bottom where `cap`, and its ends
    let band = |b: &mut Builder, lo: f64, hi: f64, paint: &Paint, roof: Option<&Paint>| {
        let sec: Vec<(f64, f64, f64, f64)> = body.stations.iter().map(|q| (q[0], (q[1] * v.height).max(lo), (q[2] * v.height).min(hi), q[3] * v.width / 2.0)).collect();
        for w in sec.windows(2) {
            let ((s0, a0, t0, h0), (s1, a1, t1, h1)) = (w[0], w[1]);
            if t0 <= a0 && t1 <= a1 {
                continue;
            }
            let (t0, t1) = (t0.max(a0), t1.max(a1));
            for x in [-1.0, 1.0] {
                let (p, q, r, u) = (at(s0, x * h0, a0), at(s1, x * h1, a1), at(s1, x * h1, t1), at(s0, x * h0, t0));
                if x > 0.0 {
                    b.quad(p, q, r, u, paint);
                } else {
                    b.quad(q, p, u, r, paint);
                }
            }
            let top = roof.unwrap_or(paint);
            b.quad(at(s0, h0, t0), at(s1, h1, t1), at(s1, -h1, t1), at(s0, -h0, t0), top);
            b.quad(at(s0, -h0, a0), at(s1, -h1, a1), at(s1, h1, a1), at(s0, h0, a0), paint);
        }
        for (k, back) in [(0, true), (sec.len() - 1, false)] {
            let (s, a, t, h) = sec[k];
            if t > a {
                let (p, q, r, u) = (at(s, -h, a), at(s, h, a), at(s, h, t), at(s, -h, t));
                if back {
                    b.quad(q, p, u, r, paint);
                } else {
                    b.quad(p, q, r, u, paint);
                }
            }
        }
    };
    band(b, 0.0, belt, &paint, None);
    band(b, belt, v.height, &glass, Some(&paint));
    let r = body.wheel * v.height;
    for s in &body.axles {
        for x in [-1.0, 1.0] {
            let c = at(*s, x * (v.width / 2.0 - r / 2.0), r);
            b.plate(c, [fwd[0], fwd[1], 0.0], [0.0, 0.0, 1.0], &render_kit::solid::polygon(2.0 * r, 2.0 * r, d.sides, 0.0), r, &Paint::new("vehicle", d.tyre));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_body_takes_the_vehicles_size() {
        map::defs::init(&map::defs::test_root());
        let d = Def::load().unwrap();
        let v = Vehicle { p: [10.0, 0.0], heading: 0.0, length: 4.5, width: 1.8, height: 1.45, body: "no_such".into(), colour: [200, 20, 20] };
        let mut b = Builder::new(None);
        draw(&mut b, &[v], &d);
        let pieces = b.finish();
        let (lo, hi) = pieces.iter().filter_map(|p| p.mesh.bounds()).fold(([f32::MAX; 3], [f32::MIN; 3]), |(lo, hi), (a, c)| ([lo[0].min(a[0]), lo[1].min(a[1]), lo[2].min(a[2])], [hi[0].max(c[0]), hi[1].max(c[1]), hi[2].max(c[2])]));
        assert!((hi[1] - lo[1] - 4.5).abs() < 0.05, "as long as it is, heading north");
        assert!(hi[0] - lo[0] <= 1.8 + 1e-4 && hi[0] - lo[0] > 1.6);
        assert!((hi[2] - 1.45).abs() < 1e-4 && lo[2] >= -1e-6);
        assert!(pieces.iter().any(|p| p.material == "glass"), "a glazed cabin");
    }
}
