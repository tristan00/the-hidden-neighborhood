use sim::map::Vec2;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let area = area::Area::from_json(&std::fs::read_to_string(args.first().ok_or("area path")?)?)?;
    let camera = Vec2::new(args.get(1).ok_or("camera x")?.parse()?, args.get(2).ok_or("camera y")?.parse()?);
    let heading = args.get(3).ok_or("heading")?.parse::<f32>()?.to_radians();
    let map = mapgen::gamify_area(&area, mapgen::DEFAULT_SEED)?;
    let ground = map.ground_height(camera);
    println!("reference_m\t{}\ncamera_ground_m\t{}", map.terrain.as_ref().map_or(0.0, |t| t.reference_m), ground);
    println!("ray\tdistance_m\tx\ty\tobserved_ground_m\tcompleted_ground_m\televation_angle_deg");
    let mut rays = vec![("heading".to_string(), Vec2::new(camera.x + heading.sin() * 100.0, camera.y + heading.cos() * 100.0))];
    for (i, b) in map.buildings.iter().enumerate() {
        let c = Vec2::new(b.footprint.iter().map(|p| p.x).sum::<f32>() / b.footprint.len() as f32, b.footprint.iter().map(|p| p.y).sum::<f32>() / b.footprint.len() as f32);
        println!("building\t{i}\t{:.2}\t{:.2}\tbase={:.2}\teaves={:.2}\troof={:.2}", c.x, c.y, b.base_m, b.height, sim::map::roof_height(b, c));
        rays.push((format!("building_{i}"), c));
    }
    for (label, end) in rays {
        let length = (end.x - camera.x).hypot(end.y - camera.y);
        let steps = (length / 2.0).ceil() as usize;
        for i in 0..=steps {
            let t = i as f32 / steps.max(1) as f32;
            let p = Vec2::new(camera.x + (end.x - camera.x) * t, camera.y + (end.y - camera.y) * t);
            let observed = area.terrain.as_ref().and_then(|g| g.sample(area::Vec2::new(p.x, p.y)));
            let height = map.ground_height(p);
            let angle = (height - ground - 1.67747).atan2(length * t).to_degrees();
            println!("{label}\t{:.3}\t{:.3}\t{:.3}\t{}\t{height:.3}\t{angle:.3}", length*t, p.x, p.y, observed.map_or("missing".into(), |z| format!("{z:.3}")));
        }
    }
    Ok(())
}
