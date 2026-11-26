//! Named places: a stable name for a neighbourhood centre, described like any other location.

pub struct Preset {
    /// Stable name (`preset:NAME` on the command line).
    pub name: &'static str,
    pub title: &'static str,
    pub lat: f64,
    pub lon: f64,
}

pub const PRESETS: &[Preset] = &[
    Preset { name: "toronto-annex", title: "The Annex, Toronto", lat: 43.6700, lon: -79.4000 },
    Preset { name: "london-hackney", title: "Hackney, London", lat: 51.5450, lon: -0.0553 },
    Preset { name: "melbourne-fitzroy", title: "Fitzroy, Melbourne", lat: -37.7985, lon: 144.9780 },
    Preset { name: "newyork-parkslope", title: "Park Slope, New York", lat: 40.6710, lon: -73.9780 },
    Preset { name: "berlin-prenzlauerberg", title: "Prenzlauer Berg, Berlin", lat: 52.5400, lon: 13.4150 },
    Preset { name: "amsterdam-jordaan", title: "Jordaan, Amsterdam", lat: 52.3750, lon: 4.8830 },
];

pub fn find(name: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.name == name)
}
