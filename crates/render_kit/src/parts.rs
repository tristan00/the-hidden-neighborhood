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
    /// direct [w, d, h] measures (<= 0.0 falls back to `nums` or the kind's default size)
    pub size: [f64; 3],
    /// further stated numeric attributes; empty for common props/furniture (avoids BTreeMap alloc)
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
    /// the terrain drop from `base_z` down to the lowest corner of a thing's footprint (`w` wide
    /// across `out`, `y0..=y1` along `out`), so props and building steps on sloped hillsides can
    /// extend their plinths/posts cleanly into the earth without floating
    pub fn footprint_drop(&self, g: &crate::Grid, kind: &str, p: Pt, out: Pt, size: [f64; 3], centered: bool, base_z: f64) -> f64 {
        let Some(k) = self.table.kind.get(kind).filter(|k| k.vars.contains_key("drop")) else { return 0.0 };
        let w = if size[0] > 0.0 { size[0] } else { k.size[0] };
        let d = if size[1] > 0.0 { size[1] } else { k.size[1] };
        if w <= 0.0 && d <= 0.0 {
            return 0.0;
        }
        let ax = [out[1], -out[0]];
        let (y0, y1) = if centered { (-d * 0.5, d * 0.5) } else { (0.0, d) };
        let mut lo = base_z;
        for sx in [-0.5, 0.5] {
            for sy in [y0, y1] {
                let q = [p[0] + ax[0] * sx * w + out[0] * sy, p[1] + ax[1] * sx * w + out[1] * sy];
                lo = lo.min(g.at(q));
            }
        }
        (base_z - lo).clamp(0.0, 4.0)
    }

    /// the table and its font, checked
    pub fn new(table: Table, font: Font) -> Result<Kit, String> {
        let k = Kit { table, font };
        k.check()?;
        Ok(k)
    }

    /// process-wide cached part kit, loaded and validated once on first use
    pub fn shared(load: impl FnOnce() -> Result<Kit, String>) -> Result<&'static Kit, String> {
        static KIT: std::sync::OnceLock<Result<Kit, String>> = std::sync::OnceLock::new();
        match KIT.get_or_init(load) {
            Ok(k) => Ok(k),
            Err(e) => Err(e.clone()),
        }
    }

    /// every kind's parts evaluate at its own size, and the marker for unknown kinds exists
    pub fn check(&self) -> Result<(), String> {
        if !self.table.kind.contains_key(&self.table.unknown) {
            return Err(format!("parts: the unknown marker {} has no row", self.table.unknown));
        }
        let none = BTreeMap::new();
        for (name, k) in &self.table.kind {
            let mut b = Builder::new(None);
            let t = Thing { p: [0.0, 0.0], out: [0.0, 1.0], z: 0.0, size: [0.0; 3], nums: BTreeMap::new(), attrs: &none, colour: None, text: "A" };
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
        let resolve_dim = |direct: f64, key: &str, fallback: f64| -> f64 {
            if direct > 0.0 {
                direct
            } else if !t.nums.is_empty() {
                t.nums.get(key).copied().filter(|v| *v > 0.0).unwrap_or(fallback)
            } else {
                fallback
            }
        };
        let dw = resolve_dim(t.size[0], "w", k.size[0]);
        let dd = resolve_dim(t.size[1], "d", k.size[1]);
        let dh = resolve_dim(t.size[2], "h", k.size[2]);
        let extra = |n: &str| {
            if !t.nums.is_empty() {
                if let Some(&v) = t.nums.get(n) {
                    if v > 0.0 {
                        return Some(v);
                    }
                }
            }
            k.vars.get(n).copied()
        };
        let (n, step) = match &part.repeat {
            Some(r) => {
                let ev = |v: &V| v.eval_fast(dw, dd, dh, None, &extra);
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
            let ev = |v: &V| v.eval_fast(dw, dd, dh, Some(i as f64), &extra);
            let at = [ev(&part.at[0])?, ev(&part.at[1])?, ev(&part.at[2])?];
            let sz = [ev(&part.size[0])?, ev(&part.size[1])?, ev(&part.size[2])?];
            let (r, r1) = (ev(&part.r)?, ev(&part.r1)?);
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
                    let half = (sides / 2).max(1);
                    let mut stack_buf = [[0.0f64; 2]; 17];
                    if half < stack_buf.len() {
                        for k in 0..=half {
                            let a = std::f64::consts::PI * k as f64 / half as f64;
                            stack_buf[k] = [(1.0 - a.cos()) / 2.0, a.sin()];
                        }
                        b.revolve(w2(o), r, z0, z1, &stack_buf[..=half], sides, &paint);
                    } else {
                        let outline: Vec<[f64; 2]> = (0..=half)
                            .map(|k| {
                                let a = std::f64::consts::PI * k as f64 / half as f64;
                                [(1.0 - a.cos()) / 2.0, a.sin()]
                            })
                            .collect();
                        b.revolve(w2(o), r, z0, z1, &outline, sides, &paint);
                    }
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
                    for q in &part.path {
                        let pq = [ev(&q[0])?, ev(&q[1])?, ev(&q[2])?];
                        let next = w([pq[0] + step[0] * i as f64, pq[1] + step[1] * i as f64, pq[2] + step[2] * i as f64]);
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
                    let draw_face = |b: &mut Builder, sign: f64| {
                        let at3 = |x: f64, y: f64| -> P3 { [c[0] - xa[0] * (x * sign) + ya[0] * (front * sign), c[1] - xa[1] * (x * sign) + ya[1] * (front * sign), c[2] + y] };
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
                    };
                    draw_face(b, 1.0);
                    // thin double-sided blades (e.g. street name signs) carry lettering and border on both sides
                    if sz[1] <= 0.05 && (!words.is_empty() || part.border > 0.0) {
                        draw_face(b, -1.0);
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
    use std::sync::Arc;

    #[test]
    fn footprint_drop_measures_downhill_corner_on_sloped_grid() {
        // grid sloping downward along +x by 0.5 m per metre (z = 10 - 0.5 * x)
        let (nx, ny) = (11, 11);
        let mut z = Vec::with_capacity(nx * ny);
        for _ in 0..ny {
            for i in 0..nx {
                z.push(10.0 - 0.5 * i as f32);
            }
        }
        let g = crate::Grid { cell: 1.0, x0: 0.0, y0: 0.0, nx, ny, z: Arc::from(z) };
        let mut kind = BTreeMap::new();
        kind.insert("shed".into(), Kind { size: [2.0, 2.0, 2.2], material: "wall".into(), vars: BTreeMap::from([("drop".into(), 0.0)]), ..Default::default() });
        kind.insert("post".into(), Kind { size: [2.0, 2.0, 2.2], material: "wall".into(), ..Default::default() });
        let kit = Kit { table: Table { sides: 8, text_lift: 0.004, unknown: "shed".into(), kind }, font: Font::default() };
        let drop = kit.footprint_drop(&g, "shed", [5.0, 5.0], [0.0, 1.0], [0.0; 3], true, g.at([5.0, 5.0]));
        assert!((drop - 0.5).abs() < 1e-4, "expected 0.5 m downhill drop across 2 m width, got {drop}");
        // explicit width overrides kind default
        let wide_drop = kit.footprint_drop(&g, "shed", [5.0, 5.0], [0.0, 1.0], [4.0, 2.0, 2.2], true, g.at([5.0, 5.0]));
        assert!((wide_drop - 1.0).abs() < 1e-4, "expected 1.0 m downhill drop across 4 m width, got {wide_drop}");
        // kinds without a `drop` var skip terrain sampling and return zero
        assert_eq!(kit.footprint_drop(&g, "post", [5.0, 5.0], [0.0, 1.0], [0.0; 3], true, g.at([5.0, 5.0])), 0.0);
        // flat grid produces zero drop
        let flat = crate::Grid { cell: 1.0, x0: 0.0, y0: 0.0, nx: 4, ny: 4, z: Arc::from(vec![3.0; 16]) };
        assert_eq!(kit.footprint_drop(&flat, "shed", [2.0, 2.0], [0.0, 1.0], [0.0; 3], true, 3.0), 0.0);
    }
}
