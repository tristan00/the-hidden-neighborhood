use crate::{build::Projection, json::{self, Json}, net, observations, osm::Tags};
use area::{Area, Tree, Vec2};
use std::path::Path;

struct Inventory {
    id: &'static str,
    title: &'static str,
    bounds: (f64, f64, f64, f64),
    url: &'static str,
    species: &'static str,
    filter: &'static str,
}

const INVENTORIES: &[Inventory] = &[
    Inventory {
        id: "nyc_2015", title: "NYC Parks 2015 Street Tree Census (NYC Open Data)",
        bounds: (40.49, -74.26, 40.92, -73.70), url: "https://data.cityofnewyork.us/resource/uvpi-gqnh.json",
        species: "spc_latin", filter: "status='Alive'",
    },
    Inventory {
        id: "sf_trees", title: "San Francisco Public Works Street Tree Inventory (PDDL)",
        bounds: (37.70, -122.52, 37.84, -122.35), url: "https://data.sf.gov/resource/tkzw-k3nq.json",
        species: "species", filter: "planttype='Tree'",
    },
];

fn number(j: &Json, key: &str) -> Option<f64> {
    let v = j.get(key)?;
    v.as_f64().or_else(|| v.as_str()?.parse().ok())
}

fn fetch(p: &Inventory, proj: &Projection, cache: &Path) -> Result<Vec<Tree>, String> {
    let (s, w, n, e) = proj.bbox();
    let path = cache.join(format!("trees_{}_{s:.6}_{w:.6}_{n:.6}_{e:.6}.json", p.id));
    let query = format!("latitude between {s} and {n} AND longitude between {w} and {e} AND {}", p.filter);
    let bytes = net::cached(&path, || net::get_retry(&format!("{}?$limit=5000&$where={}", p.url, net::enc(&query)), 45, 2))?;
    let j = json::parse(&String::from_utf8_lossy(&bytes))?;
    let rows = j.as_arr().ok_or("tree inventory: response is not an array")?;
    if rows.len() >= 5000 {
        return Err("tree inventory exceeds bounding-box response limit".into());
    }
    Ok(rows.iter().filter_map(|r| {
        let (lat, lon) = (number(r, "latitude")?, number(r, "longitude")?);
        let (x, y) = proj.project((lat, lon));
        if !x.is_finite() || !y.is_finite() || x < 0.0 || y < 0.0 || x > proj.size || y > proj.size {
            return None;
        }
        let mut tree = observations::tree(&Tags::new(), Vec2::new(x as f32, y as f32));
        tree.genus = r.get(p.species).and_then(Json::as_str).and_then(observations::genus);
        Some(tree)
    }).collect())
}

fn merge(a: &mut Area, tree: Tree) {
    let nearest = a.trees.iter_mut().chain(a.properties.iter_mut().flat_map(|p| p.yard.trees.iter_mut()))
        .filter_map(|t| {
            let d = (tree.position.x - t.position.x).hypot(tree.position.y - t.position.y);
            (d < t.crown_radius_m.unwrap_or(2.0).clamp(1.0, 4.0)).then_some((d, t))
        }).min_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((_, t)) = nearest {
        t.genus = t.genus.or(tree.genus);
    } else {
        a.trees.push(tree);
    }
}

pub fn enrich(a: &mut Area, cache: &Path) -> Result<usize, String> {
    let mut count = 0;
    let mut errors = Vec::new();
    let (lat, lon) = (a.place.lat, a.place.lon);
    for p in INVENTORIES.iter().filter(|p| lat >= p.bounds.0 && lon >= p.bounds.1 && lat <= p.bounds.2 && lon <= p.bounds.3) {
        let proj = Projection::with_size(a.place.lat, a.place.lon, a.place.size_m as f64);
        match fetch(p, &proj, cache) {
            Ok(trees) => {
                count += trees.len();
                eprintln!("area_describer: {}: {} recorded trees", p.title, trees.len());
                if !trees.is_empty() {
                    a.place.attribution.push_str(&format!("; {}", p.title));
                }
                for tree in trees { merge(a, tree); }
            }
            Err(e) => errors.push(format!("{}: {e}", p.title)),
        }
    }
    if errors.is_empty() { Ok(count) } else { Err(errors.join("; ")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inventory_matching_preserves_measured_dimensions_without_duplicates() {
        let mut a = crate::export::export(&crate::Observed { scene: crate::scene::Scene::default(), crowns: Vec::new(), sides: Vec::new(), photo: false, elevation: None, recorded: Vec::new(), fixtures: Vec::new(), terrain: None, trees_seen: false }, 40.7, -73.8, 200.0);
        let mut measured = observations::tree(&Tags::new(), Vec2::new(50.0, 50.0));
        measured.height_m = Some(12.0);
        measured.crown_radius_m = Some(3.0);
        a.trees.push(measured);
        let mut recorded = observations::tree(&Tags::new(), Vec2::new(51.0, 50.0));
        recorded.genus = Some(area::TreeGenus::Acer);
        merge(&mut a, recorded);
        assert_eq!(a.trees.len(), 1);
        assert_eq!((a.trees[0].height_m, a.trees[0].genus), (Some(12.0), Some(area::TreeGenus::Acer)));
    }
}
