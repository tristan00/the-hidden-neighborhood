
use sim::core::rng::Rng;
use sim::map::{door_of, point_in_polygon, BuildingKind, MapData, Source, Vec2, YardKind, YardObject};

const SALT: u64 = 0x9012_C400_0000_0007;

fn free_ground(m: &MapData, p: Vec2) -> bool {
    !m.is_blocked_scan(p)
        && !m.roads.iter().chain(&m.alleys).any(|w| sim::map::dist_to_way(p, w) <= w.outer_half() + 0.3)
        && !m.yard_objects.iter().any(|y| point_in_polygon(p, &y.outline))
        && !m.fences.iter().any(|f| f.points.windows(2).any(|s| sim::map::dist_seg(p, s[0], s[1]) < 0.3))
}

pub fn add_porches(m: &mut MapData, seed: u64) {
    let Some((old, new)) = (match m.region.as_str() {
        "na_east" | "na_west" => Some((0.6, 0.25)),
        "au_east" | "au_south" | "nz" => Some((0.5, 0.15)),
        _ => None,
    }) else { return };
    let porched = |m: &MapData, b: &sim::map::Building| m.yard_objects.iter().any(|y| y.kind == YardKind::Porch && y.outline.iter().any(|p| sim::map::dist_to_boundary(&b.footprint, *p) < 1.0));
    let mut rng = Rng::new(seed ^ SALT);
    let mut added = Vec::new();
    for bi in 0..m.buildings.len() {
        let b = &m.buildings[bi];
        if !matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) || porched(m, b) {
            continue;
        }
        let Some(d) = door_of(b, &m.roads) else { continue };
        let roll = rng.unit_f32();
        let at = |s: f32, o: f32| Vec2::new(d.at.x + d.along.x * s + d.out.x * o, d.at.y + d.along.y * s + d.out.y * o);
        let n = b.footprint.len();
        let (ea, eb) = (b.footprint[d.edge], b.footprint[(d.edge + 1) % n]);
        let (sa, sb) = ((ea - d.at).dot(d.along), (eb - d.at).dot(d.along));
        let (lo_s, hi_s) = (sa.min(sb), sa.max(sb));
        let year = b.year.unwrap_or_else(|| m.lots.iter().find(|l| point_in_polygon(d.at, &l.outline)).map_or(0, |l| l.year_built));
        let base_p = match b.style {
            Some(area::HouseStyle::Bungalow) => 0.85,
            Some(area::HouseStyle::Colonial | area::HouseStyle::Conventional) => 0.55,
            Some(area::HouseStyle::Cape) => 0.25,
            Some(area::HouseStyle::Ranch) => 0.2,
            Some(area::HouseStyle::Contemporary | area::HouseStyle::RaisedRanch | area::HouseStyle::SplitLevel) => 0.0,
            _ => if year >= 1950 { new } else { old },
        };
        let p = base_p * if b.kind == BuildingKind::Terrace { 0.4 } else { 1.0 };
        if roll >= p {
            continue;
        }
        let span = hi_s - lo_s;
        if span < 1.8 { continue; }
        let w = (d.wall_len * (0.45 + 0.5 * rng.unit_f32())).clamp(2.4, d.wall_len.max(2.4)).min(span);
        let mut s0 = (-w * 0.5).max(lo_s);
        let s1 = (s0 + w).min(hi_s);
        s0 = (s1 - w).max(lo_s);
        let mut depth: f32 = 2.4;
        while depth >= 1.5 && ![0.3, depth * 0.5, depth, depth + 0.3].into_iter().all(|o| (0..=4).all(|k| free_ground(m, at(s0 + (s1 - s0) * k as f32 / 4.0, o)))) {
            depth -= 0.3;
        }
        if depth < 1.5 {
            continue;
        }
        let outline = vec![at(s0, 0.02), at(s1, 0.02), at(s1, depth), at(s0, depth)];
        let inb = |p: &Vec2| p.x > 0.5 && p.y > 0.5 && p.x < m.width - 0.5 && p.y < m.height - 0.5;
        if !outline.iter().all(inb) || point_in_polygon(m.spawn, &outline) || outline.iter().any(|p| point_in_polygon(*p, &b.footprint) && sim::map::dist_to_boundary(&b.footprint, *p) > 0.1) {
            continue;
        }
        if m.lots.iter().find(|l| point_in_polygon(d.step_centre(), &l.outline)).is_some_and(|l| outline.iter().any(|p| !point_in_polygon(*p, &l.outline) && sim::map::dist_to_boundary(&l.outline, *p) > 0.1)) { continue; }
        let clash = (0..m.buildings.len()).any(|k| k != bi && outline.iter().any(|p| point_in_polygon(*p, &m.buildings[k].footprint)))
            || m.roads.iter().any(|w| outline.iter().any(|p| sim::map::dist_to_way(*p, w) < w.width * 0.5 + 0.2));
        if clash {
            continue;
        }
        added.push(YardObject { colour: None, surface: None, kind: YardKind::Porch, outline, height_m: YardKind::Porch.default_height_m(), source: Source::Generated });
    }
    m.yard_objects.extend(added);
}
