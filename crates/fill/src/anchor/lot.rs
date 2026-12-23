use super::{Args, Shape, Site, Sites};
use crate::common::{centroid, inside, line, nearest_street, outer, scan_ring};
use map::gx::{self, P};
use map::schema::{Lot, Map};

pub fn house(m: &Map, l: &Lot) -> Option<usize> {
    let id = l.house?;
    m.buildings.iter().position(|b| b.id == id)
}

fn front(l: &Lot) -> Option<(P, P)> {
    let f = l.frontage.iter().max_by(|a, b| gx::length(&line(a)).total_cmp(&gx::length(&line(b))))?;
    let fl = line(f);
    let (mid, _) = gx::along(&fl, gx::length(&fl) * 0.5);
    let c = centroid(&line(l.rings.first()?));
    Some((mid, gx::norm(gx::sub(mid, c))))
}

pub fn front_of(m: &Map, l: &Lot) -> Option<(P, P)> {
    if let Some(f) = front(l) {
        return Some(f);
    }
    let c = house(m, l).map(|h| centroid(&outer(&m.buildings[h]))).or_else(|| l.rings.first().map(|r| centroid(&line(r))))?;
    let (_, _, q, _) = nearest_street(m, c)?;
    let d = gx::norm(gx::sub(q, c));
    let r = line(l.rings.first()?);
    let (edge_pt, _, _) = gx::line_closest(q, &r);
    Some((edge_pt, d))
}

fn kerb_point(m: &Map, mid: P, dir: P, offset: f64) -> (P, P) {
    let Some((si, _, foot, side)) = nearest_street(m, mid) else {
        return (gx::sub(mid, gx::mul(dir, offset)), dir);
    };
    let st = &m.streets[si];
    let sl = line(&st.line);
    let (_, _, k) = gx::line_closest(mid, &sl);
    let u = gx::norm(gx::sub(sl[k + 1], sl[k]));
    let n0 = gx::perp(u);
    let n = if side == 0 { n0 } else { gx::mul(n0, -1.0) };
    let base_dist = st.half[side] + offset;
    let mut pt = gx::add(foot, gx::mul(n, base_dist));
    let drive_hit = m.surfaces.iter().filter(|s| s.kind == "driveway").find(|s| s.rings.first().is_some_and(|r| {
        let rl = line(r);
        inside(pt, &rl) || gx::line_dist(pt, &rl) < 0.8
    }));
    if let Some(drv) = drive_hit {
        if let Some((ctr, _, hl, hw)) = gx::obb(&gx::poly_of(&drv.rings)) {
            let along_st = gx::dot(gx::sub(ctr, foot), u);
            let span = hl.min(hw) + 1.1;
            let shift_s = along_st + span;
            let shifted_foot = gx::add(foot, gx::mul(u, shift_s));
            pt = gx::add(shifted_foot, gx::mul(n, base_dist));
        }
    }
    (pt, gx::mul(n, -1.0))
}

fn tags(s: Site, m: &Map, l: &Lot) -> Site {
    let class = house(m, l).map(|h| m.buildings[h].class.clone()).unwrap_or_default();
    s.tag("use", l.land_use.clone()).tag("class", class).tag("house", if l.house.is_some() { "yes" } else { "no" })
}

pub fn sites(m: &Map, a: &Args) -> Option<Sites> {
    let mut list = vec![];
    let shape = match a.name {
        "frontage" | "front_yard" => {
            let at_kerb = a.name == "frontage" && a.s("at") == Some("kerb");
            for (i, l) in m.lots.iter().enumerate() {
                let Some((mid, dir)) = front_of(m, l) else { continue };
                let (q, face) = if at_kerb {
                    kerb_point(m, mid, dir, a.offset)
                } else if a.name == "frontage" {
                    (gx::sub(mid, gx::mul(dir, a.offset)), dir)
                } else {
                    let Some(h) = house(m, l) else { continue };
                    let r = outer(&m.buildings[h]);
                    let (w, _, _) = gx::line_closest(mid, &r);
                    (gx::add(gx::lerp(w, mid, 0.5), gx::mul(dir, a.offset)), dir)
                };
                list.push(tags(Site::new(q, face, i, 1.0), m, l));
            }
            Shape::Point
        }
        "driveway" => {
            let min_len = a.f("min_length").unwrap_or(4.8);
            let min_w = a.f("min_width").unwrap_or(2.1);
            for (i, l) in m.lots.iter().enumerate() {
                let Some(hi) = house(m, l) else { continue };
                let Some((mid, fdir)) = front_of(m, l) else { continue };
                let hr = outer(&m.buildings[hi]);
                let hc = centroid(&hr);
                let lot_poly = gx::poly_of(&l.rings);
                let best = m
                    .surfaces
                    .iter()
                    .filter(|s| s.kind == "driveway" && (s.lot == Some(i) || geo::Intersects::intersects(&gx::poly_of(&s.rings), &lot_poly)))
                    .filter_map(|s| {
                        let clipped = gx::inter(&gx::poly_of(&s.rings), &lot_poly);
                        let (ctr, u, hl, hw) = gx::obb(&clipped)?;
                        let (ax, len, wid) = if hl >= hw { (u, hl * 2.0, hw * 2.0) } else { (gx::perp(u), hw * 2.0, hl * 2.0) };
                        (len >= min_len && wid >= min_w).then_some((ctr, ax, len, wid))
                    })
                    .max_by(|x, y| (x.2 * x.3).total_cmp(&(y.2 * y.3)));
                let Some((ctr, ax, len, _)) = best else { continue };
                let toward_street = if gx::dot(ax, fdir) >= 0.0 { ax } else { gx::mul(ax, -1.0) };
                let mut pos = ctr;
                let h_dist = gx::line_dist(pos, &hr);
                if h_dist < 2.6 && len >= 5.8 {
                    pos = gx::add(pos, gx::mul(toward_street, (2.6 - h_dist).min(len * 0.25)));
                }
                if gx::dist(pos, mid) < 2.6 && len >= 5.8 {
                    pos = gx::sub(pos, gx::mul(toward_street, (2.6 - gx::dist(pos, mid)).min(len * 0.25)));
                }
                if gx::dot(gx::sub(pos, hc), fdir) < 0.0 {
                    continue;
                }
                let flip = (((pos.x * 13.7 + pos.y * 29.3).sin().abs() * 100.0) as usize) % 3 == 0;
                let dir = if flip { toward_street } else { gx::mul(toward_street, -1.0) };
                list.push(tags(Site::new(pos, dir, i, 1.0), m, l));
            }
            Shape::Point
        }
        "parking_bay" => {
            let lot_rings: Vec<(Vec<P>, &str)> = m
                .lots
                .iter()
                .filter_map(|l| l.rings.first().map(|r| (line(r), l.land_use.as_str())))
                .collect();
            for (si, s) in m.surfaces.iter().enumerate().filter(|(_, s)| s.kind == "parking_bay") {
                let Some(ring0) = s.rings.first().map(|r| line(r)) else { continue };
                if ring0.len() < 4 {
                    continue;
                }
                let Some((ctr, u, hl, hw)) = gx::obb(&gx::poly_of(&s.rings)) else { continue };
                let (long_ax, short_ax, len, wid) = if hl >= hw {
                    (u, gx::perp(u), hl * 2.0, hw * 2.0)
                } else {
                    (gx::perp(u), u, hw * 2.0, hl * 2.0)
                };
                let use_tag = s
                    .lot
                    .and_then(|li| m.lots.get(li).map(|l| l.land_use.as_str()))
                    .or_else(|| lot_rings.iter().find(|(r, _)| inside(ctr, r)).map(|(_, u)| *u))
                    .unwrap_or("");
                let mut emit_at = |pos: P, ax: P| {
                    if !inside(pos, &ring0) {
                        return;
                    }
                    let flip = (((pos.x * 13.7 + pos.y * 29.3).sin().abs() * 100.0) as usize) % 3 == 0;
                    let dir = if flip { gx::mul(ax, -1.0) } else { ax };
                    list.push(Site::new(pos, dir, si, 1.0).tag("use", use_tag));
                };
                if (3.8..=7.8).contains(&len) && (1.9..=4.2).contains(&wid) {
                    emit_at(ctr, long_ax);
                } else if (4.2..=7.2).contains(&wid) && len >= 4.6 {
                    let pitch = 2.65;
                    let n = (len / pitch).floor() as usize;
                    let start = -0.5 * (n as f64 - 1.0) * pitch;
                    for k in 0..n {
                        emit_at(gx::add(ctr, gx::mul(long_ax, start + k as f64 * pitch)), short_ax);
                    }
                } else if (1.9..=3.8).contains(&wid) && len > 7.8 {
                    let pitch = 5.6;
                    let n = (len / pitch).floor() as usize;
                    let start = -0.5 * (n as f64 - 1.0) * pitch;
                    for k in 0..n {
                        emit_at(gx::add(ctr, gx::mul(long_ax, start + k as f64 * pitch)), long_ax);
                    }
                }
            }
            Shape::Point
        }
        "back_yard" => {
            let step = a.step.max(gx::gd().eps_len);
            let nth = a.f("nth");
            let mut st_idx = gx::SegIndex::new();
            let st_outer: Vec<f64> = m
                .streets
                .iter()
                .enumerate()
                .map(|(si, st)| {
                    if !st.context && st.line.len() >= 2 {
                        st_idx.add_line(&line(&st.line), si);
                    }
                    (st.half[0] + st.verge[0] + st.sidewalk[0]).max(st.half[1] + st.verge[1] + st.sidewalk[1])
                })
                .collect();
            let mut bld_rings: Vec<(Vec<P>, P, P)> = vec![];
            for b in &m.buildings {
                let br = outer(b);
                if br.len() >= 4 {
                    let (lo, hi) = br.iter().fold((br[0], br[0]), |(lo, hi), q| (P { x: lo.x.min(q.x), y: lo.y.min(q.y) }, P { x: hi.x.max(q.x), y: hi.y.max(q.y) }));
                    bld_rings.push((br, lo, hi));
                }
            }
            let mut excl_rings: Vec<(Vec<P>, P, P, f64)> = vec![];
            for w in &m.water {
                for r in &w.rings {
                    let rl = line(r);
                    if rl.len() >= 4 {
                        let (lo, hi) = rl.iter().fold((rl[0], rl[0]), |(lo, hi), q| (P { x: lo.x.min(q.x), y: lo.y.min(q.y) }, P { x: hi.x.max(q.x), y: hi.y.max(q.y) }));
                        excl_rings.push((rl, lo, hi, 0.6));
                    }
                }
            }
            for s in &m.surfaces {
                let pad = match s.kind.as_str() {
                    "pool" | "water" | "hot_tub" => 0.6,
                    "patio" | "deck" | "driveway" | "walk" => 0.2,
                    _ => continue,
                };
                for r in &s.rings {
                    let rl = line(r);
                    if rl.len() >= 4 {
                        let (lo, hi) = rl.iter().fold((rl[0], rl[0]), |(lo, hi), q| (P { x: lo.x.min(q.x), y: lo.y.min(q.y) }, P { x: hi.x.max(q.x), y: hi.y.max(q.y) }));
                        excl_rings.push((rl, lo, hi, pad));
                    }
                }
            }
            let min_edge = if nth.is_some() { a.offset.max(1.5) } else { a.offset };
            for (i, l) in m.lots.iter().enumerate() {
                let has_house = if l.house.is_some() { "yes" } else { "no" };
                if !a.allows("house", has_house) || !a.allows("use", &l.land_use) {
                    continue;
                }
                let h_idx = house(m, l);
                let h_class = h_idx.map(|h| m.buildings[h].class.as_str()).unwrap_or("");
                if !a.allows("class", h_class) {
                    continue;
                }
                let Some(r) = l.rings.first().map(|r| line(r)) else { continue };
                let h_ring = h_idx.map(|h| outer(&m.buildings[h]));
                let behind = match (front_of(m, l), h_ring.as_ref()) {
                    (Some((_, dir)), Some(hr)) => Some((centroid(hr), dir)),
                    _ => None,
                };
                let Some((hc, fdir)) = behind else { continue };
                let dir = gx::mul(fdir, -1.0);
                let mut pts = vec![];
                scan_ring(&r, step, |q| {
                    let back = gx::dot(gx::sub(q, hc), fdir) < -1.0;
                    if !back || (min_edge > 0.0 && gx::line_dist(q, &r) < min_edge) {
                        return;
                    }
                    if bld_rings.iter().any(|(br, lo, hi)| q.x + 0.6 >= lo.x && q.x - 0.6 <= hi.x && q.y + 0.6 >= lo.y && q.y - 0.6 <= hi.y && (inside(q, br) || gx::line_dist(q, br) < 0.6)) {
                        return;
                    }
                    if excl_rings.iter().any(|(er, lo, hi, pad)| q.x + *pad >= lo.x && q.x - *pad <= hi.x && q.y + *pad >= lo.y && q.y - *pad <= hi.y && (inside(q, er) || (*pad > 0.0 && gx::line_dist(q, er) < *pad))) {
                        return;
                    }
                    if st_idx.near(q, 18.0).is_some_and(|(_, dd, si)| dd < st_outer[si] + 3.5) {
                        return;
                    }
                    pts.push(q);
                });
                let mk_site = |q: P| Site::new(q, dir, i, step * step).tag("use", l.land_use.clone()).tag("class", h_class.to_string()).tag("house", has_house);
                match nth {
                    Some(k) if !pts.is_empty() => {
                        pts.sort_by(|x, y| gx::dist(*x, hc).total_cmp(&gx::dist(*y, hc)));
                        let mut spread: Vec<P> = vec![];
                        for q in pts {
                            if spread.iter().all(|p| gx::dist(*p, q) >= 2.5) {
                                spread.push(q);
                            }
                        }
                        let ki = k as i64;
                        let picked = if ki >= 0 {
                            spread.get(ki as usize).copied()
                        } else {
                            spread.len().checked_sub((-ki) as usize).and_then(|idx| spread.get(idx).copied())
                        };
                        if let Some(q) = picked {
                            list.push(mk_site(q));
                        }
                    }
                    Some(_) => {}
                    None => list.extend(pts.into_iter().map(mk_site)),
                }
            }
            if nth.is_some() { Shape::Point } else { Shape::Area }
        }
        "lot_line" => {
            for (i, l) in m.lots.iter().enumerate() {
                let Some(r) = l.rings.first().map(|r| line(r)) else { continue };
                let fr = front_of(m, l);
                for (q, n, _, _) in crate::common::ring_walk(&r, a.step, a.step * 0.5) {
                    let at = gx::sub(q, gx::mul(n, a.offset));
                    let side = match fr {
                        Some((_, dir)) if gx::dot(n, dir) > 0.5 => "front",
                        Some((_, dir)) if gx::dot(n, dir) < -0.5 => "back",
                        _ => "side",
                    };
                    list.push(tags(Site::new(at, gx::mul(n, -1.0), i, a.step), m, l).tag("side", side));
                }
            }
            Shape::Line
        }
        "lot_corner" => {
            for (i, l) in m.lots.iter().enumerate() {
                let Some(r) = l.rings.first().map(|r| line(r)) else { continue };
                let Some((mid, dir)) = front_of(m, l) else { continue };
                let c = centroid(&r);
                let mut back: Vec<P> = r.iter().copied().take(r.len().saturating_sub(1)).collect();
                back.sort_by(|x, y| gx::dot(gx::sub(*x, mid), dir).total_cmp(&gx::dot(gx::sub(*y, mid), dir)));
                for v in back.into_iter().take(2) {
                    let inward = gx::norm(gx::sub(c, v));
                    list.push(tags(Site::new(gx::add(v, gx::mul(inward, a.offset)), inward, i, 1.0), m, l));
                }
            }
            Shape::Point
        }
        _ => return None,
    };
    Some(Sites { shape, list })
}
