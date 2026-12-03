use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Deserialize)]
struct Borders {
    netherlands: Vec<(f64, f64)>,
    switzerland: Vec<(f64, f64)>,
}

fn borders() -> &'static Borders {
    static B: OnceLock<Borders> = OnceLock::new();
    B.get_or_init(|| serde_json::from_str(include_str!("../models/borders.json")).expect("borders.json is valid JSON"))
}

pub fn in_netherlands(lat: f64, lon: f64) -> bool {
    area::geom::ll_inside(lat, lon, &borders().netherlands)
}

pub fn in_switzerland(lat: f64, lon: f64) -> bool {
    area::geom::ll_inside(lat, lon, &borders().switzerland)
}
