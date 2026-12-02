#[cfg(test)]
use crate::authority::{SidewalkClaim, SourceKind};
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

fn median(v: &mut [f32]) -> f32 {
    v.sort_by(f32::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(0.0)
}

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

#[cfg(test)]
fn apply(m: &mut Scene, g: &Ground) {
    let found = measure(m, g);
    let tenth = |v: f32| (v * 10.0).round() / 10.0;
    for (w, s) in m.roads.iter_mut().zip(found) {
        let Some(s) = s else { continue };
        let width = tenth(s.width.clamp(2.5, 40.0).max(w.lanes.map_or(0.0, |n| n as f32 * 2.5)));
        w.set_width(SourceKind::FineModel, width);
        let claim = if s.walk > 0.0 {
            SidewalkClaim::Present { walk_m: Some(tenth(s.walk.min(4.0))), verge_m: Some(tenth(s.verge.min(6.0))), sides: s.sides }
        } else {
            SidewalkClaim::Absent
        };
        w.set_sidewalk(SourceKind::FineModel, claim);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources_of_width_and_sidewalk_are_kept() {
        let n = 160;
        let logits: Vec<f32> = (0..14 * n * n)
            .map(|i| {
                let (c, y) = (i / (n * n), (i % (n * n)) / n);
                let want = match (80 - y as i32).abs() {
                    0..=5 => CARRIAGEWAY,
                    6..=9 => SIDEWALK,
                    _ => GREEN,
                };
                if c == want as usize { 9.0 } else { 0.0 }
            })
            .collect();
        let g = Ground::of(n, &logits);
        let mut m = Scene { width: 80.0, height: 80.0, ..Default::default() };
        let road = Way::new(vec![Vec2::new(5.0, 40.0), Vec2::new(75.0, 40.0)], 9.0);
        m.roads.push(road.clone());
        apply(&mut m, &g);
        let w = &m.roads[0];
        assert!(w.width_claim.is_modelled() && w.walk_claim.is_modelled() && (w.width - 5.5).abs() < 0.6 && (w.walk_m - 2.0).abs() < 0.5, "{w:?}");
        let mut r = road;
        r.set_width(SourceKind::Osm, 9.0);
        r.set_sidewalk(SourceKind::Osm, SidewalkClaim::Absent);
        m.roads[0] = r;
        apply(&mut m, &g);
        let w = &m.roads[0];
        assert!(!w.width_claim.is_modelled() && !w.walk_claim.is_modelled() && w.width == 9.0 && w.walk_m == 0.0);
    }

    #[test]
    fn a_drawn_street_is_measured_back() {
        let n = 160;
        let class: Vec<u8> = (0..n * n)
            .map(|i| {
                let d = (80.0 - (i / n) as f32 - 0.5) * MPP;
                match d {
                    d if d.abs() < 3.0 => CARRIAGEWAY,
                    d if (3.0..5.0).contains(&d) => GREEN,
                    d if (5.0..6.5).contains(&d) => SIDEWALK,
                    _ => 4,
                }
            })
            .collect();
        let mut m = Scene { width: 80.0, height: 80.0, ..Default::default() };
        m.roads.push(Way::new(vec![Vec2::new(5.0, 40.0), Vec2::new(75.0, 40.0)], 5.0));
        let s = section(&m, &m.roads[0], n, &class).unwrap();
        assert!((s.width - 6.0).abs() < 0.3 && (s.verge - 2.0).abs() < 0.3 && (s.walk - 1.5).abs() < 0.3, "{s:?}");
        assert_eq!(s.sides, WalkSides::Left);
    }
}
