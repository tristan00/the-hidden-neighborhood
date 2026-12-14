//! A thing drawn from a part list (defs/render/parts.toml, one row per kind): posts, boxes, cones,
//! blobs, discs and plates, tubes along a path, profiles drawn along the thing's width, text plates;
//! each part's place and size a number or an expression over the thing's own measures (its height,
//! width, depth and numeric attributes), its colour the thing's stated colour where the part takes
//! it, its text the thing's. A part may repeat at a step (its values may use the copy's number `i`,
//! from 0), or be drawn only when an attribute says.
//!
//! The thing's frame: x across it, y out (the way it faces: a prop's bearing, away from the wall
//! for an element), z up from its foot. A plate's front faces out and its text reads from there.

use crate::expr::V;
use crate::solid::polygon;
use crate::text::Font;
use crate::{Builder, Paint, Pt, Rgb, P3};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(deny_unknown_fields)]
pub struct Repeat {
    /// how many (an expression is rounded down; none when under one)
    pub n: V,
    /// the offset from one to the next
    #[serde(default)]
    pub step: [V; 3],
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(deny_unknown_fields)]
pub struct Part {
    /// box, post, cone, blob, disc, plate, tube, profile, text
    pub shape: String,
    /// x, y of its centre, z of its foot (a tube's start)
    #[serde(default)]
    pub at: [V; 3],
    /// extent along x, y, z
    #[serde(default)]
    pub size: [V; 3],
    /// radius (post, cone, blob, disc, tube); a cone's top radius
    #[serde(default)]
    pub r: V,
    #[serde(default)]
    pub r1: V,
    /// a tube's further points after `at`
    #[serde(default)]
    pub path: Vec<[V; 3]>,
    /// a profile's cross-section: [y, z] points as shares of the size (y from -0.5, z from 0)
    #[serde(default)]
    pub profile: Vec<[f64; 2]>,
    /// corners of a plate or disc (a plate with none is a rectangle); sides of a post, cone, blob
    /// or tube (none: the table's `sides`)
    #[serde(default)]
    pub sides: usize,
    /// a plate's first corner, as a share of a turn round from the right
    #[serde(default)]
    pub start: f64,
    /// the axis a disc faces along: x, y or z
    #[serde(default)]
    pub axis: String,
    /// a box turned about the vertical through its centre, in turns
    #[serde(default)]
    pub turn: V,
    pub colour: Rgb,
    /// the thing's stated colour replaces `colour`
    #[serde(default)]
    pub tint: bool,
    /// key into the material table (none: the kind's)
    #[serde(default)]
    pub material: String,
    /// a text plate's letters (none: the thing's text) and their colour
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub ink: Rgb,
    /// a text plate's border in the ink's colour, as a share of the plate's height (0: none)
    #[serde(default)]
    pub border: f64,
    /// drawn only when the thing's attribute is this ("key=value"), is given at all ("key"), or is
    /// not given ("!key")
    #[serde(default)]
    pub when: String,
    #[serde(default)]
    pub repeat: Option<Repeat>,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(deny_unknown_fields)]
pub struct Kind {
    /// width, depth and height drawn when the thing does not state them
    pub size: [f64; 3],
    /// the material its parts take unless they name one
    pub material: String,
    /// further measures its parts use (a count, an arm's reach) when the thing does not state them
    #[serde(default)]
    pub vars: BTreeMap<String, f64>,
    pub parts: Vec<Part>,
    /// further parts by the thing's `form` attribute
    #[serde(default)]
    pub form: BTreeMap<String, Vec<Part>>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Table {
    /// sides of a round part that does not say
    pub sides: usize,
    /// how far letters stand in front of their plate (m)
    pub text_lift: f64,
    /// the kind drawn for a thing whose kind the table lacks: a plain marker that shows something
    /// stands there that nothing here knows how to draw
    pub unknown: String,
    pub kind: BTreeMap<String, Kind>,
}

/// what a part list is drawn for: where it stands and what it states
pub struct Thing<'a> {
    pub p: Pt,
    /// the unit direction it faces (y)
    pub out: Pt,
    /// the height of its foot over the ground (or over the stand the builder is set to)
    pub z: f64,
    /// stated measures: h, w, d and numeric attributes; what is missing comes from the kind's size
    pub nums: BTreeMap<String, f64>,
    pub attrs: &'a BTreeMap<String, String>,
    pub colour: Option<Rgb>,
    pub text: &'a str,
}

/// the parts table and the font its text plates use
pub struct Kit {
    pub table: Table,
    pub font: Font,
}

impl Kit {
    /// the table and its font, checked
    pub fn new(table: Table, font: Font) -> Result<Kit, String> {
        let k = Kit { table, font };
        k.check()?;
        Ok(k)
    }

    /// every kind's parts evaluate at its own size, and the marker for unknown kinds exists
    pub fn check(&self) -> Result<(), String> {
        if !self.table.kind.contains_key(&self.table.unknown) {
            return Err(format!("parts: the unknown marker {} has no row", self.table.unknown));
        }
        let none = BTreeMap::new();
        for (name, k) in &self.table.kind {
            let mut b = Builder::new(None);
            let t = Thing { p: [0.0, 0.0], out: [0.0, 1.0], z: 0.0, nums: BTreeMap::new(), attrs: &none, colour: None, text: "A" };
            for parts in std::iter::once(&k.parts).chain(k.form.values()) {
                for part in parts {
                    self.part(&mut b, k, part, &t).map_err(|e| format!("parts: [kind.{name}] {} part: {e}", part.shape))?;
                }
            }
        }
        Ok(())
    }

    /// draws the thing as its kind (the unknown marker when the table has no such kind); false
    /// when the kind was unknown
    pub fn draw(&self, b: &mut Builder, kind: &str, t: &Thing) -> Result<bool, String> {
        let (k, known) = match self.table.kind.get(kind) {
            Some(k) => (k, true),
            None => (&self.table.kind[&self.table.unknown], false),
        };
        let form = t.attrs.get("form").and_then(|f| k.form.get(f));
        for part in k.parts.iter().chain(form.into_iter().flatten()) {
            self.part(b, k, part, t).map_err(|e| format!("[kind.{kind}] {}: {e}", part.shape))?;
        }
        Ok(known)
    }

    fn part(&self, b: &mut Builder, k: &Kind, part: &Part, t: &Thing) -> Result<(), String> {
        if !part.when.is_empty() {
            let given = |key: &str| t.attrs.get(key).is_some_and(|v| !v.is_empty());
            let ok = match (part.when.split_once('='), part.when.strip_prefix('!')) {
                (Some((key, val)), _) => t.attrs.get(key).is_some_and(|v| v == val),
                (None, Some(key)) => !given(key),
                (None, None) => given(&part.when),
            };
            if !ok {
                return Ok(());
            }
        }
        let size = |n: &str| match n {
            "w" => Some(k.size[0]),
            "d" => Some(k.size[1]),
            "h" => Some(k.size[2]),
            _ => k.vars.get(n).copied(),
        };
        let stated = |n: &str| t.nums.get(n).copied().filter(|v| *v > 0.0).or_else(|| size(n));
        let (n, step) = match &part.repeat {
            Some(r) => {
                let ev = |v: &V| v.of(&stated);
                (ev(&r.n)?.floor().max(0.0) as usize, [ev(&r.step[0])?, ev(&r.step[1])?, ev(&r.step[2])?])
            }
            None => (1, [0.0; 3]),
        };
        let material = if part.material.is_empty() { &k.material } else { &part.material };
        let paint = Paint::new(material, if part.tint { t.colour.unwrap_or(part.colour) } else { part.colour });
        let sides = if part.sides > 0 { part.sides } else { self.table.sides };
        // the frame: x across (right of the way it faces), y out, z up
        let ax = [t.out[1], -t.out[0]];
        let w = |q: P3| -> P3 { [t.p[0] + ax[0] * q[0] + t.out[0] * q[1], t.p[1] + ax[1] * q[0] + t.out[1] * q[1], t.z + q[2]] };
        let w2 = |q: P3| -> Pt { [t.p[0] + ax[0] * q[0] + t.out[0] * q[1], t.p[1] + ax[1] * q[0] + t.out[1] * q[1]] };
        let xa: P3 = [ax[0], ax[1], 0.0];
        let ya: P3 = [t.out[0], t.out[1], 0.0];
        let za: P3 = [0.0, 0.0, 1.0];
        let neg = |v: P3| [-v[0], -v[1], -v[2]];
        for i in 0..n {
            let var = |name: &str| if name == "i" { Some(i as f64) } else { stated(name) };
            let ev = |v: &V| v.of(&var);
            let at = [ev(&part.at[0])?, ev(&part.at[1])?, ev(&part.at[2])?];
            let sz = [ev(&part.size[0])?, ev(&part.size[1])?, ev(&part.size[2])?];
            let (r, r1) = (ev(&part.r)?, ev(&part.r1)?);
            let path: Vec<P3> = part.path.iter().map(|q| Ok([ev(&q[0])?, ev(&q[1])?, ev(&q[2])?])).collect::<Result<_, String>>()?;
            let turn = ev(&part.turn)?;
            let o = [at[0] + step[0] * i as f64, at[1] + step[1] * i as f64, at[2] + step[2] * i as f64];
            let (z0, z1) = (t.z + o[2], t.z + o[2] + sz[2]);
            match part.shape.as_str() {
                "box" => {
                    let (s, c) = (std::f64::consts::TAU * turn).sin_cos();
                    let axis = [ax[0] * c + t.out[0] * s, ax[1] * c + t.out[1] * s];
                    b.boxy(w2(o), axis, sz[0], sz[1], z0, z1, &paint);
                }
                "post" => b.cylinder(w2(o), r, z0, z1, sides, &paint),
                "cone" => {
                    let top = if r > 0.0 { r1 / r } else { 0.0 };
                    b.revolve(w2(o), r, z0, z1, &[[0.0, 1.0], [1.0, top]], sides, &paint);
                }
                "blob" => {
                    // an ellipsoid: r across, sz[2] tall, from its foot
                    let outline: Vec<[f64; 2]> = (0..=sides / 2).map(|k| {
                        let a = std::f64::consts::PI * k as f64 / (sides / 2).max(1) as f64;
                        [(1.0 - a.cos()) / 2.0, a.sin()]
                    }).collect();
                    b.revolve(w2(o), r, z0, z1, &outline, sides, &paint);
                }
                "disc" => {
                    let (u, v) = match part.axis.as_str() {
                        "x" => (ya, za),
                        "z" => (xa, ya),
                        _ => (neg(xa), za),
                    };
                    let thick = match part.axis.as_str() {
                        "x" => sz[0],
                        "z" => sz[2],
                        _ => sz[1],
                    };
                    let c = w([o[0], o[1], o[2]]);
                    b.plate(c, u, v, &polygon(2.0 * r, 2.0 * r, sides, part.start), thick, &paint);
                }
                "plate" => {
                    let c = w([o[0], o[1], o[2] + sz[2] / 2.0]);
                    b.plate(c, neg(xa), za, &polygon(sz[0], sz[2], part.sides, part.start), sz[1], &paint);
                }
                "tube" => {
                    let mut prev = w(o);
                    for q in &path {
                        let next = w([q[0] + step[0] * i as f64, q[1] + step[1] * i as f64, q[2] + step[2] * i as f64]);
                        b.tube(prev, next, r, sides, &paint);
                        prev = next;
                    }
                }
                "profile" => {
                    // drawn along x across the thing's width; the builder's profile runs to the left
                    // of its line, which here is out
                    let (a, e) = (w2([o[0] - sz[0] / 2.0, o[1], 0.0]), w2([o[0] + sz[0] / 2.0, o[1], 0.0]));
                    let left = [-(e[1] - a[1]), e[0] - a[0]];
                    let sign = if left[0] * t.out[0] + left[1] * t.out[1] >= 0.0 { 1.0 } else { -1.0 };
                    let prof: Vec<[f64; 2]> = part.profile.iter().map(|q| [sign * q[0] * sz[1], z0 + q[1] * sz[2]]).collect();
                    let prof: Vec<[f64; 2]> = if sign < 0.0 { prof.into_iter().rev().collect() } else { prof };
                    b.extrude(a, e, &prof, &paint);
                }
                "text" => {
                    let c = w([o[0], o[1], o[2] + sz[2] / 2.0]);
                    b.plate(c, neg(xa), za, &polygon(sz[0], sz[2], 0, 0.0), sz[1], &paint);
                    let words = if part.text.is_empty() { t.text } else { part.text.as_str() };
                    // the thing's own lettering colour ("ink" = "r,g,b") over the part's
                    let own = t.attrs.get("ink").and_then(|v| {
                        let c: Vec<u8> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                        (c.len() == 3).then(|| [c[0], c[1], c[2]])
                    });
                    let ink = Paint::new(material, own.unwrap_or(part.ink));
                    let front = sz[1] / 2.0 + self.table.text_lift;
                    let at3 = |x: f64, y: f64| -> P3 { [c[0] - xa[0] * x + ya[0] * front, c[1] - xa[1] * x + ya[1] * front, c[2] + y] };
                    for q in self.font.layout(words, sz[0], sz[2]) {
                        b.quad(at3(q[0], q[1]), at3(q[2], q[1]), at3(q[2], q[3]), at3(q[0], q[3]), &ink);
                    }
                    if part.border > 0.0 {
                        // a frame just inside the plate's edge, as wide as the border share of its height
                        let (hw, hh, k) = (sz[0] / 2.0, sz[2] / 2.0, part.border * sz[2]);
                        for q in [[-hw, hh - k, hw, hh], [-hw, -hh, hw, -hh + k], [-hw, -hh, -hw + k, hh], [hw - k, -hh, hw, hh]] {
                            b.quad(at3(q[0], q[1]), at3(q[2], q[1]), at3(q[2], q[3]), at3(q[0], q[3]), &ink);
                        }
                    }
                }
                other => return Err(format!("unknown shape {other}")),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kit() -> Kit {
        let t: Table = toml::from_str(
            r#"
sides = 6
text_lift = 0.005
unknown = "marker"
[kind.marker]
size = [0.2, 0.2, 1.0]
material = "prop"
parts = [{ shape = "box", size = ["w", "d", "h"], colour = [128, 128, 128] }]
[kind.lamp]
size = [0.3, 0.3, 6.0]
material = "prop"
parts = [
  { shape = "post", r = 0.08, size = [0, 0, "h"], colour = [90, 90, 90] },
  { shape = "box", at = [0, 1.5, "h - 0.2"], size = [0.5, 0.3, 0.2], colour = [200, 200, 180], tint = true },
]
[kind.lamp.form]
arm = [{ shape = "tube", r = 0.04, at = [0, 0, "h - 0.1"], path = [[0, 1.5, "h - 0.1"]], colour = [90, 90, 90] }]
[kind.sign]
size = [0.6, 0.02, 2.2]
material = "sign"
parts = [
  { shape = "text", at = [0, 0.05, "h - 0.4"], size = ["w", "d", 0.4], colour = [250, 250, 250], ink = [0, 0, 0] },
  { shape = "box", at = [0, 0, 0], size = [0.05, 0.05, 0.1], colour = [0, 0, 0], repeat = { n = "floor(h)", step = [0, 0, 1] } },
]
"#,
        )
        .unwrap();
        let mut glyph = BTreeMap::new();
        glyph.insert("A".to_string(), vec!["#".to_string()]);
        let font = Font { cols: 1, rows: 1, gap: 1, line_gap: 1, margin: 0.1, max_lines: 2, glyph, fold: BTreeMap::new() };
        Kit { table: t, font }
    }

    fn thing<'a>(attrs: &'a BTreeMap<String, String>, h: f64) -> Thing<'a> {
        let mut nums = BTreeMap::new();
        nums.insert("h".to_string(), h);
        Thing { p: [10.0, 0.0], out: [0.0, 1.0], z: 0.0, nums, attrs, colour: Some([1, 2, 3]), text: "A" }
    }

    #[test]
    fn parts_follow_the_things_measures_and_form() {
        let k = kit();
        k.check().unwrap();
        let none = BTreeMap::new();
        let mut b = Builder::new(None);
        assert!(k.draw(&mut b, "lamp", &thing(&none, 8.0)).unwrap());
        let p = b.finish();
        let (lo, hi) = p[0].mesh.bounds().unwrap();
        assert!((hi[2] - 8.0).abs() < 1e-5 && lo[2] == 0.0, "as tall as the lamp says");
        assert!((hi[1] - 1.65).abs() < 1e-5, "the head out the way it faces");
        assert!(p[0].mesh.colours.contains(&[1, 2, 3]), "the stated colour on the tinted part");
        let plain = p[0].mesh.triangles();
        let mut attrs = BTreeMap::new();
        attrs.insert("form".to_string(), "arm".to_string());
        let mut b = Builder::new(None);
        k.draw(&mut b, "lamp", &thing(&attrs, 8.0)).unwrap();
        assert!(b.finish()[0].mesh.triangles() > plain, "the arm form adds its arm");
        let mut b = Builder::new(None);
        assert!(!k.draw(&mut b, "no_such", &thing(&none, 3.0)).unwrap(), "an unknown kind draws the marker");
        let (_, hi) = b.finish()[0].mesh.bounds().unwrap();
        assert!((hi[2] - 3.0).abs() < 1e-5, "the marker as tall as stated");
    }

    #[test]
    fn text_plates_and_repeats() {
        let k = kit();
        let none = BTreeMap::new();
        let mut b = Builder::new(None);
        k.draw(&mut b, "sign", &thing(&none, 2.2)).unwrap();
        let m = &b.finish()[0].mesh;
        // the plate (12 triangles), one lit dot (2), two repeated boxes (12 each)
        assert_eq!(m.triangles(), 12 + 2 + 24);
        // the letter stands in front of the plate's face (out, +y)
        let ink: Vec<&[f32; 3]> = m.positions.iter().zip(&m.colours).filter(|(_, c)| **c == [0, 0, 0] && true).map(|(p, _)| p).filter(|p| p[2] > 1.7).collect();
        assert!(ink.iter().all(|p| (p[1] - (0.05 + 0.01 + 0.005)).abs() < 1e-5), "{ink:?}");
    }
}
