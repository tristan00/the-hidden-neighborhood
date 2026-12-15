//! Interiors against their shell: the storeys the outside shows, a garage where the outside has a
//! garage door, every outside door leading into a room, rooms inside the walls and under the roof,
//! every upper level reached by a stair. Interiors come from the fill stage; until it runs the map
//! has none and these test nothing.

use super::scene::{at, pt, Scene};
use super::{Check, Def};
use map::claims::matches;
use map::gx;
use map::layers::Level;
use geo::{Area, BooleanOps, Distance, Euclidean};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct InteriorsDef {
    /// level kinds that are storeys above ground, and those below it
    pub storeys: String,
    pub below: String,
    /// room kinds that are a garage, and opening kinds that are a garage door
    pub garage_rooms: String,
    pub garage_openings: String,
}

pub(crate) fn checks(s: &Scene, d: &Def) -> Vec<Check> {
    let i = &d.interiors;
    let mut storeys = Check::new("interiors have the shell's storeys", format!("hard: {} levels unlike the stated storeys, or {} levels unlike the stated storeys below ground", i.storeys, i.below));
    let mut garage = Check::new("interiors have a garage where the shell does", "hard: a garage door outside and no garage room inside, or the reverse".into());
    let mut entry = Check::new("outside doors lead into a room", format!("hard: an outside door more than {} m from every room of the ground storey", d.common.touch));
    let mut shell = Check::new("rooms inside the walls and under the roof", format!("hard: a room more than {} m² outside the footprint, or a floor above the ridge", d.common.overlap_area));
    let mut stairs = Check::new("upper levels are reached by a stair", "hard: a level above the lowest with rooms and no stair climbing to it".into());
    for it in &s.map.interiors {
        let Some(b) = s.map.buildings.get(it.building) else {
            shell.tested += 1;
            shell.failed.push(format!("interior of building {} that the map does not hold", it.building));
            continue;
        };
        let name = format!("building {} ({})", b.id, b.class);
        let n_storeys = it.levels.iter().filter(|l| matches(Some(&l.kind), &i.storeys)).count();
        let n_below = it.levels.iter().filter(|l| matches(Some(&l.kind), &i.below)).count();
        if b.levels > 0.0 {
            storeys.tested += 1;
            if n_storeys as f64 != b.levels.round() {
                storeys.failed.push(format!("{name}: {n_storeys} storeys inside, {} outside", b.levels));
            }
        }
        if let Some(u) = b.levels_underground {
            storeys.tested += 1;
            if n_below as f64 != u.round() {
                storeys.failed.push(format!("{name}: {n_below} levels below ground inside, {u} stated"));
            }
        }
        garage.tested += 1;
        let out_garage = b.doors.iter().any(|x| matches(Some(&x.kind), &d.common.garage_doors)) || b.openings.iter().any(|o| matches(Some(&o.kind), &i.garage_openings));
        let in_garage = it.levels.iter().flat_map(|l| &l.rooms).any(|r| matches(Some(&r.kind), &i.garage_rooms));
        if out_garage != in_garage {
            garage.failed.push(format!("{name}: garage door outside {out_garage}, garage room inside {in_garage}"));
        }
        // the ground storey: the storey whose floor is nearest the ground
        let ground = it.levels.iter().filter(|l| matches(Some(&l.kind), &i.storeys)).min_by(|a, b| a.z.abs().total_cmp(&b.z.abs()));
        for door in &b.doors {
            entry.tested += 1;
            let ok = ground.is_some_and(|l| l.rooms.iter().any(|r| Euclidean.distance(&geo::Point(pt(door.p)), &gx::poly_of(&r.rings)) <= d.common.touch));
            if !ok {
                entry.failed.push(format!("{name}: {} door at {} leads into no room", door.kind, at(pt(door.p))));
            }
        }
        let foot = gx::poly_of(&b.rings);
        for (li, l) in it.levels.iter().enumerate() {
            shell.tested += 1;
            if l.z > b.ridge - b.base {
                shell.failed.push(format!("{name}: level {li} floor at {:.1} m above the ridge {:.1} m", l.z, b.ridge - b.base));
            }
            for r in &l.rooms {
                let out = gx::poly_of(&r.rings).difference(&foot).unsigned_area();
                if out > d.common.overlap_area {
                    shell.failed.push(format!("{name}: level {li} {} room {:.1} m² outside the walls", r.kind, out));
                }
            }
        }
        let mut order: Vec<(usize, &Level)> = it.levels.iter().enumerate().collect();
        order.sort_by(|a, b| a.1.z.total_cmp(&b.1.z));
        // a crawlspace is an unentered void below the ground storey; stairs start from the lowest
        // entered level (basement if present, else ground storey)
        for (li, l) in order.iter().filter(|(_, l)| l.kind != "crawlspace" && !l.rooms.is_empty()).skip(1) {
            stairs.tested += 1;
            if !it.levels.iter().flat_map(|x| &x.stairs).any(|st| st.to_level == *li) {
                stairs.failed.push(format!("{name}: level {li} ({}) has no stair to it", l.kind));
            }
        }
    }
    vec![storeys, garage, entry, shell, stairs]
}
