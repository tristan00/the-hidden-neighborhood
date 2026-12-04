use crate::ground::{Ground, CARRIAGEWAY, CYCLEWAY, GREEN, PARKING, PAVED, SIDEWALK};
use crate::planes::{self, MPP};
use crate::scene::{dist_to_way, Scene, Vec2, WalkSides, Way};

const UNKNOWN: u8 = 255;
const STEP: f32 = 0.25;
const REACH: f32 = 16.0;
const STATION: f32 = 3.0;
const JUNCTION: f32 = 9.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Side {
    pub edge: f32,
    pub verge: f32,
    pub walk: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub width: f32,
    pub verge: f32,
    pub walk: f32,
    pub sides: WalkSides,
    pub stations: usize,
}

fn profile(n: usize, class: &[u8], c: Vec2, u: Vec2) -> Option<Side> {
    let at = |d: f32| {
        let (x, y) = (c.x + u.x * d, c.y + u.y * d);
        let (q, r) = ((x / MPP).floor(), (n as f32 - y / MPP).floor());
        if q < 0.0 || r < 0.0 || q >= n as f32 || r >= n as f32 { UNKNOWN } else { class[r as usize * n + q as usize] }
    };
    let k = (REACH / STEP) as usize;
    let v: Vec<u8> = (0..k).map(|i| at((i as f32 + 0.5) * STEP)).collect();
    let start = v.iter().position(|&s| s == CARRIAGEWAY).filter(|&i| i as f32 * STEP <= 2.5)?;
    let gap = (0.75 / STEP) as usize;
    let mut i = start;
    let mut last = start;
    while i < k && i - last <= gap {
        if v[i] == CARRIAGEWAY {
            last = i;
        }
        i += 1;
    }
    if i >= k || v[last + 1] == UNKNOWN {
        return None;
    }
    let edge = (last + 1) as f32 * STEP;
    let near: Vec<u8> = v[last + 1..k.min(last + 1 + (8.0 / STEP) as usize)].to_vec();
    let walk_at = near.iter().position(|&s| s == SIDEWALK);
    let blocked = near.iter().position(|&s| !matches!(s, SIDEWALK | GREEN | PARKING | CYCLEWAY | CARRIAGEWAY));
    let (mut verge, mut walk) = (0.0, 0.0);
    if let Some(w) = walk_at.filter(|&w| blocked.is_none_or(|b| w < b)) {
        verge = near[..w].iter().filter(|&&s| s == GREEN).count() as f32 * STEP;
        walk = near[w..].iter().take_while(|&&s| s == SIDEWALK).count() as f32 * STEP;
    }
    Some(Side { edge, verge, walk: if walk >= 0.75 { walk } else { 0.0 } })
}

use crate::util::median;

pub fn section(m: &Scene, road: &Way, n: usize, class: &[u8]) -> Option<Section> {
    let mut sides: [Vec<Side>; 2] = Default::default();
    for seg in road.points.windows(2) {
        let len = (seg[1].x - seg[0].x).hypot(seg[1].y - seg[0].y);
        if len < 1.0 {
            continue;
        }
        let u = Vec2::new((seg[1].x - seg[0].x) / len, (seg[1].y - seg[0].y) / len);
        let mut s = 0.5 * STATION;
        while s < len {
            let c = Vec2::new(seg[0].x + u.x * s, seg[0].y + u.y * s);
            s += STATION;
            if m.roads.iter().any(|o| o != road && dist_to_way(c, o) < JUNCTION) {
                continue;
            }
            for (k, nrm) in [Vec2::new(-u.y, u.x), Vec2::new(u.y, -u.x)].into_iter().enumerate() {
                sides[k].extend(profile(n, class, c, nrm));
            }
        }
    }
    if sides.iter().any(|s| s.len() < 4) {
        return None;
    }
    let mid = |k: usize, f: fn(&Side) -> f32| median(&mut sides[k].iter().map(f).collect::<Vec<_>>());
    let has = |k: usize| sides[k].iter().filter(|s| s.walk > 0.0).count() * 2 >= sides[k].len();
    let walks: Vec<&Side> = (0..2).filter(|&k| has(k)).flat_map(|k| sides[k].iter().filter(|s| s.walk > 0.0)).collect();
    Some(Section {
        width: mid(0, |s| s.edge) + mid(1, |s| s.edge),
        verge: median(&mut walks.iter().map(|s| s.verge).collect::<Vec<_>>()),
        walk: median(&mut walks.iter().map(|s| s.walk).collect::<Vec<_>>()),
        sides: match (has(0), has(1)) {
            (true, false) => WalkSides::Left,
            (false, true) => WalkSides::Right,
            _ => WalkSides::Both,
        },
        stations: sides[0].len().min(sides[1].len()),
    })
}

pub fn measure(m: &Scene, g: &Ground) -> Vec<Option<Section>> {
    let mut class = g.classes();
    let mut lot = vec![0u8; class.len()];
    for l in &m.lots {
        planes::fill(g.n, planes::MPP, &l.outline, &mut lot, 1);
    }
    for (c, _) in class.iter_mut().zip(&lot).filter(|(c, l)| **l > 0 && matches!(**c, SIDEWALK | CYCLEWAY)) {
        *c = PAVED;
    }
    m.roads.iter().map(|w| if w.service { None } else { section(m, w, g.n, &class) }).collect()
}
