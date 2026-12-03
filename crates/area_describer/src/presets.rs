use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Deserialize)]
pub struct Preset {
    pub name: String,
    pub title: String,
    pub lat: f64,
    pub lon: f64,
}

pub fn all() -> &'static [Preset] {
    static P: OnceLock<Vec<Preset>> = OnceLock::new();
    P.get_or_init(|| serde_json::from_str(include_str!("../models/presets.json")).expect("presets.json is valid JSON"))
}

pub fn find(name: &str) -> Option<&'static Preset> {
    all().iter().find(|p| p.name == name)
}
