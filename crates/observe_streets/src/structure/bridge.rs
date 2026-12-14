//! Bridges: road and rail decks where a source says a way is on a bridge, or where most of a way
//! lies inside a mapped bridge outline (`man_made=bridge`). Each deck carries its height over the
//! ground along its centreline: measured in the lidar (the height over the terrain model along the
//! deck's middle), else from the way's layer at a cited clearance, ramping to the banks at a cited
//! grade. Things under a deck are not at the deck's level. Along a deck's edges stands a parapet
//! (road bridges) or a railing, unless a mapped barrier runs there (inferred, counted).

use super::Def;
use map::claims::matches;
use map::gx::{self, P};
use map::schema::Bridge;
use observe::world::World;
use geo::Contains;

/// a deck's height over the ground at stations along it, from the lidar: the median across its
/// middle half at each station, then a running median along it (vehicles on the deck)
fn lidar_deck(w: &World, d: &Def, pts: &[P], hw: f64) -> Option<Vec<f64>> {
    let r = w.raster(&d.deck.raster)?;
    let b = r.band(&d.deck.band)?;
    let total = gx::length(pts);
    let n = (total / d.deck.step).ceil().max(1.0) as usize;
    let mut z: Vec<Option<f64>> = vec![];
    for k in 0..=n {
        let (p, t) = gx::along(pts, total * k as f64 / n as f64);
        let nn = gx::perp(t);
        let mut v: Vec<f64> = (0..d.deck.across).filter_map(|i| {
            let o = hw * 0.5 * (2.0 * i as f64 / (d.deck.across - 1).max(1) as f64 - 1.0);
            r.at(b, gx::add(p, gx::mul(nn, o))).map(|x| x as f64)
        }).collect();
        v.sort_by(|a, b| a.total_cmp(b));
        z.push(v.get(v.len() / 2).copied());
    }
    if (z.iter().flatten().count() as f64) < d.deck.min_share * z.len() as f64 {
        return None;
    }
    let win = (d.deck.window / d.deck.step / 2.0).ceil() as usize;
    Some((0..z.len()).map(|i| {
        let mut v: Vec<f64> = z[i.saturating_sub(win)..(i + win + 1).min(z.len())].iter().flatten().copied().collect();
        v.sort_by(|a, b| a.total_cmp(b));
        v.get(v.len() / 2).copied().unwrap_or(0.0).max(0.0)
    }).collect())
}

/// a deck's height from its layer: the clearance a layer above the ground needs, ramping from the
/// banks at the steepest grade an approach takes
fn layer_deck(d: &Def, pts: &[P], layer: f64) -> Vec<f64> {
    let total = gx::length(pts);
    let n = (total / d.deck.step).ceil().max(1.0) as usize;
    let h = layer.max(0.0) * (d.deck.clearance + d.deck.depth);
    (0..=n).map(|k| {
        let s = total * k as f64 / n as f64;
        h.min(s * d.deck.grade).min((total - s) * d.deck.grade)
    }).collect()
}

fn stations(pts: &[P], step: f64) -> Vec<[f64; 2]> {
    let total = gx::length(pts);
    let n = (total / step).ceil().max(1.0) as usize;
    (0..=n).map(|k| gx::round_pt(gx::along(pts, total * k as f64 / n as f64).0)).collect()
}

pub fn run(w: &mut World, d: &Def) {
    // ways lying mostly inside a mapped bridge outline are on it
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
            w.map.streets[s].bridge = true;
            by_outline += 1;
        }
    }
    w.ledger.observe("street edges on a bridge by a mapped bridge outline (no bridge tag)", by_outline);
    let barriers: Vec<Vec<P>> = w.facts.get(&d.parapet.barrier_kind).iter().filter_map(|c| c.line().cloned()).collect();
    let mut bidx = gx::SegIndex::new();
    for (i, l) in barriers.iter().enumerate() {
        bidx.add_line(l, i);
    }
    // (kind, centreline, half width, layer)
    let mut ways: Vec<(String, Vec<P>, f64, f64)> = vec![];
    for e in w.net.edges.iter().filter(|e| e.bridge) {
        let layer = w.map.streets[e.street].attrs.get("layer").and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(d.deck.default_layer);
        ways.push(("road".into(), e.pts.clone(), e.outer(0).max(e.outer(1)), layer));
    }
    for c in w.facts.get(&d.rail_kind) {
        if let (Some(l), Some(b)) = (c.line(), c.s("bridge")) {
            if !matches(Some(b), &d.not_bridge) {
                ways.push(("rail".into(), l.clone(), d.rail_half_width, c.f("layer").unwrap_or(d.deck.default_layer)));
            }
        }
    }
    let (mut lidar_n, mut layer_n, mut parapets, mut mapped_edge) = (0, 0, 0, 0);
    let mut decks = vec![];
    for (kind, pts, hw, layer) in ways {
        let outline = outlines.iter().find(|o| pts.iter().filter(|p| o.contains(&geo::Point(**p))).count() * 2 > pts.len());
        let rings = match outline {
            Some(o) => gx::rings_of(&gx::inter(o, &w.bounds)),
            None => gx::rings_of(&gx::inter(&gx::strip(&pts, hw, hw), &w.bounds)),
        };
        if rings.is_empty() {
            continue;
        }
        let mut inferred = vec![];
        let (deck, from) = match lidar_deck(w, d, &pts, hw) {
            Some(z) => {
                lidar_n += 1;
                (z, "lidar")
            }
            None => {
                layer_n += 1;
                inferred.push("deck".to_string());
                (layer_deck(d, &pts, layer), "layer")
            }
        };
        // a mapped barrier along either edge: the source says what stands there
        let total = gx::length(&pts);
        let n = (total / d.deck.step).ceil().max(1.0) as usize;
        let edged = (0..=n).filter(|k| {
            let (p, t) = gx::along(&pts, total * *k as f64 / n as f64);
            [-1.0, 1.0].iter().any(|sd| bidx.near(gx::add(p, gx::mul(gx::perp(t), sd * hw)), d.parapet.reach).is_some())
        }).count();
        let (parapet, height) = if edged as f64 >= d.parapet.mapped_share * (n + 1) as f64 {
            mapped_edge += 1;
            (String::new(), 0.0)
        } else {
            parapets += 1;
            inferred.push("parapet".into());
            if kind == "road" { (d.parapet.road.clone(), d.parapet.road_height) } else { (d.parapet.other.clone(), d.parapet.other_height) }
        };
        decks.push(Bridge { kind, rings, line: stations(&pts, d.deck.step), deck: deck.iter().map(|z| (z / d.deck.round).round() * d.deck.round).collect(), deck_from: from.into(), parapet, parapet_height: height, inferred });
    }
    w.ledger.observe("bridge decks from a source", decks.len());
    w.ledger.observe("bridge decks whose height the lidar measures", lidar_n);
    w.ledger.infer("bridge decks raised by their layer at the standard clearance (no lidar)", layer_n);
    w.ledger.infer("bridge decks given a parapet or railing along their edges", parapets);
    w.ledger.observe("bridge decks with a mapped barrier along their edges", mapped_edge);
    w.map.bridges = decks;
}
