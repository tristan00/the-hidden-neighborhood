//! Roof forms (defs/render/roofs.toml): how each roof the map names is drawn, the roof colours by
//! material, and the roof's drawing settings. Checked when loaded.

use anyhow::{anyhow, ensure, Result};
use render_kit::Rgb;
use serde::Deserialize;
use std::collections::BTreeMap;

/// a roof form over the footprint's bounding rectangle along roof_dir
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoofForm {
    /// "flat", "ridge" (slopes across the ridge, and from the ends when hipped), "shed" (one slope
    /// along roof_dir) or "radial" (rising from all round to the middle)
    pub kind: String,
    /// the half profile from the eave to the top: [share of the way in, share of the rise] points
    /// from [0, 0] to [1, 1], each segment no steeper than the one before (concave)
    #[serde(default)]
    pub profile: Vec<[f64; 2]>,
    /// or a curve: rise share (1 - (1 - in)^a)^b, drawn in `segments` straight pieces
    #[serde(default)]
    pub curve: Option<[f64; 2]>,
    #[serde(default)]
    pub segments: usize,
    /// "ridge": where the ridge stands across the width, a share from the eave right of roof_dir
    #[serde(default)]
    pub ridge: f64,
    /// "ridge": rise share where slopes from the ends begin (0 hipped from the eaves, 1 gable walls)
    #[serde(default)]
    pub hip_from: f64,
    /// "ridge": the end slopes rise over the half length to one apex (else at the sides' pitch)
    #[serde(default)]
    pub apex: bool,
    /// the roof reaches past the walls by `overhang`
    #[serde(default)]
    pub eaves: bool,
}

impl RoofForm {
    /// the half profile as points, from the curve where one is given
    pub fn half_profile(&self) -> Vec<[f64; 2]> {
        match self.curve {
            Some([a, b]) => (0..=self.segments)
                .map(|k| {
                    let q = k as f64 / self.segments as f64;
                    [q, (1.0 - (1.0 - q).powf(a)).max(0.0).powf(b)]
                })
                .collect(),
            None => self.profile.clone(),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Roofs {
    /// a pitched roof reaches this far past its walls (m)
    pub overhang: f64,
    /// roof heights (shares of the rise) closer than this are one plane
    pub plane_tolerance: f64,
    /// a courtyard at least this wide (4 area / perimeter, m) has the roof slope down to it
    pub courtyard_width: f64,
    /// a radial roof (dome, cone) is drawn with this many sides
    pub radial_sides: usize,
    /// roof colour by material, where the map gives no roof colour; "default" for the others
    pub colour: BTreeMap<String, Rgb>,
    /// how each roof form the map states is drawn; others take "default"
    pub form: BTreeMap<String, RoofForm>,
}

impl Roofs {
    pub fn load() -> Result<Roofs> {
        let r: Roofs = map::defs::load("render/roofs")?;
        ensure!(r.colour.contains_key("default"), "defs/render/roofs.toml: [colour] needs a default entry");
        ensure!(r.form.contains_key("default"), "defs/render/roofs.toml: [form] needs a default entry");
        ensure!(r.radial_sides >= 3, "defs/render/roofs.toml: radial_sides is at least 3");
        for (name, f) in &r.form {
            let bad = |why: &str| anyhow!("defs/render/roofs.toml: [form.{name}] {why}");
            match f.kind.as_str() {
                "flat" => continue,
                "ridge" | "shed" | "radial" => {}
                k => return Err(bad(&format!("kind {k:?} is not flat, ridge, shed or radial"))),
            }
            if f.curve.is_some() && f.segments == 0 {
                return Err(bad("a curve needs segments"));
            }
            let p = f.half_profile();
            let ends = p.first().zip(p.last()).is_some_and(|(a, z)| *a == [0.0, 0.0] && *z == [1.0, 1.0]);
            if !ends {
                return Err(bad("profile runs from [0, 0] to [1, 1]"));
            }
            let slopes: Vec<f64> = p.windows(2).map(|s| (s[1][1] - s[0][1]) / (s[1][0] - s[0][0])).collect();
            if slopes.iter().any(|k| !k.is_finite() || *k < 0.0) || slopes.windows(2).any(|k| k[1] > k[0]) {
                return Err(bad("profile rises, each segment no steeper than the one before"));
            }
            if f.kind == "ridge" && !(f.ridge > 0.0 && f.ridge < 1.0 && (0.0..=1.0).contains(&f.hip_from)) {
                return Err(bad("ridge is a share strictly between 0 and 1, hip_from one from 0 to 1"));
            }
        }
        Ok(r)
    }

    /// the form drawn for a roof name (the default form for a name not listed)
    pub fn form(&self, name: &str) -> &RoofForm {
        self.form.get(name).unwrap_or(&self.form["default"])
    }
}
