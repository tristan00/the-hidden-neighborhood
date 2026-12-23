use map::gx::{self, P};
use observe::world::World;
use super::def::{BarrierPhotos, LotLidar};
use observe::trace::simplify;

pub(super) fn lot_line_fences(w: &World, d: &LotLidar, sw: &map::street::StreetWidths, blds: &geo::MultiPolygon, blocked_area: &geo::MultiPolygon) -> Option<(Vec<(Vec<P>, f64)>, f64, usize)> {
    let r = w.raster(&d.raster)?;
    let (mb, hb) = (r.band(&d.mid_band)?, r.band(&d.height_band)?);
    let vb = if w.lidar_veg_trusted { r.band("mid_veg").or_else(|| r.band(&d.veg_band))? } else { r.band(&d.veg_band)? };
    let pm = r.pixel_m();
    let mut blocked = vec![false; r.w * r.h];
    for m in &[blocked_area.clone(), geo::Buffer::buffer(blds, d.building_gap)] {
        let rings: Vec<Vec<(f64, f64)>> = gx::rings_of(m).iter().map(|ring| ring.iter().map(|q| r.px(P { x: q[0], y: q[1] })).collect()).collect();
        map::scan::scan_fill(&rings, r.w as i64, r.h as i64, |x, y| blocked[y as usize * r.w + x as usize] = true);
    }
    let free = |p: P| {
        let (x, y) = r.px(p);
        x >= 0.0 && y >= 0.0 && (x as usize) < r.w && (y as usize) < r.h && !blocked[y as usize * r.w + x as usize]
    };
    let cov = w.cover.as_ref();
    let window = |p: P, n: P, off: f64| -> (bool, Option<f64>) {
        let k = (d.reach / pm).ceil() as i64;
        let mut seen = false;
        let mut best: Option<f64> = None;
        for j in -k..=k {
            let o = off + j as f64 * pm;
            let q = gx::add(p, gx::mul(n, o));
            if cov.and_then(|cv| cv.at(q)).is_some_and(|c| matches!(c, "tree" | "roof")) {
                continue;
            }
            let (Some(m), Some(v), Some(h)) = (r.at(mb, q), r.at(vb, q), r.at(hb, q)) else { continue };
            if (v as f64) >= d.veg_min {
                continue;
            }
            seen = true;
            if (m as f64) >= d.min_hits && (h as f64) >= d.height[0] && (h as f64) <= d.height[1] && best.is_none_or(|b: f64| (o - off).abs() < (b - off).abs()) {
                best = Some(o);
            }
        }
        (seen, best)
    };
    let usable = |p: P| w.in_bounds(p) && free(p);
    let mut hw_idx = gx::SegIndex::new();
    let mut hw_reach = Vec::new();
    let mut hw_max = 0.0f64;
    for e in &w.net.edges {
        let st = &w.area.streets[e.street];
        if matches!(st.class.as_str(), "motorway" | "trunk" | "link") {
            let r_edge = sw.edge_outer(&st.class, st.lanes, e.hw, e.verge, e.walk) + 6.0;
            hw_idx.add_line(&e.pts, hw_reach.len());
            hw_reach.push(r_edge);
            hw_max = hw_max.max(r_edge);
        }
    }
    let mut done: Vec<(P, P)> = vec![];
    let mut chains: Vec<Vec<(P, P)>> = vec![];
    let eps = gx::gd().eps_len.sqrt();
    for lot in &w.lots {
        if lot.rec.dwelling == Some(false) {
            continue;
        }
        for poly in &lot.poly.0 {
            let mut cur: Vec<(P, P)> = vec![];
            for s in poly.exterior().0.windows(2) {
                let mid = gx::lerp(s[0], s[1], 0.5);
                let on_hw = hw_max > 0.0 && hw_idx.near(mid, hw_max).is_some_and(|(_, dist, id)| dist <= hw_reach[id]);
                if on_hw || done.iter().any(|(a, b)| (gx::dist(*a, s[1]) < eps && gx::dist(*b, s[0]) < eps) || (gx::dist(*a, s[0]) < eps && gx::dist(*b, s[1]) < eps)) {
                    if !cur.is_empty() {
                        chains.push(std::mem::take(&mut cur));
                    }
                    continue;
                }
                done.push((s[0], s[1]));
                let len = gx::dist(s[0], s[1]);
                if len < eps {
                    continue;
                }
                let t = gx::mul(gx::sub(s[1], s[0]), 1.0 / len);
                let n = P { x: -t.y, y: t.x };
                let k = (len / d.sample).ceil().max(1.0) as usize;
                for i in 0..k {
                    cur.push((gx::lerp(s[0], s[1], (i as f64 + 0.5) / k as f64), n));
                }
            }
            if !cur.is_empty() {
                chains.push(cur);
            }
        }
    }
    let (mut bh, mut bn) = (0usize, 0usize);
    for c in &chains {
        for &(p, n) in c {
            if !usable(p) {
                continue;
            }
            for off in [-d.probe, d.probe] {
                let q = gx::add(p, gx::mul(n, off));
                if !usable(q) {
                    continue;
                }
                let (seen, hit) = window(p, n, off);
                if seen {
                    bn += 1;
                    bh += usize::from(hit.is_some());
                }
            }
        }
    }
    if bn == 0 {
        return Some((vec![], 0.0, 0));
    }
    let b = bh as f64 / bn as f64;
    let mut out = vec![];
    for c in &chains {
        let e: Vec<Option<Option<f64>>> = c.iter().map(|&(p, n)| if usable(p) { let (seen, hit) = window(p, n, 0.0); seen.then_some(hit) } else { None }).collect();
        let mut todo = vec![(0usize, e.len())];
        while let Some((lo, hi)) = todo.pop() {
            let (mut best, mut cur, mut start, mut span) = (0.0, 0.0, lo, (lo, lo));
            for i in lo..hi {
                let Some(x) = e[i] else {
                    cur = 0.0;
                    start = i + 1;
                    continue;
                };
                let s = if x.is_some() { 1.0 - b } else { -b };
                if cur <= 0.0 {
                    cur = 0.0;
                    start = i;
                }
                cur += s;
                if cur > best {
                    best = cur;
                    span = (start, i + 1);
                }
            }
            if span.1 <= span.0 {
                continue;
            }
            let seen: Vec<Option<f64>> = e[span.0..span.1].iter().flatten().copied().collect();
            let (n, k) = (seen.len() as f64, seen.iter().filter(|x| x.is_some()).count() as f64);
            let span_len = (span.1 - span.0) as f64;
            let len = span_len * d.sample;
            let z = (k - n * b) / (n * b * (1.0 - b)).sqrt().max(f64::EPSILON);
            if len >= d.min_len && k >= 0.65 * span_len && z >= d.z {
                let mut offs: Vec<f64> = seen.iter().flatten().copied().collect();
                offs.sort_by(|a, b| a.total_cmp(b));
                let off = Some(offs[offs.len() / 2]).filter(|o| (span.0..span.1).all(|i| usable(gx::add(c[i].0, gx::mul(c[i].1, *o))))).unwrap_or(0.0);
                let pts: Vec<P> = (span.0..span.1).map(|i| gx::add(c[i].0, gx::mul(c[i].1, off))).collect();
                let mut hs: Vec<f64> = pts.iter().filter_map(|&p| r.at(hb, p)).map(|h| h as f64).filter(|h| *h >= d.height[0] && *h <= d.height[1]).collect();
                let tree_skip = cov.is_some_and(|cv| {
                    let (mut tot, mut trees) = (0usize, 0usize);
                    for &p in &pts {
                        if let Some(cl) = cv.at(p) {
                            tot += 1;
                            trees += usize::from(cl == "tree");
                        }
                    }
                    tot > 0 && trees * 2 >= tot
                });
                if !tree_skip {
                    hs.sort_by(|a, b| a.total_cmp(b));
                    let h = hs.get(hs.len() / 2).copied().unwrap_or(0.0);
                    out.push((simplify(&pts, d.sample / 2.0), h));
                }
                todo.push((lo, span.0));
                todo.push((span.1, hi));
            }
        }
    }
    Some((out, b, bn))
}

pub(super) fn frontage_from_photos(w: &World, bp: &BarrierPhotos, blocked_area: &geo::MultiPolygon, min_len: f64) -> Vec<(Vec<P>, String, String, Vec<u8>)> {
    let photos = w.evidence.get(&bp.kind);
    if photos.is_empty() {
        return vec![];
    }
    let blocked_boxes = gx::PolyBoxes::of(blocked_area);
    let mut out = vec![];
    let radius = 25.0;
    for lot in &w.lots {
        if lot.rec.dwelling == Some(false) || lot.front.is_empty() {
            continue;
        }
        for &(a, b) in &lot.front {
            let len = gx::dist(a, b);
            if len < min_len {
                continue;
            }
            let mid = gx::lerp(a, b, 0.5);
            if !w.in_bounds(mid) {
                continue;
            }
            let near: Vec<&map::claims::Claim> = photos
                .iter()
                .filter(|c| c.point().is_some_and(|p| gx::dist(p, mid) <= radius))
                .collect();
            if near.len() < 2 {
                continue;
            }
            let mut open_vals = vec![];
            let mut by_cls: std::collections::BTreeMap<&str, (Vec<f64>, Vec<[u8; 3]>)> = std::collections::BTreeMap::new();
            for p in &near {
                if let Some(op) = p.f(&bp.open) {
                    open_vals.push(op);
                }
                for (attr, kind) in &bp.classes {
                    if kind.is_empty() {
                        continue;
                    }
                    if let Some(v) = p.f(attr) {
                        let e = by_cls.entry(kind.as_str()).or_default();
                        e.0.push(v);
                        let col_attr = if bp.wall_forms.iter().any(|wf| wf == kind) {
                            Some(bp.wall_colour.as_str())
                        } else if kind == "fence" {
                            Some(bp.fence_colour.as_str())
                        } else {
                            None
                        };
                        if let Some(ca) = col_attr {
                            if let Some(rgb) = p.attrs.get(ca).and_then(|val| val.as_array()).filter(|arr| arr.len() == 3) {
                                if let (Some(r), Some(g), Some(bl)) = (rgb[0].as_u64(), rgb[1].as_u64(), rgb[2].as_u64()) {
                                    e.1.push([r.min(255) as u8, g.min(255) as u8, bl.min(255) as u8]);
                                }
                            }
                        }
                    }
                }
            }
            if open_vals.is_empty() {
                continue;
            }
            open_vals.sort_by(|x, y| x.total_cmp(y));
            let open_med = open_vals[open_vals.len() / 2];
            if open_med >= bp.share {
                continue;
            }
            let best = by_cls
                .into_iter()
                .filter_map(|(k, (mut vals, cols))| {
                    if vals.is_empty() {
                        return None;
                    }
                    vals.sort_by(|x, y| x.total_cmp(y));
                    let med = vals[vals.len() / 2];
                    (med >= bp.share).then_some((k, med, cols))
                })
                .max_by(|x, y| x.1.total_cmp(&y.1));
            let Some((kind, _, cols)) = best else { continue };
            let colour = if cols.is_empty() {
                vec![]
            } else {
                let mut rs: Vec<u8> = cols.iter().map(|c| c[0]).collect();
                let mut gs: Vec<u8> = cols.iter().map(|c| c[1]).collect();
                let mut bs: Vec<u8> = cols.iter().map(|c| c[2]).collect();
                rs.sort_unstable();
                gs.sort_unstable();
                bs.sort_unstable();
                vec![rs[rs.len() / 2], gs[gs.len() / 2], bs[bs.len() / 2]]
            };
            let n = (len / 0.5).ceil().max(1.0) as usize;
            let mut cur: Vec<P> = vec![];
            for i in 0..=n {
                let pt = gx::lerp(a, b, i as f64 / n as f64);
                if w.in_bounds(pt) && !blocked_boxes.contains_pt(pt) {
                    cur.push(pt);
                } else {
                    if cur.len() >= 2 && gx::length(&cur) >= min_len {
                        out.push((simplify(&cur, 0.25), kind.to_string(), bp.source.clone(), colour.clone()));
                    }
                    cur.clear();
                }
            }
            if cur.len() >= 2 && gx::length(&cur) >= min_len {
                out.push((simplify(&cur, 0.25), kind.to_string(), bp.source.clone(), colour));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::claims::ByKind;
    use map::ledger::Ledger;
    use map::proj::Proj;
    use map::raster::{Band, Raster};
    use observe::world::{LotW, Place};

    #[test]
    fn lot_line_fences_requires_ridge_continuity() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let d: super::super::def::Def = map::defs::load("concepts/barrier").unwrap();
        let sw = map::street::StreetWidths::load().unwrap();
        let (rw, rh) = (40usize, 40usize);
        let mut mid = vec![0.0f32; rw * rh];
        let veg = vec![0.0f32; rw * rh];
        let mut height = vec![0.0f32; rw * rh];
        for y in 12..28 {
            if y % 3 == 0 {
                mid[y * rw + 10] = 2.0;
                height[y * rw + 10] = 1.6;
            }
            mid[y * rw + 30] = 2.0;
            height[y * rw + 30] = 1.6;
        }
        mid[5 * rw + 5] = 2.0;
        let (mx, my) = map::proj::merc(0.0, 0.0);
        let lidar = Raster {
            source: "lidar".into(),
            bands: vec!["mid".into(), "multi".into(), "height".into()],
            w: rw,
            h: rh,
            data: vec![Band::F32(mid), Band::F32(veg), Band::F32(height)],
            merc: [mx - 20.0, my - 20.0, mx + 20.0, my + 20.0],
            proj: Proj::new(0.0, 0.0),
            shift: P { x: 0.0, y: 0.0 },
        };
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 20.0, label: "t".into() }, ByKind::default(), vec![], Ledger::default());
        w.rasters.push(lidar);
        let mut sparse_lot = LotW::new(0, gx::mp(gx::rect_poly(-10.0, -8.0, -2.0, 8.0)), "test", None);
        sparse_lot.rec.dwelling = Some(true);
        let mut solid_lot = LotW::new(1, gx::mp(gx::rect_poly(2.0, -8.0, 10.0, 8.0)), "test", None);
        solid_lot.rec.dwelling = Some(true);
        w.lots = vec![sparse_lot, solid_lot];
        let (fences, _, _) = lot_line_fences(&w, &d.lot_lidar, &sw, &gx::empty(), &gx::empty()).unwrap();
        assert!(fences.iter().any(|(pts, _)| pts.iter().all(|p| p.x > 0.0)), "expected continuous ridge on solid_lot: {fences:?}");
        assert!(!fences.iter().any(|(pts, _)| pts.iter().any(|p| p.x < 0.0)), "sparse 1-in-3 ridge must be rejected: {fences:?}");
    }
}
