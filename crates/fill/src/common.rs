//! What the fill modules share: measured-or-default values, deterministic draws, small geometry.

use crate::Ctx;
use map::gx::{self, P};
use map::schema::{Building, Map, Pt};
use serde::Deserialize;
use std::collections::BTreeMap;

pub use map::gx::GridMap as FastMap;

pub fn p(a: Pt) -> P {
    P { x: a[0], y: a[1] }
}
pub fn pt(a: P) -> Pt {
    gx::round_pt(a)
}
pub fn line(l: &[Pt]) -> Vec<P> {
    l.iter().map(|a| p(*a)).collect()
}

/// a value no measurement gave: what it is, where it comes from, and the countries (ISO 3166-1
/// alpha-3, `defs/countries.toml` codes, or `@group`s of them) the source covers; empty `coverage` = a physical or
/// international standard that holds anywhere
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Cited {
    pub value: toml::Value,
    pub source: String,
    #[serde(default)]
    pub coverage: Vec<String>,
}

impl Cited {
    /// an entry `@group` stands for the countries `defs/fill/coverage.toml` lists under the group
    /// (the parties to a convention, the users of a sign manual)
    pub fn covers(&self, country: Option<&str>) -> bool {
        self.coverage.is_empty()
            || country.is_some_and(|c| {
                self.coverage.iter().any(|x| match x.strip_prefix('@') {
                    Some(g) => groups().get(g).is_some_and(|l| l.iter().any(|y| y == c)),
                    None => x == c,
                })
            })
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Coverage {
    group: BTreeMap<String, Vec<String>>,
}

fn groups() -> &'static BTreeMap<String, Vec<String>> {
    static G: std::sync::OnceLock<BTreeMap<String, Vec<String>>> = std::sync::OnceLock::new();
    G.get_or_init(|| map::defs::load::<Coverage>("fill/coverage").map(|c| c.group).unwrap_or_default())
}

/// the first default whose source covers the place, else the first default (its source is in the
/// ledger with the value)
pub fn cited<'a>(c: &Ctx, list: &'a [Cited]) -> Option<&'a Cited> {
    list.iter().find(|d| d.covers(c.country.as_deref())).or(list.first())
}

pub fn num(v: &toml::Value) -> Option<f64> {
    v.as_float().or_else(|| v.as_integer().map(|i| i as f64))
}

/// a measured value when there are enough samples, else a cited default (`cited`); logged in the
/// ledger either way (None when neither: the caller logs a gap and fills nothing)
pub fn measured_or(c: &mut Ctx, path: &str, measured: Option<f64>, samples: usize, min_samples: usize, defaults: &[Cited]) -> Option<f64> {
    if let Some(v) = measured.filter(|_| samples >= min_samples) {
        c.ledger.param(path, serde_json::json!(v), true, samples);
        return Some(v);
    }
    let d = cited(c, defaults).and_then(|d| num(&d.value).map(|v| (v, d.source.clone())))?;
    c.ledger.param(path, serde_json::json!({ "value": d.0, "source": d.1 }), false, samples);
    Some(d.0)
}

/// Deterministic draws without a random generator: each pick goes to the choice furthest behind
/// its share so far, so the picks match the shares as closely as whole counts allow (largest
/// remainder). Ties go to the first choice.
#[derive(Default, Clone, Debug)]
pub struct Quota {
    given: Vec<f64>,
    n: f64,
}

impl Quota {
    pub fn pick(&mut self, weights: &[f64]) -> Option<usize> {
        let total: f64 = weights.iter().sum();
        if total <= 0.0 {
            return None;
        }
        self.given.resize(weights.len(), 0.0);
        self.n += 1.0;
        let i = (0..weights.len()).max_by(|&a, &b| (weights[a] / total * self.n - self.given[a]).total_cmp(&(weights[b] / total * self.n - self.given[b])).then(b.cmp(&a)))?;
        self.given[i] += 1.0;
        Some(i)
    }
    /// a yes in `share` of the calls
    pub fn yes(&mut self, share: f64) -> bool {
        self.pick(&[share.clamp(0.0, 1.0), 1.0 - share.clamp(0.0, 1.0)]) == Some(0)
    }
}

/// counts of observed values, with deterministic draws in their proportions
#[derive(Default, Clone, Debug)]
pub struct Dist {
    pub counts: BTreeMap<String, f64>,
    q: Quota,
}

impl Dist {
    pub fn add(&mut self, v: &str) {
        *self.counts.entry(v.to_string()).or_default() += 1.0;
    }
    pub fn n(&self) -> usize {
        self.counts.values().sum::<f64>() as usize
    }
    pub fn draw(&mut self) -> Option<String> {
        let keys: Vec<&String> = self.counts.keys().collect();
        let w: Vec<f64> = self.counts.values().copied().collect();
        let i = self.q.pick(&w)?;
        Some(keys[i].clone())
    }
}

pub fn median(mut v: Vec<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let n = v.len();
    Some(if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) * 0.5 })
}

/// a building's outer ring as points
pub fn outer(b: &Building) -> Vec<P> {
    b.rings.first().map(|r| line(r)).unwrap_or_default()
}

pub fn centroid(r: &[P]) -> P {
    let n = r.len().max(1) as f64;
    let s = r.iter().fold(P { x: 0.0, y: 0.0 }, |a, b| gx::add(a, *b));
    gx::mul(s, 1.0 / n)
}

pub fn ring_area(r: &[P]) -> f64 {
    r.windows(2).map(|w| gx::cross(w[0], w[1])).sum::<f64>().abs() * 0.5
}

/// point in a ring (even-odd)
pub fn inside(q: P, r: &[P]) -> bool {
    let mut c = false;
    for w in r.windows(2) {
        let (a, b) = (w[0], w[1]);
        if (a.y > q.y) != (b.y > q.y) && q.x < (b.x - a.x) * (q.y - a.y) / (b.y - a.y) + a.x {
            c = !c;
        }
    }
    c
}

/// grid points `step` apart (starting half a step inside the bounding box) inside closed ring `r`,
/// via even-odd scanline fill
pub fn scan_ring(r: &[P], step: f64, mut f: impl FnMut(P)) {
    if r.len() < 4 || step <= 0.0 {
        return;
    }
    let (lo, hi) = r.iter().fold((r[0], r[0]), |(lo, hi), q| (P { x: lo.x.min(q.x), y: lo.y.min(q.y) }, P { x: hi.x.max(q.x), y: hi.y.max(q.y) }));
    let mut xs: Vec<f64> = Vec::new();
    let mut y = lo.y + step * 0.5;
    while y < hi.y {
        xs.clear();
        for w in r.windows(2) {
            let (a, b) = (w[0], w[1]);
            if (a.y > y) != (b.y > y) {
                xs.push((b.x - a.x) * (y - a.y) / (b.y - a.y) + a.x);
            }
        }
        xs.sort_by(|a, b| a.total_cmp(b));
        for pr in xs.chunks(2) {
            if pr.len() < 2 {
                continue;
            }
            let i0 = ((pr[0] - lo.x) / step - 0.5).ceil().max(0.0) as usize;
            let i1 = ((pr[1] - lo.x) / step - 0.5).floor() as i64;
            if i1 < 0 || i0 > i1 as usize {
                continue;
            }
            for i in i0..=(i1 as usize) {
                let x = lo.x + (i as f64 + 0.5) * step;
                if x >= hi.x || x >= pr[1] {
                    break;
                }
                f(P { x, y });
            }
        }
        y += step;
    }
}

/// points of a ring's edges every `step` m, with the edge's outward normal (rings either way round)
pub fn ring_walk(r: &[P], step: f64, from: f64) -> Vec<(P, P, usize, f64)> {
    let ccw = r.windows(2).map(|w| gx::cross(w[0], w[1])).sum::<f64>() > 0.0;
    let mut out = vec![];
    for (i, w) in r.windows(2).enumerate() {
        let l = gx::dist(w[0], w[1]);
        let d = gx::norm(gx::sub(w[1], w[0]));
        let n = if ccw { P { x: d.y, y: -d.x } } else { gx::perp(d) };
        let mut s = from.min(l * 0.5);
        while s <= l - from.min(l * 0.5) + gx::gd().eps_len && step > 0.0 {
            out.push((gx::add(w[0], gx::mul(d, s)), n, i, s));
            s += step;
        }
    }
    out
}

/// the street nearest a point: (street index, distance, closest point, side: 0 left, 1 right)
pub fn nearest_street(m: &Map, q: P) -> Option<(usize, f64, P, usize)> {
    m.streets
        .iter()
        .enumerate()
        .filter(|(_, s)| s.line.len() >= 2)
        .map(|(i, s)| {
            let l = line(&s.line);
            let (c, _, k) = gx::line_closest(q, &l);
            let side = if gx::cross(gx::sub(l[k + 1], l[k]), gx::sub(q, l[k])) > 0.0 { 0 } else { 1 };
            (i, gx::dist(q, c), c, side)
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// the text form of a ledger key's examples
pub fn label(kind: &str, what: &str) -> String {
    format!("{kind}: {what}")
}

/// points by grid cell, for "anything within r" queries
pub struct Near {
    inv_cell: f64,
    map: FastMap<(i64, i64), Vec<usize>>,
    pub pts: Vec<P>,
}

impl Near {
    pub fn new(cell: f64) -> Self {
        let cell = cell.max(gx::gd().eps_len);
        Near { inv_cell: 1.0 / cell, map: FastMap::default(), pts: vec![] }
    }
    #[inline]
    fn key(&self, q: P) -> (i64, i64) {
        ((q.x * self.inv_cell).floor() as i64, (q.y * self.inv_cell).floor() as i64)
    }
    pub fn add(&mut self, q: P) -> usize {
        let i = self.pts.len();
        let k = self.key(q);
        self.map.entry(k).or_default().push(i);
        self.pts.push(q);
        i
    }
    /// whether any indexed point lies within r of q
    pub fn has_within(&self, q: P, r: f64) -> bool {
        self.any_within(q, r, |_, _| true)
    }
    /// whether any indexed point within r of q satisfies `pred(idx, dist2)` (zero allocations)
    pub fn any_within(&self, q: P, r: f64, mut pred: impl FnMut(usize, f64) -> bool) -> bool {
        let (a, b) = (self.key(P { x: q.x - r, y: q.y - r }), self.key(P { x: q.x + r, y: q.y + r }));
        let r2 = r * r;
        for x in a.0..=b.0 {
            for y in a.1..=b.1 {
                if let Some(s) = self.map.get(&(x, y)) {
                    for &i in s {
                        let dx = self.pts[i].x - q.x;
                        let dy = self.pts[i].y - q.y;
                        let d2 = dx * dx + dy * dy;
                        if d2 <= r2 && pred(i, d2) {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }
    /// indices within r, nearest first
    pub fn within(&self, q: P, r: f64) -> Vec<usize> {
        let (a, b) = (self.key(P { x: q.x - r, y: q.y - r }), self.key(P { x: q.x + r, y: q.y + r }));
        let r2 = r * r;
        let mut v = vec![];
        for x in a.0..=b.0 {
            for y in a.1..=b.1 {
                if let Some(s) = self.map.get(&(x, y)) {
                    v.extend(s.iter().copied().filter(|&i| {
                        let dx = self.pts[i].x - q.x;
                        let dy = self.pts[i].y - q.y;
                        dx * dx + dy * dy <= r2
                    }));
                }
            }
        }
        v.sort_by(|&i, &j| gx::dist(self.pts[i], q).total_cmp(&gx::dist(self.pts[j], q)).then(i.cmp(&j)));
        v
    }
}

/// a square ring of side `w` and depth `d` around a point, its depth along `dir`
pub fn rect(c: P, dir: P, w: f64, d: f64) -> Vec<[f64; 2]> {
    let u = gx::norm(dir);
    let v = gx::perp(u);
    let corner = |a: f64, b: f64| pt(gx::add(c, gx::add(gx::mul(u, a * d * 0.5), gx::mul(v, b * w * 0.5))));
    vec![corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0), corner(-1.0, -1.0)]
}

/// a compass yaw (radians from north, clockwise) facing along a direction
pub fn yaw(d: P) -> f64 {
    d.x.atan2(d.y)
}
