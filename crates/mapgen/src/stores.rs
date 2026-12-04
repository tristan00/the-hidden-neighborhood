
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

fn rear_edge(m: &MapData, bi: usize, shops: &[(Vec2, Vec2, Vec2)], min_len: f32) -> Option<(Vec2, Vec2, Vec2, Vec2, f32)> {
    let b = &m.buildings[bi];
    let poly = &b.footprint;
    let n = poly.len();
    if n < 3 {
        return None;
    }
    let door = door_of(b, &m.roads);
    let shop_edges: Vec<usize> = sim::map::shop_slots(m, bi).into_iter().map(|s| s.edge).collect();
    let sgn = if sim::map::signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
    let away = door.map(|d| -d.out).unwrap_or(Vec2::new(0.0, 1.0));
    (0..n)
        .filter(|i| !shop_edges.contains(i) && door.is_none_or(|d| d.edge != *i))
        .filter_map(|i| {
            let (a, c) = (poly[i], poly[(i + 1) % n]);
            let len = a.dist(c);
            let u = (c - a) / len.max(1e-3);
            let o = -u.perp() * sgn;
            let probe = a.lerp(c, 0.5) + o * 1.8;
            let street_face = m.roads.iter().any(|w| !w.service && sim::map::dist_to_way(probe, w) < w.outer_half() + 2.5);
            (len >= min_len && !street_face && !in_front_of_shop(shops, probe)).then(|| (a, c, u, o, len, o.dot(away)))
        })
        .max_by(|a, b| a.5.total_cmp(&b.5))
        .map(|(a, c, u, o, len, _)| (a, c, u, o, len))
}

pub fn add_dumpsters(m: &mut MapData) {
    m.build_index();
    clear_shopfront_dumpsters(m);
    let shops = shop_fronts(m);
    let mut add = Vec::new();
    for bi in 0..m.buildings.len() {
        let want: usize = m.stores_in(bi).iter().map(|s| s.category.dumpsters()).sum::<usize>().min(4);
        if want == 0 { continue; }
        let Some((a, c, _, o, _)) = rear_edge(m, bi, &shops, 3.0) else { continue };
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

pub fn add_back_of_house(m: &mut MapData, seed: u64) {
    let mut rng = Rng::new(seed ^ 0xB041_5E00_0000_0077);
    let shops = shop_fronts(m);
    let mut add_props: Vec<Prop> = Vec::new();
    let mut add_facing: Vec<(Vec2, Vec2)> = Vec::new();
    let mut add_yards: Vec<sim::map::YardObject> = Vec::new();
    for bi in 0..m.buildings.len() {
        let stores = m.stores_in(bi);
        let b = &m.buildings[bi];
        let commercial = matches!(b.kind, sim::map::BuildingKind::Shop | sim::map::BuildingKind::Restaurant)
            || !stores.is_empty()
            || (b.kind == sim::map::BuildingKind::Other && sim::map::signed_area(&b.footprint).abs() >= 200.0);
        if !commercial {
            continue;
        }
        let Some((a, c, u, o, len)) = rear_edge(m, bi, &shops, 3.2) else { continue };
        let b = &m.buildings[bi];
        let poly = &b.footprint;
        let spot_ok = |p: Vec2, props: &[Prop]| {
            m.in_bounds(p)
                && !m.is_blocked_scan(p)
                && !in_front_of_shop(&shops, p)
                && !m.footing(p).cover.carriageway()
                && !matches!(m.footing(p).cover, sim::map::Cover::Sidewalk | sim::map::Cover::Footway)
                && !m.roads.iter().any(|w| sim::map::dist_to_way(p, w) < w.outer_half() + 0.5)
                && !m.fences.iter().any(|f| f.points.windows(2).any(|s| sim::map::dist_seg(p, s[0], s[1]) < 0.5))
                && !m.props.iter().chain(props).any(|q| q.pos.dist(p) < 1.35)
                && p.dist(m.spawn) > 2.0
        };
        let mut dock_guard: Option<Vec<Vec2>> = None;
        if len >= 6.0 && sim::map::signed_area(poly).abs() >= 100.0 {
            let (hl, hw) = ((len * 0.24).clamp(1.5, 2.5), 0.9);
            let step_reach = sim::map::loading_dock_spec(hw * 2.0, 1.05).step_reach();
            for &t in &[0.5f32, 0.35, 0.65, 0.25, 0.75] {
                let dc = a.lerp(c, t) + o * 0.95;
                let su = sim::map::outward_u(m, dc, u);
                let dock = vec![dc - su * hl - o * hw, dc + su * hl - o * hw, dc + su * hl + o * hw, dc - su * hl + o * hw];
                let guard = vec![
                    dc - su * (hl + 0.55) - o * (hw + 0.45),
                    dc + su * (hl + step_reach + 0.55) - o * (hw + 0.45),
                    dc + su * (hl + step_reach + 0.55) + o * (hw + 0.45),
                    dc - su * (hl + 0.55) + o * (hw + 0.45),
                ];
                let clear = guard.iter().all(|p| m.in_bounds(*p) && !m.footing(*p).cover.carriageway() && !m.roads.iter().any(|w| sim::map::dist_to_way(*p, w) < w.outer_half() + 0.4))
                    && !m.buildings.iter().enumerate().any(|(j, ob)| j != bi && guard.iter().any(|p| sim::map::point_in_polygon(*p, &ob.footprint)))
                    && !m.props.iter().chain(&add_props).any(|pr| sim::map::point_in_polygon(pr.pos, &guard) || sim::map::dist_to_boundary(&guard, pr.pos) < 0.75)
                    && !m.drainpipes.iter().any(|d| sim::map::point_in_polygon(d.pos, &guard))
                    && !m.yard_objects.iter().chain(&add_yards).any(|y| guard.iter().any(|p| sim::map::point_in_polygon(*p, &y.outline)) || y.outline.iter().any(|p| sim::map::point_in_polygon(*p, &guard)));
                if clear {
                    add_yards.push(sim::map::YardObject { kind: sim::map::YardKind::LoadingDock, outline: dock, height_m: 1.05, source: sim::map::Source::Generated, colour: None, surface: None });
                    dock_guard = Some(guard);
                    break;
                }
            }
        }
        let food_biz = b.kind == sim::map::BuildingKind::Restaurant || stores.iter().any(|s| s.category.serves_food() || matches!(s.category, StoreCategory::Supermarket | StoreCategory::Bakery | StoreCategory::Convenience));
        let slots: &[(f32, f32, PropKind)] = if food_biz {
            &[(0.16, 1.35, PropKind::GreaseTrap), (0.84, 1.4, PropKind::PalletStack), (0.72, 1.4, PropKind::CrateStack), (0.26, 0.48, PropKind::ExhaustVent)]
        } else {
            &[(0.18, 1.4, PropKind::PalletStack), (0.82, 1.4, PropKind::CrateStack), (0.28, 0.48, PropKind::ExhaustVent)]
        };
        for &(t, off, kind) in slots {
            if kind == PropKind::CrateStack && rng.unit_f32() < 0.25 {
                continue;
            }
            for dt in [0.0f32, -0.08, 0.08, -0.16, 0.16] {
                let tt = (t + dt).clamp(0.08, 0.92);
                let p = a.lerp(c, tt) + o * off;
                let hits_dock = dock_guard.as_ref().is_some_and(|g| sim::map::point_in_polygon(p, g) || sim::map::dist_to_boundary(g, p) < 0.45);
                let hits_yard = m.yard_objects.iter().chain(&add_yards).any(|y| sim::map::point_in_polygon(p, &y.outline) || sim::map::dist_to_boundary(&y.outline, p) < 0.55);
                if !hits_dock && !hits_yard && spot_ok(p, &add_props) {
                    add_props.push(Prop { kind, pos: p });
                    add_facing.push((p, o));
                    break;
                }
            }
        }
    }
    m.props.extend(add_props);
    m.prop_facing.extend(add_facing);
    m.yard_objects.extend(add_yards);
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
    let mut set: Vec<(usize, u32, Option<f32>)> = Vec::new();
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
                let (a, c) = (poly[e], poly[(e + 1) % n]);
                let t = (area::geom::nearest_on_segment(ent, a, c).dist(a) / a.dist(c).max(1e-3)).clamp(0.15, 0.85);
                set.push((bi, e as u32, Some(t)));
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
        if let Some((e, _)) = best { set.push((bi, e as u32, None)); }
    }
    let k = set.len();
    for (bi, e, t) in set {
        m.buildings[bi].entrance = Some(e);
        m.buildings[bi].entrance_t = t;
    }
    k
}
