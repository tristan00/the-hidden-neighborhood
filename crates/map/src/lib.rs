pub mod area;
pub mod calendar;
pub mod claims;
pub mod colour;
pub mod defs;
pub mod grid;
pub mod ground;
pub mod integrity;
pub mod game;
pub mod gx;
pub mod kingdoms;
pub mod land;
pub mod layers;
pub mod ledger;
pub mod locate;
pub mod paths;
pub mod places;
pub mod proj;
pub mod raster;
pub mod scan;
pub mod schema;
pub mod street;
pub mod sun;
pub mod surface;
pub mod units;
pub mod wildlife;
pub mod wire;

pub fn quantile(v: &mut [f64], q: f64) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    let idx = (((v.len() - 1) as f64) * q.clamp(0.0, 1.0)).round() as usize;
    let (_, val, _) = v.select_nth_unstable_by(idx, |a, b| a.total_cmp(b));
    Some(*val)
}

pub fn median(v: &mut [f64]) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    let mid = v.len() / 2;
    let (_, m, _) = v.select_nth_unstable_by(mid, |a, b| a.total_cmp(b));
    let m = *m;
    if v.len().is_multiple_of(2) {
        let lower = v[..mid].iter().copied().max_by(|a, b| a.total_cmp(b))?;
        Some(0.5 * (lower + m))
    } else {
        Some(m)
    }
}

#[cfg(test)]
mod stats_tests {
    use super::{median, quantile};

    #[test]
    fn median_and_quantile_handle_empty_odd_and_even() {
        assert_eq!(median(&mut []), None);
        assert_eq!(quantile(&mut [], 0.5), None);
        assert_eq!(median(&mut [9.0, 1.0, 5.0]), Some(5.0));
        assert_eq!(median(&mut [9.0, 1.0, 5.0, 3.0]), Some(4.0));
        let mut s = [4.0, 1.0, 3.0, 2.0, 5.0];
        assert_eq!(quantile(&mut s, 0.0), Some(1.0));
        assert_eq!(quantile(&mut s, 0.25), Some(2.0));
        assert_eq!(quantile(&mut s, 0.5), Some(3.0));
        assert_eq!(quantile(&mut s, 0.75), Some(4.0));
        assert_eq!(quantile(&mut s, 1.0), Some(5.0));
    }
}
