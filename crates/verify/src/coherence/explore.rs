//! The explorer: how much of the open ground a walker reaches from the streets, and the pockets it
//! cannot reach (traps a body walks into only through a building, or not at all). With a game
//! layer: each home's door and kerb on reached ground, game things on open ground or in what they
//! come from. A static walk over the ground grid; movement itself (bodies, collisions) is the sim's.

use super::grid::{BAR, BLD, NONE, SIDEWALK, STREET, WALK, WATER};
use super::scene::{at, pt, Scene};
use super::{Check, Def};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ExploreDef {
    /// a pocket of open ground smaller than this (m²) holds no body: a sliver, not a trap
    pub body_area: f64,
}

pub(crate) fn checks(s: &Scene, d: &Def) -> Vec<Check> {
    let g = &s.grid;
    let e = &d.explore;
    let cell_area = g.cell * g.cell;
    let open = |k: usize| !g.has(k, BLD | WATER | BAR);
    let reached = g.flood((0..g.n * g.n).filter(|&k| g.has(k, STREET | SIDEWALK)), open);
    let mut k = Check::new("open ground is reached from the streets", format!("hard: a pocket of open ground of at least {} m² no walk reaches; soft: one reached only through a building, or at the map's edge", e.body_area));
    let unreached: Vec<bool> = (0..g.n * g.n).map(|i| open(i) && !reached[i]).collect();
    let pockets = g.parts(&unreached);
    let n_open = (0..g.n * g.n).filter(|&i| open(i)).count();
    let n_reached = reached.iter().filter(|x| **x).count();
    let (mut slivers, mut traps) = (0, 0);
    let mut sized: Vec<&Vec<usize>> = pockets.iter().filter(|p| p.len() as f64 * cell_area >= e.body_area).collect();
    slivers += pockets.len() - sized.len();
    sized.sort_by_key(|p| std::cmp::Reverse(p.len()));
    for p in sized {
        k.tested += 1;
        let by = p.iter().flat_map(|&i| g.neighbours(i)).find(|&j| g.bld[j] != NONE).map(|j| g.bld[j]);
        let txt = format!("{:.0} m² pocket at {}", p.len() as f64 * cell_area, at(g.centre(p[p.len() / 2])));
        if p.iter().any(|&i| super::doors::at_edge(g, i)) {
            k.flagged.push(format!("{txt}, at the map's edge (may be reached beyond it)"));
            continue;
        }
        match by {
            Some(b) => k.flagged.push(format!("{txt}, entered only through building {}", s.map.buildings[b as usize].id)),
            None => {
                traps += 1;
                k.failed.push(format!("{txt}, no way in"));
            }
        }
    }
    k.info.push(format!("open ground {:.0} m², reached {:.0} m²; {} pockets of at least {} m² ({traps} with no way in), {slivers} slivers", n_open as f64 * cell_area, n_reached as f64 * cell_area, k.tested, e.body_area));
    let mut out = vec![k];
    if let Some(game) = s.game {
        let mut homes = Check::new("game homes open onto reached ground", "hard: a home's door with no reached cell beside it, or its kerb point off street and walk".into());
        for (i, h) in game.homes.iter().enumerate() {
            homes.tested += 1;
            let door = g.at(pt(h.door));
            let near = |c: usize| reached[c] || g.neighbours(c).any(|j| reached[j]);
            if !door.is_some_and(near) {
                homes.failed.push(format!("home {i} (building {}) door at {} is not on reached ground", h.building, at(pt(h.door))));
            }
            if !g.at(pt(h.kerb)).is_some_and(|c| g.has(c, STREET | SIDEWALK | WALK)) {
                homes.failed.push(format!("home {i} (building {}) kerb at {} is off street and walk", h.building, at(pt(h.kerb))));
            }
        }
        let mut things = Check::new("game things stand on open ground or in what they come from", "hard: a thing made in the game layer (no map object it comes from) inside a building, water or a barrier".into());
        for t in &game.things {
            things.tested += 1;
            if t.from.is_empty() && g.at(pt(t.p)).is_some_and(|c| !open(c)) {
                things.failed.push(format!("{} at {} stands inside a building, water or a barrier", t.kind, at(pt(t.p))));
            }
        }
        out.push(homes);
        out.push(things);
    }
    out
}
