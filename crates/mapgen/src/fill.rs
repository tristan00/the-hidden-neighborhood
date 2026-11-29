
use sim::core::rng::Rng;
use sim::map::{Area, AreaKind, Building, BuildingKind, Fence, FenceMaterial, MapData, Prop, PropKind, Source, Vec2, Way, YardKind, YardObject};

pub const DEFAULT_SEED: u64 = 0x5EED_0001;

type Pt = (f64, f64);
const BLOCK: u32 = u32::MAX;
const SOFT: u32 = u32::MAX - 1;

#[derive(Default)]
pub struct FillOptions<'a> {
    pub observed: bool,
    pub trees_observed: bool,
    pub evidence: Option<&'a crate::import::Evidence>,
    pub walled: bool,
    pub hedged: bool,
    pub desert: bool,
    pub privacy_fenced: bool,
}

pub fn privacy_fenced_at(lat: f64, lon: f64) -> bool {
    (25.8..37.0).contains(&lat) && (-103.0..-93.5).contains(&lon) && !desert_at(lat, lon)
}

pub fn hedged_at(lat: f64, lon: f64) -> bool {
    let denmark = (54.5..57.9).contains(&lat) && (8.0..15.3).contains(&lon);
    let south_scandinavia = (55.3..61.0).contains(&lat) && (5.0..19.0).contains(&lon);
    denmark || south_scandinavia
}

pub fn walled_at(lat: f64, lon: f64, country: Option<&str>) -> bool {
    let france = (42.3..51.1).contains(&lat) && (-4.9..7.7).contains(&lon) && !(lat > 50.5 && lon > 2.4) && !(lat > 47.6 && lon > 7.3);
    let iberia = (36.0..43.8).contains(&lat) && (-9.6..3.4).contains(&lon);
    let italy = (36.6..46.6).contains(&lat) && (6.6..18.6).contains(&lon) && !(lat > 45.8 && lon < 10.5 && lon > 8.0 && lat > 46.0);
    ((france || italy) && country != Some("CH")) || iberia || desert_at(lat, lon)
}

pub fn desert_at(lat: f64, lon: f64) -> bool {
    (31.0..37.6).contains(&lat) && (-118.0..-104.0).contains(&lon) && !(lon < -117.0 && lat < 34.3)
}

struct Style {
    yard_depth: (f64, f64),
    fence_h: f32,
    hedge: f64,
    shed: f64,
    deck: f64,
    garage: f64,
    compost: f64,
    house_bins: u32,
    bins_rear: bool,
    dumpsters: bool,
    lamp_spacing: f64,
    lot_fence_back: f64,
    lot_fence_side: f64,
    chain_link: f64,
    woodpile: f64,
    lidar_silent: f64,
    woodland_gap: f64,
}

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
        "na_west" => Style { yard_depth: (10.0, 18.0), fence_h: 1.8, hedge: 0.08, shed: 0.5, deck: 0.5, garage: 0.25, compost: 0.15, house_bins: 3, bins_rear: false, dumpsters: true, lamp_spacing: 38.0, lot_fence_back: 0.97, lot_fence_side: 0.95, chain_link: 0.08, woodpile: 0.05, lidar_silent: 0.95, woodland_gap: 0.1 },
        "na_east" => Style { yard_depth: (10.0, 18.0), fence_h: 1.8, hedge: 0.15, shed: 0.5, deck: 0.5, garage: 0.25, compost: 0.2, house_bins: 2, bins_rear: false, dumpsters: true, lamp_spacing: 38.0, lot_fence_back: 0.8, lot_fence_side: 0.7, chain_link: 0.3, woodpile: 0.12, lidar_silent: 0.15, woodland_gap: 0.75 },
        "uk_ireland" => Style { yard_depth: (8.0, 14.0), fence_h: 1.8, hedge: 0.15, shed: 0.6, deck: 0.25, garage: 0.08, compost: 0.35, house_bins: 3, bins_rear: false, dumpsters: false, lamp_spacing: 30.0, lot_fence_back: 0.95, lot_fence_side: 0.9, chain_link: 0.05, woodpile: 0.08, lidar_silent: 0.5, woodland_gap: 0.4 },
        "europe_central" => Style { yard_depth: (5.0, 10.0), fence_h: 1.6, hedge: 0.25, shed: 0.15, deck: 0.1, garage: 0.0, compost: 0.25, house_bins: 2, bins_rear: true, dumpsters: false, lamp_spacing: 32.0, lot_fence_back: 0.9, lot_fence_side: 0.85, chain_link: 0.2, woodpile: 0.1, lidar_silent: 0.5, woodland_gap: 0.4 },
        "au_east" | "au_south" => Style { yard_depth: (12.0, 22.0), fence_h: 1.8, hedge: 0.1, shed: 0.6, deck: 0.55, garage: 0.35, compost: 0.3, house_bins: 3, bins_rear: false, dumpsters: true, lamp_spacing: 40.0, lot_fence_back: 0.95, lot_fence_side: 0.9, chain_link: 0.1, woodpile: 0.05, lidar_silent: 0.7, woodland_gap: 0.2 },
        _ => Style { yard_depth: (12.0, 20.0), fence_h: 1.5, hedge: 0.2, shed: 0.55, deck: 0.5, garage: 0.35, compost: 0.4, house_bins: 2, bins_rear: false, dumpsters: true, lamp_spacing: 38.0, lot_fence_back: 0.8, lot_fence_side: 0.7, chain_link: 0.2, woodpile: 0.1, lidar_silent: 0.15, woodland_gap: 0.75 },
    }
}

#[derive(Clone, Copy, Debug)]
pub struct YardModel {
    pub patio: f64,
    pub shed: f64,
    pub beds: f64,
    pub raised: f64,
    pub compost: f64,
    pub woodpile: f64,
    pub greenhouse: f64,
    pub furniture: f64,
    pub bbq: f64,
    pub washing: f64,
    pub pots: f64,
    pub play: f64,
    pub trampoline: f64,
    pub kennel: f64,
}

pub fn yard_model(region: &str) -> YardModel {
    match region {
        "na_east" | "na_west" => YardModel { patio: 0.85, shed: 0.5, beds: 0.6, raised: 0.15, compost: 0.2, woodpile: 0.1, greenhouse: 0.03, furniture: 0.7, bbq: 0.7, washing: 0.08, pots: 2.0, play: 0.45, trampoline: 0.3, kennel: 0.25 },
        "uk_ireland" => YardModel { patio: 0.85, shed: 0.75, beds: 0.8, raised: 0.2, compost: 0.35, woodpile: 0.05, greenhouse: 0.2, furniture: 0.65, bbq: 0.45, washing: 0.6, pots: 3.0, play: 0.4, trampoline: 0.3, kennel: 0.08 },
        "au_east" | "au_south" | "nz" => YardModel { patio: 0.85, shed: 0.65, beds: 0.6, raised: 0.2, compost: 0.3, woodpile: 0.05, greenhouse: 0.03, furniture: 0.7, bbq: 0.75, washing: 0.7, pots: 2.0, play: 0.45, trampoline: 0.4, kennel: 0.3 },
        _ => YardModel { patio: 0.85, shed: 0.4, beds: 0.7, raised: 0.2, compost: 0.4, woodpile: 0.08, greenhouse: 0.05, furniture: 0.75, bbq: 0.45, washing: 0.45, pots: 3.0, play: 0.4, trampoline: 0.35, kennel: 0.1 },
    }
}

pub const ROOM_SHED_M2: f32 = 30.0;
pub const ROOM_WASHING_M2: f32 = 20.0;
pub const ROOM_PLAY_M2: f32 = 45.0;
const POCKET_PARK_M2: f64 = 200.0;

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


struct Grid {
    n: usize,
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

type Extent = (f64, f64, f64, f64);

struct Filler<'a> {
    m: &'a mut MapData,
    opts: &'a FillOptions<'a>,
    placed: Vec<(Pt, Pt)>,
    g: Grid,
    rng: Rng,
    st: Style,
    lamps: Vec<Pt>,
    patio: bool,
    own_extra: Vec<u32>,
    lot: Vec<Pt>,
}

pub(crate) const COMMON_HOMES: usize = 3;

impl Filler<'_> {
    fn walled_lots(&self) -> bool {
        self.opts.walled
    }
    fn board(&self) -> FenceMaterial {
        if self.opts.walled { FenceMaterial::Stone } else { FenceMaterial::Wood }
    }
    fn chance(&mut self, p: f64) -> bool {
        (self.rng.unit_f32() as f64) < p
    }
    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.rng.unit_f32() as f64
    }

    fn rect_ok(&self, fr: &Frame, u0: f64, u1: f64, v0: f64, v1: f64, own: u32, claimed_ok: bool) -> bool {
        let (nu, nv) = (((u1 - u0).abs().ceil() as usize).max(1), ((v1 - v0).abs().ceil() as usize).max(1));
        for i in 0..=nu {
            for j in 0..=nv {
                let q = fr.w(u0 + (u1 - u0) * i as f64 / nu as f64, v0 + (v1 - v0) * j as f64 / nv as f64);
                if claimed_ok && !self.lot.is_empty() && !point_in_poly(q, &self.lot) { return false; }
                let Some(k) = self.g.idx(q) else { return false };
                let soft_ok = !claimed_ok && self.g.occ[k] == SOFT;
                if (self.g.occ[k] != 0 && self.g.occ[k] != own && !self.own_extra.contains(&self.g.occ[k]) && !soft_ok) || (!claimed_ok && self.g.claim[k]) {
                    return false;
                }
            }
        }
        true
    }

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
        if kind == PropKind::Tree && (self.opts.trees_observed || self.m.props.iter().any(|p| p.kind == PropKind::Tree && (p.pos.x as f64 - q.0).hypot(p.pos.y as f64 - q.1) < 4.5)
            || self.m.buildings.iter().any(|b| sim::map::dist_to_boundary(&b.footprint, pt(q)) < 2.5)) { return; }
        self.m.props.push(Prop { kind, pos: pt(q) });
        if clear > 0.0 {
            self.g.stamp_disc(q, clear);
        }
    }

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
        let covered = |m: &MapData, q: Pt| {
            let v = pt(q);
            m.fences.iter().any(|f| f.points.windows(2).any(|w| sim::map::dist_seg(v, w[0], w[1]) <= 0.35))
        };
        let mut pieces: Vec<Vec<Pt>> = Vec::new();
        let mut cur: Vec<Pt> = Vec::new();
        let mut any_covered = false;
        for s in pts.windows(2) {
            let (a, b) = (s[0], s[1]);
            let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
            let n = (len / 0.5).ceil().max(1.0) as usize;
            for k in 0..=n {
                let t = k as f64 / n as f64;
                let q = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
                if covered(self.m, q) {
                    any_covered = true;
                    if cur.len() >= 2 {
                        pieces.push(std::mem::take(&mut cur));
                    } else {
                        cur.clear();
                    }
                } else if cur.last().is_none_or(|l| (l.0 - q.0).abs() > 1e-9 || (l.1 - q.1).abs() > 1e-9) {
                    cur.push(q);
                }
            }
        }
        if cur.len() >= 2 {
            pieces.push(cur);
        }
        if any_covered {
            for piece in pieces {
                let len: f64 = piece.windows(2).map(|w| ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt()).sum();
                if len >= 0.8 {
                    let mut simple: Vec<Pt> = vec![piece[0]];
                    for w in piece.windows(3) {
                        let (d1, d2) = ((w[1].0 - w[0].0, w[1].1 - w[0].1), (w[2].0 - w[1].0, w[2].1 - w[1].1));
                        if (d1.0 * d2.1 - d1.1 * d2.0).abs() > 1e-6 {
                            simple.push(w[1]);
                        }
                    }
                    simple.push(piece[piece.len() - 1]);
                    self.push_fence_raw(&simple, material, h);
                }
            }
            return;
        }
        self.push_fence_raw(pts, material, h);
    }

    fn push_fence_raw(&mut self, pts: &[Pt], material: FenceMaterial, h: f32) {
        for s in pts.windows(2) {
            self.placed.push((s[0], s[1]));
        }
        if material == FenceMaterial::Hedge { self.hedge_line(pts); }
        self.m.fences.push(Fence::of(pts.iter().map(|&q| pt(q)).collect(), h, material));
    }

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

    fn yard_site(&mut self, lot: &[Pt], fr: &Frame, vmax: f64, half: (f64, f64), edge: f64) -> Option<(f64, f64)> {
        let q = self.point_in_lot(lot, fr, vmax, |f, q| {
            let d = (q.0 - fr.c.0, q.1 - fr.c.1);
            let (u, v) = (d.0 * fr.p.0 + d.1 * fr.p.1, d.0 * fr.f.0 + d.1 * fr.f.1);
            (edge == 0.0 || (0..lot.len()).any(|i| dist_seg(q, lot[i], lot[(i + 1) % lot.len()]) < edge))
                && f.rect_ok(fr, u - half.0, u + half.0, v - half.1, v + half.1, 0, true)
        })?;
        let d = (q.0 - fr.c.0, q.1 - fr.c.1);
        Some((d.0 * fr.p.0 + d.1 * fr.p.1, d.0 * fr.f.0 + d.1 * fr.f.1))
    }

    fn flush_run(&mut self, run: &mut Vec<Pt>, mat: FenceMaterial, lot_h: f32) {
        let r = std::mem::take(run);
        self.push_fence(&r, mat, if mat == FenceMaterial::Hedge { 1.3 } else { lot_h });
    }

    fn house_on_lot(&mut self, li: usize, outline: Vec<Vec2>, fr: &Frame, ext: Extent) {
        let lot: Vec<Pt> = outline.iter().map(|&v| fp(v)).collect();
        self.lot = lot.clone();
        let n = lot.len();
        self.g.claim_poly(&lot);
        self.m.areas.push(Area { kind: AreaKind::Yard, polygon: outline });
        let (pmin, pmax, fmin, fmax) = ext;
        let vof = |q: Pt| (q.0 - fr.c.0) * fr.f.0 + (q.1 - fr.c.1) * fr.f.1;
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
            let seen = surveyed.and_then(|e| e.seen(li, pt(a2), pt(b2)));
            if let Some((h, hedge)) = seen {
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
        let lot_v: Vec<Vec2> = lot.iter().map(|&q| pt(q)).collect();
        let in_lot = |p: Vec2| sim::map::point_in_polygon(p, &lot_v);
        let shown_kinds: Vec<YardKind> = self.m.yard_objects.iter().filter(|y| y.source != Source::Generated && in_lot(centroid_of(&y.outline))).map(|y| y.kind).collect();
        let shown = |k: &[YardKind]| shown_kinds.iter().any(|s| k.contains(s));
        let observed_beds: f32 = self.m.yard_objects.iter().filter(|y| y.source != Source::Generated && matches!(y.kind, YardKind::GardenBed | YardKind::RaisedBed) && in_lot(centroid_of(&y.outline))).map(|y| sim::map::signed_area(&y.outline).abs()).sum();
        let trees_here = self.m.props.iter().any(|p| p.kind == PropKind::Tree && in_lot(p.pos));
        let seen_lot = self.opts.trees_observed || (self.opts.observed || self.opts.evidence.is_some_and(|e| e.elevation))
            && (trees_here || !shown_kinds.is_empty());
        let shed_here = self.m.buildings.iter().any(|b| b.kind == BuildingKind::Shed && in_lot(centroid_of(&b.footprint)));
        let greenhouse_here = shown(&[YardKind::Greenhouse]) || self.m.buildings.iter().any(|b| b.kind == BuildingKind::Greenhouse && in_lot(centroid_of(&b.footprint)));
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
        let cultivated = shown(&[YardKind::RaisedBed]) || greenhouse_here || self.chance(0.25);
        let mid = (pmin + pmax) / 2.0;
        let yard_obj = |f: &mut Self, kind: YardKind, poly: Vec<Pt>, block: bool| {
            if block {
                f.g.stamp_poly(&poly, BLOCK);
            } else {
                f.g.soften_poly(&poly);
            }
            f.m.yard_objects.push(YardObject { colour: None, kind, outline: poly.iter().map(|&q| pt(q)).collect(), height_m: kind.default_height_m(), source: Source::Generated });
        };
        if !shown(&[YardKind::Patio, YardKind::Deck]) && pmax - pmin >= 3.0 && self.chance(model.patio) {
            let half = ((pmax - pmin) * 0.5 - 0.3).min(2.8);
            let depth = if back_m2 > 60.0 { 3.2 } else { 2.4 };
            'patio: for h in [half, 1.2] {
                for d in [depth, 1.8, 1.2] {
                    if self.rect_ok(fr, mid - h, mid + h, fmin - 0.15, fmin - 0.15 - d, 0, true) {
                        let deck = self.chance(match self.m.region.as_str() { "na_east" | "na_west" | "au_east" | "au_south" | "nz" => 0.45, "uk_ireland" => 0.3, _ => 0.15 });
                        yard_obj(self, if deck { YardKind::Deck } else { YardKind::Patio }, fr.rect(mid - h, mid + h, fmin - 0.15, fmin - 0.15 - d), false);
                        break 'patio;
                    }
                }
            }
        }
        if !shed_here && back_m2 >= ROOM_SHED_M2 && self.chance(model.shed) {
            for _ in 0..3 {
                let Some((u, v)) = self.yard_site(&lot, fr, fmin - 4.0, (1.6, 1.8), 3.5) else { break; };
                if self.outbuilding(fr, BuildingKind::Shed, u, v, 2.4, 2.8, 2.4) { break; }
            }
        }
        if observed_beds < back_m2 * 0.08 && self.chance(model.beds) {
            for _ in 0..1 + self.chance(0.4) as usize {
                for (du, dv) in [(1.8, 0.5), (0.5, 1.8)] {
                    if let Some((u, v)) = self.yard_site(&lot, fr, fmin - 2.5, (du + 0.2, dv + 0.2), 2.5) {
                        yard_obj(self, YardKind::GardenBed, fr.rect(u - du, u + du, v - dv, v + dv), true);
                        break;
                    }
                }
            }
        }
        if observed_beds < back_m2 * 0.12 && back_m2 >= 20.0 && self.chance(model.raised + if cultivated { 0.35 } else { 0.0 }) {
            let rows = if cultivated && back_m2 > 80.0 { 3 } else { 2 };
            let depth = rows as f64 * 2.0 - 0.8;
            if let Some((u, v)) = self.yard_site(&lot, fr, fmin - 3.0, (1.5, depth * 0.5 + 0.3), 0.0) {
                for row in 0..rows {
                    let y = v - depth * 0.5 + 0.6 + row as f64 * 2.0;
                    yard_obj(self, YardKind::RaisedBed, fr.rect(u - 1.2, u + 1.2, y - 0.6, y + 0.6), true);
                }
            }
        }
        if !greenhouse_here && back_m2 >= ROOM_SHED_M2 && self.chance(model.greenhouse) {
            if let Some((u, v)) = self.yard_site(&lot, fr, fmin - 4.0, (1.6, 1.4), 3.0) {
                yard_obj(self, YardKind::Greenhouse, fr.rect(u - 1.2, u + 1.2, v - 0.9, v + 0.9), true);
            }
        }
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
            let site = [(fmin - 3.0, 1.5), (behind, f64::MAX)].into_iter().find_map(|(v, r)| self.point_in_lot(&lot, fr, v, |f, q| f.g.free(q) && near_line(&lot, q, r)));
            if let Some(q) = site {
                self.add_prop(PropKind::Compost, q, 0.8);
            }
        }
        if !shown(&[YardKind::Woodpile]) && self.chance(model.woodpile.max(self.st.woodpile)) {
            if let Some((u, v)) = self.yard_site(&lot, fr, fmin - 3.0, (1.2, 0.55), 1.5) {
                yard_obj(self, YardKind::Woodpile, fr.rect(u - 1.0, u + 1.0, v - 0.35, v + 0.35), true);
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

    #[allow(clippy::too_many_arguments)]
    fn outbuilding(&mut self, fr: &Frame, kind: BuildingKind, uc: f64, vc: f64, du: f64, dv: f64, height: f32) -> bool {
        let (u0, u1, v0, v1) = (uc - du / 2.0, uc + du / 2.0, vc - dv / 2.0, vc + dv / 2.0);
        if !self.rect_ok(fr, u0 - 0.4, u1 + 0.4, v0 - 0.4, v1 + 0.4, 0, true) {
            return false;
        }
        if !self.rect_ok(fr, uc - 0.7, uc + 0.7, v1 + 0.4, v1 + 1.6, 0, true) { return false; }
        let poly = fr.rect(u0, u1, v0, v1);
        self.g.stamp_poly(&fr.rect(u0 - 0.4, u1 + 0.4, v0 - 0.4, v1 + 0.4), BLOCK);
        let mut b = Building::new(kind, poly.iter().map(|&q| pt(q)).collect(), height);
        b.entrance = Some(2);
        self.m.buildings.push(b);
        self.g.soften_poly(&fr.rect(uc - 0.7, uc + 0.7, v1 + 0.4, v1 + 1.6));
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


    fn lots(&mut self) {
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
        let two_homes: Vec<bool> = (0..self.m.lots.len())
            .map(|li| {
                !common[li]
                    && self.m.lots[li].residential
                    && self.m.buildings.iter().filter(|b| crate::gamify::homes::is_home(b) && b.kind != BuildingKind::Apartments && sim::map::point_in_polygon(centroid_of(&b.footprint), &self.m.lots[li].outline)).count() == 2
            })
            .collect();
        let share = |m: &MapData, li: usize, bi: usize| if two_homes[li] && crate::gamify::homes::is_home(&m.buildings[bi]) { crate::gamify::homes::home_share(m, li, bi) } else { m.lots[li].outline.clone() };
        for li in 0..self.m.lots.len() {
            if common[li] {
                self.fence_boundary(li);
                let outline = self.m.lots[li].outline.clone();
                self.m.areas.push(Area { kind: AreaKind::Yard, polygon: outline });
            }
        }
        for bi in 0..self.m.buildings.len() {
            self.lot.clear();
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
            if self.m.areas.iter().any(|a| a.kind == AreaKind::Park && sim::map::point_in_polygon(pt(c), &a.polygon)) {
                continue;
            }
            match kind {
                BuildingKind::House | BuildingKind::Terrace => {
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
        self.own_extra = match self.m.buildings.get(own as usize - 1) {
            Some(home) => (0..self.m.buildings.len())
                .filter(|&j| j + 1 != own as usize && self.m.buildings[j].kind == BuildingKind::Other)
                .filter(|&j| shares_wall(&self.m.buildings[j].footprint, &home.footprint, 4))
                .map(|j| j as u32 + 1)
                .collect(),
            None => Vec::new(),
        };
        let target = if self.patio { self.range(4.0, 6.5) } else { self.range(self.st.yard_depth.0, self.st.yard_depth.1) };
        let sides: &[f64] = if kind == BuildingKind::Terrace || self.patio { &[0.0] } else { &[1.2, 0.0] };
        let mut found: Option<(f64, f64)> = None;
        'search: for &side in sides {
            let mut depth = target;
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

        let boundary = vec![fr.w(u0, v_front), fr.w(u0, v_back), fr.w(u1, v_back), fr.w(u1, v_front)];
        if self.patio {
            for s in boundary.windows(2) {
                if !self.fenced_already(s[0], s[1]) {
                    self.push_fence(s, self.board(), self.st.fence_h);
                }
            }
        } else if self.chance(self.st.hedge) {
            self.hedge_line(&boundary);
            self.m.fences.push(Fence::of(boundary.iter().map(|&q| pt(q)).collect(), 1.2, FenceMaterial::Hedge));
        } else {
            let h = if self.chance(0.25) { 1.2 } else { self.st.fence_h };
            let pts: Vec<Pt> = if kind == BuildingKind::Terrace { boundary[1..3].to_vec() } else { boundary };
            self.m.fences.push(Fence::of(pts.iter().map(|&q| pt(q)).collect(), if self.walled_lots() { 1.9 } else { h }, self.board()));
        }

        let (width, mid) = (u1 - u0, (u0 + u1) / 2.0);
        if width >= 4.5 && depth >= 6.0 && self.chance(self.st.deck) {
            let (du, dv) = (3.5, 3.0);
            if self.rect_ok(fr, mid - du / 2.0, mid + du / 2.0, v_front - 0.2, v_front - 0.2 - dv, 0, true) {
                self.add_prop(PropKind::Deck, fr.w(mid, v_front - 0.2 - dv / 2.0), 0.0);
                self.g.stamp_poly(&fr.rect(mid - du / 2.0, mid + du / 2.0, v_front - 0.2, v_front - 0.2 - dv), BLOCK);
            }
        }
        if depth >= 6.0 && self.chance(self.st.shed) {
            let order = if self.chance(0.5) { [1.0, -1.0] } else { [-1.0, 1.0] };
            for sgn in order {
                let uc = if sgn > 0.0 { u1 - 1.8 } else { u0 + 1.8 };
                if width >= 5.0 && self.outbuilding(fr, BuildingKind::Shed, uc, v_back + 1.8, 2.4, 2.8, 2.4) {
                    break;
                }
            }
        }
        if depth >= 10.0 && width >= 6.0 && self.chance(self.st.garage) {
            self.outbuilding(fr, BuildingKind::Garage, mid, v_back + 2.0, 6.0, 3.2, 3.0);
        }
        if self.chance(self.st.compost) {
            let u = if self.chance(0.5) { u0 + 1.0 } else { u1 - 1.0 };
            let q = fr.w(u, v_front - depth * 0.55);
            if self.g.free(q) {
                self.add_prop(PropKind::Compost, q, 0.8);
            }
        }
        if depth >= 9.0 && width >= 6.0 && self.chance(0.07) {
            let c = fr.w(mid, v_back + depth * 0.35);
            let poly = ellipse(c, 1.3, 1.0, 10);
            if poly.iter().all(|&q| self.g.free(q)) && self.g.free(c) {
                self.g.stamp_poly(&poly, BLOCK);
                self.m.areas.push(Area { kind: AreaKind::Water, polygon: poly.iter().map(|&q| pt(q)).collect() });
            }
        }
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
        let front = self.m.region == "uk_ireland" && pmax - pmin < 7.0;
        for k in 0..if pmax - pmin < 9.0 { 1 } else { self.st.house_bins.min(2) } {
            let at = if self.st.bins_rear {
                fr.w((pmax - 0.6 - 0.8 * k as f64).max(pmin + 0.3), fmin - 1.0)
            } else if front {
                fr.w((pmax - 0.6 - 0.8 * k as f64).max(pmin + 0.3), fmax + 0.9)
            } else {
                fr.w(pmax + 0.8, fmax - 1.0 - 0.8 * k as f64)
            };
            if !self.prop_near(PropKind::Bin, at, 4, 0.5) {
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
            if !w.service && !w.unlit {
                self.along(w, sp, first, off + 1.2, true, PropKind::Streetlamp, 12.0, 1.0);
            }
            if !w.unpaved && w.walk_m > 0.0 {
                let first = self.range(1.0, 28.0);
                self.along(w, 28.0, first, off - 0.2, true, PropKind::Drain, 0.0, 1.0);
            }
        }
        for w in roads.iter().filter(|w| w.width >= 5.0 && !self.opts.observed && !self.opts.trees_observed) {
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
        if !self.opts.observed && !self.opts.trees_observed && !self.opts.evidence.is_some_and(|e| e.elevation) {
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
            if !self.opts.observed && !self.opts.trees_observed {
                self.scatter(&poly, PropKind::Tree, ((area / 300.0) as usize).min(70), 1.5);
            }
            self.scatter(&poly, PropKind::Bench, if area < POCKET_PARK_M2 { 0 } else { ((area / 1500.0).ceil() as usize).min(6) }, 0.8);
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

fn merge_runs(mut runs: Vec<(Vec2, Vec2, f32, bool)>, a: Vec2, b: Vec2) -> Vec<(Vec2, Vec2, f32, bool)> {
    let len = (b.x - a.x).hypot(b.y - a.y).max(1e-6);
    let t = |p: Vec2| ((p.x - a.x) * (b.x - a.x) + (p.y - a.y) * (b.y - a.y)) / (len * len);
    let at = |s: f32| Vec2::new(a.x + (b.x - a.x) * s, a.y + (b.y - a.y) * s);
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
            Some(last) if last.3 == r.3 && (last.2 - r.2).abs() < 0.35 && r.0 <= last.1 + 0.2 / len => {
                last.1 = last.1.max(r.1);
                last.2 = last.2.max(r.2);
            }
            _ => out.push(r),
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
    for a in m.areas.iter().filter(|a| matches!(a.kind, AreaKind::Yard | AreaKind::Park)) {
        g.claim_poly(&a.polygon.iter().map(|&v| fp(v)).collect::<Vec<_>>());
    }
    for ways in [&m.roads, &m.alleys, &m.paths, &m.railways] {
        for w in ways.iter() {
            for s in w.points.windows(2) {
                g.stamp_seg(fp(s[0]), fp(s[1]), w.width as f64 / 2.0 + 0.3);
            }
        }
    }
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
    if opts.evidence.is_some_and(|e| e.dense) {
        st.lidar_silent = st.lidar_silent.min(0.3);
    }
    let mut f = Filler { m, opts, placed, g, rng: Rng::new(seed), st, lamps: Vec::new(), patio: false, own_extra: Vec::new(), lot: Vec::new() };
    f.lots();
    f.parks();
    f.streets();
}

pub fn open_driveways(m: &mut MapData) -> usize {
    let n = open_driveways_only(m);
    n + cut_fences_along_walls(m)
}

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

pub fn cut_fences_on_carriageways(m: &mut MapData) -> usize {
    let segs: Vec<(Vec2, Vec2, f32)> = m
        .roads
        .iter()
        .chain(m.alleys.iter())
        .flat_map(|w| w.points.windows(2).map(move |s| (s[0], s[1], w.width * 0.5 + 0.4)).collect::<Vec<_>>())
        .collect();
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
    cut_fences_where_dir(m, &on_drive, 8, true)
}

fn cut_fences_where(m: &mut MapData, cut: &dyn Fn(Vec2) -> bool, min_samples: usize, hedges: bool) -> usize {
    cut_fences_where_dir(m, &|p, _| cut(p), min_samples, hedges)
}

fn cut_fences_where_dir(m: &mut MapData, cut: &dyn Fn(Vec2, Vec2) -> bool, min_samples: usize, hedges: bool) -> usize {
    let on_drive = cut;
    let mut out: Vec<Fence> = Vec::with_capacity(m.fences.len());
    let mut opened = 0;
    for f in &m.fences {
        if f.material == FenceMaterial::Hedge && !hedges {
            out.push(f.clone());
            continue;
        }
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
        let hedge_runs: Vec<Vec<Vec2>> = m.fences.iter().filter(|f| f.material == FenceMaterial::Hedge).map(|f| f.points.clone()).collect();
        m.props.retain(|p| {
            p.kind != PropKind::Hedge
                || (!cut(p.pos, Vec2::new(0.0, 0.0)) && hedge_runs.iter().any(|r| r.windows(2).any(|s| sim::map::dist_seg(p.pos, s[0], s[1]) < 1.2)))
        });
    }
    opened
}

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

pub fn add_measured_sides(m: &mut MapData, ev: &crate::import::Evidence, walled: bool) -> usize {
    let mut segs: Vec<(Vec2, Vec2)> = m.fences.iter().flat_map(|f| f.points.windows(2).map(|w| (w[0], w[1])).collect::<Vec<_>>()).collect();
    let mut add: Vec<(Vec<Vec2>, f32, bool, bool)> = Vec::new();
    for (li, sides) in ev.sides.iter().enumerate() {
        let non_res_park = m.lots.get(li).is_some_and(|l| !l.residential && l.outline.iter().any(|p| m.areas.iter().any(|a| a.kind == AreaKind::Park && sim::map::point_in_polygon(*p, &a.polygon))));
        if non_res_park { continue; }
        for s in sides {
            let Some(bar) = s.barrier else { continue };
            let hedge = bar.kind == area::BarrierKind::Hedge;
            for w in s.line.windows(2) {
                let (a, b) = (Vec2::new(w[0].x, w[0].y), Vec2::new(w[1].x, w[1].y));
                let len = (b.x - a.x).hypot(b.y - a.y);
                let n = (len / 0.5).ceil().max(1.0) as usize;
                let at = |t: f32| Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
                let mut start: Option<usize> = None;
                let mut found: Vec<(Vec2, Vec2)> = Vec::new();
                for k in 0..=n {
                    let covered = |p: Vec2| segs.iter().any(|&(a, b)| sim::map::dist_seg(p, a, b) <= 0.3);
                    let open = k < n && !covered(at((k as f32 + 0.5) / n as f32));
                    match (open, start) {
                        (true, None) => start = Some(k),
                        (false, Some(s0)) => {
                            let (t0, t1) = (s0 as f32 / n as f32, k as f32 / n as f32);
                            if (t1 - t0) * len >= 1.0 {
                                let mid = at((t0 + t1) / 2.0);
                                let front = m.roads.iter().any(|w| sim::map::dist_to_way(mid, w) < w.width * 0.5 + w.verge_m + w.walk_m + 7.0);
                                add.push((vec![at(t0), at(t1)], bar.height_m, hedge, front));
                                found.push((at(t0), at(t1)));
                            }
                            start = None;
                        }
                        _ => {}
                    }
                }
                segs.extend(found);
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

pub fn heal_fences(m: &mut MapData, before: &[Vec<Vec2>]) -> usize {
    use sim::map::{dist_to_boundary, point_in_polygon};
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
    let blocked = |p: Vec2| near_wall(p) || crosses_way(m, p);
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
        let explained = (gap < 1.5 && f.source == Source::Generated && m.fences[ends[j].0].source == Source::Generated)
            || samples.iter().filter(|s| was_wall(**s)).count() * 2 >= samples.len().max(1);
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

fn crosses_way(m: &MapData, p: Vec2) -> bool {
    use sim::map::point_in_polygon;
    m.areas.iter().any(|a| a.kind == AreaKind::Water && point_in_polygon(p, &a.polygon))
        || m.roads.iter().chain(&m.alleys).chain(&m.paths).any(|w| sim::map::dist_to_way(p, w) <= w.width * 0.5)
        || m.yard_objects.iter().any(|y| y.kind == YardKind::Driveway && point_in_polygon(p, &y.outline))
}

const JOIN_REACH_M: f32 = 1.0;

pub fn join_fence_ends(m: &mut MapData) -> usize {
    use sim::humans::nav::nearest_on_polyline;
    let near = |pts: &[Vec2]| {
        let (lo, hi) = sim::map::bbox(pts);
        let r = 2.0 * JOIN_REACH_M;
        move |p: Vec2| p.x >= lo.x - r && p.y >= lo.y - r && p.x <= hi.x + r && p.y <= hi.y + r
    };
    let wall_near: Vec<_> = m.buildings.iter().map(|b| near(&b.footprint)).collect();
    let fence_near: Vec<_> = m.fences.iter().map(|f| near(&f.points)).collect();
    let mut joined = 0;
    for fi in 0..m.fences.len() {
        if m.fences[fi].source != Source::Generated { continue; }
        for first in [true, false] {
            let pts = &m.fences[fi].points;
            let e = if first { pts[0] } else { pts[pts.len() - 1] };
            let fences = m.fences.iter().zip(&fence_near).enumerate().filter(|&(gi, (_, bx))| gi != fi && bx(e)).filter_map(|(_, (g, _))| nearest_on_polyline(e, &g.points, false));
            let walls = m.buildings.iter().zip(&wall_near).filter(|&(_, bx)| bx(e)).filter_map(|(b, _)| nearest_on_polyline(e, &b.footprint, true));
            let Some(q) = fences.chain(walls).min_by(|a, b| (a.x - e.x).hypot(a.y - e.y).total_cmp(&(b.x - e.x).hypot(b.y - e.y))) else { continue };
            let d = (q.x - e.x).hypot(q.y - e.y);
            let k = (d / 0.2).ceil() as usize;
            if d <= 0.05 || d > JOIN_REACH_M || (1..k).any(|s| crosses_way(m, Vec2::new(e.x + (q.x - e.x) * s as f32 / k as f32, e.y + (q.y - e.y) * s as f32 / k as f32))) {
                continue;
            }
            if first {
                m.fences[fi].points.insert(0, q);
                for o in m.openings.iter_mut().filter(|o| o.fence as usize == fi) {
                    o.s0 += d;
                    o.s1 += d;
                }
            } else {
                m.fences[fi].points.push(q);
            }
            joined += 1;
        }
    }
    joined
}

pub fn continue_lot_line_fences(m: &mut MapData) -> usize {
    use sim::map::{dist_seg, dist_to_boundary, point_in_polygon};
    let blocked = |m: &MapData, p: Vec2| m.buildings.iter().any(|b| point_in_polygon(p, &b.footprint) || dist_to_boundary(&b.footprint, p) < 0.6) || crosses_way(m, p);
    let mut edges: Vec<(Vec2, Vec2)> = Vec::new();
    for l in &m.lots {
        let o = &l.outline;
        for k in 0..o.len() {
            let (a, b) = (o[k], o[(k + 1) % o.len()]);
            if (b.x - a.x).hypot(b.y - a.y) >= 10.0 && !edges.iter().any(|(p, q)| ((p.x - b.x).hypot(p.y - b.y) < 0.5 && (q.x - a.x).hypot(q.y - a.y) < 0.5) || ((p.x - a.x).hypot(p.y - a.y) < 0.5 && (q.x - b.x).hypot(q.y - b.y) < 0.5)) {
                edges.push((a, b));
            }
        }
    }
    let mut add: Vec<Fence> = Vec::new();
    for (a, b) in edges {
        let len = (b.x - a.x).hypot(b.y - a.y);
        let u = Vec2::new((b.x - a.x) / len, (b.y - a.y) / len);
        let nrm = Vec2::new(-u.y, u.x);
        let mut spans: Vec<(f32, f32, usize)> = Vec::new();
        for (fi, f) in m.fences.iter().enumerate() {
            if f.source != Source::Generated { continue; }
            for w in f.points.windows(2) {
                let (p, q) = (w[0], w[1]);
                let off = |v: Vec2| ((v.x - a.x) * nrm.x + (v.y - a.y) * nrm.y).abs();
                let sl = (q.x - p.x).hypot(q.y - p.y);
                if sl < 0.5 || off(p) > 0.8 || off(q) > 0.8 {
                    continue;
                }
                let par = ((q.x - p.x) * u.x + (q.y - p.y) * u.y).abs() / sl;
                if par < 0.985 {
                    continue;
                }
                let t = |v: Vec2| (v.x - a.x) * u.x + (v.y - a.y) * u.y;
                let (t0, t1) = (t(p).min(t(q)).max(0.0), t(p).max(t(q)).min(len));
                if t1 > t0 {
                    spans.push((t0, t1, fi));
                }
            }
        }
        if spans.len() < 2 {
            continue;
        }
        spans.sort_by(|x, y| x.0.total_cmp(&y.0));
        let covered: f32 = {
            let (mut c, mut end) = (0.0f32, f32::MIN);
            for (s0, s1, _) in &spans {
                let s0 = s0.max(end);
                if *s1 > s0 {
                    c += s1 - s0;
                    end = *s1;
                }
            }
            c
        };
        let pieces = {
            let (mut k, mut end) = (0usize, f32::MIN);
            for (s0, s1, _) in &spans {
                if *s0 > end + 1.0 {
                    k += 1;
                }
                end = end.max(*s1);
            }
            k
        };
        if covered < 0.25 * len && pieces < 3 {
            continue;
        }
        let template = {
            let (_, _, fi) = spans.iter().max_by(|x, y| (x.1 - x.0).total_cmp(&(y.1 - y.0))).unwrap();
            m.fences[*fi].clone()
        };
        let at = |t: f32| Vec2::new(a.x + u.x * t, a.y + u.y * t);
        let mut end = spans[0].1;
        for (s0, s1, _) in spans.iter().skip(1) {
            if *s0 > end + 1.0 && *s0 - end <= 4.0 {
                let (g0, g1) = (end, *s0);
                let n = ((g1 - g0) / 0.5).ceil() as usize;
                let mut run: Option<f32> = None;
                for k in 0..=n {
                    let t = g0 + (g1 - g0) * k as f32 / n as f32;
                    let free = k < n && !blocked(m, at(t)) && !m.fences.iter().any(|f| f.points.windows(2).any(|w| dist_seg(at(t), w[0], w[1]) <= 0.3));
                    match (free, run) {
                        (true, None) => run = Some(t),
                        (false, Some(r0)) => {
                            if t - r0 >= 0.8 {
                                let mut piece = template.clone();
                                piece.points = vec![at(r0), at(t)];
                                piece.source = Source::Generated;
                                add.push(piece);
                            }
                            run = None;
                        }
                        _ => {}
                    }
                }
            }
            end = end.max(*s1);
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measured_barriers_preserve_gaps_and_height_transitions() {
        let a = Vec2::new(0.0, 0.0);
        let b = Vec2::new(20.0, 0.0);
        let runs = vec![(Vec2::new(2.0, 0.0), Vec2::new(5.0, 0.0), 1.2, false), (Vec2::new(8.0, 0.0), Vec2::new(11.0, 0.0), 1.2, false), (Vec2::new(11.0, 0.0), Vec2::new(15.0, 0.0), 2.0, false)];
        assert_eq!(merge_runs(runs.clone(), a, b), runs);
    }

    #[test]
    fn observed_endpoints_are_not_extended() {
        let mut m = sim::map::test_map();
        m.fences = vec![Fence::of(vec![Vec2::new(20.0, 20.0), Vec2::new(30.0, 20.0)], 1.8, FenceMaterial::Wood), Fence::of(vec![Vec2::new(30.8, 18.0), Vec2::new(30.8, 22.0)], 1.8, FenceMaterial::Wood)];
        m.fences[0].source = Source::Lidar;
        m.fences[1].source = Source::Lidar;
        let original = m.fences.clone();
        join_fence_ends(&mut m);
        assert_eq!(m.fences, original);
    }
}
