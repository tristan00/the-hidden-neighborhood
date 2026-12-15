//! Compact neighborhood kingdoms: deterministic density-aware clustering (PAM BUILD + Lloyd
//! k-means) over animal core dens, clipped into exact non-overlapping convex Voronoi wards over
//! the map square, named from intersecting streets, and seated at a central accessible den.
//! Shared by both `game` (at map build time) and `sim` (to normalize lopsided legacy game layers).

use crate::game::{GameLayer, Kingdom};
use crate::schema::{Map, Pt};
use std::collections::BTreeMap;

const M2_PER_HA: f64 = 10_000.0;
const MIN_ANIMALS_FOR_REBALANCE: usize = 12;
const MIN_PER_KINGDOM: usize = 6;
const MIN_VIABLE_KINGDOM: usize = 3;
const MAX_DOMINANT_SHARE: f64 = 0.55;
const SEAT_EDGE_MARGIN_M: f64 = 12.0;

#[inline]
fn d2(a: Pt, b: Pt) -> f64 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    dx * dx + dy * dy
}

/// Sutherland-Hodgman clip of convex polygon `poly` against half-plane `(p - mid) · n <= 0`
fn clip_half_plane(poly: &[Pt], mid: Pt, n: Pt) -> Vec<Pt> {
    if poly.is_empty() {
        return vec![];
    }
    let side = |p: Pt| (p[0] - mid[0]) * n[0] + (p[1] - mid[1]) * n[1];
    let mut out = Vec::with_capacity(poly.len() + 1);
    let len = poly.len();
    for i in 0..len {
        let a = poly[i];
        let b = poly[(i + 1) % len];
        let da = side(a);
        let db = side(b);
        if da <= 0.0 {
            out.push(a);
        }
        if (da <= 0.0) != (db <= 0.0) {
            let denom = da - db;
            if denom.abs() > f64::EPSILON {
                let t = (da / denom).clamp(0.0, 1.0);
                out.push([a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]);
            }
        }
    }
    out
}

/// point-in-polygon ray cast for an open ring
fn point_in_poly(p: Pt, poly: &[Pt]) -> bool {
    let mut inside = false;
    let n = poly.len();
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        if ((a[1] > p[1]) != (b[1] > p[1]))
            && (p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0])
        {
            inside = !inside;
        }
    }
    inside
}

/// whether a loaded game layer's kingdoms are severely lopsided or incomplete and should be
/// re-partitioned into compact den-cluster neighborhoods
pub fn needs_rebalance(layer: &GameLayer) -> bool {
    let n = layer.animals.len();
    if n < MIN_ANIMALS_FOR_REBALANCE || layer.dens.is_empty() {
        return false;
    }
    if layer.kingdoms.len() < 2 {
        return true;
    }
    let max_members = layer.kingdoms.iter().map(|k| k.members).max().unwrap_or(0);
    let dominant = (max_members as f64) / (n as f64) > MAX_DOMINANT_SHARE;
    let missing_seat = layer.kingdoms.iter().any(|k| k.members > 0 && k.seat.is_none());
    let empty_wards = layer.kingdoms.iter().filter(|k| k.members == 0).count();
    let tiny_wards = layer.kingdoms.len() > 2 && layer.kingdoms.iter().any(|k| k.members > 0 && k.members < MIN_VIABLE_KINGDOM);
    dominant || missing_seat || empty_wards > 0 || tiny_wards
}

/// partition `layer.animals` into compact, non-overlapping mixed-species neighborhood kingdoms
/// anchored on their core den clusters, updating `layer.kingdoms` and each animal's `kingdom`
pub fn partition(map: &Map, layer: &mut GameLayer, ha_per_kingdom: f64, rounds: usize) {
    if layer.animals.is_empty() || layer.dens.is_empty() {
        layer.kingdoms.clear();
        return;
    }
    let pts: Vec<Pt> = layer
        .animals
        .iter()
        .filter_map(|a| layer.dens.get(a.core).map(|d| d.p))
        .collect();
    if pts.is_empty() {
        return;
    }
    let ha = (2.0 * map.meta.half_size).powi(2) / M2_PER_HA;
    let mut target = (ha / ha_per_kingdom.max(1.0)).round().max(1.0) as usize;
    if pts.len() >= MIN_ANIMALS_FOR_REBALANCE {
        target = target.min((pts.len() / MIN_PER_KINGDOM).max(2));
    } else {
        target = target.min(pts.len());
    }

    // deduplicate candidate seed positions for deterministic PAM BUILD initialization
    let mut uniq: Vec<Pt> = Vec::new();
    for &p in &pts {
        if !uniq.iter().any(|&q| d2(p, q) < 1e-6) {
            uniq.push(p);
        }
    }
    let k_count = target.min(uniq.len()).max(1);

    // 1st seed: medoid minimizing total squared distance across all animals
    let first = uniq
        .iter()
        .copied()
        .min_by(|a, b| {
            let sa: f64 = pts.iter().map(|p| d2(*p, *a)).sum();
            let sb: f64 = pts.iter().map(|p| d2(*p, *b)).sum();
            sa.total_cmp(&sb)
        })
        .unwrap_or(pts[0]);
    let mut centres: Vec<Pt> = vec![first];

    // subsequent seeds: pick the candidate giving the largest reduction in total squared distance
    // (density-aware: anchors on genuine den clusters rather than lone map-corner outliers)
    while centres.len() < k_count {
        let cur: Vec<f64> = pts
            .iter()
            .map(|p| centres.iter().map(|c| d2(*p, *c)).fold(f64::INFINITY, f64::min))
            .collect();
        let next = uniq
            .iter()
            .copied()
            .max_by(|a, b| {
                let ga: f64 = pts.iter().enumerate().map(|(i, p)| (cur[i] - d2(*p, *a)).max(0.0)).sum();
                let gb: f64 = pts.iter().enumerate().map(|(i, p)| (cur[i] - d2(*p, *b)).max(0.0)).sum();
                ga.total_cmp(&gb)
            })
            .unwrap_or(uniq[0]);
        centres.push(next);
    }

    // Lloyd's k-means refinement over animal core den positions
    for _ in 0..rounds {
        let mut sums = vec![[0.0, 0.0]; centres.len()];
        let mut counts = vec![0usize; centres.len()];
        for &p in &pts {
            let k = nearest_centre(&centres, p);
            sums[k][0] += p[0];
            sums[k][1] += p[1];
            counts[k] += 1;
        }
        let mut moved = false;
        for k in 0..centres.len() {
            if counts[k] > 0 {
                let nc = [sums[k][0] / counts[k] as f64, sums[k][1] / counts[k] as f64];
                if d2(centres[k], nc) > 1e-6 {
                    moved = true;
                }
                centres[k] = nc;
            }
        }
        if !moved {
            break;
        }
    }

    // drop any empty cluster, dissolve tiny outlier wards (< MIN_VIABLE_KINGDOM) into their
    // nearest neighbor on populated maps, and sort deterministically (south->north, west->east)
    let mut active_centres: Vec<Pt> = centres
        .iter()
        .enumerate()
        .filter(|&(k, _)| pts.iter().any(|&p| nearest_centre(&centres, p) == k))
        .map(|(_, &c)| c)
        .collect();
    if active_centres.is_empty() {
        return;
    }
    if pts.len() >= MIN_ANIMALS_FOR_REBALANCE {
        while active_centres.len() > 2 {
            let mut counts = vec![0usize; active_centres.len()];
            for &p in &pts {
                counts[nearest_centre(&active_centres, p)] += 1;
            }
            let smallest = counts
                .iter()
                .enumerate()
                .filter(|&(_, &c)| c < MIN_VIABLE_KINGDOM)
                .min_by_key(|&(i, &c)| (c, i))
                .map(|(i, _)| i);
            let Some(drop_idx) = smallest else { break };
            active_centres.remove(drop_idx);
            // re-center surviving clusters around their merged members
            let mut sums = vec![[0.0, 0.0]; active_centres.len()];
            let mut merged = vec![0usize; active_centres.len()];
            for &p in &pts {
                let k = nearest_centre(&active_centres, p);
                sums[k][0] += p[0];
                sums[k][1] += p[1];
                merged[k] += 1;
            }
            for k in 0..active_centres.len() {
                if merged[k] > 0 {
                    active_centres[k] = [sums[k][0] / merged[k] as f64, sums[k][1] / merged[k] as f64];
                }
            }
        }
    }
    let band = (map.meta.half_size * 0.4).max(1.0);
    active_centres.sort_by(|a, b| {
        let ba = (a[1] / band).round() as i64;
        let bb = (b[1] / band).round() as i64;
        ba.cmp(&bb).then(a[0].total_cmp(&b[0])).then(a[1].total_cmp(&b[1]))
    });

    let h = map.meta.half_size;
    let square = [[-h, -h], [h, -h], [h, h], [-h, h]];
    let mut kingdoms: Vec<Kingdom> = vec![Kingdom::default(); active_centres.len()];
    let mut open_polys: Vec<Vec<Pt>> = Vec::with_capacity(active_centres.len());
    for (i, &c) in active_centres.iter().enumerate() {
        let mut poly = square.to_vec();
        for (j, &o) in active_centres.iter().enumerate() {
            if i == j {
                continue;
            }
            let mid = [(c[0] + o[0]) * 0.5, (c[1] + o[1]) * 0.5];
            let n = [o[0] - c[0], o[1] - c[1]];
            poly = clip_half_plane(&poly, mid, n);
        }
        let mut closed = poly.clone();
        if let Some(&first_pt) = closed.first() {
            closed.push(first_pt);
        }
        kingdoms[i].rings = if closed.len() >= 4 { vec![closed] } else { vec![] };
        open_polys.push(poly);
    }

    // assign animals to their cluster kingdom
    for a in layer.animals.iter_mut() {
        let Some(den) = layer.dens.get(a.core) else {
            a.kingdom = None;
            continue;
        };
        let k = nearest_centre(&active_centres, den.p);
        a.kingdom = Some(k);
        kingdoms[k].members += 1;
        *kingdoms[k].makeup.entry(a.species.clone()).or_default() += 1;
    }

    // name each kingdom from the longest untaken named street inside it (else nearest untaken street)
    let mut taken: Vec<String> = Vec::with_capacity(kingdoms.len());
    for (ki, kg) in kingdoms.iter_mut().enumerate() {
        let poly = &open_polys[ki];
        let c = active_centres[ki];
        let mut inside_len: BTreeMap<&str, f64> = BTreeMap::new();
        let mut nearest_dist: BTreeMap<&str, f64> = BTreeMap::new();
        for st in &map.streets {
            if st.name.is_empty() {
                continue;
            }
            for seg in st.line.windows(2) {
                let mp = [(seg[0][0] + seg[1][0]) * 0.5, (seg[0][1] + seg[1][1]) * 0.5];
                let seg_len = (seg[1][0] - seg[0][0]).hypot(seg[1][1] - seg[0][1]);
                if point_in_poly(mp, poly) {
                    *inside_len.entry(st.name.as_str()).or_default() += seg_len;
                }
                let dist = d2(mp, c);
                let e = nearest_dist.entry(st.name.as_str()).or_insert(f64::INFINITY);
                if dist < *e {
                    *e = dist;
                }
            }
        }
        let mut by_inside: Vec<(&str, f64)> = inside_len.into_iter().collect();
        by_inside.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(b.0)));
        let picked = by_inside
            .into_iter()
            .map(|(n, _)| n)
            .find(|n| !taken.iter().any(|t| t == n))
            .or_else(|| {
                let mut by_near: Vec<(&str, f64)> = nearest_dist.into_iter().collect();
                by_near.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(b.0)));
                by_near.into_iter().map(|(n, _)| n).find(|n| !taken.iter().any(|t| t == n))
            });
        kg.name = picked.map(str::to_string).unwrap_or_else(|| format!("ward {}", ki + 1));
        taken.push(kg.name.clone());

        // pick a central accessible den as the kingdom's gathering seat:
        // prefer dens inset from the map edge, ground-level shelters, and nurseries near center
        let inner_lim = (h - SEAT_EDGE_MARGIN_M).max(0.0);
        let mut cand_dens: Vec<usize> = layer
            .dens
            .iter()
            .enumerate()
            .filter(|(_, dn)| nearest_centre(&active_centres, dn.p) == ki)
            .map(|(di, _)| di)
            .collect();
        cand_dens.sort_by(|&a, &b| {
            let da = &layer.dens[a];
            let db = &layer.dens[b];
            let rank = |dn: &crate::game::Den| -> u8 {
                let edge_pen = if dn.p[0].abs() >= inner_lim || dn.p[1].abs() >= inner_lim { 5 } else { 0 };
                let ground_den = matches!(dn.kind.as_str(), "sett" | "earth" | "under" | "nest" | "burrow" | "bed");
                edge_pen
                    + if dn.kind == "sett" {
                        0
                    } else if ground_den && dn.nursery {
                        1
                    } else if ground_den {
                        2
                    } else if dn.nursery {
                        3
                    } else {
                        4
                    }
            };
            rank(da)
                .cmp(&rank(db))
                .then(d2(da.p, c).total_cmp(&d2(db.p, c)))
                .then(a.cmp(&b))
        });
        kg.seat = cand_dens.first().copied();
    }

    layer.kingdoms = kingdoms;
}

#[inline]
fn nearest_centre(centres: &[Pt], p: Pt) -> usize {
    centres
        .iter()
        .enumerate()
        .min_by(|(ia, a), (ib, b)| d2(p, **a).total_cmp(&d2(p, **b)).then(ia.cmp(ib)))
        .map_or(0, |(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{Animal, Den};
    use crate::schema::{Meta, Street};

    #[test]
    fn partitions_lopsided_dens_into_balanced_non_overlapping_kingdoms() {
        let map = Map {
            meta: Meta { half_size: 200.0, ..Meta::default() },
            streets: vec![
                Street { name: "Oak Lane".into(), line: vec![[-120.0, -100.0], [-80.0, -100.0]], ..Street::default() },
                Street { name: "Elm Road".into(), line: vec![[80.0, 100.0], [120.0, 100.0]], ..Street::default() },
                Street { name: "Birch Way".into(), line: vec![[-120.0, 100.0], [-80.0, 100.0]], ..Street::default() },
            ],
            ..Map::default()
        };
        let mut layer = GameLayer::default();
        let clusters = [[-100.0, -100.0], [100.0, 100.0], [-100.0, 100.0]];
        for (ci, c) in clusters.iter().enumerate() {
            for k in 0..6 {
                let p = [c[0] + (k as f64) * 3.0, c[1] + (k as f64) * 2.0];
                let di = layer.dens.len();
                layer.dens.push(Den { species: "fox".into(), kind: "earth".into(), p, sleeps: 1, ..Den::default() });
                layer.animals.push(Animal { species: "fox".into(), core: di, dens: vec![di], kingdom: Some(0), ..Animal::default() });
            }
            let _ = ci;
        }
        // Start with 1 degenerate mega-kingdom holding all 18 animals
        layer.kingdoms.push(Kingdom { name: "Giant".into(), members: 18, ..Kingdom::default() });
        assert!(needs_rebalance(&layer));

        partition(&map, &mut layer, 5.0, 30);
        assert_eq!(layer.kingdoms.len(), 3);
        assert!(!needs_rebalance(&layer));
        for k in &layer.kingdoms {
            assert_eq!(k.members, 6);
            assert!(k.seat.is_some());
            assert!(!k.rings.is_empty());
        }

        // Adding a lone outlier den must be detected by needs_rebalance and dissolved into its nearest neighbor
        let di = layer.dens.len();
        layer.dens.push(Den { species: "hedgehog".into(), kind: "under".into(), p: [10.0, 0.0], sleeps: 1, ..Den::default() });
        layer.animals.push(Animal { species: "hedgehog".into(), core: di, dens: vec![di], kingdom: Some(3), ..Animal::default() });
        layer.kingdoms.push(Kingdom { name: "Tiny".into(), members: 1, seat: Some(di), ..Kingdom::default() });
        assert!(needs_rebalance(&layer));
        partition(&map, &mut layer, 5.0, 30);
        assert!(layer.kingdoms.iter().all(|k| k.members >= MIN_VIABLE_KINGDOM));
        assert!(!needs_rebalance(&layer));
    }
}
