use mapgen::gamify::{gamify, Options, Stage, When};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("area path")?;
    let a = area::Area::from_json(&std::fs::read_to_string(path)?)?;
    let residents = std::env::args().nth(2).map(|s| s.parse()).transpose()?.unwrap_or(0);
    let mut m = mapgen::gamify_area(&a, mapgen::DEFAULT_SEED)?;
    let before = m.things.clone();
    assert!(before.iter().all(|t| t.property.is_none()));
    let o = Options { lat: a.place.lat, lon: a.place.lon, when: When::parse("2026-05-16 14:00")?, residents, seed: mapgen::DEFAULT_SEED, stage: Stage::Life, days: 1 };
    let g = gamify(&mut m, mapgen::surveyed_lots(&a), &o)?;
    let kept = before.iter().filter(|b| g.plan.things.iter().filter(|t| t.kind == b.kind && t.pos == b.pos && t.look == b.look).count() == 1).count();
    let owners = g.plan.things.iter().filter(|t| t.property.is_some_and(|p| p as usize >= g.plan.properties.len())).count();
    m.validate().map_err(|e| format!("{e:?}"))?;
    assert!(m.things.is_empty());
    assert_eq!(kept, before.len());
    assert_eq!(owners, 0);
    println!("{}\t{}\t{}\t{}\t{}", m.name, before.len(), kept, g.plan.things.len(), owners);
    Ok(())
}
