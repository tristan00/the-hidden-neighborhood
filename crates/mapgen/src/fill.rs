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
    /// Lot-line fences placed where the LiDAR shows a thin fence-height line, at the measured height.
    pub measured_lot_fences: usize,
    /// Townhouse patios left open because the photo shows the common's lawn across them.
    pub open_patios: usize,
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
    /// Lots here are walled, not boarded (France, Iberia, Italy: see [`walled_at`]): a lot's boundary is a rendered
    /// masonry wall or wire mesh, never a board fence.
    pub walled: bool,
    /// Lots here are mostly bounded by clipped hedges (Denmark, southern Sweden and Norway: see [`hedged_at`]).
    pub hedged: bool,
    /// The desert Southwest (see [`desert_at`]): nearly every lot line is a block wall.
    pub desert: bool,
    /// Back and side lot lines are 6 ft board privacy fences nearly everywhere (Texas, Oklahoma: see
    /// [`privacy_fenced_at`]), so a line the LiDAR shows nothing on (under canopy, a thin old survey) is still fenced.
    pub privacy_fenced: bool,
}

/// Whether back yards at (lat, lon) are almost all behind board privacy fences: Texas and Oklahoma outside the desert.
pub fn privacy_fenced_at(lat: f64, lon: f64) -> bool {
    (25.8..37.0).contains(&lat) && (-103.0..-93.5).contains(&lon) && !desert_at(lat, lon)
}

/// Whether garden boundaries at (lat, lon) are mostly hedges: Danish and south Scandinavian villa districts. (A prior
/// for lines no survey measures; where a dense cloud covers the place, it decides.)
pub fn hedged_at(lat: f64, lon: f64) -> bool {
    let denmark = (54.5..57.9).contains(&lat) && (8.0..15.3).contains(&lon);
    let south_scandinavia = (55.3..61.0).contains(&lat) && (5.0..19.0).contains(&lon);
    denmark || south_scandinavia
}

/// Whether lots at (lat, lon) are walled rather than fenced with boards: France (not Flanders or the Rhine border),
/// Spain, Portugal and Italy.
pub fn walled_at(lat: f64, lon: f64) -> bool {
    let france = (42.3..51.1).contains(&lat) && (-4.9..7.7).contains(&lon) && !(lat > 50.5 && lon > 2.4) && !(lat > 47.6 && lon > 7.3);
    let iberia = (36.0..43.8).contains(&lat) && (-9.6..3.4).contains(&lon);
    let italy = (36.6..46.6).contains(&lat) && (6.6..18.6).contains(&lon) && !(lat > 45.8 && lon < 10.5 && lon > 8.0 && lat > 46.0);
    // The boxes are coarse: Switzerland, inside the French and Italian ones, is a country of its own.
    ((france || italy) && !crate::swiss::covers(lat, lon)) || iberia || desert_at(lat, lon)
}

/// The desert Southwest of the US (Arizona, Nevada, New Mexico, inland southern California, El Paso): back yards are
/// enclosed by 6 ft concrete-block walls almost without exception.
pub fn desert_at(lat: f64, lon: f64) -> bool {
    (31.0..37.6).contains(&lat) && (-118.0..-104.0).contains(&lon) && !(lon < -117.0 && lat < 34.3)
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
    /// Grid marks (building index + 1) of the extensions attached to the house being given a yard: its yard may run
    /// along them as along the house itself.
    own_extra: Vec<u32>,
}

/// A lot holding this many homes is a common (a condo or townhouse development), not one home's lot.
const COMMON_HOMES: usize = 3;

impl Filler<'_> {
    /// Lots are walled here (see [`walled_at`]).
    fn walled_lots(&self) -> bool {
        self.opts.walled
    }
    /// The local solid boundary: boards, or a rendered wall where lots are walled.
    fn board(&self) -> FenceMaterial {
        if self.opts.walled { FenceMaterial::Stone } else { FenceMaterial::Wood }
    }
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
                if (self.g.occ[k] != 0 && self.g.occ[k] != own && !self.own_extra.contains(&self.g.occ[k]) && !soft_ok) || (!claimed_ok && self.g.claim[k]) {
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
            _ => {}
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
        let lot_material = if self.walled_lots() {
            if self.chance(if self.opts.desert { 0.92 } else { 0.6 }) { FenceMaterial::Stone } else { FenceMaterial::ChainLink }
        } else if self.chance(self.st.chain_link) {
            FenceMaterial::ChainLink
        } else {
            FenceMaterial::Wood
        };
        let lot_h = match lot_material {
            FenceMaterial::Stone => 1.9,
            FenceMaterial::ChainLink if self.walled_lots() => 1.5,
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
            // A dense cloud (6+ returns per square metre, a point survey) sees every boundary: the line is bounded where,
            // and only where, the cloud shows something standing on it, as a hedge where that is vegetation (Bern: whole
            // lot edges drawn as hedges for a hedge along a third of them; generated fences on lines it shows open).
            if let Some(g) = self.opts.lidar.filter(|g| g.density >= 6.0 && !g.raster) {
                self.flush_run(&mut run, run_mat, lot_h);
                for (p, q, h, hedge) in covered_runs(g, pt(a2), pt(b2)) {
                    let mat = if hedge {
                        FenceMaterial::Hedge
                    } else if self.walled_lots() && h >= 1.45 {
                        FenceMaterial::Stone
                    } else if h >= 1.45 {
                        FenceMaterial::Wood
                    } else {
                        lot_material
                    };
                    self.push_fence(&[fp(p), fp(q)], mat, h.clamp(0.8, 2.4));
                    if let Some(f) = self.m.fences.last_mut() {
                        f.source = Source::Lidar;
                    }
                    self.rep.measured_lot_fences += 1;
                }
                continue;
            }
            let dir = ((b2.0 - a2.0) / len, (b2.1 - a2.1) / len);
            // A measured wall or fence running alongside this line a few metres inside the lot is the real boundary
            // (a parcel drawn past a back wall onto the verge of the street behind): no second fence out on the line.
            let walled_inside = self.m.fences.iter().filter(|f| f.material != FenceMaterial::Hedge).any(|f| {
                f.points.windows(2).any(|s| {
                    let (p, q) = (fp(s[0]), fp(s[1]));
                    let sl = ((q.0 - p.0).powi(2) + (q.1 - p.1).powi(2)).sqrt();
                    if sl < 3.0 {
                        return false;
                    }
                    let cos = (((q.0 - p.0) * dir.0 + (q.1 - p.1) * dir.1) / sl).abs();
                    let fm = ((p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0);
                    let d = dist_seg(fm, a2, b2);
                    cos > 0.95 && (0.5..9.0).contains(&d) && point_in_poly(fm, &lot) && sl >= 0.4 * len
                })
            });
            if walled_inside {
                self.flush_run(&mut run, run_mat, lot_h);
                continue;
            }
            let back = (dir.0 * fr.f.0 + dir.1 * fr.f.1).abs() < 0.5 && vof(mid) < fmin;
            let p_fence = if back { self.st.lot_fence_back } else { self.st.lot_fence_side };
            // What the cloud shows on the line: a thin line of fence-height returns is a fence (boards, at its measured
            // height), a mass as wide beside the line as on it a hedge. Where it shows nothing, a fence is rare (a
            // sparse cloud can miss chain link, but the Atlanta audit found those lines mostly open).
            let seen = self.opts.lidar.and_then(|g| lidar_line(g, pt(a2), pt(b2)));
            let p_fence = match (self.opts.lidar, seen) {
                (_, Some(_)) => 0.95,
                (Some(_), None) => p_fence * self.st.lidar_silent,
                _ => p_fence,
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
            let hedge_p = if self.opts.hedged { 0.7 } else { (self.st.hedge + 0.35 * leafy).min(0.45) };
            let mat = match seen {
                Some(l) if !l.thin || l.hedge => FenceMaterial::Hedge,
                Some(l) if self.walled_lots() => if l.height >= 1.45 { FenceMaterial::Stone } else { lot_material },
                Some(l) => if l.height >= 1.45 { FenceMaterial::Wood } else { lot_material },
                None => if self.chance(hedge_p) { FenceMaterial::Hedge } else { lot_material },
            };
            if let Some(l) = seen.filter(|l| (l.thin && mat != FenceMaterial::Hedge) || l.hedge) {
                // A measured fence (or a hedge the survey classes) stands alone at its own height.
                self.flush_run(&mut run, run_mat, lot_h);
                self.push_fence(&[a2, b2], mat, l.height.clamp(1.0, 2.4));
                if let Some(f) = self.m.fences.last_mut() {
                    f.source = Source::Lidar;
                }
                self.rep.measured_lot_fences += 1;
                continue;
            }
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
                self.flush_run(&mut run, self.board(), self.st.fence_h);
                continue;
            }
            if run.last() != Some(&a) {
                self.flush_run(&mut run, self.board(), self.st.fence_h);
                run.push(a);
            }
            run.push(b);
        }
        self.flush_run(&mut run, self.board(), self.st.fence_h);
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
        // The extensions attached to this house (see `build::mark_terraces`).
        self.own_extra = match self.m.buildings.get(own as usize - 1) {
            Some(home) => (0..self.m.buildings.len())
                .filter(|&j| j + 1 != own as usize && self.m.buildings[j].kind == BuildingKind::Other)
                .filter(|&j| crate::build::shares_wall(&self.m.buildings[j].footprint, &home.footprint, 4))
                .map(|j| j as u32 + 1)
                .collect(),
            None => Vec::new(),
        };
        // Back yard: try the preferred depth and side margin, then shrink. A home in a common gets a small patio.
        let target = if self.patio { self.range(4.0, 6.5) } else { self.range(self.st.yard_depth.0, self.st.yard_depth.1) };
        let sides: &[f64] = if kind == BuildingKind::Terrace || self.patio { &[0.0] } else { &[1.2, 0.0] };
        let mut found: Option<(f64, f64)> = None;
        'search: for &side in sides {
            let mut depth = target;
            // A yard flush with the house's sides (a terrace's strip garden) shares its side lines with the neighbours'
            // walls and gardens: test its inside, 0.75 m in from those lines; it is still laid the full width.
            let inset = if side == 0.0 { 0.75f64.min((pmax - pmin) * 0.3) } else { 0.0 };
            while depth >= 2.5 {
                let corners_in = [(pmin - side, fmin - 0.2), (pmax + side, fmin - 0.2), (pmin - side, fmin - depth), (pmax + side, fmin - depth)]
                    .iter()
                    .all(|&(u, v)| self.g.idx(fr.w(u, v)).is_some());
                if corners_in && self.rect_ok(fr, pmin - side + inset, pmax + side - inset, fmin - 0.2, fmin - depth, own, false) {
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
        // A townhouse patio where the photo shows the common's lawn running on across its outline: no patio (no
        // fence or trees invented on an HOA lawn; Livermore audit).
        if self.patio {
            if let Some(cm) = self.opts.classes {
                let (a, b, c) = (pt(fr.w(u0, v_back)), pt(fr.w(u1, v_back)), pt(fr.w(u0, v_front)));
                let lawn = (cm.share_along(a, b, 1.0, &[Px::Lawn]) + cm.share_along(a, c, 1.0, &[Px::Lawn])) / 2.0;
                if lawn >= 0.6 {
                    self.rep.open_patios += 1;
                    self.bins_for_house(fr, ext);
                    return;
                }
            }
        }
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
                    self.push_fence(s, self.board(), self.st.fence_h);
                }
            }
        } else if self.chance(self.st.hedge) {
            self.hedge_line(&boundary);
            // The hedge props are what you see; the fence record is what stops an animal (1.2 m, no top to walk on).
            self.m.fences.push(Fence::of(boundary.iter().map(|&q| pt(q)).collect(), 1.2, FenceMaterial::Hedge));
        } else {
            let h = if self.chance(0.25) { 1.2 } else { self.st.fence_h };
            let pts: Vec<Pt> = if kind == BuildingKind::Terrace { boundary[1..3].to_vec() } else { boundary };
            self.m.fences.push(Fence::of(pts.iter().map(|&q| pt(q)).collect(), if self.walled_lots() { 1.9 } else { h }, self.board()));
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
            // A parking aisle or private drive is lit, if at all, by the lot's own lights; an unlit way has none.
            if !w.service && !w.unlit {
                self.along(w, sp, first, off + 1.2, true, PropKind::Streetlamp, 12.0, 1.0);
            }
            // Drains sit in a kerb: none on a gravel or dirt way, nor on a road with no sidewalk (it drains to its verge
            // or ditch: Duesseldorf's forest lane and service tracks).
            if !w.unpaved && w.walk_m > 0.0 {
                let first = self.range(1.0, 28.0);
                self.along(w, 28.0, first, off - 0.2, true, PropKind::Drain, 0.0, 1.0);
            }
        }
        for w in roads.iter().filter(|w| w.width >= 5.0 && !self.opts.observed) {
            let first = self.range(3.0, 18.0);
            self.along(w, 17.0, first, w.width as f64 / 2.0 + 3.0, true, PropKind::Tree, 0.0, 0.55);
        }
        for w in &alleys {
            let first = self.range(3.0, 20.0);
            if !w.unlit {
                self.along(w, 45.0, first, w.width as f64 / 2.0 + 0.8, true, PropKind::Streetlamp, 12.0, 1.0);
            }
            if !w.unpaved {
                let first = self.range(2.0, 30.0);
                self.along(w, 40.0, first, 0.0, false, PropKind::Drain, 0.0, 1.0);
            }
        }
        // Paths are lit in parks and streets, not through woods or fields, nor where mapped unlit or unpaved.
        let rural = |m: &MapData, w: &Way| {
            let mid = w.points[w.points.len() / 2];
            m.areas.iter().any(|a| matches!(a.kind, AreaKind::Wood | AreaKind::Field) && sim::map::point_in_polygon(mid, &a.polygon))
        };
        let lit_paths: Vec<Way> = paths.iter().filter(|w| w.lit || (w.width >= 2.0 && !w.unlit && !w.unpaved && !rural(self.m, w))).cloned().collect();
        for w in &lit_paths {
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
        // A wood nothing observed (no photo, no elevation survey) is still a wood: trees about 8 m apart (a broadleaved
        // forest's 150-160 tops a hectare), not open ground (Duesseldorf: 2.9 ha of forest with 5 trees).
        if !self.opts.observed && self.opts.lidar.is_none() {
            let woods: Vec<Vec<Pt>> = self.m.areas.iter().filter(|a| a.kind == AreaKind::Wood).map(|a| a.polygon.iter().map(|&v| fp(v)).collect()).collect();
            for poly in woods {
                let area = poly_area(&poly);
                self.scatter(&poly, PropKind::Tree, ((area / 64.0) as usize).min(2500), 3.0);
            }
        }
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
/// What a dense enough cloud shows along a lot line.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LidarLine {
    /// A thin line (returns on the line, few 1.25 m to either side): a fence or wall, not a shrub mass.
    pub thin: bool,
    /// Median height of the fence-height returns on the line.
    pub height: f32,
    /// The survey classes most of the line's returns vegetation: a hedge (`Grids::veg_classed` surveys only).
    pub hedge: bool,
}

/// Fence-height returns (0.9-2.8 m) on at least a third of the line: what stands there. `None` where the line shows
/// nothing, or the cloud is too sparse (under 2 returns per square metre) to say.
pub(crate) fn lidar_line(g: &crate::lidar::Grids, a: Vec2, b: Vec2) -> Option<LidarLine> {
    if g.density < 2.0 || g.raster {
        return None;
    }
    let len = (b.x - a.x).hypot(b.y - a.y);
    let n = (len / 0.5).ceil().max(1.0) as usize;
    let (nx, ny) = (-(b.y - a.y) / len.max(1e-6), (b.x - a.x) / len.max(1e-6));
    let band = |h: f32| (0.9..=2.8).contains(&h);
    let (mut on, mut side, mut hs) = (0usize, 0usize, Vec::new());
    for k in 0..=n {
        let t = k as f32 / n as f32;
        let (x, y) = (a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
        // The surface at fence height, over a cell that holds returns at that height (not a terrace step or a
        // retaining wall the terrain model smooths: Bern's sloping gardens gave "hedges" with no return near them).
        let stands = |px: f32, py: f32| g.cell_of(px, py).is_some_and(|c| g.band_n[c] > 0);
        let here = [-0.25f32, 0.0, 0.25]
            .iter()
            .filter(|&&o| stands(x + nx * o, y + ny * o))
            .filter_map(|&o| g.ndsm_at(x + nx * o, y + ny * o))
            .filter(|h| band(*h))
            .fold(None, |m: Option<f32>, h| Some(m.map_or(h, |m| m.max(h))));
        if let Some(h) = here {
            on += 1;
            hs.push(h);
        }
        side += [-1.25f32, 1.25].iter().filter(|&&o| g.ndsm_at(x + nx * o, y + ny * o).is_some_and(band)).count();
    }
    let share = on as f32 / (n + 1) as f32;
    if share < 0.33 {
        return None;
    }
    hs.sort_by(|p, q| p.total_cmp(q));
    let side_share = side as f32 / (2 * (n + 1)) as f32;
    let hedge = g.veg_share_along(a, b, 0.6).is_some_and(|v| v >= 0.5);
    Some(LidarLine { thin: share > side_share, height: hs[hs.len() / 2], hedge })
}

/// The stretches of segment a-b (2 m or more, gaps under 1 m bridged) where the cloud shows something standing at
/// fence height on the line (returns 0.6-2.8 m up in the cell, the surface 0.9-2.8 m up within 0.25 m), each with its
/// median height and whether it is a hedge (vegetation by class where the survey classes it, else a wide mass).
pub(crate) fn covered_runs(g: &crate::lidar::Grids, a: Vec2, b: Vec2) -> Vec<(Vec2, Vec2, f32, bool)> {
    let len = (b.x - a.x).hypot(b.y - a.y);
    if len < 2.0 {
        return Vec::new();
    }
    let n = (len / 0.5).ceil().max(1.0) as usize;
    let (nx, ny) = (-(b.y - a.y) / len, (b.x - a.x) / len);
    let at = |t: f32| Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
    let height: Vec<Option<f32>> = (0..=n)
        .map(|k| {
            let p = at(k as f32 / n as f32);
            [-0.25f32, 0.0, 0.25]
                .iter()
                .filter_map(|&o| g.cell_of(p.x + nx * o, p.y + ny * o).filter(|&c| g.band_n[c] > 0))
                .map(|c| g.ndsm[c])
                .filter(|h| (0.9..=2.8).contains(h))
                .fold(None, |m: Option<f32>, h| Some(m.map_or(h, |m| m.max(h))))
        })
        .collect();
    let mut out = Vec::new();
    let mut k = 0;
    while k <= n {
        if height[k].is_none() {
            k += 1;
            continue;
        }
        let start = k;
        let mut end = k;
        let mut j = k + 1;
        while j <= n {
            if height[j].is_some() {
                end = j;
            } else if j - end > 2 {
                break;
            }
            j += 1;
        }
        let (t0, t1) = (start as f32 / n as f32, end as f32 / n as f32);
        if (t1 - t0) * len >= 2.0 {
            let mut hs: Vec<f32> = height[start..=end].iter().flatten().copied().collect();
            hs.sort_by(|x, y| x.total_cmp(y));
            let (p, q) = (at(t0), at(t1));
            // Vegetation by class where the survey classes it, else a mass as wide beside the line as on it.
            let hedge = match g.veg_share_along(p, q, 0.6) {
                Some(v) => v >= 0.5,
                None => lidar_line(g, p, q).is_some_and(|l| !l.thin),
            };
            out.push((p, q, hs[hs.len() / 2], hedge));
        }
        k = end + 1;
    }
    out
}

#[allow(dead_code)]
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
    let mut st = style(&m.region);
    if opts.privacy_fenced {
        st.lot_fence_back = 0.97;
        st.lot_fence_side = 0.95;
        st.lidar_silent = 0.9;
        st.chain_link = 0.06;
    }
    // A dense cloud (6+ returns per square metre) sees board fences and walls: where it shows nothing on a line,
    // there mostly is nothing, whatever the regional habit (Fresno audit: generated fences on open verges).
    if opts.lidar.is_some_and(|g| g.density >= 6.0 && !g.raster) {
        st.lidar_silent = st.lidar_silent.min(0.3);
    }
    let mut f = Filler { m, opts, placed, g, rng: Rng::new(seed), st, rep: FillReport::default(), lamps: Vec::new(), patio: false, own_extra: Vec::new() };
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

/// Take fence out where it crosses a driveway: a drive runs through its lot line (the open apron of a rear-entry garage
/// off an alley, a front drive through a front fence), so a run of at least 2 m of fence over a driveway is removed and
/// the fence is split there. Runs before the routes are added (openings refer to fences by index).
pub fn open_driveways(m: &mut MapData) -> usize {
    let n = open_driveways_only(m);
    n + cut_fences_along_walls(m)
}

/// Take fence, wall and hedge out where it passes through a building: a line drawn from lot edges or the survey
/// can cross a garage or house no source placed it against, and an animal walking its top steps inside the walls.
/// Returns how many fences were cut.
pub fn cut_fences_in_buildings(m: &mut MapData) -> usize {
    let boxes: Vec<(Vec2, Vec2)> = m.buildings.iter().map(|b| sim::map::bbox(&b.footprint)).collect();
    let fps: Vec<Vec<Vec2>> = m.buildings.iter().map(|b| b.footprint.clone()).collect();
    let within = move |p: Vec2| {
        boxes.iter().zip(&fps).any(|((lo, hi), fp)| {
            p.x >= lo.x - 0.1 && p.y >= lo.y - 0.1 && p.x <= hi.x + 0.1 && p.y <= hi.y + 0.1
                && (sim::map::point_in_polygon(p, fp) || sim::map::dist_to_boundary(fp, p) < 0.08)
        })
    };
    cut_fences_where(m, &within, 1, true)
}

/// Take fence and hedge out where it runs within 0.6 m of a building's wall (outside it) for 2 m or more: a garage or
/// house on the lot line is the boundary there, and a fence or hedge 20 cm in front of it only makes a slot an animal
/// drops into and cannot leave. Returns how many fences were cut.
pub fn cut_fences_along_walls(m: &mut MapData) -> usize {
    let boxes: Vec<(Vec2, Vec2)> = m.buildings.iter().map(|b| sim::map::bbox(&b.footprint)).collect();
    let fps: Vec<Vec<Vec2>> = m.buildings.iter().map(|b| b.footprint.clone()).collect();
    let hugs = move |p: Vec2| {
        boxes.iter().zip(&fps).any(|((lo, hi), fp)| {
            p.x >= lo.x - 0.6 && p.x <= hi.x + 0.6 && p.y >= lo.y - 0.6 && p.y <= hi.y + 0.6 && sim::map::dist_to_boundary(fp, p) < 0.6
        })
    };
    cut_fences_where(m, &hugs, 10, true)
}

fn open_driveways_only(m: &mut MapData) -> usize {
    use sim::map::{bbox as obbox, point_in_polygon};
    let drives: Vec<(Vec2, Vec2, Vec<Vec2>)> = m
        .yard_objects
        .iter()
        .filter(|y| y.kind == YardKind::Driveway)
        .map(|y| {
            let (lo, hi) = obbox(&y.outline);
            (lo, hi, y.outline.clone())
        })
        .collect();
    // A drive photographed from above stops at about the lot line the fence stands on: within 0.8 m of it counts.
    const NEAR: f32 = 0.8;
    let on_drive = |p: Vec2| {
        drives.iter().any(|(lo, hi, o)| {
            p.x >= lo.x - NEAR && p.x <= hi.x + NEAR && p.y >= lo.y - NEAR && p.y <= hi.y + NEAR && (point_in_polygon(p, o) || sim::map::dist_to_boundary(o, p) < NEAR)
        })
    };
    if drives.is_empty() {
        return 0;
    }
    cut_fences_where(m, &on_drive, 10, false)
}

/// Split every fence (hedges too when `hedges`) where `cut` holds along it for at least `min_samples` samples of
/// 0.2 m, removing those stretches. Returns how many fences were cut.
fn cut_fences_where(m: &mut MapData, cut: &dyn Fn(Vec2) -> bool, min_samples: usize, hedges: bool) -> usize {
    let on_drive = cut;
    let mut out: Vec<Fence> = Vec::with_capacity(m.fences.len());
    let mut opened = 0;
    for f in &m.fences {
        if f.material == FenceMaterial::Hedge && !hedges {
            out.push(f.clone());
            continue;
        }
        // Sample the polyline every 0.2 m: (point, on a drive).
        let mut samples: Vec<(Vec2, bool)> = Vec::new();
        for (k, s) in f.points.windows(2).enumerate() {
            let len = (s[1].x - s[0].x).hypot(s[1].y - s[0].y);
            let n = (len / 0.2).ceil().max(1.0) as usize;
            for j in 0..=n {
                if j == 0 && k > 0 {
                    continue;
                }
                let t = j as f32 / n as f32;
                let p = Vec2::new(s[0].x + (s[1].x - s[0].x) * t, s[0].y + (s[1].y - s[0].y) * t);
                samples.push((p, on_drive(p)));
            }
        }
        // Runs on a drive shorter than 2 m (10 samples) stay fence.
        let mut i = 0;
        while i < samples.len() {
            if samples[i].1 {
                let j = (i..samples.len()).find(|&j| !samples[j].1).unwrap_or(samples.len());
                if j - i < min_samples {
                    for s in &mut samples[i..j] {
                        s.1 = false;
                    }
                }
                i = j;
            } else {
                i += 1;
            }
        }
        if !samples.iter().any(|s| s.1) {
            out.push(f.clone());
            continue;
        }
        opened += 1;
        let mut piece: Vec<Vec2> = Vec::new();
        let flush = |piece: &mut Vec<Vec2>, out: &mut Vec<Fence>| {
            let len: f32 = piece.windows(2).map(|w| (w[1].x - w[0].x).hypot(w[1].y - w[0].y)).sum();
            if piece.len() >= 2 && len >= 0.6 {
                let mut g = f.clone();
                // Keep the corners only: drop the samples that lie on a straight run.
                let mut pts = vec![piece[0]];
                for w in piece.windows(3) {
                    let (a, b, c) = (w[0], w[1], w[2]);
                    let cross = (b.x - a.x) * (c.y - b.y) - (b.y - a.y) * (c.x - b.x);
                    if cross.abs() > 1e-3 {
                        pts.push(b);
                    }
                }
                pts.push(*piece.last().unwrap());
                g.points = pts;
                out.push(g);
            }
            piece.clear();
        };
        for &(p, drive) in &samples {
            if drive {
                flush(&mut piece, &mut out);
            } else {
                piece.push(p);
            }
        }
        flush(&mut piece, &mut out);
    }
    m.fences = out;
    if opened > 0 && hedges {
        // The drawn hedge is its sections (props): those where the hedge was cut go with it.
        let hedge_runs: Vec<Vec<Vec2>> = m.fences.iter().filter(|f| f.material == FenceMaterial::Hedge).map(|f| f.points.clone()).collect();
        m.props.retain(|p| {
            p.kind != PropKind::Hedge
                || (!cut(p.pos) && hedge_runs.iter().any(|r| r.windows(2).any(|s| sim::map::dist_seg(p.pos, s[0], s[1]) < 1.2)))
        });
    }
    opened
}

#[cfg(test)]
mod driveway_tests {
    use super::*;

    #[test]
    fn a_fence_across_a_driveway_is_opened_and_a_short_overlap_is_not() {
        let mut m = sim::map::test_map();
        m.fences = vec![Fence::of(vec![Vec2::new(10.0, 20.0), Vec2::new(30.0, 20.0)], 1.8, FenceMaterial::Wood)];
        let rect = |x0: f32, x1: f32| vec![Vec2::new(x0, 15.0), Vec2::new(x1, 15.0), Vec2::new(x1, 25.0), Vec2::new(x0, 25.0)];
        m.yard_objects = vec![
            YardObject { kind: YardKind::Driveway, outline: rect(17.0, 22.0), height_m: 0.02, source: Source::Aerial },
            YardObject { kind: YardKind::Driveway, outline: rect(26.6, 26.8), height_m: 0.02, source: Source::Aerial },
        ];
        assert_eq!(open_driveways(&mut m), 1);
        assert_eq!(m.fences.len(), 2, "split in two at the 5 m drive");
        let (a, b) = (&m.fences[0], &m.fences[1]);
        assert!(a.points.last().unwrap().x <= 16.3 && b.points[0].x >= 22.7, "{:?} {:?}", a.points, b.points);
        assert!((b.points.last().unwrap().x - 30.0).abs() < 1e-3, "a 1 m drive (under 2 m of fence with the margin) stays fenced");
        assert!(a.points.len() == 2 && b.points.len() == 2, "straight pieces keep only their ends");
    }
}

/// Drop a fence or wall that runs along inside a hedge (within 0.6 m of it over its whole length): the same boundary
/// measured twice (LiDAR reports a clipped hedge's line as a thin fence too), and a fence buried in a hedge is a wall
/// nothing can reach. Runs before the routes are added. Returns how many were dropped.
pub fn drop_fences_in_hedges(m: &mut MapData) -> usize {
    let hedges: Vec<(Vec2, Vec2)> = m.fences.iter().filter(|f| f.material == FenceMaterial::Hedge).flat_map(|f| f.points.windows(2).map(|w| (w[0], w[1])).collect::<Vec<_>>()).collect();
    if hedges.is_empty() {
        return 0;
    }
    let near_hedge = |p: Vec2| hedges.iter().any(|(a, b)| sim::map::dist_seg(p, *a, *b) < 0.6);
    let before = m.fences.len();
    m.fences.retain(|f| {
        if f.material == FenceMaterial::Hedge {
            return true;
        }
        let mut all = true;
        for w in f.points.windows(2) {
            let len = (w[1].x - w[0].x).hypot(w[1].y - w[0].y);
            let k = (len / 0.5).ceil().max(1.0) as usize;
            for j in 0..=k {
                let t = j as f32 / k as f32;
                if !near_hedge(Vec2::new(w[0].x + (w[1].x - w[0].x) * t, w[0].y + (w[1].y - w[0].y) * t)) {
                    all = false;
                }
            }
        }
        !all
    });
    before - m.fences.len()
}
