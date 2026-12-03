
use sim::core::rng::Rng;
use sim::map::{door_of, MapData, PassageKind, Prop, PropKind, Store, StoreCategory, Vec2};

const BENCH_SALT: u64 = 0xBE9C_4000_0000_0021;

pub fn main_store(m: &MapData, bi: usize) -> Option<&Store> {
    let st = m.stores_in(bi);
    st.iter().find(|s| matches!(s.category, StoreCategory::Supermarket | StoreCategory::Department)).or_else(|| st.first())
}

pub fn shop_fronts(m: &MapData) -> Vec<(Vec2, Vec2, Vec2)> {
    (0..m.buildings.len())
        .flat_map(|bi| sim::map::shop_slots(m, bi).into_iter().map(|s| {
            let half = s.along * (s.width * 0.5);
            (s.centre - half, s.centre + half, s.out)
        }))
        .collect()
}

pub fn in_front_of_shop(shops: &[(Vec2, Vec2, Vec2)], p: Vec2) -> bool {
    shops.iter().any(|&(a, b, o)| sim::map::dist_seg(p, a, b) < 5.0 && (p - a.lerp(b, 0.5)).dot(o) > 0.0)
}

pub fn clear_shopfront_dumpsters(m: &mut MapData) {
    let shops = shop_fronts(m);
    if !shops.is_empty() {
        m.retain_props(|_, p| p.kind != PropKind::Dumpster || !in_front_of_shop(&shops, p.pos));
    }
}

pub fn add_dumpsters(m: &mut MapData) {
    m.build_index();
    let shops = shop_fronts(m);
    if !shops.is_empty() {
        m.retain_props(|_, p| p.kind != PropKind::Dumpster || !in_front_of_shop(&shops, p.pos));
    }
    let mut add = Vec::new();
    for bi in 0..m.buildings.len() {
        let want: usize = m.stores_in(bi).iter().map(|s| s.category.dumpsters()).sum::<usize>().min(4);
        if want == 0 { continue; }
        let b = &m.buildings[bi];
        let door = door_of(b, &m.roads);
        let shop_edges: Vec<usize> = sim::map::shop_slots(m, bi).into_iter().map(|s| s.edge).collect();
        let poly = &b.footprint;
        let n = poly.len();
        let sgn = if sim::map::signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
        let away = door.map(|d| -d.out).unwrap_or(Vec2::new(0.0, 1.0));
        let best = (0..n)
            .filter(|i| !shop_edges.contains(i) && door.is_none_or(|d| d.edge != *i))
            .filter_map(|i| {
                let (a, c) = (poly[i], poly[(i + 1) % n]);
                let len = a.dist(c);
                let o = -(c - a).perp() * (sgn / len.max(1e-3));
                let probe = a.lerp(c, 0.5) + o * 1.8;
                let street_face = m.roads.iter().any(|w| !w.service && sim::map::dist_to_way(probe, w) < w.outer_half() + 2.5);
                (len >= 3.0 && !street_face && !in_front_of_shop(&shops, probe)).then(|| (i, o, o.dot(away)))
            })
            .max_by(|a, b| a.2.total_cmp(&b.2));
        let Some((i, o, _)) = best else { continue };
        let (a, c) = (poly[i], poly[(i + 1) % n]);
        for k in 0..want {
            let p = a.lerp(c, (k as f32 + 1.0) / (want as f32 + 1.0)) + o * 1.6;
            let near = m.props.iter().any(|q| (q.kind == PropKind::Dumpster && q.pos.dist(p) < 4.0) || (q.kind == PropKind::Tree && q.pos.dist(p) < 2.2));
            if near || m.is_blocked(p) || !m.in_bounds(p) || p.dist(m.spawn) < 2.0 || in_front_of_shop(&shops, p) { continue; }
            if m.roads.iter().any(|w| sim::map::dist_to_way(p, w) < w.outer_half() + 0.5) { continue; }
            add.push(Prop { kind: PropKind::Dumpster, pos: p });
        }
    }
    m.props.extend(add);
}

pub fn add_benches(m: &mut MapData, seed: u64) {
    let mut rng = Rng::new(seed ^ BENCH_SALT);
    let mut add: Vec<Prop> = Vec::new();
    for bi in 0..m.buildings.len() {
        let stores = m.stores_in(bi);
        let seating = stores.iter().any(|s| s.outdoor_seating);
        let takeaway = stores.iter().any(|s| s.takeaway || matches!(s.category, StoreCategory::FastFood | StoreCategory::Cafe | StoreCategory::Bakery | StoreCategory::IceCream));
        if !seating && (!takeaway || rng.unit_f32() >= 0.5) { continue; }
        let Some(d) = door_of(&m.buildings[bi], &m.roads) else { continue };
        let slots: &[f32] = if seating { &[2.0, -2.0, 3.8, -3.8] } else { &[2.0, -2.0, 3.5, -3.5] };
        let want = if seating { 2 } else { 1 };
        let mut placed = 0;
        for &s in slots {
            let p = d.at + d.out * 0.9 + d.along * s;
            if crate::street_furniture::free(m, p, &add) {
                add.push(Prop { kind: PropKind::Bench, pos: p });
                placed += 1;
                if placed >= want { break; }
            }
        }
    }
    m.props.extend(add);
}

pub fn apply_hours(m: &mut MapData, day: usize, minute: u16) {
    for k in 0..m.interiors.len() {
        let bi = m.interiors[k].building as usize;
        let Some(s) = main_store(m, bi) else { continue };
        let open = s.hours.open_at(day, minute);
        let Some(d) = door_of(&m.buildings[bi], &m.roads) else { continue };
        let (a, c) = (m.buildings[bi].footprint[d.edge], m.buildings[bi].footprint[(d.edge + 1) % m.buildings[bi].footprint.len()]);
        for p in m.interiors[k].passages.iter_mut() {
            if !matches!(p.kind, PassageKind::DoorGap | PassageKind::OpenDoor) || p.gap_w_cm < 80.0 || sim::map::dist_seg(p.centre(), a, c) >= 0.6 { continue; }
            (p.kind, p.headroom_m, p.gap_h_cm) = if open { (PassageKind::OpenDoor, 2.0, 200.0) } else { (PassageKind::DoorGap, 0.015, 1.5) };
        }
    }
}

pub fn set_store_entrances(m: &mut MapData) -> usize {
    use sim::map::{point_in_polygon, YardKind};
    let paved: Vec<&Vec<Vec2>> = m.areas.iter().filter(|a| a.kind.lot()).map(|a| &a.polygon).collect();
    let drives: Vec<&Vec<Vec2>> = m.yard_objects.iter().filter(|y| y.kind == YardKind::Driveway).map(|y| &y.outline).collect();
    let mut set: Vec<(usize, u32)> = Vec::new();
    for bi in 0..m.buildings.len() {
        if m.stores_in(bi).is_empty() { continue; }
        let poly = &m.buildings[bi].footprint;
        let n = poly.len();
        if n < 3 { continue; }
        let s = if sim::map::signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
        let edge_clear = |e: usize, min_len: f32| -> Option<(Vec2, Vec2, Vec2, f32)> {
            let (a, c) = (poly[e], poly[(e + 1) % n]);
            let len = a.dist(c);
            if len < min_len { return None; }
            let u = (c - a) / len;
            let out = -u.perp() * s;
            let mid = a.lerp(c, 0.5);
            [0.5, 1.0, 1.5].into_iter().all(|d| { let p = mid + out * d; m.in_bounds(p) && !m.is_blocked_scan(p) }).then_some((a, u, out, len))
        };
        if let Some(ent) = m.stores_in(bi).iter().find_map(|st| st.entrance) {
            let by_poi = (0..n)
                .filter(|&e| edge_clear(e, 3.0).is_some())
                .min_by(|&e1, &e2| sim::map::dist_seg(ent, poly[e1], poly[(e1 + 1) % n]).total_cmp(&sim::map::dist_seg(ent, poly[e2], poly[(e2 + 1) % n])));
            if let Some(e) = by_poi {
                set.push((bi, e as u32));
                continue;
            }
        }
        if sim::map::signed_area(poly).abs() < 400.0 { continue; }
        let mut best: Option<(usize, u32)> = None;
        for e in 0..n {
            let Some((a, u, out, len)) = edge_clear(e, 10.0) else { continue };
            let mut hits = 0u32;
            let steps = (len / 3.0).ceil() as usize;
            for k in 0..steps {
                let base = a + u * ((k as f32 + 0.5) * len / steps as f32);
                for d in (4..=34).step_by(3) {
                    let p = base + out * d as f32;
                    if paved.iter().any(|q| point_in_polygon(p, q)) || drives.iter().any(|q| point_in_polygon(p, q)) { hits += 1; }
                }
            }
            if hits > 0 && best.is_none_or(|bb| hits > bb.1) { best = Some((e, hits)); }
        }
        if let Some((e, _)) = best { set.push((bi, e as u32)); }
    }
    let k = set.len();
    for (bi, e) in set { m.buildings[bi].entrance = Some(e); }
    k
}
