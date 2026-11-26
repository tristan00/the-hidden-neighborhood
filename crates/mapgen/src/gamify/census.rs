//! Who lives in a home, per country: household size, children, people over 65, dogs, cats and cars, from the
//! national statistics in `assets/data/households.ron` (each row names its sources). `people.rs` draws every
//! household from the row for the place; `mapgen audit` compares what it drew against the row.

use std::sync::OnceLock;

/// One country's row.
#[derive(Clone, Debug)]
pub struct Census {
    pub code: String,
    pub source: String,
    /// Share of households of 1, 2, 3, 4 and 5+ people.
    pub size: [f32; 5],
    pub mean_size: f32,
    /// Share with children under 18.
    pub children: f32,
    /// Share with someone 65 or over.
    pub senior: f32,
    pub dogs: f32,
    pub cats: f32,
    pub no_car: f32,
    pub second_car: f32,
}

fn load() -> Vec<Census> {
    let text = include_str!("../../../../assets/data/households.ron");
    let v = sim::ron::parse(text).expect("assets/data/households.ron is valid RON");
    let f = |r: &sim::ron::Value, k: &str| r.field(k).and_then(|x| x.as_f64()).unwrap_or_else(|| panic!("households.ron: {k} missing")) as f32;
    v.as_list()
        .expect("households.ron is a list")
        .iter()
        .map(|r| {
            let size: Vec<f32> = r.field("size").and_then(|x| x.as_list()).expect("households.ron: size").iter().map(|x| x.as_f64().unwrap_or(0.0) as f32).collect();
            let total: f32 = size.iter().sum::<f32>().max(1e-6);
            let mut s = [0.0; 5];
            for (i, x) in size.iter().take(5).enumerate() {
                s[i] = x / total;
            }
            Census {
                code: r.field("code").and_then(|x| x.as_str()).expect("households.ron: code").to_string(),
                source: r.field("source").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                size: s,
                mean_size: f(r, "mean_size"),
                children: f(r, "children"),
                senior: f(r, "senior"),
                dogs: f(r, "dogs"),
                cats: f(r, "cats"),
                no_car: f(r, "no_car"),
                second_car: f(r, "second_car"),
            }
        })
        .collect()
}

/// Every row of the table.
pub fn table() -> &'static [Census] {
    static T: OnceLock<Vec<Census>> = OnceLock::new();
    T.get_or_init(load)
}

/// The country a point lies in, for the countries the table has (coarse boxes; anything else is "EU").
pub fn country_at(lat: f64, lon: f64) -> &'static str {
    let canada = (lat >= 49.0 && lon < -52.0 && lon > -141.0)
        || ((43.55..49.0).contains(&lat) && (-83.0..-64.0).contains(&lon) && !(lat < 45.0 && lon > -76.3) && !(lat < 44.9 && lon < -79.9 && lon > -82.4))
        || ((42.0..43.55).contains(&lat) && (-83.0..-80.5).contains(&lon));
    if canada {
        return "CA";
    }
    if (24.0..49.5).contains(&lat) && (-125.0..-66.0).contains(&lon) {
        return "US";
    }
    if (-44.0..-10.0).contains(&lat) && (112.0..154.0).contains(&lon) {
        return "AU";
    }
    if (49.9..60.9).contains(&lat) && (-8.7..1.8).contains(&lon) && !(lat < 55.4 && lon < -5.4) {
        return "GB";
    }
    if (50.75..53.6).contains(&lat) && (3.35..7.2).contains(&lon) && !(lat < 51.5 && lon < 5.8 && lat < 51.25) {
        return "NL";
    }
    if (45.8..47.81).contains(&lat) && (5.95..10.5).contains(&lon) && !(lat > 47.6 && lon > 7.6 && lat > 47.7) {
        // Switzerland's box, less the German shore of the Rhine and Lake Constance.
        if !(lat > 47.56 && lon > 8.6 && lon < 9.6 && lat > 47.69) {
            return "CH";
        }
    }
    if (42.3..51.1).contains(&lat) && (-4.9..7.7).contains(&lon) && !(lat > 50.5 && lon > 2.4) && !(lat > 47.6 && lon > 7.3) {
        return "FR";
    }
    if (47.27..55.1).contains(&lat) && (5.86..15.05).contains(&lon) {
        return "DE";
    }
    "EU"
}

/// The row for a point (the EU row where the table has no row of its own).
pub fn at(lat: f64, lon: f64) -> &'static Census {
    let code = country_at(lat, lon);
    let t = table();
    t.iter().find(|c| c.code == code).or_else(|| t.iter().find(|c| c.code == "EU")).unwrap_or(&t[0])
}
