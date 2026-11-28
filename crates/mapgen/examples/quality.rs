use mapgen::gamify::drivable::seg_cross;
use sim::map::{bbox, dist_seg, point_in_polygon, AreaKind, MapData, OpeningKind, Source, Vec2, YardKind};

fn overlaps(a: &[Vec2], b: &[Vec2]) -> bool {
    a.iter().any(|p| point_in_polygon(*p, b)) || b.iter().any(|p| point_in_polygon(*p, a)) || (0..a.len()).any(|i| (0..b.len()).any(|j| seg_cross(a[i], a[(i + 1) % a.len()], b[j], b[(j + 1) % b.len()]).is_some()))
}

fn reachable(m: &MapData) -> (Vec<bool>, Vec<bool>) {
    let access = mapgen::access::Access::build(m);
    let (w, h) = (m.width.ceil() as usize, m.height.ceil() as usize);
    (0..w * h).map(|i| {
        let p = Vec2::new((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
        (access.walkable(p), access.reachable(p))
    }).unzip()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("area path")?;
    let a = area::Area::from_json(&std::fs::read_to_string(&path)?)?;
    let m = mapgen::gamify_area(&a, mapgen::DEFAULT_SEED)?;
    if let Some(path) = std::env::args().nth(2) { std::fs::write(path, mapgen::png::preview_png(&m))?; }
    let cars: Vec<_> = m.yard_objects.iter().filter(|o| o.kind == YardKind::Car).collect();
    let cross = cars.iter().filter(|o| m.crossings.iter().any(|c| o.outline.iter().any(|p| {
        let d = Vec2::new(p.x - c.at.x, p.y - c.at.y);
        (d.x * c.along.x + d.y * c.along.y).abs() < 3.0 && (d.x * c.along.y - d.y * c.along.x).abs() < c.width * 0.5 + 0.5
    }))).count();
    let drives = cars.iter().filter(|o| m.yard_objects.iter().filter(|d| d.kind == YardKind::Driveway).any(|d| overlaps(&o.outline, &d.outline))).count();
    let (free, seen) = reachable(&m);
    let w = m.width.ceil() as usize;
    let mut yard_free = 0;
    let mut yard_lost = 0;
    let mut sealed = 0;
    for yard in m.areas.iter().filter(|a| a.kind == AreaKind::Yard) {
        let (lo, hi) = bbox(&yard.polygon);
        let (mut n, mut lost) = (0, 0);
        for y in lo.y.floor().max(0.0) as usize..hi.y.ceil().min(m.height) as usize {
            for x in lo.x.floor().max(0.0) as usize..hi.x.ceil().min(m.width) as usize {
                let i = y * w + x;
                if free[i] && point_in_polygon(Vec2::new(x as f32 + 0.5, y as f32 + 0.5), &yard.polygon) {
                    n += 1;
                    lost += (!seen[i]) as usize;
                }
            }
        }
        yard_free += n;
        yard_lost += lost;
        sealed += (n >= 9 && n == lost) as usize;
    }
    let near_tree = m.trees.iter().enumerate().filter(|(i, t)| t.source == Source::Generated && m.trees.iter().enumerate().any(|(j, q)| *i != j && dist_seg(m.props[t.prop as usize].pos, m.props[q.prop as usize].pos, m.props[q.prop as usize].pos) < (t.crown_radius_m + q.crown_radius_m) * 0.5)).count();
    let gates = m.openings.iter().filter(|o| matches!(o.kind, OpeningKind::Gate | OpeningKind::Gap)).count();
    let source: Vec<_> = a.buildings.iter().chain(a.properties.iter().flat_map(|p| &p.buildings)).collect();
    let intact = source.iter().filter(|b| m.buildings.iter().any(|q| q.footprint.len() == b.footprint.len() && q.footprint.iter().zip(&b.footprint).all(|(p, r)| (p.x - r.x).abs() < 0.001 && (p.y - r.y).abs() < 0.001))).count();
    let roof_faces = source.iter().filter(|b| !b.roof_faces.is_empty()).count();
    let roofs_kept = source.iter().filter(|b| !b.roof_faces.is_empty() && m.buildings.iter().any(|q| q.roof_faces == b.roof_faces)).count();
    let beds = m.yard_objects.iter().filter(|o| matches!(o.kind, YardKind::GardenBed | YardKind::RaisedBed)).count();
    let sheds = m.buildings.iter().filter(|b| b.kind == sim::map::BuildingKind::Shed).count();
    let steps = m.yard_objects.iter().filter(|o| o.kind == YardKind::Steps).count();
    let inferred = source.iter().filter(|b| b.kind == area::BuildingKind::Other && m.buildings.iter().any(|q| q.kind != sim::map::BuildingKind::Other && q.kind_source == Source::Generated && q.footprint.len() == b.footprint.len() && q.footprint.iter().zip(&b.footprint).all(|(p, r)| (p.x - r.x).abs() < 0.001 && (p.y - r.y).abs() < 0.001))).count();
    println!("{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}", m.name, m.buildings.len(), m.fences.len(), gates, cars.len(), cross, drives, m.trees.len(), near_tree, yard_free, yard_lost, sealed, source.len(), intact, roof_faces, roofs_kept, beds, sheds, m.things.len(), steps, inferred);
    Ok(())
}
