use sim::map::{dist_to_boundary, Vec2};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("area path")?;
    let a = area::Area::from_json(&std::fs::read_to_string(path)?)?;
    let m = mapgen::gamify_area(&a, mapgen::DEFAULT_SEED)?;
    println!("building\tfootprint_m2\tuncovered_source_m2\tuncovered_completed_m2\tcompletion_triangles\tseam_max_m");
    for (i, b) in m.buildings.iter().enumerate().filter(|(_, b)| !b.roof_faces.is_empty()) {
        let (area, before, after) = mapgen::roof_completion::coverage(b);
        let mut seam = 0.0f32;
        for p in b.roof_completion.iter().flat_map(|f| &f.vertices) {
            let q = Vec2::new(p[0], p[1]);
            let known = b.roof_faces.iter().filter(|f| dist_to_boundary(&f.vertices.iter().map(|p| Vec2::new(p[0], p[1])).collect::<Vec<_>>(), q) < 0.02).filter_map(|f| f.plane().map(|[x, y, z]| x * q.x + y * q.y + z)).max_by(f32::total_cmp);
            if let Some(z) = known { seam = seam.max((z - p[2]).abs()); }
        }
        println!("{}\t{:.3}\t{:.3}\t{:.3}\t{}\t{:.4}", i, area, before, after, b.roof_completion.len(), seam);
    }
    Ok(())
}
