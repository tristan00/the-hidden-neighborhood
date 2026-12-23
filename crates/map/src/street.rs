use anyhow::{anyhow, Result};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(untagged)]
enum WidthSpec {
    Num(f64),
    Measured {
        default: f64,
        #[serde(default)]
        valid: Option<[f64; 2]>,
    },
}

impl WidthSpec {
    fn default_val(&self) -> f64 {
        match *self {
            WidthSpec::Num(v) | WidthSpec::Measured { default: v, .. } => v,
        }
    }

    fn max_val(&self) -> f64 {
        match *self {
            WidthSpec::Num(v) => v,
            WidthSpec::Measured { valid, default } => valid.map_or(default, |r| r[1]),
        }
    }
}

#[derive(Deserialize)]
struct StreetClass {
    width: Option<WidthSpec>,
    verge: Option<WidthSpec>,
}

#[derive(Deserialize)]
struct StreetDef {
    lane_width: WidthSpec,
    class: BTreeMap<String, StreetClass>,
}

#[derive(Clone, Copy)]
struct ClassWidths {
    width: f64,
    max_width: Option<f64>,
    verge: f64,
}

pub struct StreetWidths {
    pub lane_width: f64,
    pub default_width: f64,
    pub default_verge: f64,
    classes: BTreeMap<String, ClassWidths>,
}

impl StreetWidths {
    pub fn load() -> Result<Self> {
        let sd = crate::defs::load::<StreetDef>("concepts/street")?;
        let d = sd.class.get("default").ok_or_else(|| anyhow!("concepts/street: missing [class.default]"))?;
        let default_width = d.width.as_ref().ok_or_else(|| anyhow!("concepts/street: [class.default] missing width"))?.default_val();
        let default_verge = d.verge.as_ref().ok_or_else(|| anyhow!("concepts/street: [class.default] missing verge"))?.default_val();
        let mut classes = BTreeMap::new();
        for (k, v) in sd.class {
            if k != "default" {
                let width = v.width.as_ref().map_or(default_width, WidthSpec::default_val);
                let max_width = v.width.as_ref().map(WidthSpec::max_val);
                let verge = v.verge.as_ref().map_or(0.0, WidthSpec::default_val);
                classes.insert(k, ClassWidths { width, max_width, verge });
            }
        }
        Ok(StreetWidths { lane_width: sd.lane_width.default_val(), default_width, default_verge, classes })
    }

    pub fn half_and_verge(&self, class: &str, width: Option<f64>, lanes: Option<f64>) -> (f64, f64) {
        let resolved = if class.ends_with("_link") { "link" } else { class };
        let (cw, cv) = self.classes.get(resolved).map_or((self.default_width, self.default_verge), |c| (c.width, c.verge));
        let hw = width
            .filter(|v| (2.5..=60.0).contains(v))
            .map(|v| v * 0.5)
            .or_else(|| lanes.filter(|v| (1.0..=16.0).contains(v)).map(|v| v * 0.5 * self.lane_width))
            .unwrap_or(cw * 0.5);
        (hw, cv)
    }

    pub fn max_half(&self, class: &str) -> Option<f64> {
        let resolved = if class.ends_with("_link") { "link" } else { class };
        self.classes.get(resolved).and_then(|c| c.max_width).map(|w| w * 0.5)
    }

    pub fn edge_outer(&self, class: &str, lanes: Option<u32>, hw: [Option<f64>; 2], verge: [Option<f64>; 2], walk: [Option<f64>; 2]) -> f64 {
        let opt_max = |pair: [Option<f64>; 2]| pair.into_iter().flatten().reduce(f64::max);
        let (def_hw, def_vg) = self.half_and_verge(class, None, lanes.map(|l| l as f64));
        let hw = opt_max(hw).unwrap_or(def_hw);
        let vg = opt_max(verge).unwrap_or(def_vg);
        let wk = opt_max(walk).unwrap_or(0.0);
        hw + vg + wk
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_concepts_street_and_resolves_links_and_bounds() {
        crate::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let sw = StreetWidths::load().expect("concepts/street loads");
        assert!((sw.lane_width - 3.3).abs() < 1e-6);
        assert!((sw.default_width - 9.0).abs() < 1e-6);
        assert!((sw.default_verge - 1.5).abs() < 1e-6);
        assert_eq!(sw.half_and_verge("residential", None, None), (4.5, 1.8));
        assert_eq!(sw.half_and_verge("motorway_link", None, None), (3.0, 1.0));
        assert_eq!(sw.half_and_verge("unknown_class", None, None), (4.5, 1.5));
        assert_eq!(sw.max_half("residential"), Some(10.0));
        assert_eq!(sw.max_half("motorway_link"), Some(7.5));
        assert_eq!(sw.max_half("unknown_class"), None);
        let outer = sw.edge_outer("residential", Some(2), [Some(4.0), None], [None, None], [Some(1.5), None]);
        assert!((outer - (4.0 + 1.8 + 1.5)).abs() < 1e-6);
    }
}
