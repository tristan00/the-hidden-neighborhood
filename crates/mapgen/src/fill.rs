//! Deterministic procedural fill for what the area's description does not show.
//!
//! [`fill_with`] adds, from a seed: back yards with their fences or hedges, sheds, decks,
//! garages, ponds, compost heaps, trees, bins and dumpsters in the local style, street drains,
//! streetlights and street trees, plus park trees, benches and ponds. Everything is placed on
//! free ground (never inside a building, water, road or footpath). Nothing described is moved; fences
//! (described or generated) are cut where they cross a driveway or a building. The same map and seed
//! always give the same result (one PCG stream, stable iteration order, no hash maps).
//!
//! A house's yard is its lot (`MapData::lots`, surveyed or estimated by the describer), and generated
//! fences stand on its back and side lot lines (never on one a described barrier already fences, never
//! twice on a line two lots share), decided once per lot so its back and sides are one run. Each back yard gets
//! what is usual in the region ([`yard_model`]) for its size, kind by kind, unless the photo or cloud shows that
//! kind on that lot; trees only where no survey saw the yard. Street and park trees only where no photo covered the
//! map ([`FillOptions::observed`]).

use sim::core::rng::Rng;
use sim::map::{Area, AreaKind, Building, BuildingKind, Fence, FenceMaterial, MapData, Prop, PropKind, Source, Vec2, Way, YardKind, YardObject};

/// Seed used by the loaders when the caller does not pick one.
pub const DEFAULT_SEED: u64 = 0x5EED_0001;

type Pt = (f64, f64);
const BLOCK: u32 = u32::MAX;
/// Ground a yard may take but nothing else may be put on: what the data already placed in yards (photo or LiDAR
/// objects, trees, fences). A yard round them is right; a shed on them is not.
const SOFT: u32 = u32::MAX - 1;

/// What the fill knows about the data it fills round.
#[derive(Default)]
pub struct FillOptions<'a> {
    /// An aerial photo covered the map: its trees, pools, sheds, decks and paving are already placed. A lot it (or a
    /// cloud) shows something on is a seen yard (no generated trees, no second of a kind it shows); streets and parks
    /// get no generated trees.
    pub observed: bool,
    /// What the area measured along each lot's lines: a lot line gets a fence where something stands on it, rarely
    /// where the survey saw nothing, and is told hedge or fence by the tree cover over it.
    pub evidence: Option<&'a crate::import::Evidence>,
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
pub fn walled_at(lat: f64, lon: f64, country: Option<&str>) -> bool {
    let france = (42.3..51.1).contains(&lat) && (-4.9..7.7).contains(&lon) && !(lat > 50.5 && lon > 2.4) && !(lat > 47.6 && lon > 7.3);
    let iberia = (36.0..43.8).contains(&lat) && (-9.6..3.4).contains(&lon);
    let italy = (36.6..46.6).contains(&lat) && (6.6..18.6).contains(&lon) && !(lat > 45.8 && lon < 10.5 && lon > 8.0 && lat > 46.0);
    // The boxes are coarse: Switzerland, inside the French and Italian ones, is a country of its own.
    ((france || italy) && country != Some("CH")) || iberia || desert_at(lat, lon)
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

/// The lot-line fence odds `fill` uses in `region`: (back line, side line, share kept where a cloud shows nothing),
/// after the privacy-fence and dense-cloud adjustments. For `audit`.
pub fn lot_fence_odds(region: &str, privacy_fenced: bool, dense: bool) -> (f64, f64, f64) {
    let mut st = style(region);
    if privacy_fenced {
        st.lot_fence_back = 0.97;
        st.lot_fence_side = 0.95;
        st.lidar_silent = 0.9;
    }
    if dense {
        st.lidar_silent = st.lidar_silent.min(0.3);
    }
    (st.lot_fence_back, st.lot_fence_side, st.lidar_silent)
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

/// What a back yard usually holds, by region: the chance of each kind of thing in a lived-in home's back yard with
/// room for it. The fill places the fixed parts (paving, shed, beds, compost, woodpile, greenhouse) on each lot where
/// the photo of that lot shows none; phase 2 (`gamify`) adds what belongs to the household (garden furniture, a
/// barbecue, a washing line, pots, a play set or trampoline where there are children, a kennel and bowls where there
/// is a dog). The rates are estimates of the regional habit (no survey counts all of these): priors, not counts.
#[derive(Clone, Copy, Debug)]
pub struct YardModel {
    /// A patio or deck against the back wall.
    pub patio: f64,
    pub shed: f64,
    /// One or two planted beds along the fences.
    pub beds: f64,
    pub raised: f64,
    pub compost: f64,
    pub woodpile: f64,
    pub greenhouse: f64,
    /// A garden table with chairs (counted as two things).
    pub furniture: f64,
    pub bbq: f64,
    /// A rotary or line washing line.
    pub washing: f64,
    /// Plant pots on the patio (mean number).
    pub pots: f64,
    /// Where there are children under 12: a play set; a trampoline.
    pub play: f64,
    pub trampoline: f64,
    /// Where there is a dog: a kennel outside.
    pub kennel: f64,
}

pub fn yard_model(region: &str) -> YardModel {
    match region {
        "na_east" | "na_west" => YardModel { patio: 0.85, shed: 0.5, beds: 0.6, raised: 0.15, compost: 0.2, woodpile: 0.1, greenhouse: 0.03, furniture: 0.7, bbq: 0.7, washing: 0.08, pots: 2.0, play: 0.45, trampoline: 0.3, kennel: 0.25 },
        "uk_ireland" => YardModel { patio: 0.85, shed: 0.6, beds: 0.75, raised: 0.15, compost: 0.35, woodpile: 0.05, greenhouse: 0.12, furniture: 0.65, bbq: 0.45, washing: 0.6, pots: 3.0, play: 0.4, trampoline: 0.3, kennel: 0.08 },
        "au_east" | "au_south" | "nz" => YardModel { patio: 0.85, shed: 0.65, beds: 0.6, raised: 0.2, compost: 0.3, woodpile: 0.05, greenhouse: 0.03, furniture: 0.7, bbq: 0.75, washing: 0.7, pots: 2.0, play: 0.45, trampoline: 0.4, kennel: 0.3 },
        // The Continent: a terrace by the back door, beds, a garden house on bigger lots.
        _ => YardModel { patio: 0.85, shed: 0.4, beds: 0.7, raised: 0.2, compost: 0.4, woodpile: 0.08, greenhouse: 0.05, furniture: 0.75, bbq: 0.45, washing: 0.45, pots: 3.0, play: 0.4, trampoline: 0.35, kennel: 0.1 },
    }
}

/// Room each kind needs, square metres of open back yard.
pub const ROOM_SHED_M2: f32 = 30.0;
pub const ROOM_WASHING_M2: f32 = 20.0;
pub const ROOM_PLAY_M2: f32 = 45.0;

/// The number of things the yard model expects in a back yard of `back_m2` open square metres for a household with
/// no children and no dog (what `mapgen audit` holds each back yard to): paving, shed, beds, compost, woodpile,
/// greenhouse, table and chairs, barbecue, washing line and pots, each where it has room.
pub fn yard_prior(region: &str, back_m2: f32) -> f32 {
    let y = yard_model(region);
    if back_m2 < 6.0 {
        return 0.0;
    }
    let mut n = y.patio + y.beds + y.raised + y.compost + y.furniture * 2.0 + y.bbq + y.pots.min(2.0);
    if back_m2 >= ROOM_SHED_M2 {
        n += y.shed + y.woodpile + y.greenhouse;
    }
    if back_m2 >= ROOM_WASHING_M2 {
        n += y.washing;
    }
    n as f32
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

fn centroid_of(p: &[Vec2]) -> Vec2 {
    let k = p.len().max(1) as f32;
    Vec2::new(p.iter().map(|q| q.x).sum::<f32>() / k, p.iter().map(|q| q.y).sum::<f32>() / k)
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
        }
        self.m.fences.push(Fence::of(pts.iter().map(|&q| pt(q)).collect(), h, material));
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
    fn house_on_lot(&mut self, li: usize, outline: Vec<Vec2>, fr: &Frame, ext: Extent) {
        let lot: Vec<Pt> = outline.iter().map(|&v| fp(v)).collect();
        let n = lot.len();
        self.g.claim_poly(&lot);
        self.m.areas.push(Area { kind: AreaKind::Yard, polygon: outline });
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
        // The lines this lot may fence: back and side lines behind the front of the house, off the road, not fenced
        // already (a shared line is fenced once, by whichever lot comes first).
        let lines: Vec<Option<(Pt, Pt, f64)>> = (0..n)
            .map(|i| {
                let (a, b) = (lot[i], lot[(i + 1) % n]);
                let (va, vb) = (vof(a), vof(b));
                if va > fmax && vb > fmax {
                    return None;
                }
                let lerp = |t: f64| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
                let a2 = if va > fmax { lerp((va - fmax) / (va - vb)) } else { a };
                let b2 = if vb > fmax { lerp((va - fmax) / (va - vb)) } else { b };
                let len = ((b2.0 - a2.0).powi(2) + (b2.1 - a2.1).powi(2)).sqrt();
                let mid = ((a2.0 + b2.0) / 2.0, (a2.1 + b2.1) / 2.0);
                (len >= 1.5 && !self.by_road(mid) && !self.fenced_already(a2, b2)).then_some((a2, b2, len))
            })
            .collect();
        // Decided once for the whole lot, so that its back and sides are one run of one kind: whether the back garden
        // is enclosed, and whether by a hedge. A survey that measured a fence on one of its lines says it is enclosed;
        // one that saw nothing on any keeps only its `lidar_silent` share of the regional odds.
        let surveyed = self.opts.evidence.filter(|e| e.elevation);
        let any_seen = surveyed.is_some_and(|e| lines.iter().flatten().any(|&(a2, b2, _)| e.seen(li, pt(a2), pt(b2)).is_some()));
        let p_lot = match (surveyed, any_seen) {
            (_, true) => 0.95,
            (Some(_), false) => self.st.lot_fence_back * self.st.lidar_silent,
            _ => self.st.lot_fence_back,
        };
        let enclosed = self.chance(p_lot);
        let leafy_lot = {
            let (mut w, mut c) = (0.0, 0.0);
            for &(a2, b2, len) in lines.iter().flatten() {
                w += len;
                c += len * self.opts.evidence.map_or(0.0, |e| e.canopy(li, pt(a2), pt(b2)) as f64);
            }
            if w > 0.0 { c / w } else { 0.0 }
        };
        let hedge_p = if self.opts.hedged { 0.7 } else { (self.st.hedge + 0.35 * leafy_lot).min(0.45) };
        let lot_hedge = self.chance(hedge_p);
        let mut run: Vec<Pt> = Vec::new();
        let mut run_mat = lot_material;
        for line in lines.iter() {
            let Some((a2, b2, len)) = *line else {
                self.flush_run(&mut run, run_mat, lot_h);
                continue;
            };
            // A dense cloud (6+ returns per square metre, a point survey) sees every boundary: the line is bounded where,
            // and only where, the cloud shows something standing on it, as a hedge where that is vegetation (Bern: whole
            // lot edges drawn as hedges for a hedge along a third of them; generated fences on lines it shows open). Its
            // dropouts are closed: runs less than 1.2 m apart are one run, and a run that stops within 0.8 m of the
            // end of the line goes on to it (where the next line meets it).
            if let Some(ev) = self.opts.evidence.filter(|e| e.dense) {
                self.flush_run(&mut run, run_mat, lot_h);
                for (p, q, h, hedge) in merge_runs(ev.runs(li, pt(a2), pt(b2)), pt(a2), pt(b2)) {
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
            // What the cloud shows on the line: a thin line of fence-height returns is a fence (boards, at its measured
            // height), a mass as wide beside the line as on it a hedge.
            let seen = surveyed.and_then(|e| e.seen(li, pt(a2), pt(b2)));
            if let Some((h, hedge)) = seen {
                // A measured fence or hedge stands alone at its own height.
                let mat = match (hedge, self.walled_lots()) {
                    (true, _) => FenceMaterial::Hedge,
                    (false, true) => if h >= 1.45 { FenceMaterial::Stone } else { lot_material },
                    (false, false) => if h >= 1.45 { FenceMaterial::Wood } else { lot_material },
                };
                self.flush_run(&mut run, run_mat, lot_h);
                self.push_fence(&[a2, b2], mat, h.clamp(1.0, 2.4));
                if let Some(f) = self.m.fences.last_mut() {
                    f.source = Source::Lidar;
                }
                continue;
            }
            if !enclosed {
                self.flush_run(&mut run, run_mat, lot_h);
                continue;
            }
            // A line deep under trees is a woodland edge: mostly nobody fences it (the one gap such a run may have).
            let leafy = self.opts.evidence.map_or(0.0, |e| e.canopy(li, pt(a2), pt(b2)) as f64);
            if leafy > 0.65 && self.chance(self.st.woodland_gap) {
                self.flush_run(&mut run, run_mat, lot_h);
                continue;
            }
            let mat = if lot_hedge { FenceMaterial::Hedge } else { lot_material };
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
        // What the survey shows on this lot. Where it shows anything at all, the photo saw this yard: its trees are all
        // there (crowns are what a photo and a cloud see best), and a kind it shows is not added again. Where it shows
        // nothing, the yard was not seen (under shade, a photo older than the house, a detector that missed it): it
        // gets the regional yard like any unsurveyed one.
        let lot_v: Vec<Vec2> = lot.iter().map(|&q| pt(q)).collect();
        let in_lot = |p: Vec2| sim::map::point_in_polygon(p, &lot_v);
        let shown_kinds: Vec<YardKind> = self.m.yard_objects.iter().filter(|y| y.source != Source::Generated && in_lot(centroid_of(&y.outline))).map(|y| y.kind).collect();
        let shown = |k: &[YardKind]| shown_kinds.iter().any(|s| k.contains(s));
        let trees_here = self.m.props.iter().any(|p| p.kind == PropKind::Tree && in_lot(p.pos));
        let seen_lot = (self.opts.observed || self.opts.evidence.is_some_and(|e| e.elevation))
            && (trees_here || !shown_kinds.is_empty());
        let shed_here = self.m.buildings.iter().any(|b| matches!(b.kind, BuildingKind::Shed | BuildingKind::Garage) && in_lot(centroid_of(&b.footprint)));
        let back_m2 = {
            let mut n = 0;
            let (x0, x1, y0, y1) = bbox(&lot);
            let mut y = y0.floor();
            while y <= y1 {
                let mut x = x0.floor();
                while x <= x1 {
                    let q = (x + 0.5, y + 0.5);
                    let v = (q.0 - fr.c.0) * fr.f.0 + (q.1 - fr.c.1) * fr.f.1;
                    if v < fmin && point_in_poly(q, &lot) && self.g.free(q) {
                        n += 1;
                    }
                    x += 1.0;
                }
                y += 1.0;
            }
            n as f32
        };
        let model = yard_model(&self.m.region);
        let mid = (pmin + pmax) / 2.0;
        let yard_obj = |f: &mut Self, kind: YardKind, poly: Vec<Pt>, block: bool| {
            if block {
                f.g.stamp_poly(&poly, BLOCK);
            } else {
                f.g.soften_poly(&poly);
            }
            f.m.yard_objects.push(YardObject { kind, outline: poly.iter().map(|&q| pt(q)).collect(), height_m: kind.default_height_m(), source: Source::Generated });
        };
        // Paving or a deck against the back wall.
        if !shown(&[YardKind::Patio, YardKind::Deck, YardKind::Pool]) && pmax - pmin >= 3.0 && self.chance(model.patio) {
            let half = ((pmax - pmin) * 0.5 - 0.3).min(2.8);
            let depth = if back_m2 > 60.0 { 3.2 } else { 2.4 };
            if self.rect_ok(fr, mid - half, mid + half, fmin - 0.15, fmin - 0.15 - depth, 0, true) {
                let deck = matches!(self.m.region.as_str(), "na_east" | "na_west" | "au_east" | "au_south") && self.chance(0.45);
                yard_obj(self, if deck { YardKind::Deck } else { YardKind::Patio }, fr.rect(mid - half, mid + half, fmin - 0.15, fmin - 0.15 - depth), false);
            }
        }
        // A garden shed in a back corner, by a lot line.
        if !shed_here && back_m2 >= ROOM_SHED_M2 && self.chance(model.shed) {
            if let Some(q) = self.point_in_lot(&lot, fr, fmin - 4.0, |f, q| f.g.free(q) && near_line(&lot, q, 3.0)) {
                let d = (q.0 - fr.c.0, q.1 - fr.c.1);
                let (u, v) = (d.0 * fr.p.0 + d.1 * fr.p.1, d.0 * fr.f.0 + d.1 * fr.f.1);
                self.outbuilding(fr, BuildingKind::Shed, u, v, 2.4, 2.8, 2.4);
            }
        }
        // Planted beds along a lot line, a raised bed, a greenhouse.
        if !shown(&[YardKind::GardenBed]) && self.chance(model.beds) {
            for _ in 0..1 + self.chance(0.4) as usize {
                if let Some(q) = self.point_in_lot(&lot, fr, fmin - 2.5, |f, q| f.g.free(q) && near_line(&lot, q, 1.6)) {
                    let d = (q.0 - fr.c.0, q.1 - fr.c.1);
                    let (u, v) = (d.0 * fr.p.0 + d.1 * fr.p.1, d.0 * fr.f.0 + d.1 * fr.f.1);
                    let along_p = (u - pmin).abs().min((u - pmax).abs()) > (v - fmin).abs();
                    let (du, dv) = if along_p { (1.8, 0.5) } else { (0.5, 1.8) };
                    if self.rect_ok(fr, u - du, u + du, v - dv, v + dv, 0, true) {
                        yard_obj(self, YardKind::GardenBed, fr.rect(u - du, u + du, v - dv, v + dv), true);
                    }
                }
            }
        }
        if !shown(&[YardKind::RaisedBed]) && back_m2 >= 20.0 && self.chance(model.raised) {
            if let Some(q) = self.point_in_lot(&lot, fr, fmin - 3.0, |f, q| f.g.free(q)) {
                let d = (q.0 - fr.c.0, q.1 - fr.c.1);
                let (u, v) = (d.0 * fr.p.0 + d.1 * fr.p.1, d.0 * fr.f.0 + d.1 * fr.f.1);
                if self.rect_ok(fr, u - 1.3, u + 1.3, v - 0.7, v + 0.7, 0, true) {
                    yard_obj(self, YardKind::RaisedBed, fr.rect(u - 1.2, u + 1.2, v - 0.6, v + 0.6), true);
                }
            }
        }
        if !shown(&[YardKind::Greenhouse]) && back_m2 >= ROOM_SHED_M2 && self.chance(model.greenhouse) {
            if let Some(q) = self.point_in_lot(&lot, fr, fmin - 4.0, |f, q| f.g.free(q) && near_line(&lot, q, 2.5)) {
                let d = (q.0 - fr.c.0, q.1 - fr.c.1);
                let (u, v) = (d.0 * fr.p.0 + d.1 * fr.p.1, d.0 * fr.f.0 + d.1 * fr.f.1);
                if self.rect_ok(fr, u - 1.4, u + 1.4, v - 1.1, v + 1.1, 0, true) {
                    yard_obj(self, YardKind::Greenhouse, fr.rect(u - 1.2, u + 1.2, v - 0.9, v + 0.9), true);
                }
            }
        }
        // Trees where no survey saw this yard.
        if !seen_lot {
            for _ in 0..2 {
                if self.chance(0.6) {
                    if let Some(q) = self.point_in_lot(&lot, fr, behind, |f, q| f.g.free(q)) {
                        self.add_prop(PropKind::Tree, q, 1.5);
                    }
                }
            }
        }
        if self.chance(model.compost.max(self.st.compost)) {
            if let Some(q) = self.point_in_lot(&lot, fr, fmin - 3.0, |f, q| f.g.free(q) && near_line(&lot, q, 1.5)) {
                self.add_prop(PropKind::Compost, q, 0.8);
            }
        }
        if !shown(&[YardKind::Woodpile]) && self.chance(model.woodpile.max(self.st.woodpile)) {
            if let Some(q) = self.point_in_lot(&lot, fr, fmin - 3.0, |f, q| f.g.free(q) && near_line(&lot, q, 1.2)) {
                let d = (q.0 - fr.c.0, q.1 - fr.c.1);
                let (u, v) = (d.0 * fr.p.0 + d.1 * fr.p.1, d.0 * fr.f.0 + d.1 * fr.f.1);
                if self.rect_ok(fr, u - 1.0, u + 1.0, v - 0.35, v + 0.35, 0, true) {
                    yard_obj(self, YardKind::Woodpile, fr.rect(u - 1.0, u + 1.0, v - 0.35, v + 0.35), true);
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
        } else {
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
        // A lot with two homes on it (a pair of semis on one parcel, a house and a cottage): each has its own part.
        let two_homes: Vec<bool> = (0..self.m.lots.len())
            .map(|li| {
                !common[li]
                    && self.m.lots[li].residential
                    && self.m.buildings.iter().filter(|b| crate::gamify::homes::is_home(b) && b.kind != BuildingKind::Apartments && sim::map::point_in_polygon(centroid_of(&b.footprint), &self.m.lots[li].outline)).count() == 2
            })
            .collect();
        let share = |m: &MapData, li: usize, bi: usize| if two_homes[li] && crate::gamify::homes::is_home(&m.buildings[bi]) { crate::gamify::homes::home_share(m, li, bi) } else { m.lots[li].outline.clone() };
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
                let outline = share(self.m, li, bi);
                self.house_on_lot(li, outline, &fr, e);
                continue;
            }
            // A second home-like building on a real lot (a garage tagged `yes`, a back cottage) gets no yard of its own,
            // unless it is the second of two homes there: then its own part of the lot, as the first has.
            if !self.m.lots.is_empty() && matches!(kind, BuildingKind::House | BuildingKind::Terrace) {
                let f = &self.m.buildings[bi].footprint;
                let k = f.len() as f64;
                let c = (f.iter().map(|q| q.x as f64).sum::<f64>() / k, f.iter().map(|q| q.y as f64).sum::<f64>() / k);
                let lot_of = self.m.lots.iter().position(|l| l.residential && point_in_poly(c, &l.outline.iter().map(|&v| fp(v)).collect::<Vec<_>>()));
                match lot_of {
                    Some(li) if common[li] => self.patio = true,
                    Some(li) if two_homes[li] && crate::gamify::homes::is_home(&self.m.buildings[bi]) => {
                        let foot: Vec<Pt> = self.m.buildings[bi].footprint.iter().map(|&v| fp(v)).collect();
                        let fr = self.frame_for(c, &foot);
                        let mut e: Extent = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
                        for q in &foot {
                            let d = (q.0 - c.0, q.1 - c.1);
                            let (u, v) = (d.0 * fr.p.0 + d.1 * fr.p.1, d.0 * fr.f.0 + d.1 * fr.f.1);
                            e = (e.0.min(u), e.1.max(u), e.2.min(v), e.3.max(v));
                        }
                        let outline = share(self.m, li, bi);
                        self.house_on_lot(li, outline, &fr, e);
                        continue;
                    }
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
                .filter(|&j| shares_wall(&self.m.buildings[j].footprint, &home.footprint, 4))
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
            self.bins_for_house(fr, ext);
            return;
        };
        let (u0, u1) = (pmin - side, pmax + side);
        let (v_front, v_back) = (fmin, fmin - depth);
        let yard = fr.rect(u0, u1, v_front, v_back);
        self.g.claim_poly(&yard);
        self.m.areas.push(Area { kind: AreaKind::Yard, polygon: yard.iter().map(|&q| pt(q)).collect() });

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
        if !self.opts.observed && !self.opts.evidence.is_some_and(|e| e.elevation) {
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
                }
            }
        }
    }
}

/// A line's measured runs (start, end, height, hedge) in order along a-b, with the cloud's dropouts closed: runs of a
/// kind less than 1.2 m apart become one, and a run within 0.8 m of the line's end is carried to it.
fn merge_runs(mut runs: Vec<(Vec2, Vec2, f32, bool)>, a: Vec2, b: Vec2) -> Vec<(Vec2, Vec2, f32, bool)> {
    let len = (b.x - a.x).hypot(b.y - a.y).max(1e-6);
    let t = |p: Vec2| ((p.x - a.x) * (b.x - a.x) + (p.y - a.y) * (b.y - a.y)) / (len * len);
    let at = |s: f32| Vec2::new(a.x + (b.x - a.x) * s, a.y + (b.y - a.y) * s);
    // Each run as (t0, t1, height, hedge), t along a-b.
    let mut v: Vec<(f32, f32, f32, bool)> = runs
        .drain(..)
        .map(|(p, q, h, hedge)| {
            let (tp, tq) = (t(p), t(q));
            (tp.min(tq), tp.max(tq), h, hedge)
        })
        .collect();
    v.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut out: Vec<(f32, f32, f32, bool)> = Vec::new();
    for r in v {
        match out.last_mut() {
            Some(last) if last.3 == r.3 && (r.0 - last.1) * len < 1.2 => {
                last.1 = last.1.max(r.1);
                last.2 = last.2.max(r.2);
            }
            _ => out.push(r),
        }
    }
    let gap_end = 0.8 / len;
    if let Some(first) = out.first_mut() {
        if first.0 < gap_end {
            first.0 = 0.0;
        }
    }
    if let Some(last) = out.last_mut() {
        if last.1 > 1.0 - gap_end {
            last.1 = 1.0;
        }
    }
    out.into_iter().map(|(t0, t1, h, hedge)| (at(t0), at(t1), h, hedge)).collect()
}

pub fn fill_with(m: &mut MapData, seed: u64, opts: &FillOptions) {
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
    if opts.evidence.is_some_and(|e| e.dense) {
        st.lidar_silent = st.lidar_silent.min(0.3);
    }
    let mut f = Filler { m, opts, placed, g, rng: Rng::new(seed), st, lamps: Vec::new(), patio: false, own_extra: Vec::new() };
    f.lots();
    f.parks();
    f.streets();
}

/// Take fence out where it crosses a driveway: a drive runs through its lot line (the open apron of a rear-entry garage
/// off an alley, a front drive through a front fence), so a run of at least 2 m of fence across a driveway (or within
/// 0.8 m of its end) is removed and the fence is split there. A fence alongside a drive (a side line, or one lying
/// on the drive's edge) stays. Runs before the routes are added (openings refer to fences by index).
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

/// Take fence, wall and hedge out where it stands on a carriageway or an alley (a lot line or measured line drawn
/// across a street): nothing fences a street, and a car's route along it would cross the line. A line that crosses
/// is cut to the kerb and 0.4 m past it; one running along the kerb is a front boundary and stays. Returns how many
/// fences were cut.
pub fn cut_fences_on_carriageways(m: &mut MapData) -> usize {
    let segs: Vec<(Vec2, Vec2, f32)> = m
        .roads
        .iter()
        .chain(m.alleys.iter())
        .flat_map(|w| w.points.windows(2).map(move |s| (s[0], s[1], w.width * 0.5 + 0.4)).collect::<Vec<_>>())
        .collect();
    // On the carriageway (to its kerb) and across it: a fence along the kerb is a front boundary and stays.
    let on = move |p: Vec2, dir: Vec2| {
        segs.iter().any(|&(a, b, r)| {
            if !(p.x >= a.x.min(b.x) - r && p.x <= a.x.max(b.x) + r && p.y >= a.y.min(b.y) - r && p.y <= a.y.max(b.y) + r) {
                return false;
            }
            let d = sim::map::dist_seg(p, a, b);
            let l = (b.x - a.x).hypot(b.y - a.y).max(1e-6);
            let along = ((dir.x * (b.x - a.x) + dir.y * (b.y - a.y)) / l).abs();
            d <= r - 0.7 || (d <= r && along < 0.8)
        })
    };
    cut_fences_where_dir(m, &on, 1, true)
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
    // Each drive with its box and its long axis.
    let drives: Vec<(Vec2, Vec2, Vec<Vec2>, Vec2)> = m
        .yard_objects
        .iter()
        .filter(|y| y.kind == YardKind::Driveway)
        .map(|y| {
            let (lo, hi) = obbox(&y.outline);
            let n = y.outline.len();
            let ax = (0..n)
                .map(|i| (y.outline[i], y.outline[(i + 1) % n]))
                .max_by(|a, b| (a.1.x - a.0.x).hypot(a.1.y - a.0.y).total_cmp(&(b.1.x - b.0.x).hypot(b.1.y - b.0.y)))
                .map_or(Vec2::new(1.0, 0.0), |(a, b)| {
                    let l = (b.x - a.x).hypot(b.y - a.y).max(1e-6);
                    Vec2::new((b.x - a.x) / l, (b.y - a.y) / l)
                });
            (lo, hi, y.outline.clone(), ax)
        })
        .collect();
    // A drive photographed from above stops at about the lot line the fence stands on: a fence within 0.8 m of a
    // drive's end, running across it, is the line the drive crosses. A fence running alongside a drive is a side line
    // and stays (it is not in the car's way).
    const NEAR: f32 = 0.8;
    let on_drive = |p: Vec2, dir: Vec2| {
        drives.iter().any(|(lo, hi, o, ax)| {
            if !(p.x >= lo.x - NEAR && p.x <= hi.x + NEAR && p.y >= lo.y - NEAR && p.y <= hi.y + NEAR) {
                return false;
            }
            let across = (dir.x * ax.x + dir.y * ax.y).abs() < 0.7;
            (point_in_polygon(p, o) && (across || sim::map::dist_to_boundary(o, p) > 0.6)) || (across && sim::map::dist_to_boundary(o, p) < NEAR)
        })
    };
    if drives.is_empty() {
        return 0;
    }
    cut_fences_where_dir(m, &on_drive, 10, false)
}

/// Split every fence (hedges too when `hedges`) where `cut` holds along it for at least `min_samples` samples of
/// 0.2 m, removing those stretches. Returns how many fences were cut.
fn cut_fences_where(m: &mut MapData, cut: &dyn Fn(Vec2) -> bool, min_samples: usize, hedges: bool) -> usize {
    cut_fences_where_dir(m, &|p, _| cut(p), min_samples, hedges)
}

/// As [`cut_fences_where`], `cut` also told the fence's direction there (zero for a hedge section's marker).
fn cut_fences_where_dir(m: &mut MapData, cut: &dyn Fn(Vec2, Vec2) -> bool, min_samples: usize, hedges: bool) -> usize {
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
                let dir = Vec2::new((s[1].x - s[0].x) / len.max(1e-6), (s[1].y - s[0].y) / len.max(1e-6));
                samples.push((p, on_drive(p, dir)));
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
                || (!cut(p.pos, Vec2::new(0.0, 0.0)) && hedge_runs.iter().any(|r| r.windows(2).any(|s| sim::map::dist_seg(p.pos, s[0], s[1]) < 1.2)))
        });
    }
    opened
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

/// Whether outlines `a` and `b` share a wall: at least `samples` points every 0.5 m along `a` lie within 0.3 m of `b`.
pub fn shares_wall(a: &[Vec2], b: &[Vec2], samples: usize) -> bool {
    let mut n = 0;
    for i in 0..a.len() {
        let (p, q) = (a[i], a[(i + 1) % a.len()]);
        let k = ((q.x - p.x).hypot(q.y - p.y) / 0.5).ceil().max(1.0) as usize;
        for j in 0..k {
            let t = j as f32 / k as f32;
            if sim::map::dist_to_boundary(b, Vec2::new(p.x + (q.x - p.x) * t, p.y + (q.y - p.y) * t)) < 0.3 {
                n += 1;
                if n >= samples {
                    return true;
                }
            }
        }
    }
    false
}

/// Every barrier the description measured on a lot side that no fence stands on yet: the fill only fences a house
/// lot's lines behind the front of the house, so a measured fence, wall or hedge on a front side line, or on any shop,
/// school or flats lot, was dropped (`mapgen audit`: Paderborn kept 51 % of their length, Winterthur 59 %). Each
/// uncovered stretch of 1 m or more is added at its measured height, as a hedge where it was one, and trimmed like the
/// rest (`open_driveways`, `cut_fences_in_buildings`) on its own, so fences that already have openings keep their
/// indices. Run after the fill and the front boundaries. Returns how many fences were added.
pub fn add_measured_sides(m: &mut MapData, ev: &crate::import::Evidence, walled: bool) -> usize {
    let segs: Vec<(Vec2, Vec2)> = m.fences.iter().flat_map(|f| f.points.windows(2).map(|w| (w[0], w[1])).collect::<Vec<_>>()).collect();
    let covered = |p: Vec2| segs.iter().any(|&(a, b)| sim::map::dist_seg(p, a, b) <= 0.3);
    let mut add: Vec<(Vec<Vec2>, f32, bool, bool)> = Vec::new();
    for sides in &ev.sides {
        for s in sides {
            let Some(bar) = s.barrier else { continue };
            let hedge = bar.kind == area::BarrierKind::Hedge;
            for w in s.line.windows(2) {
                let (a, b) = (Vec2::new(w[0].x, w[0].y), Vec2::new(w[1].x, w[1].y));
                let len = (b.x - a.x).hypot(b.y - a.y);
                let n = (len / 0.5).ceil().max(1.0) as usize;
                let at = |t: f32| Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
                let mut start: Option<usize> = None;
                for k in 0..=n {
                    let open = k < n && !covered(at((k as f32 + 0.5) / n as f32));
                    match (open, start) {
                        (true, None) => start = Some(k),
                        (false, Some(s0)) => {
                            let (t0, t1) = (s0 as f32 / n as f32, k as f32 / n as f32);
                            if (t1 - t0) * len >= 1.0 {
                                let mid = at((t0 + t1) / 2.0);
                                let front = m.roads.iter().any(|w| sim::map::dist_to_way(mid, w) < w.width * 0.5 + w.verge_m + w.walk_m + 7.0);
                                add.push((vec![at(t0), at(t1)], bar.height_m, hedge, front));
                            }
                            start = None;
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    let mut tmp = MapData { fences: Vec::new(), openings: Vec::new(), props: Vec::new(), ..m.clone() };
    for (line, h, hedge, front) in add {
        let material = if hedge { FenceMaterial::Hedge } else { crate::priors::fence_material(&m.region, h, front, walled) };
        let mut f = Fence::of(line.clone(), h.clamp(0.6, 2.6).max(if hedge { 1.0 } else { 0.0 }), material);
        f.source = Source::Lidar;
        if hedge {
            f.top_width_cm = 0.0;
        }
        tmp.fences.push(f);
    }
    open_driveways(&mut tmp);
    cut_fences_in_buildings(&mut tmp);
    cut_fences_on_carriageways(&mut tmp);
    let n = tmp.fences.len();
    for f in tmp.fences {
        if f.material == FenceMaterial::Hedge {
            crate::import::hedge_markers(m, &f.points);
        }
        m.fences.push(f);
    }
    n
}

/// Close the holes the cuts left in fence lines once nothing explains them any more: run after the passages, which
/// carve and drop buildings whose walls the fences were cut back from (`cut_fences_along_walls`,
/// `cut_fences_in_buildings`). Two fence ends of the same kind facing each other along one line are joined by a new
/// piece where the stretch between them is clear (no wall within 0.6 m, no water, no carriageway, path or passage,
/// no driveway crossing it), when the gap is under 1.5 m (a dropout) or lay along a building `before` that is gone
/// now. New pieces are appended, so openings keep their fences. Returns how many pieces were added.
pub fn heal_fences(m: &mut MapData, before: &[Vec<Vec2>]) -> usize {
    use sim::map::{dist_seg as dseg, dist_to_boundary, point_in_polygon};
    // Fence ends: (fence, point, outward direction along the fence).
    let mut ends: Vec<(usize, Vec2, Vec2)> = Vec::new();
    for (fi, f) in m.fences.iter().enumerate() {
        let n = f.points.len();
        if n < 2 {
            continue;
        }
        let unit = |a: Vec2, b: Vec2| {
            let l = (b.x - a.x).hypot(b.y - a.y).max(1e-6);
            Vec2::new((b.x - a.x) / l, (b.y - a.y) / l)
        };
        ends.push((fi, f.points[0], unit(f.points[1], f.points[0])));
        ends.push((fi, f.points[n - 1], unit(f.points[n - 2], f.points[n - 1])));
    }
    let boxes: Vec<(Vec2, Vec2)> = m.buildings.iter().map(|b| sim::map::bbox(&b.footprint)).collect();
    let near_wall = |p: Vec2| {
        m.buildings.iter().zip(&boxes).any(|(b, (lo, hi))| {
            p.x >= lo.x - 0.7 && p.y >= lo.y - 0.7 && p.x <= hi.x + 0.7 && p.y <= hi.y + 0.7 && (point_in_polygon(p, &b.footprint) || dist_to_boundary(&b.footprint, p) < 0.6)
        })
    };
    let was_wall = |p: Vec2| before.iter().any(|fp| point_in_polygon(p, fp) || dist_to_boundary(fp, p) < 0.7);
    let blocked = |p: Vec2| {
        near_wall(p)
            || m.areas.iter().any(|a| a.kind == AreaKind::Water && point_in_polygon(p, &a.polygon))
            || m.roads.iter().chain(m.alleys.iter()).any(|w| sim::map::dist_to_way(p, w) <= w.width * 0.5 + 0.4)
            || m.paths.iter().any(|w| sim::map::dist_to_way(p, w) <= w.width * 0.5 + 0.2)
            || m.yard_objects.iter().any(|y| y.kind == YardKind::Driveway && point_in_polygon(p, &y.outline))
    };
    // Buckets of ends on a 4 m grid.
    let mut grid: std::collections::BTreeMap<(i32, i32), Vec<usize>> = std::collections::BTreeMap::new();
    for (k, e) in ends.iter().enumerate() {
        grid.entry(((e.1.x / 4.0).floor() as i32, (e.1.y / 4.0).floor() as i32)).or_default().push(k);
    }
    let mut used = vec![false; ends.len()];
    let mut add: Vec<Fence> = Vec::new();
    for i in 0..ends.len() {
        if used[i] {
            continue;
        }
        let (fi, p, d) = ends[i];
        let f = &m.fences[fi];
        let mut best: Option<(f32, usize)> = None;
        let (cx, cy) = ((p.x / 4.0).floor() as i32, (p.y / 4.0).floor() as i32);
        for gx in cx - 4..=cx + 4 {
            for gy in cy - 4..=cy + 4 {
                for &j in grid.get(&(gx, gy)).into_iter().flatten() {
                    if j == i || used[j] {
                        continue;
                    }
                    let (fj, q, dq) = ends[j];
                    let g = &m.fences[fj];
                    if g.material != f.material || (g.height - f.height).abs() > 0.35 || (fj == fi && f.points.len() <= 2) {
                        continue;
                    }
                    let gap = (q.x - p.x).hypot(q.y - p.y);
                    if !(0.05..=16.0).contains(&gap) {
                        continue;
                    }
                    // Facing each other along one line.
                    let u = Vec2::new((q.x - p.x) / gap, (q.y - p.y) / gap);
                    if u.x * d.x + u.y * d.y < 0.95 || -(u.x * dq.x + u.y * dq.y) < 0.95 {
                        continue;
                    }
                    if best.is_none_or(|b| gap < b.0) {
                        best = Some((gap, j));
                    }
                }
            }
        }
        let Some((gap, j)) = best else { continue };
        let q = ends[j].1;
        let k = (gap / 0.2).ceil().max(1.0) as usize;
        let samples: Vec<Vec2> = (1..k).map(|s| Vec2::new(p.x + (q.x - p.x) * s as f32 / k as f32, p.y + (q.y - p.y) * s as f32 / k as f32)).collect();
        if samples.iter().any(|s| blocked(*s)) {
            continue;
        }
        let explained = gap < 1.5 || samples.iter().filter(|s| was_wall(**s)).count() * 2 >= samples.len().max(1);
        let _ = dseg;
        if !explained {
            continue;
        }
        let mut piece = f.clone();
        piece.points = vec![p, q];
        piece.source = Source::Generated;
        add.push(piece);
        used[i] = true;
        used[j] = true;
    }
    let n = add.len();
    for f in add {
        if f.material == FenceMaterial::Hedge {
            crate::import::hedge_markers(m, &f.points);
        }
        m.fences.push(f);
    }
    n
}
