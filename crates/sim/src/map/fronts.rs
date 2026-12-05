use super::{bbox, centroid, dist_seg, dist_to_way, door_of, point_in_polygon, roof_height, signed_area, vary, Building, BuildingKind, Door, MapData, Store, StoreCategory, StreetClass, Vec2, WallKind, YardKind, YardObject};

pub const PORCH_DEEP: f32 = 2.1;
pub const PORCH_FLOOR: f32 = 0.45;
pub const BAY: [(f32, f32); 4] = [(-1.1, 0.0), (-0.75, 0.65), (0.75, 0.65), (1.1, 0.0)];
const DENSE_SHARE: f32 = 0.24;
const SHOP_UNIT_M: f32 = 5.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Era {
    Historic,
    Interwar,
    Postwar,
    Recent,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Front {
    pub edge: usize,
    pub a: Vec2,
    pub u: Vec2,
    pub out: Vec2,
    pub door: Option<f32>,
    pub garage: Option<(f32, f32)>,
    pub porch: Option<(f32, f32, f32, f32)>,
    pub bay: Option<(f32, f32)>,
    pub unit: Option<f32>,
    pub dormers: Vec<(f32, f32, f32, f32, f32)>,
}

impl Front {
    pub fn at(&self, d: f32, out: f32) -> Vec2 {
        self.a + self.u * d + self.out * out
    }
}

pub fn dense_core(map: &MapData) -> bool {
    map.buildings.iter().map(|b| signed_area(&b.footprint).abs()).sum::<f32>() > DENSE_SHARE * (map.width * map.height).max(1.0)
}

pub fn era(b: &Building, map: &MapData) -> Era {
    match b.year {
        Some(y) if y < 1919 => Era::Historic,
        Some(y) if y < 1946 => Era::Interwar,
        Some(y) if y < 1986 => Era::Postwar,
        Some(_) => Era::Recent,
        None => match b.kind {
            BuildingKind::Terrace | BuildingKind::Apartments | BuildingKind::Shop | BuildingKind::Restaurant if matches!(b.wall, WallKind::Brick | WallKind::Stone | WallKind::Plaster) && dense_core(map) => Era::Historic,
            BuildingKind::Other | BuildingKind::School => Era::Postwar,
            _ => Era::Interwar,
        },
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub era: Era,
    pub storey_h: f32,
    pub bay_w: f32,
    pub porch: bool,
    pub bay_storeys: u8,
    pub dormers: bool,
}

pub fn style(b: &Building, map: &MapData, seed: u32) -> Style {
    let e = era(b, map);
    let house = matches!(b.kind, BuildingKind::House | BuildingKind::Terrace);
    let (storey, bay_w) = match e {
        Era::Historic => (3.2, 2.3),
        Era::Interwar => (2.9, 2.6),
        Era::Postwar => (2.8, 2.9),
        Era::Recent => (2.9, 3.0),
    };
    let storeys = b.storey_count();
    let measured = (b.height - 0.3) / storeys.max(1) as f32;
    let old = matches!(e, Era::Historic | Era::Interwar);
    let rise = super::pitched_roof(b).map_or(b.roof.rise_m, |r| (r.ridge - r.eave).max(b.roof.rise_m));
    let mut s = Style {
        era: e,
        storey_h: if b.storeys >= 1.0 && (2.5..4.5).contains(&measured) { measured } else { storey },
        bay_w: bay_w * (0.92 + (seed % 5) as f32 * 0.04),
        porch: b.kind == BuildingKind::House && storeys <= 2 && !dense_core(map) && seed >> 7 & 3 == 0,
        bay_storeys: if house && old && seed >> 9 & 3 == 0 { storeys.min(2) } else { 0 },
        dormers: house && rise >= 2.1 && seed >> 11 & 3 != 0,
    };
    if let Some(hs) = b.style {
        use area::HouseStyle as H;
        match hs {
            H::Cape => { s.dormers = rise >= 1.6; s.bay_w = s.bay_w.min(2.5); s.bay_storeys = 0; }
            H::Colonial => { s.bay_w = s.bay_w.min(2.45); s.bay_storeys = 0; }
            H::Ranch => { s.dormers = false; s.bay_storeys = 0; s.bay_w *= 1.15; s.porch &= seed >> 7 & 3 == 0; }
            H::RaisedRanch | H::SplitLevel => { s.dormers = false; s.bay_storeys = 0; s.porch = false; s.bay_w *= 1.12; }
            H::Contemporary => { s.dormers = false; s.bay_storeys = 0; s.porch = false; s.bay_w *= 1.22; }
            H::Bungalow => { s.porch = b.kind == BuildingKind::House; s.bay_storeys = 0; }
            H::Townhouse => { s.bay_w = s.bay_w.min(2.35); s.porch = false; }
            H::MultiFamily | H::Conventional => {}
        }
    }
    s
}

fn garage_span(map: &MapData, a: Vec2, u: Vec2, out: Vec2, len: f32) -> Option<(f32, f32)> {
    if len < 3.0 {
        return None;
    }
    let at = |s: f32, o: f32| a + u * s + out * o;
    let b = at(len, 0.0);
    let (lo, hi) = (Vec2::new(a.x.min(b.x) - 5.0, a.y.min(b.y) - 5.0), Vec2::new(a.x.max(b.x) + 5.0, a.y.max(b.y) + 5.0));
    let drives: Vec<_> = map.yard_objects.iter().filter(|y| y.kind == YardKind::Driveway).filter(|y| {
        let (p, q) = bbox(&y.outline);
        p.x <= hi.x && q.x >= lo.x && p.y <= hi.y && q.y >= lo.y
    }).collect();
    let on_drive = |p: Vec2| drives.iter().any(|y| point_in_polygon(p, &y.outline));
    let on_street = |p: Vec2| {
        map.roads.iter().chain(&map.alleys).any(|w| dist_to_way(p, w) <= w.width * 0.5 + 0.5)
            || map.areas.iter().any(|ar| ar.kind.carriage() && ar.contains(p))
    };
    let (mut best, mut from): ((f32, f32), Option<f32>) = ((0.0, 0.0), None);
    let step = 0.3;
    let mut d = 0.3;
    while d <= len - 0.3 + 1e-3 {
        let near = on_drive(at(d, 0.9));
        let approach = on_drive(at(d, 3.3)) || on_street(at(d, 3.3)) || on_street(at(d, 4.8));
        match (near && approach, from) {
            (true, None) => from = Some(d),
            (false, Some(s)) => {
                if d - step - s > best.1 - best.0 {
                    best = (s, d - step);
                }
                from = None;
            }
            _ => {}
        }
        d += step;
    }
    if let Some(s) = from.filter(|s| len - 0.3 - s > best.1 - best.0) {
        best = (s, len - 0.3);
    }
    let w = best.1 - best.0;
    let door = if w >= 4.6 { 4.9f32.min(w + 0.3) } else { 2.7f32.min(w + 0.3) };
    let m = (best.0 + best.1) * 0.5;
    (w >= 2.4).then(|| ((m - door * 0.5).max(0.25), (m + door * 0.5).min(len - 0.25)))
}

fn is_home_front(b: &Building) -> bool {
    !matches!(b.kind, BuildingKind::Shed | BuildingKind::Garage | BuildingKind::Shop | BuildingKind::Restaurant)
        && matches!(b.wall, WallKind::Brick | WallKind::Wood | WallKind::Plaster | WallKind::Stone)
}

impl MapData {
    pub fn has_detached_garage(&self, bi: usize) -> bool {
        let cen = centroid(&self.buildings[bi].footprint);
        self.lots.iter().find(|l| point_in_polygon(cen, &l.outline)).is_some_and(|l| {
            self.buildings.iter().enumerate().any(|(j, g)| j != bi && g.kind == BuildingKind::Garage && point_in_polygon(centroid(&g.footprint), &l.outline))
        })
    }

    pub fn garage_candidates(&self, bi: usize) -> Vec<(Vec2, Vec2, Vec2, f32)> {
        let b = &self.buildings[bi];
        let poly = &b.footprint;
        let n = poly.len();
        let entry = door_of(b, &self.roads);
        let skip_home = !is_home_front(b) || b.height < 2.5 || (b.garage.is_none_or(|g| g.attached != Some(true)) && self.has_detached_garage(bi));
        let mut out = Vec::new();
        for i in 0..n {
            let (mut a, mut q) = (poly[i], poly[(i + 1) % n]);
            if signed_area(poly) < 0.0 { std::mem::swap(&mut a, &mut q); }
            let len = a.dist(q);
            if len < 2.4 { continue; }
            let u = (q - a) / len;
            let o = Vec2::new(u.y, -u.x);
            let here = entry.filter(|d| d.edge == i);
            let span = if b.kind == BuildingKind::Garage && here.is_some() && len >= 2.6 && b.height >= 2.2 {
                let w = if len >= 5.6 { 4.9 } else { (len - 0.4).min(2.7) };
                Some((len * 0.5 - w * 0.5, len * 0.5 + w * 0.5))
            } else if !skip_home {
                let door = here.map(|d| (d.at - a).dot(u));
                garage_span(self, a, u, o, len).filter(|&(g0, g1)| door.is_none_or(|d| g1 < d - 0.7 || g0 > d + 0.7))
            } else {
                None
            };
            if let Some((g0, g1)) = span {
                out.push((a + u * ((g0 + g1) * 0.5), u, o, g1 - g0));
            }
        }
        out
    }
}

pub fn front_of(map: &MapData, bi: usize) -> Vec<Front> {
    let b = &map.buildings[bi];
    let poly = &b.footprint;
    let n = poly.len();
    let entry = door_of(b, &map.roads);
    let shed = matches!(b.kind, BuildingKind::Shed | BuildingKind::Garage);
    let home = is_home_front(b);
    let shop = is_shop_front(map, bi, entry);
    let cen = centroid(poly);
    let seed = vary(cen.x, cen.y, 17 + bi as u32);
    let look = style(b, map, seed >> 2);
    let it = map.interior_of(bi);
    let ways = || it.into_iter().flat_map(|it| &it.passages).filter(|p| p.kind.is_entry());
    let mut out = Vec::new();
    for i in 0..n {
        let (mut a, mut q) = (poly[i], poly[(i + 1) % n]);
        if signed_area(poly) < 0.0 {
            std::mem::swap(&mut a, &mut q);
        }
        let d = q - a;
        let len = d.len();
        if len < 2.4 { continue; }
        let u = d / len;
        let mut f = Front { edge: i, a, u, out: Vec2::new(u.y, -u.x), door: None, garage: None, porch: None, bay: None, unit: None, dormers: Vec::new() };
        let here = entry.filter(|d| d.edge == i);
        if let Some(it) = it {
            f.garage = it.passages.iter().find_map(|p| {
                if p.kind != super::PassageKind::GarageDoorGap {
                    return None;
                }
                let (out_p, in_p) = if !point_in_polygon(p.a, poly) { (p.a, p.b) } else { (p.b, p.a) };
                let dir = out_p - in_p;
                let dl = dir.len().max(1e-6);
                if (dir / dl).dot(f.out) < 0.7 || dist_seg(p.centre(), a, q) > 0.35 {
                    return None;
                }
                let pos = (p.centre() - a).dot(u);
                Some(((pos - p.half_width_m).max(0.2), (pos + p.half_width_m).min(len - 0.2)))
            });
        } else if b.kind == BuildingKind::Garage && here.is_some() && len >= 2.6 && b.height >= 2.2 {
            let w = if len >= 5.6 { 4.9 } else { (len - 0.4).min(2.7) };
            f.garage = Some((len * 0.5 - w * 0.5, len * 0.5 + w * 0.5));
        }
        if let Some(d) = here.filter(|_| !shed) {
            let door = (d.at - a).dot(u);
            let clear = |d: f32, o: f32| {
                let p = f.at(d, o);
                !map.is_blocked(p) && !map.roads.iter().any(|w| dist_to_way(p, w) < w.width * 0.5 + 0.5)
            };
            let free = |d0: f32, d1: f32| f.garage.is_none_or(|(g0, g1)| d1 < g0 - 0.3 || d0 > g1 + 0.3);
            let built = |p: Vec2| map.yard_objects.iter().any(|y| matches!(y.kind, YardKind::Porch | YardKind::Deck | YardKind::Bay) && point_in_polygon(p, &y.outline));
            let w = (len * 0.55).clamp(2.4, 6.5).min(len - 0.4);
            let c0 = if len >= 4.0 { door.clamp(w * 0.5 + 0.2, len - w * 0.5 - 0.2) } else { door };
            let porch = look.porch && !shop && len >= 4.0 && free(c0 - w * 0.5, c0 + w * 0.5) && clear(c0, PORCH_DEEP + 1.2) && clear(c0 - w * 0.5, PORCH_DEEP) && clear(c0 + w * 0.5, PORCH_DEEP)
                && !(-2..=2).any(|k| built(f.at(c0 + w * 0.25 * k as f32, PORCH_DEEP * 0.3)));
            let cols = (len / look.bay_w).floor().max(1.0) as i32;
            let spot = (0..cols).map(|k| len * (k as f32 + 0.5) / cols as f32).filter(|d| (d - door).abs() > 1.9 && *d > 1.2 && *d < len - 1.2).max_by(|x, y| (x - door).abs().total_cmp(&(y - door).abs()));
            let bay = spot.filter(|&d| look.bay_storeys > 0 && !shop && len >= 4.5 && free(d - 1.2, d + 1.2) && clear(d, 1.2)).map(|d| (d, (look.bay_storeys as f32 * look.storey_h - 0.1).min(b.height - 0.3)));
            f = Front { door: Some(door), porch: porch.then_some((c0, w, door, (look.storey_h - 0.2).min(b.height - 0.3))), bay, ..f };
        }
        let street = || map.roads.iter().chain(&map.alleys).chain(&map.paths).any(|w| w.width > 2.5 && dist_to_way(f.at(len * 0.5, 9.0), w) < w.width * 0.5 + 4.0);
        let cols = (len / look.bay_w).floor().max(1.0) as i32;
        if look.dormers && cols >= 2 && (here.is_some() || street()) {
            let ks = if cols >= 4 { vec![1, cols - 2] } else { vec![cols / 2] };
            f.dormers = ks.into_iter().filter_map(|k| {
                let d = len * (k as f32 + 0.5) / cols as f32;
                let rh = |d: f32, t: f32| roof_height(b, f.at(d, -t));
                let (t0, y0) = (0.7, rh(d, 0.7));
                let level = [-0.8f32, 0.8].iter().all(|s| (rh(d + s, t0) - y0).abs() <= 0.15);
                let t1 = (1..40).map(|i| t0 + i as f32 * 0.15).find(|&t| rh(d, t) >= y0 + 1.85)?;
                (y0 >= b.base_m + b.height + 0.2 && level).then_some((d, t0, t1, y0 - b.base_m, y0 + 1.35 - b.base_m))
            }).collect();
        }
        let warm = map.climate.as_ref().is_some_and(|c| c.max_temp_c >= 26.0);
        if home && here.is_none() && b.height >= 2.4 && warm && seed.rotate_left(i as u32 * 5) >> 3 & 3 == 0 {
            f.unit = [0.85, 0.15, 0.5].map(|k| len * k).into_iter().find(|&d| {
                f.garage.is_none_or(|(g0, g1)| d < g0 - 0.8 || d > g1 + 0.8)
                    && [-0.6, 0.0, 0.6].iter().all(|s| !map.is_blocked(f.at(d + s, 1.1)) && !map.is_blocked(f.at(d + s, 0.4)))
                    && ways().all(|p| dist_seg(f.at(d, 0.5), p.a, p.b) > 1.3)
            });
        }
        if f.unit.is_some() || f.garage.is_some() || f.door.is_some() || !f.dormers.is_empty() {
            out.push(f);
        }
    }
    out
}

pub fn porch_floors(map: &MapData, bi: usize) -> Vec<YardObject> {
    front_of(map, bi).iter().filter_map(|f| Some((f, f.porch?))).flat_map(|(f, (c0, w, door, _))| {
        let slab = move |d: f32, half: f32, o0: f32, o1: f32, height_m: f32| YardObject { kind: YardKind::Deck, outline: vec![f.at(d - half, o0), f.at(d + half, o0), f.at(d + half, o1), f.at(d - half, o1)], height_m, colour: None, surface: None, source: super::Source::Generated };
        std::iter::once(slab(c0, w * 0.5, 0.0, PORCH_DEEP, PORCH_FLOOR)).chain(porch_steps(PORCH_FLOOR).map(move |(out, top)| slab(door, 0.7, PORCH_DEEP + out - 0.155, PORCH_DEEP + out + 0.155, top)))
    }).collect()
}

pub fn porch_steps(deck: f32) -> impl Iterator<Item = (f32, f32)> {
    let n = (deck / 0.18).round().max(1.0) as i32;
    (0..n).map(move |i| (0.15 + 0.28 * i as f32, deck * (n - i) as f32 / (n + 1) as f32))
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShopSlot {
    pub store: Option<Store>,
    pub edge: usize,
    pub centre: Vec2,
    pub along: Vec2,
    pub out: Vec2,
    pub width: f32,
    pub sign_y: f32,
    pub anchor: bool,
}

fn commercial_purpose(p: &str) -> bool {
    let lo = p.to_ascii_lowercase();
    ["commercial", "retail", "shop", "office", "mixed", "hotel", "bank", "cafe", "restaurant", "market", "mall", "store", "salon", "clinic", "pharmacy"]
        .iter()
        .any(|k| lo.contains(k))
}

fn non_retail_purpose(p: &str) -> bool {
    let lo = p.to_ascii_lowercase();
    ["industrial", "warehouse", "manufactur", "storage", "hangar", "factory", "church", "cathedral", "chapel", "mosque", "temple", "synagogue", "parking", "garage", "substation", "silo", "barn", "farm", "school", "university", "hospital"]
        .iter()
        .any(|k| lo.contains(k))
}

fn is_shop_front(map: &MapData, bi: usize, door: Option<Door>) -> bool {
    let b = &map.buildings[bi];
    if matches!(b.kind, BuildingKind::Shop | BuildingKind::Restaurant) || !map.stores_in(bi).is_empty() {
        return true;
    }
    if !matches!(b.kind, BuildingKind::Apartments | BuildingKind::Terrace | BuildingKind::Other) {
        return false;
    }
    if b.kind == BuildingKind::Other && (b.wall == WallKind::Metal || b.purpose.as_deref().is_some_and(non_retail_purpose)) {
        return false;
    }
    if b.purpose.as_deref().is_some_and(commercial_purpose) {
        return true;
    }
    let Some(d) = door else { return false };
    let Some(road) = map
        .roads
        .iter()
        .filter(|w| !w.service)
        .min_by(|a, b| dist_to_way(d.at, a).total_cmp(&dist_to_way(d.at, b)))
    else {
        return false;
    };
    if dist_to_way(d.at, road) > road.outer_half() + 6.5 {
        return false;
    }
    let cen = centroid(&b.footprint);
    let near_commercial = map
        .buildings
        .iter()
        .enumerate()
        .filter(|&(j, o)| {
            j != bi
                && (matches!(o.kind, BuildingKind::Shop | BuildingKind::Restaurant)
                    || !map.stores_in(j).is_empty()
                    || o.purpose.as_deref().is_some_and(commercial_purpose))
                && centroid(&o.footprint).dist(cen) <= 55.0
        })
        .count();
    let corridor = matches!(road.class, Some(StreetClass::Arterial | StreetClass::Collector)) && road.walked();
    near_commercial >= 2 || (corridor && (near_commercial >= 1 || dense_core(map)))
}

pub fn shop_slots(map: &MapData, bi: usize) -> Vec<ShopSlot> {
    use StoreCategory as C;
    let b = &map.buildings[bi];
    let door = door_of(b, &map.roads);
    if !is_shop_front(map, bi, door) {
        return Vec::new();
    }
    let Some(door) = door else { return Vec::new() };
    let mut stores = map.stores_in(bi).to_vec();
    let rank = |c: C| match c {
        C::Supermarket | C::Department | C::Hardware | C::Furniture | C::Electronics | C::Sports => 0,
        C::Pharmacy | C::Clothing | C::PetStore | C::Books => 1,
        C::Other | C::Bank => 3,
        _ => 2,
    };
    stores.sort_by_key(|s| (rank(s.category), s.brand_colour.is_none()));
    let (poly, n) = (&b.footprint, b.footprint.len());
    let s = if signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
    let wall = |e: usize| {
        let (a, c) = (poly[e], poly[(e + 1) % n]);
        let len = (c - a).len().max(1e-3);
        let u = (c - a) / len;
        (a, u, Vec2::new(u.y * s, -u.x * s), len)
    };
    let (a, u, _, len) = wall(door.edge);
    let at = (door.at - a).dot(u).clamp(0.0, len);
    let small_y = (b.height - 0.55).clamp(2.15, 3.25).min((b.height - 0.45).max(1.85));
    let slot = |e: usize, t: f32, width: f32, anchor: bool| {
        let (a, along, out, _) = wall(e);
        ShopSlot { store: None, edge: e, centre: a + along * t, along, out, width, sign_y: if anchor { (b.height - 0.9).clamp(2.8, (b.height - 0.7).max(2.8)).max(2.6) } else { small_y }, anchor }
    };
    let clear = |e: usize| {
        let (a, u, o, len) = wall(e);
        let m = a + u * (len * 0.5) + o * 3.0;
        !map.buildings.iter().enumerate().any(|(j, x)| j != bi && point_in_polygon(m, &x.footprint))
    };
    let street_facing = |e: usize| {
        let (a, u, o, len) = wall(e);
        let m = a + u * (len * 0.5) + o * 2.5;
        map.roads.iter().any(|w| !w.service && dist_to_way(m, w) <= w.outer_half() + 8.0)
    };
    let big = len >= 24.0 && stores.first().is_some_and(|st| rank(st.category) == 0);
    let (mut slots, mut primary, mut extra) = (Vec::new(), Vec::new(), Vec::new());
    if big {
        let aw = (len * 0.45).clamp(16.0, 40.0).min(len - 1.0);
        let c = at.clamp(aw * 0.5 + 0.5, len - aw * 0.5 - 0.5);
        slots.push(slot(door.edge, c, aw, true));
        primary.extend([(door.edge, 0.5, c - aw * 0.5 - 0.5, c), (door.edge, c + aw * 0.5 + 0.5, len - 0.5, c)]);
    } else {
        primary.push((door.edge, 0.5, len - 0.5, at));
    }
    let mut others: Vec<usize> = (0..n).filter(|&e| e != door.edge && wall(e).3 >= 5.0 && clear(e)).collect();
    others.sort_by(|&x, &y| wall(y).3.total_cmp(&wall(x).3));
    for e in others {
        let elen = wall(e).3;
        if street_facing(e) {
            primary.push((e, 0.5, elen - 0.5, elen * 0.5));
        } else if elen >= 7.0 {
            extra.push((e, 0.5, elen - 0.5, elen * 0.5));
        }
    }
    let fill = |spans: Vec<(usize, f32, f32, f32)>, slots: &mut Vec<ShopSlot>| {
        for (e, lo, hi, centre) in spans {
            let avail = hi - lo;
            if avail < 2.2 {
                continue;
            }
            let k = (avail / SHOP_UNIT_M).floor().max(1.0) as usize;
            let step = avail / k as f32;
            let w = if k == 1 { (avail * 0.95).min(SHOP_UNIT_M) } else { (step - 0.15).max(2.0) };
            let mut here: Vec<f32> = (0..k).map(|i| lo + step * (i as f32 + 0.5)).collect();
            here.sort_by(|x, y| (x - centre).abs().total_cmp(&(y - centre).abs()));
            slots.extend(here.into_iter().map(|t| slot(e, t, w, false)));
        }
    };
    fill(primary, &mut slots);
    let primary_count = slots.len();
    if slots.len() < stores.len() {
        fill(extra, &mut slots);
        slots.truncate(stores.len().max(primary_count));
    }
    for (sl, st) in slots.iter_mut().zip(stores) {
        sl.store = Some(st);
    }
    slots
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::{Hours, Source, Way};

    fn rect(x: f32, y: f32, w: f32, d: f32) -> Vec<Vec2> {
        vec![Vec2::new(x, y), Vec2::new(x + w, y), Vec2::new(x + w, y + d), Vec2::new(x, y + d)]
    }

    #[test]
    fn shop_slots_use_5m_bays_do_not_truncate_and_enable_corridor_fronts() {
        let mut m = MapData { width: 140.0, height: 100.0, ..Default::default() };
        let mut road = Way::new(vec![Vec2::new(5.0, 20.0), Vec2::new(135.0, 20.0)], 8.0);
        road.class = Some(StreetClass::Arterial);
        m.roads.push(road);

        let shop = Building::new(BuildingKind::Shop, rect(10.0, 27.0, 25.0, 12.0), 5.0);
        let apt = Building::new(BuildingKind::Apartments, rect(40.0, 27.0, 18.0, 14.0), 15.0);
        let terrace = Building::new(BuildingKind::Terrace, rect(62.0, 27.0, 12.0, 10.0), 9.0);
        let mut office = Building::new(BuildingKind::Other, rect(78.0, 27.0, 14.0, 12.0), 10.0);
        office.purpose = Some("commercial".into());
        let mut warehouse = Building::new(BuildingKind::Other, rect(96.0, 27.0, 16.0, 12.0), 8.0);
        warehouse.wall = WallKind::Metal;
        warehouse.purpose = Some("warehouse".into());
        m.buildings = vec![shop, apt, terrace, office, warehouse];

        m.stores.push(Store {
            building: 0,
            name: "Bakery".into(),
            brand: String::new(),
            brand_wikidata: String::new(),
            category: StoreCategory::Bakery,
            hours: Hours { days: [(480, 1080); 7] },
            hours_known: false,
            source: Source::Places,
            brand_colour: None,
            secondary_colour: None,
            cuisine: None,
            entrance: None,
            drive_through: false,
            outdoor_seating: false,
            takeaway: false,
        });

        let s0 = shop_slots(&m, 0);
        assert!(s0.len() >= 4, "expected >= 4 bays on 25 m shopfront, got {}", s0.len());
        assert_eq!(s0.iter().filter(|s| s.store.is_some()).count(), 1);
        assert!(!shop_slots(&m, 1).is_empty());
        assert!(!shop_slots(&m, 2).is_empty());
        assert!(!shop_slots(&m, 3).is_empty());
        assert!(shop_slots(&m, 4).is_empty());
    }
}
