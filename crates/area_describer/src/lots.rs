use area::geom::centroid;
use crate::scene::{dist_to_way, door_of, point_in_polygon, BuildingKind, Lot, Scene, Vec2};

fn homes(m: &Scene) -> Vec<usize> {
    (0..m.buildings.len()).filter(|&i| matches!(m.buildings[i].kind, BuildingKind::House | BuildingKind::Terrace)).collect()
}

fn clip_to_map(poly: &[Vec2], w: f32, h: f32) -> Vec<Vec2> {
    let mut out = poly.to_vec();
    let sides: [(fn(Vec2, f32) -> f32, f32); 4] = [(|p, _| p.x, 0.0), (|p, w| w - p.x, 0.0), (|p, _| p.y, 0.0), (|p, h| h - p.y, 0.0)];
    for (k, (f, _)) in sides.iter().enumerate() {
        let lim = if k == 1 { w } else { h };
        let inside = |p: Vec2| f(p, lim) >= 0.0;
        let input = std::mem::take(&mut out);
        for i in 0..input.len() {
            let (a, b) = (input[i], input[(i + 1) % input.len()]);
            let (fa, fb) = (f(a, lim), f(b, lim));
            if inside(a) {
                out.push(a);
            }
            if inside(a) != inside(b) {
                let t = fa / (fa - fb);
                out.push(Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t));
            }
        }
        if out.len() < 3 {
            return Vec::new();
        }
    }
    out
}

pub fn synth_lots(m: &mut Scene) -> usize {
    let na = matches!(m.region.as_str(), "na_east" | "na_west");
    let all = homes(m);
    let lot_of: Vec<Option<usize>> = all.iter().map(|&i| {
        let c = centroid(&m.buildings[i].footprint);
        m.lots.iter().position(|l| point_in_polygon(c, &l.outline))
    }).collect();
    let mut shared = vec![0usize; m.lots.len()];
    for l in lot_of.iter().flatten() {
        shared[*l] += 1;
    }
    let split: Vec<bool> = (0..m.lots.len()).map(|l| !na && shared[l] >= 3 && m.lots[l].residential).collect();
    let hs: Vec<usize> = all.iter().zip(&lot_of).filter(|(_, l)| l.is_none_or(|l| split[l])).map(|(&i, _)| i).collect();
    let within: Vec<Option<Vec<Vec2>>> = all.iter().zip(&lot_of).filter(|(_, l)| l.is_none_or(|l| split[l])).map(|(_, l)| l.map(|l| m.lots[l].outline.clone())).collect();
    if hs.is_empty() {
        return 0;
    }
    let blocked_by = |m: &Scene, p: Vec2, own: &[usize]| -> Option<usize> {
        m.buildings
            .iter()
            .enumerate()
            .find(|(k, b)| !own.contains(k) && !matches!(b.kind, BuildingKind::Garage | BuildingKind::Shed) && point_in_polygon(p, &b.footprint))
            .map(|(k, _)| k)
    };
    let mut lots = Vec::new();
    for (hi, &i) in hs.iter().enumerate() {
        let b = &m.buildings[i];
        let inside = |p: Vec2| match &within[hi] {
            Some(o) => point_in_polygon(p, o),
            None => !m.lots.iter().chain(&lots).any(|l| point_in_polygon(p, &l.outline)),
        };
        if lots.iter().any(|l: &Lot| point_in_polygon(centroid(&b.footprint), &l.outline)) {
            continue;
        }
        let Some(d) = door_of(b, &m.roads) else { continue };
        let mut own = vec![i];
        for (k, o) in m.buildings.iter().enumerate() {
            if o.kind == BuildingKind::Other && crate::build::shares_wall(&o.footprint, &b.footprint, 4) {
                own.push(k);
            }
        }
        let (u, n) = (d.along, d.out);
        let st = |p: Vec2| ((p.x - d.at.x) * u.x + (p.y - d.at.y) * u.y, (p.x - d.at.x) * n.x + (p.y - d.at.y) * n.y);
        let pts: Vec<Vec2> = own.iter().flat_map(|&k| m.buildings[k].footprint.iter().copied()).collect();
        let (mut s0, mut s1, mut t0, mut t1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
        for p in &pts {
            let (s, t) = st(*p);
            s0 = s0.min(s);
            s1 = s1.max(s);
            t0 = t0.min(t);
            t1 = t1.max(t);
        }
        let at = |s: f32, t: f32| Vec2::new(d.at.x + u.x * s + n.x * t, d.at.y + u.y * s + n.y * t);
        let on_way = |p: Vec2, pad: f32| m.roads.iter().chain(&m.alleys).any(|w| dist_to_way(p, w) <= w.width * 0.5 + w.verge_m + w.walk_m + pad);
        let mut front = t1 + 3.0;
        let mut t = t1 + 0.3;
        while t < t1 + 12.0 {
            let p = at((s0 + s1) * 0.5, t);
            if on_way(p, 0.0) || !inside(p) {
                front = t - 0.2;
                break;
            }
            t += 0.4;
        }
        let mut back: f32 = 30.0;
        for s in [s0 + 0.6, (s0 + s1) * 0.5, s1 - 0.6] {
            let mut dd = 0.4;
            let mut reach: f32 = 30.0;
            while dd < 60.0 {
                let p = at(s, t0 - dd);
                if !(p.x > 0.0 && p.y > 0.0 && p.x < m.width && p.y < m.height) || !inside(p) {
                    reach = dd;
                    break;
                }
                if on_way(p, 0.0) {
                    reach = dd - 0.2;
                    break;
                }
                if let Some(k) = blocked_by(m, p, &own) {
                    let home = matches!(m.buildings[k].kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Other);
                    reach = if home { dd * 0.5 } else { dd - 0.3 };
                    break;
                }
                dd += 0.5;
            }
            back = back.min(reach);
        }
        let side = |dir: f32, from: f32| -> f32 {
            let mut best: f32 = 2.5;
            for t in [t0 + 0.5, (t0 + t1) * 0.5, t1 - 0.5] {
                let mut dd = 0.2;
                while dd < 8.0 {
                    let p = at(from + dir * dd, t);
                    if !inside(p) {
                        best = best.min(dd);
                        break;
                    }
                    if blocked_by(m, p, &own).is_some() {
                        best = best.min(dd * 0.5);
                        break;
                    }
                    dd += 0.3;
                }
            }
            best
        };
        let (l, r) = (side(-1.0, s0), side(1.0, s1));
        let poly = [at(s0 - l, front), at(s1 + r, front), at(s1 + r, t0 - back), at(s0 - l, t0 - back)];
        let poly: Vec<Vec2> = clip_to_map(&poly.iter().map(|p| Vec2::new(p.x - 0.01, p.y - 0.01)).collect::<Vec<_>>(), m.width - 0.02, m.height - 0.02)
            .into_iter()
            .map(|p| Vec2::new(p.x + 0.01, p.y + 0.01))
            .collect();
        if poly.len() >= 3 && crate::scene::signed_area(&poly).abs() > 20.0 {
            lots.push(Lot { outline: poly, storeys: 0.0, year_built: 0, residential: true, surveyed: false });
        }
    }
    let n = lots.len();
    let mut keep: Vec<Lot> = m.lots.iter().enumerate().filter(|(l, _)| !split[*l]).map(|(_, l)| l.clone()).collect();
    keep.extend(lots);
    m.lots = keep;
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{Building, Way};

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<Vec2> {
        vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)]
    }

    #[test]
    fn a_rule_lot_stops_at_a_source_lot() {
        let mut m = Scene { width: 100.0, height: 100.0, region: "na_east".into(), ..Default::default() };
        m.roads.push(Way::new(vec![Vec2::new(0.0, 10.0), Vec2::new(100.0, 10.0)], 8.0));
        m.buildings = vec![Building::new(BuildingKind::House, rect(30.0, 20.0, 40.0, 30.0), 7.0), Building::new(BuildingKind::House, rect(44.0, 20.0, 54.0, 30.0), 7.0)];
        let surveyed = Lot { outline: rect(42.0, 16.0, 60.0, 50.0), storeys: 0.0, year_built: 0, residential: true, surveyed: true };
        m.lots.push(surveyed.clone());
        assert_eq!(synth_lots(&mut m), 1);
        assert_eq!(m.lots[0], surveyed);
        assert!(m.lots[1].outline.iter().all(|p| p.x <= 42.3), "{:?}", m.lots[1].outline);
    }
}
