use anyhow::{anyhow, ensure, Result};
use render_kit::Rgb;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoofForm {
    pub kind: String,
    #[serde(default)]
    pub profile: Vec<[f64; 2]>,
    #[serde(default)]
    pub curve: Option<[f64; 2]>,
    #[serde(default)]
    pub segments: usize,
    #[serde(default)]
    pub ridge: f64,
    #[serde(default)]
    pub hip_from: f64,
    #[serde(default)]
    pub apex: bool,
}

impl RoofForm {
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
pub struct Faces {
    pub step: f64,
    pub seek: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Roofs {
    pub plane_tolerance: f64,
    pub thickness: f64,
    pub faces: Faces,
    pub colour: BTreeMap<String, Rgb>,
    pub form: BTreeMap<String, RoofForm>,
}

impl Roofs {
    pub fn load() -> Result<Roofs> {
        let r: Roofs = map::defs::load("render/roofs")?;
        ensure!(r.colour.contains_key("unknown"), "defs/render/roofs.toml: [colour] needs an unknown entry (no source states the material)");
        let vocab = map::defs::raw("concepts/roof")?;
        for key in ["sloped", "flat"] {
            for name in vocab.get(key).and_then(|v| v.as_str()).unwrap_or_default().split('|').filter(|n| !n.is_empty()) {
                ensure!(r.form.contains_key(name), "defs/render/roofs.toml: [form] has no {name} (a roof defs/concepts/roof.toml can state)");
            }
        }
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

    pub fn form(&self, name: &str) -> Option<&RoofForm> {
        self.form.get(name)
    }
}
