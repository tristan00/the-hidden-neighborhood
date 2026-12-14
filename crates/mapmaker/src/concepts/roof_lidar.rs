//! Roof shapes measured in the lidar. Where no source states a footprint's roof shape, the lidar
//! heights inside it (pulled in from the walls, crown cells and ground left out) are split into
//! planes (RANSAC, each plane kept to one connected patch of the roof), and the form is read from
//! the planes: how many, which way each faces, how steep, and where they meet.
//!   flat: every plane level (a parapet is stated only where the lidar shows a rim above the
//!     roof along its free walls); level planes at different heights are separate roofs: complex
//!   skillion: one plane; gabled: two facing away from each other (saltbox where the ridge they
//!     meet on stands well off the middle); gambrel: two pitches on each of the two sides (steep
//!     below, shallow above)
//!   hipped: four sides; pyramidal when the four meet at a point (no ridge); half-hipped when the
//!     end slopes start well above the eaves; mansard: steep slopes on (nearly) every side under a
//!     shallow or level top
//! A form is stated only when its planes, as the lowest of them at each point, reproduce the
//! measured heights; a roof the planes explain but no form fits is "complex", and its planes go
//! into the map as faces (each plane's patch of the footprint, its edges moved onto the lines
//! where planes meet). The shape, ridge bearing and roof height go on the footprint's claim as
//! measured values; the roof concept reads them as it reads stated ones.

use crate::core::gx::{self, P};
use crate::core::map::RoofFace;
use crate::core::world::World;
use anyhow::Result;
use geo::{Area, BooleanOps, Contains, LineString, MultiPolygon, Polygon};
use serde::Deserialize;
use serde_json::json;
use std::collections::{BTreeMap, HashMap, VecDeque};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlaneDef {
    inlier: f64,
    tries: usize,
    score_max: usize,
    max_planes: usize,
    min_share: f64,
    min_count: usize,
    max_slope: f64,
    merge_tilt: f64,
    merge_drop: f64,
    tilt: f64,
    link: usize,
    planar_min: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FormDef {
    flat_slope: f64,
    facing_tol: f64,
    opposite: f64,
    cover: f64,
    fit: f64,
    fit_quantile: f64,
    flat_mix: f64,
    steep: f64,
    pitch_split: f64,
    apex_share: f64,
    half_hip: f64,
    saltbox: f64,
    eave_quantile: f64,
    minor: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ParapetDef {
    range: [f64; 2],
    reach: f64,
    free_drop: f64,
    min_samples: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FaceDef {
    min_area: f64,
    snap: f64,
    smooth: usize,
    straight: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    raster: String,
    height_band: String,
    /// share of returns from multi-return pulses: crowns have many, a roof few
    veg_band: String,
    veg_min: f64,
    /// returns per cell: a cell none fell in holds a copy of its nearest neighbour's heights
    density_band: String,
    min_height: f64,
    inset: f64,
    sample: f64,
    min_samples: usize,
    plane: PlaneDef,
    form: FormDef,
    parapet: ParapetDef,
    face: FaceDef,
}

/// a grid of cells along the footprint's long axis: cell (i, j) has its centre at
/// o + (i + 0.5) s ax + (j + 0.5) s n, corner (ci, cj) at o + ci s ax + cj s n
struct Grid {
    o: P,
    ax: P,
    n: P,
    s: f64,
    w: usize,
    h: usize,
}

impl Grid {
    fn of(poly: &MultiPolygon, ax: P, s: f64) -> Option<Grid> {
        let n = gx::perp(ax);
        let pts: Vec<P> = poly.0.iter().flat_map(|p| p.exterior().0.iter().copied()).collect();
        if pts.is_empty() {
            return None;
        }
        let (mut u0, mut u1, mut v0, mut v1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
        for p in &pts {
            let (u, v) = (gx::dot(*p, ax), gx::dot(*p, n));
            (u0, u1, v0, v1) = (u0.min(u), u1.max(u), v0.min(v), v1.max(v));
        }
        // a cell of margin all round, so cells cover the outline
        let (u0, v0) = (u0 - s, v0 - s);
        let w = ((u1 + s - u0) / s).ceil() as usize;
        let h = ((v1 + s - v0) / s).ceil() as usize;
        Some(Grid { o: gx::add(gx::mul(ax, u0), gx::mul(n, v0)), ax, n, s, w, h })
    }
    fn at(&self, u: f64, v: f64) -> P {
        gx::add(self.o, gx::add(gx::mul(self.ax, u * self.s), gx::mul(self.n, v * self.s)))
    }
    fn centre(&self, c: usize) -> P {
        self.at((c % self.w) as f64 + 0.5, (c / self.w) as f64 + 0.5)
    }
    /// the 8 (or 4) neighbours of a cell inside the grid
    fn around(&self, c: usize, eight: bool) -> impl Iterator<Item = usize> + '_ {
        let (i, j) = ((c % self.w) as i64, (c / self.w) as i64);
        let k: &[(i64, i64)] = if eight { &[(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] } else { &[(0, -1), (-1, 0), (1, 0), (0, 1)] };
        k.iter().filter_map(move |(di, dj)| {
            let (a, b) = (i + di, j + dj);
            (a >= 0 && b >= 0 && (a as usize) < self.w && (b as usize) < self.h).then(|| b as usize * self.w + a as usize)
        })
    }
    /// the cells within r cells of a cell (itself left out)
    fn reach(&self, c: usize, r: usize) -> impl Iterator<Item = usize> + '_ {
        let (i, j, r) = ((c % self.w) as i64, (c / self.w) as i64, r as i64);
        (j - r..=j + r).flat_map(move |b| (i - r..=i + r).map(move |a| (a, b))).filter_map(move |(a, b)| {
            (a >= 0 && b >= 0 && (a as usize) < self.w && (b as usize) < self.h && (a, b) != (i, j)).then(|| b as usize * self.w + a as usize)
        })
    }
}

/// a plane: z = c[0] + c[1] x + c[2] y
type Pl = [f64; 3];

fn ev(c: Pl, p: P) -> f64 {
    c[0] + c[1] * p.x + c[2] * p.y
}

/// least-squares plane through points (x, y, z), around their mean for precision
fn fit(pts: &[(P, f64)]) -> Option<Pl> {
    let n = pts.len() as f64;
    if pts.len() < 3 {
        return None;
    }
    let (mx, my, mz) = pts.iter().fold((0.0, 0.0, 0.0), |a, (p, z)| (a.0 + p.x / n, a.1 + p.y / n, a.2 + z / n));
    let (mut sxx, mut sxy, mut syy, mut sxz, mut syz) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (p, z) in pts {
        let (x, y, z) = (p.x - mx, p.y - my, z - mz);
        sxx += x * x;
        sxy += x * y;
        syy += y * y;
        sxz += x * z;
        syz += y * z;
    }
    let det = sxx * syy - sxy * sxy;
    if det.abs() < 1e-9 {
        return None;
    }
    let a = (sxz * syy - syz * sxy) / det;
    let b = (syz * sxx - sxz * sxy) / det;
    Some([mz - a * mx - b * my, a, b])
}

fn through(p: [(P, f64); 3]) -> Option<Pl> {
    let (u, v) = (gx::sub(p[1].0, p[0].0), gx::sub(p[2].0, p[0].0));
    let (uz, vz) = (p[1].1 - p[0].1, p[2].1 - p[0].1);
    let det = u.x * v.y - u.y * v.x;
    if det.abs() < 1e-6 {
        return None;
    }
    let a = (uz * v.y - u.y * vz) / det;
    let b = (u.x * vz - uz * v.x) / det;
    Some([p[0].1 - a * p[0].0.x - b * p[0].0.y, a, b])
}

fn slope_deg(c: Pl) -> f64 {
    c[1].hypot(c[2]).atan().to_degrees()
}

/// a repeatable random sequence (xorshift), seeded by the footprint's position
struct Rng(u64);
impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545F4914F6CDD1D) % n as u64) as usize
    }
}

fn quantile(v: &mut [f64], q: f64) -> f64 {
    v.sort_by(|a, b| a.total_cmp(b));
    v[((v.len() - 1) as f64 * q).round() as usize]
}

fn angle(a: P, b: P) -> f64 {
    gx::dot(a, b).clamp(-1.0, 1.0).acos().to_degrees()
}

/// one roof sample: where, how high, in which grid cell
struct Smp {
    p: P,
    z: f64,
    cell: usize,
    /// it and its neighbours lie on one plane (cells on a ridge, a hip, an eave or a chimney do not)
    planar: bool,
    /// that plane's slope (rise over run east and north), where planar
    grad: P,
}

/// marks the samples whose 3 x 3 neighbourhood lies on one plane within the inlier distance, with
/// that plane's slope
fn mark_planar(s: &mut [Smp], at: &[i32], g: &Grid, d: &PlaneDef) {
    let tol = d.inlier;
    let window = |c: usize, r: i64| -> Vec<(P, f64)> {
        let (i, j) = ((c % g.w) as i64, (c / g.w) as i64);
        let mut v = vec![];
        for b in j - r..=j + r {
            for a in i - r..=i + r {
                if a >= 0 && b >= 0 && (a as usize) < g.w && (b as usize) < g.h {
                    let k = at[b as usize * g.w + a as usize];
                    if k >= 0 {
                        v.push((s[k as usize].p, s[k as usize].z));
                    }
                }
            }
        }
        v
    };
    let marks: Vec<(bool, P)> = (0..s.len())
        .map(|i| {
            let near = window(s[i].cell, 1);
            match fit(&near) {
                Some(c) if near.len() >= d.planar_min && (near.iter().map(|(p, z)| (ev(c, *p) - z).powi(2)).sum::<f64>() / near.len() as f64).sqrt() <= tol + c[1].hypot(c[2]) * g.s / 2.0 => (true, P { x: c[1], y: c[2] }),
                _ => (false, P { x: 0.0, y: 0.0 }),
            }
        })
        .collect();
    for (x, (planar, grad)) in s.iter_mut().zip(marks) {
        x.planar = planar;
        x.grad = grad;
    }
}

/// one roof sample: where, how high, in which grid cell
/// a fitted plane with its samples
struct Fitted {
    c: Pl,
    members: Vec<usize>,
}

impl Fitted {
    fn share(&self, n: usize) -> f64 {
        self.members.len() as f64 / n as f64
    }
    fn slope(&self) -> f64 {
        slope_deg(self.c)
    }
    /// the way it slopes down (unit)
    fn facing(&self) -> P {
        gx::norm(P { x: -self.c[1], y: -self.c[2] })
    }
    fn zq(&self, s: &[Smp], q: f64) -> f64 {
        let mut z: Vec<f64> = self.members.iter().map(|&i| s[i].z).collect();
        quantile(&mut z, q)
    }
    fn centroid(&self, s: &[Smp]) -> P {
        let n = self.members.len() as f64;
        self.members.iter().fold(P { x: 0.0, y: 0.0 }, |a, &i| gx::add(a, gx::mul(s[i].p, 1.0 / n)))
    }
}

/// the largest connected patch of the given samples (linked across `link` cells: the gaps between
/// scan lines hold no return)
fn patch(set: &[usize], s: &[Smp], at: &[i32], g: &Grid, link: usize) -> Vec<usize> {
    let mut on = vec![false; at.len()];
    for &i in set {
        on[s[i].cell] = true;
    }
    let mut seen = vec![false; at.len()];
    let mut best: Vec<usize> = vec![];
    for &i in set {
        let c0 = s[i].cell;
        if seen[c0] {
            continue;
        }
        seen[c0] = true;
        let mut q = VecDeque::from([c0]);
        let mut comp = vec![];
        while let Some(c) = q.pop_front() {
            comp.push(at[c] as usize);
            for k in g.reach(c, link) {
                if on[k] && !seen[k] {
                    seen[k] = true;
                    q.push_back(k);
                }
            }
        }
        if comp.len() > best.len() {
            best = comp;
        }
    }
    best
}

/// planes found one after another (RANSAC: the plane through three samples that most others lie
/// on, refitted to its largest connected patch), then planes alike merged
fn planes(s: &[Smp], at: &[i32], g: &Grid, d: &PlaneDef, seed: u64) -> Vec<Fitted> {
    let n = s.len();
    // on the plane, and (where the sample's neighbourhood is planar) sloping as it does: a level
    // plane through a pitched roof meets it along a contour line, not over a patch
    let on = |c: Pl, i: usize| (ev(c, s[i].p) - s[i].z).abs() < d.inlier + c[1].hypot(c[2]) * g.s / 2.0 && (!s[i].planar || (s[i].grad.x - c[1]).hypot(s[i].grad.y - c[2]) < d.tilt);
    let min_in = d.min_count.max((d.min_share * n as f64).ceil() as usize);
    let max_grad = d.max_slope.to_radians().tan();
    let mut left = vec![true; n];
    // samples a plane may be drawn through: not those of a plane found in pieces too small
    let mut seedable = vec![true; n];
    let mut misses = 0;
    let mut rng = Rng(seed | 1);
    let mut out: Vec<Fitted> = vec![];
    let pt = |i: usize| (s[i].p, s[i].z);
    while out.len() < d.max_planes && misses < d.max_planes {
        let all: Vec<usize> = (0..n).filter(|&i| left[i]).collect();
        let idx: Vec<usize> = all.iter().copied().filter(|&i| seedable[i]).collect();
        if idx.len() < min_in {
            break;
        }
        let step = (idx.len() / d.score_max).max(1);
        let score: Vec<usize> = idx.iter().copied().step_by(step).collect();
        let mut best: Option<(usize, Pl)> = None;
        for _ in 0..d.tries {
            let pick = [idx[rng.below(idx.len())], idx[rng.below(idx.len())], idx[rng.below(idx.len())]];
            let Some(c) = through([pt(pick[0]), pt(pick[1]), pt(pick[2])]) else { continue };
            if c[1].hypot(c[2]) > max_grad {
                continue;
            }
            let k = score.iter().filter(|&&i| on(c, i)).count();
            if best.is_none_or(|b| k > b.0) {
                best = Some((k, c));
                // most of what is left lies on it: no draw will do better
                if k * 5 >= score.len() * 4 {
                    break;
                }
            }
        }
        let Some((_, mut c)) = best else { break };
        let mut members = vec![];
        for _ in 0..2 {
            let inl: Vec<usize> = all.iter().copied().filter(|&i| on(c, i)).collect();
            members = patch(&inl, s, at, g, d.link);
            match fit(&members.iter().map(|&i| pt(i)).collect::<Vec<_>>()) {
                Some(f) if f[1].hypot(f[2]) <= max_grad => c = f,
                _ => break,
            }
        }
        if members.len() < min_in {
            // a plane only in pieces: draw elsewhere
            misses += 1;
            for i in all.iter().copied().filter(|&i| on(c, i)) {
                seedable[i] = false;
            }
            continue;
        }
        for &i in &members {
            left[i] = false;
        }
        out.push(Fitted { c, members });
    }
    // planes alike (tilt and height where the smaller one lies) are one
    loop {
        let mut merged = false;
        'pairs: for i in 0..out.len() {
            for j in i + 1..out.len() {
                let (a, b) = (out[i].c, out[j].c);
                let at_b = out[j].centroid(s);
                if (a[1] - b[1]).hypot(a[2] - b[2]) < d.merge_tilt && (ev(a, at_b) - ev(b, at_b)).abs() < d.merge_drop {
                    let fj = out.remove(j);
                    out[i].members.extend(fj.members);
                    if let Some(c) = fit(&out[i].members.iter().map(|&k| pt(k)).collect::<Vec<_>>()) {
                        out[i].c = c;
                    }
                    merged = true;
                    break 'pairs;
                }
            }
        }
        if !merged {
            break;
        }
    }
    out.sort_by(|a, b| b.members.len().cmp(&a.members.len()));
    out
}

/// what the planes say the roof is
enum Told {
    /// a form, the bearing it states (the ridge, or the way a skillion falls), the planes it is
    /// made of (by index)
    Form(&'static str, P, Vec<usize>),
    Flat,
    Complex,
    No(&'static str),
}

/// sloped planes grouped by the way they face: (facing of the largest, planes)
fn sides(pl: &[Fitted], sloped: &[usize], tol: f64) -> Vec<(P, Vec<usize>)> {
    let mut out: Vec<(P, Vec<usize>)> = vec![];
    for &i in sloped {
        let f = pl[i].facing();
        match out.iter_mut().find(|(g, _)| angle(*g, f) <= tol) {
            Some(side) => side.1.push(i),
            None => out.push((f, vec![i])),
        }
    }
    out
}

/// the point where three planes are equal
fn meet3(a: Pl, b: Pl, c: Pl) -> Option<P> {
    let (p, q) = ([a[0] - b[0], a[1] - b[1], a[2] - b[2]], [a[0] - c[0], a[1] - c[1], a[2] - c[2]]);
    let det = p[1] * q[2] - p[2] * q[1];
    (det.abs() > 1e-9).then(|| P { x: (-p[0] * q[2] + p[2] * q[0]) / det, y: (-p[1] * q[0] + p[0] * q[1]) / det })
}

fn classify(pl: &[Fitted], s: &[Smp], poly: &MultiPolygon, f: &FormDef) -> Told {
    let n = s.len();
    // the share of the roof's planar samples the planes hold
    let planar = s.iter().filter(|x| x.planar).count().max(1);
    let held = pl.iter().map(|p| p.members.iter().filter(|&&m| s[m].planar).count()).sum::<usize>();
    let cover: f64 = pl.iter().map(|p| p.share(n)).sum();
    if pl.is_empty() || (held as f64) < f.cover * planar as f64 {
        return Told::No("the planes found hold too little of the roof");
    }
    let flat: Vec<usize> = (0..pl.len()).filter(|&i| pl[i].slope() < f.flat_slope).collect();
    let sloped: Vec<usize> = (0..pl.len()).filter(|&i| pl[i].slope() >= f.flat_slope).collect();
    let flat_share = flat.iter().map(|&i| pl[i].share(n)).sum::<f64>() / cover;
    if sloped.is_empty() {
        // level planes only: a flat roof (membrane roofs fall a little to their drains; levels at
        // different heights are flat roofs too, their parts are building parts)
        return Told::Flat;
    }
    let all_sides = sides(pl, &sloped, f.facing_tol);
    // a small side with no side facing away from it is an addition on the roof (a porch, a
    // dormer, a bay): left out of the form, which must still fit the heights without it
    let held_n: f64 = pl.iter().map(|p| p.share(n)).sum();
    let sd: Vec<(P, Vec<usize>)> = all_sides
        .iter()
        .filter(|(g, members)| {
            members.iter().map(|&i| pl[i].share(n)).sum::<f64>() >= f.minor * held_n || all_sides.iter().any(|(h, _)| angle(*g, *h) >= f.opposite)
        })
        .cloned()
        .collect();
    let opp = |a: usize, b: usize| angle(sd[a].0, sd[b].0) >= f.opposite;
    let side_share = |k: usize| sd[k].1.iter().map(|&i| pl[i].share(n)).sum::<f64>();
    // the pitches of a side: of its planes holding a real part of it (a sliver along a ridge or a
    // small dormer facing the same way is not a second pitch)
    let pitches = |k: usize| sd[k].1.iter().filter(|&&i| pl[i].share(n) >= f.minor * side_share(k)).map(|&i| pl[i].slope()).collect::<Vec<f64>>();
    // a side breaks when a steep lower slope meets a shallower upper one
    let breaks = |k: usize| {
        let p = pitches(k);
        let (lo, hi) = (p.iter().cloned().fold(f64::MAX, f64::min), p.iter().cloned().fold(f64::MIN, f64::max));
        hi >= f.steep && lo < f.steep && hi - lo >= f.pitch_split
    };
    let steep_side = |k: usize| pitches(k).iter().any(|&p| p >= f.steep);
    let main = |k: usize| sd[k].1[0];
    // the planes a single-pitch form is made of: each side's largest (smaller ones on a side are
    // porches, dormers, lower additions: the fit below says whether they matter)
    let mains: Vec<usize> = (0..sd.len()).map(main).collect();
    let ext: Vec<P> = poly.0.iter().flat_map(|p| p.exterior().0.iter().copied()).collect();
    let span = |dir: P| {
        let t: Vec<f64> = ext.iter().map(|p| gx::dot(*p, dir)).collect();
        (t.iter().cloned().fold(f64::MAX, f64::min), t.iter().cloned().fold(f64::MIN, f64::max))
    };
    let all: Vec<usize> = (0..pl.len()).collect();
    // planes that, the lowest of them at each point, are the roof: within `fit` at fit_quantile
    // of the samples (the rest may be additions: porches, bays, dormers)
    let fits = |used: &[usize]| {
        let mut res: Vec<f64> = s.iter().map(|x| (used.iter().map(|&i| ev(pl[i].c, x.p)).fold(f64::INFINITY, f64::min) - x.z).abs()).collect();
        quantile(&mut res, f.fit_quantile) <= f.fit
    };
    let told = match sd.len() {
        1 if flat_share <= f.flat_mix => Told::Form("skillion", sd[0].0, mains.clone()),
        // a break on both sides, the broken planes together the roof
        2 if opp(0, 1) && flat_share <= f.flat_mix && breaks(0) && breaks(1) && fits(&sloped) => Told::Form("gambrel", gx::perp(sd[0].0), sloped.clone()),
        2 if opp(0, 1) && flat_share <= f.flat_mix => {
            // where the two sides meet across the footprint (along the first side's facing)
            let fa = sd[0].0;
            let (a, b) = (pl[main(0)].c, pl[main(1)].c);
            let c = pl[main(0)].centroid(s);
            let (ga, gb) = (a[1] * fa.x + a[2] * fa.y, b[1] * fa.x + b[2] * fa.y);
            let (t0, t1) = span(fa);
            let ridge = if (ga - gb).abs() > 1e-9 { Some(gx::dot(c, fa) + (ev(b, c) - ev(a, c)) / (ga - gb)) } else { None };
            // the ridge off the middle both of the outline and of the roof's own samples (the
            // short side holds the smaller share)
            let held = side_share(1) / (side_share(0) + side_share(1));
            match ridge.map(|r| (r - t0) / (t1 - t0)) {
                // the short side falls the way roof_dir's right points (defs/viewer.toml saltbox)
                Some(sh) if (0.0..=1.0).contains(&sh) && sh.min(1.0 - sh) <= f.saltbox && held.min(1.0 - held) <= f.saltbox && (sh < 0.5) == (held < 0.5) => {
                    let short = if sh > 0.5 { fa } else { sd[1].0 };
                    Told::Form("saltbox", P { x: -short.y, y: short.x }, mains.clone())
                }
                _ => Told::Form("gabled", gx::perp(fa), mains.clone()),
            }
        }
        4 => {
            // the two pairs of opposite sides; the larger pair are the long sides
            let pair = (1..4).find(|&k| opp(0, k));
            let Some(k) = pair else { return Told::Complex };
            let rest: Vec<usize> = (1..4).filter(|&x| x != k).collect();
            if !opp(rest[0], rest[1]) {
                return Told::Complex;
            }
            let (mut a, mut b, mut c, mut e) = (0, k, rest[0], rest[1]);
            if side_share(c) + side_share(e) > side_share(a) + side_share(b) {
                (a, b, c, e) = (c, e, a, b);
            }
            let ridge_dir = gx::perp(sd[a].0);
            let steep_n = [a, b, c, e].iter().filter(|&&x| steep_side(x)).count();
            let upper = flat_share > 0.0 || [a, b, c, e].iter().any(|&x| breaks(x));
            if steep_n >= 3 && upper && fits(&all) {
                Told::Form("mansard", ridge_dir, all.clone())
            } else if flat_share <= f.flat_mix {
                let (pa, pb) = (pl[main(a)].c, pl[main(b)].c);
                let (long0, long1) = span(ridge_dir);
                let apex = match (meet3(pa, pb, pl[main(c)].c), meet3(pa, pb, pl[main(e)].c)) {
                    (Some(p), Some(q)) => gx::dist(p, q) <= f.apex_share * (long1 - long0),
                    _ => false,
                };
                // how high the end slopes start, as a share of the sides' rise
                let mut side_z: Vec<f64> = [a, b].iter().flat_map(|&x| sd[x].1.iter().flat_map(|&i| pl[i].members.iter().map(|&m| s[m].z))).collect();
                let (lo, hi) = (quantile(&mut side_z, 0.1), quantile(&mut side_z, 0.9));
                let end_lo = [c, e].iter().flat_map(|&x| sd[x].1.iter().map(|&i| pl[i].zq(s, 0.1))).fold(f64::MAX, f64::min);
                if apex {
                    Told::Form("pyramidal", ridge_dir, mains.clone())
                } else if hi > lo && (end_lo - lo) / (hi - lo) >= f.half_hip {
                    Told::Form("half-hipped", ridge_dir, mains.clone())
                } else {
                    Told::Form("hipped", ridge_dir, mains.clone())
                }
            } else {
                Told::Complex
            }
        }
        _ => Told::Complex,
    };
    // a form stands only where its planes are the roof
    if let Told::Form(_, _, ref used) = told {
        if !fits(used) {
            return Told::Complex;
        }
    }
    told
}

/// points along the outer walls, `step` apart, with the outward normal there
fn along_walls(poly: &MultiPolygon, step: f64) -> Vec<(P, P)> {
    let mut out = vec![];
    for p in &poly.0 {
        let r = &p.exterior().0;
        let ccw = geo::Area::signed_area(&Polygon::new(p.exterior().clone(), vec![])) > 0.0;
        for k in 0..r.len().saturating_sub(1) {
            let (a, b) = (r[k], r[k + 1]);
            let l = gx::dist(a, b);
            if l <= 0.0 {
                continue;
            }
            let t = gx::mul(gx::sub(b, a), 1.0 / l);
            // out is right of the way a counter-clockwise ring runs
            let o = if ccw { P { x: t.y, y: -t.x } } else { P { x: -t.y, y: t.x } };
            let m = (l / step).ceil() as usize;
            for j in 0..m {
                out.push((gx::lerp(a, b, (j as f64 + 0.5) / m as f64), o));
            }
        }
    }
    out
}

/// the faces of a complex roof: each plane's patch of the footprint. Cells take the plane of
/// their sample, the rest the plane of the nearest labelled cell; a few majority passes smooth
/// the edges, patches too small to be a face go to their neighbours; each patch's outline runs
/// along cell edges, its corners moved onto the line (or point) where the planes around them
/// meet when that is near, and is cut to the footprint.
fn faces(g: &Grid, cover: &[bool], mut lab: Vec<i32>, pl: &[Pl], poly: &MultiPolygon, d: &FaceDef) -> Vec<(MultiPolygon, usize)> {
    let flood = |lab: &mut Vec<i32>| {
        let mut q: VecDeque<usize> = (0..lab.len()).filter(|&c| lab[c] >= 0).collect();
        while let Some(c) = q.pop_front() {
            for k in g.around(c, false) {
                if cover[k] && lab[k] < 0 {
                    lab[k] = lab[c];
                    q.push_back(k);
                }
            }
        }
    };
    flood(&mut lab);
    for _ in 0..d.smooth {
        let prev = lab.clone();
        for c in 0..lab.len() {
            if !cover[c] {
                continue;
            }
            let mut count: BTreeMap<i32, usize> = BTreeMap::new();
            for k in g.around(c, true).chain([c]) {
                if cover[k] && prev[k] >= 0 {
                    *count.entry(prev[k]).or_default() += 1;
                }
            }
            if let Some((l, k)) = count.into_iter().max_by_key(|x| x.1) {
                // a strict majority of the nine
                if k >= 5 {
                    lab[c] = l;
                }
            }
        }
    }
    // patches smaller than a face go to their neighbours
    let min_cells = (d.min_area / (g.s * g.s)).ceil() as usize;
    let mut seen = vec![false; lab.len()];
    let mut small = vec![];
    for c0 in 0..lab.len() {
        if !cover[c0] || seen[c0] || lab[c0] < 0 {
            continue;
        }
        seen[c0] = true;
        let mut q = VecDeque::from([c0]);
        let mut comp = vec![];
        while let Some(c) = q.pop_front() {
            comp.push(c);
            for k in g.around(c, false) {
                if cover[k] && !seen[k] && lab[k] == lab[c0] {
                    seen[k] = true;
                    q.push_back(k);
                }
            }
        }
        if comp.len() < min_cells {
            small.extend(comp);
        }
    }
    if small.len() < (0..lab.len()).filter(|&c| cover[c]).count() {
        for c in small {
            lab[c] = -1;
        }
        flood(&mut lab);
    }
    let label = |i: i64, j: i64| -> i32 {
        if i < 0 || j < 0 || i as usize >= g.w || j as usize >= g.h {
            return -2;
        }
        let c = j as usize * g.w + i as usize;
        if cover[c] { lab[c] } else { -2 }
    };
    // each corner once: where the planes of the cells around it meet, when that is near
    let mut corner: HashMap<(i64, i64), P> = HashMap::new();
    let mut pos = |ci: i64, cj: i64| -> P {
        *corner.entry((ci, cj)).or_insert_with(|| {
            let p = g.at(ci as f64, cj as f64);
            let mut ls: Vec<usize> = [(ci - 1, cj - 1), (ci, cj - 1), (ci - 1, cj), (ci, cj)].iter().map(|&(i, j)| label(i, j)).filter(|&l| l >= 0).map(|l| l as usize).collect();
            ls.sort();
            ls.dedup();
            let line = |a: Pl, b: Pl| {
                let (k0, kx, ky) = (a[0] - b[0], a[1] - b[1], a[2] - b[2]);
                let m = kx.hypot(ky);
                (m > 1e-9).then(|| {
                    let e = (k0 + kx * p.x + ky * p.y) / m;
                    (e.abs(), P { x: p.x - e * kx / m, y: p.y - e * ky / m })
                })
            };
            let mut best: Option<(f64, P)> = None;
            if ls.len() >= 3 {
                if let Some(q) = meet3(pl[ls[0]], pl[ls[1]], pl[ls[2]]) {
                    best = Some((gx::dist(p, q), q));
                }
            }
            if best.is_none_or(|b| b.0 > d.snap) {
                for x in 0..ls.len() {
                    for y in x + 1..ls.len() {
                        if let Some(c) = line(pl[ls[x]], pl[ls[y]]) {
                            if best.is_none_or(|b| c.0 < b.0) {
                                best = Some(c);
                            }
                        }
                    }
                }
            }
            match best {
                Some((e, q)) if e <= d.snap && ls.len() >= 2 => q,
                _ => p,
            }
        })
    };
    let mut out = vec![];
    let labels: std::collections::BTreeSet<i32> = lab.iter().copied().filter(|&l| l >= 0).collect();
    for l in labels {
        // directed cell edges with the patch on their left
        let mut next: BTreeMap<(i64, i64), Vec<(i64, i64)>> = BTreeMap::new();
        for c in 0..lab.len() {
            if !cover[c] || lab[c] != l {
                continue;
            }
            let (i, j) = ((c % g.w) as i64, (c / g.w) as i64);
            for (ni, nj, a, b) in [(i, j - 1, (i, j), (i + 1, j)), (i + 1, j, (i + 1, j), (i + 1, j + 1)), (i, j + 1, (i + 1, j + 1), (i, j + 1)), (i - 1, j, (i, j + 1), (i, j))] {
                if label(ni, nj) != l {
                    next.entry(a).or_default().push(b);
                }
            }
        }
        let mut rings: Vec<Vec<(i64, i64)>> = vec![];
        while let Some((&start, _)) = next.iter().find(|(_, v)| !v.is_empty()) {
            let mut ring = vec![start];
            let mut at = start;
            loop {
                let Some(v) = next.get_mut(&at) else { break };
                let Some(b) = v.pop() else { break };
                at = b;
                if at == start {
                    break;
                }
                ring.push(at);
            }
            if ring.len() >= 4 {
                rings.push(ring);
            }
        }
        let area2 = |r: &[(i64, i64)]| (0..r.len()).map(|k| r[k].0 * r[(k + 1) % r.len()].1 - r[(k + 1) % r.len()].0 * r[k].1).sum::<i64>();
        let to_ls = |r: &[(i64, i64)], pos: &mut dyn FnMut(i64, i64) -> P| {
            let pts: Vec<P> = r.iter().map(|&(i, j)| pos(i, j)).collect();
            // corners on a straight run are dropped
            let mut kept: Vec<P> = vec![];
            for k in 0..pts.len() {
                let (a, b, c) = (pts[(k + pts.len() - 1) % pts.len()], pts[k], pts[(k + 1) % pts.len()]);
                if gx::seg_dist(b, a, c) > d.straight || gx::dist(a, c) < 1e-9 {
                    kept.push(b);
                }
            }
            if let Some(f) = kept.first().copied() {
                kept.push(f);
            }
            LineString::from(kept)
        };
        let (outer, holes): (Vec<_>, Vec<_>) = rings.into_iter().partition(|r| area2(r) > 0);
        let mut polys: Vec<(Vec<(i64, i64)>, Vec<Vec<(i64, i64)>>)> = outer.into_iter().map(|r| (r, vec![])).collect();
        for h in holes {
            // a hole goes in the outline holding it (tested at a cell centre beside its first edge)
            let (a, b) = (h[0], h[1]);
            let probe = ((a.0 + b.0) as f64 / 2.0 + (b.1 - a.1) as f64 * 0.5, (a.1 + b.1) as f64 / 2.0 - (b.0 - a.0) as f64 * 0.5);
            let inside = |r: &[(i64, i64)]| {
                let mut c = false;
                for k in 0..r.len() {
                    let (p, q) = (r[k], r[(k + 1) % r.len()]);
                    let (py, qy) = (p.1 as f64, q.1 as f64);
                    if (py > probe.1) != (qy > probe.1) && probe.0 < p.0 as f64 + (probe.1 - py) / (qy - py) * (q.0 - p.0) as f64 {
                        c = !c;
                    }
                }
                c
            };
            if let Some(o) = polys.iter_mut().find(|(o, _)| inside(o)) {
                o.1.push(h);
            }
        }
        for (o, hs) in polys {
            let shape = Polygon::new(to_ls(&o, &mut pos), hs.iter().map(|h| to_ls(h, &mut pos)).collect());
            let cut = MultiPolygon(vec![shape]).intersection(poly);
            if cut.unsigned_area() > 0.0 {
                out.push((cut, l as usize));
            }
        }
    }
    out
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("roof_lidar")?;
    let Some(r) = w.raster(&d.raster).cloned() else {
        w.ledger.gap("roof shapes from lidar", format!("no {} raster here", d.raster));
        return Ok(());
    };
    let (Some(hb), Some(vb), Some(db)) = (r.band(&d.height_band), r.band(&d.veg_band), r.band(&d.density_band)) else {
        w.ledger.gap("roof shapes from lidar", format!("{} has no {}, {} and {} bands", d.raster, d.height_band, d.veg_band, d.density_band));
        return Ok(());
    };
    let roof_at = |p: P| match (r.at(hb, p), r.at(vb, p)) {
        (Some(h), Some(v)) if (v as f64) < d.veg_min && h.is_finite() => Some(h as f64),
        _ => None,
    };
    let mut counts: BTreeMap<String, usize> = Default::default();
    let mut parapets = 0usize;
    for b in w.bld.iter_mut() {
        if b.claim.s("roof_shape").is_some() {
            continue;
        }
        let Some((ctr, axis, _, _)) = gx::obb(&b.poly) else { continue };
        let Some(g) = Grid::of(&b.poly, axis, d.sample) else { continue };
        let inner = geo::Buffer::buffer(&b.poly, -d.inset);
        let grown = geo::Buffer::buffer(&b.poly, d.sample);
        let mut cover = vec![false; g.w * g.h];
        let mut at = vec![-1i32; g.w * g.h];
        let mut s: Vec<Smp> = vec![];
        for c in 0..g.w * g.h {
            let p = g.centre(c);
            cover[c] = grown.contains(&geo::Point(p));
            if !cover[c] || !inner.contains(&geo::Point(p)) {
                continue;
            }
            // only cells a return fell in (the others copy a neighbour: steps on a slope)
            if r.at(db, p).is_none_or(|n| n <= 0.0) {
                continue;
            }
            if let Some(z) = roof_at(p).filter(|z| *z >= d.min_height) {
                at[c] = s.len() as i32;
                s.push(Smp { p, z, cell: c, planar: false, grad: P { x: 0.0, y: 0.0 } });
            }
        }
        if s.len() < d.min_samples {
            continue;
        }
        mark_planar(&mut s, &at, &g, &d.plane);
        let seed = ((ctr.x * 100.0).round() as i64 as u64).wrapping_mul(0x9E3779B97F4A7C15) ^ ((ctr.y * 100.0).round() as i64 as u64);
        let pl = planes(&s, &at, &g, &d.plane, seed);
        let told = classify(&pl, &s, &b.poly, &d.form);
        let walls = along_walls(&b.poly, d.sample);
        // the measured top (building_height), else the highest sample
        let top = b.claim.f("height").unwrap_or_else(|| s.iter().map(|x| x.z).fold(f64::MIN, f64::max));
        let (shape, dir, eave) = match told {
            Told::No(why) => {
                *counts.entry(format!("not told ({why})")).or_default() += 1;
                continue;
            }
            Told::Flat => {
                // a parapet: along free walls (the ground well below just outside), the highest
                // sample across the wall over the roof's level
                let mut lv: Vec<f64> = s.iter().map(|x| x.z).collect();
                let level = quantile(&mut lv, 0.5);
                let mut rim = vec![];
                for (p, o) in &walls {
                    let out = roof_at(gx::add(*p, gx::mul(*o, d.parapet.reach + d.sample))).or_else(|| r.at(hb, gx::add(*p, gx::mul(*o, d.parapet.reach + d.sample))).map(|h| h as f64));
                    if out.is_none_or(|h| h > level - d.parapet.free_drop) {
                        continue;
                    }
                    let k = (d.parapet.reach / d.sample).round() as i64;
                    let top = (-k..=k).filter_map(|j| roof_at(gx::add(*p, gx::mul(*o, j as f64 * d.sample)))).fold(f64::MIN, f64::max);
                    if top > f64::MIN {
                        rim.push(top - level);
                    }
                }
                if rim.len() >= d.parapet.min_samples {
                    let h = quantile(&mut rim, 0.5);
                    if h >= d.parapet.range[0] && h <= d.parapet.range[1] {
                        b.claim.attrs.insert("roof_parapet".into(), json!(h));
                        parapets += 1;
                    }
                }
                ("flat", axis, top)
            }
            Told::Form(name, dir, used) => {
                let mut ez: Vec<f64> = walls.iter().map(|(p, _)| used.iter().map(|&i| ev(pl[i].c, *p)).fold(f64::INFINITY, f64::min)).collect();
                if ez.is_empty() {
                    continue;
                }
                (name, dir, quantile(&mut ez, d.form.eave_quantile))
            }
            Told::Complex => {
                let mut lab = vec![-1i32; g.w * g.h];
                for (k, f) in pl.iter().enumerate() {
                    for &m in &f.members {
                        lab[s[m].cell] = k as i32;
                    }
                }
                let cs: Vec<Pl> = pl.iter().map(|f| f.c).collect();
                let fs = faces(&g, &cover, lab, &cs, &b.poly, &d.face);
                if fs.is_empty() {
                    *counts.entry("not told (no faces drawn from the planes)".into()).or_default() += 1;
                    continue;
                }
                // each face's eave is its height along the walls it reaches; the roof's is the
                // middle of those by face area (a porch roof or a bay is low, the main eave holds
                // most of the roof)
                let mut by_face: Vec<Vec<f64>> = vec![vec![]; fs.len()];
                for (p, o) in &walls {
                    let q = gx::sub(*p, gx::mul(*o, d.sample / 2.0));
                    if let Some(k) = fs.iter().position(|(m, _)| m.contains(&geo::Point(q))) {
                        by_face[k].push(ev(cs[fs[k].1], q));
                    }
                }
                let mut fe: Vec<(f64, f64)> = by_face.iter_mut().zip(&fs).filter(|(v, _)| !v.is_empty()).map(|(v, (m, _))| (quantile(v, d.form.eave_quantile), m.unsigned_area())).collect();
                if fe.is_empty() {
                    continue;
                }
                fe.sort_by(|a, b| a.0.total_cmp(&b.0));
                let half = fe.iter().map(|x| x.1).sum::<f64>() / 2.0;
                let mut acc = 0.0;
                let eave = fe.iter().find(|x| {
                    acc += x.1;
                    acc >= half
                }).map_or(fe[fe.len() - 1].0, |x| x.0);
                let base = b.b.base;
                b.b.roof_faces = fs
                    .into_iter()
                    .map(|(m, l)| {
                        let c = cs[l];
                        RoofFace { rings: gx::rings_of(&m), plane: [base + c[0], c[1], c[2]] }
                    })
                    .collect();
                ("complex", axis, eave)
            }
        };
        *counts.entry(shape.into()).or_default() += 1;
        let rise = if shape == "flat" { 0.0 } else { (top - eave).max(0.0) };
        b.claim.attrs.insert("roof_shape".into(), json!(shape));
        b.claim.attrs.insert("roof_height".into(), json!(rise));
        b.claim.attrs.insert("roof_direction".into(), json!(dir.x.atan2(dir.y).to_degrees().rem_euclid(360.0)));
    }
    for (k, v) in counts {
        w.ledger.observe(&format!("roof shapes measured in the lidar: {k}"), v);
    }
    w.ledger.observe("roof parapets measured in the lidar", parapets);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// samples of a synthetic roof over a footprint of wd x ht m (x along the long side), one
    /// cell in from the walls
    pub(super) fn roof(wd: f64, ht: f64, z: impl Fn(f64, f64) -> f64) -> (Vec<Smp>, Vec<i32>, Grid, MultiPolygon) {
        let poly = MultiPolygon(vec![gx::rect_poly(0.0, 0.0, wd, ht)]);
        let g = Grid::of(&poly, P { x: 1.0, y: 0.0 }, 0.5).unwrap();
        let mut at = vec![-1i32; g.w * g.h];
        let mut s = vec![];
        for c in 0..g.w * g.h {
            let p = g.centre(c);
            if p.x > 0.5 && p.x < wd - 0.5 && p.y > 0.5 && p.y < ht - 0.5 {
                at[c] = s.len() as i32;
                s.push(Smp { p, z: z(p.x, p.y), cell: c, planar: false, grad: P { x: 0.0, y: 0.0 } });
            }
        }
        let t: toml::Value = toml::from_str(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../defs/concepts/roof_lidar.toml")).unwrap()).unwrap();
        let pd: PlaneDef = t["plane"].clone().try_into().unwrap();
        mark_planar(&mut s, &at, &g, &pd);
        (s, at, g, poly)
    }

    fn told_on(wd: f64, ht: f64, z: impl Fn(f64, f64) -> f64) -> String {
        crate::core::defs::init(&crate::core::defs::test_root());
        let t: toml::Value = toml::from_str(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../defs/concepts/roof_lidar.toml")).unwrap()).unwrap();
        let (pd, fd): (PlaneDef, FormDef) = (t["plane"].clone().try_into().unwrap(), t["form"].clone().try_into().unwrap());
        let (s, at, g, poly) = roof(wd, ht, z);
        let pl = planes(&s, &at, &g, &pd, 7);
        match classify(&pl, &s, &poly, &fd) {
            Told::Form(n, _, _) => n.to_string(),
            Told::Flat => "flat".into(),
            Told::Complex => "complex".into(),
            Told::No(w) => format!("no: {w}"),
        }
    }

    fn told(z: impl Fn(f64, f64) -> f64) -> String {
        told_on(16.0, 10.0, z)
    }

    #[test]
    fn forms_from_planes() {
        let k = 0.6; // about 31 degrees
        // distance in from the nearest long and end wall
        let (side, end) = (|y: f64| 5.0 - (y - 5.0).abs(), |x: f64| 8.0 - (x - 8.0).abs());
        assert_eq!(told(|_, _| 6.0), "flat");
        assert_eq!(told(|_, y| 3.0 + k * y), "skillion");
        assert_eq!(told(|_, y| 3.0 + k * side(y)), "gabled");
        assert_eq!(told(|x, y| 3.0 + k * side(y).min(end(x))), "hipped");
        assert_eq!(told_on(10.0, 10.0, |x, y| 3.0 + k * (5.0 - (x - 5.0).abs()).min(5.0 - (y - 5.0).abs())), "pyramidal");
        // end slopes starting at a third of the rise
        assert_eq!(told(|x, y| 3.0 + (k * side(y)).min(1.0 + k * end(x))), "half-hipped");
        // ridge 2.5 m from one wall: a saltbox
        assert_eq!(told(|_, y| 3.0 + if y < 2.5 { 1.0 * y } else { 2.5 - 0.33 * (y - 2.5) }), "saltbox");
        // two pitches a side: steep (60 deg) for the outer 2 m, shallow (20 deg) above
        assert_eq!(told(|_, y| 3.0 + (1.73 * side(y)).min(1.73 * 2.0 + 0.36 * (side(y) - 2.0))), "gambrel");
        // steep (60 deg) on every side for 2.5 m, a nearly level top: the steep band must hold
        // several cells across (a narrower one reads as level rows, see TASKS)
        assert_eq!(told(|x, y| { let q = side(y).min(end(x)); 3.0 + (1.73 * q).min(1.73 * 2.5 + 0.05 * (q - 2.5)) }), "mansard");
        // a cross gable (a second gable across the first at one end): no single form
        assert_eq!(told(|x, y| 3.0 + k * side(y).max(5.0 - (x - 11.0).abs())), "complex");
        // two flat roofs 3 m apart: flat (their levels are building parts)
        assert_eq!(told(|x, _| if x < 8.0 { 6.0 } else { 9.0 }), "flat");
    }
}
