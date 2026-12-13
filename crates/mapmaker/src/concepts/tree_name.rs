//! A tree's name read botanically: its genus and species from a botanical name (OSM species/taxon,
//! an inventory's botanical field), else from a common name through the vernacular table, then its
//! leaf type, leaf cycle and crown form from `defs/flora.toml` (species over cultivar words over genus).
//! Not a concept: the tree concept calls it.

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
    /// form -> words in a cultivar or species name
    cultivar: BTreeMap<String, Vec<String>>,
    genus: BTreeMap<String, Traits>,
    species: BTreeMap<String, Traits>,
    /// language -> vernacular phrase -> botanical name
    common: BTreeMap<String, BTreeMap<String, String>>,
}

/// what a tree's names resolve to
#[derive(Default, Debug, PartialEq)]
pub struct Named {
    pub genus: String,
    /// "Genus epithet ..." when known botanically, else the name as given
    pub species: String,
    pub leaf: String,
    pub cycle: String,
    pub form: String,
    /// where the form came from: species, cultivar or genus
    pub form_from: String,
    /// the genus came from a common name through the vernacular table
    pub from_common: bool,
}

fn norm(s: &str) -> String {
    s.to_lowercase().chars().map(|c| if c.is_alphanumeric() || c == '\'' { c } else { ' ' }).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Flora {
    pub fn load() -> Result<Flora> {
        let f: Flora = crate::core::defs::load("flora")?;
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

    /// the genus key of a word, case-insensitive
    fn genus_of(&self, w: &str) -> Option<&str> {
        self.genus.keys().find(|g| g.eq_ignore_ascii_case(w)).map(|g| g.as_str())
    }

    /// the botanical name a common name denotes: the longest vernacular phrase in it (as whole words)
    fn vernacular(&self, name: &str) -> Option<&str> {
        let n = norm(name);
        if n.is_empty() {
            return None;
        }
        // "Maple, Red" is also "Red Maple"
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

    /// resolve a tree's names: botanical species, genus, common name and cultivar, any of them empty
    pub fn name(&self, species: &str, genus: &str, common: &str, cultivar: &str) -> Named {
        let mut out = Named::default();
        let species = species.trim();
        // a botanical name starts with its genus; an inventory may give the genus and the epithet apart
        let first = species.split_whitespace().next().unwrap_or("");
        let stated_genus = genus.split_whitespace().next().and_then(|g| self.genus_of(g));
        let (g, full): (Option<&str>, String) = if let Some(g) = self.genus_of(first) {
            (Some(g), format!("{g}{}", &species[first.len()..]))
        } else if let Some(g) = stated_genus {
            // the species field holds the epithet alone (lower case), or a common name
            let epithet = species.chars().next().is_some_and(|c| c.is_lowercase());
            (Some(g), if epithet { format!("{g} {species}") } else { g.to_string() })
        } else {
            // a common name: in its own field, or in the species field (OSM species:en, inventories)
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
        // the longest species key the name starts with (a key is "Genus epithet")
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
            // a palm has no cultivar of another form
            (None, Some(f), _) if !palm => (f, "cultivar".into()),
            (None, _, Some(f)) => (f, "genus".into()),
            _ => (String::new(), String::new()),
        };
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flora() -> Flora {
        crate::core::defs::init(&crate::core::defs::test_root());
        Flora::load().unwrap()
    }

    #[test]
    fn botanical_names() {
        let f = flora();
        let n = f.name("Platanus x acerifolia", "", "", "");
        assert_eq!((n.genus.as_str(), n.leaf.as_str(), n.cycle.as_str(), n.form.as_str(), n.form_from.as_str()), ("Platanus", "broadleaved", "deciduous", "round", "genus"));
        let n = f.name("quercus ilex", "", "", "");
        assert_eq!((n.genus.as_str(), n.cycle.as_str()), ("Quercus", "evergreen"));
        let n = f.name("Pinus pinea", "", "", "");
        assert_eq!((n.form.as_str(), n.form_from.as_str()), ("spreading", "species"));
        // genus and epithet in separate fields
        let n = f.name("palustris", "Quercus", "", "");
        assert_eq!((n.species.as_str(), n.form.as_str()), ("Quercus palustris", "conical"));
        // cultivar words
        let n = f.name("Carpinus betulus 'Fastigiata'", "", "", "");
        assert_eq!((n.form.as_str(), n.form_from.as_str()), ("columnar", "cultivar"));
        let n = f.name("Washingtonia robusta", "", "", "");
        assert_eq!(n.form, "palm");
    }

    #[test]
    fn common_names() {
        let f = flora();
        assert_eq!(f.name("", "", "Maple, Red", "").genus, "Acer");
        assert_eq!(f.name("", "", "Arborvitae, Eastern (White Cedar)", "").genus, "Thuja");
        assert_eq!(f.name("", "", "Oak, Pin", "").form, "conical");
        assert_eq!(f.name("", "", "Sycamore, American", "").genus, "Platanus");
        assert_eq!(f.name("", "", "Sycamore", "").genus, "");
        assert_eq!(f.name("Pin parasol", "", "", "").form, "spreading");
        assert_eq!(f.name("", "", "Mountain Ash", "").genus, "Sorbus");
        assert_eq!(f.name("", "", "Ash, Green", "").genus, "Fraxinus");
        assert!(f.name("", "", "Maple, Red", "").from_common);
        // unknown
        assert_eq!(f.name("Vacant site", "", "", ""), Named { species: "Vacant site".into(), ..Default::default() });
    }
}
