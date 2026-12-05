use sim::core::rng::Rng;
use sim::map::{
    centroid, dist_seg, dist_to_boundary, dist_to_way, door_of, era, point_in_polygon, signed_area, Building, BuildingKind, Era, MapData, Source, StreetSurface, Vec2, WallKind, YardKind, YardObject, BALCONY_MIN_H_M,
};

const SALT: u64 = 0x7E27_1CA1_0000_0007;

#[derive(Clone, Copy)]
enum BalconyStyle {
    Juliet,
    ContinuousIron,
    ConcreteGlass,
    Timber,
}

impl BalconyStyle {
    fn pick(b: &Building, m: &MapData, len: f32, rng: &mut Rng) -> Self {
        if b.wall == WallKind::Wood {
            return Self::Timber;
        }
        match era(b, m) {
            Era::Historic | Era::Interwar => {
                if len >= 5.5 && (b.kind == BuildingKind::Apartments || rng.unit_f32() < 0.5) {
                    Self::ContinuousIron
                } else {
                    Self::Juliet
                }
            }
            Era::Postwar | Era::Recent => {
                if b.kind == BuildingKind::House && rng.unit_f32() < 0.45 {
                    Self::Timber
                } else {
                    Self::ConcreteGlass
                }
            }
        }
    }

    fn tag(self) -> (Option<StreetSurface>, Option<[u8; 3]>, f32) {
        match self {
            Self::Juliet => (None, Some([44, 48, 52]), 0.42),
            Self::ContinuousIron => (Some(StreetSurface::PavingStones), Some([46, 52, 56]), 0.95),
            Self::ConcreteGlass => (Some(StreetSurface::Concrete), Some([184, 188, 192]), 1.15),
            Self::Timber => (Some(StreetSurface::Wood), Some([148, 108, 72]), 1.15),
        }
    }
}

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

fn edge_frames(b: &Building) -> Vec<(usize, Vec2, Vec2, Vec2, Vec2, f32)> {
    let n = b.footprint.len();
    let sgn = if signed_area(&b.footprint) > 0.0 { 1.0 } else { -1.0 };
    (0..n)
        .filter_map(|i| {
            let (p, q) = (b.footprint[i], b.footprint[(i + 1) % n]);
            let len = p.dist(q);
            (len >= 2.6).then(|| {
                let u = (q - p) / len;
                (i, p, q, u, -u.perp() * sgn, len)
            })
        })
        .collect()
}

fn balcony_bays(style: BalconyStyle, len: f32) -> Vec<(f32, f32)> {
    match style {
        BalconyStyle::ContinuousIron => {
            let runs = if len >= 14.0 { 2usize } else { 1usize };
            let span = (len - 1.2) / runs as f32;
            let w = (span - 0.5).clamp(2.4, 9.6);
            (0..runs).map(|i| ((i as f32 + 0.5) / runs as f32, w)).collect()
        }
        BalconyStyle::Juliet => {
            let count = ((len - 1.2) / 4.2).floor().clamp(1.0, 4.0) as usize;
            (0..count).map(|i| ((i as f32 + 0.5) / count as f32, 1.6f32.min(len - 1.0))).collect()
        }
        BalconyStyle::ConcreteGlass => {
            let count = ((len - 1.0) / 6.2).floor().clamp(1.0, 4.0) as usize;
            let w = ((len - 1.2) / count as f32 * 0.62).clamp(2.4, 3.8);
            (0..count).map(|i| ((i as f32 + 0.5) / count as f32, w)).collect()
        }
        BalconyStyle::Timber => {
            let count = ((len - 1.0) / 6.5).floor().clamp(1.0, 3.0) as usize;
            let w = ((len - 1.2) / count as f32 * 0.58).clamp(2.2, 3.4);
            (0..count).map(|i| ((i as f32 + 0.5) / count as f32, w)).collect()
        }
    }
}

pub fn add_verticality(m: &mut MapData, seed: u64) {
    let mut rng = Rng::new(seed ^ SALT);
    let mut add: Vec<YardObject> = Vec::new();
    let shops = crate::stores::shop_fronts(m);
    let push_if_clear = |add: &mut Vec<YardObject>, kind: YardKind, poly: Vec<Vec2>, c: Vec2, height_m: f32, colour: Option<[u8; 3]>, surface: Option<StreetSurface>, skip_b: Option<usize>, over_walk: bool| -> bool {
        let overlap = add.iter().any(|y| {
            let vertical = kind == YardKind::Balcony && y.kind == YardKind::Balcony && (y.height_m - height_m).abs() >= 1.8;
            !vertical && point_in_polygon(c, &y.outline)
        });
        if clear_box(m, &poly, skip_b, over_walk) && !overlap {
            add.push(YardObject { kind, outline: poly, height_m, source: Source::Generated, colour, surface });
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
        let plan = b.level_plan();
        let upper_floors: Vec<f32> = plan
            .storeys
            .iter()
            .skip(1)
            .filter(|band| !band.in_roof && band.floor_z >= BALCONY_MIN_H_M && band.floor_z + 1.1 <= b.height + 0.15)
            .map(|band| band.floor_z)
            .collect();
        let multi = !upper_floors.is_empty() || b.storeys >= 2.0 || b.height >= 5.4;

        if !upper_floors.is_empty() && matches!(b.kind, BuildingKind::Apartments | BuildingKind::Terrace | BuildingKind::House) {
            let stacked = matches!(b.kind, BuildingKind::Apartments | BuildingKind::Terrace);
            let mut ranked = edges.clone();
            ranked.sort_by(|a, c| {
                let is_door = |e: &(usize, Vec2, Vec2, Vec2, Vec2, f32)| door == Some(e.0);
                let street = |e: &(usize, Vec2, Vec2, Vec2, Vec2, f32)| {
                    let mid = e.1.lerp(e.2, 0.5) + e.4 * 2.5;
                    m.roads.iter().any(|w| !w.service && dist_to_way(mid, w) < w.outer_half() + 8.0)
                };
                is_door(c)
                    .cmp(&is_door(a))
                    .then(street(c).cmp(&street(a)))
                    .then(c.5.total_cmp(&a.5))
            });
            let max_edges = if b.kind == BuildingKind::Apartments { 3 } else if b.kind == BuildingKind::Terrace { 2 } else { 1 };
            let mut edges_done = 0usize;
            for &(_, p, q, u, out, len) in &ranked {
                if edges_done >= max_edges || len < 3.6 {
                    continue;
                }
                if b.kind == BuildingKind::House && rng.unit_f32() >= 0.4 {
                    continue;
                }
                if b.kind == BuildingKind::Terrace && edges_done > 0 && rng.unit_f32() >= 0.45 {
                    continue;
                }
                let style = BalconyStyle::pick(b, m, len, &mut rng);
                let (surface, colour, depth) = style.tag();
                let bays = if stacked { balcony_bays(style, len) } else { vec![(0.5, (len * 0.42).clamp(2.2, 3.2))] };
                let floors: &[f32] = if stacked { &upper_floors } else { &upper_floors[..1] };
                let mut edge_hit = false;
                for (t, w) in bays {
                    let c = p.lerp(q, t) + out * (depth * 0.5 + 0.03);
                    let poly = rect(c, u, out, w * 0.5, depth * 0.5);
                    if !clear_box(m, &poly, Some(bi), true) {
                        continue;
                    }
                    for &fz in floors {
                        let overlap = add.iter().any(|y| {
                            !(y.kind == YardKind::Balcony && (y.height_m - fz).abs() >= 1.8) && point_in_polygon(c, &y.outline)
                        });
                        if !overlap {
                            add.push(YardObject { kind: YardKind::Balcony, outline: poly.clone(), height_m: fz, source: Source::Generated, colour, surface });
                            edge_hit = true;
                        }
                    }
                }
                if edge_hit {
                    edges_done += 1;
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
                if push_if_clear(&mut add, YardKind::FireEscape, poly, c, (b.height - 1.15).clamp(3.0, 10.5), None, None, Some(bi), false) {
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
                if push_if_clear(&mut add, YardKind::ExteriorStairs, poly, c, (b.height - 1.8).clamp(1.8, 2.9), None, None, Some(bi), false) {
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
                if push_if_clear(&mut add, YardKind::Trellis, poly, c, (b.height - 0.3).clamp(1.9, 2.5), None, None, Some(bi), false) {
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
            push_if_clear(&mut add, YardKind::Pergola, poly, c, y.height_m + 2.45, None, None, None, false);
        }
    }

    m.yard_objects.extend(add);
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::map::Way;

    fn box_fp(x: f32, y: f32, w: f32, d: f32) -> Vec<Vec2> {
        vec![Vec2::new(x, y), Vec2::new(x + w, y), Vec2::new(x + w, y + d), Vec2::new(x, y + d)]
    }

    #[test]
    fn stacks_balconies_across_upper_floors_aligned_to_level_plan() {
        let mut m = MapData { width: 100.0, height: 100.0, ..Default::default() };
        m.roads.push(Way::new(vec![Vec2::new(5.0, 15.0), Vec2::new(95.0, 15.0)], 8.0));
        let mut apt = Building::new(BuildingKind::Apartments, box_fp(15.0, 28.0, 18.0, 14.0), 15.0);
        apt.storeys = 5.0;
        apt.year = Some(2005);
        let mut historic = Building::new(BuildingKind::Terrace, box_fp(45.0, 28.0, 10.0, 10.0), 12.0);
        historic.storeys = 4.0;
        historic.year = Some(1900);
        let mut timber = Building::new(BuildingKind::Apartments, box_fp(65.0, 28.0, 14.0, 12.0), 9.0);
        timber.storeys = 3.0;
        timber.wall = WallKind::Wood;
        m.buildings = vec![apt, historic, timber];
        m.build_index();

        add_verticality(&mut m, 42);

        let apt_plan: Vec<f32> = m.buildings[0].level_plan().storeys.iter().skip(1).map(|b| b.floor_z).collect();
        let apt_balcs: Vec<&YardObject> = m
            .yard_objects
            .iter()
            .filter(|y| y.kind == YardKind::Balcony && centroid(&y.outline).x < 38.0)
            .collect();
        assert!(apt_balcs.len() >= apt_plan.len());
        for fz in &apt_plan {
            assert!(apt_balcs.iter().any(|y| (y.height_m - *fz).abs() < 0.05));
        }
        assert!(apt_balcs.iter().all(|y| y.surface == Some(StreetSurface::Concrete)));

        let tim_balcs: Vec<&YardObject> = m
            .yard_objects
            .iter()
            .filter(|y| y.kind == YardKind::Balcony && centroid(&y.outline).x > 60.0)
            .collect();
        assert!(tim_balcs.len() >= 2);
        assert!(tim_balcs.iter().all(|y| y.surface == Some(StreetSurface::Wood)));
    }
}
