use super::{check, pct, Check};
use sim::map::{door_of, point_in_polygon, BuildingKind, FurnitureKind, Interior, LevelKind, MapData, PassageKind, RoomKind, Vec2};

fn room_of(it: &Interior, z: f32, p: Vec2) -> Option<usize> {
    let li = it.levels.iter().position(|l| (l.floor_z - z).abs() < 0.3)?;
    it.rooms.iter().position(|r| r.level as usize == li && point_in_polygon(p, &r.outline))
}

pub fn doors(it: &Interior) -> Vec<(usize, usize)> {
    it.passages
        .iter()
        .filter(|p| matches!(p.kind, PassageKind::Doorway | PassageKind::InnerDoorGap | PassageKind::Stair))
        .filter_map(|p| room_of(it, p.bottom_z, p.a).zip(room_of(it, p.floor_at(1.0), p.b)))
        .filter(|(a, b)| a != b)
        .collect()
}

fn extent(outline: &[Vec2]) -> (f32, f32) {
    let u = sim::map::longest_edge_dir(outline);
    let span = |x: f32, y: f32| outline.iter().map(|p| p.x * x + p.y * y).fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
    let (a, b) = (span(u.x, u.y), span(-u.y, u.x));
    ((a.1 - a.0).min(b.1 - b.0), (a.1 - a.0).max(b.1 - b.0))
}

pub fn interiors(m: &MapData, out: &mut Vec<Check>) {
    use RoomKind::*;
    let (mut homes, mut complete, mut rooms, mut reached, mut front_ok, mut fronts) = (0, 0, 0, 0, 0, 0);
    let (mut odd_ways, mut cramped, mut habitable, mut equipped, mut blocked, mut inner_doors) = (Vec::new(), 0, 0, 0, 0, 0);
    let (mut bare, mut cut_off, mut lacking): (Vec<String>, Vec<String>, Vec<String>) = (Vec::new(), Vec::new(), Vec::new());
    let (mut sizes, mut baths, mut ensuite, mut through): ([Vec<f32>; 3], usize, usize, usize) = Default::default();
    let holed: usize = m.interiors.iter().map(|it| (it, &m.buildings[it.building as usize].footprint)).map(|(it, f)| it.passages.iter().filter(|p| matches!(p.kind, PassageKind::Duct | PassageKind::JoistGap) && [p.a, p.b].iter().any(|q| !point_in_polygon(*q, f) || sim::map::dist_to_boundary(f, *q) < sim::map::OUTER_WALL_M)).count()).sum();
    check(out, "ducts and joist gaps that run into an outside wall", holed.to_string(), holed == 0, true);
    for it in &m.interiors {
        let b = &m.buildings[it.building as usize];
        let storey = |r: &sim::map::Room| it.levels[r.level as usize].kind == LevelKind::Storey;
        let floor_m2: f32 = it.rooms.iter().filter(|r| storey(r)).map(|r| sim::map::signed_area(&r.outline).abs()).sum();
        if !matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) || floor_m2 < 45.0 {
            continue;
        }
        homes += 1;
        let has = |k: RoomKind| it.rooms.iter().any(|r| r.kind == k);
        complete += [Kitchen, Living, Bathroom, Bedroom].into_iter().all(has) as usize;
        lacking.extend([Kitchen, Living, Bathroom, Bedroom].into_iter().filter(|k| !has(*k)).map(|k| format!("no {k:?} in {:.0} m2 at ({:.0},{:.0})", floor_m2, b.footprint[0].x, b.footprint[0].y)));
        let ways = doors(it);
        let next = |i: usize| ways.iter().filter(move |(a, b)| *a == i || *b == i).map(move |(a, b)| if *a == i { *b } else { *a });
        let front = door_of(b, &m.roads).and_then(|d| {
            let nearest = it.passages.iter().filter(|p| matches!(p.kind, PassageKind::DoorGap | PassageKind::OpenDoor)).min_by(|p, q| p.centre().dist(d.at).total_cmp(&q.centre().dist(d.at)))?;
            room_of(it, nearest.bottom_z, nearest.b)
        });
        if let Some(f) = front {
            fronts += 1;
            front_ok += (matches!(it.rooms[f].kind, Hall | Living) || it.rooms[f].kind == Public && !m.stores_in(it.building as usize).is_empty()) as usize;
        }
        let mut seen = vec![false; it.rooms.len()];
        let mut queue: Vec<usize> = front.or_else(|| it.rooms.iter().position(&storey)).into_iter().collect();
        while let Some(i) = queue.pop() {
            if !std::mem::replace(&mut seen[i], true) {
                queue.extend(next(i));
            }
        }
        let piece = |i: usize, k: FurnitureKind| it.furniture.iter().any(|f| f.kind == k && f.level == it.rooms[i].level && point_in_polygon(f.centre, &it.rooms[i].outline));
        let mut all = true;
        for (i, r) in it.rooms.iter().enumerate().filter(|(_, r)| storey(r)) {
            rooms += 1;
            reached += seen[i] as usize;
            if !seen[i] {
                cut_off.push(format!("{:?} at ({:.0},{:.0})", r.kind, r.outline[0].x, r.outline[0].y));
            }
            let from: Vec<RoomKind> = next(i).map(|j| it.rooms[j].kind).collect();
            if !from.is_empty() && (r.kind == Bathroom && from.iter().all(|k| *k == Kitchen) || r.kind == Bedroom && from.iter().all(|k| matches!(k, Bedroom | Bathroom | Kitchen))) {
                odd_ways.push(format!("{:?} off {:?} at ({:.0},{:.0})", r.kind, from[0], r.outline[0].x, r.outline[0].y));
            }
            if let Some(k) = [Bedroom, Bathroom, Kitchen].iter().position(|k| *k == r.kind) {
                sizes[k].push(sim::map::signed_area(&r.outline).abs());
            }
            let only_bedrooms = !from.is_empty() && from.iter().all(|k| *k == Bedroom);
            baths += (r.kind == Bathroom && !from.is_empty()) as usize;
            ensuite += (r.kind == Bathroom && only_bedrooms) as usize;
            through += (r.kind == Bedroom && only_bedrooms) as usize;
            if matches!(r.kind, Living | Kitchen | Dining | Bedroom | Office) {
                let (short, long) = extent(&r.outline);
                habitable += 1;
                cramped += (short < 2.1 || long > short * 3.2) as usize;
            }
            let fitted = match r.kind {
                Kitchen => [FurnitureKind::Stove, FurnitureKind::Sink, FurnitureKind::Fridge].into_iter().all(|k| piece(i, k)),
                Living => piece(i, FurnitureKind::Sofa),
                Bedroom => piece(i, FurnitureKind::Bed),
                Bathroom => piece(i, FurnitureKind::Toilet),
                _ => true,
            };
            if !fitted {
                bare.push(format!("{:?} at ({:.0},{:.0})", r.kind, r.outline[0].x, r.outline[0].y));
            }
            all &= fitted;
        }
        equipped += all as usize;
        for p in it.passages.iter().filter(|p| matches!(p.kind, PassageKind::Doorway | PassageKind::InnerDoorGap | PassageKind::DoorGap | PassageKind::OpenDoor)) {
            inner_doors += 1;
            blocked += it.furniture.iter().any(|f| !f.kind.open_under() && (it.levels[f.level as usize].floor_z - p.bottom_z).abs() < 0.3 && [p.a, p.b, p.centre()].iter().any(|q| f.covers(*q))) as usize;
        }
    }
    let eg = |v: &[String]| if v.is_empty() { String::new() } else { format!("; e.g. {}", v[..v.len().min(4)].join(", ")) };
    check(out, "houses (45 m2+) with a kitchen, living room, bathroom and bedroom", format!("{}{}", pct(complete, homes), eg(&lacking)), complete * 50 >= homes * 49, true);
    check(out, "rooms on the storeys reached from the front door through doors and stairs", format!("{}{}", pct(reached, rooms), eg(&cut_off)), reached * 100 >= rooms * 97, true);
    check(out, "front doors that open into a hall or living room", pct(front_ok, fronts), front_ok * 10 >= fronts * 9, true);
    check(out, "bathrooms entered only from a kitchen, bedrooms only through another room", format!("{}{}", odd_ways.len(), eg(&odd_ways)), odd_ways.len() * 10 <= homes, true);
    check(out, "habitable rooms under 2.1 m wide or over 3.2 times as long as wide", pct(cramped, habitable), cramped * 10 <= habitable, true);
    check(out, "houses whose kitchens, living rooms, bedrooms and bathrooms all have their fittings", format!("{}{}", pct(equipped, homes), eg(&bare)), equipped * 10 >= homes * 9, true);
    check(out, "doors with furniture standing in them", pct(blocked, inner_doors), blocked == 0, true);
    let median = sizes.map(|mut v| {
        v.sort_by(f32::total_cmp);
        v.get(v.len() / 2).copied().unwrap_or(0.0)
    });
    let value = format!("{:.1} / {:.1} / {:.1} m2, {}, {through}", median[0], median[1], median[2], pct(ensuite, baths));
    check(out, "median bedroom / bathroom / kitchen, en-suite bathrooms, bedrooms off only a bedroom (ResPlan's 432 houses: 19.5 / 4.9 / 11.5 m2, 57 %, 0)", value, through == 0, false);
}
