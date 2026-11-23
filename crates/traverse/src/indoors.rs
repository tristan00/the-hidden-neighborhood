//! Indoor reachability: which buildings each body gets into, and how far inside (rooms, levels, hidden spaces,
//! food), using the same [`judge`] rules as movement. Planning grade, like [`crate::reach`]: the interior is a
//! graph of rooms and passages; a passage the body does not fit is not in it.
//!
//! * A room joins a passage whose box overlaps it in plan at the room's level, if the body can step or hop from
//!   the floor to the passage's floor there (dropping down is always possible). Shafts (wall cavities, pipe
//!   chases, hatches, roof vents) are climbed: they join the levels they pass only for a body that can climb.
//! * Two rooms of one level join where their outlines meet without a wall between them.
//! * Two passages join where their boxes overlap.
//! * From outside: an entry through the wall is used from reached ground next to its outer end, if its sill is
//!   within a hop; an entry through the roof (soffit gap, roof vent) from a reached roof, by climbing down.

use crate::judge::{judge, Grip, LinkKind};
use crate::reach::{reachable_roofs, GroundReach, Grid};
use crate::traits::Traits;
use crate::world::World3D;
use sim::map::{roof_height, Interior, LevelKind, MapData, Passage, PassageKind, Vec2, GRASS_TOP};
use std::collections::VecDeque;

/// How far from an entry's outer end reached ground may be.
const ENTRY_REACH_M: f32 = 0.8;

/// How far one body gets into one building.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct IndoorReach {
    pub building: usize,
    /// The ways in it used (kind of each entry passage it fits and reaches).
    pub entries: Vec<PassageKind>,
    pub rooms: usize,
    pub rooms_total: usize,
    /// Kinds of level reached (basement, crawlspace, storey, attic), bottom up, no repeats.
    pub levels: Vec<LevelKind>,
    /// Hidden passages (cavities, chases, ducts, registers, joist gaps) reached.
    pub hidden: usize,
    pub stashes: usize,
    pub stashes_total: usize,
}

impl IndoorReach {
    pub fn entered(&self) -> bool {
        !self.entries.is_empty()
    }
}

fn overlap(a0: f32, a1: f32, b0: f32, b1: f32) -> bool {
    a0 <= b1 + 1e-3 && b0 <= a1 + 1e-3
}

/// Points along a passage's centreline (and its two sides), for overlap tests.
fn samples(ps: &Passage) -> Vec<(Vec2, f32)> {
    let n = ((ps.length() / 0.15).ceil() as usize).clamp(2, 60);
    let (dx, dy) = (ps.b.x - ps.a.x, ps.b.y - ps.a.y);
    let l = dx.hypot(dy).max(1e-6);
    let (nx, ny) = (-dy / l * ps.half_width_m * 0.8, dx / l * ps.half_width_m * 0.8);
    let mut v = Vec::new();
    for i in 0..=n {
        let t = i as f32 / n as f32;
        let c = Vec2::new(ps.a.x + dx * t, ps.a.y + dy * t);
        for k in [-1.0, 0.0, 1.0] {
            v.push((Vec2::new(c.x + nx * k, c.y + ny * k), t));
        }
    }
    v
}

/// The interior as a directed graph for one body: nodes are rooms then passages.
fn graph(world: &World3D, t: &Traits, bi: usize, it: &Interior) -> (Vec<Vec<usize>>, Vec<bool>) {
    let map = world.map();
    let b = &map.buildings[bi];
    let nr = it.rooms.len();
    let n = nr + it.passages.len();
    let mut adj = vec![Vec::new(); n];
    let fits: Vec<bool> = it.passages.iter().map(|ps| world.passage_fits(t, ps)).collect();
    let hop = t.hop_up_m();
    let climbs = judge(t, &LinkKind::Climb { grip: Grip::Rough }).allowed();
    let samp: Vec<Vec<(Vec2, f32)>> = it.passages.iter().map(samples).collect();
    // Room <-> passage.
    for (ri, rm) in it.rooms.iter().enumerate() {
        let l = it.levels[rm.level as usize];
        for (pi, ps) in it.passages.iter().enumerate() {
            if !fits[pi] {
                continue;
            }
            let top = ps.bottom_z + ps.rise_m.max(0.0) + ps.headroom_m;
            let bot = ps.bottom_z + ps.rise_m.min(0.0);
            if !overlap(bot, top, l.floor_z, l.ceiling_z) {
                continue;
            }
            let shaft = ps.kind.is_shaft();
            let mut up = false;
            let mut down = false;
            for &(q, tq) in &samp[pi] {
                if !sim::map::point_in_polygon(q, &rm.outline) || !it.on_floor(b, rm.level as usize, q) {
                    continue;
                }
                let f = ps.floor_at(tq);
                if shaft {
                    // The shaft passes this level: climbers get in and out at the level's floor; anyone at its bottom.
                    if climbs || (f - l.floor_z).abs() < 0.3 {
                        up = true;
                        down = true;
                    } else if f < l.floor_z {
                        down = true;
                    }
                } else {
                    if f - l.floor_z <= hop + 1e-3 && f + ps.headroom_m >= l.floor_z {
                        up = true;
                    }
                    if f + ps.headroom_m >= l.floor_z {
                        down = true;
                    }
                }
            }
            if up {
                adj[ri].push(nr + pi);
            }
            if down {
                adj[nr + pi].push(ri);
            }
        }
    }
    // Room <-> room on one level, where they meet with no wall.
    for i in 0..nr {
        for j in 0..nr {
            if i == j || it.rooms[i].level != it.rooms[j].level {
                continue;
            }
            let o = &it.rooms[i].outline;
            let li = it.rooms[i].level as usize;
            let k = o.len();
            let meets = (0..k).any(|e| {
                let (a, c) = (o[e], o[(e + 1) % k]);
                (1..8).any(|s| {
                    let f = s as f32 / 8.0;
                    let q = Vec2::new(a.x + (c.x - a.x) * f, a.y + (c.y - a.y) * f);
                    sim::map::point_in_polygon(q, &it.rooms[j].outline) || sim::map::dist_to_boundary(&it.rooms[j].outline, q) < 0.02
                }) && (1..8).any(|s| {
                    let f = s as f32 / 8.0;
                    let q = Vec2::new(a.x + (c.x - a.x) * f, a.y + (c.y - a.y) * f);
                    (sim::map::point_in_polygon(q, &it.rooms[j].outline) || sim::map::dist_to_boundary(&it.rooms[j].outline, q) < 0.02) && it.on_floor(b, li, q)
                })
            });
            if meets {
                adj[i].push(j);
            }
        }
    }
    // Passage <-> passage.
    for (pi, p) in it.passages.iter().enumerate() {
        if !fits[pi] {
            continue;
        }
        for (qi, q) in it.passages.iter().enumerate() {
            if pi == qi || !fits[qi] {
                continue;
            }
            let joins = samp[pi].iter().any(|&(pt, tp)| {
                let Some(tq) = q.along(pt) else { return false };
                let (fp, fq) = (p.floor_at(tp), q.floor_at(tq));
                overlap(fp, fp + p.headroom_m, fq, fq + q.headroom_m) && (fq - fp <= hop + 1e-3 || (q.kind.is_shaft() && climbs) || fq < fp + 0.05)
            });
            if joins {
                adj[nr + pi].push(nr + qi);
            }
        }
    }
    (adj, fits)
}

/// How far body `t` gets into building `bi`, given the ground and roofs it reaches outside.
pub fn reach_into(world: &World3D, t: &Traits, bi: usize, ground: &GroundReach, roofs: &[bool]) -> IndoorReach {
    let map = world.map();
    let mut r = IndoorReach { building: bi, ..Default::default() };
    let Some(it) = map.interior_of(bi) else { return r };
    r.rooms_total = it.rooms.len();
    r.stashes_total = it.stashes.len();
    let b = &map.buildings[bi];
    let (adj, fits) = graph(world, t, bi, it);
    let nr = it.rooms.len();
    let climbs = judge(t, &LinkKind::Climb { grip: Grip::Rough }).allowed();
    let mut seen = vec![false; adj.len()];
    let mut q = VecDeque::new();
    for (pi, ps) in it.passages.iter().enumerate() {
        if !ps.kind.is_entry() || !fits[pi] {
            continue;
        }
        let through_roof = ps.top_z() >= roof_height(b, ps.centre()) - 0.01 && ps.kind.is_shaft();
        let ok = if through_roof {
            roofs.get(bi).copied().unwrap_or(false) && climbs
        } else {
            ground.near(ps.a, ENTRY_REACH_M) && ps.bottom_z - GRASS_TOP <= t.hop_up_m() + 1e-3
        };
        if ok {
            r.entries.push(ps.kind);
            if !seen[nr + pi] {
                seen[nr + pi] = true;
                q.push_back(nr + pi);
            }
        }
    }
    while let Some(n) = q.pop_front() {
        for &m in &adj[n] {
            if !seen[m] {
                seen[m] = true;
                q.push_back(m);
            }
        }
    }
    let mut levels: Vec<usize> = Vec::new();
    for (ri, rm) in it.rooms.iter().enumerate() {
        if seen[ri] {
            r.rooms += 1;
            if !levels.contains(&(rm.level as usize)) {
                levels.push(rm.level as usize);
            }
        }
    }
    levels.sort_unstable();
    for li in levels {
        let k = it.levels[li].kind;
        if !r.levels.contains(&k) {
            r.levels.push(k);
        }
    }
    r.hidden = it.passages.iter().enumerate().filter(|(pi, ps)| seen[nr + pi] && ps.kind.is_hidden()).count();
    r.stashes = it
        .stashes
        .iter()
        .filter(|s| it.rooms.iter().enumerate().any(|(ri, rm)| seen[ri] && rm.level == s.level && sim::map::point_in_polygon(s.pos, &rm.outline)))
        .count();
    r
}

/// Indoor reach of one body over every building, from the map's spawn.
pub fn indoor_reach(map: &MapData, t: &Traits) -> Vec<IndoorReach> {
    let world = World3D::build(map);
    let grid = Grid::build(&world);
    let ground = GroundReach::flood(&grid, t, map.spawn);
    let roofs = reachable_roofs(&world, t, &ground);
    (0..map.buildings.len()).filter(|&bi| map.interior_of(bi).is_some()).map(|bi| reach_into(&world, t, bi, &ground, &roofs)).collect()
}

/// A roster's indoor reach summed over the map.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct IndoorSummary {
    pub buildings: usize,
    /// Buildings with a way in this body can reach and fit.
    pub entered: usize,
    /// Of those, homes (houses, terraces, apartments).
    pub homes_entered: usize,
    pub homes: usize,
    pub rooms: usize,
    pub stashes: usize,
    pub hidden: usize,
    /// Buildings where it reached the basement or crawlspace, and the attic.
    pub below: usize,
    pub attic: usize,
    /// Entries used, by kind name.
    pub by_entry: Vec<(&'static str, usize)>,
}

pub fn summarise(map: &MapData, reach: &[IndoorReach]) -> IndoorSummary {
    use sim::map::BuildingKind;
    let mut s = IndoorSummary { buildings: reach.len(), ..Default::default() };
    for r in reach {
        let home = matches!(map.buildings[r.building].kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Apartments);
        s.homes += home as usize;
        if !r.entered() {
            continue;
        }
        s.entered += 1;
        s.homes_entered += home as usize;
        s.rooms += r.rooms;
        s.stashes += r.stashes;
        s.hidden += r.hidden;
        s.below += r.levels.iter().any(|l| matches!(l, LevelKind::Basement | LevelKind::Crawlspace)) as usize;
        s.attic += r.levels.contains(&LevelKind::Attic) as usize;
        for e in &r.entries {
            match s.by_entry.iter_mut().find(|(n, _)| *n == e.name()) {
                Some(x) => x.1 += 1,
                None => s.by_entry.push((e.name(), 1)),
            }
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::body::{step_body, Body, Intent};
    use crate::traits::{roster, traits_of, Traits};
    use sim::map::{BuildingKind, LevelKind, Passage, PassageKind};

    /// The test map with interiors, and a house with a slab floor (its ground floor a step up from the ground).
    fn house_map() -> (MapData, usize) {
        for seed in 1..200u64 {
            let mut m = sim::map::test_map();
            mapgen::interior::add_interiors(&mut m, seed);
            m.validate().unwrap();
            let pick = (0..m.buildings.len()).find(|&bi| {
                m.buildings[bi].kind == BuildingKind::House
                    && m.interior_of(bi).is_some_and(|it| it.levels[0].kind == LevelKind::Storey && it.levels.iter().filter(|l| l.kind == LevelKind::Storey).count() >= 2)
            });
            if let Some(bi) = pick {
                return (m, bi);
            }
        }
        panic!("no slab house with two storeys in 200 seeds");
    }

    /// A hole through the middle of the house's longest wall: `w_cm` square, its sill at `sill`.
    fn hole(m: &mut MapData, bi: usize, w_cm: f32, sill: f32) -> (Vec2, Vec2) {
        let poly = m.buildings[bi].footprint.clone();
        let n = poly.len();
        let e = (0..n).max_by(|&i, &j| {
            let l = |k: usize| (poly[(k + 1) % n].x - poly[k].x).hypot(poly[(k + 1) % n].y - poly[k].y);
            l(i).total_cmp(&l(j))
        }).unwrap();
        let (a, b) = (poly[e], poly[(e + 1) % n]);
        let len = (b.x - a.x).hypot(b.y - a.y);
        let u = Vec2::new((b.x - a.x) / len, (b.y - a.y) / len);
        let s = if sim::map::signed_area(&poly) > 0.0 { 1.0 } else { -1.0 };
        let into = Vec2::new(-u.y * s, u.x * s);
        // Between two windows / furniture: the wall's middle, and clear inside it.
        let mid = Vec2::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5);
        let out = Vec2::new(mid.x - into.x * 0.15, mid.y - into.y * 0.15);
        let inn = Vec2::new(mid.x + into.x * 0.4, mid.y + into.y * 0.4);
        let k = m.interiors.iter().position(|it| it.building as usize == bi).unwrap();
        let it = &mut m.interiors[k];
        it.furniture.retain(|f| (f.centre.x - inn.x).hypot(f.centre.y - inn.y) > 2.5);
        it.walls.retain(|w| sim::map::dist_seg(inn, w.a, w.b) > 1.5);
        it.passages.push(Passage {
            kind: PassageKind::PipeHole,
            a: out,
            b: inn,
            half_width_m: w_cm / 200.0,
            bottom_z: sill,
            rise_m: 0.0,
            headroom_m: w_cm / 100.0,
            gap_w_cm: w_cm,
            gap_h_cm: w_cm,
        });
        (Vec2::new(mid.x - into.x * 1.2, mid.y - into.y * 1.2), into)
    }

    fn drive(w: &World3D, t: &Traits, b: &mut Body, dir: Vec2, secs: f32, climb: bool, sneak: bool) {
        let ticks = (secs * 60.0) as usize;
        for k in 0..ticks {
            let intent = Intent { dir, run: false, jump: false, climb: climb && k % 30 == 0, sneak };
            step_body(w, t, b, &intent, 1.0 / 60.0).unwrap();
            assert!(!w.inside_wall(b.pos), "inside a wall at {:?}", b.pos);
        }
    }

    #[test]
    fn a_small_hole_lets_the_rat_into_the_house_and_stops_the_raccoon() {
        let (mut m, bi) = house_map();
        let ground = m.interior_of(bi).unwrap().levels[0].floor_z;
        let (start, into) = hole(&mut m, bi, 4.0, ground);
        let w = World3D::build(&m);
        let inside = |p: Vec2| sim::map::point_in_polygon(p, &m.buildings[bi].footprint);
        let mut rat = Body::new(&w, &traits_of("Tuck"), start).unwrap();
        drive(&w, &traits_of("Tuck"), &mut rat, into, 3.0, false, false);
        assert!(inside(rat.pos.xy()), "the rat is inside: {:?}", rat.pos);
        assert!((rat.pos.z - ground).abs() < 0.05, "on the ground floor: {}", rat.pos.z);
        let mut coon = Body::new(&w, &traits_of("Biscuit"), start).unwrap();
        drive(&w, &traits_of("Biscuit"), &mut coon, into, 3.0, false, false);
        assert!(!inside(coon.pos.xy()), "the raccoon stays out: {:?}", coon.pos);
    }

    #[test]
    fn stairs_take_a_body_to_the_next_floor() {
        let (m, bi) = house_map();
        let it = m.interior_of(bi).unwrap();
        let st = it.passages.iter().find(|p| p.kind == PassageKind::Stair && p.rise_m > 0.0).expect("a stair up");
        let w = World3D::build(&m);
        for name in ["Tuck", "Biscuit", "Ember", "Moss"] {
            let t = traits_of(name);
            let start = Vec2::new(st.a.x + (st.b.x - st.a.x) * 0.02, st.a.y + (st.b.y - st.a.y) * 0.02);
            let mut b = Body::new(&w, &t, start).unwrap();
            assert!((b.pos.z - st.bottom_z).abs() < 0.06, "{name} starts at the stair foot: {}", b.pos.z);
            let len = st.length();
            let dir = Vec2::new((st.b.x - st.a.x) / len, (st.b.y - st.a.y) / len);
            drive(&w, &t, &mut b, dir, len / t.walk_ms + 2.0, false, false);
            assert!((b.pos.z - (st.bottom_z + st.rise_m)).abs() < 0.08, "{name} reached the next floor: z {} want {}", b.pos.z, st.bottom_z + st.rise_m);
        }
    }

    #[test]
    fn a_rat_climbs_inside_the_wall_cavity_and_a_raccoon_cannot_get_in() {
        let (m, bi) = house_map();
        let it = m.interior_of(bi).unwrap();
        let Some(cav) = it.passages.iter().find(|p| p.kind == PassageKind::WallCavity) else {
            // A masonry house: no cavity to test. The generator gives timber houses cavities (checked elsewhere).
            return;
        };
        let w = World3D::build(&m);
        let t = traits_of("Tuck");
        let p = cav.centre();
        let mut rat = Body::new(&w, &t, p).unwrap();
        let floors: Vec<f32> = it.levels.iter().map(|l| l.floor_z).collect();
        let start_z = rat.pos.z;
        drive(&w, &t, &mut rat, Vec2::new(0.0, 0.0), 14.0, true, false);
        assert!(rat.pos.z > start_z + 1.5, "climbed up inside the wall: {} -> {}", start_z, rat.pos.z);
        assert!(floors.iter().any(|f| (rat.pos.z - f).abs() < 0.05), "rests at a floor height: {}", rat.pos.z);
        // And back down when sneaking.
        let high = rat.pos.z;
        drive(&w, &t, &mut rat, Vec2::new(0.0, 0.0), 14.0, true, true);
        assert!(rat.pos.z < high - 1.5, "climbed down: {high} -> {}", rat.pos.z);
        assert!(Body::new(&w, &traits_of("Biscuit"), p).map_or(true, |b| b.pos.z > 3.0 || !w.passage_fits(&traits_of("Biscuit"), cav)), "the raccoon does not fit the cavity");
    }

    #[test]
    fn fence_gaps_are_found_by_size_small_animals_almost_always_a_fat_raccoon_now_and_then() {
        let mut maps: Vec<MapData> = mapgen::usfixtures::US_FIXTURES.iter().filter(|f| f.residential).map(|f| mapgen::usfixtures::build(f, mapgen::fill::DEFAULT_SEED).unwrap().0).collect();
        for name in ["london-hackney", "toronto-annex"] {
            maps.push(mapgen::load_bundled(name).unwrap());
        }
        for m in &maps {
            let w = World3D::build(m);
            let u = |n: &str| crate::reach::fence_use(&w, &traits_of(n));
            let (rat, squirrel, coon) = (u("Tuck"), u("Pip"), u("Biscuit"));
            println!("{}: rat {:?} squirrel {:?} fat raccoon {:?}", m.name, rat, squirrel, coon);
            assert!(rat.through_share() >= 0.6, "{}: the rat gets through most fence runs ({:.2})", m.name, rat.through_share());
            assert!(coon.through_share() <= 0.25, "{}: the fat raccoon only now and then ({:.2})", m.name, coon.through_share());
            assert!(coon.through_share() > 0.0, "{}: but sometimes", m.name);
            assert!(coon.over_only > coon.through, "{}: the raccoon climbs more fences than it squeezes through", m.name);
            assert!(squirrel.through >= coon.through);
        }
    }

    #[test]
    fn a_raccoon_walks_into_the_stores_by_day_and_finds_them_shut_at_night() {
        let f = mapgen::usfixtures::find("us-natick-rt9").unwrap();
        let (mut m, _, _) = mapgen::usfixtures::build(f, mapgen::fill::DEFAULT_SEED).unwrap();
        let t = traits_of("Biscuit");
        let stores = |m: &MapData| {
            let r = indoor_reach(m, &t);
            r.iter().filter(|x| !m.stores_in(x.building).is_empty() && x.entries.contains(&PassageKind::OpenDoor)).count()
        };
        mapgen::brands::apply_hours(&mut m, 2, 13 * 60);
        let day = stores(&m);
        mapgen::brands::apply_hours(&mut m, 2, 3 * 60);
        let night = stores(&m);
        println!("store buildings the fat raccoon walks into: {day} at 1 pm, {night} at 3 am");
        assert!(day >= 2 && night < day, "{day} by day, {night} at night");
    }

    #[test]
    fn indoor_reach_scales_with_body_size_on_the_us_suburbs() {
        let traits: Vec<(String, Traits)> = roster().iter().map(|i| (i.name.clone(), traits_of(&i.name))).collect();
        for f in mapgen::usfixtures::US_FIXTURES.iter().filter(|f| f.residential) {
            let (m, _, _) = mapgen::usfixtures::build(f, mapgen::fill::DEFAULT_SEED).unwrap();
            let mut entered = Vec::new();
            for (name, t) in &traits {
                let s = summarise(&m, &indoor_reach(&m, t));
                println!("{} {name}: {:?}", f.name, s);
                entered.push((name.clone(), s));
            }
            let get = |n: &str| entered.iter().find(|(k, _)| k == n).unwrap().1.clone();
            let (rat, coon) = (get("Tuck"), get("Biscuit"));
            assert!(rat.entered > coon.entered, "{}: the rat gets into more buildings than the fat raccoon ({} vs {})", f.name, rat.entered, coon.entered);
            assert!(rat.entered * 4 >= rat.buildings, "{}: the rat finds a way into at least a quarter of buildings ({}/{})", f.name, rat.entered, rat.buildings);
            assert!(coon.homes_entered * 3 <= coon.homes.max(1), "{}: the fat raccoon gets into few homes ({}/{})", f.name, coon.homes_entered, coon.homes);
            assert!(rat.stashes > 0 && rat.hidden > 0, "{}: the rat reaches food and hidden spaces", f.name);
        }
    }
}
