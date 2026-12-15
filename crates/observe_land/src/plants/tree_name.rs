use anyhow::{bail, Result};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Default, Clone)]
#[serde(deny_unknown_fields)]
pub struct Traits {
    #[serde(default)]
    pub leaf: Option<String>,
    #[serde(default)]
    pub cycle: Option<String>,
    #[serde(default)]
    pub form: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Flora {
    pub forms: Vec<String>,
    cultivar: BTreeMap<String, Vec<String>>,
    genus: BTreeMap<String, Traits>,
    species: BTreeMap<String, Traits>,
    common: BTreeMap<String, BTreeMap<String, String>>,
}

#[derive(Default, Debug, PartialEq)]
pub struct Named {
    pub genus: String,
    pub species: String,
    pub leaf: String,
    pub cycle: String,
    pub form: String,
    pub form_from: String,
    pub from_common: bool,
}

fn norm(s: &str) -> String {
    s.to_lowercase().chars().map(|c| if c.is_alphanumeric() || c == '\'' { c } else { ' ' }).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Flora {
    pub fn load() -> Result<Flora> {
        let f: Flora = map::defs::load("flora")?;
        for (k, t) in f.genus.iter().chain(f.species.iter()) {
            if let Some(form) = &t.form {
                if !f.forms.contains(form) {
                    bail!("defs/flora.toml: {k} has form {form}, not one of {:?}", f.forms);
                }
            }
        }
        for (form, words) in &f.cultivar {
            if !f.forms.contains(form) {
                bail!("defs/flora.toml: cultivar words for unknown form {form}");
            }
            if words.iter().any(|w| w.is_empty()) {
                bail!("defs/flora.toml: an empty cultivar word for {form}");
            }
        }
        for t in f.common.values() {
            for (k, v) in t {
                let g = v.split_whitespace().next().unwrap_or("");
                if !f.genus.contains_key(g) {
                    bail!("defs/flora.toml: common name {k} -> {v}, whose genus is not in [genus]");
                }
            }
        }
        Ok(f)
    }

    fn genus_of(&self, w: &str) -> Option<&str> {
        self.genus.keys().find(|g| g.eq_ignore_ascii_case(w)).map(|g| g.as_str())
    }

    fn vernacular(&self, name: &str) -> Option<&str> {
        let n = norm(name);
        if n.is_empty() {
            return None;
        }
        let mut reads = vec![format!(" {n} ")];
        if let Some((head, rest)) = name.split_once(',') {
            reads.push(format!(" {} ", norm(&format!("{rest} {head}"))));
        }
        let mut best: Option<(usize, &str)> = None;
        for table in self.common.values() {
            for (phrase, bot) in table {
                let p = format!(" {} ", norm(phrase));
                if reads.iter().any(|r| r.contains(&p)) && best.is_none_or(|(l, _)| p.len() > l) {
                    best = Some((p.len(), bot.as_str()));
                }
            }
        }
        best.map(|b| b.1)
    }

    pub fn name(&self, species: &str, genus: &str, common: &str, cultivar: &str) -> Named {
        let mut out = Named::default();
        let species = species.trim();
        let first = species.split_whitespace().next().unwrap_or("");
        let stated_genus = genus.split_whitespace().next().and_then(|g| self.genus_of(g));
        let (g, full): (Option<&str>, String) = if let Some(g) = self.genus_of(first) {
            (Some(g), format!("{g}{}", &species[first.len()..]))
        } else if let Some(g) = stated_genus {
            let epithet = species.chars().next().is_some_and(|c| c.is_lowercase());
            (Some(g), if epithet { format!("{g} {species}") } else { g.to_string() })
        } else {
            match self.vernacular(common).or_else(|| self.vernacular(species)) {
                Some(bot) => {
                    out.from_common = true;
                    (bot.split_whitespace().next().and_then(|w| self.genus_of(w)), bot.to_string())
                }
                None => (None, String::new()),
            }
        };
        out.species = if full.is_empty() { species.to_string() } else { full };
        let Some(g) = g else { return out };
        out.genus = g.to_string();
        let gt = self.genus.get(g).cloned().unwrap_or_default();
        let key = norm(&out.species);
        let st = self.species.iter().filter(|(k, _)| {
            let k = norm(k);
            key == k || key.starts_with(&format!("{k} "))
        }).max_by_key(|(k, _)| k.len()).map(|(_, t)| t.clone()).unwrap_or_default();
        out.leaf = st.leaf.clone().or(gt.leaf.clone()).unwrap_or_default();
        out.cycle = st.cycle.clone().or(gt.cycle.clone()).unwrap_or_default();
        let words = format!("{} {}", out.species, cultivar).to_lowercase();
        let by_words = self.cultivar.iter().find(|(_, ws)| ws.iter().any(|w| words.contains(&w.to_lowercase()))).map(|(f, _)| f.clone());
        let palm = gt.form.as_deref() == Some("palm");
        (out.form, out.form_from) = match (st.form, by_words, gt.form) {
            (Some(f), _, _) => (f, "species".into()),
            (None, Some(f), _) if !palm => (f, "cultivar".into()),
            (None, _, Some(f)) => (f, "genus".into()),
            _ => (String::new(), String::new()),
        };
        out
    }
}
