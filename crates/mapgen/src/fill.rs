use area::geom::{bbox, centroid, dist_seg, dist_to_boundary, point_in_polygon, signed_area};
use crate::plots::Frame;
use sim::core::rng::Rng;
use sim::map::{Area, AreaKind, Building, BuildingKind, MapData, Prop, PropKind, Source, Vec2, YardKind, YardObject};

pub const DEFAULT_SEED: u64 = 0x5EED_0001;

const BLOCK: u32 = u32::MAX;
const SOFT: u32 = u32::MAX - 1;

#[derive(Default)]
pub struct FillOptions {
    pub observed: bool,
    pub objects: bool,
    pub trees_observed: bool,
    pub public_trees_observed: bool,
    pub elevation: bool,
}

pub fn enclosure_hints(a: &area::Area) -> (bool, bool, bool) {
    let (mut walls, mut hedges, mut tall_fences, mut total) = (0usize, 0usize, 0usize, 0usize);
    for b in a.barriers.iter().chain(a.properties.iter().flat_map(|p| &p.yard.barriers)) {
        total += 1;
        match b.kind {
            area::BarrierKind::Wall => walls += 1,
            area::BarrierKind::Hedge => hedges += 1,
            area::BarrierKind::Fence if b.height_m.is_some_and(|h| h >= 1.65) => tall_fences += 1,
            _ => {}
        }
    }
    for s in a.properties.iter().flat_map(|p| &p.lot.sides) {
        if let Some(bar) = s.barrier {
            total += 1;
            match bar.kind {
                area::BarrierKind::Wall => walls += 1,
                area::BarrierKind::Hedge => hedges += 1,
                area::BarrierKind::Fence if bar.height_m >= 1.65 => tall_fences += 1,
                _ => {}
            }
        }
    }
    let arid = a.climate.as_ref().is_some_and(|c| c.arid);
    let walled = arid || (total >= 8 && walls * 10 >= total * 4);
    let hedged = !arid && total >= 8 && hedges * 10 >= total * 4;
    let privacy_fenced = !arid && !walled && total >= 8 && tall_fences * 10 >= total * 5;
    (walled, hedged, privacy_fenced)
}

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
    if back_m2 < 6.0 {
        return 0.0;
    }
    let y = yard_model(region);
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
    g: area::grid::GridBounds,
    occ: Vec<u32>,
    claim: Vec<bool>,
}

impl Grid {
    fn idx(&self, p: Vec2) -> Option<usize> {
        (p.x >= 0.0 && p.y >= 0.0 && p.x < self.g.cols as f32 && p.y < self.g.rows as f32).then(|| self.g.slot(p))
    }
    fn free(&self, p: Vec2) -> bool {
        self.idx(p).is_some_and(|i| self.occ[i] == 0)
    }
    fn cells(&self, lo: Vec2, hi: Vec2) -> impl Iterator<Item = (usize, Vec2)> + '_ {
        let (x0, x1, y0, y1) = self.g.rect_range(lo, hi);
        (y0..=y1).flat_map(move |cy| (x0..=x1).map(move |cx| (self.g.idx(cx, cy), Vec2::new(cx as f32 + 0.5, cy as f32 + 0.5))))
    }
    fn stamp_poly(&mut self, poly: &[Vec2], val: u32, soft: bool) {
        let (lo, hi) = bbox(poly);
        self.g.for_rect(lo, hi, |cx, cy, k| {
            if (!soft || self.occ[k] == 0) && { let c = Vec2::new(cx as f32 + 0.5, cy as f32 + 0.5); point_in_polygon(c, poly) || dist_to_boundary(poly, c) <= 0.71 } {
                self.occ[k] = val;
            }
        });
    }
    fn stamp_seg(&mut self, a: Vec2, b: Vec2, r: f32, val: u32, soft: bool) {
        let pad = Vec2::new(r, r);
        let (lo, hi) = (Vec2::new(a.x.min(b.x), a.y.min(b.y)) - pad, Vec2::new(a.x.max(b.x), a.y.max(b.y)) + pad);
        self.g.for_rect(lo, hi, |cx, cy, k| {
            if (!soft || self.occ[k] == 0) && dist_seg(Vec2::new(cx as f32 + 0.5, cy as f32 + 0.5), a, b) <= r {
                self.occ[k] = val;
            }
        });
    }
    fn claim_poly(&mut self, poly: &[Vec2]) {
        let (lo, hi) = bbox(poly);
        self.g.for_rect(lo, hi, |cx, cy, k| {
            if point_in_polygon(Vec2::new(cx as f32 + 0.5, cy as f32 + 0.5), poly) { self.claim[k] = true; }
        });
    }
}

type Extent = (f32, f32, f32, f32);

struct Filler<'a> {
    m: &'a mut MapData,
    opts: &'a FillOptions,
    g: Grid,
    rng: Rng,
    st: Style,
    lot: Vec<Vec2>,
}

const WALL_CELL_M: f32 = 1.2;
pub(crate) const COMMON_HOMES: usize = 3;

impl Filler<'_> {
    fn chance(&mut self, p: f64) -> bool {
        (self.rng.unit_f32() as f64) < p
    }
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.rng.unit_f32()
    }

    fn rect_ok(&self, fr: &Frame, u0: f32, u1: f32, v0: f32, v1: f32, own: u32, claimed_ok: bool) -> bool {
        let (nu, nv) = (((u1 - u0).abs().ceil() as usize).max(1), ((v1 - v0).abs().ceil() as usize).max(1));
        for i in 0..=nu {
            for j in 0..=nv {
                let q = fr.p(u0 + (u1 - u0) * i as f32 / nu as f32, v0 + (v1 - v0) * j as f32 / nv as f32);
                if claimed_ok && !self.lot.is_empty() && !point_in_polygon(q, &self.lot) || !self.m.in_bounds(q) { return false; }
                let Some(k) = self.g.idx(q) else { return false };
                let soft_ok = !claimed_ok && self.g.occ[k] == SOFT;
                if (self.g.occ[k] != 0 && self.g.occ[k] != own && !soft_ok) || (!claimed_ok && self.g.claim[k]) {
                    return false;
                }
            }
        }
        true
    }

    fn prop_near(&mut self, kind: PropKind, at: Vec2, rmax: i32, clear: f32) -> bool {
        let Some(q) = std::iter::once(Vec2::ZERO)
            .chain(area::geom::ring_offsets(rmax as f32, 1.0, 16))
            .map(|d| at + d)
            .find(|&q| self.g.free(q) && self.g.free(q + Vec2::new(0.5, 0.0)) && self.g.free(q - Vec2::new(0.5, 0.0)))
        else { return false };
        self.add_prop(kind, q, clear);
        true
    }

    fn add_prop(&mut self, kind: PropKind, q: Vec2, clear: f32) {
        if kind == PropKind::Tree && (self.opts.trees_observed || self.m.props.iter().any(|p| p.kind == PropKind::Tree && p.pos.dist(q) < 4.5)
            || self.m.buildings.iter().any(|b| dist_to_boundary(&b.footprint, q) < 2.5)) { return; }
        self.m.props.push(Prop { kind, pos: q });
        if clear > 0.0 {
            self.g.stamp_seg(q, q, clear, BLOCK, false);
        }
    }

    fn point_in_lot(&mut self, poly: &[Vec2], fr: &Frame, vmax: f32, ok: impl Fn(&Self, Vec2) -> bool) -> Option<Vec2> {
        let (lo, hi) = bbox(poly);
        for _ in 0..90 {
            let q = Vec2::new(self.range(lo.x, hi.x), self.range(lo.y, hi.y));
            if fr.uv(q).1 < vmax && point_in_polygon(q, poly) && ok(self, q) {
                return Some(q);
            }
        }
        None
    }

    fn along(&mut self, lot: &[Vec2], fr: &Frame, vmax: f32, long: f32, near: f32, far: f32) -> Option<Frame> {
        let edge = |i: usize| (lot[i], lot[(i + 1) % lot.len()]);
        let fit: Vec<(usize, f32)> = (0..lot.len()).map(|i| { let (a, b) = edge(i); (i, a.dist(b)) }).filter(|e| e.1 > long + 0.4).collect();
        for _ in 0..24 {
            let &(i, l) = fit.get(((self.rng.unit_f32() * fit.len() as f32) as usize).min(fit.len().saturating_sub(1)))?;
            let (a, b) = edge(i);
            let s = self.range(long * 0.5 + 0.2, l - long * 0.5 - 0.2);
            let along = (b - a) / l;
            let at = a + along * s;
            let perp = along.perp();
            let out = if point_in_polygon(at + perp * 0.3, lot) { perp } else { -perp };
            let line = Frame { at, along, out };
            let behind = [near, far].iter().all(|&v| fr.uv(line.p(0.0, v)).1 < vmax);
            let inside = line.rect(-long * 0.5, long * 0.5, near, far).iter().all(|&q| self.m.in_bounds(q) && point_in_polygon(q, lot));
            if behind && inside && self.rect_ok(&line, -long * 0.5, long * 0.5, near.max(WALL_CELL_M), far, 0, true) { return Some(line) }
        }
        None
    }

    fn house_on_lot(&mut self, li: usize, fr: &Frame, ext: Extent) {
        let lot = self.m.lots[li].outline.clone();
        self.lot = lot.clone();
        self.g.claim_poly(&lot);
        self.m.areas.push(Area::new(AreaKind::Yard, lot.clone()));
        let (pmin, pmax, fmin, _) = ext;
        let behind = fmin - 1.5;
        let in_lot = |p: Vec2| point_in_polygon(p, &lot);
        let shown_kinds: Vec<YardKind> = self.m.yard_objects.iter().filter(|y| y.source != Source::Generated && in_lot(centroid(&y.outline))).map(|y| y.kind).collect();
        let shown = |k: &[YardKind]| shown_kinds.iter().any(|s| k.contains(s));
        let observed_beds: f32 = self.m.yard_objects.iter().filter(|y| y.source != Source::Generated && matches!(y.kind, YardKind::GardenBed | YardKind::RaisedBed) && in_lot(centroid(&y.outline))).map(|y| signed_area(&y.outline).abs()).sum();
        let trees_here = self.m.props.iter().any(|p| p.kind == PropKind::Tree && in_lot(p.pos));
        let seen_lot = self.opts.trees_observed || (self.opts.observed || self.opts.elevation) && (trees_here || !shown_kinds.is_empty());
        let shed_here = self.m.buildings.iter().any(|b| b.kind == BuildingKind::Shed && in_lot(centroid(&b.footprint)));
        let greenhouse_here = shown(&[YardKind::Greenhouse]) || self.m.buildings.iter().any(|b| b.kind == BuildingKind::Greenhouse && in_lot(centroid(&b.footprint)));
        let (lo, hi) = bbox(&lot);
        let back_m2 = self.g.cells(lo, hi).filter(|&(_, q)| fr.uv(q).1 < fmin && point_in_polygon(q, &lot) && self.g.free(q)).count() as f32;
        let model = yard_model(&self.m.region);
        let cultivated = shown(&[YardKind::RaisedBed]) || greenhouse_here || self.chance(0.25);
        let mid = (pmin + pmax) * 0.5;
        let before = self.m.yard_objects.len();
        let yard_obj = |f: &mut Self, kind: YardKind, poly: Vec<Vec2>, block: bool| {
            f.g.stamp_poly(&poly, if block { BLOCK } else { SOFT }, !block);
            f.m.yard_objects.push(YardObject { colour: None, surface: None, kind, outline: poly, height_m: kind.default_height_m(), source: Source::Generated });
        };
        if !shown(&[YardKind::Patio, YardKind::Deck]) && pmax - pmin >= 3.0 && self.chance(model.patio) {
            let half = ((pmax - pmin) * 0.5 - 0.3).min(2.8);
            let depth = if back_m2 > 60.0 { 3.2 } else { 2.4 };
            'patio: for h in [half, 1.2] {
                for d in [depth, 2.4, 1.8] {
                    let rect = fr.rect(mid - h, mid + h, fmin - 0.15, fmin - 0.15 - d);
                    if rect.iter().all(|&p| self.m.in_bounds(p)) && self.rect_ok(fr, mid - h, mid + h, fmin - WALL_CELL_M, fmin - 0.15 - d, 0, true) {
                        let deck = self.chance(match self.m.region.as_str() { "na_east" | "na_west" | "au_east" | "au_south" | "nz" => 0.45, "uk_ireland" => 0.3, _ => 0.15 });
                        yard_obj(self, if deck { YardKind::Deck } else { YardKind::Patio }, rect, false);
                        break 'patio;
                    }
                }
            }
        }
        if !self.opts.objects && !shed_here && back_m2 >= ROOM_SHED_M2 && self.chance(model.shed) {
            for _ in 0..4 {
                let Some(line) = self.along(&lot, fr, fmin - 4.0, 2.8, 0.6, 3.0) else { break; };
                if self.shed_at(&line) { break; }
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
            let long = rows as f32 * 2.2 - 1.0;
            if let Some(line) = self.along(&lot, fr, fmin - 3.5, long, 0.7, 3.4) {
                for row in 0..rows {
                    let u = row as f32 * 2.2 - long * 0.5;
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
            if let Some(q) = self.point_in_lot(&lot, fr, fmin - 0.6, |f, q| f.g.free(q) && dist_to_boundary(&lot, q) < 1.6) {
                let bed = Frame { at: q, ..*fr }.rect(-0.8, 0.8, -0.35, 0.35);
                if bed.iter().all(|&p| point_in_polygon(p, &lot) && self.m.in_bounds(p)) { yard_obj(self, YardKind::GardenBed, bed, true); }
            }
        }
        if self.chance(model.compost.max(self.st.compost)) {
            let site = [(fmin - 3.0, 1.5), (behind, f32::MAX)].into_iter().find_map(|(v, r)| self.point_in_lot(&lot, fr, v, |f, q| f.g.free(q) && dist_to_boundary(&lot, q) < r));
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

    fn shed_at(&mut self, fr: &Frame) -> bool {
        let (u0, u1, v0, v1) = (-1.4, 1.4, 0.6, 3.0);
        if !self.rect_ok(fr, u0 - 0.4, u1 + 0.4, v0 - 0.4, v1 + 0.4, 0, true) || !self.rect_ok(fr, -0.7, 0.7, v1 + 0.4, v1 + 1.6, 0, true) {
            return false;
        }
        self.g.stamp_poly(&fr.rect(u0 - 0.4, u1 + 0.4, v0 - 0.4, v1 + 0.4), BLOCK, false);
        let mut b = Building::new(BuildingKind::Shed, fr.rect(u0, u1, v0, v1), 2.4);
        b.entrance = Some(2);
        self.m.buildings.push(b);
        self.g.stamp_poly(&fr.rect(-0.7, 0.7, v1 + 0.4, v1 + 1.6), SOFT, true);
        true
    }

    fn lots(&mut self, sites: &[crate::plots::Site]) {
        let homes: Vec<usize> = sites.iter().map(|s| s.lot).collect();
        for li in (0..self.m.lots.len()).filter(|li| self.m.lots[*li].residential && !homes.contains(li)) {
            let outline = self.m.lots[li].outline.clone();
            self.g.claim_poly(&outline);
            let home_count = self.m.buildings.iter().filter(|b| crate::plots::is_home(b) && point_in_polygon(centroid(&b.footprint), &outline)).count();
            let kind = if home_count >= COMMON_HOMES || signed_area(&outline).abs() > 2500.0 { AreaKind::Grass } else { AreaKind::Yard };
            self.m.areas.push(Area::new(kind, outline));
        }
        for s in sites {
            self.house_on_lot(s.lot, &s.frame, (s.u0, s.u1, s.back, s.front));
        }
        self.lot.clear();
        for bi in 0..self.m.buildings.len() {
            let b = &self.m.buildings[bi];
            if !matches!(b.kind, BuildingKind::Apartments | BuildingKind::School | BuildingKind::Shop | BuildingKind::Restaurant) || sites.iter().any(|s| s.building == bi) { continue }
            let kind = b.kind;
            let Some(f) = Frame::of(self.m, b) else { continue };
            let e = b.footprint.iter().map(|p| f.uv(*p)).fold((f32::MAX, f32::MIN, f32::MAX, f32::MIN), |e: Extent, (u, v)| (e.0.min(u), e.1.max(u), e.2.min(v), e.3.max(v)));
            if self.m.areas.iter().any(|a| a.kind.green() && a.contains(f.at)) { continue }
            self.commercial(&f, kind, e);
        }
    }

    fn bins_for_house(&mut self, fr: &Frame, (pmin, pmax, fmin, fmax): Extent) {
        let front = self.m.region == "uk_ireland" && pmax - pmin < 7.0;
        for k in 0..if pmax - pmin < 9.0 { 1 } else { self.st.house_bins.min(2) } {
            let at = if self.st.bins_rear {
                fr.p((pmax - 0.6 - 0.8 * k as f32).max(pmin + 0.3), fmin - 1.0)
            } else if front {
                fr.p((pmax - 0.6 - 0.8 * k as f32).max(pmin + 0.3), fmax + 0.9)
            } else {
                fr.p(pmax + 0.8, fmax - 1.0 - 0.8 * k as f32)
            };
            if !self.prop_near(PropKind::Bin, at, 4, 0.5) {
                self.prop_near(PropKind::Bin, fr.p(pmax + 1.0, (fmin + fmax) * 0.5), 6, 0.5);
            }
        }
    }

    fn commercial(&mut self, fr: &Frame, kind: BuildingKind, (pmin, pmax, fmin, _): Extent) {
        let back = fr.p((pmin + pmax) * 0.5, fmin - 1.8);
        match kind {
            BuildingKind::Apartments if !self.st.dumpsters => {
                for k in 1..=3 { self.prop_near(PropKind::Bin, fr.p(pmin + k as f32, fmin - 1.0), 5, 0.5); }
            }
            BuildingKind::Shop if !self.st.dumpsters => {
                self.prop_near(PropKind::Bin, back, 6, 0.5);
                self.prop_near(PropKind::Bin, fr.p(pmin + 1.5, fmin - 1.0), 6, 0.5);
            }
            _ => { self.prop_near(PropKind::Dumpster, back, 6, 1.6); }
        }
    }

    fn scatter(&mut self, poly: &[Vec2], kind: PropKind, count: usize, clear: f32) {
        let (lo, hi) = bbox(poly);
        let mut placed = 0;
        for _ in 0..count * 12 {
            if placed == count { break; }
            let q = Vec2::new(self.range(lo.x, hi.x), self.range(lo.y, hi.y));
            if point_in_polygon(q, poly) && self.g.free(q) {
                self.add_prop(kind, q, clear);
                placed += 1;
            }
        }
    }

    fn parks(&mut self) {
        if !self.opts.observed && !self.opts.trees_observed && !self.opts.public_trees_observed && !self.opts.elevation {
            let woods: Vec<Vec<Vec2>> = self.m.areas.iter().filter(|a| a.kind == AreaKind::Wood).map(|a| a.polygon.clone()).collect();
            for poly in woods {
                self.scatter(&poly, PropKind::Tree, ((signed_area(&poly).abs() / 64.0) as usize).min(2500), 3.0);
            }
        }
        if !self.opts.observed && !self.opts.trees_observed && !self.opts.public_trees_observed {
            let parks: Vec<Vec<Vec2>> = self.m.areas.iter().filter(|a| a.kind == AreaKind::Park).map(|a| a.polygon.clone()).collect();
            for poly in parks {
                self.scatter(&poly, PropKind::Tree, ((signed_area(&poly).abs() / 300.0) as usize).min(70), 1.5);
            }
        }
    }
}

pub fn fill_with(m: &mut MapData, seed: u64, opts: &FillOptions, sites: &[crate::plots::Site]) {
    let g_bounds = area::grid::GridBounds::from_size(m.width.max(1.0), m.height.max(1.0), 1.0);
    let mut g = Grid { occ: vec![0; g_bounds.len()], claim: vec![false; g_bounds.len()], g: g_bounds };
    for (i, b) in m.buildings.iter().enumerate() { g.stamp_poly(&b.footprint, i as u32 + 1, false); }
    for a in m.areas.iter().filter(|a| matches!(a.kind, AreaKind::Water | AreaKind::Wetland)) { g.stamp_poly(&a.polygon, BLOCK, false); }
    for a in m.areas.iter().filter(|a| a.kind == AreaKind::Yard || a.kind.green()) { g.claim_poly(&a.polygon); }
    for ways in [&m.roads, &m.alleys, &m.paths, &m.railways] {
        for w in ways.iter() {
            for s in w.points.windows(2) { g.stamp_seg(s[0], s[1], w.outer_half() + 0.3, BLOCK, false); }
        }
    }
    for y in &m.yard_objects { g.stamp_poly(&y.outline, SOFT, true); }
    for p in m.props.iter().filter(|p| p.kind == PropKind::Tree) { g.stamp_seg(p.pos, p.pos, 1.0, SOFT, true); }
    for f in &m.fences {
        for s in f.points.windows(2) { g.stamp_seg(s[0], s[1], 0.3, SOFT, true); }
    }
    g.stamp_seg(m.spawn, m.spawn, 2.5, BLOCK, false);
    let st = style(&m.region);
    let mut f = Filler { m, opts, g, rng: Rng::new(seed), st, lot: Vec::new() };
    f.lots(sites);
    f.parks();
}

pub fn open_driveways(m: &mut MapData) -> usize {
    open_driveways_only(m) + cut_fences_along_walls(m)
}

pub fn cut_fences_in_buildings(m: &mut MapData) -> usize {
    let boxes: Vec<(Vec2, Vec2)> = m.buildings.iter().map(|b| bbox(&b.footprint)).collect();
    crate::boundaries::cut_fences(m, |m, p, _| {
        boxes.iter().zip(&m.buildings).any(|((lo, hi), b)| {
            p.x >= lo.x - 0.1 && p.y >= lo.y - 0.1 && p.x <= hi.x + 0.1 && p.y <= hi.y + 0.1
                && (point_in_polygon(p, &b.footprint) || dist_to_boundary(&b.footprint, p) < 0.08)
        })
    }, 1, 0.6, false)
}

pub fn cut_fences_on_streets(m: &mut MapData) -> usize {
    m.build_index();
    crate::boundaries::cut_fences(m, |m, p, _| {
        let cover = m.footing(p).cover;
        (cover.carriageway() && m.kerb_edge(p) < -0.15
            || cover == sim::map::Cover::Sidewalk && m.roads.iter().any(|w| crate::streets::in_walk(w, p))
            || m.areas.iter().any(|a| a.kind == AreaKind::Water && a.contains(p) && a.edge_distance(p) > 0.3))
            && !m.on_bridge(p)
    }, 1, 0.6, false)
}

pub fn cut_fences_along_walls(m: &mut MapData) -> usize {
    let boxes: Vec<(Vec2, Vec2)> = m.buildings.iter().map(|b| bbox(&b.footprint)).collect();
    crate::boundaries::cut_fences(m, |m, p, dir| {
        boxes.iter().zip(&m.buildings).any(|((lo, hi), b)| {
            if !(p.x >= lo.x - 0.5 && p.x <= hi.x + 0.5 && p.y >= lo.y - 0.5 && p.y <= hi.y + 0.5) { return false }
            let fp = &b.footprint;
            (0..fp.len()).any(|i| {
                let (a, b) = (fp[i], fp[(i + 1) % fp.len()]);
                (b - a).norm().dot(dir).abs() > 0.85 && dist_seg(p, a, b) < 0.48
            })
        })
    }, 10, 0.6, true)
}

fn open_driveways_only(m: &mut MapData) -> usize {
    let drives: Vec<(Vec2, Vec2, Vec<Vec2>, Vec2)> = m.yard_objects.iter().filter(|y| y.kind == YardKind::Driveway)
        .map(|y| { let (lo, hi) = bbox(&y.outline); (lo, hi, y.outline.clone(), crate::enclosure::drive_axis(m, &y.outline)) }).collect();
    let aprons: Vec<(Vec2, Vec2, Vec2, f32)> = (0..m.buildings.len()).flat_map(|bi| m.garage_candidates(bi))
        .map(|(mid, u, out, w)| (mid, u, out, w * 0.5 + 0.35)).collect();
    if drives.is_empty() && aprons.is_empty() { return 0; }
    const NEAR: f32 = 0.8;
    crate::boundaries::cut_fences(m, |_, p, dir| {
        drives.iter().any(|(lo, hi, o, ax)| {
            p.x >= lo.x - NEAR && p.x <= hi.x + NEAR && p.y >= lo.y - NEAR && p.y <= hi.y + NEAR && {
                let across = dir.dot(*ax).abs() < 0.7;
                (point_in_polygon(p, o) && (across || dist_to_boundary(o, p) > 0.45)) || (across && dist_to_boundary(o, p) < NEAR)
            }
        }) || aprons.iter().any(|&(c, u, out, half)| {
            let d = p - c;
            d.dot(u).abs() <= half && (-0.2..=2.2).contains(&d.dot(out))
        })
    }, 6, 0.6, false)
}

pub fn shares_wall(a: &[Vec2], b: &[Vec2], samples: usize) -> bool {
    let mut n = 0;
    for i in 0..a.len() {
        let (p, q) = (a[i], a[(i + 1) % a.len()]);
        let k = (p.dist(q) / 0.5).ceil().max(1.0) as usize;
        for j in 0..k {
            if dist_to_boundary(b, p.lerp(q, j as f32 / k as f32)) < 0.3 {
                n += 1;
                if n >= samples { return true; }
            }
        }
    }
    false
}
