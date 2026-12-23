use super::Def;
use map::claims::matches;
use map::gx::{self, P};
use map::area::ObservedBridge;
use observe::world::World;
use geo::{BooleanOps, Contains};

fn lidar_deck(w: &World, d: &Def, pts: &[P], hw: f64) -> Option<Vec<f64>> {
    let r = w.raster(&d.deck.raster)?;
    let b = r.band(&d.deck.band)?;
    let half = w.place.half;
    let in_bounds = |q: P| half <= 0.0 || (q.x.abs() <= half && q.y.abs() <= half);
    let total = gx::length(pts);
    let n = (total / d.deck.step).ceil().max(1.0) as usize;
    let mut z: Vec<Option<f64>> = vec![];
    for k in 0..=n {
        let (p, t) = gx::along(pts, total * k as f64 / n as f64);
        if !in_bounds(p) {
            z.push(None);
            continue;
        }
        let nn = gx::perp(t);
        let mut v: Vec<f64> = (0..d.deck.across)
            .filter_map(|i| {
                let o = hw * 0.5 * (2.0 * i as f64 / (d.deck.across - 1).max(1) as f64 - 1.0);
                let q = gx::add(p, gx::mul(nn, o));
                in_bounds(q).then(|| r.at(b, q).map(|x| x as f64)).flatten()
            })
            .collect();
        v.sort_by(|a, b| a.total_cmp(b));
        z.push(v.get(v.len() / 2).copied());
    }
    if (z.iter().flatten().count() as f64) < d.deck.min_share * z.len() as f64 {
        return None;
    }
    let win = ((d.deck.window / d.deck.step / 2.0).ceil() as usize).min(z.len() / 5);
    let mut smoothed: Vec<Option<f64>> = (0..z.len())
        .map(|i| {
            if (i == 0 || i + 1 == z.len()) && z[i].is_some() {
                return z[i].map(|x| x.max(0.0));
            }
            let mut v: Vec<f64> = z[i.saturating_sub(win)..(i + win + 1).min(z.len())].iter().flatten().copied().collect();
            v.sort_by(|a, b| a.total_cmp(b));
            v.get(v.len() / 2).copied().map(|x| x.max(0.0))
        })
        .collect();
    let valid: Vec<usize> = smoothed.iter().enumerate().filter_map(|(i, v)| v.map(|_| i)).collect();
    let first_v = *valid.first()?;
    let last_v = *valid.last()?;
    for i in 0..first_v {
        smoothed[i] = smoothed[first_v];
    }
    for i in (last_v + 1)..smoothed.len() {
        smoothed[i] = smoothed[last_v];
    }
    for w_idx in valid.windows(2) {
        let (a, c) = (w_idx[0], w_idx[1]);
        if c > a + 1 {
            let (za, zc) = (smoothed[a].unwrap(), smoothed[c].unwrap());
            for i in (a + 1)..c {
                let t = (i - a) as f64 / (c - a) as f64;
                smoothed[i] = Some(za + (zc - za) * t);
            }
        }
    }
    Some(smoothed.into_iter().map(|v| v.unwrap_or(0.0)).collect())
}

fn stations(pts: &[P], step: f64) -> Vec<[f64; 2]> {
    let total = gx::length(pts);
    let n = (total / step).ceil().max(1.0) as usize;
    (0..=n).map(|k| gx::round_pt(gx::along(pts, total * k as f64 / n as f64).0)).collect()
}

pub fn run(w: &mut World, d: &Def) {
    let outlines: Vec<geo::MultiPolygon> = w.facts.get(&d.bridge_area).iter().filter_map(|c| c.area().cloned()).collect();
    let mut by_outline = 0;
    for ei in 0..w.net.edges.len() {
        let e = &w.net.edges[ei];
        if e.bridge || outlines.is_empty() {
            continue;
        }
        let total = gx::length(&e.pts);
        let n = (total / d.deck.step).ceil().max(1.0) as usize;
        let inside = (0..=n).filter(|k| outlines.iter().any(|o| o.contains(&geo::Point(gx::along(&e.pts, total * *k as f64 / n as f64).0)))).count();
        if inside as f64 > d.outline_share * (n + 1) as f64 {
            w.net.edges[ei].bridge = true;
            let s = w.net.edges[ei].street;
            w.area.streets[s].bridge = true;
            by_outline += 1;
        }
    }
    w.ledger.observe("street edges on a bridge by a mapped bridge outline (no bridge tag)", by_outline);
    let mut raw: Vec<(String, Vec<P>, f64, f64)> = vec![];
    let clip_line = |l: Vec<P>| -> Vec<Vec<P>> {
        if l.len() < 2 {
            return vec![];
        }
        let mls = geo::MultiLineString::new(vec![geo::LineString::new(l)]);
        w.bounds.clip(&mls, false).0.into_iter().map(|ls| ls.0).filter(|pts| pts.len() >= 2 && gx::length(pts) > gx::gd().eps_len).collect()
    };
    for e in w.net.edges.iter().filter(|e| e.bridge) {
        let hw = e.outer(0).max(e.outer(1)).max(d.rail_half_width);
        let layer = w.area.streets[e.street].attrs.get("layer").and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(d.deck.default_layer);
        for piece in clip_line(e.pts.clone()) {
            raw.push(("road".into(), piece, hw, layer));
        }
    }
    for c in w.facts.get(&d.rail_kind) {
        if let (Some(l), Some(b)) = (c.line(), c.s("bridge")) {
            if !matches(Some(b), &d.not_bridge) {
                let layer = c.f("layer").unwrap_or(d.deck.default_layer);
                for piece in clip_line(l.clone()) {
                    raw.push(("rail".into(), piece, d.rail_half_width, layer));
                }
            }
        }
    }
    let ways = merge_collinear_bridges(raw);
    let mut lidar_n = 0;
    let mut decks: Vec<ObservedBridge> = vec![];
    for (kind, pts, hw, _layer) in ways {
        let outline = outlines.iter().find(|o| pts.iter().filter(|p| o.contains(&geo::Point(**p))).count() * 2 > pts.len());
        let rings = match outline {
            Some(o) => gx::rings_of(&gx::inter(o, &w.bounds)),
            None => gx::rings_of(&gx::inter(&gx::strip(&pts, hw, hw), &w.bounds)),
        };
        if rings.is_empty() {
            continue;
        }
        let (deck, deck_from) = match lidar_deck(w, d, &pts, hw) {
            Some(z) => {
                lidar_n += 1;
                (z.iter().map(|v| (v / d.deck.round).round() * d.deck.round).collect(), Some("lidar".into()))
            }
            None => (vec![], None),
        };
        decks.push(ObservedBridge { kind, rings, line: stations(&pts, d.deck.step), deck, deck_from, parapet: None, parapet_height: None, source: "bridge".into() });
    }
    w.ledger.observe("bridge decks from a source", decks.len());
    w.ledger.observe("bridge decks whose height the lidar measures", lidar_n);
    w.area.bridges = decks;
}

fn end_tan(pts: &[P], start: bool) -> P {
    if pts.len() < 2 {
        return P { x: 1.0, y: 0.0 };
    }
    if start {
        gx::norm(gx::sub(pts[1], pts[0]))
    } else {
        let n = pts.len();
        gx::norm(gx::sub(pts[n - 1], pts[n - 2]))
    }
}

fn merge_collinear_bridges(mut raw: Vec<(String, Vec<P>, f64, f64)>) -> Vec<(String, Vec<P>, f64, f64)> {
    let mut merged: Vec<(String, Vec<P>, f64, f64)> = Vec::new();
    while !raw.is_empty() {
        let (kind, mut pts, mut hw, layer) = raw.remove(0);
        if pts.len() < 2 {
            continue;
        }
        loop {
            let mut joined = false;
            for i in 0..raw.len() {
                if raw[i].0 != kind || (raw[i].2 - hw).abs() > 0.6 || (raw[i].3 - layer).abs() > 0.25 || raw[i].1.len() < 2 {
                    continue;
                }
                let p_first = *pts.first().unwrap();
                let p_last = *pts.last().unwrap();
                let q_first = *raw[i].1.first().unwrap();
                let q_last = *raw[i].1.last().unwrap();
                let t_end = end_tan(&pts, false);
                let t_start = end_tan(&pts, true);
                let q_ts = end_tan(&raw[i].1, true);
                let q_te = end_tan(&raw[i].1, false);
                if gx::dist(p_last, q_first) <= 0.35 && gx::dot(t_end, q_ts) >= 0.80 {
                    let (_, mut qpts, qhw, _) = raw.remove(i);
                    hw = hw.max(qhw);
                    pts.extend(qpts.drain(1..));
                    joined = true;
                    break;
                } else if gx::dist(p_last, q_last) <= 0.35 && gx::dot(t_end, gx::mul(q_te, -1.0)) >= 0.80 {
                    let (_, mut qpts, qhw, _) = raw.remove(i);
                    hw = hw.max(qhw);
                    qpts.reverse();
                    pts.extend(qpts.drain(1..));
                    joined = true;
                    break;
                } else if gx::dist(q_last, p_first) <= 0.35 && gx::dot(q_te, t_start) >= 0.80 {
                    let (_, mut qpts, qhw, _) = raw.remove(i);
                    hw = hw.max(qhw);
                    qpts.truncate(qpts.len() - 1);
                    qpts.extend(pts);
                    pts = qpts;
                    joined = true;
                    break;
                } else if gx::dist(q_first, p_first) <= 0.35 && gx::dot(gx::mul(q_ts, -1.0), t_start) >= 0.80 {
                    let (_, mut qpts, qhw, _) = raw.remove(i);
                    hw = hw.max(qhw);
                    qpts.reverse();
                    qpts.truncate(qpts.len() - 1);
                    qpts.extend(pts);
                    pts = qpts;
                    joined = true;
                    break;
                }
            }
            if !joined {
                break;
            }
        }
        merged.push((kind, pts, hw, layer));
    }
    merged
}
