
use sim::core::rng::Rng;
use sim::map::{Area, AreaKind, Building, BuildingKind, Fence, FenceMaterial, MapData, Prop, PropKind, Source, Vec2, YardKind, YardObject};

pub const DEFAULT_SEED: u64 = 0x5EED_0001;

type Pt = (f64, f64);
const BLOCK: u32 = u32::MAX;
const SOFT: u32 = u32::MAX - 1;

#[derive(Default)]
pub struct FillOptions {
    pub observed: bool,
    pub objects: bool,
    pub trees_observed: bool,
    pub elevation: bool,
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

pub use sim::map::desert_at;

struct Style {
    compost: f64,
    house_bins: u32,
    bins_rear: bool,
    dumpsters: bool,
    woodpile: f64,
}

fn style(region: &str) -> Style {
    match region {
        "na_west" => Style { compost: 0.15, house_bins: 3, bins_rear: false, dumpsters: true, woodpile: 0.05 },
        "na_east" => Style { compost: 0.2, house_bins: 2, bins_rear: false, dumpsters: true, woodpile: 0.12 },
        "uk_ireland" => Style { compost: 0.35, house_bins: 3, bins_rear: false, dumpsters: false, woodpile: 0.08 },
        "europe_central" => Style { compost: 0.25, house_bins: 2, bins_rear: true, dumpsters: false, woodpile: 0.1 },
        "au_east" | "au_south" => Style { compost: 0.3, house_bins: 3, bins_rear: false, dumpsters: true, woodpile: 0.05 },
        _ => Style { compost: 0.4, house_bins: 2, bins_rear: false, dumpsters: true, woodpile: 0.1 },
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
    opts: &'a FillOptions,
    g: Grid,
    rng: Rng,
    st: Style,
    lot: Vec<Pt>,
}

const WALL_CELL_M: f64 = 1.2;
pub(crate) const COMMON_HOMES: usize = 3;

impl Filler<'_> {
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
                if claimed_ok && !self.lot.is_empty() && !point_in_poly(q, &self.lot) || !self.m.in_bounds(pt(q)) { return false; }
                let Some(k) = self.g.idx(q) else { return false };
                let soft_ok = !claimed_ok && self.g.occ[k] == SOFT;
                if (self.g.occ[k] != 0 && self.g.occ[k] != own && !soft_ok) || (!claimed_ok && self.g.claim[k]) {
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

    fn point_in_lot(&mut self, poly: &[Pt], fr: &Frame, vmax: f64, ok: impl Fn(&Self, Pt) -> bool) -> Option<Pt> {
        let (x0, x1, y0, y1) = bbox(poly);
        for _ in 0..90 {
            let q = (self.range(x0, x1), self.range(y0, y1));
            let v = (q.0 - fr.c.0) * fr.f.0 + (q.1 - fr.c.1) * fr.f.1;
            if v < vmax && point_in_poly(q, poly) && ok(self, q) {
                return Some(q);
            }
        }
        None
    }

    fn along(&mut self, lot: &[Pt], fr: &Frame, vmax: f64, long: f64, near: f64, far: f64) -> Option<Frame> {
        let edge = |i: usize| (lot[i], lot[(i + 1) % lot.len()]);
        let fit: Vec<(usize, f64)> = (0..lot.len()).map(|i| { let (a, b) = edge(i); (i, (b.0 - a.0).hypot(b.1 - a.1)) }).filter(|e| e.1 > long + 0.4).collect();
        for _ in 0..24 {
            let &(i, l) = fit.get(((self.rng.unit_f32() * fit.len() as f32) as usize).min(fit.len().saturating_sub(1)))?;
            let (a, b) = edge(i);
            let s = self.range(long * 0.5 + 0.2, l - long * 0.5 - 0.2);
            let p = ((b.0 - a.0) / l, (b.1 - a.1) / l);
            let c = (a.0 + p.0 * s, a.1 + p.1 * s);
            let f = if point_in_poly((c.0 - p.1 * 0.3, c.1 + p.0 * 0.3), lot) { (-p.1, p.0) } else { (p.1, -p.0) };
            let line = Frame { c, f, p };
            let behind = [near, far].iter().all(|v| { let q = line.w(0.0, *v); (q.0 - fr.c.0) * fr.f.0 + (q.1 - fr.c.1) * fr.f.1 < vmax });
            let inside = line.rect(-long * 0.5, long * 0.5, near, far).iter().all(|q| self.m.in_bounds(pt(*q)) && point_in_poly(*q, lot));
            if behind && inside && self.rect_ok(&line, -long * 0.5, long * 0.5, near.max(WALL_CELL_M), far, 0, true) { return Some(line) }
        }
        None
    }

    fn house_on_lot(&mut self, li: usize, fr: &Frame, ext: Extent) {
        let outline = self.m.lots[li].outline.clone();
        let lot: Vec<Pt> = outline.iter().map(|&v| fp(v)).collect();
        self.lot = lot.clone();
        self.g.claim_poly(&lot);
        self.m.areas.push(Area::new(AreaKind::Yard, outline));
        let (pmin, pmax, fmin, _) = ext;
        let behind = fmin - 1.5;
        let near_line = |lot: &[Pt], q: Pt, r: f64| (0..lot.len()).any(|i| dist_seg(q, lot[i], lot[(i + 1) % lot.len()]) < r);
        let lot_v: Vec<Vec2> = lot.iter().map(|&q| pt(q)).collect();
        let in_lot = |p: Vec2| sim::map::point_in_polygon(p, &lot_v);
        let shown_kinds: Vec<YardKind> = self.m.yard_objects.iter().filter(|y| y.source != Source::Generated && in_lot(centroid_of(&y.outline))).map(|y| y.kind).collect();
        let shown = |k: &[YardKind]| shown_kinds.iter().any(|s| k.contains(s));
        let observed_beds: f32 = self.m.yard_objects.iter().filter(|y| y.source != Source::Generated && matches!(y.kind, YardKind::GardenBed | YardKind::RaisedBed) && in_lot(centroid_of(&y.outline))).map(|y| sim::map::signed_area(&y.outline).abs()).sum();
        let trees_here = self.m.props.iter().any(|p| p.kind == PropKind::Tree && in_lot(p.pos));
        let seen_lot = self.opts.trees_observed || (self.opts.observed || self.opts.elevation)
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
        let before = self.m.yard_objects.len();
        let yard_obj = |f: &mut Self, kind: YardKind, poly: Vec<Pt>, block: bool| {
            if block {
                f.g.stamp_poly(&poly, BLOCK);
            } else {
                f.g.soften_poly(&poly);
            }
            f.m.yard_objects.push(YardObject { colour: None, surface: None, kind, outline: poly.iter().map(|&q| pt(q)).collect(), height_m: kind.default_height_m(), source: Source::Generated });
        };
        if !self.opts.objects && !shown(&[YardKind::Patio, YardKind::Deck]) && pmax - pmin >= 3.0 && self.chance(model.patio) {
            let half = ((pmax - pmin) * 0.5 - 0.3).min(2.8);
            let depth = if back_m2 > 60.0 { 3.2 } else { 2.4 };
            'patio: for h in [half, 1.2] {
                for d in [depth, 2.4, 1.8] {
                    if self.rect_ok(fr, mid - h, mid + h, fmin - WALL_CELL_M, fmin - 0.15 - d, 0, true) {
                        let deck = self.chance(match self.m.region.as_str() { "na_east" | "na_west" | "au_east" | "au_south" | "nz" => 0.45, "uk_ireland" => 0.3, _ => 0.15 });
                        yard_obj(self, if deck { YardKind::Deck } else { YardKind::Patio }, fr.rect(mid - h, mid + h, fmin - 0.15, fmin - 0.15 - d), false);
                        break 'patio;
                    }
                }
            }
        }
        if !self.opts.objects && !shed_here && back_m2 >= ROOM_SHED_M2 && self.chance(model.shed) {
            for _ in 0..4 {
                let Some(line) = self.along(&lot, fr, fmin - 4.0, 2.8, 0.6, 3.0) else { break; };
                if self.outbuilding(&line, BuildingKind::Shed, 0.0, 1.8, 2.8, 2.4, 2.4) { break; }
            }
        }
        if observed_beds < back_m2 * 0.08 && self.chance(model.beds) {
            for _ in 0..2 + self.chance(0.4) as usize {
                for long in [6.0, 4.0, 2.5] {
                    if let Some(line) = self.along(&lot, fr, fmin - 1.5, long, 0.3, 1.3) {
                        yard_obj(self, YardKind::GardenBed, line.rect(-long * 0.5, long * 0.5, 0.3, 1.3), true);
                        break;
                    }
                }
            }
        }
        if observed_beds < back_m2 * 0.12 && back_m2 >= 20.0 && self.chance(model.raised + if cultivated { 0.35 } else { 0.0 }) {
            let rows = if cultivated && back_m2 > 80.0 { 3 } else { 2 };
            let long = rows as f64 * 2.2 - 1.0;
            if let Some(line) = self.along(&lot, fr, fmin - 3.5, long, 0.7, 3.4) {
                for row in 0..rows {
                    let u = row as f64 * 2.2 - long * 0.5;
                    yard_obj(self, YardKind::RaisedBed, line.rect(u, u + 1.2, 0.9, 3.3), true);
                }
            }
        }
        if !greenhouse_here && back_m2 >= ROOM_SHED_M2 && self.chance(model.greenhouse) {
            if let Some(line) = self.along(&lot, fr, fmin - 4.0, 2.8, 0.7, 3.0) {
                yard_obj(self, YardKind::Greenhouse, line.rect(-1.2, 1.2, 0.8, 2.6), true);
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
        if back_m2 >= 6.0 && self.m.yard_objects.len() == before {
            if let Some(q) = self.point_in_lot(&lot, fr, fmin - 0.6, |f, q| f.g.free(q) && near_line(&lot, q, 1.6)) {
                let bed = Frame { c: q, ..*fr }.rect(-0.8, 0.8, -0.35, 0.35);
                if bed.iter().all(|p| point_in_poly(*p, &lot) && self.m.in_bounds(pt(*p))) { yard_obj(self, YardKind::GardenBed, bed, true); }
            }
        }
        if self.chance(model.compost.max(self.st.compost)) {
            let site = [(fmin - 3.0, 1.5), (behind, f64::MAX)].into_iter().find_map(|(v, r)| self.point_in_lot(&lot, fr, v, |f, q| f.g.free(q) && near_line(&lot, q, r)));
            if let Some(q) = site {
                self.add_prop(PropKind::Compost, q, 0.8);
            }
        }
        if !shown(&[YardKind::Woodpile]) && self.chance(model.woodpile.max(self.st.woodpile)) {
            if let Some(line) = self.along(&lot, fr, fmin - 2.0, 2.4, 0.4, 1.6) {
                yard_obj(self, YardKind::Woodpile, line.rect(-1.0, 1.0, 0.4, 1.1), true);
            }
        }
        self.bins_for_house(fr, ext);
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

    fn lots(&mut self, sites: &[crate::plots::Site]) {
        let homes: Vec<usize> = sites.iter().map(|s| s.lot).collect();
        for li in (0..self.m.lots.len()).filter(|li| self.m.lots[*li].residential && !homes.contains(li)) {
            let outline = self.m.lots[li].outline.clone();
            self.g.claim_poly(&outline.iter().map(|&v| fp(v)).collect::<Vec<_>>());
            self.m.areas.push(Area::new(AreaKind::Yard, outline));
        }
        for s in sites {
            let fr = Frame { c: fp(s.frame.at), f: fp(s.frame.out), p: fp(s.frame.along) };
            self.house_on_lot(s.lot, &fr, (s.u0 as f64, s.u1 as f64, s.back as f64, s.front as f64));
        }
        self.lot.clear();
        for bi in 0..self.m.buildings.len() {
            let b = &self.m.buildings[bi];
            if !matches!(b.kind, BuildingKind::Apartments | BuildingKind::School | BuildingKind::Shop | BuildingKind::Restaurant) || sites.iter().any(|s| s.building == bi) { continue }
            let kind = b.kind;
            let Some(f) = crate::plots::Frame::of(self.m, b) else { continue };
            let e = b.footprint.iter().map(|p| f.uv(*p)).fold((f64::MAX, f64::MIN, f64::MAX, f64::MIN), |e: Extent, (u, v)| (e.0.min(u as f64), e.1.max(u as f64), e.2.min(v as f64), e.3.max(v as f64)));
            if self.m.areas.iter().any(|a| a.kind.green() && a.contains(f.at)) { continue }
            self.commercial(&Frame { c: fp(f.at), f: fp(f.out), p: fp(f.along) }, kind, e);
        }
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
        if !self.opts.observed && !self.opts.trees_observed && !self.opts.elevation {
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
        }
    }
}

pub fn fill_with(m: &mut MapData, seed: u64, opts: &FillOptions, sites: &[crate::plots::Site]) {
    let n = m.width.max(m.height).ceil() as usize;
    let mut g = Grid { n, occ: vec![0; n * n], claim: vec![false; n * n] };
    for (i, b) in m.buildings.iter().enumerate() {
        g.stamp_poly(&b.footprint.iter().map(|&v| fp(v)).collect::<Vec<_>>(), i as u32 + 1);
    }
    for a in m.areas.iter().filter(|a| matches!(a.kind, AreaKind::Water | AreaKind::Wetland)) {
        g.stamp_poly(&a.polygon.iter().map(|&v| fp(v)).collect::<Vec<_>>(), BLOCK);
    }
    for a in m.areas.iter().filter(|a| a.kind == AreaKind::Yard || a.kind.green()) {
        g.claim_poly(&a.polygon.iter().map(|&v| fp(v)).collect::<Vec<_>>());
    }
    for ways in [&m.roads, &m.alleys, &m.paths, &m.railways] {
        for w in ways.iter() {
            for s in w.points.windows(2) {
                g.stamp_seg(fp(s[0]), fp(s[1]), w.outer_half() as f64 + 0.3);
            }
        }
    }
    for y in &m.yard_objects {
        g.soften_poly(&y.outline.iter().map(|&v| fp(v)).collect::<Vec<_>>());
    }
    for p in m.props.iter().filter(|p| p.kind == PropKind::Tree) {
        g.soften_seg(fp(p.pos), fp(p.pos), 1.0);
    }
    for f in &m.fences {
        for s in f.points.windows(2) { g.soften_seg(fp(s[0]), fp(s[1]), 0.3); }
    }
    g.stamp_disc(fp(m.spawn), 2.5);
    let st = style(&m.region);
    let mut f = Filler { m, opts, g, rng: Rng::new(seed), st, lot: Vec::new() };
    f.lots(sites);
    f.parks();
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

pub fn cut_fences_on_streets(m: &mut MapData) -> usize {
    m.build_index();
    let map = m.clone();
    let over = move |p: Vec2| {
        let cover = map.footing(p).cover;
        (cover.carriageway() && map.kerb_edge(p) < -0.15 || cover == sim::map::Cover::Sidewalk && map.roads.iter().any(|w| crate::streets::in_walk(w, p))
            || map.areas.iter().any(|a| a.kind == AreaKind::Water && a.contains(p) && a.edge_distance(p) > 0.3)) && !map.on_bridge(p)
    };
    cut_fences_where(m, &over, 1, true)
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
