
use std::sync::OnceLock;

#[derive(Clone, Debug)]
pub struct Census {
    pub code: String,
    pub source: String,
    pub size: [f32; 5],
    pub mean_size: f32,
    pub children: f32,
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

pub fn table() -> &'static [Census] {
    static T: OnceLock<Vec<Census>> = OnceLock::new();
    T.get_or_init(load)
}

pub fn country_at(lat: f64, lon: f64) -> &'static str {
    area::country_at(lat, lon).unwrap_or("EU")
}

pub fn at(lat: f64, lon: f64) -> &'static Census {
    let code = country_at(lat, lon);
    let t = table();
    t.iter().find(|c| c.code == code).or_else(|| t.iter().find(|c| c.code == "EU")).unwrap_or(&t[0])
}
