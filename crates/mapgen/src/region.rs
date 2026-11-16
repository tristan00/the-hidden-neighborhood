//! Region codes (ISO 3166-2 style) used for species eligibility, from a coordinate.
//! Coarse bounding boxes, checked in order (most specific first). Unknown -> "ZZ".

/// (code, south, west, north, east)
const BOXES: &[(&str, f64, f64, f64, f64)] = &[
    ("CA-ON", 41.6, -83.5, 46.5, -74.3),
    ("CA-QC", 44.9, -79.8, 52.0, -57.0),
    ("CA-BC", 48.2, -139.0, 60.0, -114.0),
    ("US-NY", 40.4, -79.8, 45.1, -71.8),
    ("US-CA", 32.5, -124.5, 42.0, -114.1),
    ("GB-ENG", 49.9, -6.5, 55.8, 1.8),
    ("GB-SCT", 55.8, -7.7, 60.9, -0.7),
    ("AU-VIC", -39.2, 140.9, -33.9, 150.1),
    ("AU-NSW", -37.6, 140.9, -28.1, 153.7),
    ("DE-BE", 52.3, 13.0, 52.7, 13.8),
    ("DE", 47.2, 5.8, 55.1, 15.1),
    ("FR", 41.3, -5.2, 51.2, 9.6),
    ("NL", 50.7, 3.3, 53.6, 7.3),
    ("US", 24.4, -125.0, 49.5, -66.9),
    ("CA", 41.6, -141.0, 70.0, -52.0),
    ("AU", -44.0, 112.9, -10.0, 154.0),
    ("NZ", -47.5, 166.0, -34.0, 179.0),
    ("JP", 24.0, 122.9, 45.6, 146.0),
];

pub fn region_code(lat: f64, lon: f64) -> &'static str {
    BOXES
        .iter()
        .find(|(_, s, w, n, e)| lat >= *s && lat <= *n && lon >= *w && lon <= *e)
        .map_or("ZZ", |b| b.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn known_cities() {
        assert_eq!(region_code(43.67, -79.40), "CA-ON");
        assert_eq!(region_code(51.545, -0.055), "GB-ENG");
        assert_eq!(region_code(-37.80, 144.98), "AU-VIC");
        assert_eq!(region_code(40.67, -73.98), "US-NY");
        assert_eq!(region_code(52.54, 13.415), "DE-BE");
        assert_eq!(region_code(0.0, 0.0), "ZZ");
    }
}
