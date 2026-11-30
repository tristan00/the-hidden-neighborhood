use crate::planes;
use crate::scene::{point_in_polygon, Building, BuildingKind, Lot, Scene, Vec2};
use area::geom::centroid;
use crate::unet::Net;
use std::sync::OnceLock;

fn net() -> Option<&'static Net> {
    static M: OnceLock<Option<Net>> = OnceLock::new();
    M.get_or_init(|| {
        if cfg!(test) || crate::models::disabled("lots") {
            return None;
        }
        Net::parse(include_bytes!("../models/lots.w8")).map_err(|e| eprintln!("area_describer: lot model: {e}; not used")).ok()
    })
    .as_ref()
}

pub fn probabilities(net: &Net, n: usize, x: &[u8]) -> Vec<f32> {
    let flip = |v: &[u8]| -> Vec<u8> { v.chunks(n).flat_map(|r| r.iter().rev().copied()).collect() };
    let a = net.run(n, x, planes::norm);
    let b = net.run(n, &flip(x), planes::norm);
    let sig = |v: f32| 1.0 / (1.0 + (-v).exp());
    let mut out: Vec<f32> = Vec::with_capacity(a.len());
    for (ra, rb) in a.chunks(n).zip(b.chunks(n)) {
        out.extend(ra.iter().zip(rb.iter().rev()).map(|(p, q)| 0.5 * (sig(*p) + sig(*q))));
    }
    out
}

pub fn fill_lots(m: &mut Scene, n: usize, x: &[u8]) -> usize {
    let split = shared_lots(m);
    let homes = homes(m);
    if homes.iter().all(|&h| lot_of(m, h).is_some_and(|l| !split[l])) {
        return 0;
    }
    let Some(net) = net() else { return 0 };
    place(m, n, &probabilities(net, n, x), &split)
}

fn home(b: &&Building) -> bool {
    matches!(b.kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Apartments)
}

fn homes(m: &Scene) -> Vec<Vec2> {
    m.buildings.iter().filter(home).map(|b| centroid(&b.footprint)).collect()
}

fn lot_of(m: &Scene, p: Vec2) -> Option<usize> {
    m.lots.iter().position(|l| point_in_polygon(p, &l.outline))
}

fn shared_lots(m: &Scene) -> Vec<bool> {
    let mut held = vec![(0, 0); m.lots.len()];
    for b in m.buildings.iter().filter(home) {
        if let Some(l) = lot_of(m, centroid(&b.footprint)) {
            if b.kind == BuildingKind::Apartments { held[l].1 += 1 } else { held[l].0 += 1 }
        }
    }
    let na = m.region.starts_with("na_");
    m.lots.iter().zip(held).map(|(l, (houses, flats))| !na && l.residential && houses >= 3 && flats == 0).collect()
}

fn place(m: &mut Scene, n: usize, prob: &[f32], split: &[bool]) -> usize {
    let mut zone = vec![1u32; n * n];
    let mut mask = vec![0u8; n * n];
    for (l, lot) in m.lots.iter().enumerate() {
        mask.fill(0);
        planes::fill(n, planes::MPP, &lot.outline, &mut mask, 1);
        let v = if split[l] { l as u32 + 2 } else { 0 };
        for (z, _) in zone.iter_mut().zip(&mask).filter(|(_, k)| **k > 0) {
            *z = v;
        }
    }
    let found = crate::partition::lots(n, prob, m, &zone);
    let mut keep = split.iter().map(|s| !s);
    m.lots.retain(|_| keep.next().unwrap());
    let homes = homes(m);
    let added = found.len();
    m.lots.extend(found.into_iter().map(|outline| {
        let residential = homes.iter().any(|&h| point_in_polygon(h, &outline));
        Lot { outline, storeys: 0.0, year_built: 0, residential, surveyed: false }
    }));
    added
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<Vec2> {
        vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)]
    }

    fn two_lots(n: usize) -> Vec<f32> {
        let k = n * n;
        let mut prob = vec![0.0; 3 * k];
        for i in 0..k {
            let (x, y) = ((i % n) as f32 + 0.5, (i / n) as f32 + 0.5);
            let d = (x - 10.0).min(70.0 - x).min(y - 10.0).min(70.0 - y).min((x - 40.0).abs());
            if (10.0..70.0).contains(&x) && (10.0..70.0).contains(&y) {
                prob[i] = 1.0;
                prob[k + i] = if d < 1.0 { 0.9 } else { 0.0 };
                prob[2 * k + i] = (d / 16.0).min(1.0);
            }
        }
        prob
    }

    fn scene() -> Scene {
        let mut m = Scene { width: 40.0, height: 40.0, region: "na_east".into(), ..Default::default() };
        m.buildings = [8.0, 23.0].iter().map(|&x| Building::new(BuildingKind::House, rect(x, 15.0, x + 8.0, 25.0), 7.0)).collect();
        m
    }

    #[test]
    fn neighbours_share_one_straight_edge() {
        let mut m = scene();
        assert_eq!(place(&mut m, 80, &two_lots(80), &[]), 2);
        assert!(m.lots.iter().all(|l| l.residential && !l.surveyed && l.outline.len() <= 6));
        let on_line = |l: &Lot| l.outline.iter().copied().filter(|p| (p.x - 20.0).abs() < 1.0).collect::<Vec<_>>();
        let (a, b) = (on_line(&m.lots[0]), on_line(&m.lots[1]));
        assert_eq!(a.len(), 2);
        assert!(a.iter().all(|p| b.contains(p)));
        let total: f32 = m.lots.iter().map(|l| crate::scene::signed_area(&l.outline).abs()).sum();
        assert!((total - 900.0).abs() < 40.0, "{total}");
    }

    #[test]
    fn a_source_lot_is_kept_and_never_entered() {
        let mut m = scene();
        let surveyed = Lot { outline: rect(5.0, 5.0, 21.0, 35.0), storeys: 0.0, year_built: 0, residential: true, surveyed: true };
        m.lots.push(surveyed.clone());
        assert_eq!(place(&mut m, 80, &two_lots(80), &[false]), 1);
        assert_eq!(m.lots[0], surveyed);
        assert!(m.lots[1].outline.iter().all(|p| p.x >= 20.4));
    }

    #[test]
    fn a_lot_without_a_building_is_not_made() {
        let mut m = scene();
        m.buildings.pop();
        let prob = two_lots(80);
        assert_eq!(place(&mut m, 80, &prob, &[]), 1);
        assert!(m.lots[0].outline.iter().all(|p| p.x <= 21.0));
    }
}
