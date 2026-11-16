//! Preset places with extracts bundled in the binary (Overpass JSON under `data/`).
//! Files are the raw Overpass responses produced by `tools/fetch_presets.ps1` or
//! `mapgen fetch`; see `docs/maps/PROVENANCE.md`.

pub struct Preset {
    /// Stable name, also the `MapData::name` and the data file stem.
    pub name: &'static str,
    pub title: &'static str,
    pub lat: f64,
    pub lon: f64,
    pub data: &'static str,
}

pub const PRESETS: &[Preset] = &[
    Preset { name: "toronto-annex", title: "The Annex, Toronto", lat: 43.6700, lon: -79.4000, data: include_str!("../data/toronto-annex.json") },
    Preset { name: "london-hackney", title: "Hackney, London", lat: 51.5450, lon: -0.0553, data: include_str!("../data/london-hackney.json") },
    Preset { name: "melbourne-fitzroy", title: "Fitzroy, Melbourne", lat: -37.7985, lon: 144.9780, data: include_str!("../data/melbourne-fitzroy.json") },
    Preset { name: "newyork-parkslope", title: "Park Slope, New York", lat: 40.6710, lon: -73.9780, data: include_str!("../data/newyork-parkslope.json") },
    Preset { name: "berlin-prenzlauerberg", title: "Prenzlauer Berg, Berlin", lat: 52.5400, lon: 13.4150, data: include_str!("../data/berlin-prenzlauerberg.json") },
    Preset { name: "amsterdam-jordaan", title: "Jordaan, Amsterdam", lat: 52.3750, lon: 4.8830, data: include_str!("../data/amsterdam-jordaan.json") },
];

pub fn find(name: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.name == name)
}
