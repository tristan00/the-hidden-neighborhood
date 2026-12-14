//! How a play run starts (GAM301): from the window's command line, a saved run to load
//! (`--load SLOT`), the body the player plays (`--as KIND`), the run's seed (`--seed N`), a cap on
//! the game layer's residents (`--residents N`) and a scenario's spec (`--scenario FILE`, a sim
//! Spec in JSON: its start, weather, bodies and routes). The place, its size and the hour are the
//! map's and the window's (`--when`, `--hour`); the camera starts on the player.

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

    /// the scenario's spec, or none
    pub fn scenario(&self) -> Result<Option<Spec>> {
        let Some(p) = &self.scenario else { return Ok(None) };
        let s = std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
        Ok(Some(serde_json::from_str(&s).with_context(|| format!("parsing {}", p.display()))?))
    }
}

/// keep the first `n` residents of the game layer's homes (in the layer's order)
pub fn cap_residents(layer: &mut GameLayer, n: usize) {
    let mut left = n;
    for h in &mut layer.homes {
        let keep = h.residents.len().min(left);
        h.residents.truncate(keep);
        left -= keep;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_play_options() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let b = Boot::parse(&s(&["m.json", "--load", "quick", "--as", "cat", "--seed", "7", "--residents", "20"])).unwrap();
        assert_eq!(b, Boot { load: Some("quick".into()), kind: Some("cat".into()), seed: Some(7), residents: Some(20), scenario: None });
        assert!(Boot::parse(&s(&["--seed", "x"])).is_err());
    }
}
