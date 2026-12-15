use map::claims::Claim;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct TrunkDef {
    pub circumference: BTreeMap<String, f64>,
    pub diameter: BTreeMap<String, f64>,
    pub height: BTreeMap<String, f64>,
    pub diameter_valid: [f64; 2],
    pub height_valid: [f64; 2],
}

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
