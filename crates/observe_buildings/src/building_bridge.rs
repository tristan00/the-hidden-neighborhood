//! Bridge decks mapped as buildings (BLD141): an untyped footprint lying mostly on a mapped bridge
//! (OSM man_made=bridge outlines) is the deck, not a standing building, when the lidar agrees: its
//! heights are as level as a deck's. Without lidar the overlap decides. Settings in
//! defs/concepts/building.toml [bridge].

use map::claims::Claim;
use observe::world::World;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BridgeDef {
    /// the share of the footprint over mapped bridge outlines
    pub overlap: f64,
    /// the lidar's heights inside span less than this (m, between the `span` percentiles): a level deck
    pub level_m: f64,
    pub span: [f64; 2],
    /// heights read on a grid this fine (m)
    pub step: f64,
}

/// whether the footprint is a bridge's deck
pub fn is_deck(w: &World, c: &Claim, d: &BridgeDef) -> bool {
    use geo::{Area, BooleanOps, BoundingRect, Contains};
    let Some(a) = c.area() else { return false };
    if !super::building::untyped(c) {
        return false;
    }
    let area = a.unsigned_area();
    let on: f64 = w.facts.get("bridge_area").iter().filter_map(|b| b.area()).map(|b| a.intersection(b).unsigned_area()).sum();
    if area <= 0.0 || on / area < d.overlap {
        return false;
    }
    let Some(r) = w.raster("lidar") else { return true };
    let Some(band) = r.band("height") else { return true };
    let Some(bb) = a.bounding_rect() else { return false };
    let mut z = vec![];
    let mut y = bb.min().y;
    while y <= bb.max().y {
        let mut x = bb.min().x;
        while x <= bb.max().x {
            let p = geo::Coord { x, y };
            if a.contains(&geo::Point(p)) {
                if let Some(v) = r.at(band, p) {
                    z.push(v as f64);
                }
            }
            x += d.step;
        }
        y += d.step;
    }
    if z.len() < 3 {
        return true;
    }
    z.sort_by(|p, q| p.total_cmp(q));
    let q = |s: f64| z[((z.len() - 1) as f64 * s).round() as usize];
    q(d.span[1]) - q(d.span[0]) < d.level_m
}
