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
    rim: Rgb,
    trim: Rgb,
    /// sides of a wheel
    sides: usize,
    /// prop kinds drawn as vehicles, the body by length, the height and colour where unstated
    pub props: Vec<String>,
    by_length: Vec<(f64, String)>,
    longer: String,
    height: f64,
    colour: Rgb,
    #[serde(default)]
    palette: Vec<Rgb>,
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

    /// deterministic paint colour from the automotive palette for unstated vehicles
    fn pick_colour(&self, p: Pt, heading: f64) -> Rgb {
        if self.palette.is_empty() {
            return self.colour;
        }
        let h = ((p[0] * 12.9898 + p[1] * 78.233 + heading * 37.719).sin() * 43758.5453).fract().abs();
        self.palette[(h * self.palette.len() as f64) as usize % self.palette.len()]
    }

    /// number of distinct automotive palette colours available for moving traffic instancing
    pub fn palette_len(&self) -> usize {
        self.palette.len().max(1)
    }

    /// local-space vehicle of a size at the origin facing north with a stable palette colour slot
    pub fn of_slot(&self, size: [f64; 3], slot: usize) -> Vehicle {
        let body = self.by_length.iter().find(|(l, _)| size[0] < *l).map_or(&self.longer, |(_, b)| b).clone();
        let colour = if self.palette.is_empty() { self.colour } else { self.palette[slot % self.palette.len()] };
        Vehicle { p: [0.0, 0.0], heading: 0.0, length: size[0], width: size[1], height: size[2], body, colour }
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
            let colour = p.attrs.get("colour").and_then(|c| map::colour::parse(c)).unwrap_or_else(|| d.pick_colour(p.p, p.yaw));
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
    let glass = Paint::new("window", d.glass);
    let trim = Paint::new("prop", d.trim);
    let belt = body.belt * v.height;
    let cabin_taper = if matches!(v.body.as_str(), "bus" | "tram" | "box") { 0.96 } else { 0.85 };
    // a band of the body between two heights (clipped to each section's sill and top): its sides,
    // its top and bottom, and its ends; upper cabin bands taper smoothly inward toward the roof
    let band = |b: &mut Builder, lo: f64, hi: f64, top_scale: f64, paint: &Paint, roof: Option<&Paint>| {
        let sec: Vec<(f64, f64, f64, f64, f64)> = body
            .stations
            .iter()
            .map(|q| {
                let a = (q[1] * v.height).max(lo);
                let t = (q[2] * v.height).min(hi);
                let hw = q[3] * v.width / 2.0;
                let span = (hi - lo).max(f64::EPSILON);
                let hb = hw * (1.0 + (top_scale - 1.0) * ((a - lo) / span).clamp(0.0, 1.0));
                let ht = hw * (1.0 + (top_scale - 1.0) * ((t - lo) / span).clamp(0.0, 1.0));
                (q[0], a, t, hb, ht)
            })
            .collect();
        for w in sec.windows(2) {
            let ((s0, a0, t0, hb0, ht0), (s1, a1, t1, hb1, ht1)) = (w[0], w[1]);
            if t0 <= a0 && t1 <= a1 {
                continue;
            }
            let (t0, t1) = (t0.max(a0), t1.max(a1));
            for x in [-1.0, 1.0] {
                let (p, q, r, u) = (at(s0, x * hb0, a0), at(s1, x * hb1, a1), at(s1, x * ht1, t1), at(s0, x * ht0, t0));
                if x > 0.0 {
                    b.quad(p, q, r, u, paint);
                } else {
                    b.quad(q, p, u, r, paint);
                }
            }
            let is_sloped_glass = roof.is_some() && (t1 - t0).abs() > (hi - lo) * 0.25;
            let top = if is_sloped_glass { paint } else { roof.unwrap_or(paint) };
            b.quad(at(s0, ht0, t0), at(s1, ht1, t1), at(s1, -ht1, t1), at(s0, -ht0, t0), top);
            b.quad(at(s0, -hb0, a0), at(s1, -hb1, a1), at(s1, hb1, a1), at(s0, hb0, a0), paint);
        }
        for (k, back) in [(0, true), (sec.len() - 1, false)] {
            let (s, a, t, hb, ht) = sec[k];
            if t > a {
                let (p, q, r, u) = (at(s, -hb, a), at(s, hb, a), at(s, ht, t), at(s, -ht, t));
                if back {
                    b.quad(q, p, u, r, paint);
                } else {
                    b.quad(p, q, r, u, paint);
                }
            }
        }
    };
    // lower body with subtle rocker/bumper base trim and tapered glazed greenhouse under painted roof
    band(b, 0.0, belt, 1.0, &paint, None);
    band(b, belt, v.height, cabin_taper, &glass, Some(&paint));
    // body-coloured window pillars along the cabin sides so vehicles read as framed windows
    let cabin_stations: Vec<[f64; 4]> = body.stations.iter().copied().filter(|q| q[2] > body.belt + 0.15).collect();
    if let (Some(c0), Some(c1)) = (cabin_stations.first(), cabin_stations.last()) {
        let span = c1[0] - c0[0];
        if span > 0.12 {
            let pw = (0.045 / v.length.max(1.0)).clamp(0.008, 0.025);
            let mut ps = vec![c0[0], c1[0]];
            if span > 0.35 {
                ps.push((c0[0] + c1[0]) * 0.5);
            }
            for s in ps {
                let s0 = (s - pw).max(c0[0]);
                let s1 = (s + pw).min(c1[0]);
                let hw_b = v.width / 2.0 + 0.004;
                let hw_t = v.width / 2.0 * cabin_taper + 0.004;
                for x in [-1.0, 1.0] {
                    let (p, q, r, u) = (at(s0, x * hw_b, belt), at(s1, x * hw_b, belt), at(s1, x * hw_t, v.height), at(s0, x * hw_t, v.height));
                    if x > 0.0 {
                        b.quad(p, q, r, u, &paint);
                    } else {
                        b.quad(q, p, u, r, &paint);
                    }
                }
            }
        }
    }
    // front & rear bumpers, radiator grille, headlights (warm glow at night) and red taillights
    let first = body.stations[0];
    let last = body.stations[body.stations.len() - 1];
    let hw_f = last[3] * v.width / 2.0;
    let hw_r = first[3] * v.width / 2.0;
    let (fs0, fs1) = (last[1] * v.height, (last[2] * v.height).min(belt));
    let (rs0, rs1) = (first[1] * v.height, (first[2] * v.height).min(belt));
    let lamp = Paint::new("lamp", [255, 246, 224]);
    let tail = Paint::new("signal", [215, 28, 22]);
    let plate_paint = Paint::new("prop", [235, 235, 230]);
    if fs1 > fs0 {
        let fh = fs1 - fs0;
        // lower front bumper strip & recessed grille
        b.quad(at(1.003, -hw_f * 0.94, fs0), at(1.003, hw_f * 0.94, fs0), at(1.003, hw_f * 0.94, fs0 + fh * 0.28), at(1.003, -hw_f * 0.94, fs0 + fh * 0.28), &trim);
        b.quad(at(1.003, -hw_f * 0.44, fs0 + fh * 0.36), at(1.003, hw_f * 0.44, fs0 + fh * 0.36), at(1.003, hw_f * 0.44, fs0 + fh * 0.78), at(1.003, -hw_f * 0.44, fs0 + fh * 0.78), &trim);
        // pair of headlights
        for x in [-1.0, 1.0] {
            let (xa, xb) = (x * hw_f * 0.56, x * hw_f * 0.9);
            let (lo_x, hi_x) = (xa.min(xb), xa.max(xb));
            b.quad(at(1.004, lo_x, fs0 + fh * 0.48), at(1.004, hi_x, fs0 + fh * 0.48), at(1.004, hi_x, fs0 + fh * 0.82), at(1.004, lo_x, fs0 + fh * 0.82), &lamp);
        }
        // front plate
        b.quad(at(1.005, -0.22, fs0 + fh * 0.08), at(1.005, 0.22, fs0 + fh * 0.08), at(1.005, 0.22, fs0 + fh * 0.24), at(1.005, -0.22, fs0 + fh * 0.24), &plate_paint);
    }
    if rs1 > rs0 {
        let rh = rs1 - rs0;
        b.quad(at(-0.003, hw_r * 0.94, rs0), at(-0.003, -hw_r * 0.94, rs0), at(-0.003, -hw_r * 0.94, rs0 + rh * 0.28), at(-0.003, hw_r * 0.94, rs0 + rh * 0.28), &trim);
        for x in [-1.0, 1.0] {
            let (xa, xb) = (x * hw_r * 0.56, x * hw_r * 0.9);
            let (lo_x, hi_x) = (xa.min(xb), xa.max(xb));
            b.quad(at(-0.004, hi_x, rs0 + rh * 0.52), at(-0.004, lo_x, rs0 + rh * 0.52), at(-0.004, lo_x, rs0 + rh * 0.82), at(-0.004, hi_x, rs0 + rh * 0.82), &tail);
        }
        b.quad(at(-0.005, 0.22, rs0 + rh * 0.28), at(-0.005, -0.22, rs0 + rh * 0.28), at(-0.005, -0.22, rs0 + rh * 0.44), at(-0.005, 0.22, rs0 + rh * 0.44), &plate_paint);
    }
    // side mirrors on passenger bodies just aft of the windscreen base
    if matches!(v.body.as_str(), "saloon" | "hatchback" | "suv" | "pickup" | "van") {
        let ms = body.stations.windows(2).find(|w| w[0][2] > body.belt && w[1][2] <= body.belt + 0.1).map_or(0.68, |w| w[0][0] * 0.35 + w[1][0] * 0.65);
        for x in [-1.0, 1.0] {
            let mc = at(ms, x * (v.width / 2.0 + 0.07), belt + 0.04);
            b.boxy([mc[0], mc[1]], fwd, 0.12, 0.16, mc[2], mc[2] + 0.09, &paint);
        }
    }
    // matte rubber tyres flush with the fender outer edge + metallic alloy wheel rims
    let r = body.wheel * v.height;
    let tyre_w = (r * 0.72).clamp(0.16, 0.26);
    let tyre_paint = Paint::new("prop", d.tyre);
    let rim_paint = Paint::new("rail", d.rim);
    let tyre_ring = render_kit::solid::polygon(2.0 * r, 2.0 * r, d.sides, 0.0);
    let rim_ring = render_kit::solid::polygon(1.24 * r, 1.24 * r, d.sides, 0.0);
    for s in &body.axles {
        for x in [-1.0, 1.0] {
            let c = at(*s, x * (v.width / 2.0 - tyre_w * 0.42), r);
            b.plate(c, [fwd[0], fwd[1], 0.0], [0.0, 0.0, 1.0], &tyre_ring, tyre_w, &tyre_paint);
            let rc = at(*s, x * (v.width / 2.0 + 0.015), r);
            b.plate(rc, [fwd[0], fwd[1], 0.0], [0.0, 0.0, 1.0], &rim_ring, 0.03, &rim_paint);
        }
    }
}
