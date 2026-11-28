use sim::map::Vec2;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("area path")?;
    let area = area::Area::from_json(&std::fs::read_to_string(path)?)?;
    let map = mapgen::gamify_area(&area, mapgen::DEFAULT_SEED)?;
    println!("building\tedge_samples\twalls_above_local_roof\tmaximum_overshoot_m\tglobal_eave_m\tlowest_roof_edge_m");
    for (i, b) in map.buildings.iter().enumerate().filter(|(_, b)| !b.roof_faces.is_empty()) {
        let mut samples = 0;
        let mut count = 0;
        let mut over = 0.0f32;
        let mut low = f32::INFINITY;
        for edge in 0..b.footprint.len() {
            let (a, c) = (b.footprint[edge], b.footprint[(edge + 1) % b.footprint.len()]);
            let n = ((c.x-a.x).hypot(c.y-a.y)/0.25).ceil().max(1.0) as usize;
            for k in 0..=n {
                let t = k as f32/n as f32;
                let p = Vec2::new(a.x+(c.x-a.x)*t, a.y+(c.y-a.y)*t);
                let roof = sim::map::roof_height(b,p)-b.base_m;
                samples += 1;
                low = low.min(roof);
                let delta = b.height-roof;
                over = over.max(delta);
                count += usize::from(delta>0.1);
            }
        }
        println!("{i}\t{samples}\t{count}\t{over:.4}\t{:.3}\t{low:.3}", b.height);
    }
    Ok(())
}
