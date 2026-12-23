use map::claims::matches;
use map::gx::{self, P};
use observe::world::World;
use geo::MultiPolygon;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Areas {
    pub area_kind: String,
    pub carriage_types: String,
    pub island_types: String,
    pub sidewalk_kind: String,
    pub side_classes: String,
    pub crossing_kinds: Vec<String>,
    pub crossing_reach: f64,
    pub sidewalk_width: f64,
    pub paved_cover: String,
}

pub fn area_surfaces(w: &World, a: &Areas, carriage: &MultiPolygon) -> Vec<(String, MultiPolygon)> {
    w.facts.get(&a.area_kind).iter().filter(|c| matches(c.s("type"), &a.carriage_types)).filter_map(|c| {
        let k = map::surface::normalize_carriageway_surface(c.s("surface")?)?.to_string();
        let m = gx::clean(gx::inter(c.area()?, carriage));
        (!m.0.is_empty()).then_some((k, m))
    }).collect()
}

pub fn islands(w: &World, a: &Areas) -> (Vec<MultiPolygon>, usize) {
    let mapped: Vec<MultiPolygon> = w.facts.get(&a.area_kind).iter().filter(|c| matches(c.s("type"), &a.island_types)).filter_map(|c| c.area().cloned()).collect();
    let n_mapped = mapped.len();
    (mapped, n_mapped)
}

pub fn continuous(w: &World, a: &Areas) -> MultiPolygon {
    use rayon::prelude::*;
    let crossings: Vec<P> = a.crossing_kinds.iter().flat_map(|k| w.facts.get(k).iter()).filter_map(|c| c.point().or_else(|| c.line().map(|l| gx::along(l, gx::length(l) / 2.0).0))).collect();
    let side: Vec<MultiPolygon> = w.net.edges.iter().filter(|e| e.hw[0].is_some() && e.hw[1].is_some() && matches(Some(&w.area.streets[e.street].class), &a.side_classes)).map(|e| gx::strip(&e.pts, e.hw[0].unwrap_or(0.0), e.hw[1].unwrap_or(0.0))).collect();
    let side = gx::inter(&gx::union_all(&side), &w.net.carriage);
    let out: Vec<MultiPolygon> = w
        .facts
        .get(&a.sidewalk_kind)
        .par_iter()
        .flat_map_iter(|c| {
            let mut local = vec![];
            let Some(l) = c.line() else { return local };
            let Some(width) = c.f("width") else { return local };
            let strip = gx::strip(l, width / 2.0, width / 2.0);
            let near_side = gx::parts_near(&side, &strip);
            if near_side.0.is_empty() {
                return local;
            }
            let over = gx::clean(gx::inter(&strip, &near_side));
            for p in over.0 {
                let centre = geo::Centroid::centroid(&p).map(|c| c.0);
                if centre.is_some_and(|q| !crossings.iter().any(|x| gx::dist(*x, q) <= a.crossing_reach)) {
                    local.push(MultiPolygon::new(vec![p]));
                }
            }
            local
        })
        .collect();
    gx::clean(gx::union_all(&out))
}

pub fn shopfront(_w: &World, _a: &Areas) -> MultiPolygon {
    gx::empty()
}
