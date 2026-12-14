//! Where a point is in the map: the building whose outline holds it, the buildings near it, and
//! the level, room and home at a point and height (the game and the sim ask this of positions).

use crate::game::GameLayer;
use crate::gx;
use crate::schema::{Map, Pt};
use geo::{Contains, Distance, Euclidean, Point};

fn point(p: Pt) -> Point {
    Point::new(p[0], p[1])
}

/// the building whose outline holds `p`
pub fn inside_of(m: &Map, p: Pt) -> Option<usize> {
    m.buildings.iter().position(|b| gx::poly_of(&b.rings).contains(&point(p)))
}

/// buildings whose outline holds `p` or lies within `r` m of it, nearest first
pub fn near_or_inside(m: &Map, p: Pt, r: f64) -> Vec<usize> {
    let q = point(p);
    let mut v: Vec<(f64, usize)> = m
        .buildings
        .iter()
        .enumerate()
        .map(|(i, b)| (Euclidean.distance(&gx::poly_of(&b.rings), &q), i))
        .filter(|(d, _)| *d <= r)
        .collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v.into_iter().map(|(_, i)| i).collect()
}

/// what holds a point at a height: building, level, room and the home of that room's dwelling
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Located {
    pub building: Option<usize>,
    pub level: Option<usize>,
    pub room: Option<usize>,
    pub home: Option<usize>,
}

/// locate `p` at height `z` (m, the map's heights): the level is the one whose floor is at or under
/// `z` and whose ceiling is above it
pub fn locate(m: &Map, game: Option<&GameLayer>, p: Pt, z: f64) -> Located {
    let mut out = Located { building: inside_of(m, p), ..Default::default() };
    let Some(b) = out.building else { return out };
    let Some(it) = m.interiors.iter().find(|it| it.building == b) else { return out };
    out.level = it.levels.iter().position(|l| z >= l.z && z < l.z + l.height);
    let Some(l) = out.level else { return out };
    let lv = &it.levels[l];
    out.room = lv.rooms.iter().position(|r| gx::poly_of(&r.rings).contains(&point(p)));
    let unit = out.room.and_then(|r| lv.rooms[r].unit);
    out.home = match (game, unit) {
        (Some(g), Some(u)) => g.homes.iter().position(|h| h.building == b && h.unit as usize == u),
        _ => None,
    };
    out
}
