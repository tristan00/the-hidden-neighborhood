//! Deterministic procedural fill for where OpenStreetMap data runs out.
//!
//! [`fill`] adds, from a seed alone: back yards with their fences or hedges, sheds, decks,
//! garages, ponds, compost heaps, trees, bins and dumpsters in the local style, street drains,
//! streetlights and street trees, plus park trees, benches and ponds. Everything is placed on
//! free ground (never inside a building, water, road or footpath), and nothing from OSM is changed
//! or removed. The same map and seed always give the same result (one PCG stream, stable
//! iteration order, no hash maps). What was added is counted in [`FillReport`].
//!
//! Where the map has real lot lines (`MapData::lots`, from a parcel service) a house's yard is its lot
//! and the generated fences stand on its back and side lot lines (never on one OSM already fences, never
//! twice on a line two lots share). Where an aerial photo covered the map ([`FillOptions::observed`]) the
//! trees, pools, sheds, decks and paving it shows are already placed, so the fill adds only what a photo
//! cannot show: fences it cannot see, bins, compost, drains, woodpiles, lamps.

use sim::core::rng::Rng;
use crate::detect::{ClassMap, Px};
use sim::map::{Area, AreaKind, Building, BuildingKind, Fence, FenceMaterial, MapData, Prop, PropKind, Source, Vec2, Way, YardKind, YardObject};

/// Seed used by the loaders when the caller does not pick one.
pub const DEFAULT_SEED: u64 = 0x5EED_0001;

type Pt = (f64, f64);
const BLOCK: u32 = u32::MAX;
/// Ground a yard may take but nothing else may be put on: what the data already placed in yards (photo or LiDAR
/// objects, trees, fences). A yard round them is right; a shed on them is not.
const SOFT: u32 = u32::MAX - 1;

/// What the fill added. All of it is synthetic (not from OSM).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FillReport {
    pub yards: usize,
    pub houses_without_yard: usize,
    pub fences: usize,
    pub hedges: usize,
    pub sheds: usize,
    pub garages: usize,
    pub decks: usize,
    pub compost: usize,
    pub bins: usize,
    pub dumpsters: usize,
    pub drains: usize,
    pub streetlights: usize,
    pub trees: usize,
    pub benches: usize,
    pub ponds: usize,
    /// Yards that are a real lot.
    pub lot_yards: usize,
    /// Fence runs put on real lot lines.
    pub lot_fences: usize,
    pub woodpiles: usize,
}

/// What the fill knows about the data it fills round.
#[derive(Default)]
pub struct FillOptions<'a> {
    /// An aerial photo covered the map: its trees, pools, sheds, decks and paving are already placed.
    pub observed: bool,
    /// The photo's pixel classes, to tell a hedge from a fence along a lot line.
    pub classes: Option<&'a ClassMap>,
    /// LiDAR grids: its fences are already placed, so a lot line gets a generated fence only where the cloud
    /// shows something fence-high along it (a fence the line detector missed), and rarely elsewhere.
    pub lidar: Option<&'a crate::lidar::Grids>,
}

/// Local style per region: how likely things are and how big yards get.
struct Style {
    yard_depth: (f64, f64),
    fence_h: f32,
    hedge: f64,
    shed: f64,
    deck: f64,
    garage: f64,
    compost: f64,
    house_bins: u32,
    /// Bins stand in the back courtyard instead of the front (continental Europe).
    bins_rear: bool,
    /// Apartment blocks / shops use dumpsters (otherwise rows of bins).
    dumpsters: bool,
    lamp_spacing: f64,
    /// Chance a back / side lot line (behind the front of the house) is fenced.
    lot_fence_back: f64,
    lot_fence_side: f64,
    /// Of the fences, the share that is chain link.
    chain_link: f64,
    woodpile: f64,
    /// With LiDAR, the share of a line's chance kept when the cloud shows nothing fence-high along it: low where an
    /// unfenced boundary is common, high where fences are near-universal and the cloud misses them under canopy.
    lidar_silent: f64,
    /// Chance a lot line deep under trees is left unfenced (a woodland edge).
    woodland_gap: f64,
}

fn style(region: &str) -> Style {
    match region {
        // The US and Canadian West: 6 ft wood "good neighbour" fences on nearly every back and side lot line.
        "na_west" => Style { yard_depth: (10.0, 18.0), fence_h: 1.8, hedge: 0.08, shed: 0.5, deck: 0.5, garage: 0.25, compost: 0.15, house_bins: 3, bins_rear: false, dumpsters: true, lamp_spacing: 38.0, lot_fence_back: 0.97, lot_fence_side: 0.95, chain_link: 0.08, woodpile: 0.05, lidar_silent: 0.95, woodland_gap: 0.1 },
        "na_east" => Style { yard_depth: (10.0, 18.0), fence_h: 1.8, hedge: 0.15, shed: 0.5, deck: 0.5, garage: 0.25, compost: 0.2, house_bins: 2, bins_rear: false, dumpsters: true, lamp_spacing: 38.0, lot_fence_back: 0.8, lot_fence_side: 0.7, chain_link: 0.3, woodpile: 0.12, lidar_silent: 0.15, woodland_gap: 0.75 },
        "uk_ireland" => Style { yard_depth: (8.0, 14.0), fence_h: 1.8, hedge: 0.3, shed: 0.4, deck: 0.15, garage: 0.08, compost: 0.35, house_bins: 3, bins_rear: false, dumpsters: false, lamp_spacing: 30.0, lot_fence_back: 0.95, lot_fence_side: 0.9, chain_link: 0.05, woodpile: 0.08, lidar_silent: 0.5, woodland_gap: 0.4 },
        "europe_central" => Style { yard_depth: (5.0, 10.0), fence_h: 1.6, hedge: 0.25, shed: 0.15, deck: 0.1, garage: 0.0, compost: 0.25, house_bins: 2, bins_rear: true, dumpsters: false, lamp_spacing: 32.0, lot_fence_back: 0.9, lot_fence_side: 0.85, chain_link: 0.2, woodpile: 0.1, lidar_silent: 0.5, woodland_gap: 0.4 },
        "au_east" | "au_south" => Style { yard_depth: (12.0, 22.0), fence_h: 1.8, hedge: 0.1, shed: 0.6, deck: 0.55, garage: 0.35, compost: 0.3, house_bins: 3, bins_rear: false, dumpsters: true, lamp_spacing: 40.0, lot_fence_back: 0.95, lot_fence_side: 0.9, chain_link: 0.1, woodpile: 0.05, lidar_silent: 0.7, woodland_gap: 0.2 },
        _ => Style { yard_depth: (12.0, 20.0), fence_h: 1.5, hedge: 0.2, shed: 0.55, deck: 0.5, garage: 0.35, compost: 0.4, house_bins: 2, bins_rear: false, dumpsters: true, lamp_spacing: 38.0, lot_fence_back: 0.8, lot_fence_side: 0.7, chain_link: 0.2, woodpile: 0.1, lidar_silent: 0.15, woodland_gap: 0.75 },
    }
}

// ---------- occupancy grid (1 m cells) ----------

struct Grid {
    n: usize,
    /// 0 free, `BLOCK` anything solid, otherwise building index + 1.
    occ: Vec<u32>,
    claim: Vec<bool>,
}

impl Grid {
    fn idx(&self, p: Pt) -> Option<usize> {
        let (x, y) = (p.0.floor(), p.1.floor());
        (x >= 0.0 && y >= 0.0 && (x as usize) < self.n && (y as usize) < self.n).then(|| y as usize * self.n + x as usize)
    }
    fn free(&self, p: Pt) -> bool {
        self.idx(p).is_some_and(|i| self.occ[i] == 0)
    }
    /// Stamp every cell the polygon touches (centre inside, or an edge passes within a cell's radius).
    fn stamp_poly(&mut self, poly: &[Pt], val: u32) {
        let (x0, x1, y0, y1) = bbox(poly);
        for cy in (y0.floor().max(0.0) as usize)..=((y1.ceil().max(0.0) as usize).min(self.n - 1)) {
            for cx in (x0.floor().max(0.0) as usize)..=((x1.ceil().max(0.0) as usize).min(self.n - 1)) {
                let c = (cx as f64 + 0.5, cy as f64 + 0.5);
                if point_in_poly(c, poly) || (0..poly.len()).any(|i| dist_seg(c, poly[i], poly[(i + 1) % poly.len()]) <= 0.71) {
                    self.occ[cy * self.n + cx] = val;
                }
            }
        }
    }
    fn stamp_seg(&mut self, a: Pt, b: Pt, r: f64) {
        let (x0, x1) = (a.0.min(b.0) - r, a.0.max(b.0) + r);
        let (y0, y1) = (a.1.min(b.1) - r, a.1.max(b.1) + r);
        for cy in (y0.floor().max(0.0) as usize)..=((y1.ceil().max(0.0) as usize).min(self.n - 1)) {
            for cx in (x0.floor().max(0.0) as usize)..=((x1.ceil().max(0.0) as usize).min(self.n - 1)) {
                if dist_seg((cx as f64 + 0.5, cy as f64 + 0.5), a, b) <= r {
                    self.occ[cy * self.n + cx] = BLOCK;
                }
            }
        }
    }
    fn stamp_disc(&mut self, c: Pt, r: f64) {
        self.stamp_seg(c, c, r);
    }
    /// Mark the free cells the polygon covers as [`SOFT`] (buildings, roads and water keep their marks).
    fn soften_poly(&mut self, poly: &[Pt]) {
        let (x0, x1, y0, y1) = bbox(poly);
        for cy in (y0.floor().max(0.0) as usize)..=((y1.ceil().max(0.0) as usize).min(self.n - 1)) {
            for cx in (x0.floor().max(0.0) as usize)..=((x1.ceil().max(0.0) as usize).min(self.n - 1)) {
                let c = (cx as f64 + 0.5, cy as f64 + 0.5);
                let k = cy * self.n + cx;
                if self.occ[k] == 0 && (point_in_poly(c, poly) || (0..poly.len()).any(|i| dist_seg(c, poly[i], poly[(i + 1) % poly.len()]) <= 0.71)) {
                    self.occ[k] = SOFT;
                }
            }
        }
    }
    /// Mark the free cells within `r` of the segment as [`SOFT`].
    fn soften_seg(&mut self, a: Pt, b: Pt, r: f64) {
        let (x0, x1) = (a.0.min(b.0) - r, a.0.max(b.0) + r);
        let (y0, y1) = (a.1.min(b.1) - r, a.1.max(b.1) + r);
        for cy in (y0.floor().max(0.0) as usize)..=((y1.ceil().max(0.0) as usize).min(self.n - 1)) {
            for cx in (x0.floor().max(0.0) as usize)..=((x1.ceil().max(0.0) as usize).min(self.n - 1)) {
                let k = cy * self.n + cx;
                if self.occ[k] == 0 && dist_seg((cx as f64 + 0.5, cy as f64 + 0.5), a, b) <= r {
                    self.occ[k] = SOFT;
                }
            }
        }
    }
    fn claim_poly(&mut self, poly: &[Pt]) {
        let (x0, x1, y0, y1) = bbox(poly);
        for cy in (y0.floor().max(0.0) as usize)..=((y1.ceil().max(0.0) as usize).min(self.n - 1)) {
            for cx in (x0.floor().max(0.0) as usize)..=((x1.ceil().max(0.0) as usize).min(self.n - 1)) {
                if point_in_poly((cx as f64 + 0.5, cy as f64 + 0.5), poly) {
                    self.claim[cy * self.n + cx] = true;
                }
            }
        }
    }
}

fn bbox(p: &[Pt]) -> (f64, f64, f64, f64) {
    p.iter().fold((f64::MAX, f64::MIN, f64::MAX, f64::MIN), |(a, b, c, d), q| (a.min(q.0), b.max(q.0), c.min(q.1), d.max(q.1)))
}

fn point_in_poly(p: Pt, poly: &[Pt]) -> bool {
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn dist_seg(p: Pt, a: Pt, b: Pt) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l2 = dx * dx + dy * dy;
    let t = if l2 == 0.0 { 0.0 } else { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l2).clamp(0.0, 1.0) };
    ((p.0 - a.0 - t * dx).powi(2) + (p.1 - a.1 - t * dy).powi(2)).sqrt()
}

fn nearest_on_way(p: Pt, w: &Way) -> (f64, Pt) {
    let mut best = (f64::MAX, p);
    for s in w.points.windows(2) {
        let (a, b) = (fp(s[0]), fp(s[1]));
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l2 = dx * dx + dy * dy;
        let t = if l2 == 0.0 { 0.0 } else { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l2).clamp(0.0, 1.0) };
        let q = (a.0 + t * dx, a.1 + t * dy);
        let d = ((p.0 - q.0).powi(2) + (p.1 - q.1).powi(2)).sqrt();
        if d < best.0 {
            best = (d, q);
        }
    }
    best
}

fn poly_area(p: &[Pt]) -> f64 {
    (0..p.len()).map(|i| p[i].0 * p[(i + 1) % p.len()].1 - p[(i + 1) % p.len()].0 * p[i].1).sum::<f64>().abs() / 2.0
}

/// To a map point. Rounding error from rotating a rectangle onto the map edge can leave -1e-16
/// instead of 0, which `MapData::validate` rejects (this broke 400 m and 500 m maps), so it is snapped.
fn pt(p: Pt) -> Vec2 {
    let snap = |v: f64| if v.abs() < 1e-6 { 0.0 } else { v as f32 };
    Vec2::new(snap(p.0), snap(p.1))
}
fn fp(v: Vec2) -> Pt {
    (v.x as f64, v.y as f64)
}
fn ellipse(c: Pt, rx: f64, ry: f64, n: usize) -> Vec<Pt> {
    (0..n)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / n as f64;
            (c.0 + rx * a.cos(), c.1 + ry * a.sin())
        })
        .collect()
}

/// A frame at a building: `f` points to the street (front), `p` is across the plot.
#[derive(Clone, Copy)]
struct Frame {
    c: Pt,
    f: Pt,
    p: Pt,
}
impl Frame {
    fn w(&self, u: f64, v: f64) -> Pt {
        (self.c.0 + self.p.0 * u + self.f.0 * v, self.c.1 + self.p.1 * u + self.f.1 * v)
    }
    fn rect(&self, u0: f64, u1: f64, v0: f64, v1: f64) -> Vec<Pt> {
        vec![self.w(u0, v0), self.w(u1, v0), self.w(u1, v1), self.w(u0, v1)]
    }
}

/// Footprint extents in a frame: (pmin, pmax, fmin, fmax).
type Extent = (f64, f64, f64, f64);

struct Filler<'a> {
    m: &'a mut MapData,
    opts: &'a FillOptions<'a>,
    /// Fence segments already standing (OSM and placed so far), for not fencing a line twice.
    placed: Vec<(Pt, Pt)>,
    g: Grid,
    rng: Rng,
    st: Style,
    rep: FillReport,
    lamps: Vec<Pt>,
    /// The house being given a yard stands in a common (a lot shared by several homes): a small private patio.
    patio: bool,
}

/// A lot holding this many homes is a common (a condo or townhouse development), not one home's lot.
const COMMON_HOMES: usize = 3;

impl Filler<'_> {
    fn chance(&mut self, p: f64) -> bool {
        (self.rng.unit_f32() as f64) < p
    }
    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.rng.unit_f32() as f64
    }

    /// Whether every 1 m sample of the rectangle is free (cells of building `own` allowed).
    /// Whether the rectangle is free ground (its own building's cells allowed). `claimed_ok` lets it overlap ground a
    /// yard already claimed; a yard itself (`claimed_ok` false) may also cover [`SOFT`] ground, the things the data put
    /// in yards, which anything else must avoid.
    fn rect_ok(&self, fr: &Frame, u0: f64, u1: f64, v0: f64, v1: f64, own: u32, claimed_ok: bool) -> bool {
        let (nu, nv) = (((u1 - u0).abs().ceil() as usize).max(1), ((v1 - v0).abs().ceil() as usize).max(1));
        for i in 0..=nu {
            for j in 0..=nv {
                let q = fr.w(u0 + (u1 - u0) * i as f64 / nu as f64, v0 + (v1 - v0) * j as f64 / nv as f64);
                let Some(k) = self.g.idx(q) else { return false };
                let soft_ok = !claimed_ok && self.g.occ[k] == SOFT;
                if (self.g.occ[k] != 0 && self.g.occ[k] != own && !soft_ok) || (!claimed_ok && self.g.claim[k]) {
                    return false;
                }
            }
        }
        true
    }

    /// Put a prop on the nearest free cell within `rmax` of `at` (spiral search). Returns success.
    fn prop_near(&mut self, kind: PropKind, at: Pt, rmax: i32, clear: f64) -> bool {
        for r in 0..=rmax {
            let n = if r == 0 { 1 } else { 8 * r };
            for k in 0..n {
                let a = std::f64::consts::TAU * k as f64 / n as f64;
                let q = (at.0 + r as f64 * a.cos(), at.1 + r as f64 * a.sin());
                if self.g.free(q) && self.g.free((q.0 + 0.5, q.1)) && self.g.free((q.0 - 0.5, q.1)) {
                    self.add_prop(kind, q, clear);
                    return true;
                }
            }
        }
        false
    }

    fn add_prop(&mut self, kind: PropKind, q: Pt, clear: f64) {
        self.m.props.push(Prop { kind, pos: pt(q) });
        if clear > 0.0 {
            self.g.stamp_disc(q, clear);
        }
        match kind {
            PropKind::Bin => self.rep.bins += 1,
            PropKind::Dumpster => self.rep.dumpsters += 1,
            PropKind::Tree => self.rep.trees += 1,
            PropKind::Bench => self.rep.benches += 1,
            PropKind::Streetlamp => self.rep.streetlights += 1,
            PropKind::Drain => self.rep.drains += 1,
            PropKind::Compost => self.rep.compost += 1,
            PropKind::Deck => self.rep.decks += 1,
            PropKind::Hedge => self.rep.hedges += 1,
        }
    }

    /// Whether the segment a-b already has a fence along most of it.
    fn fenced_already(&self, a: Pt, b: Pt) -> bool {
        let l = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt().max(1e-9);
        let d = ((b.0 - a.0) / l, (b.1 - a.1) / l);
        let hits = (1..=5)
            .filter(|k| {
                let t = *k as f64 / 6.0;
                let q = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
                self.placed.iter().any(|&(p, r)| {
                    let pl = ((r.0 - p.0).powi(2) + (r.1 - p.1).powi(2)).sqrt().max(1e-9);
                    let cos = ((r.0 - p.0) * d.0 + (r.1 - p.1) * d.1).abs() / pl;
                    cos > 0.85 && dist_seg(q, p, r) <= 1.0
                })
            })
            .count();
        hits >= 3
    }

    fn by_road(&self, q: Pt) -> bool {
        self.m.roads.iter().any(|w| nearest_on_way(q, w).0 <= w.width as f64 / 2.0 + 3.5)
    }

    fn push_fence(&mut self, pts: &[Pt], material: FenceMaterial, h: f32) {
        if pts.len() < 2 {
            return;
        }
        for s in pts.windows(2) {
            self.placed.push((s[0], s[1]));
        }
        if material == FenceMaterial::Hedge {
            self.hedge_line(pts);
        } else {
            self.rep.fences += 1;
        }
        self.m.fences.push(Fence::of(pts.iter().map(|&q| pt(q)).collect(), h, material));
        self.rep.lot_fences += 1;
    }

    /// A random point inside `poly` behind the house (frame v below `vmax`) where `ok` holds.
    fn point_in_lot(&mut self, poly: &[Pt], fr: &Frame, vmax: f64, ok: impl Fn(&Self, Pt) -> bool) -> Option<Pt> {
        let (x0, x1, y0, y1) = bbox(poly);
        for _ in 0..24 {
            let q = (self.range(x0, x1), self.range(y0, y1));
            let v = (q.0 - fr.c.0) * fr.f.0 + (q.1 - fr.c.1) * fr.f.1;
            if v < vmax && point_in_poly(q, poly) && ok(self, q) {
                return Some(q);
            }
        }
        None
    }

    fn flush_run(&mut self, run: &mut Vec<Pt>, mat: FenceMaterial, lot_h: f32) {
        let r = std::mem::take(run);
        self.push_fence(&r, mat, if mat == FenceMaterial::Hedge { 1.3 } else { lot_h });
    }

    /// A house on a real lot: the lot is the yard, fences on its back and side lines behind the front of
    /// the house, and generated contents where no photo shows the real ones.
    fn house_on_lot(&mut self, li: usize, fr: &Frame, ext: Extent) {
        let lot: Vec<Pt> = self.m.lots[li].outline.iter().map(|&v| fp(v)).collect();
        let n = lot.len();
        self.g.claim_poly(&lot);
        self.m.areas.push(Area { kind: AreaKind::Yard, polygon: self.m.lots[li].outline.clone() });
        self.rep.yards += 1;
        self.rep.lot_yards += 1;
        let (pmin, pmax, fmin, fmax) = ext;
        let vof = |q: Pt| (q.0 - fr.c.0) * fr.f.0 + (q.1 - fr.c.1) * fr.f.1;
        // The lot's own fence: chain link or boards, tall or low, chosen once so a garden looks of a piece.
        let lot_material = if self.chance(self.st.chain_link) { FenceMaterial::ChainLink } else { FenceMaterial::Wood };
        let lot_h = match lot_material {
            FenceMaterial::ChainLink => 1.2,
            _ if self.chance(0.15) => 1.2,
            _ => self.st.fence_h,
        };
        let mut run: Vec<Pt> = Vec::new();
        let mut run_mat = lot_material;
        for i in 0..n {
            let (a, b) = (lot[i], lot[(i + 1) % n]);
            let (va, vb) = (vof(a), vof(b));
            let piece = if va > fmax && vb > fmax {
                None
            } else {
                let lerp = |t: f64| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
                let a2 = if va > fmax { lerp((va - fmax) / (va - vb)) } else { a };
                let b2 = if vb > fmax { lerp((va - fmax) / (va - vb)) } else { b };
                let len = ((b2.0 - a2.0).powi(2) + (b2.1 - a2.1).powi(2)).sqrt();
                let mid = ((a2.0 + b2.0) / 2.0, (a2.1 + b2.1) / 2.0);
                (len >= 1.5 && !self.by_road(mid) && !self.fenced_already(a2, b2)).then_some((a2, b2, len, mid))
            };
            let Some((a2, b2, len, mid)) = piece else {
                self.flush_run(&mut run, run_mat, lot_h);
                continue;
            };
            let dir = ((b2.0 - a2.0) / len, (b2.1 - a2.1) / len);
            let back = (dir.0 * fr.f.0 + dir.1 * fr.f.1).abs() < 0.5 && vof(mid) < fmin;
            let p_fence = if back { self.st.lot_fence_back } else { self.st.lot_fence_side };
            let p_fence = match self.opts.lidar {
                // Something 0.5-2.6 m tall along a third of the line: a fence the detector missed. Else rarely.
                Some(g) => if fence_high_share(g, pt(a2), pt(b2)) >= 0.33 { 0.95 } else { p_fence * self.st.lidar_silent },
                None => p_fence,
            };
            if !self.chance(p_fence) {
                self.flush_run(&mut run, run_mat, lot_h);
                continue;
            }
            // A line under a strip of foliage in the photo is more likely a hedge.
            let leafy = self.opts.classes.map_or(0.0, |c| c.share_along(pt(a2), pt(b2), 0.8, &[Px::Canopy, Px::Shadow]));
            // A line deep under trees is a woodland edge: mostly nobody fences it.
            if leafy > 0.65 && self.chance(self.st.woodland_gap) {
                self.flush_run(&mut run, run_mat, lot_h);
                continue;
            }
            let mat = if self.chance((self.st.hedge + 0.35 * leafy).min(0.45)) { FenceMaterial::Hedge } else { lot_material };
            let joins = run.last().is_some_and(|&q| (q.0 - a2.0).abs() < 1e-6 && (q.1 - a2.1).abs() < 1e-6) && mat == run_mat;
            if !joins {
                self.flush_run(&mut run, run_mat, lot_h);
                run.push(a2);
                run_mat = mat;
            }
            run.push(b2);
        }
        self.flush_run(&mut run, run_mat, lot_h);

        let behind = fmin - 1.5;
        let near_line = |lot: &[Pt], q: Pt, r: f64| (0..lot.len()).any(|i| dist_seg(q, lot[i], lot[(i + 1) % lot.len()]) < r);
        if !self.opts.observed {
            // Nothing photographed: invent the bigger things too.
            let mid = (pmin + pmax) / 2.0;
            if pmax - pmin >= 4.5 && self.chance(self.st.deck) && self.rect_ok(fr, mid - 1.75, mid + 1.75, fmin - 0.2, fmin - 3.2, 0, true) {
                self.add_prop(PropKind::Deck, fr.w(mid, fmin - 1.7), 0.0);
                self.g.stamp_poly(&fr.rect(mid - 1.75, mid + 1.75, fmin - 0.2, fmin - 3.2), BLOCK);
            }
            if self.chance(self.st.shed) {
                if let Some(q) = self.point_in_lot(&lot, fr, fmin - 4.0, |f, q| f.g.free(q) && near_line(&lot, q, 3.0)) {
                    let d = (q.0 - fr.c.0, q.1 - fr.c.1);
                    let (u, v) = (d.0 * fr.p.0 + d.1 * fr.p.1, d.0 * fr.f.0 + d.1 * fr.f.1);
                    self.outbuilding(fr, BuildingKind::Shed, u, v, 2.4, 2.8, 2.4);
                }
            }
            for _ in 0..2 {
                if self.chance(0.6) {
                    if let Some(q) = self.point_in_lot(&lot, fr, behind, |f, q| f.g.free(q)) {
                        self.add_prop(PropKind::Tree, q, 1.5);
                    }
                }
            }
        }
        if self.chance(self.st.compost) {
            if let Some(q) = self.point_in_lot(&lot, fr, fmin - 3.0, |f, q| f.g.free(q) && near_line(&lot, q, 1.5)) {
                self.add_prop(PropKind::Compost, q, 0.8);
            }
        }
        if self.chance(self.st.woodpile) {
            if let Some(q) = self.point_in_lot(&lot, fr, fmin - 3.0, |f, q| f.g.free(q) && near_line(&lot, q, 1.2)) {
                let d = (q.0 - fr.c.0, q.1 - fr.c.1);
                let (u, v) = (d.0 * fr.p.0 + d.1 * fr.p.1, d.0 * fr.f.0 + d.1 * fr.f.1);
                if self.rect_ok(fr, u - 1.0, u + 1.0, v - 0.35, v + 0.35, 0, true) {
                    let poly = fr.rect(u - 1.0, u + 1.0, v - 0.35, v + 0.35);
                    self.g.stamp_poly(&poly, BLOCK);
                    self.m.yard_objects.push(YardObject {
                        kind: YardKind::Woodpile,
                        outline: poly.iter().map(|&q| pt(q)).collect(),
                        height_m: YardKind::Woodpile.default_height_m(),
                        source: Source::Generated,
                    });
                    self.rep.woodpiles += 1;
                }
            }
        }
        if self.chance(0.3) {
            let u = self.range(pmin + 1.0, pmax - 1.0);
            let q = fr.w(u, fmin - 0.7);
            if self.g.free(q) {
                self.add_prop(PropKind::Drain, q, 0.3);
            }
        }
        self.bins_for_house(fr, ext);
    }

    /// Fence a lot's boundary away from roads (a common's edge), in runs, skipping lines already fenced.
    fn fence_boundary(&mut self, li: usize) {
        let lot: Vec<Pt> = self.m.lots[li].outline.iter().map(|&v| fp(v)).collect();
        let n = lot.len();
        let mut run: Vec<Pt> = Vec::new();
        for i in 0..n {
            let (a, b) = (lot[i], lot[(i + 1) % n]);
            let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
            let mid = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
            let keep = len >= 1.5 && !self.by_road(mid) && !self.fenced_already(a, b) && self.chance(self.st.lot_fence_side);
            if !keep {
                self.flush_run(&mut run, FenceMaterial::Wood, self.st.fence_h);
                continue;
            }
            if run.last() != Some(&a) {
                self.flush_run(&mut run, FenceMaterial::Wood, self.st.fence_h);
                run.push(a);
            }
            run.push(b);
        }
        self.flush_run(&mut run, FenceMaterial::Wood, self.st.fence_h);
    }

    /// An outbuilding (axis-aligned in the lot frame) if the ground is free.
    #[allow(clippy::too_many_arguments)]
    fn outbuilding(&mut self, fr: &Frame, kind: BuildingKind, uc: f64, vc: f64, du: f64, dv: f64, height: f32) -> bool {
        let (u0, u1, v0, v1) = (uc - du / 2.0, uc + du / 2.0, vc - dv / 2.0, vc + dv / 2.0);
        if !self.rect_ok(fr, u0 - 0.4, u1 + 0.4, v0 - 0.4, v1 + 0.4, 0, true) {
            return false;
        }
        let poly = fr.rect(u0, u1, v0, v1);
        self.g.stamp_poly(&fr.rect(u0 - 0.4, u1 + 0.4, v0 - 0.4, v1 + 0.4), BLOCK);
        self.m.buildings.push(Building::new(kind, poly.iter().map(|&q| pt(q)).collect(), height));
        if kind == BuildingKind::Shed {
            self.rep.sheds += 1;
        } else {
            self.rep.garages += 1;
        }
        true
    }

    fn hedge_line(&mut self, pts: &[Pt]) {
        for s in pts.windows(2) {
            let l = ((s[1].0 - s[0].0).powi(2) + (s[1].1 - s[0].1).powi(2)).sqrt();
            let n = (l / 2.0).floor().max(1.0) as usize;
            for i in 0..n {
                let t = (i as f64 + 0.5) / n as f64;
                self.add_prop(PropKind::Hedge, (s[0].0 + (s[1].0 - s[0].0) * t, s[0].1 + (s[1].1 - s[0].1) * t), 0.0);
            }
        }
    }

    // ---------- lots ----------

    fn lots(&mut self) {
        // Per real residential lot, its main building (largest home-like footprint centred in it).
        let mut main: Vec<Option<usize>> = vec![None; self.m.lots.len()];
        for (li, lot) in self.m.lots.iter().enumerate() {
            if !lot.residential {
                continue;
            }
            let poly: Vec<Pt> = lot.outline.iter().map(|&v| fp(v)).collect();
            main[li] = (0..self.m.buildings.len())
                .filter(|&bi| matches!(self.m.buildings[bi].kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Apartments | BuildingKind::Other))
                .filter(|&bi| {
                    let f = &self.m.buildings[bi].footprint;
                    let k = f.len() as f64;
                    point_in_poly((f.iter().map(|q| q.x as f64).sum::<f64>() / k, f.iter().map(|q| q.y as f64).sum::<f64>() / k), &poly)
                })
                .max_by(|&a, &b| sim::map::signed_area(&self.m.buildings[a].footprint).abs().total_cmp(&sim::map::signed_area(&self.m.buildings[b].footprint).abs()));
        }
        // A lot shared by several homes is a common: no home owns it, and each gets a patio of its own instead.
        let home_at = |m: &MapData, bi: usize| {
            let f = &m.buildings[bi].footprint;
            let k = f.len() as f64;
            (f.iter().map(|q| q.x as f64).sum::<f64>() / k, f.iter().map(|q| q.y as f64).sum::<f64>() / k)
        };
        let mut common = vec![false; self.m.lots.len()];
        for (li, lot) in self.m.lots.iter().enumerate() {
            if !lot.residential {
                continue;
            }
            let poly: Vec<Pt> = lot.outline.iter().map(|&v| fp(v)).collect();
            let homes = (0..self.m.buildings.len())
                .filter(|&bi| matches!(self.m.buildings[bi].kind, BuildingKind::House | BuildingKind::Terrace))
                .filter(|&bi| point_in_poly(home_at(self.m, bi), &poly))
                .count();
            if homes >= COMMON_HOMES {
                common[li] = true;
                main[li] = None;
            }
        }
        // A common's own boundary (the development's edge) is fenced like a back line, except along roads.
        for li in 0..self.m.lots.len() {
            if common[li] {
                self.fence_boundary(li);
            }
        }
        for bi in 0..self.m.buildings.len() {
            let kind = self.m.buildings[bi].kind;
            self.patio = false;
            if let Some(li) = main.iter().position(|&b| b == Some(bi)) {
                let foot: Vec<Pt> = self.m.buildings[bi].footprint.iter().map(|&v| fp(v)).collect();
                let k = foot.len() as f64;
                let c = (foot.iter().map(|q| q.0).sum::<f64>() / k, foot.iter().map(|q| q.1).sum::<f64>() / k);
                let fr = self.frame_for(c, &foot);
                let mut e: Extent = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
                for q in &foot {
                    let d = (q.0 - c.0, q.1 - c.1);
                    let (u, v) = (d.0 * fr.p.0 + d.1 * fr.p.1, d.0 * fr.f.0 + d.1 * fr.f.1);
                    e = (e.0.min(u), e.1.max(u), e.2.min(v), e.3.max(v));
                }
                self.house_on_lot(li, &fr, e);
                continue;
            }
            // A second home-like building on a real lot (a garage tagged `yes`, a back cottage) gets no yard of its own.
            if !self.m.lots.is_empty() && matches!(kind, BuildingKind::House | BuildingKind::Terrace) {
                let f = &self.m.buildings[bi].footprint;
                let k = f.len() as f64;
                let c = (f.iter().map(|q| q.x as f64).sum::<f64>() / k, f.iter().map(|q| q.y as f64).sum::<f64>() / k);
                let lot_of = self.m.lots.iter().position(|l| l.residential && point_in_poly(c, &l.outline.iter().map(|&v| fp(v)).collect::<Vec<_>>()));
                match lot_of {
                    Some(li) if common[li] => self.patio = true,
                    Some(_) => continue,
                    None => {}
                }
            }
            if !matches!(
                kind,
                BuildingKind::House | BuildingKind::Terrace | BuildingKind::Apartments | BuildingKind::School | BuildingKind::Shop | BuildingKind::Restaurant
            ) {
                continue;
            }
            let foot: Vec<Pt> = self.m.buildings[bi].footprint.iter().map(|&v| fp(v)).collect();
            let k = foot.len() as f64;
            let c = (foot.iter().map(|q| q.0).sum::<f64>() / k, foot.iter().map(|q| q.1).sum::<f64>() / k);
            let fr = self.frame_for(c, &foot);
            let mut e: Extent = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
            for q in &foot {
                let d = (q.0 - c.0, q.1 - c.1);
                let (u, v) = (d.0 * fr.p.0 + d.1 * fr.p.1, d.0 * fr.f.0 + d.1 * fr.f.1);
                e = (e.0.min(u), e.1.max(u), e.2.min(v), e.3.max(v));
            }
            match kind {
                BuildingKind::House | BuildingKind::Terrace => {
                    // OSM often maps a whole terrace row as one footprint: one plot per ~7 m of frontage.
                    let w = e.1 - e.0;
                    let slices = if w > 12.0 { (w / 7.0).round().max(2.0) as usize } else { 1 };
                    for i in 0..slices {
                        let (a, b) = (e.0 + w * i as f64 / slices as f64, e.0 + w * (i + 1) as f64 / slices as f64);
                        self.house(&fr, bi as u32 + 1, if slices > 1 { BuildingKind::Terrace } else { kind }, (a, b, e.2, e.3));
                    }
                }
                _ => self.commercial(&fr, kind, e),
            }
        }
    }

    /// Orient the lot: the front faces the nearest street, snapped to the building's own axes.
    fn frame_for(&self, c: Pt, foot: &[Pt]) -> Frame {
        let mut best: Option<(f64, Pt)> = None;
        for ways in [&self.m.roads, &self.m.alleys, &self.m.paths] {
            for w in ways.iter() {
                let (d, q) = nearest_on_way(c, w);
                if best.is_none_or(|b| d < b.0) {
                    best = Some((d, q));
                }
            }
            if best.is_some_and(|b| b.0 < 60.0) {
                break;
            }
        }
        let to_street = best.map_or((0.0, -1.0), |(_, q)| {
            let d = (q.0 - c.0, q.1 - c.1);
            let l = (d.0 * d.0 + d.1 * d.1).sqrt().max(1e-9);
            (d.0 / l, d.1 / l)
        });
        let mut axis = (1.0, 0.0);
        let mut longest = 0.0;
        for i in 0..foot.len() {
            let (a, b) = (foot[i], foot[(i + 1) % foot.len()]);
            let l = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
            if l > longest {
                longest = l;
                axis = ((b.0 - a.0) / l, (b.1 - a.1) / l);
            }
        }
        let cands = [axis, (-axis.0, -axis.1), (-axis.1, axis.0), (axis.1, -axis.0)];
        let f = cands
            .into_iter()
            .max_by(|a, b| (a.0 * to_street.0 + a.1 * to_street.1).total_cmp(&(b.0 * to_street.0 + b.1 * to_street.1)))
            .unwrap_or((0.0, -1.0));
        Frame { c, f, p: (f.1, -f.0) }
    }

    fn house(&mut self, fr: &Frame, own: u32, kind: BuildingKind, ext: Extent) {
        let (pmin, pmax, fmin, _) = ext;
        // Back yard: try the preferred depth and side margin, then shrink. A home in a common gets a small patio.
        let target = if self.patio { self.range(4.0, 6.5) } else { self.range(self.st.yard_depth.0, self.st.yard_depth.1) };
        let sides: &[f64] = if kind == BuildingKind::Terrace || self.patio { &[0.0] } else { &[1.2, 0.0] };
        let mut found: Option<(f64, f64)> = None;
        'search: for &side in sides {
            let mut depth = target;
            while depth >= 2.5 {
                if self.rect_ok(fr, pmin - side, pmax + side, fmin - 0.2, fmin - depth, own, false) {
                    found = Some((side, depth));
                    break 'search;
                }
                depth -= 1.5;
            }
        }
        let Some((side, depth)) = found else {
            self.rep.houses_without_yard += 1;
            self.bins_for_house(fr, ext);
            return;
        };
        let (u0, u1) = (pmin - side, pmax + side);
        let (v_front, v_back) = (fmin, fmin - depth);
        let yard = fr.rect(u0, u1, v_front, v_back);
        self.g.claim_poly(&yard);
        self.m.areas.push(Area { kind: AreaKind::Yard, polygon: yard.iter().map(|&q| pt(q)).collect() });
        self.rep.yards += 1;

        // Boundary: fence (or hedge) round both sides and the back.
        let boundary = vec![fr.w(u0, v_front), fr.w(u0, v_back), fr.w(u1, v_back), fr.w(u1, v_front)];
        if self.patio {
            // A townhouse patio: a privacy fence on its back and both sides, the side shared with the next patio
            // fenced once.
            for s in boundary.windows(2) {
                if !self.fenced_already(s[0], s[1]) {
                    self.push_fence(s, FenceMaterial::Wood, self.st.fence_h);
                }
            }
        } else if self.chance(self.st.hedge) {
            self.hedge_line(&boundary);
            // The hedge props are what you see; the fence record is what stops an animal (1.2 m, no top to walk on).
            self.m.fences.push(Fence::of(boundary.iter().map(|&q| pt(q)).collect(), 1.2, FenceMaterial::Hedge));
        } else {
            let h = if self.chance(0.25) { 1.2 } else { self.st.fence_h };
            let pts: Vec<Pt> = if kind == BuildingKind::Terrace { boundary[1..3].to_vec() } else { boundary };
            self.m.fences.push(Fence::new(pts.iter().map(|&q| pt(q)).collect(), h));
            self.rep.fences += 1;
        }

        let (width, mid) = (u1 - u0, (u0 + u1) / 2.0);
        // Deck against the back wall.
        if width >= 4.5 && depth >= 6.0 && self.chance(self.st.deck) {
            let (du, dv) = (3.5, 3.0);
            if self.rect_ok(fr, mid - du / 2.0, mid + du / 2.0, v_front - 0.2, v_front - 0.2 - dv, 0, true) {
                self.add_prop(PropKind::Deck, fr.w(mid, v_front - 0.2 - dv / 2.0), 0.0);
                self.g.stamp_poly(&fr.rect(mid - du / 2.0, mid + du / 2.0, v_front - 0.2, v_front - 0.2 - dv), BLOCK);
            }
        }
        // Shed in a back corner.
        if depth >= 6.0 && self.chance(self.st.shed) {
            let order = if self.chance(0.5) { [1.0, -1.0] } else { [-1.0, 1.0] };
            for sgn in order {
                let uc = if sgn > 0.0 { u1 - 1.8 } else { u0 + 1.8 };
                if width >= 5.0 && self.outbuilding(fr, BuildingKind::Shed, uc, v_back + 1.8, 2.4, 2.8, 2.4) {
                    break;
                }
            }
        }
        // Garage at the very back of a deep plot.
        if depth >= 10.0 && width >= 6.0 && self.chance(self.st.garage) {
            self.outbuilding(fr, BuildingKind::Garage, mid, v_back + 2.0, 6.0, 3.2, 3.0);
        }
        // Compost heap in a corner.
        if self.chance(self.st.compost) {
            let u = if self.chance(0.5) { u0 + 1.0 } else { u1 - 1.0 };
            let q = fr.w(u, v_front - depth * 0.55);
            if self.g.free(q) {
                self.add_prop(PropKind::Compost, q, 0.8);
            }
        }
        // Pond.
        if depth >= 9.0 && width >= 6.0 && self.chance(0.07) {
            let c = fr.w(mid, v_back + depth * 0.35);
            let poly = ellipse(c, 1.3, 1.0, 10);
            if poly.iter().all(|&q| self.g.free(q)) && self.g.free(c) {
                self.g.stamp_poly(&poly, BLOCK);
                self.m.areas.push(Area { kind: AreaKind::Water, polygon: poly.iter().map(|&q| pt(q)).collect() });
                self.rep.ponds += 1;
            }
        }
        // Trees.
        for _ in 0..2 {
            if self.chance(0.6) && width > 3.5 && depth > 4.0 {
                let u = self.range(u0 + 1.5, u1 - 1.5);
                let v = self.range(v_back + 1.5, v_front - 2.0);
                let q = fr.w(u, v);
                if self.g.free(q) {
                    self.add_prop(PropKind::Tree, q, 1.5);
                }
            }
        }
        // A garden drain by the back door.
        if self.chance(0.3) {
            let u = self.range(u0 + 1.0, u1 - 1.0);
            let q = fr.w(u, v_front - 0.7);
            if self.g.free(q) {
                self.add_prop(PropKind::Drain, q, 0.3);
            }
        }
        self.bins_for_house(fr, ext);
    }

    fn bins_for_house(&mut self, fr: &Frame, (pmin, pmax, fmin, fmax): Extent) {
        let v = if self.st.bins_rear { fmin - 1.0 } else { fmax + 0.9 };
        for k in 0..if pmax - pmin < 9.0 { 1 } else { self.st.house_bins.min(2) } {
            // Bins stand in a row at the door end of the wall.
            let u = (pmax - 0.6 - 0.8 * k as f64).max(pmin + 0.3);
            if !self.prop_near(PropKind::Bin, fr.w(u, v), 4, 0.5) {
                self.prop_near(PropKind::Bin, fr.w(pmax + 1.0, (fmin + fmax) / 2.0), 6, 0.5);
            }
        }
    }

    fn commercial(&mut self, fr: &Frame, kind: BuildingKind, (pmin, pmax, fmin, _): Extent) {
        let back = fr.w((pmin + pmax) / 2.0, fmin - 1.8);
        match kind {
            BuildingKind::Apartments if !self.st.dumpsters => {
                for k in 1..=3 {
                    self.prop_near(PropKind::Bin, fr.w(pmin + k as f64, fmin - 1.0), 5, 0.5);
                }
            }
            BuildingKind::Shop if !self.st.dumpsters => {
                self.prop_near(PropKind::Bin, back, 6, 0.5);
                self.prop_near(PropKind::Bin, fr.w(pmin + 1.5, fmin - 1.0), 6, 0.5);
            }
            _ => {
                self.prop_near(PropKind::Dumpster, back, 6, 1.6);
            }
        }
    }

    // ---------- streets ----------

    /// Walk a polyline placing `kind` every `spacing` m, `offset` m to one side (alternating if asked).
    #[allow(clippy::too_many_arguments)]
    fn along(&mut self, way: &Way, spacing: f64, first: f64, offset: f64, alternate: bool, kind: PropKind, keep: f64, prob: f64) {
        let mut next = first;
        let mut walked = 0.0;
        let mut side = 1.0;
        for s in way.points.windows(2) {
            let (a, b) = (fp(s[0]), fp(s[1]));
            let l = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
            if l < 1e-6 {
                continue;
            }
            let (d, nrm) = (((b.0 - a.0) / l, (b.1 - a.1) / l), (-(b.1 - a.1) / l, (b.0 - a.0) / l));
            while next <= walked + l {
                let t = next - walked;
                let q = (a.0 + d.0 * t + nrm.0 * offset * side, a.1 + d.1 * t + nrm.1 * offset * side);
                if alternate {
                    side = -side;
                }
                next += spacing;
                if !self.chance(prob) {
                    continue;
                }
                if kind == PropKind::Drain {
                    if self.g.idx(q).is_some() {
                        self.add_prop(kind, q, 0.0);
                    }
                } else {
                    let spaced = self.lamps.iter().all(|l| ((l.0 - q.0).powi(2) + (l.1 - q.1).powi(2)).sqrt() >= keep);
                    if self.g.free(q) && spaced {
                        if kind == PropKind::Streetlamp {
                            self.lamps.push(q);
                        }
                        self.add_prop(kind, q, if kind == PropKind::Tree { 1.5 } else { 0.4 });
                    }
                }
            }
            walked += l;
        }
    }

    fn streets(&mut self) {
        let roads = self.m.roads.clone();
        let alleys = self.m.alleys.clone();
        let paths = self.m.paths.clone();
        let sp = self.st.lamp_spacing;
        for w in &roads {
            let off = w.width as f64 / 2.0;
            let first = self.range(2.0, sp);
            self.along(w, sp, first, off + 1.2, true, PropKind::Streetlamp, 12.0, 1.0);
            let first = self.range(1.0, 28.0);
            self.along(w, 28.0, first, off - 0.2, true, PropKind::Drain, 0.0, 1.0);
        }
        for w in roads.iter().filter(|w| w.width >= 5.0 && !self.opts.observed) {
            let first = self.range(3.0, 18.0);
            self.along(w, 17.0, first, w.width as f64 / 2.0 + 3.0, true, PropKind::Tree, 0.0, 0.55);
        }
        for w in &alleys {
            let first = self.range(3.0, 20.0);
            self.along(w, 45.0, first, w.width as f64 / 2.0 + 0.8, true, PropKind::Streetlamp, 12.0, 1.0);
            let first = self.range(2.0, 30.0);
            self.along(w, 40.0, first, 0.0, false, PropKind::Drain, 0.0, 1.0);
        }
        for w in paths.iter().filter(|w| w.width >= 2.0) {
            let first = self.range(5.0, 30.0);
            self.along(w, 55.0, first, w.width as f64 / 2.0 + 0.8, true, PropKind::Streetlamp, 25.0, 0.8);
        }
    }

    // ---------- parks ----------

    fn scatter(&mut self, poly: &[Pt], kind: PropKind, count: usize, clear: f64) {
        let (x0, x1, y0, y1) = bbox(poly);
        let mut placed = 0;
        for _ in 0..count * 12 {
            if placed == count {
                break;
            }
            let q = (self.range(x0, x1), self.range(y0, y1));
            if point_in_poly(q, poly) && self.g.free(q) {
                self.add_prop(kind, q, clear);
                placed += 1;
            }
        }
    }

    fn parks(&mut self) {
        let parks: Vec<Vec<Pt>> =
            self.m.areas.iter().filter(|a| a.kind == AreaKind::Park).map(|a| a.polygon.iter().map(|&v| fp(v)).collect()).collect();
        for poly in parks {
            let area = poly_area(&poly);
            if !self.opts.observed {
                self.scatter(&poly, PropKind::Tree, ((area / 300.0) as usize).min(70), 1.5);
            }
            self.scatter(&poly, PropKind::Bench, ((area / 1500.0) as usize).min(6), 0.8);
            if area > 3000.0 && !self.opts.observed && self.chance(0.4) {
                let (x0, x1, y0, y1) = bbox(&poly);
                let c = (self.range(x0, x1), self.range(y0, y1));
                let pond = ellipse(c, 5.0, 3.5, 12);
                if pond.iter().all(|&q| point_in_poly(q, &poly) && self.g.free(q)) && self.g.free(c) {
                    self.g.stamp_poly(&pond, BLOCK);
                    self.m.areas.push(Area { kind: AreaKind::Water, polygon: pond.iter().map(|&q| pt(q)).collect() });
                    self.rep.ponds += 1;
                }
            }
        }
    }
}

/// Fill `m` in place from `seed`. Deterministic: the same map and seed give the same result.
pub fn fill(m: &mut MapData, seed: u64) -> FillReport {
    fill_with(m, seed, &FillOptions::default())
}

/// As [`fill`], knowing what real data the map already holds.
/// Share of the line `a`-`b` (sampled every 0.5 m) over which the LiDAR surface stands 0.5-2.6 m above the ground
/// within 0.5 m of it: a fence, wall or hedge.
fn fence_high_share(g: &crate::lidar::Grids, a: Vec2, b: Vec2) -> f32 {
    let len = (b.x - a.x).hypot(b.y - a.y);
    let n = (len / 0.5).ceil().max(1.0) as usize;
    let (nx, ny) = (-(b.y - a.y) / len.max(1e-6), (b.x - a.x) / len.max(1e-6));
    let mut hit = 0;
    for k in 0..=n {
        let t = k as f32 / n as f32;
        let (x, y) = (a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
        let high = [-0.5f32, 0.0, 0.5].iter().any(|&o| g.ndsm_at(x + nx * o, y + ny * o).is_some_and(|h| (0.5..=2.6).contains(&h)));
        hit += high as usize;
    }
    hit as f32 / (n + 1) as f32
}

pub fn fill_with(m: &mut MapData, seed: u64, opts: &FillOptions) -> FillReport {
    let n = m.width.max(m.height).ceil() as usize;
    let mut g = Grid { n, occ: vec![0; n * n], claim: vec![false; n * n] };
    for (i, b) in m.buildings.iter().enumerate() {
        g.stamp_poly(&b.footprint.iter().map(|&v| fp(v)).collect::<Vec<_>>(), i as u32 + 1);
    }
    for a in m.areas.iter().filter(|a| a.kind == AreaKind::Water) {
        g.stamp_poly(&a.polygon.iter().map(|&v| fp(v)).collect::<Vec<_>>(), BLOCK);
    }
    // Yards that already exist (from OSM) are kept; their cells are not given to another lot.
    for a in m.areas.iter().filter(|a| a.kind == AreaKind::Yard) {
        g.claim_poly(&a.polygon.iter().map(|&v| fp(v)).collect::<Vec<_>>());
    }
    for ways in [&m.roads, &m.alleys, &m.paths, &m.railways] {
        for w in ways.iter() {
            for s in w.points.windows(2) {
                g.stamp_seg(fp(s[0]), fp(s[1]), w.width as f64 / 2.0 + 0.3);
            }
        }
    }
    // Real yard objects, trees and fences: nothing generated goes on them, but a yard may hold them (they are what
    // yards are made of). Blocking yards on them left most photographed homes without a yard or a fence.
    for y in &m.yard_objects {
        g.soften_poly(&y.outline.iter().map(|&v| fp(v)).collect::<Vec<_>>());
    }
    for p in m.props.iter().filter(|p| p.kind == PropKind::Tree) {
        g.soften_seg(fp(p.pos), fp(p.pos), 1.0);
    }
    let mut placed = Vec::new();
    for f in &m.fences {
        for s in f.points.windows(2) {
            g.soften_seg(fp(s[0]), fp(s[1]), 0.3);
            placed.push((fp(s[0]), fp(s[1])));
        }
    }
    g.stamp_disc(fp(m.spawn), 2.5);
    let st = style(&m.region);
    let mut f = Filler { m, opts, placed, g, rng: Rng::new(seed), st, rep: FillReport::default(), lamps: Vec::new(), patio: false };
    f.lots();
    f.parks();
    f.streets();
    f.rep
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_the_test_map_deterministically_and_validly() {
        let base = || {
            let mut a = sim::map::test_map();
            a.region = "na_east".into();
            a
        };
        let (mut a, mut b, mut c) = (base(), base(), base());
        let (ra, rb) = (fill(&mut a, 7), fill(&mut b, 7));
        assert_eq!(ra, rb);
        assert_eq!(a.content_hash(), b.content_hash());
        a.validate().unwrap();
        fill(&mut c, 8);
        assert_ne!(a.content_hash(), c.content_hash(), "a different seed changes the fill");
        assert!(ra.streetlights > 0 && ra.drains > 0 && ra.bins > 0);
    }
}
