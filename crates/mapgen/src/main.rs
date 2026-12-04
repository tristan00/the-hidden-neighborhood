
use mapgen::{gamify, png, DEFAULT_SEED};

fn main() {
    if let Err(e) = run() {
        eprintln!("mapgen: {e}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "audit") {
        return audit(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "props") {
        let path = args.iter().find(|a| a.ends_with(".json")).ok_or("usage: mapgen props AREA.json [KIND]")?;
        let area = area::Area::from_json(&std::fs::read_to_string(path)?)?;
        let m = mapgen::gamify_area(&area, DEFAULT_SEED)?;
        let want = args.iter().skip(1).find(|a| !a.ends_with(".json"));
        for p in &m.props {
            let k = format!("{:?}", p.kind);
            if want.is_none_or(|w| *w == k) {
                println!("{k} {:.2} {:.2}", p.pos.x, p.pos.y);
            }
        }
        return Ok(());
    }
    if args.first().is_some_and(|a| a == "rooms") {
        let usage = "usage: mapgen rooms AREA.json OUT.png [--from K] [--count N] [X,Y ...]";
        let path = args.iter().find(|a| a.ends_with(".json")).ok_or(usage)?;
        let out = args.iter().find(|a| a.ends_with(".png")).ok_or(usage)?;
        let num = |k: &str, d: usize| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).map_or(Ok(d), |v| v.parse());
        let m = mapgen::gamify_area(&area::Area::from_json(&std::fs::read_to_string(path)?)?, DEFAULT_SEED)?;
        let near: Vec<(f32, f32)> = args.iter().filter_map(|a| a.split_once(',').and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?)))).collect();
        let far = |i: &usize, q: &(f32, f32)| m.buildings[*i].footprint.iter().map(|p| (p.x - q.0).hypot(p.y - q.1)).fold(f32::MAX, f32::min);
        let include_all = args.iter().any(|a| a == "--all");
        let all = (0..m.buildings.len()).filter(|i| include_all || matches!(m.buildings[*i].kind, sim::map::BuildingKind::House | sim::map::BuildingKind::Terrace));
        let homes: Vec<usize> = if near.is_empty() { all.skip(num("--from", 0)?).take(num("--count", 4)?).collect() } else { near.iter().filter_map(|q| all.clone().min_by(|a, b| far(a, q).total_cmp(&far(b, q)))).collect() };
        std::fs::write(out, mapgen::floorplan::sheet_png(&m, &homes))?;
        println!("wrote {out}: buildings {homes:?}");
        return Ok(());
    }
    if args.first().is_some_and(|a| a == "coherence") {
        let usage = "usage: mapgen coherence AREA.json OUT_DIR";
        let [path, out_dir] = &args[1..] else { return Err(usage.into()) };
        let m = mapgen::gamify_area(&area::Area::from_json(&std::fs::read_to_string(path)?)?, DEFAULT_SEED)?;
        let dir = std::path::Path::new(out_dir);
        std::fs::create_dir_all(dir)?;
        let mut room_rows = Vec::new();
        let mut bld_rows = Vec::new();
        let mut heroes: Vec<(f32, usize, Vec<usize>)> = Vec::new();
        let mut n_storey_ok = 0usize;
        let mut n_garage_ok = 0usize;
        let mut n_entry_ok = 0usize;
        let mut n_win_ok = 0usize;
        let mut n_total = 0usize;
        for it in &m.interiors {
            let bi = it.building as usize;
            let b = &m.buildings[bi];
            let area_m2 = sim::map::signed_area(&b.footprint).abs();
            let ext_storeys = b.storey_count().max(1) as usize;
            let int_storeys = it.levels.iter().filter(|l| l.kind == sim::map::LevelKind::Storey).count();
            let storey_ok = ext_storeys == int_storeys;
            let ext_garage = b.kind == sim::map::BuildingKind::Garage || sim::map::front_of(&m, bi).iter().any(|f| f.garage.is_some());
            let int_garage = it.rooms.iter().any(|r| r.kind == sim::map::RoomKind::GarageBay);
            let garage_ok = ext_garage == int_garage;
            let door = sim::map::door_of(b, &m.roads);
            let int_entries = it.passages.iter().filter(|p| p.kind.is_entry()).count();
            let entry_ok = door.is_none() || int_entries > 0;
            let int_windows = it.windows.len();
            let win_ok = matches!(b.kind, sim::map::BuildingKind::Shed | sim::map::BuildingKind::Garage) || int_windows > 0;
            n_total += 1;
            n_storey_ok += usize::from(storey_ok);
            n_garage_ok += usize::from(garage_ok);
            n_entry_ok += usize::from(entry_ok);
            n_win_ok += usize::from(win_ok);
            let mut good_rooms = Vec::new();
            for (ri, r) in it.rooms.iter().enumerate() {
                if r.outline.len() < 3 { continue; }
                let k = r.outline.len() as f32;
                let c = r.outline.iter().fold(sim::map::Vec2::new(0.0, 0.0), |a, p| sim::map::Vec2::new(a.x + p.x / k, a.y + p.y / k));
                let corner = r.outline.iter().max_by(|a, b| (a.x - c.x).hypot(a.y - c.y).total_cmp(&(b.x - c.x).hypot(b.y - c.y))).copied().unwrap_or(c);
                let cam = sim::map::Vec2::new(corner.x + (c.x - corner.x) * 0.25, corner.y + (c.y - corner.y) * 0.25);
                let heading = (c.x - cam.x).atan2(c.y - cam.y).to_degrees();
                let z = it.levels.get(r.level as usize).map_or(b.base_m, |l| l.floor_z) + 1.5;
                let ra = sim::map::signed_area(&r.outline).abs();
                if ra >= 7.0 && matches!(r.kind, sim::map::RoomKind::Living | sim::map::RoomKind::Kitchen | sim::map::RoomKind::Bedroom | sim::map::RoomKind::Dining | sim::map::RoomKind::Public) {
                    good_rooms.push(ri);
                }
                room_rows.push(format!("{{\"building\":{bi},\"room\":{ri},\"level\":{},\"kind\":\"{}\",\"area_m2\":{ra:.1},\"x\":{:.2},\"y\":{:.2},\"z\":{z:.2},\"heading\":{heading:.1}}}", r.level, r.kind.name(), cam.x, cam.y));
            }
            if let Some(d) = door.filter(|_| !good_rooms.is_empty() && area_m2 >= 35.0) {
                let stand = [11.0f32, 8.5, 6.5].into_iter().map(|dist| d.at + d.out * dist).find(|&p| p.x > 3.0 && p.y > 3.0 && p.x < m.width - 3.0 && p.y < m.height - 3.0 && !m.is_blocked(p));
                if let Some(p) = stand {
                    let head = (d.at.x - p.x).atan2(d.at.y - p.y).to_degrees().rem_euclid(360.0);
                    let pitch = -((b.height * 0.45 - 1.7).atan2(p.dist(d.at).max(1.0)).to_degrees()).clamp(-20.0, 5.0);
                    let score = good_rooms.len() as f32 * 20.0 + area_m2.min(250.0) * 0.2 + if matches!(b.kind, sim::map::BuildingKind::House | sim::map::BuildingKind::Terrace | sim::map::BuildingKind::Shop) { 40.0 } else { 0.0 };
                    heroes.push((score, bi, good_rooms));
                    bld_rows.push((bi, format!("{{\"building\":{bi},\"kind\":\"{:?}\",\"area_m2\":{area_m2:.1},\"ext_storeys\":{ext_storeys},\"int_storeys\":{int_storeys},\"storey_match\":{storey_ok},\"ext_garage\":{ext_garage},\"int_garage\":{int_garage},\"garage_match\":{garage_ok},\"int_windows\":{int_windows},\"int_entries\":{int_entries},\"entry_match\":{entry_ok},\"ext_cam\":{{\"x\":{:.2},\"y\":{:.2},\"eye\":1.7,\"heading\":{head:.1},\"pitch\":{pitch:.1}}}}}", b.kind, p.x, p.y)));
                }
            }
        }
        heroes.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut hero_json = Vec::new();
        for (_, bi, _) in heroes.iter().take(2) {
            let plan_path = dir.join(format!("building_{bi}_plan.png"));
            std::fs::write(&plan_path, mapgen::floorplan::sheet_png(&m, &[*bi]))?;
            if let Some((_, row)) = bld_rows.iter().find(|(id, _)| id == bi) {
                hero_json.push(row.clone());
            }
        }
        let mut homes: Vec<usize> = m.interiors.iter().filter(|it| matches!(m.buildings[it.building as usize].kind, sim::map::BuildingKind::House | sim::map::BuildingKind::Terrace | sim::map::BuildingKind::Apartments)).map(|it| it.building as usize).collect();
        homes.sort_by(|&a, &b| sim::map::signed_area(&m.buildings[b].footprint).abs().total_cmp(&sim::map::signed_area(&m.buildings[a].footprint).abs()));
        homes.truncate(4);
        std::fs::write(dir.join("floorplans.png"), mapgen::floorplan::sheet_png(&m, &homes))?;
        std::fs::write(dir.join("interiors.json"), format!("[{}]", room_rows.join(",")))?;
        let denom = n_total.max(1) as f32;
        let coh = format!("{{\"buildings_audited\":{n_total},\"storey_match_rate\":{:.4},\"garage_match_rate\":{:.4},\"entry_match_rate\":{:.4},\"window_present_rate\":{:.4},\"heroes\":[{}]}}", n_storey_ok as f32 / denom, n_garage_ok as f32 / denom, n_entry_ok as f32 / denom, n_win_ok as f32 / denom, hero_json.join(","));
        std::fs::write(dir.join("coherence.json"), coh)?;
        return Ok(());
    }
    if args.first().is_some_and(|a| a == "interiors") {
        let usage = "usage: mapgen interiors AREA.json OUT.json";
        let [path, out] = &args[1..] else { return Err(usage.into()) };
        let m = mapgen::gamify_area(&area::Area::from_json(&std::fs::read_to_string(path)?)?, DEFAULT_SEED)?;
        let mut rows = Vec::new();
        for it in &m.interiors {
            for (ri, r) in it.rooms.iter().enumerate() {
                if r.outline.len() < 3 { continue; }
                let k = r.outline.len() as f32;
                let c = r.outline.iter().fold(sim::map::Vec2::new(0.0, 0.0), |a, p| sim::map::Vec2::new(a.x + p.x / k, a.y + p.y / k));
                let corner = r.outline.iter().max_by(|a, b| (a.x - c.x).hypot(a.y - c.y).total_cmp(&(b.x - c.x).hypot(b.y - c.y))).copied().unwrap_or(c);
                let cam = sim::map::Vec2::new(corner.x + (c.x - corner.x) * 0.25, corner.y + (c.y - corner.y) * 0.25);
                let heading = (c.x - cam.x).atan2(c.y - cam.y).to_degrees();
                let z = it.levels.get(r.level as usize).map_or(m.buildings[it.building as usize].base_m, |l| l.floor_z) + 1.5;
                let area_m2 = sim::map::signed_area(&r.outline).abs();
                rows.push(format!("{{\"building\":{},\"room\":{ri},\"level\":{},\"kind\":\"{}\",\"area_m2\":{area_m2:.1},\"x\":{:.2},\"y\":{:.2},\"z\":{z:.2},\"heading\":{heading:.1}}}", it.building, r.level, r.kind.name(), cam.x, cam.y));
            }
        }
        std::fs::write(out, format!("[{}]", rows.join(",")))?;
        return Ok(());
    }
    if args.first().is_some_and(|a| a == "homes") {
        let usage = "usage: mapgen homes AREA.json OUT.json";
        let [path, out] = &args[1..] else { return Err(usage.into()) };
        let m = mapgen::gamify_area(&area::Area::from_json(&std::fs::read_to_string(path)?)?, DEFAULT_SEED)?;
        let rows: Vec<String> = (0..m.buildings.len()).filter(|&i| mapgen::plots::is_home(&m.buildings[i])).map(|i| {
            let b = &m.buildings[i];
            let k = b.footprint.len() as f32;
            let c = b.footprint.iter().fold((0.0, 0.0), |c, p| (c.0 + p.x / k, c.1 + p.y / k));
            let word = |v: String| if v == "Some(ClayTile)" { "\"clay_tile\"".into() } else { v.strip_prefix("Some(").map_or("null".into(), |w| format!("\"{}\"", w.trim_end_matches(')').to_lowercase())) };
            let garage = sim::map::front_of(&m, i).iter().any(|f| f.garage.is_some()) || m.has_detached_garage(i);
            format!("{{\"at\":[{:.1},{:.1}],\"wall\":\"{}\",\"year\":{},\"roof\":{},\"storeys\":{},\"garage\":{garage}}}", c.0, c.1, format!("{:?}", b.wall).to_lowercase(), b.year.map_or("null".into(), |y| y.to_string()), word(format!("{:?}", b.roof.material)), b.storeys)
        }).collect();
        std::fs::write(out, format!("[{}]", rows.join(",")))?;
        return Ok(());
    }
    if args.first().is_some_and(|a| a == "objects") {
        let usage = "usage: mapgen objects AREA.json OUT.json";
        let [path, out] = &args[1..] else { return Err(usage.into()) };
        let m = mapgen::gamify_area(&area::Area::from_json(&std::fs::read_to_string(path)?)?, DEFAULT_SEED)?;
        let row = |kind: String, pts: &[sim::map::Vec2]| format!("{{\"kind\":\"{}\",\"points\":{:?}}}", kind.to_lowercase(), pts.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>());
        let rows: Vec<String> = m.yard_objects.iter().map(|y| row(format!("{:?}", y.kind), &y.outline))
            .chain(m.buildings.iter().map(|b| row(format!("{:?}", b.kind), &b.footprint)))
            .chain(m.fences.iter().map(|f| row(format!("{}_line", if f.material == sim::map::FenceMaterial::Hedge { "hedge" } else { "fence" }), &f.points)))
            .chain(m.trees.iter().map(|t| row("tree".into(), &[m.props[t.prop as usize].pos])))
            .collect();
        std::fs::write(out, format!("[{}]", rows.join(",")))?;
        return Ok(());
    }
    if args.first().is_some_and(|a| a == "roofs") {
        let usage = "usage: mapgen roofs AREA.json X,Y;X,Y;... (read from a file)";
        let [path, points] = &args[1..] else { return Err(usage.into()) };
        let m = mapgen::gamify_area(&area::Area::from_json(&std::fs::read_to_string(path)?)?, DEFAULT_SEED)?;
        for l in std::fs::read_to_string(points)?.lines() {
            let v: Vec<f32> = l.split(',').filter_map(|s| s.parse().ok()).collect();
            let p = sim::map::Vec2::new(v[0], v[1]);
            match m.buildings.iter().position(|b| sim::map::point_in_polygon(p, &b.footprint)) {
                Some(i) => println!("{i},{:.3},{}", sim::map::roof_height(&m.buildings[i], p) - m.buildings[i].base_m, m.buildings[i].roof_faces.iter().filter(|f| f.plane().is_some()).count()),
                None => println!("-1,0,0"),
            }
        }
        return Ok(());
    }
    if args.first().is_some_and(|a| a == "cover") {
        let usage = "usage: mapgen cover AREA.json OUT.bin";
        let [path, out] = &args[1..] else { return Err(usage.into()) };
        let mut m = mapgen::gamify_area(&area::Area::from_json(&std::fs::read_to_string(path)?)?, DEFAULT_SEED)?;
        m.build_index();
        let n = (m.width * 2.0).round() as usize;
        let bytes: Vec<u8> = (0..n * n).map(|k| {
            let p = sim::map::Vec2::new((k % n) as f32 * 0.5 + 0.25, (k / n) as f32 * 0.5 + 0.25);
            if m.buildings.iter().any(|b| sim::map::point_in_polygon(p, &b.footprint)) { return 100 }
            if m.areas.iter().any(|a| a.kind == sim::map::AreaKind::Water && a.contains(p)) { return 101 }
            m.footing(p).cover as u8
        }).collect();
        std::fs::write(out, bytes)?;
        return Ok(());
    }
    if args.first().is_some_and(|a| a == "probe") {
        let path = args.iter().find(|a| a.ends_with(".json")).ok_or("usage: mapgen probe AREA.json X,Y [X,Y ...] [--r R]")?;
        let area = area::Area::from_json(&std::fs::read_to_string(path)?)?;
        let opt = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).map(String::as_str);
        let seed: u64 = opt("--seed").map_or(Ok(DEFAULT_SEED), str::parse)?;
        let r: f32 = opt("--r").map_or(Ok(12.0), str::parse)?;
        let points: Vec<sim::map::Vec2> = args
            .iter()
            .filter_map(|a| a.split_once(',').and_then(|(x, y)| Some(sim::map::Vec2::new(x.trim().parse().ok()?, y.trim().parse().ok()?))))
            .collect();
        let m = mapgen::gamify_area(&area, seed)?;
        let mut mm = m.clone();
        let g = mapgen::probe::plan_for(&area, &mut mm, seed);
        print!("{}", mapgen::probe::probe(&area, &m, g.as_ref().map(|g| &g.plan), &points, r));
        return Ok(());
    }
    let opt = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).map(String::as_str);
    let week = args.first().is_some_and(|a| a == "week");
    let path = args.iter().skip(week as usize).find(|a| a.ends_with(".json")).ok_or("usage: mapgen [week] AREA.json [--seed N] [--png OUT.png]")?;
    let area = area::Area::from_json(&std::fs::read_to_string(path)?)?;
    let seed: u64 = opt("--seed").map_or(Ok(DEFAULT_SEED), str::parse)?;
    let t = std::time::Instant::now();
    let mut m = mapgen::gamify_area(&area, seed)?;
    println!(
        "{}: {} buildings, {} lots, {} yard objects, {} fences, {} openings, {} trees, {} props, {} interiors, {} stores in {:.1} s (hash {:016x})",
        m.name,
        m.buildings.len(),
        m.lots.len(),
        m.yard_objects.len(),
        m.fences.len(),
        m.openings.len(),
        m.trees.len(),
        m.props.len(),
        m.interiors.len(),
        m.stores.len(),
        t.elapsed().as_secs_f32(),
        m.content_hash()
    );
    {
        let signs = m.props.iter().filter(|p| p.kind == sim::map::PropKind::StreetSign).count();
        let eg: Vec<String> = m.sign_names.iter().take(4).map(|(p, n, _)| format!("{n} at ({:.0},{:.0})", p.x, p.y)).collect();
        println!("street-name signs: {signs}, {} names of the streets that meet there on them; e.g. {}", m.sign_names.len(), eg.join("; "));
    }
    if let Some(out) = opt("--png") {
        std::fs::write(out, png::preview_png(&m))?;
        println!("wrote {out}");
    }
    if week {
        let when = gamify::When::parse(opt("--when").unwrap_or("2026-05-16 14:00"))?;
        let residents: usize = opt("--residents").map_or(Ok(0), str::parse)?;
        let stage = if args.iter().any(|a| a == "--garden") { gamify::Stage::GardenSit } else { gamify::Stage::Life };
        let o = gamify::Options { lat: area.place.lat, lon: area.place.lon, when, residents, seed, stage, days: 7 };
        let g = gamify::gamify(&mut m, mapgen::surveyed_lots(&area), &o)?;
        for line in &g.report {
            println!("  {line}");
        }
    }
    Ok(())
}

fn audit(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let n: u64 = args.iter().position(|a| a == "--seeds").and_then(|i| args.get(i + 1)).map_or(Ok(3), |s| s.parse())?;
    let seeds: Vec<u64> = (0..n.max(1)).map(|k| DEFAULT_SEED.wrapping_add(k)).collect();
    let mut failed = 0;
    for path in args.iter().filter(|a| a.ends_with(".json")) {
        let area = area::Area::from_json(&std::fs::read_to_string(path)?)?;
        let t = std::time::Instant::now();
        let checks = mapgen::audit::audit(&area, &seeds);
        println!("{path} ({:.0} s)", t.elapsed().as_secs_f32());
        for c in &checks {
            let tag = match (c.pass, c.hard) {
                (true, _) => "ok  ",
                (false, true) => "FAIL",
                (false, false) => "off ",
            };
            println!("  {tag} {:58} {}", c.name, c.value);
            failed += (!c.pass && c.hard) as usize;
        }
    }
    if failed > 0 {
        return Err(format!("{failed} hard checks failed").into());
    }
    Ok(())
}
