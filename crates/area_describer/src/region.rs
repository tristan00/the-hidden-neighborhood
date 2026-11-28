
pub const REGION_CODES: [&str; 7] =
    ["na_east", "na_west", "uk_ireland", "europe_central", "au_east", "au_south", "nz"];

const BOXES: &[(&str, f64, f64, f64, f64)] = &[
    ("uk_ireland", 49.8, -10.8, 60.9, 1.9),
    ("nz", -47.5, 166.0, -34.0, 179.0),
    ("au_south", -44.0, 112.9, -34.0, 150.1),
    ("au_south", -39.2, 129.0, -28.0, 141.0),
    ("au_east", -44.0, 141.0, -10.0, 154.0),
    ("au_south", -35.5, 112.9, -10.0, 129.0),
    ("na_west", 30.0, -140.0, 60.0, -104.0),
    ("na_east", 24.0, -104.0, 60.0, -52.0),
    ("europe_central", 35.0, -10.0, 71.0, 45.0),
];

const CENTRES: &[(&str, f64, f64)] = &[
    ("na_east", 41.0, -78.0),
    ("na_west", 42.0, -121.0),
    ("uk_ireland", 53.0, -3.0),
    ("europe_central", 49.0, 10.0),
    ("au_east", -32.0, 150.0),
    ("au_south", -35.0, 142.0),
    ("nz", -41.0, 174.0),
];

pub fn region_code(lat: f64, lon: f64) -> &'static str {
    if let Some(b) = BOXES.iter().find(|(_, s, w, n, e)| lat >= *s && lat <= *n && lon >= *w && lon <= *e) {
        return b.0;
    }
    let d2 = |&(_, la, lo): &(&str, f64, f64)| {
        let dlon = (lon - lo + 180.0).rem_euclid(360.0) - 180.0;
        (lat - la).powi(2) + (dlon * lat.to_radians().cos().max(0.2)).powi(2)
    };
    CENTRES.iter().min_by(|a, b| d2(a).total_cmp(&d2(b))).map_or("na_east", |c| c.0)
}
