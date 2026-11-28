use mapgen::access::Access;
use sim::map::{bbox, point_in_polygon, AreaKind, Vec2, YardKind};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("area path")?;
    let a = area::Area::from_json(&std::fs::read_to_string(path)?)?;
    let m = mapgen::gamify_area(&a, mapgen::DEFAULT_SEED)?;
    let actual = Access::build(&m);
    let mut variant = m.clone();
    variant.fences.clear();
    variant.openings.clear();
    variant.build_index();
    let fences = Access::build(&variant);
    variant = m.clone();
    variant.areas.retain(|a| a.kind != AreaKind::Water);
    variant.yard_objects.retain(|y| !matches!(y.kind, YardKind::Pool | YardKind::HotTub));
    variant.build_index();
    let water = Access::build(&variant);
    variant = m.clone();
    variant.yard_objects.clear();
    variant.things.clear();
    variant.build_index();
    let objects = Access::build(&variant);
    println!("yard\tfree_m2\tunreachable_m2\tfence_related_m2\twater_related_m2\tobject_related_m2\tfirst_unreachable_xy\tmap_edge");
    for (i, y) in m.areas.iter().enumerate().filter(|(_, y)| y.kind == AreaKind::Yard) {
        let (lo, hi) = bbox(&y.polygon);
        let (mut free, mut lost, mut f, mut w, mut o) = (0, 0, 0, 0, 0);
        let mut first = None;
        for iy in (lo.y.max(0.0) * 2.0).floor() as usize..(hi.y.min(m.height) * 2.0).ceil() as usize {
            for ix in (lo.x.max(0.0) * 2.0).floor() as usize..(hi.x.min(m.width) * 2.0).ceil() as usize {
                let p = Vec2::new(ix as f32 * 0.5 + 0.25, iy as f32 * 0.5 + 0.25);
                if !point_in_polygon(p, &y.polygon) || !actual.walkable(p) { continue; }
                free += 1;
                if !actual.reachable(p) {
                    lost += 1;
                    f += fences.reachable(p) as usize;
                    w += water.reachable(p) as usize;
                    o += objects.reachable(p) as usize;
                    first.get_or_insert(p);
                }
            }
        }
        if lost >= 36 {
            let p = first.unwrap();
            println!("{}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{:.2},{:.2}\t{}", i, free as f32 * 0.25, lost as f32 * 0.25, f as f32 * 0.25, w as f32 * 0.25, o as f32 * 0.25, p.x, p.y, lo.x < 0.5 || lo.y < 0.5 || hi.x > m.width - 0.5 || hi.y > m.height - 0.5);
        }
    }
    Ok(())
}
