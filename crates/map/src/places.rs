use crate::defs;
use anyhow::{Context, Result};
use serde::Deserialize;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct TestPlace {
    pub id: String,
    pub name: String,
    pub city: String,
    pub country: String,
    pub kind: String,
    pub lat: f64,
    pub lon: f64,
    pub photos: Vec<String>,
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

#[derive(Deserialize, Clone, Debug)]
pub struct Site {
    pub id: String,
    pub country: String,
    pub region: String,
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

pub fn table() -> Result<String> {
    let mut s = String::from("| id | neighbourhood | city | country | kind | centre | street photos | chosen |\n|---|---|---|---|---|---|---|---|\n");
    for p in all()? {
        let photos = if p.photos.is_empty() { "none".to_string() } else { p.photos.join(", ") };
        s += &format!("| {} | {} | {} | {} | {} | {}, {} | {} | {} |\n", p.id, p.name, p.city, p.country, p.kind, p.lat, p.lon, photos, p.chosen);
    }
    Ok(s)
}
