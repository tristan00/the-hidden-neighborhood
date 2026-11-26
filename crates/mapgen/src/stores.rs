//! The game side of the area's businesses: dumpsters behind every store, and front doors that open with the
//! store's hours.

use sim::map::{door_of, MapData, PassageKind, Prop, PropKind, Store, StoreCategory, Vec2};

/// The main store of a building: the biggest category (supermarket and department stores first), else the first.
pub fn main_store(m: &MapData, bi: usize) -> Option<&Store> {
    let st = m.stores_in(bi);
    st.iter().find(|s| matches!(s.category, StoreCategory::Supermarket | StoreCategory::Department)).or_else(|| st.first())
}

/// Dumpsters behind every store building (by its stores' categories, see [`StoreCategory::dumpsters`]), on the
/// ground beside its back wall, where none stands within 4 m already.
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
        // The wall facing most away from the door (or from the nearest road).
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
            // One the fill (or OSM) already put here counts.
            let near = m.props.iter().any(|q| q.kind == PropKind::Dumpster && (q.pos.x - p.x).hypot(q.pos.y - p.y) < 4.0);
            if near || m.is_blocked(p) || !m.in_bounds(p) || (p.x - m.spawn.x).hypot(p.y - m.spawn.y) < 2.0 {
                continue;
            }
            if m.roads.iter().any(|w| sim::map::dist_to_way(p, w) < w.width * 0.5 + 0.5) {
                continue;
            }
            add.push(Prop { kind: PropKind::Dumpster, pos: p });
        }
    }
    m.props.extend(add);
}

/// Open the front doors of the stores open on `day` (0 = Monday) at `minute`, and shut those that are not: the
/// gap under a shut door becomes an open doorway and back. For the sandbox and tests, before building the
/// traversal world.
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
            // The building's front door, and every unit's door along the front wall.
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
