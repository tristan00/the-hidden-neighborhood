//! Doors: each door opens onto ground one can stand on, each door leads on foot to a street, each
//! garage door opens onto a drive that joins a road. Walks run on the ground grid: never through a
//! building, water or a barrier outside its gates, nor across another built lot's ground (shared
//! drives and walks aside).

use super::grid::{Grid, Walker, BAR, BAR_CAR, BLD, CARR, DRIVE, NONE, SIDEWALK, STREET, THROUGH, WALK, WATER};
use super::scene::{at, pt, Scene};
use super::{Check, Def};
use map::claims::matches;
use map::gx;
use map::schema::Door;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DoorsDef {
    /// the depth (m) in front of a door that must be open ground: its manoeuvring clearance
    pub clearance: f64,
}

pub(crate) fn checks(s: &Scene, d: &Def) -> Vec<Check> {
    let (open, reach) = people(s, d);
    vec![open, reach, garages(s, d)]
}

/// a door stated or seen stands: its flag points at what blocks it
fn observed(door: &Door) -> bool {
    !door.inferred && door.filled_by.is_empty()
}

/// the cells in front of a door out to `depth`, from one cell off its wall
fn front(g: &Grid, door: &Door, depth: f64) -> Vec<usize> {
    let (p, u) = (pt(door.p), gx::norm(pt(door.dir)));
    let n = (depth / g.cell).ceil().max(1.0) as usize;
    let mut out: Vec<usize> = (1..=n).filter_map(|i| g.at(gx::add(p, gx::mul(u, i as f64 * g.cell)))).collect();
    out.dedup();
    out
}

pub(crate) fn at_edge(g: &Grid, k: usize) -> bool {
    let (x, y) = (k % g.n, k / g.n);
    x == 0 || y == 0 || x + 1 == g.n || y + 1 == g.n
}

/// doors one walks through: open ground before them, and a walk from there to a street
fn people(s: &Scene, d: &Def) -> (Check, Check) {
    let (c, dd) = (&d.common, &d.doors);
    let g = &s.grid;
    let mut open = Check::new("doors open onto open ground", format!("hard (inferred doors) / soft (stated or seen): a building, water or barrier within the {} m in front", dd.clearance));
    let mut reach = Check::new("doors lead on foot to a street", "hard (inferred doors) / soft (stated or seen, or reaching only the map's edge): no walk from the door to a street over open ground, own lot, walks and shared drives".into());
    let mut walker = Walker::new(g);
    for (bi, b) in s.map.buildings.iter().enumerate() {
        let own: Vec<u32> = s.lots_of(bi).into_iter().map(|l| l as u32).collect();
        for door in b.doors.iter().filter(|x| !matches(Some(&x.kind), &c.garage_doors)) {
            let cells = front(g, door, dd.clearance);
            if !s.inside(pt(door.p)) || cells.is_empty() {
                continue;
            }
            // the door's own building may reach past its wall where the door sits in a recess
            let outside: Vec<usize> = cells.iter().copied().skip_while(|&k| g.bld[k] == bi as u32).collect();
            let name = format!("{} door of building {} ({}) at {}", door.kind, b.id, b.class, at(pt(door.p)));
            open.tested += 1;
            let blocked = outside.iter().find_map(|&k| {
                if g.has(k, BLD) {
                    Some("a building")
                } else if g.has(k, WATER) {
                    Some("water")
                } else if g.has(k, BAR) {
                    Some("a barrier")
                } else {
                    None
                }
            });
            let blocked = if outside.is_empty() { Some("its own building") } else { blocked };
            let push = |k: &mut Check, txt: String, soft: bool| if soft { k.flagged.push(txt) } else { k.failed.push(txt) };
            if let Some(w) = blocked {
                push(&mut open, format!("{name} opens onto {w}"), observed(door));
                continue;
            }
            reach.tested += 1;
            let start = outside[0];
            let lot0 = g.lot[start];
            let pass = |k: usize| !g.has(k, BLD | WATER | BAR) && (g.lot[k] == NONE || g.lot[k] == lot0 || own.contains(&g.lot[k]) || g.has(k, THROUGH | WALK | STREET));
            match walker.reach(g, start, pass, |k| g.has(k, STREET | SIDEWALK) || at_edge(g, k)) {
                Some(k) if g.has(k, STREET | SIDEWALK) => {}
                Some(_) => push(&mut reach, format!("{name} reaches only the map's edge"), true),
                None => push(&mut reach, format!("{name} leads to no street"), observed(door)),
            }
        }
    }
    (open, reach)
}

/// a garage door opens onto a drive (or straight onto a carriageway), and the drive joins a road
/// without crossing a building or a barrier outside its vehicle gates
fn garages(s: &Scene, d: &Def) -> Check {
    let (c, dd) = (&d.common, &d.doors);
    let g = &s.grid;
    let mut k = Check::new("garage doors open onto a drive that joins a road", format!("hard (inferred doors) / soft (stated or seen, or reaching only the map's edge): no drivable ground within {} m in front, or no drive from it to a carriageway", dd.clearance));
    let mut walker = Walker::new(g);
    for (bi, b) in s.map.buildings.iter().enumerate() {
        for door in b.doors.iter().filter(|x| matches(Some(&x.kind), &c.garage_doors)) {
            if !s.inside(pt(door.p)) {
                continue;
            }
            k.tested += 1;
            let name = format!("garage door of building {} at {}", b.id, at(pt(door.p)));
            let soft = observed(door);
            let cells = front(g, door, dd.clearance);
            let Some(&start) = cells.iter().find(|&&j| g.bld[j] != bi as u32 && g.has(j, DRIVE | CARR)) else {
                let txt = format!("{name} opens onto no drive");
                if soft { k.flagged.push(txt) } else { k.failed.push(txt) }
                continue;
            };
            let pass = |j: usize| g.has(j, DRIVE | CARR) && !g.has(j, BLD | BAR_CAR);
            match walker.reach(g, start, pass, |j| g.has(j, CARR) || at_edge(g, j)) {
                Some(j) if g.has(j, CARR) => {}
                Some(_) => k.flagged.push(format!("{name}: its drive reaches only the map's edge")),
                None => {
                    let txt = format!("{name}: its drive joins no road");
                    if soft { k.flagged.push(txt) } else { k.failed.push(txt) }
                }
            }
        }
    }
    k
}
