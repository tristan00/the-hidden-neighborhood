//! The test places (`defs/places.toml`): the one list every command, report and document uses.
//! PLAN.md carries the table `table()` prints, between the `places` markers; a test keeps them equal.

use crate::core::defs;
use anyhow::{Context, Result};
use serde::Deserialize;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct TestPlace {
    /// folder name under out/ and the name given to `--place`
    pub id: String,
    /// the neighbourhood, as the reverse geocoder names it
    pub name: String,
    pub city: String,
    pub country: String,
    /// what kind of place it is (what it tests)
    pub kind: String,
    pub lat: f64,
    pub lon: f64,
    /// street-photo services with daylight photos in the square (see verify/*.json), or empty
    pub photos: Vec<String>,
    /// why this square was chosen
    pub chosen: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    place: Vec<TestPlace>,
}

pub fn all() -> Result<Vec<TestPlace>> {
    Ok(defs::load::<Def>("places")?.place)
}

pub fn get(id: &str) -> Result<TestPlace> {
    let all = all()?;
    let ids: Vec<String> = all.iter().map(|p| p.id.clone()).collect();
    all.into_iter().find(|p| p.id == id).with_context(|| format!("no place {id} in defs/places.toml (places: {})", ids.join(", ")))
}

/// one of the 1,000 development sites (`defs/site_list.toml`, written by `tools/sample_sites.py`)
#[derive(Deserialize, Clone, Debug)]
pub struct Site {
    pub id: String,
    pub country: String,
    pub region: String,
    /// the area type it was drawn for
    #[serde(rename = "type")]
    pub kind: String,
    pub lat: f64,
    pub lon: f64,
}

#[derive(Deserialize)]
struct SiteList {
    site: Vec<Site>,
}

pub fn sites() -> Result<Vec<Site>> {
    Ok(defs::load::<SiteList>("site_list")?.site)
}

pub fn site(id: &str) -> Result<Site> {
    sites()?.into_iter().find(|p| p.id == id).with_context(|| format!("no site {id} in defs/site_list.toml"))
}

/// the places as a markdown table
pub fn table() -> Result<String> {
    let mut s = String::from("| id | neighbourhood | city | country | kind | centre | street photos | chosen |\n|---|---|---|---|---|---|---|---|\n");
    for p in all()? {
        let photos = if p.photos.is_empty() { "none".to_string() } else { p.photos.join(", ") };
        s += &format!("| {} | {} | {} | {} | {} | {}, {} | {} | {} |\n", p.id, p.name, p.city, p.country, p.kind, p.lat, p.lon, photos, p.chosen);
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_lists_the_test_places() {
        defs::init(&defs::test_root());
        let plan = std::fs::read_to_string(defs::root().join("PLAN.md")).unwrap();
        let (open, close) = ("<!-- places: `mapmaker places` -->\n", "<!-- /places -->");
        let a = plan.find(open).expect("PLAN.md has no places table") + open.len();
        let b = plan[a..].find(close).expect("PLAN.md places table is not closed") + a;
        assert_eq!(plan[a..b], table().unwrap(), "PLAN.md's places table differs from defs/places.toml: paste `mapmaker places` into it");
        let mut ids: Vec<String> = all().unwrap().into_iter().map(|p| p.id).collect();
        let n = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), n, "place ids repeat");
    }
}
