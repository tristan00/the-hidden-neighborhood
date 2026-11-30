use crate::models::Gbdt;
use crate::scene::{bbox, dist_seg, dist_to_way, signed_area, BuildingKind, Scene, Vec2};
use std::sync::OnceLock;

pub const FEATURES: &[&str] = &[
    "area", "compact", "elong", "long", "short", "vertices", "bigger_gap", "bigger_ratio", "touching", "touching_area", "rank25", "near25", "near60", "median60", "area_ratio", "road", "service",
    "behind", "open_land", "na", "europe", "uk",
];

struct Shape {
    lo: Vec2,
    hi: Vec2,
    c: Vec2,
    area: f32,
}

fn gap(a: &[Vec2], b: &[Vec2]) -> f32 {
    let one = |p: &[Vec2], q: &[Vec2]| p.iter().flat_map(|v| (0..q.len()).map(move |i| dist_seg(*v, q[i], q[(i + 1) % q.len()]))).fold(f32::MAX, f32::min);
    one(a, b).min(one(b, a))
}

fn sides(p: &[Vec2]) -> (f32, f32) {
    let mut best = (f32::MAX, 0.0, 0.0);
    for i in 0..p.len() {
        let (a, b) = (p[i], p[(i + 1) % p.len()]);
        let l = (b.x - a.x).hypot(b.y - a.y);
        if l < 0.3 {
            continue;
        }
        let (u, v) = ((b.x - a.x) / l, (b.y - a.y) / l);
        let (mut s0, mut s1, mut t0, mut t1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
        for q in p {
            let (s, t) = (q.x * u + q.y * v, q.y * u - q.x * v);
            s0 = s0.min(s);
            s1 = s1.max(s);
            t0 = t0.min(t);
            t1 = t1.max(t);
        }
        let (w, h) = (s1 - s0, t1 - t0);
        if w * h < best.0 {
            best = (w * h, w.max(h), w.min(h));
        }
    }
    (best.1, best.2)
}

pub fn features(m: &Scene) -> Vec<Vec<f32>> {
    let shapes: Vec<Shape> = m
        .buildings
        .iter()
        .map(|b| {
            let (lo, hi) = bbox(&b.footprint);
            Shape { lo, hi, c: area::geom::centroid(&b.footprint), area: signed_area(&b.footprint).abs() }
        })
        .collect();
    let flag = |v: bool| if v { 1.0 } else { 0.0 };
    let (na, uk, eu) = (m.region.starts_with("na_"), m.region == "uk_ireland", m.region == "europe_central");
    m.buildings
        .iter()
        .zip(&shapes)
        .enumerate()
        .map(|(i, (b, s))| {
            let fp = &b.footprint;
            let per: f32 = (0..fp.len()).map(|k| (fp[(k + 1) % fp.len()].x - fp[k].x).hypot(fp[(k + 1) % fp.len()].y - fp[k].y)).sum();
            let (long, short) = sides(fp);
            let near = |r: f32| shapes.iter().enumerate().filter(move |(j, o)| *j != i && (o.c.x - s.c.x).hypot(o.c.y - s.c.y) <= r);
            let (mut bigger, mut ratio, mut toward) = (40.0f32, 1.0f32, None);
            let (mut touch, mut touch_area) = (0.0f32, 0.0f32);
            for (j, o) in shapes.iter().enumerate() {
                if j == i || o.lo.x > s.hi.x + 40.0 || o.hi.x < s.lo.x - 40.0 || o.lo.y > s.hi.y + 40.0 || o.hi.y < s.lo.y - 40.0 {
                    continue;
                }
                let g = gap(fp, &m.buildings[j].footprint);
                if g < 0.5 {
                    touch += 1.0;
                    touch_area = touch_area.max(o.area);
                }
                if o.area > s.area && g < bigger {
                    bigger = g;
                    ratio = s.area / o.area;
                    toward = Some(j);
                }
            }
            let mut homes: Vec<f32> = near(60.0).map(|(_, o)| o.area).filter(|a| *a >= 30.0).collect();
            homes.sort_by(f32::total_cmp);
            let median = if homes.is_empty() { s.area } else { homes[homes.len() / 2] };
            let road = |p: Vec2, service: bool| m.roads.iter().filter(|w| w.service == service).chain(m.alleys.iter().filter(|_| service)).map(|w| dist_to_way(p, w)).fold(60.0, f32::min);
            let r = road(s.c, false);
            let behind = toward.map_or(0.0, |j| r - road(shapes[j].c, false));
            vec![
                s.area,
                if per > 0.0 { 12.566 * s.area / (per * per) } else { 0.0 },
                if short > 0.1 { long / short } else { 10.0 },
                long,
                short,
                fp.len() as f32,
                bigger,
                ratio,
                touch,
                touch_area,
                near(25.0).filter(|(_, o)| o.area > s.area).count() as f32,
                near(25.0).count() as f32,
                near(60.0).count() as f32,
                median,
                s.area / median.max(1.0),
                r,
                road(s.c, true),
                behind,
                flag(m.areas.iter().any(|a| matches!(a.kind, crate::scene::AreaKind::Park | crate::scene::AreaKind::Field | crate::scene::AreaKind::Wood | crate::scene::AreaKind::Paved) && area::geom::point_in_polygon(s.c, &a.polygon))),
                flag(na),
                flag(eu),
                flag(uk),
            ]
        })
        .collect()
}

fn model() -> Option<&'static Gbdt> {
    static M: OnceLock<Option<Gbdt>> = OnceLock::new();
    M.get_or_init(|| {
        if crate::models::disabled("roles") {
            return None;
        }
        let g = Gbdt::from_json(include_str!("../models/roles.json")).map_err(|e| eprintln!("area_describer: role model: {e}; not used")).ok()?;
        (g.features == FEATURES).then_some(g)
    })
    .as_ref()
}

pub fn apply(m: &mut Scene) {
    let Some(g) = model() else { return };
    let least = if m.region.starts_with("na_") { 40.0 } else { 25.0 };
    let uk = m.region == "uk_ireland";
    for (i, x) in features(m).into_iter().enumerate().filter(|(i, _)| m.buildings[*i].untyped).collect::<Vec<_>>() {
        let s = g.scores(&x);
        let k = (0..s.len()).max_by(|&a, &b| s[a].total_cmp(&s[b])).unwrap_or(0);
        let kind = match g.classes[k].as_str() {
            "home" if x[0] > 600.0 => BuildingKind::Apartments,
            "home" if x[0] < least => BuildingKind::Garage,
            "home" => BuildingKind::House,
            "garage" | "carport" => BuildingKind::Garage,
            "shed" if uk && x[0] >= 18.0 => BuildingKind::Garage,
            "shed" => BuildingKind::Shed,
            _ => BuildingKind::Other,
        };
        m.buildings[i].retype(kind);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Building;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Vec<Vec2> {
        vec![Vec2::new(x, y), Vec2::new(x + w, y), Vec2::new(x + w, y + h), Vec2::new(x, y + h)]
    }

    #[test]
    fn untyped_buildings_get_a_role_and_mapped_ones_keep_theirs() {
        let mut m = Scene { width: 100.0, height: 100.0, region: "europe_central".into(), ..Default::default() };
        for (x, y, w, h) in [(40.0, 40.0, 11.0, 10.0), (40.0, 58.0, 3.0, 2.5), (60.0, 40.0, 11.0, 10.0), (80.0, 40.0, 11.0, 10.0)] {
            let mut b = Building::new(BuildingKind::Other, rect(x, y, w, h), 6.0);
            b.untyped = x < 70.0;
            b.observed_ridge_m = (x == 60.0).then_some(6.0);
            m.buildings.push(b);
        }
        m.roads.push(crate::scene::Way::new(vec![Vec2::new(0.0, 25.0), Vec2::new(100.0, 25.0)], 6.0));
        apply(&mut m);
        let kinds: Vec<BuildingKind> = m.buildings.iter().map(|b| b.kind).collect();
        assert_eq!(kinds, [BuildingKind::House, BuildingKind::Shed, BuildingKind::House, BuildingKind::Other]);
        assert_eq!(m.buildings.iter().map(|b| b.height).collect::<Vec<_>>(), [7.0, 2.5, 6.0, 6.0]);
    }
}
