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
    if homes.iter().all(|&h| m.lot_of(h).is_some_and(|l| !split[l])) {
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

fn shared_lots(m: &Scene) -> Vec<bool> {
    let mut held = vec![(0, 0); m.lots.len()];
    for b in m.buildings.iter().filter(home) {
        if let Some(l) = m.lot_of(centroid(&b.footprint)) {
            if b.kind == BuildingKind::Apartments { held[l].1 += 1 } else { held[l].0 += 1 }
        }
    }
    m.lots.iter().zip(held).map(|(l, (houses, flats))| l.residential && houses >= 3 && flats == 0).collect()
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
    let owners: Vec<Option<usize>> = found.iter().map(|outline| m.lot_of_where(centroid(outline), |l| split[l])).collect();
    let mut counts = vec![0usize; m.lots.len()];
    for o in owners.iter().flatten() {
        counts[*o] += 1;
    }
    let replaced: Vec<bool> = (0..m.lots.len()).map(|l| split[l] && counts[l] >= 2).collect();
    let meta: Vec<(f32, u16)> = m.lots.iter().map(|l| (l.storeys, l.year_built)).collect();
    let mut keep = replaced.iter().map(|r| !r);
    m.lots.retain(|_| keep.next().unwrap());
    let homes = homes(m);
    let mut added = 0usize;
    for (outline, owner) in found.into_iter().zip(owners) {
        if owner.is_some_and(|l| !replaced[l]) {
            continue;
        }
        let (storeys, year_built) = owner.map_or((0.0, 0), |l| meta[l]);
        let residential = homes.iter().any(|&h| point_in_polygon(h, &outline));
        m.lots.push(Lot { outline, storeys, year_built, residential, surveyed: false });
        added += 1;
    }
    added
}
