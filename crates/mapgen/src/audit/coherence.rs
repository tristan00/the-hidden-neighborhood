
use super::{check, Check};
use area::geom::{line_length, longest_edge_dir, nearest_on_segment};
use crate::gamify::{self, census, homes};
use crate::gamify::drivable::{opening_at, Fences, Ground, BUILDING, DRIVE, ROAD};
use sim::map::{dist_seg, dist_to_way, point_in_polygon, AreaKind, BuildingKind, MapData, OpeningKind, PassageKind, PropKind, Vec2, YardKind};
use sim::humans::{ActKind, TownPlan};

pub fn lived_in(m: &MapData) -> Vec<usize> {
    (0..m.buildings.len()).filter(|&i| homes::is_home(&m.buildings[i])).collect()
}

pub fn coherence(a: &area::Area, m: &MapData, seed: u64, out: &mut Vec<Check>) {
    let mut mm = m.clone();
    let o = gamify::Options {
        lat: a.place.lat,
        lon: a.place.lon,
        when: gamify::When::parse("2026-05-16 14:00").unwrap(),
        residents: 0,
        seed,
        stage: gamify::Stage::Life,
        days: 7,
    };
    let t = std::time::Instant::now();
    let g = match gamify::gamify(&mut mm, crate::surveyed_lots(a), &o) {
        Ok(g) => g,
        Err(e) => {
            check(out, "phase 2 plans the town", e, false, true);
            return;
        }
    };
    let valid = mm.validate();
    check(out, "gamified map validates", valid.as_ref().err().map_or_else(|| "ok".into(), |e| format!("{e:?}")), valid.is_ok(), true);
    let p: &TownPlan = &g.plan;
    check(out, "phase 2 plans the town", format!("{} households, {} people, {} pets, {} cars, {} things in {:.1} s", p.households.len(), p.residents.len(), p.pets.len(), p.cars.len(), p.things.len(), t.elapsed().as_secs_f32()), true, true);
    let m = &mm;

    {
        let named_road_near = |p: Vec2, r: f32| m.roads.iter().filter(|w| w.name.is_some() && !w.service).any(|w| dist_to_way(p, w) <= r);
        let signs: Vec<Vec2> = m.props.iter().filter(|p| p.kind == PropKind::StreetSign).map(|p| p.pos).collect();
        let at_named = signs.iter().filter(|p| named_road_near(**p, 15.0)).count();
        let with_words = signs.iter().filter(|p| named_road_near(**p, 15.0) && m.sign_names.iter().any(|(q, ..)| q.dist(**p) < 0.05)).count();
        let true_words = m.sign_names.iter().filter(|(q, n, _)| m.roads.iter().any(|w| w.name.as_ref() == Some(n) && dist_to_way(*q, w) <= 25.0)).count();
        let named_streets = a.streets.iter().filter(|s| s.name.is_some()).count();
        check(
            out,
            "street-name signs at named streets saying their real names / names true to the streets there",
            format!("{} / {}; {named_streets} named streets in the area", super::pct(with_words, at_named), super::pct(true_words, m.sign_names.len())),
            (at_named == 0 || with_words * 10 >= at_named * 9) && true_words == m.sign_names.len(),
            true,
        );
    }

    {
        use area::FixtureKind as K;
        use PropKind as P;
        let on_road = |p: Vec2| m.roads.iter().filter(|w| !w.service).any(|w| dist_to_way(p, w) <= w.width * 0.5 + 3.0);
        let mapped = |k: K| a.fixtures.iter().filter(move |f| f.kind == k).map(|f| f.position).filter(|p| on_road(*p));
        let placed_near = |k: P, p: Vec2, r: f32| m.props.iter().any(|q| q.kind == k && q.pos.dist(p) <= r);
        let (mut want, mut got) = (0, 0);
        for (k, pk, r) in [(K::StopSign, P::StopSign, 15.0), (K::GiveWay, P::GiveWaySign, 15.0), (K::TrafficSignals, P::TrafficLight, 25.0)] {
            for p in mapped(k) {
                want += 1;
                got += placed_near(pk, p, r) as usize;
            }
        }
        let crossings: Vec<Vec2> = mapped(K::Crossing).filter(|p| m.roads.iter().filter(|w| !w.service).any(|w| dist_to_way(*p, w) <= w.width * 0.5 + 0.5)).collect();
        let painted = crossings.iter().filter(|p| m.crossings.iter().any(|c| c.marks.is_some() && c.at.dist(**p) <= (c.width * 0.5 + 1.0).max(3.5))).count();
        let signs: Vec<_> = m.prop_facing.iter().filter(|(p, _)| m.props.iter().any(|q| matches!(q.kind, P::StopSign | P::GiveWaySign | P::SpeedLimitSign | P::SpeedZoneSign | P::TrafficLight) && q.pos.dist(*p) < 0.05)).collect();
        let along_road = signs.iter().filter(|(p, f)| {
            m.roads.iter().filter(|w| !w.service).any(|w| {
                w.points.windows(2).any(|s| dist_seg(*p, s[0], s[1]) <= w.width * 0.5 + 8.0 && (s[1] - s[0]).norm().dot(*f).abs() >= 0.7)
            })
        }).count();
        check(
            out,
            "mapped stop and give-way signs and signals placed / marked crossings painted / signs facing along a road",
            format!("{} / {} / {}", super::pct(got, want), super::pct(painted, crossings.len()), super::pct(along_road, signs.len())),
            got * 10 >= want * 8 && painted * 10 >= crossings.len() * 9 && along_road * 10 >= signs.len() * 9,
            true,
        );
    }

    let homes_all = lived_in(m);
    let mut hh_of = vec![0u32; m.buildings.len()];
    for h in &p.households {
        if let Some(pr) = p.properties.get(h.property as usize) {
            hh_of[pr.home as usize] += 1;
        }
    }
    let with = homes_all.iter().filter(|&&b| hh_of[b] > 0).count();
    let flats: usize = homes_all.iter().filter(|&&b| m.buildings[b].kind == BuildingKind::Apartments).map(|&b| hh_of[b] as usize).sum();
    check(
        out,
        "lived-in homes with a household (houses, terraces, flats)",
        format!("{}; {} households in flats", super::pct(with, homes_all.len()), flats),
        with == homes_all.len(),
        true,
    );
    let c = census::from_demographics(a.place.lat, a.place.lon, a.demographics.as_ref());
    let n_hh = p.households.len().max(1) as f32;
    let hh_people: usize = p.households.iter().map(|h| h.residents.len()).sum();
    let mean = hh_people as f32 / n_hh;
    let mut sizes = [0usize; 5];
    let (mut kids, mut olds) = (0usize, 0usize);
    for h in &p.households {
        sizes[(h.residents.len().clamp(1, 5)) - 1] += 1;
        kids += h.residents.iter().any(|&r| p.residents[r as usize].age < 18) as usize;
        olds += h.residents.iter().any(|&r| p.residents[r as usize].age >= 65) as usize;
    }
    let dist: Vec<String> = sizes.iter().zip(c.size.iter()).map(|(&k, &w)| format!("{:.0}/{:.0}", 100.0 * k as f32 / n_hh, 100.0 * w)).collect();
    check(
        out,
        &format!("people per household vs census ({}, within 10 %)", c.code),
        format!("{mean:.2} vs {:.2}; sizes 1,2,3,4,5+ % drawn/census {}", c.mean_size, dist.join(" ")),
        !p.households.is_empty() && (mean - c.mean_size).abs() <= 0.1 * c.mean_size,
        true,
    );
    let dogs = p.households.iter().filter(|h| h.pets.iter().any(|&q| p.pets[q as usize].kind == sim::humans::PetKind::Dog)).count();
    let cats = p.households.iter().filter(|h| h.pets.iter().any(|&q| p.pets[q as usize].kind == sim::humans::PetKind::Cat)).count();
    let share = |k: usize| 100.0 * k as f32 / n_hh;
    let near = |x: usize, want: f32| (share(x) - 100.0 * want).abs() <= 6.0;
    check(
        out,
        "households with children / 65+ / dog / cat vs census (6 points)",
        format!("{:.0}/{:.0} %, {:.0}/{:.0} %, {:.0}/{:.0} %, {:.0}/{:.0} %", share(kids), 100.0 * c.children, share(olds), 100.0 * c.senior, share(dogs), 100.0 * c.dogs, share(cats), 100.0 * c.cats),
        near(kids, c.children) && near(olds, c.senior) && near(dogs, c.dogs) && near(cats, c.cats),
        false,
    );

    let ground = Ground::build(m);
    let fences = Fences::new(m);
    let mut routes: Vec<(u32, Vec<Vec2>)> = Vec::new();
    for r in &p.residents {
        let mut at: Option<Vec2> = None;
        let mut first = true;
        for act in &r.plan {
            if let ActKind::Drive { car, route, end } = &act.kind {
                let start = if first {
                    if matches!(r.start_posture, sim::humans::StartPosture::Away) { None } else { p.cars.get(*car as usize).map(|c| c.parking.pos()) }
                } else {
                    at
                };
                first = false;
                let mut line: Vec<Vec2> = start.into_iter().collect();
                line.extend(route.iter().map(|q| q.p));
                at = match end {
                    sim::humans::DriveEnd::Away => None,
                    _ => line.last().copied(),
                };
                if !routes.iter().any(|(c0, r0)| c0 == car && r0 == &line) {
                    routes.push((*car, line));
                }
            }
        }
    }
    let (mut total, mut lawn, mut inside, mut crossings) = (0.0f32, 0.0f32, 0.0f32, 0usize);
    let mut bad_cars: Vec<u32> = Vec::new();
    let mut bad_eg: Vec<String> = Vec::new();
    for (car, line) in &routes {
        total += line_length(line);
        let (l, i, c, at) = gamify::drivable::measure_at(m, &ground, &fences, line);
        if let (Some(q), true) = (at, bad_eg.len() < 3) {
            bad_eg.push(format!("car {car} ({}) at ({:.0},{:.0})", p.cars[*car as usize].parking.name(), q.x, q.y));
        }
        lawn += l;
        inside += i;
        crossings += c;
        if (l > 0.0 || i > 0.0 || c > 0) && !bad_cars.contains(car) {
            bad_cars.push(*car);
        }
    }
    check(
        out,
        "car routes over lawn or path / through buildings (m) / fence lines crossed",
        format!("{lawn:.0} m / {inside:.0} m / {crossings} of {total:.0} m driven by {} cars ({} cars off the drivable ground){}", p.cars.len(), bad_cars.len(), if bad_eg.is_empty() { String::new() } else { format!("; e.g. {}", bad_eg.join("; ")) }),
        lawn == 0.0 && inside == 0.0 && crossings == 0,
        true,
    );
    let parked_off = p.cars.iter().filter(|c| ground.at(c.parking.pos()) & DRIVE == 0).count();
    let kinds = ["garage", "driveway", "street"].map(|k| p.cars.iter().filter(|c| c.parking.name() == k).count());
    check(
        out,
        "cars parked off a driveway, garage, paving or street",
        format!("{} of {} (garage {}, driveway {}, street {})", parked_off, p.cars.len(), kinds[0], kinds[1], kinds[2]),
        parked_off == 0,
        true,
    );
    let garaged_cars = p.cars.iter().filter(|c| p.properties.get(c.property as usize).is_some_and(|pr| pr.garage.is_some())).count();
    check(
        out,
        "cars at homes with a garage parked in a garage",
        format!("{} of {garaged_cars} (total garages {})", kinds[0], p.garage_doors.len()),
        garaged_cars == 0 || kinds[0] > 0,
        true,
    );
    let far = p.cars.iter().filter(|c| p.properties.get(c.property as usize).is_none_or(|pr| pr.front_door.dist(c.parking.pos()) > 30.0)).count();
    check(out, "cars kept more than 30 m from their own front door", format!("{far} of {}", p.cars.len()), far == 0, false);

    let (mut n_gar, mut door_ok, mut joined) = (0usize, 0usize, 0usize);
    let mut lost: Vec<String> = Vec::new();
    for (bi, b) in m.buildings.iter().enumerate() {
        let it = m.interiors.iter().find(|i| i.building == bi as u32);
        let doors: Vec<&sim::map::Passage> = it.map_or(Vec::new(), |i| i.passages.iter().filter(|q| q.kind == PassageKind::GarageDoorGap).collect());
        if (b.kind != BuildingKind::Garage && doors.is_empty()) || homes::area(&b.footprint) < crate::lots::MIN_GARAGE_M2 {
            continue;
        }
        n_gar += 1;
        let Some(d) = doors.first() else { continue };
        let (outp, inn) = if !point_in_polygon(d.a, &b.footprint) { (d.a, d.b) } else { (d.b, d.a) };
        let front = outp + homes::norm(outp - inn) * 1.2;
        if ground.at(front) & DRIVE == 0 || ground.at(front) & BUILDING != 0 {
            if lost.len() < 3 {
                lost.push(format!("door at ({:.0},{:.0}) onto lawn", front.x, front.y));
            }
            continue;
        }
        door_ok += 1;
        let Some(start) = ground.cell(front) else { continue };
        let (gw, gh) = (ground.w as usize, ground.h as usize);
        let fill = area::geom::flood_fill(gw, gh, |x, y| {
            let b = ground.bits[y * gw + x];
            b & DRIVE != 0 && b & BUILDING == 0
        }, (start % gw, start / gw));
        let ok = fill.iter().enumerate().any(|(i, &hit)| hit && ground.bits[i] & ROAD != 0);
        joined += ok as usize;
        if !ok && lost.len() < 3 {
            lost.push(format!("drive at ({:.0},{:.0}) reaches no road", front.x, front.y));
        }
    }
    check(
        out,
        &format!("garages ({} m2+) whose door opens onto a driveway / that joins a road or alley", crate::lots::MIN_GARAGE_M2),
        format!("{} / {}{}", super::pct(door_ok, n_gar), super::pct(joined, n_gar), if lost.is_empty() { String::new() } else { format!("; e.g. {}", lost.join("; ")) }),
        joined * 10 >= n_gar * 9,
        true,
    );

    let hs = homes::homes(m, &p.grid, crate::surveyed_lots(a));
    let flat_grid = {
        let mut bare = m.clone();
        bare.replace_fences(Vec::new());
        bare.clear_walls();
        bare.terrain = None;
        bare.retain_props(|_, _| false);
        bare.retain_yard_objects(|_, _| false);
        crate::gamify::grids::base_grid(&bare)
    };
    let boxed_in = |bi: usize| {
        let fp = &m.buildings[bi].footprint;
        let s = if sim::map::signed_area(fp) > 0.0 { 1.0 } else { -1.0 };
        !(0..fp.len()).any(|i| {
            let (p0, q0) = (fp[i], fp[(i + 1) % fp.len()]);
            let on = -((q0 - p0) / p0.dist(q0).max(1e-3)).perp() * s;
            [0.25, 0.5, 0.75].iter().any(|&t| homes::leads_out(&flat_grid, p0.lerp(q0, t) + on * 0.65))
        })
    };
    let mut no_path: Vec<String> = Vec::new();
    let (mut path_ok, mut open_homes, mut boxed) = (0, 0, 0);
    for h in &hs {
        if homes::leads_out(&p.grid, h.prop.front_door) {
            path_ok += 1;
            open_homes += 1;
        } else if boxed_in(h.prop.home as usize) {
            boxed += 1;
        } else {
            open_homes += 1;
            if no_path.len() < 3 {
                no_path.push(format!("({:.0},{:.0})", h.prop.front_door.x, h.prop.front_door.y));
            }
        }
    }
    let box_note = if boxed > 0 { format!("; {boxed} boxed in by buildings") } else { String::new() };
    check(
        out,
        "homes with a walkable path from the front door to the street",
        format!("{}{box_note}{}", super::pct(path_ok, open_homes), if no_path.is_empty() { String::new() } else { format!("; e.g. {}", no_path.join(" ")) }),
        path_ok * 50 >= open_homes * 49,
        true,
    );

    let frags = m
        .fences
        .iter()
        .enumerate()
        .filter(|(fi, f)| {
            f.length() < 1.5
                && f.points.first().into_iter().chain(f.points.last()).any(|e| {
                    !m.fences.iter().enumerate().any(|(gi, g)| gi != *fi && g.points.windows(2).any(|w| dist_seg(*e, w[0], w[1]) < 0.3))
                        && !m.buildings.iter().any(|b| sim::map::dist_to_boundary(&b.footprint, *e) < 0.8)
                })
        })
        .count();
    let full_gaps = m.openings.iter().filter(|o| o.kind == OpeningKind::Gap && o.s1 - o.s0 >= 0.5 && m.fences[o.fence as usize].material != sim::map::FenceMaterial::Hedge).count();
    let gates = m.openings.iter().filter(|o| o.kind != OpeningKind::Gap && o.kind != OpeningKind::Hole).count();
    check(out, "fence stubs (under 1.5 m, a free end) / missing panels (Gap, not hedge) / gates", format!("{frags} of {} / {full_gaps} / {gates}", m.fences.len()), full_gaps == 0, true);
    let dense_or_survey = a.known.cloud_elevation();
    let drives: Vec<(&Vec<Vec2>, Vec2)> = m.yard_objects.iter().filter(|y| y.kind == YardKind::Driveway).map(|y| (&y.outline, longest_edge_dir(&y.outline))).collect();
    let sites = crate::plots::sites(m);
    let (mut fenced_lots, mut gappy) = (0usize, 0usize);
    let mut gap_eg: Vec<String> = Vec::new();
    for (li, lot) in m.lots.iter().enumerate() {
        if !lot.residential { continue; }
        let has_house = m.buildings.iter().any(|b| matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) && point_in_polygon(homes::centroid(&b.footprint), &lot.outline));
        if !has_house { continue; }
        let lc = homes::centroid(&lot.outline);
        let sides = a.properties.iter().find(|pp| pp.lot.boundary == lot.outline)
            .or_else(|| a.properties.iter().find(|pp| !pp.lot.boundary.is_empty() && point_in_polygon(lc, &pp.lot.boundary)))
            .map(|pp| &pp.lot.sides);
        let o = &lot.outline;
        let mut marks: Vec<u8> = Vec::new();
        let mut at: Vec<Vec2> = Vec::new();
        for i in 0..o.len() {
            let (p0, p1) = (o[i], o[(i + 1) % o.len()]);
            let dir = homes::norm(p1 - p0);
            let k = (p0.dist(p1) / 0.5).ceil().max(1.0) as usize;
            for j in 0..k {
                let q = p0.lerp(p1, (j as f32 + 0.5) / k as f32);
                at.push(q);
                let fenced = fences.near(q).iter().any(|&(fi, f0, f1, s0)| {
                    let reach = if m.fences[fi as usize].material == sim::map::FenceMaterial::Hedge { 0.6 } else if m.fences[fi as usize].source != sim::map::Source::Generated { 1.35 } else { 0.35 };
                    dist_seg(q, f0, f1) <= reach && {
                        let s = s0 + nearest_on_segment(q, f0, f1).dist(f0);
                        opening_at(m, fi, s, 0.5) != Some(OpeningKind::Gap) || m.fences[fi as usize].material == sim::map::FenceMaterial::Hedge
                    }
                });
                if fenced {
                    marks.push(b'F');
                    continue;
                }
                let by_road = m.roads.iter().any(|w| dist_to_way(q, w) <= w.outer_half() + 1.5) || m.paths.iter().any(|w| dist_to_way(q, w) <= w.width * 0.5 + 0.5);
                let by_wall = m.buildings.iter().any(|b| {
                    let (lo, hi) = sim::map::bbox(&b.footprint);
                    q.x >= lo.x - 0.9 && q.y >= lo.y - 0.9 && q.x <= hi.x + 0.9 && q.y <= hi.y + 0.9 && (point_in_polygon(q, &b.footprint) || sim::map::dist_to_boundary(&b.footprint, q) < 0.9)
                });
                let crossing_drive = drives.iter().any(|(d, ax)| (point_in_polygon(q, d) || sim::map::dist_to_boundary(d, q) < 0.3) && dir.dot(*ax).abs() < 0.8);
                let water = m.areas.iter().any(|w| w.kind == AreaKind::Water && point_in_polygon(q, &w.polygon));
                let on_side = |s: &area::Side| s.line.windows(2).any(|w| dist_seg(q, w[0], w[1]) < 0.3);
                let measured_open = sides.is_some_and(|ss| ss.iter().any(|s| on_side(s) && dense_or_survey && s.barrier.is_none()));
                let at_edge = q.x < 0.5 || q.y < 0.5 || q.x > m.width - 0.5 || q.y > m.height - 0.5;
                let ahead = sites.iter().any(|s| s.lot == li && s.frame.uv(q).1 > s.back);
                marks.push(if at_edge || ahead || by_road || by_wall || crossing_drive || water || measured_open { b'X' } else { b'O' });
            }
        }
        let nf = marks.iter().filter(|&&c| c == b'F').count();
        if nf * 5 < marks.len() || nf == marks.len() {
            fenced_lots += (nf * 5 >= marks.len()) as usize;
            continue;
        }
        fenced_lots += 1;
        let n = marks.len();
        let s0 = (0..n).find(|&i| marks[i] == b'F').unwrap_or(0);
        let mut runs: Vec<(u8, usize, usize)> = Vec::new();
        for k in 0..n {
            let i = (s0 + k) % n;
            match runs.last_mut() {
                Some(r) if r.0 == marks[i] => r.1 += 1,
                _ => runs.push((marks[i], 1, i)),
            }
        }
        let mut gap = false;
        for k in 0..runs.len() {
            let (kind, len, start) = runs[k];
            let prev = runs[(k + runs.len() - 1) % runs.len()].0;
            let next = runs[(k + 1) % runs.len()].0;
            if kind == b'O' && len >= 2 && prev == b'F' && next == b'F' {
                gap = true;
                if gap_eg.len() < 3 {
                    gap_eg.push(format!("({:.0},{:.0})", at[start].x, at[start].y));
                }
            }
        }
        gappy += gap as usize;
    }
    check(
        out,
        "fenced house lots with an unexplained gap in the fence",
        format!("{}{}", super::pct(gappy, fenced_lots), if gap_eg.is_empty() { String::new() } else { format!("; e.g. {}", gap_eg.join(" ")) }),
        gappy * 20 <= fenced_lots,
        true,
    );

    const GARDEN_ACTS: [&str; 12] = [
        "watering the beds",
        "watering the front pots",
        "watering the garden",
        "weeding",
        "mowing",
        "raking leaves",
        "in the garden",
        "pottering in the garden",
        "lunch outside",
        "in the garden with the little one",
        "out in the garden",
        "sitting in the garden",
    ];
    let (mut acts_n, mut acts_own, mut far) = (0usize, 0usize, 0.0f32);
    let mut stray: Vec<String> = Vec::new();
    for r in &p.residents {
        let Some(pr) = p.properties.get(r.property as usize) else { continue };
        let marks: Vec<Vec2> = p
            .things
            .iter()
            .filter(|t| t.property == Some(r.property))
            .map(|t| t.pos)
            .chain(m.yard_objects.iter().filter(|y| matches!(y.kind, YardKind::GardenBed | YardKind::RaisedBed) && point_in_polygon(homes::centroid(&y.outline), &pr.outline)).map(|y| homes::centroid(&y.outline)))
            .collect();
        for a in &r.plan {
            let pos = match &a.kind {
                ActKind::Stay { pos, inside: None, .. } if GARDEN_ACTS.contains(&a.why.as_str()) => *pos,
                ActKind::Sit { seat, .. } => p.things[*seat as usize].pos,
                _ => continue,
            };
            acts_n += 1;
            let mine = point_in_polygon(pos, &pr.outline);
            acts_own += mine as usize;
            let d = marks.iter().map(|q| q.dist(pos)).fold(f32::MAX, f32::min);
            if d < f32::MAX {
                far = far.max(d);
            }
            if !mine && stray.len() < 3 {
                stray.push(format!("{} \"{}\" at ({:.0},{:.0})", r.name, a.why, pos.x, pos.y));
            }
        }
    }
    check(
        out,
        "garden acts on the actor's own lot / farthest from a thing or bed of it",
        format!("{} / {far:.1} m{}", super::pct(acts_own, acts_n), if stray.is_empty() { String::new() } else { format!("; e.g. {}", stray.join("; ")) }),
        acts_own == acts_n,
        true,
    );

    let mut counts: Vec<usize> = Vec::new();
    let mut roomy: Vec<bool> = Vec::new();
    let mut prior = 0.0f32;
    for h in hs.iter().filter(|h| m.buildings[h.prop.home as usize].kind != BuildingKind::Apartments && h.prop.lot.is_some()) {
        let behind = |q: Vec2| point_in_polygon(q, &h.prop.outline) && (q - h.centre).dot(h.front_dir) < 0.0 && !point_in_polygon(q, &m.buildings[h.prop.home as usize].footprint);
        let mut n = 0;
        n += m
            .yard_objects
            .iter()
            .filter(|y| !matches!(y.kind, YardKind::Driveway | YardKind::Car | YardKind::Porch | YardKind::Shrub | YardKind::Bay) && behind(homes::centroid(&y.outline)))
            .count();
        n += m.buildings.iter().filter(|b| b.kind == BuildingKind::Shed && behind(homes::centroid(&b.footprint))).count();
        n += m.props.iter().filter(|q| matches!(q.kind, PropKind::Compost | PropKind::Bench) && behind(q.pos)).count();
        n += p
            .things
            .iter()
            .filter(|t| !matches!(t.kind, sim::humans::ThingKind::TrashCan | sim::humans::ThingKind::Dumpster) && t.from_yard.is_none() && p.properties.get(t.property.unwrap_or(u32::MAX) as usize).is_some_and(|pr| pr.home == h.prop.home) && behind(t.pos))
            .count();
        counts.push(n);
        roomy.push(h.back_garden_m2 >= 6.0);
        prior += crate::fill::yard_prior(&m.region, h.back_garden_m2);
    }
    let mean_items = counts.iter().sum::<usize>() as f32 / counts.len().max(1) as f32;
    let prior = prior / counts.len().max(1) as f32;
    let empty = counts.iter().zip(&roomy).filter(|(&n, &r)| n == 0 && r).count();
    check(
        out,
        &format!("items per back yard vs the regional prior for its size ({prior:.1})"),
        format!("{mean_items:.1} over {} back yards; {} of those with room (6 m2+) empty", counts.len(), super::pct(empty, roomy.iter().filter(|&&r| r).count())),
        mean_items >= 0.8 * prior && empty * 20 <= roomy.iter().filter(|&&r| r).count(),
        true,
    );
    let mut things_of = vec![0usize; m.buildings.len()];
    for t in &p.things {
        if let Some(pr) = t.property.and_then(|i| p.properties.get(i as usize)) {
            things_of[pr.home as usize] += 1;
        }
    }
    let houses: Vec<usize> = homes_all.iter().copied().filter(|&b| m.buildings[b].kind != BuildingKind::Apartments).collect();
    let n_things: usize = houses.iter().map(|&b| things_of[b]).sum();
    let three = houses.iter().filter(|&&b| things_of[b] >= 3).count();
    let none = houses.iter().filter(|&&b| things_of[b] == 0).count();
    check(
        out,
        "things per lived-in house (bins, pots, beds, compost, chairs, BBQ, bowls) / with 3+ / with none",
        format!("{:.1} / {} / {none}", n_things as f32 / houses.len().max(1) as f32, super::pct(three, houses.len())),
        none == 0,
        true,
    );
}
