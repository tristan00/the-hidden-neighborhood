use anyhow::{Context, Result};
use map::game::GameLayer;
use sim::Spec;
use std::path::PathBuf;

#[derive(Default, Debug, PartialEq)]
pub struct Boot {
    pub load: Option<String>,
    pub kind: Option<String>,
    pub seed: Option<u64>,
    pub residents: Option<usize>,
    pub scenario: Option<PathBuf>,
}

impl Boot {
    pub fn parse(args: &[String]) -> Result<Boot> {
        let arg = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
        Ok(Boot {
            load: arg("--load"),
            kind: arg("--as"),
            seed: arg("--seed").map(|s| s.parse()).transpose().context("--seed N")?,
            residents: arg("--residents").map(|s| s.parse()).transpose().context("--residents N")?,
            scenario: arg("--scenario").map(PathBuf::from),
        })
    }

    pub fn scenario(&self) -> Result<Option<Spec>> {
        let Some(p) = &self.scenario else { return Ok(None) };
        let s = std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
        Ok(Some(serde_json::from_str(&s).with_context(|| format!("parsing {}", p.display()))?))
    }
}

pub fn cap_residents(layer: &mut GameLayer, n: usize) {
    let mut left = n;
    for h in &mut layer.homes {
        let keep = h.residents.len().min(left);
        h.residents.truncate(keep);
        left -= keep;
    }
}
