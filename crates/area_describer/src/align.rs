use crate::build::{v2, Projection};
use crate::osm::{LatLon, Osm};
use crate::overture::Footprint;
use crate::reconcile::Cover;
use area::Vec2;

const CELL: f32 = 0.5;
const REACH: i32 = 14;

fn ring(g: &[LatLon], proj: &Projection) -> Vec<Vec2> {
    g.iter().map(|&p| v2(proj.project(p))).collect()
}

fn offset(osm: &Osm, reference: &[Footprint], proj: &Projection) -> Option<(f64, f64)> {
    let size = proj.size as f32;
    let mine: Vec<Vec<Vec2>> = osm.ways.iter().filter(|w| w.tags.get("building").is_some_and(|b| b != "no")).map(|w| ring(&w.geom, proj)).collect();
    if mine.len() < 15 || reference.len() < 15 {
        return None;
    }
    let mut target = Cover::new(size, CELL);
    for f in reference {
        target.stamp(&ring(&f.ring, proj), &[], 1);
    }
    let mut cells = Vec::new();
    let grid = Cover::new(size, CELL);
    for m in &mine {
        grid.each(m, &[], |c| cells.push(c));
    }
    let n = (size / CELL).ceil() as usize;
    let cells: Vec<Vec2> = cells.into_iter().step_by(3).map(|c| Vec2::new(((c % n) as f32 + 0.5) * CELL, ((c / n) as f32 + 0.5) * CELL)).collect();
    let score = |dx: i32, dy: i32| cells.iter().filter(|p| target.at(Vec2::new(p.x + dx as f32 * CELL, p.y + dy as f32 * CELL)) > 0).count();
    let still = score(0, 0);
    let (best, dx, dy) = (-REACH..=REACH).flat_map(|dy| (-REACH..=REACH).map(move |dx| (dx, dy))).map(|(dx, dy)| (score(dx, dy), dx, dy)).max_by_key(|s| (s.0, -(s.1 * s.1 + s.2 * s.2)))?;
    let far = dx.abs().max(dy.abs());
    (far >= 2 && far < REACH && best * 25 >= still * 26).then_some((dx as f64 * CELL as f64, dy as f64 * CELL as f64))
}

pub fn to_register(osm: &mut Osm, reference: &[Footprint], proj: &Projection) -> LatLon {
    let Some((dx, dy)) = offset(osm, reference, proj) else { return (0.0, 0.0) };
    eprintln!("area_describer: OpenStreetMap moved {dx:.1},{dy:.1} m onto the registered outlines");
    let (o, p) = (proj.unproject(0.0, 0.0), proj.unproject(dx, dy));
    let d = (p.0 - o.0, p.1 - o.1);
    let move_all = |g: &mut Vec<LatLon>| g.iter_mut().for_each(|p| *p = (p.0 + d.0, p.1 + d.1));
    osm.nodes.iter_mut().for_each(|n| n.pos = (n.pos.0 + d.0, n.pos.1 + d.1));
    osm.ways.iter_mut().for_each(|w| move_all(&mut w.geom));
    osm.relations.iter_mut().flat_map(|r| r.outers.iter_mut().chain(&mut r.inners)).for_each(move_all);
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shifted_map_moves_onto_the_register_and_a_true_one_stays() {
        let proj = Projection::with_size(52.0, 0.0, 200.0);
        let house = |x: f64, y: f64| [(0.0, 0.0), (8.0, 0.0), (8.0, 10.0), (0.0, 10.0), (0.0, 0.0)].map(|d: (f64, f64)| proj.unproject(x + d.0, y + d.1)).to_vec();
        let at = |dx: f64| (0..20).map(|i| house(10.0 + (i % 5) as f64 * 35.0 + dx, 10.0 + (i / 5) as f64 * 40.0)).collect::<Vec<_>>();
        let reference: Vec<Footprint> = at(0.0).into_iter().map(|ring| Footprint { ring, ..Default::default() }).collect();
        let map = |dx: f64| Osm { ways: at(dx).into_iter().enumerate().map(|(i, geom)| crate::osm::OsmWay { id: i as i64, tags: [("building".to_string(), "yes".to_string())].into(), geom }).collect(), ..Default::default() };
        let mut off = map(3.0);
        to_register(&mut off, &reference, &proj);
        assert!((proj.project(off.ways[0].geom[0]).0 - 10.0).abs() <= 0.5);
        assert_eq!(to_register(&mut map(0.0), &reference, &proj), (0.0, 0.0));
    }
}
