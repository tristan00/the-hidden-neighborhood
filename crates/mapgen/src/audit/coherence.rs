//! Coherence: whether the map reads as a lived-in neighbourhood. Phase 2 (`gamify`) is run on the map with its
//! defaults (everyone, `Life`), and the result is measured:
//!
//! * **households**: the share of lived-in homes (houses, terraces, flats) with a household; people per household,
//!   children, people over 65, dogs and cats against the country's row in `assets/data/households.ron`;
//! * **cars**: metres of every planned drive over ground a car does not drive on (lawn, paths, buildings), fence
//!   lines it crosses, and cars parked off a driveway, garage, paving or street;
//! * **garages**: each garage's door opens onto a driveway (or paving, an alley, a street) that joins a road or alley;
//! * **front doors**: a walkable path from each home's front door to its kerb;
//! * **fences**: fence pieces under 1.5 m (fragments), and house lots whose fenced boundary has an unexplained gap
//!   (open, with no gate, no driveway crossing it, no wall closing it, no road, and no survey that measured it open);
//! * **yards**: what stands in each back yard against the regional prior (`fill::yard_prior`), and the things
//!   animals can meddle with on each lived-in lot.

use super::{check, Check};
use crate::gamify::{self, census, homes};
use crate::gamify::drivable::{opening_at, Fences, Ground, BUILDING, DRIVE, ROAD};
use sim::map::{dist_seg, dist_to_way, point_in_polygon, AreaKind, BuildingKind, MapData, OpeningKind, PassageKind, PropKind, Vec2, YardKind};
use sim::humans::{ActKind, TownPlan};

fn area(poly: &[Vec2]) -> f32 {
    sim::map::signed_area(poly).abs()
}

/// Homes as the audit counts them: houses and terraces of 30 m2 or more, and blocks of flats.
pub fn lived_in(m: &MapData) -> Vec<usize> {
    (0..m.buildings.len())
        .filter(|&i| {
            let b = &m.buildings[i];
            (matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) && area(&b.footprint) >= 30.0) || b.kind == BuildingKind::Apartments
        })
        .collect()
}

/// The checks on one map (seed `seed` of area `a`).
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
    let p: &TownPlan = &g.plan;
    check(out, "phase 2 plans the town", format!("{} households, {} people, {} pets, {} cars, {} things in {:.1} s", p.households.len(), p.residents.len(), p.pets.len(), p.cars.len(), p.things.len(), t.elapsed().as_secs_f32()), true, true);
    let m = &mm;

    // Street-name signs say the real names: every sign at a junction of named streets carries them, and each name on
    // it is the name of a street within 25 m of the sign (a sign stands back from a wide junction's corner).
    {
        let named_road_near = |p: sim::map::Vec2, r: f32| m.roads.iter().filter(|w| w.name.is_some() && !w.service).any(|w| sim::map::dist_to_way(p, w) <= r);
        let signs: Vec<sim::map::Vec2> = m.props.iter().filter(|p| p.kind == sim::map::PropKind::StreetSign).map(|p| p.pos).collect();
        let at_named = signs.iter().filter(|p| named_road_near(**p, 15.0)).count();
        let with_words = signs.iter().filter(|p| named_road_near(**p, 15.0) && m.sign_names.iter().any(|(q, _)| (q.x - p.x).hypot(q.y - p.y) < 0.05)).count();
        let true_words = m
            .sign_names
            .iter()
            .filter(|(q, n)| n.split(" / ").all(|name| m.roads.iter().any(|w| w.name.as_deref() == Some(name) && sim::map::dist_to_way(*q, w) <= 25.0)))
            .count();
        let named_streets = a.streets.iter().filter(|s| s.name.is_some()).count();
        check(
            out,
            "street-name signs at named streets saying their real names / names true to the streets there",
            format!("{} / {}; {named_streets} named streets in the area", super::pct(with_words, at_named), super::pct(true_words, m.sign_names.len())),
            (at_named == 0 || with_words * 10 >= at_named * 9) && true_words == m.sign_names.len(),
            true,
        );
    }

    // Mapped traffic control is where the map says: each stop or give-way sign and each set of signals OpenStreetMap
    // records on a public road stands near its spot, each marked crossing on a road is painted there, and every sign
    // that has a facing faces along a road (toward the traffic it speaks to).
    {
        use area::FixtureKind as K;
        use sim::map::PropKind as P;
        let d2 = |a: sim::map::Vec2, b: sim::map::Vec2| (a.x - b.x).hypot(a.y - b.y);
        let on_road = |p: sim::map::Vec2| m.roads.iter().filter(|w| !w.service).any(|w| sim::map::dist_to_way(p, w) <= w.width * 0.5 + 3.0);
        let at = |f: &area::Fixture| sim::map::Vec2::new(f.position.x, f.position.y);
        let mapped = |k: K| a.fixtures.iter().filter(move |f| f.kind == k).map(at).filter(|p| on_road(*p));
        let placed_near = |k: P, p: sim::map::Vec2, r: f32| m.props.iter().any(|q| q.kind == k && d2(q.pos, p) <= r);
        let (mut want, mut got) = (0, 0);
        for (k, pk, r) in [(K::StopSign, P::StopSign, 15.0), (K::GiveWay, P::GiveWaySign, 15.0), (K::TrafficSignals, P::TrafficLight, 25.0)] {
            for p in mapped(k) {
                want += 1;
                got += placed_near(pk, p, r) as usize;
            }
        }
        let crossings: Vec<sim::map::Vec2> = mapped(K::Crossing).filter(|p| m.roads.iter().filter(|w| !w.service).any(|w| sim::map::dist_to_way(*p, w) <= w.width * 0.5 + 0.5)).collect();
        let painted = crossings.iter().filter(|p| m.crossings.iter().any(|c| d2(c.at, **p) <= 3.5)).count();
        let along_road = m
            .prop_facing
            .iter()
            .filter(|(p, f)| {
                m.roads.iter().filter(|w| !w.service).any(|w| {
                    w.points.windows(2).any(|s| {
                        let (dx, dy) = (s[1].x - s[0].x, s[1].y - s[0].y);
                        let l = dx.hypot(dy).max(1e-3);
                        sim::map::dist_seg(*p, s[0], s[1]) <= w.width * 0.5 + 8.0 && ((dx * f.x + dy * f.y) / l).abs() >= 0.7
                    })
                })
            })
            .count();
        check(
            out,
            "mapped stop and give-way signs and signals placed / marked crossings painted / signs facing along a road",
            format!("{} / {} / {}", super::pct(got, want), super::pct(painted, crossings.len()), super::pct(along_road, m.prop_facing.len())),
            got * 10 >= want * 8 && painted * 10 >= crossings.len() * 9 && along_road * 10 >= m.prop_facing.len() * 9,
            true,
        );
    }

    // Households in every lived-in home.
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
    // People per household against the census row.
    let c = census::at(a.place.lat, a.place.lon);
    let n_hh = p.households.len().max(1) as f32;
    let mean = p.residents.len() as f32 / n_hh;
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

    // Cars: every planned drive, and where each car is kept.
    let ground = Ground::build(m);
    let fences = Fences::new(m);
    // Every drive as the car makes it: from where the car stands (its parking spot, or where the last drive left it;
    // a drive back onto the map starts at the map's edge).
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
        total += line.windows(2).map(|w| homes::dist(w[0], w[1])).sum::<f32>();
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
    // Cars kept at their own home: the parking spot within 30 m of the home's front door.
    let far = p.cars.iter().filter(|c| p.properties.get(c.property as usize).is_none_or(|pr| homes::dist(pr.front_door, c.parking.pos()) > 30.0)).count();
    check(out, "cars kept more than 30 m from their own front door", format!("{far} of {}", p.cars.len()), far == 0, false);

    // Garages: a door onto a driveway that reaches a road or alley.
    let (mut n_gar, mut door_ok, mut joined) = (0usize, 0usize, 0usize);
    let mut lost: Vec<String> = Vec::new();
    for (bi, b) in m.buildings.iter().enumerate() {
        let it = m.interiors.iter().find(|i| i.building == bi as u32);
        let doors: Vec<&sim::map::Passage> = it.map_or(Vec::new(), |i| i.passages.iter().filter(|q| q.kind == PassageKind::GarageDoorGap).collect());
        if (b.kind != BuildingKind::Garage && doors.is_empty()) || area(&b.footprint) < crate::lots::MIN_GARAGE_M2 {
            continue;
        }
        n_gar += 1;
        let Some(d) = doors.first() else { continue };
        let (outp, inn) = if !point_in_polygon(d.a, &b.footprint) { (d.a, d.b) } else { (d.b, d.a) };
        let o = homes::norm(Vec2::new(outp.x - inn.x, outp.y - inn.y));
        let front = Vec2::new(outp.x + o.x * 1.2, outp.y + o.y * 1.2);
        if ground.at(front) & DRIVE == 0 || ground.at(front) & BUILDING != 0 {
            if lost.len() < 3 {
                lost.push(format!("door at ({:.0},{:.0}) onto lawn", front.x, front.y));
            }
            continue;
        }
        door_ok += 1;
        // Flood the drivable raster from the door to a road or alley.
        let Some(start) = ground.cell(front) else { continue };
        let mut seen = std::collections::HashSet::new();
        let mut stack = vec![start];
        seen.insert(start);
        let mut ok = false;
        while let Some(i) = stack.pop() {
            if ground.bits[i] & ROAD != 0 {
                ok = true;
                break;
            }
            if seen.len() > 40_000 {
                break;
            }
            let (x, y) = ((i as i32) % ground.w, (i as i32) / ground.w);
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= ground.w || ny >= ground.h {
                    continue;
                }
                let j = (ny * ground.w + nx) as usize;
                if ground.bits[j] & DRIVE != 0 && ground.bits[j] & BUILDING == 0 && seen.insert(j) {
                    stack.push(j);
                }
            }
        }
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

    // Front doors: a walkable path to the kerb.
    let hs = homes::homes(m, &p.grid, crate::surveyed_lots(a));
    let mut no_path: Vec<String> = Vec::new();
    let mut path_ok = 0;
    for h in &hs {
        let ok = p.grid.find_path(h.prop.front_door, h.prop.kerb, 120.0, 2_000_000).is_some_and(|q| q.last().is_some_and(|e| homes::dist(*e, h.prop.kerb) < 3.0));
        path_ok += ok as usize;
        if !ok && no_path.len() < 3 {
            no_path.push(format!("({:.0},{:.0})", h.prop.front_door.x, h.prop.front_door.y));
        }
    }
    check(
        out,
        "homes with a walkable path from the front door to the street",
        format!("{}{}", super::pct(path_ok, hs.len()), if no_path.is_empty() { String::new() } else { format!("; e.g. {}", no_path.join(" ")) }),
        path_ok * 50 >= hs.len() * 49,
        true,
    );

    // Fences: fragments, and fenced house lots with an unexplained gap.
    // A fragment: a piece under 1.5 m with an end that meets no other fence or wall (a stub left standing alone).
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
    let dense_or_survey = a.known.elevation.is_some();
    let drives: Vec<(&Vec<Vec2>, Vec2)> = m
        .yard_objects
        .iter()
        .filter(|y| y.kind == YardKind::Driveway)
        .map(|y| {
            let n = y.outline.len();
            let ax = (0..n).map(|i| (y.outline[i], y.outline[(i + 1) % n])).max_by(|p, q| homes::dist(p.0, p.1).total_cmp(&homes::dist(q.0, q.1))).map_or(Vec2::new(1.0, 0.0), |(p, q)| homes::norm(Vec2::new(q.x - p.x, q.y - p.y)));
            (&y.outline, ax)
        })
        .collect();
    let (mut fenced_lots, mut gappy) = (0usize, 0usize);
    let mut gap_eg: Vec<String> = Vec::new();
    for (li, lot) in m.lots.iter().enumerate() {
        if !lot.residential {
            continue;
        }
        let has_house = m.buildings.iter().any(|b| matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) && point_in_polygon(homes::centroid(&b.footprint), &lot.outline));
        if !has_house {
            continue;
        }
        let sides = a.properties.get(li).map(|pp| &pp.lot.sides);
        let o = &lot.outline;
        // 'F' fenced or gated, 'X' open for a reason, 'O' open.
        let mut marks: Vec<u8> = Vec::new();
        let mut at: Vec<Vec2> = Vec::new();
        for i in 0..o.len() {
            let (p0, p1) = (o[i], o[(i + 1) % o.len()]);
            let len = homes::dist(p0, p1);
            let dir = homes::norm(Vec2::new(p1.x - p0.x, p1.y - p0.y));
            let k = (len / 0.5).ceil().max(1.0) as usize;
            for j in 0..k {
                let t = (j as f32 + 0.5) / k as f32;
                let q = Vec2::new(p0.x + (p1.x - p0.x) * t, p0.y + (p1.y - p0.y) * t);
                at.push(q);
                let mut fenced = false;
                for &(fi, f0, f1, s0) in fences.near(q) {
                    // A hedge is a metre thick: one standing just inside the line is on it.
                    let reach = if m.fences[fi as usize].material == sim::map::FenceMaterial::Hedge { 0.8 } else { 0.35 };
                    if dist_seg(q, f0, f1) <= reach {
                        let fl = (f1.x - f0.x).hypot(f1.y - f0.y).max(1e-6);
                        let s = s0 + (((q.x - f0.x) * (f1.x - f0.x) + (q.y - f0.y) * (f1.y - f0.y)) / fl).clamp(0.0, fl);
                        // A missing panel is open; a gate (its leaf) and a worn way through a hedge are not gaps.
                        if opening_at(m, fi, s, 0.5) != Some(OpeningKind::Gap) || m.fences[fi as usize].material == sim::map::FenceMaterial::Hedge {
                            fenced = true;
                            break;
                        }
                    }
                }
                if fenced {
                    marks.push(b'F');
                    continue;
                }
                let by_road = m.roads.iter().any(|w| dist_to_way(q, w) <= w.outer_half() + 1.5) || m.paths.iter().any(|w| dist_to_way(q, w) <= w.width * 0.5 + 0.5);
                let by_wall = m.buildings.iter().any(|b| {
                    let (lo, hi) = sim::map::bbox(&b.footprint);
                    q.x >= lo.x - 0.9 && q.y >= lo.y - 0.9 && q.x <= hi.x + 0.9 && q.y <= hi.y + 0.9 && (point_in_polygon(q, &b.footprint) || sim::map::dist_to_boundary(&b.footprint, q) < 0.9)
                });
                let crossing_drive = drives.iter().any(|(d, ax)| {
                    (point_in_polygon(q, d) || sim::map::dist_to_boundary(d, q) < 0.3) && (dir.x * ax.x + dir.y * ax.y).abs() < 0.8
                });
                let water = m.areas.iter().any(|w| w.kind == AreaKind::Water && point_in_polygon(q, &w.polygon));
                // A side the survey measured with nothing standing on it is open for a reason, and so is a woodland edge
                // (a side mostly under tree cover).
                let on_side = |s: &area::Side| s.line.windows(2).any(|w| dist_seg(q, Vec2::new(w[0].x, w[0].y), Vec2::new(w[1].x, w[1].y)) < 0.3);
                let measured_open = sides.is_some_and(|ss| ss.iter().any(|s| on_side(s) && ((dense_or_survey && s.barrier.is_none()) || s.canopy.is_some_and(|c| c > 0.65))));
                marks.push(if by_road || by_wall || crossing_drive || water || measured_open { b'X' } else { b'O' });
            }
        }
        let nf = marks.iter().filter(|&&c| c == b'F').count();
        if nf * 5 < marks.len() || nf == marks.len() {
            fenced_lots += (nf * 5 >= marks.len()) as usize;
            continue;
        }
        fenced_lots += 1;
        // An open stretch of 1 m or more with fence at both ends (round the ring, from a fenced sample).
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

    // Garden work on the gardener's own lot, by its own beds and things.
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
        // What the lot holds to tend: its things and its beds.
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
            let d = marks.iter().map(|q| homes::dist(*q, pos)).fold(f32::MAX, f32::min);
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

    // Back yards: what stands in them (the yard model's kinds: not trees, which surveys measure, nor bins), against
    // the regional prior for a yard of that size.
    let mut counts: Vec<usize> = Vec::new();
    // Whether the back yard has room for anything (6 m2 of open ground).
    let mut roomy: Vec<bool> = Vec::new();
    let mut prior = 0.0f32;
    for h in hs.iter().filter(|h| m.buildings[h.prop.home as usize].kind != BuildingKind::Apartments && h.prop.lot.is_some()) {
        let behind = |q: Vec2| point_in_polygon(q, &h.prop.outline) && (q.x - h.centre.x) * h.front_dir.x + (q.y - h.centre.y) * h.front_dir.y < 0.0 && !point_in_polygon(q, &m.buildings[h.prop.home as usize].footprint);
        let mut n = 0;
        n += m
            .yard_objects
            .iter()
            .filter(|y| !matches!(y.kind, YardKind::Driveway | YardKind::Car | YardKind::Porch | YardKind::Shrub | YardKind::Bay) && behind(homes::centroid(&y.outline)))
            .count();
        n += m.buildings.iter().filter(|b| b.kind == BuildingKind::Shed && behind(homes::centroid(&b.footprint))).count();
        n += m.props.iter().filter(|q| matches!(q.kind, PropKind::Compost | PropKind::Deck | PropKind::Bench) && behind(q.pos)).count();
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
    // Things animals can meddle with, per lived-in home.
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
