//! Coarse country outlines (lat, lon), for which national sources to try at a place. A service whose box takes in a
//! neighbour answers it empty or blank: these keep the requests (and their notes) to the country.

/// The Netherlands, clockwise from the Ems estuary.
const NETHERLANDS: &[(f64, f64)] = &[
    (53.55, 6.95),
    (53.20, 7.22),
    (52.65, 7.07),
    (52.24, 7.05),
    (52.00, 6.83),
    (51.85, 6.40),
    (51.84, 5.95),
    (51.56, 6.21),
    (51.37, 6.23),
    (51.17, 6.17),
    (51.05, 6.00),
    (50.90, 6.09),
    (50.76, 6.02),
    (50.76, 5.64),
    (50.88, 5.63),
    (51.03, 5.76),
    (51.20, 5.85),
    (51.25, 5.55),
    (51.45, 5.10),
    (51.43, 4.80),
    (51.48, 4.40),
    (51.38, 4.25),
    (51.27, 3.75),
    (51.37, 3.36),
    (51.70, 3.60),
    (52.05, 4.05),
    (52.45, 4.50),
    (52.95, 4.65),
    (53.45, 5.00),
    (53.55, 6.30),
];

fn inside(lat: f64, lon: f64, poly: &[(f64, f64)]) -> bool {
    let mut c = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let ((yi, xi), (yj, xj)) = (poly[i], poly[j]);
        if (yi > lat) != (yj > lat) && lon < (xj - xi) * (lat - yi) / (yj - yi) + xi {
            c = !c;
        }
        j = i;
    }
    c
}

/// Whether (lat, lon) is in the Netherlands (coarsely: a few kilometres at the border).
pub fn in_netherlands(lat: f64, lon: f64) -> bool {
    inside(lat, lon, NETHERLANDS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dutch_cities_are_in_and_their_neighbours_out() {
        for (lat, lon) in [(52.3676, 4.9041), (51.9244, 4.4777), (53.2194, 6.5665), (50.8514, 5.6909), (51.4416, 5.4697), (52.2215, 6.8937)] {
            assert!(in_netherlands(lat, lon), "{lat},{lon}");
        }
        for (lat, lon) in [(51.2007, 6.8612), (51.2277, 6.7735), (50.8503, 4.3517), (51.2194, 4.4025), (52.2799, 8.0472), (50.7753, 6.0839)] {
            assert!(!in_netherlands(lat, lon), "{lat},{lon}");
        }
    }
}
