//! A tree's stated trunk and height, in metres: the trunk's diameter at breast height from a stated
//! circumference (OSM Key:circumference, metres) or a stated diameter (inventories), the unit told by
//! the attribute's name (the source manifests name each field's unit: `dbh` in centimetres as their
//! notes say, `dbh_in` in inches, ...), never by where the place is. A value outside the plausible
//! range of trunks is not one (a field in another unit than its name says) and is logged.

use map::claims::Claim;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct TrunkDef {
    /// attributes stating a trunk's circumference, metres per unit of each
    pub circumference: BTreeMap<String, f64>,
    /// attributes stating a trunk's diameter, metres per unit of each
    pub diameter: BTreeMap<String, f64>,
    /// attributes stating a tree's height, metres per unit of each
    pub height: BTreeMap<String, f64>,
    /// a trunk diameter (m) outside this range is not one
    pub diameter_valid: [f64; 2],
    /// a tree height (m) outside this range is not one
    pub height_valid: [f64; 2],
}

/// what a claim states, in metres; Err names a value that is not plausible
pub struct Stated {
    pub trunk: Option<f64>,
    pub height: Option<f64>,
    pub conflicts: Vec<String>,
}

pub fn read(c: &Claim, d: &TrunkDef) -> Stated {
    let mut out = Stated { trunk: None, height: None, conflicts: vec![] };
    let pi = std::f64::consts::PI;
    let diams = d.circumference.iter().map(|(k, m)| (k, m / pi)).chain(d.diameter.iter().map(|(k, m)| (k, *m)));
    for (attr, per) in diams {
        if let Some(v) = c.f(attr).filter(|v| *v > 0.0) {
            let m = v * per;
            if m >= d.diameter_valid[0] && m <= d.diameter_valid[1] {
                out.trunk = Some(m);
                break;
            }
            out.conflicts.push(format!("stated {attr} {v} is a trunk of {m:.2} m: not one; not used"));
        }
    }
    for (attr, per) in &d.height {
        if let Some(v) = c.f(attr).filter(|v| *v > 0.0) {
            let m = v * per;
            if m >= d.height_valid[0] && m <= d.height_valid[1] {
                out.height = Some(m);
                break;
            }
            out.conflicts.push(format!("stated {attr} {v} is a height of {m:.1} m: not a tree's; not used"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units_from_the_attribute() {
        let d = TrunkDef {
            circumference: [("circumference".to_string(), 1.0)].into(),
            diameter: [("dbh".to_string(), 0.01), ("dbh_in".to_string(), 0.0254)].into(),
            height: [("height".to_string(), 1.0), ("height_ft".to_string(), 0.3048)].into(),
            diameter_valid: [0.02, 4.0],
            height_valid: [1.0, 120.0],
        };
        let claim = |kv: &[(&str, f64)]| {
            let attrs = kv.iter().map(|(k, v)| (k.to_string(), serde_json::json!(v))).collect();
            Claim { source: String::new(), unit: String::new(), fid: String::new(), kind: "tree".into(), geom: map::claims::Geom::Point(geo::coord! {x: 0.0, y: 0.0}), attrs, priority: 0, attrs_only: false }
        };
        let s = read(&claim(&[("dbh", 30.0)]), &d);
        assert!((s.trunk.unwrap() - 0.3).abs() < 1e-9);
        let s = read(&claim(&[("dbh_in", 10.0), ("height_ft", 40.0)]), &d);
        assert!((s.trunk.unwrap() - 0.254).abs() < 1e-9 && (s.height.unwrap() - 12.192).abs() < 1e-9);
        // a circumference in centimetres written as metres is no trunk
        let s = read(&claim(&[("circumference", 120.0)]), &d);
        assert!(s.trunk.is_none() && s.conflicts.len() == 1);
    }
}
