use anyhow::{bail, Context, Result};
use map::game::GameLayer;
use sim::preset::StartPreset;
use sim::Spec;
use std::path::PathBuf;

#[derive(Default, Clone, Debug, PartialEq)]
pub struct Boot {
    pub load: Option<String>,
    pub kind: Option<String>,
    pub name: Option<String>,
    pub gender: Option<String>,
    pub preset: Option<StartPreset>,
    pub seed: Option<u64>,
    pub residents: Option<usize>,
    pub scenario: Option<PathBuf>,
}

impl Boot {
    pub fn parse(args: &[String]) -> Result<Boot> {
        let arg = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
        let name = arg("--name").and_then(|s| {
            let t = s.trim();
            (!t.is_empty()).then(|| t.to_string())
        });
        let gender = match arg("--gender") {
            Some(g) => match g.trim().to_ascii_lowercase().as_str() {
                "female" | "f" => Some("female".to_string()),
                "male" | "m" => Some("male".to_string()),
                other => bail!("--gender must be female or male, not {other}"),
            },
            None => None,
        };
        let preset = match arg("--preset") {
            Some(p) => match StartPreset::parse(&p) {
                Some(parsed) => Some(parsed),
                None => bail!("--preset must be one of {}, not {p}", sim::preset::ALL_NAMES.join(", ")),
            },
            None => None,
        };
        Ok(Boot {
            load: arg("--load"),
            kind: arg("--as"),
            name,
            gender,
            preset,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| (*x).to_string()).collect()
    }

    #[test]
    fn parses_identity_and_preset_flags() {
        let b = Boot::parse(&s(&[
            "us_s_0061",
            "--play",
            "--headless",
            "--as",
            "raccoon",
            "--name",
            "Bandit",
            "--gender",
            "female",
            "--preset",
            "warden_raid",
        ]))
        .expect("parse");
        assert_eq!(b.kind.as_deref(), Some("raccoon"));
        assert_eq!(b.name.as_deref(), Some("Bandit"));
        assert_eq!(b.gender.as_deref(), Some("female"));
        assert_eq!(b.preset, Some(StartPreset::WardenRaid));

        for &name in sim::preset::ALL_NAMES {
            let bp = Boot::parse(&s(&["map", "--preset", name])).expect("preset");
            assert_eq!(bp.preset.map(StartPreset::name), Some(name));
        }

        let m = Boot::parse(&s(&["map", "--gender", "Male"])).expect("gender");
        assert_eq!(m.gender.as_deref(), Some("male"));
    }

    #[test]
    fn rejects_invalid_gender_or_preset() {
        assert!(Boot::parse(&s(&["map", "--gender", "other"])).is_err());
        assert!(Boot::parse(&s(&["map", "--preset", "unknown_mode"])).is_err());
    }
}
