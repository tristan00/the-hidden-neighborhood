fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("area path")?;
    let a = area::Area::from_json(&std::fs::read_to_string(path)?)?;
    let m = mapgen::gamify_area(&a, mapgen::DEFAULT_SEED)?;
    let rows = mapgen::furnishing::usage(&m, mapgen::surveyed_lots(&a));
    let furniture: Vec<_> = rows.iter().filter(|r| r.kind.starts_with("Furniture:")).collect();
    let sections: Vec<_> = rows.iter().filter(|r| !r.kind.starts_with("Furniture:")).collect();
    println!("summary\t{}\t{}\t{}\t{}\t{}\t{}", m.name, sections.len(), sections.iter().filter(|r| r.baseline).count(), sections.iter().filter(|r| r.baseline && !r.reachable).count(), furniture.len(), furniture.iter().filter(|r| r.reachable).count());
    for r in rows.iter().filter(|r| !r.reachable) { println!("unreachable\t{}\t{}\t{:.2}\t{:.2}\t{}", r.home, r.kind, r.at.x, r.at.y, r.baseline); }
    if std::env::args().any(|a| a == "--detail") {
        let grid = mapgen::gamify::grids::base_grid(&m);
        let homes = mapgen::gamify::homes::homes(&m, &grid, mapgen::surveyed_lots(&a));
        let mut final_grid = grid.clone();
        mapgen::gamify::grids::add_things(&mut final_grid, &m.things);
        for r in rows.iter().filter(|r| r.baseline && !r.reachable && !r.kind.starts_with("Furniture:")) {
            if let Some(h) = homes.iter().find(|h| h.prop.home == r.home) {
                for start in std::iter::once(h.prop.front_door).chain(h.prop.back_door) { println!("route_proof\t{}\t{:?}\t{:?}\t{:?}", r.home, start, grid.find_path(start, r.at, 30.0, 30_000), final_grid.find_path(start, r.at, 30.0, 30_000)); }
            }
            let mut things: Vec<_> = m.things.iter().map(|t| (((t.pos.x - r.at.x).hypot(t.pos.y - r.at.y) - t.radius_m), t)).collect();
            things.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (gap, t) in things.into_iter().take(3) { println!("near_target\t{}\t{}\t{:?}\t{:.3}\t{:.2}\t{:.2}", r.home, r.kind, t.kind, gap, t.pos.x, t.pos.y); }
        }
    }
    Ok(())
}
