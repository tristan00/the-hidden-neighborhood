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
            let length = num(p, "length")?.clamp(3.3, 5.6);
            let width = num(p, "width")?.clamp(1.62, 2.10);
            let body = d.by_length.iter().find(|(l, _)| length < *l).map_or(&d.longer, |(_, b)| b).clone();
            let colour = p.attrs.get("colour").and_then(|c| map::colour::parse(c)).unwrap_or_else(|| d.pick_colour(p.p, p.yaw));
            let base_h = if p.height > 0.0 { p.height } else { d.height };
            let height = if (base_h - d.height).abs() < 0.05 {
                match body.as_str() {
                    "suv" => 1.66,
                    "pickup" => 1.78,
                    "van" => 1.92,
                    _ => base_h,
                }
            } else {
                base_h
            };
            Some(Vehicle { p: p.p, heading: p.yaw, length, width, height, body, colour })
        })
        .collect()
}

/// draw vehicles; when `map` is provided, stand each vehicle cleanly atop any raised surface (curb/island)
pub fn draw(b: &mut Builder, map: Option<&map::schema::Map>, list: &[Vehicle], d: &Def) {
    let raised: Vec<(&[Vec<Pt>], f64, [f64; 4])> = map
        .into_iter()
        .flat_map(|m| m.surfaces.iter())
        .filter(|s| s.lift > 0.0 && !s.rings.is_empty())
        .map(|s| (s.rings.as_slice(), s.lift, render_kit::plane::bbox(&s.rings)))
        .collect();
    for v in list {
        let mut lift = 0.0f64;
        if !raised.is_empty() {
            let fwd = [v.heading.sin(), v.heading.cos()];
            let side = [fwd[1], -fwd[0]];
            let (hw, hl) = (v.width * 0.44, v.length * 0.34);
            let probes = [
                v.p,
                [v.p[0] + fwd[0] * hl + side[0] * hw, v.p[1] + fwd[1] * hl + side[1] * hw],
                [v.p[0] + fwd[0] * hl - side[0] * hw, v.p[1] + fwd[1] * hl - side[1] * hw],
                [v.p[0] - fwd[0] * hl + side[0] * hw, v.p[1] - fwd[1] * hl + side[1] * hw],
                [v.p[0] - fwd[0] * hl - side[0] * hw, v.p[1] - fwd[1] * hl - side[1] * hw],
            ];
            for (rings, l, bb) in &raised {
                if probes.iter().any(|q| q[0] >= bb[0] && q[0] <= bb[2] && q[1] >= bb[1] && q[1] <= bb[3] && render_kit::plane::inside(rings, *q)) {
                    lift = lift.max(*l);
                }
            }
        }
        b.stand(b.ground().map(|g| g.at(v.p) + lift));
        one(b, v, d);
    }
    b.stand(None);
}

fn norm3(v: P3) -> P3 {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(f64::EPSILON);
    [v[0] / l, v[1] / l, v[2] / l]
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
    let well_dark = Paint::new("prop", [18, 19, 21]);
    let belt = body.belt * v.height;
    let is_boxy = matches!(v.body.as_str(), "bus" | "tram" | "box");
    let cabin_taper = if is_boxy { 0.96 } else { 0.84 };

    // lower body with tucked rocker skirt, subtle curved flank, and chamfered beltline shoulder
    // using smooth cross-section normals so specular paint highlights roll across fenders and hood
    {
        let sec: Vec<(f64, f64, f64, f64)> = body
            .stations
            .iter()
            .map(|q| (q[0], q[1] * v.height, (q[2] * v.height).min(belt), q[3] * v.width / 2.0))
            .collect();
        // cross-section profile around each half-width: (height fraction, width scale, normal (side, up))
        let prof: [(f64, f64, f64, f64); 4] = if is_boxy {
            [(0.0, 0.97, 0.98, -0.2), (0.14, 1.0, 1.0, 0.0), (0.90, 1.0, 0.99, 0.14), (1.0, 0.97, 0.70, 0.71)]
        } else {
            [(0.0, 0.93, 0.92, -0.39), (0.16, 1.0, 0.99, -0.10), (0.82, 1.0, 0.98, 0.18), (1.0, 0.95, 0.62, 0.78)]
        };
        let mut rings: Vec<(f64, f64, f64, f64, [f64; 4], [f64; 4])> = Vec::with_capacity(sec.len());
        for &(s, a, t, hw) in &sec {
            let h = (t - a).max(0.0);
            let zs = [a + h * prof[0].0, a + h * prof[1].0, a + h * prof[2].0, a + h * prof[3].0];
            let ws = [hw * prof[0].1, hw * prof[1].1, hw * prof[2].1, hw * prof[3].1];
            rings.push((s, a, t, hw, zs, ws));
        }
        for w in rings.windows(2) {
            let ((s0, a0, t0, _, z0, w0), (s1, a1, t1, _, z1, w1)) = (w[0], w[1]);
            if t0 <= a0 && t1 <= a1 {
                continue;
            }
            for k in 0..3 {
                let band_paint = if k == 0 && !is_boxy { &trim } else { &paint };
                for x in [-1.0, 1.0] {
                    let na = norm3([side[0] * x * prof[k].2, side[1] * x * prof[k].2, prof[k].3]);
                    let nb = norm3([side[0] * x * prof[k + 1].2, side[1] * x * prof[k + 1].2, prof[k + 1].3]);
                    let (p, q, r, u) = (at(s0, x * w0[k], z0[k]), at(s1, x * w1[k], z1[k]), at(s1, x * w1[k + 1], z1[k + 1]), at(s0, x * w0[k + 1], z0[k + 1]));
                    if x > 0.0 {
                        b.quad_n(p, q, r, u, [na, na, nb, nb], band_paint);
                    } else {
                        b.quad_n(q, p, u, r, [na, na, nb, nb], band_paint);
                    }
                }
            }
            // smoothly crowned hood/boot/beltline deck and flat underbody
            let hood_crown = if is_boxy { 0.008 } else { 0.022 };
            let n_up = [0.0, 0.0, 1.0];
            let n_r = norm3([side[0] * 0.22, side[1] * 0.22, 0.975]);
            let n_l = norm3([-side[0] * 0.22, -side[1] * 0.22, 0.975]);
            b.quad_n(at(s0, w0[3], z0[3]), at(s1, w1[3], z1[3]), at(s1, 0.0, z1[3] + hood_crown), at(s0, 0.0, z0[3] + hood_crown), [n_r, n_r, n_up, n_up], &paint);
            b.quad_n(at(s0, 0.0, z0[3] + hood_crown), at(s1, 0.0, z1[3] + hood_crown), at(s1, -w1[3], z1[3]), at(s0, -w0[3], z0[3]), [n_up, n_up, n_l, n_l], &paint);
            b.quad(at(s0, -w0[0], z0[0]), at(s1, -w1[0], z1[0]), at(s1, w1[0], z1[0]), at(s0, w0[0], z0[0]), &well_dark);
        }
        // end caps of the lower body
        for (k, back) in [(0, true), (rings.len() - 1, false)] {
            let (s, a, t, _, zs, ws) = rings[k];
            if t > a {
                for j in 0..3 {
                    let (p, q, r, u) = (at(s, -ws[j], zs[j]), at(s, ws[j], zs[j]), at(s, ws[j + 1], zs[j + 1]), at(s, -ws[j + 1], zs[j + 1]));
                    if back {
                        b.quad(q, p, u, r, &paint);
                    } else {
                        b.quad(p, q, r, u, &paint);
                    }
                }
            }
        }
    }

    // tapered glazed greenhouse under a crowned painted roof, framed by sloped A/C pillars and side B-pillars;
    // stations rising less than 25% of cabin height above belt belong to the hood/boot, never the greenhouse
    let mut cabin_sec: Vec<(f64, f64, f64, f64, f64)> = Vec::with_capacity(body.stations.len());
    let span_cab = (v.height - belt).max(f64::EPSILON);
    let cab_min = belt + span_cab * 0.25;
    for q in &body.stations {
        let a = (q[1] * v.height).max(belt);
        let raw_t = (q[2] * v.height).min(v.height);
        let t = if raw_t >= cab_min { raw_t } else { a };
        let hw = q[3] * v.width / 2.0 * 0.95;
        let hb = hw * (1.0 + (cabin_taper - 1.0) * ((a - belt) / span_cab).clamp(0.0, 1.0));
        let ht = hw * (1.0 + (cabin_taper - 1.0) * ((t - belt) / span_cab).clamp(0.0, 1.0));
        cabin_sec.push((q[0], a, t, hb, ht));
    }
    let roof_crown = if is_boxy { 0.015 } else { 0.035 };
    for w in cabin_sec.windows(2) {
        let ((s0, a0, t0, hb0, ht0), (s1, a1, t1, hb1, ht1)) = (w[0], w[1]);
        if t0 <= a0 && t1 <= a1 {
            continue;
        }
        let (t0, t1) = (t0.max(a0), t1.max(a1));
        for x in [-1.0, 1.0] {
            let (p, q, r, u) = (at(s0, x * hb0, a0), at(s1, x * hb1, a1), at(s1, x * ht1, t1), at(s0, x * ht0, t0));
            if x > 0.0 {
                b.quad(p, q, r, u, &glass);
            } else {
                b.quad(q, p, u, r, &glass);
            }
        }
        let is_sloped_glass = (t1 - t0).abs() > span_cab * 0.25;
        if is_sloped_glass {
            // sloped windscreen or rear glass + solid painted A/C pillars framing both outer edges
            b.quad(at(s0, ht0, t0), at(s1, ht1, t1), at(s1, -ht1, t1), at(s0, -ht0, t0), &glass);
            let pillar_w = (v.width * 0.048).clamp(0.055, 0.11);
            let proud = 0.010;
            for x in [-1.0, 1.0] {
                let (o0, o1) = (x * (ht0 + proud), x * (ht1 + proud));
                let (i0, i1) = (x * (ht0 - pillar_w).max(0.0), x * (ht1 - pillar_w).max(0.0));
                if x > 0.0 {
                    b.quad(at(s0, o0, t0 + proud), at(s1, o1, t1 + proud), at(s1, i1, t1 + proud), at(s0, i0, t0 + proud), &paint);
                    b.quad(at(s0, o0, t0 - 0.02), at(s1, o1, t1 - 0.02), at(s1, o1, t1 + proud), at(s0, o0, t0 + proud), &paint);
                } else {
                    b.quad(at(s0, i0, t0 + proud), at(s1, i1, t1 + proud), at(s1, o1, t1 + proud), at(s0, o0, t0 + proud), &paint);
                    b.quad(at(s1, o1, t1 - 0.02), at(s0, o0, t0 - 0.02), at(s0, o0, t0 + proud), at(s1, o1, t1 + proud), &paint);
                }
            }
        } else {
            // crowned painted roof panel with side cant rails above the windows
            let mid_z0 = t0 + roof_crown;
            let mid_z1 = t1 + roof_crown;
            let edge_z0 = t0 - 0.015;
            let edge_z1 = t1 - 0.015;
            let n_up = [0.0, 0.0, 1.0];
            let n_r = norm3([side[0] * 0.35, side[1] * 0.35, 0.94]);
            let n_l = norm3([-side[0] * 0.35, -side[1] * 0.35, 0.94]);
            b.quad_n(at(s0, ht0, edge_z0), at(s1, ht1, edge_z1), at(s1, 0.0, mid_z1), at(s0, 0.0, mid_z0), [n_r, n_r, n_up, n_up], &paint);
            b.quad_n(at(s0, 0.0, mid_z0), at(s1, 0.0, mid_z1), at(s1, -ht1, edge_z1), at(s0, -ht0, edge_z0), [n_up, n_up, n_l, n_l], &paint);
            // painted upper roof cant rail strips flanking the side windows
            let rail_h = (span_cab * 0.14).clamp(0.04, 0.09);
            for x in [-1.0, 1.0] {
                let (rw0, rw1) = (x * (ht0 + 0.008), x * (ht1 + 0.008));
                let (p, q, r, u) = (at(s0, rw0, t0 - rail_h), at(s1, rw1, t1 - rail_h), at(s1, rw1, t1), at(s0, rw0, t0));
                if x > 0.0 {
                    b.quad(p, q, r, u, &paint);
                } else {
                    b.quad(q, p, u, r, &paint);
                }
            }
        }
    }
    for (k, back) in [(0, true), (cabin_sec.len() - 1, false)] {
        let (s, a, t, hb, ht) = cabin_sec[k];
        if t > a {
            let (p, q, r, u) = (at(s, -hb, a), at(s, hb, a), at(s, ht, t), at(s, -ht, t));
            if back {
                b.quad(q, p, u, r, &glass);
            } else {
                b.quad(p, q, r, u, &glass);
            }
        }
    }
    // vertical B/C/D pillars along the cabin sides, trimmed cleanly to the roofline at each station
    let cabin_at = |s: f64| -> Option<(f64, f64, f64)> {
        for w in cabin_sec.windows(2) {
            let ((s0, a0, t0, hb0, ht0), (s1, a1, t1, hb1, ht1)) = (w[0], w[1]);
            if s >= s0 - 1e-6 && s <= s1 + 1e-6 {
                let u = if (s1 - s0).abs() > 1e-9 { ((s - s0) / (s1 - s0)).clamp(0.0, 1.0) } else { 0.0 };
                let a = a0 + (a1 - a0) * u;
                let t = t0 + (t1 - t0) * u;
                let hb = hb0 + (hb1 - hb0) * u;
                let ht = ht0 + (ht1 - ht0) * u;
                return (t > a + 0.05).then_some((t, hb, ht));
            }
        }
        None
    };
    let cabin_stations: Vec<[f64; 4]> = body.stations.iter().copied().filter(|q| q[2] > body.belt + 0.15).collect();
    if let (Some(c0), Some(c1)) = (cabin_stations.first(), cabin_stations.last()) {
        let span = c1[0] - c0[0];
        if span > 0.12 {
            let pw = (0.048 / v.length.max(1.0)).clamp(0.010, 0.026);
            let mut ps: Vec<(f64, bool)> = vec![(c0[0], true), (c1[0], true)];
            if span > 0.30 {
                ps.push(((c0[0] + c1[0]) * 0.5, false));
            }
            if span > 0.60 {
                ps.push((c0[0] + span * 0.25, false));
                ps.push((c0[0] + span * 0.75, false));
            }
            for (s, painted) in ps {
                let s0 = (s - pw).max(c0[0]);
                let s1 = (s + pw).min(c1[0]);
                let (Some((t0, hb0, ht0)), Some((t1, hb1, ht1))) = (cabin_at(s0), cabin_at(s1)) else { continue };
                let pillar_mat = if painted { &paint } else { &trim };
                for x in [-1.0, 1.0] {
                    let (p, q, r, u) = (
                        at(s0, x * (hb0 + 0.008), belt),
                        at(s1, x * (hb1 + 0.008), belt),
                        at(s1, x * (ht1 + 0.008), t1),
                        at(s0, x * (ht0 + 0.008), t0),
                    );
                    if x > 0.0 {
                        b.quad(p, q, r, u, pillar_mat);
                    } else {
                        b.quad(q, p, u, r, pillar_mat);
                    }
                }
            }
        }
    }

    // 3D front & rear bumpers, recessed slatted radiator grille, framed headlights & ruby taillights
    let first = body.stations[0];
    let last = body.stations[body.stations.len() - 1];
    let hw_f = last[3] * v.width / 2.0;
    let hw_r = first[3] * v.width / 2.0;
    let (fs0, fs1) = (last[1] * v.height, (last[2] * v.height).min(belt));
    let (rs0, rs1) = (first[1] * v.height, (first[2] * v.height).min(belt));
    let lamp = Paint::new("lamp", [255, 246, 224]);
    let amber = Paint::new("signal", [235, 148, 24]);
    let tail = Paint::new("signal", [215, 28, 22]);
    let plate_paint = Paint::new("prop", [235, 235, 230]);
    let inv_len = 1.0 / v.length.max(1.0);
    if fs1 > fs0 {
        let fh = fs1 - fs0;
        // protruding 3D front bumper bar (front face at 1.0 + 0.055 * inv_len)
        let fc = at(1.0 + 0.025 * inv_len, 0.0, 0.0);
        b.boxy([fc[0], fc[1]], side, hw_f * 1.88, 0.06, fs0, fs0 + fh * 0.30, &trim);
        // dark radiator grille backing + metallic horizontal slats
        let gc = at(1.0 + 0.012 * inv_len, 0.0, 0.0);
        b.boxy([gc[0], gc[1]], side, hw_f * 0.90, 0.03, fs0 + fh * 0.38, fs0 + fh * 0.78, &well_dark);
        let slat_paint = Paint::new("rail", d.rim);
        for k in 0..3 {
            let sz = fs0 + fh * (0.45 + 0.12 * k as f64);
            b.boxy([fc[0], fc[1]], side, hw_f * 0.84, 0.015, sz, sz + 0.014, &slat_paint);
        }
        // framed headlight clusters in recessed dark bezels (bright main beam + outer amber indicator)
        let hb = 1.0 + 0.011 * inv_len;
        let hs = 1.0 + 0.018 * inv_len;
        for x in [-1.0, 1.0] {
            let (xa, xb) = (x * hw_f * 0.52, x * hw_f * 0.93);
            let (lo_x, hi_x) = (xa.min(xb), xa.max(xb));
            b.quad(at(hb, lo_x, fs0 + fh * 0.45), at(hb, hi_x, fs0 + fh * 0.45), at(hb, hi_x, fs0 + fh * 0.85), at(hb, lo_x, fs0 + fh * 0.85), &well_dark);
            let inset = (hi_x - lo_x) * 0.07;
            let (lx, hx) = (lo_x + inset, hi_x - inset);
            let split = if x > 0.0 { lx + (hx - lx) * 0.76 } else { lx + (hx - lx) * 0.24 };
            let (m0, m1, a0, a1) = if x > 0.0 { (lx, split, split, hx) } else { (split, hx, lx, split) };
            b.quad(at(hs, m0, fs0 + fh * 0.49), at(hs, m1, fs0 + fh * 0.49), at(hs, m1, fs0 + fh * 0.81), at(hs, m0, fs0 + fh * 0.81), &lamp);
            b.quad(at(hs, a0, fs0 + fh * 0.49), at(hs, a1, fs0 + fh * 0.49), at(hs, a1, fs0 + fh * 0.81), at(hs, a0, fs0 + fh * 0.81), &amber);
        }
        // front licence plate mounted flush on the bumper front face
        let ps = 1.0 + 0.058 * inv_len;
        b.quad(at(ps, -0.22, fs0 + fh * 0.08), at(ps, 0.22, fs0 + fh * 0.08), at(ps, 0.22, fs0 + fh * 0.24), at(ps, -0.22, fs0 + fh * 0.24), &plate_paint);
    }
    if rs1 > rs0 {
        let rh = rs1 - rs0;
        // 3D rear bumper + dark lower diffuser apron
        let rc = at(-0.025 * inv_len, 0.0, 0.0);
        b.boxy([rc[0], rc[1]], side, hw_r * 1.88, 0.06, rs0, rs0 + rh * 0.30, &trim);
        let diff_c = at(-0.032 * inv_len, 0.0, 0.0);
        b.boxy([diff_c[0], diff_c[1]], side, hw_r * 1.32, 0.02, rs0 + 0.01, rs0 + rh * 0.14, &well_dark);
        // recessed dark taillight housings framing ruby lamps, outer amber indicators & reverse strips
        let tb = -0.011 * inv_len;
        let ts = -0.017 * inv_len;
        for x in [-1.0, 1.0] {
            let (xa, xb) = (x * hw_r * 0.50, x * hw_r * 0.92);
            let (lo_x, hi_x) = (xa.min(xb), xa.max(xb));
            b.quad(at(tb, hi_x, rs0 + rh * 0.42), at(tb, lo_x, rs0 + rh * 0.42), at(tb, lo_x, rs0 + rh * 0.85), at(tb, hi_x, rs0 + rh * 0.85), &well_dark);
            let inset = (hi_x - lo_x) * 0.06;
            let (lx, hx) = (lo_x + inset, hi_x - inset);
            let split = if x > 0.0 { lx + (hx - lx) * 0.74 } else { lx + (hx - lx) * 0.26 };
            let (m0, m1, a0, a1) = if x > 0.0 { (lx, split, split, hx) } else { (split, hx, lx, split) };
            b.quad(at(ts, m1, rs0 + rh * 0.54), at(ts, m0, rs0 + rh * 0.54), at(ts, m0, rs0 + rh * 0.81), at(ts, m1, rs0 + rh * 0.81), &tail);
            b.quad(at(ts, a1, rs0 + rh * 0.54), at(ts, a0, rs0 + rh * 0.54), at(ts, a0, rs0 + rh * 0.81), at(ts, a1, rs0 + rh * 0.81), &amber);
            b.quad(at(ts, hx, rs0 + rh * 0.45), at(ts, lx, rs0 + rh * 0.45), at(ts, lx, rs0 + rh * 0.53), at(ts, hx, rs0 + rh * 0.53), &plate_paint);
        }
        // recessed licence plate surround + crisp European plate + subtle central badge
        b.quad(at(tb, 0.26, rs0 + rh * 0.32), at(tb, -0.26, rs0 + rh * 0.32), at(tb, -0.26, rs0 + rh * 0.53), at(tb, 0.26, rs0 + rh * 0.53), &well_dark);
        let rps = -0.017 * inv_len;
        b.quad(at(rps, 0.23, rs0 + rh * 0.34), at(rps, -0.23, rs0 + rh * 0.34), at(rps, -0.23, rs0 + rh * 0.50), at(rps, 0.23, rs0 + rh * 0.50), &plate_paint);
        // subtle tailpipe tip on passenger bodies
        if !is_boxy {
            let ex = at(-0.03 * inv_len, -hw_r * 0.62, rs0 + 0.03);
            b.boxy([ex[0], ex[1]], fwd, 0.08, 0.06, ex[2] - 0.025, ex[2] + 0.025, &Paint::new("rail", d.rim));
        }
    }
    // subtle roof shark-fin antenna on passenger cars
    if matches!(v.body.as_str(), "saloon" | "hatchback" | "suv") {
        let fin = at(0.32, 0.0, v.height + roof_crown);
        b.boxy([fin[0], fin[1]], fwd, 0.14, 0.028, fin[2] - 0.01, fin[2] + 0.055, &trim);
    }
    // side mirrors on stalks + subtle side door handles on passenger bodies
    if matches!(v.body.as_str(), "saloon" | "hatchback" | "suv" | "pickup" | "van") {
        let ms = body.stations.windows(2).find(|w| w[0][2] > body.belt && w[1][2] <= body.belt + 0.1).map_or(0.68, |w| w[0][0] * 0.35 + w[1][0] * 0.65);
        for x in [-1.0, 1.0] {
            let stalk = at(ms, x * (v.width / 2.0 + 0.01), belt + 0.01);
            b.boxy([stalk[0], stalk[1]], fwd, 0.06, 0.08, stalk[2], stalk[2] + 0.04, &trim);
            let mc = at(ms, x * (v.width / 2.0 + 0.085), belt + 0.035);
            b.boxy([mc[0], mc[1]], fwd, 0.11, 0.15, mc[2], mc[2] + 0.085, &paint);
            // subtle front door handle just below the beltline
            let hc = at((ms - 0.14).clamp(0.25, 0.72), x * (v.width / 2.0 + 0.012), belt - 0.10);
            b.boxy([hc[0], hc[1]], fwd, 0.14, 0.025, hc[2], hc[2] + 0.032, &trim);
        }
    }

    // dark recessed wheel-arch housings + sculpted rubber tyres + 5-spoke metallic alloy wheels
    let r = body.wheel * v.height;
    let tyre_w = (r * 0.74).clamp(0.16, 0.26);
    let tyre_paint = Paint::new("prop", d.tyre);
    let rim_paint = Paint::new("rail", d.rim);
    let tyre_ring = render_kit::solid::polygon(2.0 * r, 2.0 * r, d.sides, 0.0);
    let well_ring = render_kit::solid::polygon(2.26 * r, 2.26 * r, d.sides, 0.0);
    let rim_ring = render_kit::solid::polygon(1.32 * r, 1.32 * r, d.sides, 0.0);
    let drum_ring = render_kit::solid::polygon(1.16 * r, 1.16 * r, d.sides, 0.0);
    let hub_ring = render_kit::solid::polygon(0.36 * r, 0.36 * r, 8, 0.0);
    for s in &body.axles {
        for x in [-1.0, 1.0] {
            // dark fender well backing sits flush with body flank so tyre never clips into bright paint
            let wc = at(*s, x * (v.width / 2.0 - 0.015), r * 1.03);
            b.plate(wc, [fwd[0], fwd[1], 0.0], [0.0, 0.0, 1.0], &well_ring, 0.06, &well_dark);
            // rubber tyre
            let c = at(*s, x * (v.width / 2.0 - tyre_w * 0.38), r);
            b.plate(c, [fwd[0], fwd[1], 0.0], [0.0, 0.0, 1.0], &tyre_ring, tyre_w, &tyre_paint);
            // outer alloy rim lip, dark recessed brake backing, centre hubcap, and 5 alloy spokes
            let face_x = v.width / 2.0 + tyre_w * 0.12;
            let rc = at(*s, x * (face_x - 0.008), r);
            b.plate(rc, [fwd[0], fwd[1], 0.0], [0.0, 0.0, 1.0], &rim_ring, 0.025, &rim_paint);
            let dc = at(*s, x * (face_x + 0.005), r);
            b.plate(dc, [fwd[0], fwd[1], 0.0], [0.0, 0.0, 1.0], &drum_ring, 0.012, &well_dark);
            let hc = at(*s, x * (face_x + 0.008), r);
            b.plate(hc, [fwd[0], fwd[1], 0.0], [0.0, 0.0, 1.0], &hub_ring, 0.014, &rim_paint);
            for k in 0..5 {
                let a = std::f64::consts::TAU * k as f64 / 5.0;
                let (sa, ca) = a.sin_cos();
                let sp_r = r * 0.58;
                let p0 = at(*s, x * (face_x + 0.009), r);
                let p1 = [p0[0] + fwd[0] * ca * sp_r, p0[1] + fwd[1] * ca * sp_r, p0[2] + sa * sp_r];
                b.tube(p0, p1, r * 0.048, 6, &rim_paint);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sculpted_vehicle_builds_valid_geometry_for_all_bodies() {
        let mut body = BTreeMap::new();
        body.insert(
            "saloon".into(),
            Body {
                stations: vec![
                    [0.0, 0.24, 0.56, 0.88],
                    [0.22, 0.19, 0.69, 1.0],
                    [0.35, 0.19, 0.99, 0.96],
                    [0.61, 0.19, 1.0, 0.96],
                    [0.76, 0.19, 0.63, 1.0],
                    [1.0, 0.25, 0.46, 0.86],
                ],
                belt: 0.61,
                axles: vec![0.2, 0.8],
                wheel: 0.22,
            },
        );
        let d = Def {
            unstated: "saloon".into(),
            glass: [36, 46, 54],
            tyre: [28, 29, 31],
            rim: [195, 200, 208],
            trim: [38, 40, 44],
            sides: 16,
            props: vec!["car".into()],
            by_length: vec![],
            longer: "saloon".into(),
            height: 1.5,
            colour: [180, 184, 188],
            palette: vec![],
            body,
        };
        let v = Vehicle { p: [0.0, 0.0], heading: 0.3, length: 4.5, width: 1.85, height: 1.48, body: "saloon".into(), colour: [210, 212, 216] };
        let mut b = Builder::new(None);
        draw(&mut b, None, std::slice::from_ref(&v), &d);
        let pieces = b.finish();
        assert!(pieces.iter().any(|p| p.material == "vehicle"));
        assert!(pieces.iter().any(|p| p.material == "window"));
        assert!(pieces.iter().any(|p| p.material == "lamp"));
        assert!(pieces.iter().any(|p| p.material == "signal"));
        assert!(pieces.iter().any(|p| p.material == "rail"));
        for p in &pieces {
            assert!(p.mesh.positions.iter().all(|q| q.iter().all(|v| v.is_finite())));
            assert!(p.mesh.normals.iter().all(|n| (n[0] * n[0] + n[1] * n[1] + n[2] * n[2] - 1.0).abs() < 1e-3));
        }
        // hood segment (s in 0.76..1.0) must not emit glass beyond the windscreen base at s = 0.76
        let glass = pieces.iter().find(|p| p.material == "window").unwrap();
        let fwd = [v.heading.sin() as f32, v.heading.cos() as f32];
        let max_fwd = glass.mesh.positions.iter().map(|q| q[0] * fwd[0] + q[1] * fwd[1]).fold(f32::NEG_INFINITY, f32::max);
        assert!(max_fwd <= (0.26 * v.length) as f32 + 0.02, "windscreen glass should stop cleanly at hood seam, got max_fwd={max_fwd}");
    }
}
