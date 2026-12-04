use sim::core::rng::Rng;
use sim::map::{
    centroid, dist_seg, dist_to_boundary, dist_to_way, door_of, point_in_polygon, signed_area, BuildingKind, MapData, Source, Vec2, YardKind, YardObject,
};

const SALT: u64 = 0x7E27_1CA1_0000_0007;

fn rect(c: Vec2, u: Vec2, n: Vec2, hl: f32, hw: f32) -> Vec<Vec2> {
    vec![c - u * hl - n * hw, c + u * hl - n * hw, c + u * hl + n * hw, c - u * hl + n * hw]
}

fn clear_box(m: &MapData, poly: &[Vec2], skip_b: Option<usize>, allow_over_walk: bool) -> bool {
    if poly.iter().any(|p| !m.in_bounds(*p)) {
        return false;
    }
    let c = centroid(poly);
    let pts = || poly.iter().copied().chain(std::iter::once(c));
    if pts().any(|p| {
        m.buildings.iter().enumerate().any(|(j, b)| Some(j) != skip_b && (point_in_polygon(p, &b.footprint) || dist_to_boundary(&b.footprint, p) < 0.25))
            || m.roads.iter().any(|w| dist_to_way(p, w) < if allow_over_walk { w.width * 0.5 + 0.3 } else { w.outer_half() + 0.35 })
            || m.areas.iter().any(|a| a.kind == sim::map::AreaKind::Water && a.contains(p))
            || m.yard_objects.iter().any(|y| matches!(y.kind, YardKind::Porch | YardKind::LoadingDock) && point_in_polygon(p, &y.outline))
    }) {
        return false;
    }
    if m.drainpipes.iter().any(|d| point_in_polygon(d.pos, poly) || dist_to_boundary(poly, d.pos) < 0.3) {
        return false;
    }
    if !allow_over_walk {
        if m.props.iter().any(|pr| point_in_polygon(pr.pos, poly) || dist_to_boundary(poly, pr.pos) < 0.75) {
            return false;
        }
        if pts().any(|p| {
            m.footing(p).cover.carriageway()
                || matches!(m.footing(p).cover, sim::map::Cover::Sidewalk | sim::map::Cover::Footway)
                || m.fences.iter().any(|f| f.points.windows(2).any(|s| dist_seg(p, s[0], s[1]) < 0.25))
        }) {
            return false;
        }
        if m.yard_objects.iter().any(|y| {
            matches!(y.kind, YardKind::Balcony | YardKind::FireEscape | YardKind::ExteriorStairs | YardKind::Trellis | YardKind::Pergola | YardKind::Greenhouse | YardKind::Pool | YardKind::Car)
                && pts().any(|p| point_in_polygon(p, &y.outline))
        }) {
            return false;
        }
    }
    true
}

fn edge_frames(b: &sim::map::Building) -> Vec<(usize, Vec2, Vec2, Vec2, Vec2, f32)> {
    let n = b.footprint.len();
    let sgn = if signed_area(&b.footprint) > 0.0 { 1.0 } else { -1.0 };
    (0..n).filter_map(|i| {
        let (p, q) = (b.footprint[i], b.footprint[(i + 1) % n]);
        let len = p.dist(q);
        (len >= 2.6).then(|| {
            let u = (q - p) / len;
            (i, p, q, u, -u.perp() * sgn, len)
        })
    }).collect()
}

pub fn add_verticality(m: &mut MapData, seed: u64) {
    let mut rng = Rng::new(seed ^ SALT);
    let mut add: Vec<YardObject> = Vec::new();
    let shops = crate::stores::shop_fronts(m);
    let push_if_clear = |add: &mut Vec<YardObject>, kind: YardKind, poly: Vec<Vec2>, c: Vec2, height_m: f32, skip_b: Option<usize>, over_walk: bool| -> bool {
        if clear_box(m, &poly, skip_b, over_walk) && !add.iter().any(|y| point_in_polygon(c, &y.outline)) {
            add.push(YardObject { kind, outline: poly, height_m, source: Source::Generated, colour: None, surface: None });
            return true;
        }
        false
    };

    for bi in 0..m.buildings.len() {
        let b = &m.buildings[bi];
        if b.footprint.len() < 3 {
            continue;
        }
        let door = door_of(b, &m.roads).map(|d| d.edge);
        let edges = edge_frames(b);
        let multi = b.storeys >= 2.0 || b.height >= 5.4;

        if multi && matches!(b.kind, BuildingKind::Apartments | BuildingKind::House | BuildingKind::Terrace) {
            let cap = if b.kind == BuildingKind::Apartments { 2 } else { 1 };
            let mut placed = 0;
            for &(_, p, q, u, out, len) in &edges {
                if placed >= cap || len < 4.0 || (b.kind != BuildingKind::Apartments && rng.unit_f32() >= 0.45) {
                    continue;
                }
                let c = p.lerp(q, 0.5) + out * 0.605;
                let poly = rect(c, u, out, (len * 0.45).clamp(2.2, 3.4) * 0.5, 0.575);
                if push_if_clear(&mut add, YardKind::Balcony, poly, c, (b.height - 2.1).clamp(2.6, 3.05), Some(bi), true) {
                    placed += 1;
                }
            }
        }

        let mut has_escape = false;
        if multi && matches!(b.kind, BuildingKind::Apartments | BuildingKind::Shop | BuildingKind::Restaurant | BuildingKind::School) {
            for &(i, p, q, u, out, len) in &edges {
                if door == Some(i) || len < 3.6 {
                    continue;
                }
                let c = p.lerp(q, 0.5) + out * 0.62;
                if crate::stores::in_front_of_shop(&shops, c) {
                    continue;
                }
                let poly = rect(c, u, out, 1.4, 0.55);
                if push_if_clear(&mut add, YardKind::FireEscape, poly, c, (b.height - 1.15).clamp(3.0, 10.5), Some(bi), false) {
                    has_escape = true;
                    break;
                }
            }
        }

        if multi && !has_escape && matches!(b.kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Apartments) && rng.unit_f32() < 0.25 {
            for &(i, p, q, u, out, len) in &edges {
                if door == Some(i) || len < 4.0 {
                    continue;
                }
                let c = p.lerp(q, 0.5) + out * 0.62;
                let poly = rect(c, u, out, 1.55, 0.52);
                if push_if_clear(&mut add, YardKind::ExteriorStairs, poly, c, (b.height - 1.8).clamp(1.8, 2.9), Some(bi), false) {
                    break;
                }
            }
        }

        if matches!(b.kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Garage | BuildingKind::Shed) && rng.unit_f32() < 0.35 {
            for &(i, p, q, u, out, _) in &edges {
                if door == Some(i) {
                    continue;
                }
                let c = p.lerp(q, 0.35) + out * 0.16;
                let poly = rect(c, u, out, 0.9, 0.11);
                if push_if_clear(&mut add, YardKind::Trellis, poly, c, (b.height - 0.3).clamp(1.9, 2.5), Some(bi), false) {
                    break;
                }
            }
        }
    }

    for y in m.yard_objects.iter().filter(|y| matches!(y.kind, YardKind::Patio | YardKind::Deck) && y.outline.len() >= 3) {
        if rng.unit_f32() >= 0.28 {
            continue;
        }
        let (c, u, l, w) = sim::map::yard_axes(&y.outline);
        if l >= 2.6 && w >= 2.2 {
            let poly = rect(c, u, u.perp(), (l * 0.45).clamp(1.2, 1.8), (w * 0.45).clamp(1.1, 1.5));
            push_if_clear(&mut add, YardKind::Pergola, poly, c, y.height_m + 2.45, None, false);
        }
    }

    m.yard_objects.extend(add);
}
