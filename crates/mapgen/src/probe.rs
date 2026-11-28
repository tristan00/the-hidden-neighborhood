
use std::fmt::Write as _;

use sim::map::{dist_seg, point_in_polygon, signed_area, MapData, Vec2};

use crate::gamify;

fn d2(a: Vec2, b: Vec2) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

fn to_poly(p: Vec2, poly: &[Vec2]) -> f32 {
    if point_in_polygon(p, poly) {
        0.0
    } else {
        sim::map::dist_to_boundary(poly, p)
    }
}

fn av(v: &[area::Vec2]) -> Vec<Vec2> {
    v.iter().map(|q| Vec2::new(q.x, q.y)).collect()
}

pub fn probe(a: &area::Area, m: &MapData, plan: Option<&sim::humans::plan::TownPlan>, points: &[Vec2], r: f32) -> String {
    let mut s = String::new();
    for &p in points {
        let _ = writeln!(s, "\n=== {:.1}, {:.1} ===", p.x, p.y);
        let _ = writeln!(s, "-- description");
        let mut near: Vec<(usize, f32)> = a.properties.iter().enumerate().map(|(i, pr)| (i, to_poly(p, &av(&pr.lot.boundary)))).filter(|(_, d)| *d <= r).collect();
        near.sort_by(|x, y| x.1.total_cmp(&y.1));
        for (i, d) in near.iter().take(4) {
            let pr = &a.properties[*i];
            let _ = writeln!(
                s,
                "property {} {}: lot {:.0} m2 ({} sides, surveyed {}, residential {}), {} buildings, {} yard features, {} barriers, {} trees",
                pr.id,
                if *d == 0.0 { "(here)".to_string() } else { format!("{d:.1} m off") },
                pr.lot.area_m2,
                pr.lot.boundary.len(),
                pr.lot.surveyed,
                pr.lot.residential,
                pr.buildings.len(),
                pr.yard.features.len(),
                pr.yard.barriers.len(),
                pr.yard.trees.len()
            );
            if *d == 0.0 {
                for b in &pr.buildings {
                    let f = av(&b.footprint);
                    let _ = writeln!(s, "  building {} {:?}: {:.0} m2, eaves {:?} m, {:?} storeys, {:.1} m off", b.id, b.kind, signed_area(&f).abs(), b.eaves_m, b.storeys, to_poly(p, &f));
                }
                for f in &pr.yard.features {
                    let o = av(&f.outline);
                    let _ = writeln!(s, "  feature {:?}: {:.0} m2, {:.1} m off", f.kind, signed_area(&o).abs(), to_poly(p, &o));
                }
                for b in &pr.yard.barriers {
                    let l = av(&b.line);
                    let len: f32 = l.windows(2).map(|w| d2(w[0], w[1])).sum();
                    let dd = l.windows(2).map(|w| dist_seg(p, w[0], w[1])).fold(f32::MAX, f32::min);
                    let _ = writeln!(s, "  barrier {:?} {:.1} m high, {len:.1} m long, {dd:.1} m off", b.kind, b.height_m.unwrap_or(0.0), );
                }
                for (k, side) in pr.lot.sides.iter().enumerate() {
                    let l = av(&side.line);
                    let len: f32 = l.windows(2).map(|w| d2(w[0], w[1])).sum();
                    let _ = writeln!(s, "  side {k}: {len:.1} m, barrier {}", side.barrier.as_ref().map_or("none".to_string(), |b| format!("{:?} {:.1} m", b.kind, b.height_m)));
                }
            }
        }
        let ground: Vec<String> = a.ground.iter().filter(|g| point_in_polygon(p, &av(&g.outline))).map(|g| format!("{:?}", g.kind)).collect();
        let _ = writeln!(s, "ground here: {}", if ground.is_empty() { "none".into() } else { ground.join(", ") });
        let _ = writeln!(s, "-- map");
        let areas: Vec<String> = m.areas.iter().filter(|x| point_in_polygon(p, &x.polygon)).map(|x| format!("{:?} {:.0} m2", x.kind, signed_area(&x.polygon).abs())).collect();
        let _ = writeln!(s, "areas: {}; surface {:?}", if areas.is_empty() { "none".into() } else { areas.join(", ") }, m.surface_at(p).kind);
        for (i, l) in m.lots.iter().enumerate().filter(|(_, l)| point_in_polygon(p, &l.outline)) {
            let _ = writeln!(s, "lot #{i}: {:.0} m2, residential {}", signed_area(&l.outline).abs(), l.residential);
        }
        let mut bs: Vec<(usize, f32)> = m.buildings.iter().enumerate().map(|(i, b)| (i, to_poly(p, &b.footprint))).filter(|(_, d)| *d <= r).collect();
        bs.sort_by(|x, y| x.1.total_cmp(&y.1));
        for (i, d) in bs.iter().take(6) {
            let b = &m.buildings[*i];
            let stores: Vec<String> = m.stores_in(*i).iter().map(|st| format!("{} ({:?}, colour {:?})", st.name, st.category, st.brand_colour)).collect();
            let door = sim::map::door_of(b, &m.roads).map(|d| format!("door ({:.1},{:.1}) facing ({:.2},{:.2})", d.at.x, d.at.y, d.out.x, d.out.y)).unwrap_or_default();
            let _ = writeln!(s, "building #{i}: {d:.1} m off, {:?}, {:.0} m2, {:.1} m tall, {} storeys, {:?} walls, roof {:?} {:?} {door} stores {stores:?}", b.kind, signed_area(&b.footprint).abs(), b.height, b.storeys, b.wall, b.roof.shape, b.roof.colour);
        }
        let mut fs: Vec<(usize, f32)> = m.fences.iter().enumerate().map(|(i, f)| (i, f.points.windows(2).map(|w| dist_seg(p, w[0], w[1])).fold(f32::MAX, f32::min))).filter(|(_, d)| *d <= r).collect();
        fs.sort_by(|x, y| x.1.total_cmp(&y.1));
        for (i, d) in fs.iter().take(10) {
            let f = &m.fences[*i];
            let len: f32 = f.points.windows(2).map(|w| d2(w[0], w[1])).sum();
            let ends = format!("({:.1},{:.1})-({:.1},{:.1})", f.points[0].x, f.points[0].y, f.points[f.points.len() - 1].x, f.points[f.points.len() - 1].y);
            let _ = writeln!(s, "fence #{i}: {d:.1} m off, {:?} {:.1} m high, {len:.1} m long {ends}, from {:?}", f.material, f.height, f.source);
        }
        for y in m.yard_objects.iter().filter(|y| to_poly(p, &y.outline) <= r) {
            let _ = writeln!(s, "yard object {:?}: {:.0} m2, {:.1} m off, from {:?}", y.kind, signed_area(&y.outline).abs(), to_poly(p, &y.outline), y.source);
        }
        let props: Vec<String> = m.props.iter().filter(|q| d2(q.pos, p) <= r.min(8.0)).map(|q| format!("{:?} {:.1} m", q.kind, d2(q.pos, p))).collect();
        let _ = writeln!(s, "props within {:.0} m: {}", r.min(8.0), if props.is_empty() { "none".into() } else { props.join("; ") });
        if let Some(plan) = plan {
            let _ = writeln!(s, "-- town plan");
            for (pi, pr) in plan.properties.iter().enumerate().filter(|(_, pr)| to_poly(p, &pr.outline) <= 2.0 || to_poly(p, &m.buildings[pr.home as usize].footprint) <= 2.0) {
                let hh: Vec<String> = plan
                    .households
                    .iter()
                    .filter(|h| h.property as usize == pi)
                    .map(|h| format!("{} people, {} pets", h.residents.len(), h.pets.len()))
                    .collect();
                let _ = writeln!(
                    s,
                    "property {pi}: home building #{}, lot {:?}, outline {:.0} m2, front door ({:.1},{:.1}), back door {}, {} things, {} yard objects ({} front, {} back), households [{}], added {:?}",
                    pr.home,
                    pr.lot,
                    signed_area(&pr.outline).abs(),
                    pr.front_door.x,
                    pr.front_door.y,
                    pr.back_door.map_or("none".into(), |b| format!("({:.1},{:.1})", b.x, b.y)),
                    pr.things.len(),
                    pr.yard_objects.len(),
                    pr.front_objects,
                    pr.back_objects,
                    hh.join("; "),
                    pr.added
                );
            }
        }
    }
    s
}

pub fn plan_for(a: &area::Area, m: &mut MapData, seed: u64) -> Option<gamify::Gamified> {
    let o = gamify::Options { lat: a.place.lat, lon: a.place.lon, when: gamify::When::parse("2026-05-16 14:00").ok()?, residents: 0, seed, stage: gamify::Stage::Life, days: 7 };
    gamify::gamify(m, crate::surveyed_lots(a), &o).ok()
}
