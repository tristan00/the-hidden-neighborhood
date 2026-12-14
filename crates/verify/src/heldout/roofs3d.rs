//! Roofs against external 3D building models (EVL-081): where a LoD2 model source (a manifest
//! under `sources/`, withheld from the rebuild) states a building's ground, eave and ridge heights,
//! roof form and face count, the map building on the same footprint is compared: the gap of each
//! height (median and p90 abs error, bias), the share of ridges within `near_m`, the same form, the
//! same number of faces; each beside always the median or the commonest stated value. Ported from
//! the earlier `roof_audit.rs` (its near share and 30 m2 floor), per building rather than per lidar
//! point, since the map holds forms, not faces. Where lidar built the map's roof and the model was
//! made from the same lidar the gap is a fit diagnostic, not verification: `by_how` tells them.

use super::buildings::Blds;
use super::stats::{share, Cat, Num};
use super::{need, Def, Holdout};
use anyhow::Result;
use geo::Area;
use map::claims::Claim;
use observe::world::World;
use serde_json::{json, Value};

/// what a model states about one building (heights above its ground, ground as an altitude)
#[derive(Default, Clone)]
pub(crate) struct Stated {
    pub(crate) ground: Option<f64>,
    pub(crate) eave: Option<f64>,
    pub(crate) ridge: Option<f64>,
    pub(crate) shape: Option<String>,
    pub(crate) faces: Option<f64>,
}

/// the map building's roof on the same footprint
pub(crate) struct Drawn {
    pub(crate) base: f64,
    pub(crate) eave: f64,
    pub(crate) ridge: f64,
    pub(crate) shape: String,
    pub(crate) how: String,
}

/// every pair compared; `faces` gives a roof form's number of faces (None: not in the table)
pub(crate) fn score(pairs: &[(Stated, Drawn)], faces: &dyn Fn(&str) -> Option<f64>, near_m: f64) -> Value {
    let (mut ground, mut eave, mut ridge, mut nface) = (Num::default(), Num::default(), Num::default(), Num::default());
    let (mut shape, mut face) = (Cat::default(), Cat::default());
    let (mut near, mut nr) = (0, 0);
    for (s, m) in pairs {
        if let Some(g) = s.ground {
            ground.add(g, m.base, &m.how);
        }
        if let Some(e) = s.eave {
            eave.add(e, m.eave - m.base, &m.how);
        }
        if let Some(r) = s.ridge {
            let got = m.ridge - m.base;
            ridge.add(r, got, &m.how);
            nr += 1;
            near += ((got - r).abs() < near_m) as usize;
        }
        if let Some(sh) = &s.shape {
            shape.add(&sh.to_lowercase(), &m.shape, &m.how);
        }
        if let (Some(f), Some(mf)) = (s.faces, faces(&m.shape)) {
            face.add(&format!("{f}"), &format!("{mf}"), &m.how);
            nface.add(f, mf, &m.how);
        }
    }
    json!({
        "compared": pairs.len(),
        "ground_m": ground.out(),
        "eave_height_m": eave.out(),
        "ridge_height_m": ridge.out(),
        "ridge_near": share(near, nr),
        "shape": shape.out(),
        "faces": face.out(),
        "faces_error": nface.out(),
    })
}

pub(crate) fn compare(d: &Def, h: &Holdout, withheld: &[Claim], w: &World) -> Result<Value> {
    let [amin, amax] = need(h.area, h, "area")?;
    let near_m = need(h.tolerance, h, "tolerance")?;
    let bs = Blds::new(w, d.building_match);
    let mut pairs = vec![];
    let mut unmatched = 0;
    for c in withheld {
        let Some(a) = c.area().filter(|a| (amin..=amax).contains(&a.unsigned_area())) else { continue };
        let Some(b) = bs.on(a) else {
            unmatched += 1;
            continue;
        };
        let s = Stated { ground: c.f("ground_z"), eave: c.f("eave_height"), ridge: c.f("ridge_height"), shape: c.s("roof_shape").map(str::to_string), faces: c.f("roof_faces") };
        let how = if Blds::guessed(b, "roof") { "inferred roof".to_string() } else { bs.height_how(b) };
        pairs.push((s, Drawn { base: b.b.base, eave: b.b.eave, ridge: b.b.ridge, shape: b.b.roof.clone(), how }));
    }
    let mut r = score(&pairs, &|s| d.roof_faces.get(s).copied(), near_m);
    r["compare"] = json!(format!("model buildings ({amin}-{amax} m2) against the map building covering most of the footprint: ground, eave and ridge heights, ridges within {near_m} m, roof form and face count"));
    r["no_map_building"] = json!(unmatched);
    Ok(r)
}
