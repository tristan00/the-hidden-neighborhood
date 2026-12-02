
use sim::core::rng::Rng;
use sim::map::{door_of, MapData, PassageKind, Prop, PropKind, Store, StoreCategory, Vec2};

const BENCH_SALT: u64 = 0xBE9C_4000_0000_0021;

pub fn main_store(m: &MapData, bi: usize) -> Option<&Store> {
    let st = m.stores_in(bi);
    st.iter().find(|s| matches!(s.category, StoreCategory::Supermarket | StoreCategory::Department)).or_else(|| st.first())
}

pub fn add_dumpsters(m: &mut MapData) {
    m.build_index();
    let mut add = Vec::new();
    for bi in 0..m.buildings.len() {
        let want: usize = m.stores_in(bi).iter().map(|s| s.category.dumpsters()).sum::<usize>().min(4);
        if want == 0 {
            continue;
        }
        let b = &m.buildings[bi];
        let door = door_of(b, &m.roads);
        let poly = &b.footprint;
        let n = poly.len();
        let sgn = if sim::map::signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
        let away = door.map(|d| Vec2::new(-d.out.x, -d.out.y)).unwrap_or(Vec2::new(0.0, 1.0));
        let best = (0..n)
            .filter_map(|i| {
                let (a, c) = (poly[i], poly[(i + 1) % n]);
                let len = (c.x - a.x).hypot(c.y - a.y);
                (len >= 3.0).then(|| {
                    let o = Vec2::new((c.y - a.y) / len * sgn, -(c.x - a.x) / len * sgn);
                    (i, len, o, o.x * away.x + o.y * away.y)
                })
            })
            .max_by(|a, b| a.3.total_cmp(&b.3));
        let Some((i, len, o, _)) = best else { continue };
        let (a, c) = (poly[i], poly[(i + 1) % n]);
        for k in 0..want {
            let t = (k as f32 + 1.0) / (want as f32 + 1.0);
            let p = Vec2::new(a.x + (c.x - a.x) * t + o.x * 1.6, a.y + (c.y - a.y) * t + o.y * 1.6);
            let _ = len;
            let near = m.props.iter().any(|q| (q.kind == PropKind::Dumpster && (q.pos.x - p.x).hypot(q.pos.y - p.y) < 4.0) || (q.kind == PropKind::Tree && (q.pos.x - p.x).hypot(q.pos.y - p.y) < 2.2));
            if near || m.is_blocked(p) || !m.in_bounds(p) || (p.x - m.spawn.x).hypot(p.y - m.spawn.y) < 2.0 {
                continue;
            }
            if m.roads.iter().any(|w| sim::map::dist_to_way(p, w) < w.outer_half() + 0.5) {
                continue;
            }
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
        if !seating && (!takeaway || rng.unit_f32() >= 0.5) {
            continue;
        }
        let Some(d) = door_of(&m.buildings[bi], &m.roads) else { continue };
        let beside = |s: f32| Vec2::new(d.at.x + d.out.x * 0.9 + d.along.x * s, d.at.y + d.out.y * 0.9 + d.along.y * s);
        let slots: &[f32] = if seating { &[2.0, -2.0, 3.8, -3.8] } else { &[2.0, -2.0, 3.5, -3.5] };
        let want = if seating { 2 } else { 1 };
        let mut placed = 0;
        for &s in slots {
            let p = beside(s);
            if crate::street_furniture::free(m, p, &add) {
                add.push(Prop { kind: PropKind::Bench, pos: p });
                placed += 1;
                if placed >= want {
                    break;
                }
            }
        }
    }
    m.props.extend(add);
}

pub fn apply_hours(m: &mut MapData, day: usize, minute: u16) {
    for k in 0..m.interiors.len() {
        let bi = m.interiors[k].building as usize;
        let open = match main_store(m, bi) {
            Some(s) => s.hours.open_at(day, minute),
            None => continue,
        };
        let Some(d) = door_of(&m.buildings[bi], &m.roads) else { continue };
        let b = m.buildings[bi].clone();
        let it = &mut m.interiors[k];
        for p in it.passages.iter_mut() {
            let on_front = sim::map::dist_seg(p.centre(), b.footprint[d.edge], b.footprint[(d.edge + 1) % b.footprint.len()]) < 0.6;
            let front = matches!(p.kind, PassageKind::DoorGap | PassageKind::OpenDoor) && p.gap_w_cm >= 80.0 && on_front;
            if !front {
                continue;
            }
            if open {
                p.kind = PassageKind::OpenDoor;
                p.headroom_m = 2.0;
                p.gap_h_cm = 200.0;
            } else {
                p.kind = PassageKind::DoorGap;
                p.headroom_m = 0.015;
                p.gap_h_cm = 1.5;
            }
        }
    }
}

pub fn set_store_entrances(m: &mut MapData) -> usize {
    use sim::map::{point_in_polygon, YardKind};
    let paved: Vec<&Vec<Vec2>> = m.areas.iter().filter(|a| a.kind.lot()).map(|a| &a.polygon).collect();
    let drives: Vec<&Vec<Vec2>> = m.yard_objects.iter().filter(|y| y.kind == YardKind::Driveway).map(|y| &y.outline).collect();
    let mut set: Vec<(usize, u32)> = Vec::new();
    for bi in 0..m.buildings.len() {
        if m.stores_in(bi).is_empty() {
            continue;
        }
        let b = &m.buildings[bi];
        let poly = &b.footprint;
        let n = poly.len();
        if n < 3 {
            continue;
        }
        let s = if sim::map::signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
        if let Some(ent) = m.stores_in(bi).iter().find_map(|st| st.entrance) {
            let by_poi = (0..n)
                .filter(|&e| {
                    let (a, c) = (poly[e], poly[(e + 1) % n]);
                    let len = (c.x - a.x).hypot(c.y - a.y);
                    if len < 3.0 {
                        return false;
                    }
                    let out = Vec2::new((c.y - a.y) / len * s, -(c.x - a.x) / len * s);
                    [0.5, 1.0, 1.5].into_iter().all(|d| {
                        let p = Vec2::new((a.x + c.x) * 0.5 + out.x * d, (a.y + c.y) * 0.5 + out.y * d);
                        m.in_bounds(p) && !m.is_blocked_scan(p)
                    })
                })
                .min_by(|&e1, &e2| {
                    let d1 = sim::map::dist_seg(ent, poly[e1], poly[(e1 + 1) % n]);
                    let d2 = sim::map::dist_seg(ent, poly[e2], poly[(e2 + 1) % n]);
                    d1.total_cmp(&d2)
                });
            if let Some(e) = by_poi {
                set.push((bi, e as u32));
                continue;
            }
        }
        if sim::map::signed_area(poly).abs() < 400.0 {
            continue;
        }
        let mut best: Option<(usize, u32)> = None;
        for e in 0..n {
            let (a, c) = (poly[e], poly[(e + 1) % n]);
            let len = (c.x - a.x).hypot(c.y - a.y);
            if len < 10.0 {
                continue;
            }
            let (ux, uy) = ((c.x - a.x) / len, (c.y - a.y) / len);
            let out = Vec2::new(uy * s, -ux * s);
            if ![0.5, 1.0, 1.5].into_iter().all(|d| { let p = Vec2::new((a.x + c.x) * 0.5 + out.x * d, (a.y + c.y) * 0.5 + out.y * d); m.in_bounds(p) && !m.is_blocked_scan(p) }) {
                continue;
            }
            let mut hits = 0u32;
            let steps = (len / 3.0).ceil() as usize;
            for k in 0..steps {
                let t = (k as f32 + 0.5) * len / steps as f32;
                for d in (4..=34).step_by(3) {
                    let p = Vec2::new(a.x + ux * t + out.x * d as f32, a.y + uy * t + out.y * d as f32);
                    if paved.iter().any(|q| point_in_polygon(p, q)) || drives.iter().any(|q| point_in_polygon(p, q)) {
                        hits += 1;
                    }
                }
            }
            if hits > 0 && best.is_none_or(|bb| hits > bb.1) {
                best = Some((e, hits));
            }
        }
        if let Some((e, _)) = best {
            set.push((bi, e as u32));
        }
    }
    let k = set.len();
    for (bi, e) in set {
        m.buildings[bi].entrance = Some(e);
    }
    k
}
