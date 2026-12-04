use super::{check, pct, Check};
use crate::gamify::drivable::{Ground, BUILDING, DRIVE};
use sim::map::{
    bbox, centroid, dist_to_boundary, door_of, front_of, point_in_polygon, signed_area, BuildingKind, Furniture, FurnitureKind, InnerWall,
    Interior, LevelKind, MapData, Passage, PassageKind, Room, RoomKind, Vec2, YardKind, OUTER_WALL_M,
};

fn room_of(it: &Interior, z: f32, p: Vec2) -> Option<usize> {
    let li = it
        .levels
        .iter()
        .enumerate()
        .filter(|(_, l)| (l.floor_z - z).abs() < 0.35)
        .min_by(|(_, a), (_, b)| (a.floor_z - z).abs().total_cmp(&(b.floor_z - z).abs()))?
        .0;
    it.rooms.iter().position(|r| r.level as usize == li && point_in_polygon(p, &r.outline))
}

pub fn doors(it: &Interior) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for p in &it.passages {
        let pair = match p.kind {
            PassageKind::Doorway | PassageKind::InnerDoorGap | PassageKind::Stair => {
                room_of(it, p.bottom_z, p.a).zip(room_of(it, p.floor_at(1.0), p.b))
            }
            PassageKind::Hatch => {
                room_of(it, p.bottom_z, p.a).zip(room_of(it, p.bottom_z + p.headroom_m - 0.3, p.b))
            }
            _ => None,
        };
        if let Some((a, b)) = pair.filter(|(a, b)| a != b) {
            out.push((a, b));
        }
    }
    out
}

fn extent(outline: &[Vec2]) -> (f32, f32) {
    let u = sim::map::longest_edge_dir(outline);
    let span = |x: f32, y: f32| outline.iter().map(|p| p.x * x + p.y * y).fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
    let (a, b) = (span(u.x, u.y), span(-u.y, u.x));
    ((a.1 - a.0).min(b.1 - b.0), (a.1 - a.0).max(b.1 - b.0))
}

fn rooms_overlap(a: &Room, b: &Room) -> bool {
    if a.level != b.level {
        return false;
    }
    let (alo, ahi) = bbox(&a.outline);
    let (blo, bhi) = bbox(&b.outline);
    let (x0, x1) = (alo.x.max(blo.x), ahi.x.min(bhi.x));
    let (y0, y1) = (alo.y.max(blo.y), ahi.y.min(bhi.y));
    if x1 - x0 < 0.12 || y1 - y0 < 0.12 {
        return false;
    }
    for iy in 1..=5 {
        for ix in 1..=5 {
            let p = Vec2::new(x0 + (x1 - x0) * ix as f32 / 6.0, y0 + (y1 - y0) * iy as f32 / 6.0);
            if point_in_polygon(p, &a.outline)
                && point_in_polygon(p, &b.outline)
                && dist_to_boundary(&a.outline, p) > 0.05
                && dist_to_boundary(&b.outline, p) > 0.05
            {
                return true;
            }
        }
    }
    false
}

fn stairs_overlap(a: &Passage, b: &Passage) -> bool {
    let (a0, a1) = (a.bottom_z.min(a.floor_at(1.0)), a.bottom_z.max(a.floor_at(1.0)));
    let (b0, b1) = (b.bottom_z.min(b.floor_at(1.0)), b.bottom_z.max(b.floor_at(1.0)));
    let z_overlap = a0.max(b0) < a1.min(b1) - 0.2;
    let meet_ab = (a.floor_at(1.0) - b.bottom_z).abs() < 0.35;
    let meet_ba = (b.floor_at(1.0) - a.bottom_z).abs() < 0.35;
    if !z_overlap && !meet_ab && !meet_ba {
        return false;
    }
    let clean_stack = !z_overlap
        && ((meet_ab && a.b.dist(b.a) < 0.25) || (meet_ba && b.b.dist(a.a) < 0.25))
        && (a.b - a.a).dot(b.b - b.a) < 0.0;
    if clean_stack {
        return false;
    }
    let hit = |p: &Passage, q: Vec2| {
        let len = p.length().max(1e-4);
        let u = (p.b - p.a) / len;
        let d = q - p.a;
        let (s, lat) = (d.dot(u), u.cross(d).abs());
        s > 0.08 && s < len - 0.08 && lat < (p.half_width_m - 0.06).max(0.05)
    };
    let n = (a.length() / 0.2).ceil().max(2.0) as usize;
    let ua = (a.b - a.a) / a.length().max(1e-4);
    let na = ua.perp() * (a.half_width_m - 0.08).max(0.0);
    for i in 1..n {
        let c = a.a.lerp(a.b, i as f32 / n as f32);
        if [c, c + na, c - na].into_iter().any(|q| hit(b, q)) {
            return true;
        }
    }
    false
}

fn room_enters_hole(r: &Room, holes: &[Vec<Vec2>]) -> bool {
    for h in holes {
        let (rlo, rhi) = bbox(&r.outline);
        let (hlo, hhi) = bbox(h);
        let (x0, x1) = (rlo.x.max(hlo.x), rhi.x.min(hhi.x));
        let (y0, y1) = (rlo.y.max(hlo.y), rhi.y.min(hhi.y));
        if x1 - x0 < 0.08 || y1 - y0 < 0.08 {
            continue;
        }
        for iy in 1..=4 {
            for ix in 1..=4 {
                let p = Vec2::new(x0 + (x1 - x0) * ix as f32 / 5.0, y0 + (y1 - y0) * iy as f32 / 5.0);
                if point_in_polygon(p, &r.outline) && point_in_polygon(p, h) {
                    return true;
                }
            }
        }
    }
    false
}

fn walls_overlap(a: &InnerWall, b: &InnerWall) -> bool {
    if a.level != b.level {
        return false;
    }
    let (la, lb) = (a.a.dist(a.b), b.a.dist(b.b));
    if la < 0.05 || lb < 0.05 {
        return false;
    }
    let (ua, ub) = ((a.b - a.a) / la, (b.b - b.a) / lb);
    if ua.cross(ub).abs() >= 0.08 {
        return false;
    }
    if (b.a - a.a).cross(ua).abs() >= 0.08 || (b.b - a.a).cross(ua).abs() >= 0.08 {
        return false;
    }
    let (t0, t1) = ((b.a - a.a).dot(ua), (b.b - a.a).dot(ua));
    t0.max(t1).min(la) - t0.min(t1).max(0.0) > 0.25
}

fn wall_hits_stair(w: &InnerWall, st: &Passage) -> bool {
    let wlen = w.a.dist(w.b);
    let slen = st.length();
    if wlen < 0.2 || slen < 0.2 {
        return false;
    }
    let us = (st.b - st.a) / slen;
    let hw = (st.half_width_m - 0.08).max(0.05);
    let steps = (wlen / 0.15).ceil().max(2.0) as usize;
    for i in 1..steps {
        let frac = i as f32 / steps as f32;
        if frac * wlen < 0.08 || (1.0 - frac) * wlen < 0.08 {
            continue;
        }
        let d = w.a.lerp(w.b, frac) - st.a;
        let (s, lat) = (d.dot(us), us.cross(d).abs());
        if s > 0.08 && s < slen - 0.08 && lat < hw {
            return true;
        }
    }
    false
}

fn wall_hits_furniture(w: &InnerWall, f: &Furniture) -> bool {
    if w.level != f.level {
        return false;
    }
    let (hx, hy) = (f.half.x - 0.07, f.half.y - 0.07);
    if hx <= 0.02 || hy <= 0.02 {
        return false;
    }
    let (u, v) = (f.along, f.along.perp());
    let local = |p: Vec2| {
        let d = p - f.centre;
        Vec2::new(d.dot(u), d.dot(v))
    };
    let (a, b) = (local(w.a), local(w.b));
    let d = b - a;
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for (p, dp, h) in [(a.x, d.x, hx), (a.y, d.y, hy)] {
        if dp.abs() < 1e-6 {
            if p.abs() >= h {
                return false;
            }
        } else {
            let (t0, t1) = ((-h - p) / dp, (h - p) / dp);
            lo = lo.max(t0.min(t1));
            hi = hi.min(t0.max(t1));
            if lo >= hi {
                return false;
            }
        }
    }
    true
}

pub fn interiors(m: &MapData, out: &mut Vec<Check>) {
    use RoomKind::*;
    let ground = Ground::build(m);
    let (mut homes, mut complete, mut rooms, mut reached, mut front_ok, mut fronts) = (0, 0, 0, 0, 0, 0);
    let (mut odd_ways, mut cramped, mut habitable, mut equipped, mut blocked, mut inner_doors) = (Vec::new(), 0, 0, 0, 0, 0);
    let (mut bare, mut cut_off, mut lacking): (Vec<String>, Vec<String>, Vec<String>) = (Vec::new(), Vec::new(), Vec::new());
    let (mut sizes, mut baths, mut ensuite, mut through): ([Vec<f32>; 3], usize, usize, usize) = Default::default();
    let (mut all_rooms, mut all_reached, mut base_rooms, mut base_reached, mut attic_rooms, mut attic_reached) = (0, 0, 0, 0, 0, 0);
    let (mut room_ov, mut stair_ov, mut hole_hits, mut dup_doors) = (0usize, 0usize, 0usize, 0usize);
    let (mut wall_ov, mut wall_stair, mut wall_furn) = (0usize, 0usize, 0usize);
    let (mut gar_bays, mut gar_drivable, mut gar_aligned, mut gar_split, mut front_gar_total, mut front_gar_ok) = (0, 0, 0, 0, 0, 0);
    let (mut gar_doors, mut gar_drive_ok, mut multi_total, mut storey_miss) = (0usize, 0usize, 0usize, 0usize);
    let (mut all_cut_off, mut wall_bad, mut storey_bad, mut bad_fronts): (Vec<String>, Vec<String>, Vec<String>, Vec<String>) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let holed: usize = m
        .interiors
        .iter()
        .map(|it| (it, &m.buildings[it.building as usize]))
        .map(|(it, b)| {
            it.passages
                .iter()
                .filter(|p| {
                    matches!(p.kind, PassageKind::Duct | PassageKind::JoistGap)
                        && [p.a, p.b].iter().any(|q| {
                            !point_in_polygon(*q, &b.footprint)
                                || dist_to_boundary(&b.footprint, *q) < OUTER_WALL_M
                                || b.holes.iter().any(|h| point_in_polygon(*q, h) || dist_to_boundary(h, *q) < OUTER_WALL_M)
                        })
                })
                .count()
        })
        .sum();
    check(out, "ducts and joist gaps that run into an outside wall", holed.to_string(), holed == 0, true);

    for it in &m.interiors {
        let bi = it.building as usize;
        let b = &m.buildings[bi];
        for i in 0..it.rooms.len() {
            if room_enters_hole(&it.rooms[i], &b.holes) {
                hole_hits += 1;
            }
            for j in i + 1..it.rooms.len() {
                if rooms_overlap(&it.rooms[i], &it.rooms[j]) {
                    room_ov += 1;
                }
            }
        }
        let stairs: Vec<&Passage> = it.passages.iter().filter(|p| p.kind == PassageKind::Stair).collect();
        for i in 0..stairs.len() {
            for j in i + 1..stairs.len() {
                if stairs_overlap(stairs[i], stairs[j]) {
                    stair_ov += 1;
                }
            }
        }
        for i in 0..it.walls.len() {
            let wa = &it.walls[i];
            for j in i + 1..it.walls.len() {
                if walls_overlap(wa, &it.walls[j]) {
                    wall_ov += 1;
                    if wall_bad.len() < 4 {
                        wall_bad.push(format!("{:?} dup wall at ({:.1},{:.1})", b.kind, wa.a.x, wa.a.y));
                    }
                }
            }
            let fz = it.levels[wa.level as usize].floor_z;
            for st in &stairs {
                if ((st.bottom_z - fz).abs() < 0.35 || (st.floor_at(1.0) - fz).abs() < 0.35) && wall_hits_stair(wa, st) {
                    wall_stair += 1;
                    if wall_bad.len() < 4 {
                        wall_bad.push(format!("{:?} wall-stair at ({:.1},{:.1})", b.kind, wa.a.x, wa.a.y));
                    }
                }
            }
            for f in &it.furniture {
                if wall_hits_furniture(wa, f) {
                    wall_furn += 1;
                    if wall_bad.len() < 4 {
                        wall_bad.push(format!("{:?} wall-{:?} at ({:.1},{:.1})", b.kind, f.kind, f.centre.x, f.centre.y));
                    }
                }
            }
        }
        let ext_gar: Vec<&Passage> = it.passages.iter().filter(|p| p.kind == PassageKind::GarageDoorGap).collect();
        for p in it.passages.iter().filter(|p| matches!(p.kind, PassageKind::DoorGap | PassageKind::OpenDoor)) {
            if ext_gar.iter().any(|g| (g.bottom_z - p.bottom_z).abs() < 0.3 && g.centre().dist(p.centre()) < 0.6) {
                dup_doors += 1;
            }
        }
        for gp in &ext_gar {
            gar_doors += 1;
            let (in_pt, out_pt) = if point_in_polygon(gp.a, &b.footprint) { (gp.a, gp.b) } else { (gp.b, gp.a) };
            let dir = (out_pt - in_pt) / out_pt.dist(in_pt).max(1e-4);
            let probe = out_pt + dir * 0.9;
            let bits = ground.at(probe);
            let on_drive = m.yard_objects.iter().any(|y| {
                y.kind == YardKind::Driveway
                    && (point_in_polygon(probe, &y.outline) || dist_to_boundary(&y.outline, probe) < 0.4)
            }) || crate::streets::on_carriage(m, probe, 0.5);
            if bits & DRIVE != 0 && bits & BUILDING == 0 && on_drive {
                gar_drive_ok += 1;
            }
        }

        let ways = doors(it);
        let next = |i: usize| ways.iter().filter(move |(a, b)| *a == i || *b == i).map(move |(a, b)| if *a == i { *b } else { *a });
        let storey = |r: &Room| it.levels[r.level as usize].kind == LevelKind::Storey;
        let is_home = matches!(b.kind, BuildingKind::House | BuildingKind::Terrace);
        let front = door_of(b, &m.roads).and_then(|d| {
            let nearest = it
                .passages
                .iter()
                .filter(|p| matches!(p.kind, PassageKind::DoorGap | PassageKind::OpenDoor))
                .min_by(|p, q| p.centre().dist(d.at).total_cmp(&q.centre().dist(d.at)))?;
            let inn = if point_in_polygon(nearest.b, &b.footprint) { nearest.b } else { nearest.a };
            room_of(it, nearest.bottom_z, inn)
        });
        let entry_rooms: Vec<usize> = if is_home {
            front.into_iter().collect()
        } else {
            it.passages
                .iter()
                .filter(|p| matches!(p.kind, PassageKind::DoorGap | PassageKind::OpenDoor | PassageKind::GarageDoorGap))
                .filter_map(|p| {
                    let inn = if point_in_polygon(p.b, &b.footprint) { p.b } else { p.a };
                    room_of(it, p.bottom_z, inn)
                })
                .collect()
        };
        let mut seen = vec![false; it.rooms.len()];
        let mut queue = entry_rooms.clone();
        while let Some(i) = queue.pop() {
            if !std::mem::replace(&mut seen[i], true) {
                queue.extend(next(i));
            }
        }
        for (i, r) in it.rooms.iter().enumerate() {
            match it.levels[r.level as usize].kind {
                LevelKind::Storey => {
                    all_rooms += 1;
                    all_reached += seen[i] as usize;
                    if !seen[i] && all_cut_off.len() < 4 {
                        all_cut_off.push(format!("{:?}/{:?} at ({:.0},{:.0})", b.kind, r.kind, r.outline[0].x, r.outline[0].y));
                    }
                }
                LevelKind::Basement => {
                    base_rooms += 1;
                    base_reached += seen[i] as usize;
                    if !seen[i] && all_cut_off.len() < 4 {
                        all_cut_off.push(format!("{:?}/Basement at ({:.0},{:.0})", b.kind, r.outline[0].x, r.outline[0].y));
                    }
                }
                LevelKind::Attic => {
                    attic_rooms += 1;
                    attic_reached += seen[i] as usize;
                    if !seen[i] && all_cut_off.len() < 4 {
                        all_cut_off.push(format!("{:?}/Attic at ({:.0},{:.0})", b.kind, r.outline[0].x, r.outline[0].y));
                    }
                }
                LevelKind::Crawlspace => {}
            }
        }

        for fr in front_of(m, bi) {
            if let Some((g0, g1)) = fr.garage {
                front_gar_total += 1;
                let probe = fr.at((g0 + g1) * 0.5, -(OUTER_WALL_M + 0.5));
                let ok = it.rooms.iter().any(|r| r.kind == GarageBay && point_in_polygon(probe, &r.outline));
                front_gar_ok += ok as usize;
            }
        }
        for (ri, rm) in it.rooms.iter().enumerate().filter(|(_, r)| r.kind == GarageBay) {
            gar_bays += 1;
            let bay_c = centroid(&rm.outline);
            let bay_bits = ground.at(bay_c);
            let bay_ok = bay_bits & DRIVE != 0 && bay_bits & BUILDING == 0;
            let door_match = ext_gar.iter().find(|p| {
                let inn = if point_in_polygon(p.b, &b.footprint) { p.b } else { p.a };
                point_in_polygon(inn, &rm.outline) || dist_to_boundary(&rm.outline, inn) < 0.6
            });
            let throat_ok = door_match.is_some_and(|p| {
                let c = p.centre();
                let bits = ground.at(c);
                bits & DRIVE != 0 && bits & BUILDING == 0
            });
            gar_drivable += (bay_ok && throat_ok) as usize;
            let has_inner = !is_home || next(ri).any(|j| it.rooms[j].kind != GarageBay);
            gar_aligned += (door_match.is_some() && has_inner) as usize;
            if is_home {
                let g_level = rm.level;
                let non_gar: Vec<usize> = it.rooms.iter().enumerate().filter(|(_, r)| r.level == g_level && r.kind != GarageBay).map(|(i, _)| i).collect();
                if let Some(&start) = non_gar.first() {
                    let mut ng_seen = vec![false; it.rooms.len()];
                    let mut q = vec![start];
                    while let Some(cur) = q.pop() {
                        if !std::mem::replace(&mut ng_seen[cur], true) {
                            q.extend(next(cur).filter(|&j| it.rooms[j].level == g_level && it.rooms[j].kind != GarageBay));
                        }
                    }
                    if non_gar.iter().any(|&i| !ng_seen[i]) {
                        gar_split += 1;
                    }
                }
            }
        }

        for p in it.passages.iter().filter(|p| matches!(p.kind, PassageKind::Doorway | PassageKind::InnerDoorGap | PassageKind::DoorGap | PassageKind::OpenDoor)) {
            inner_doors += 1;
            blocked += it.furniture.iter().any(|f| !f.kind.open_under() && (it.levels[f.level as usize].floor_z - p.bottom_z).abs() < 0.3 && crate::interior::door_hits_furniture(p, f)) as usize;
        }
        let (short, long) = extent(&b.footprint);
        let (eave, want, wedge) = crate::interior::storey_budget(b, short, long);
        let g_floor = it.levels.iter().find(|l| l.kind == LevelKind::Storey).map_or(0.8, |l| l.floor_z - b.base_m);
        let max_fit = ((eave - 0.2 - g_floor + 0.25) / 2.35).floor().max(1.0) as usize;
        let expected_storeys = if wedge || short - 2.0 * OUTER_WALL_M < 2.6 || matches!(b.kind, BuildingKind::Shed | BuildingKind::Garage) {
            1
        } else {
            want.min(max_fit)
        };
        if expected_storeys >= 2 {
            multi_total += 1;
            let storey_ids: Vec<usize> = (0..it.levels.len()).filter(|&li| it.levels[li].kind == LevelKind::Storey).collect();
            let all_filled = storey_ids.iter().all(|&li| it.rooms.iter().any(|r| r.level as usize == li));
            if storey_ids.len() < expected_storeys || !all_filled {
                storey_miss += 1;
                if storey_bad.len() < 4 {
                    storey_bad.push(format!("{:?} got {}/{} storeys at ({:.0},{:.0})", b.kind, storey_ids.len(), expected_storeys, b.footprint[0].x, b.footprint[0].y));
                }
            }
        }

        let floor_m2: f32 = it.rooms.iter().filter(|r| storey(r)).map(|r| signed_area(&r.outline).abs()).sum();
        if !is_home || floor_m2 < 45.0 {
            continue;
        }
        homes += 1;
        let has = |k: RoomKind| it.rooms.iter().any(|r| r.kind == k);
        complete += [Kitchen, Living, Bathroom, Bedroom].into_iter().all(has) as usize;
        lacking.extend([Kitchen, Living, Bathroom, Bedroom].into_iter().filter(|k| !has(*k)).map(|k| format!("no {k:?} in {:.0} m2 at ({:.0},{:.0})", floor_m2, b.footprint[0].x, b.footprint[0].y)));
        fronts += 1;
        if let Some(f) = front {
            let ok = matches!(it.rooms[f].kind, Hall | Living) || it.rooms[f].kind == Public && !m.stores_in(bi).is_empty();
            front_ok += ok as usize;
            if !ok {
                bad_fronts.push(format!("{:?} at ({:.0},{:.0})", it.rooms[f].kind, b.footprint[0].x, b.footprint[0].y));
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
                sizes[k].push(signed_area(&r.outline).abs());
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
    }
    let eg = |v: &[String]| if v.is_empty() { String::new() } else { format!("; e.g. {}", v[..v.len().min(4)].join(", ")) };
    check(out, "houses (45 m2+) with a kitchen, living room, bathroom and bedroom", format!("{}{}", pct(complete, homes), eg(&lacking)), complete * 50 >= homes * 49, true);
    check(out, "rooms on the storeys reached from the front door through doors and stairs", format!("{}{}", pct(reached, rooms), eg(&cut_off)), reached == rooms, true);
    check(out, "all buildings: storey rooms reached / basements reached / attics reached", format!("{} / {} / {}{}", pct(all_reached, all_rooms), pct(base_reached, base_rooms), pct(attic_reached, attic_rooms), eg(&all_cut_off)), all_reached == all_rooms && base_reached == base_rooms && attic_reached == attic_rooms, true);
    check(out, "overlapping rooms / overlapping stairs / rooms in courtyard holes / duplicate doors", format!("{room_ov} / {stair_ov} / {hole_hits} / {dup_doors}"), room_ov == 0 && stair_ov == 0 && hole_hits == 0 && dup_doors == 0, true);
    check(out, "wall overlaps / wall-stair hits / wall-furniture hits", format!("{wall_ov} / {wall_stair} / {wall_furn}{}", eg(&wall_bad)), wall_ov == 0 && wall_stair == 0 && wall_furn == 0, true);
    check(out, "garage bays drivable / aligned with doors / exterior doors matching bay / garage doors facing drive / split houses", format!("{} / {} / {} / {} / {gar_split}", pct(gar_drivable, gar_bays), pct(gar_aligned, gar_bays), pct(front_gar_ok, front_gar_total), pct(gar_drive_ok, gar_doors)), gar_drivable == gar_bays && gar_aligned == gar_bays && front_gar_ok == front_gar_total && gar_drive_ok == gar_doors && gar_split == 0, true);
    check(out, "multi-storey buildings preserving expected storeys", format!("{}{}", pct(multi_total - storey_miss, multi_total), eg(&storey_bad)), storey_miss == 0, true);
    check(out, "front doors that open into a hall or living room", format!("{}{}", pct(front_ok, fronts), eg(&bad_fronts)), front_ok * 10 >= fronts * 9, true);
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
