use crate::rng::{apportion, Rng};
use crate::{def, Ctx};
use anyhow::Result;
use map::game::Resident;
use map::schema::Map;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Country {
    pub size: Vec<f64>,
    pub size5: f64,
    pub children: f64,
    pub seniors: f64,
    pub dogs: f64,
    pub cats: f64,
    pub cars: [f64; 2],
    pub roles: BTreeMap<String, f64>,
    pub students: f64,
    pub student_age: u32,
    pub school: [f64; 2],
    pub weekend: Vec<u32>,
    pub apartment_m2: f64,
    pub names: Vec<Names>,
    pub dog_names: Vec<String>,
    pub cat_names: Vec<String>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Names {
    pub from: u32,
    pub male: Vec<String>,
    pub female: Vec<String>,
}

fn name(rng: &mut Rng, k: &Country, born: u32, male: bool) -> String {
    let Some(band) = k.names.iter().rev().find(|n| n.from <= born).or(k.names.first()) else { return String::new() };
    let pool = if male { &band.male } else { &band.female };
    pool.get(rng.below(pool.len())).cloned().unwrap_or_default()
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct AdultHeight {
    pub male: f64,
    pub female: f64,
    pub sd: f64,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Ages {
    pub adult: [u32; 2],
    pub senior: [u32; 2],
    pub child: [u32; 2],
    pub child_height: Vec<(f64, f64)>,
    pub adult_height: AdultHeight,
    pub walk: Vec<(f64, f64)>,
    pub run_of_walk: f64,
    pub male_share: f64,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Regime {
    pub size: Vec<f64>,
    pub size5: f64,
    pub children: f64,
    pub seniors: f64,
    pub dogs: f64,
    pub cats: f64,
    pub cars: [f64; 2],
    pub roles: BTreeMap<String, f64>,
    pub students: f64,
    pub student_age: u32,
    pub apartment_m2: f64,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct CensusDef {
    pub tilt_max: f64,
    pub global: Country,
    #[serde(default)]
    pub regime: BTreeMap<String, Regime>,
    pub country: BTreeMap<String, Country>,
    pub ages: Ages,
}

const HOUSEHOLD_SIZE: &str = "household_size";
const CHILDREN: &str = "children_share";
const SENIORS: &str = "seniors_share";
const NO_CAR: &str = "no_car_share";
const TWO_CARS: &str = "two_cars_share";
const OWNERS: &str = "owner_share";

fn tilt(p: &[f64], top: f64, mean: f64, tilt_max: f64) -> Vec<f64> {
    let x: Vec<f64> = (1..=p.len()).map(|s| if s == p.len() { top } else { s as f64 }).collect();
    let at = |t: f64| -> (Vec<f64>, f64) {
        let w: Vec<f64> = p.iter().zip(&x).map(|(pi, xi)| pi * (t * xi).exp()).collect();
        let sum: f64 = w.iter().sum();
        let w: Vec<f64> = w.iter().map(|v| v / sum).collect();
        let m = w.iter().zip(&x).map(|(wi, xi)| wi * xi).sum();
        (w, m)
    };
    let (mut lo, mut hi) = (-tilt_max, tilt_max);
    loop {
        let mid = (lo + hi) / 2.0;
        if mid <= lo || mid >= hi {
            break;
        }
        if at(mid).1 < mean {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    at((lo + hi) / 2.0).0
}

pub fn census(map: &Map) -> Result<Option<Country>> {
    let d: CensusDef = def("census")?;
    let mut out = d.global.clone();
    let reg = map.meta.fabric.demographic_regime.as_deref().and_then(|r| d.regime.get(r));
    if let Some(r) = reg {
        out.size = r.size.clone();
        out.size5 = r.size5;
        out.children = r.children;
        out.seniors = r.seniors;
        out.dogs = r.dogs;
        out.cats = r.cats;
        out.cars = r.cars;
        out.roles = r.roles.clone();
        out.students = r.students;
        out.student_age = r.student_age;
        out.apartment_m2 = r.apartment_m2;
    }
    let code = sources::countries::at(map.meta.lat, map.meta.lon)?;
    if let Some(c) = code.and_then(|id| d.country.get(&id)) {
        if reg.is_none() {
            out.size = c.size.clone();
            out.size5 = c.size5;
            out.children = c.children;
            out.seniors = c.seniors;
            out.dogs = c.dogs;
            out.cats = c.cats;
            out.cars = c.cars;
            out.roles = c.roles.clone();
            out.students = c.students;
            out.student_age = c.student_age;
            out.apartment_m2 = c.apartment_m2;
        }
        out.school = c.school;
        out.weekend = c.weekend.clone();
        out.names = c.names.clone();
        out.dog_names = c.dog_names.clone();
        out.cat_names = c.cat_names.clone();
    }
    if let Some((m2, _)) = map.meta.rates.get("dwelling_m2") {
        if *m2 > 0.0 {
            out.apartment_m2 = *m2;
        }
    }
    Ok(Some(out))
}

pub fn interp(t: &[(f64, f64)], x: f64) -> f64 {
    match t.iter().position(|(a, _)| *a >= x) {
        Some(0) => t[0].1,
        Some(i) => {
            let ((x0, y0), (x1, y1)) = (t[i - 1], t[i]);
            y0 + (y1 - y0) * (x - x0) / (x1 - x0)
        }
        None => t.last().map(|v| v.1).unwrap_or(0.0),
    }
}

fn person(rng: &mut Rng, a: &Ages, role: &str, age: u32) -> Resident {
    let male = rng.chance(a.male_share);
    let adult = if male { a.adult_height.male } else { a.adult_height.female };
    let grown = a.child_height.last().map(|v| v.0).unwrap_or(0.0);
    let base = if (age as f64) < grown { interp(&a.child_height, age as f64) } else { adult };
    let height = base + rng.normal() * a.adult_height.sd * if (age as f64) < grown { base / adult } else { 1.0 };
    let walk = interp(&a.walk, age as f64);
    Resident { role: role.into(), name: String::new(), age, sex: if male { "male".into() } else { "female".into() }, height, walk, run: walk * a.run_of_walk, driver: false, traits: BTreeMap::new(), week: Default::default() }
}

fn age_in(rng: &mut Rng, band: [u32; 2]) -> u32 {
    band[0] + rng.below((band[1] - band[0] + 1) as usize) as u32
}

pub fn run(c: &mut Ctx, census: Option<Country>) -> Result<()> {
    let Some(mut k) = census else {
        c.note("households", "census", "no national household table in defs/game/census.toml covers this place's country: homes have no residents");
        return Ok(());
    };
    if let Some((mean, by)) = c.map.meta.rates.get(HOUSEHOLD_SIZE) {
        let tilt_max = def::<CensusDef>("census")?.tilt_max;
        k.size = tilt(&k.size, k.size5, *mean, tilt_max);
        c.note("households", "household size", &format!("national shares tilted to a mean of {mean:.2} persons ({by})"));
    }
    let rates = &c.map.meta.rates;
    let mut notes = vec![];
    let [no_car, two_cars] = &mut k.cars;
    for (key, field) in [(CHILDREN, &mut k.children), (SENIORS, &mut k.seniors), (NO_CAR, no_car), (TWO_CARS, two_cars)] {
        if let Some((v, by)) = rates.get(key) {
            *field = v.clamp(0.0, 1.0);
            notes.push(format!("{key} {v:.3} ({by})"));
        }
    }
    let owners = rates.get(OWNERS).map(|(v, _)| v.clamp(0.0, 1.0));
    for n in notes {
        c.note("households", "national figure replaced by the place's model", &n);
    }
    let a = def::<CensusDef>("census")?.ages;
    let mut rng = Rng::new(c.layer.seed, "households");
    let year: u32 = crate::plan::pd()?.start.get(..crate::plan::YEAR_DIGITS).and_then(|y| y.parse().ok()).unwrap_or(0);
    let n = c.layer.homes.len();
    let counts = apportion(n, &k.size);
    let mut sizes: Vec<usize> = counts.iter().enumerate().flat_map(|(i, m)| std::iter::repeat_n(i + 1, *m)).collect();
    let mut order: Vec<usize> = (0..n).collect();
    let area = |h: &map::game::Home| {
        let b = &c.map.buildings[h.building];
        let units = c.layer.homes.iter().filter(|o| o.building == h.building).count().max(1) as f64;
        b.rings.first().map(|r| crate::homes::ring_area(r)).unwrap_or(0.0) * b.levels.max(1.0) / units
    };
    let areas: Vec<f64> = c.layer.homes.iter().map(area).collect();
    rng.shuffle(&mut order);
    order.sort_by(|x, y| areas[*y].total_cmp(&areas[*x]));
    sizes.sort_by(|x, y| y.cmp(x));
    let top = k.size.len();
    let persons = |s: usize| if s == top { k.size5 } else { s as f64 };
    let total: f64 = k.size.iter().enumerate().map(|(i, sh)| sh * persons(i + 1)).sum();
    let third: f64 = k.size.iter().enumerate().map(|(i, sh)| sh * (persons(i + 1) - 2.0).max(0.0)).sum();
    let small: f64 = k.size.iter().enumerate().take(2).map(|(i, sh)| sh * persons(i + 1)).sum();
    let p_child = (k.children * total / third.max(f64::MIN_POSITIVE)).min(1.0);
    let p_senior = (k.seniors * total / small.max(f64::MIN_POSITIVE)).min(1.0);
    let roles: Vec<(&String, f64)> = k.roles.iter().map(|(r, v)| (r, *v)).collect();
    let role_w: Vec<f64> = roles.iter().map(|r| r.1).collect();
    for (home, size) in order.into_iter().zip(sizes) {
        let size = if size == top { (k.size5 + rng.range(-0.5, 0.5)).round() as usize } else { size };
        let mut res = vec![];
        let seniors = size <= 2 && rng.chance(p_senior);
        for i in 0..size {
            let r = if i >= 2 && rng.chance(p_child) {
                let age = age_in(&mut rng, a.child);
                person(&mut rng, &a, "child", age)
            } else if seniors {
                let age = age_in(&mut rng, a.senior);
                person(&mut rng, &a, "senior", age)
            } else {
                let age = age_in(&mut rng, a.adult);
                let role = if age < k.student_age && rng.chance(k.students) { "student".to_string() } else { roles[rng.weighted(&role_w).unwrap_or(0)].0.clone() };
                person(&mut rng, &a, &role, age)
            };
            res.push(r);
        }
        let cars = if rng.chance(k.cars[0]) {
            0
        } else if rng.chance(k.cars[1] / (1.0 - k.cars[0]).max(f64::MIN_POSITIVE)) {
            2
        } else {
            1
        };
        let mut drivers = 0;
        for r in res.iter_mut().filter(|r| r.role != "child") {
            if drivers < cars {
                r.driver = true;
                drivers += 1;
            }
        }
        for r in res.iter_mut() {
            r.name = name(&mut rng, &k, year.saturating_sub(r.age), r.sex == "male");
        }
        if rng.chance(k.dogs) {
            let name = k.dog_names.get(rng.below(k.dog_names.len())).cloned().unwrap_or_default();
            res.push(Resident { role: "dog".into(), name, ..Default::default() });
        }
        if rng.chance(k.cats) {
            let name = k.cat_names.get(rng.below(k.cat_names.len())).cloned().unwrap_or_default();
            res.push(Resident { role: "cat".into(), name, ..Default::default() });
        }
        let h = &mut c.layer.homes[home];
        h.residents = res;
        h.cars = cars as u32;
        h.filled.extend(["residents".to_string(), "cars".to_string()]);
        if let Some(p) = owners {
            h.owner = Some(rng.chance(p));
            h.filled.push("owner".to_string());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::game::{GameLayer, Home};
    use map::ledger::Ledger;
    use map::schema::{Building, Meta};

    #[test]
    fn non_whitelist_countries_populate_residents_via_regime_rates_and_global_baseline() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let sites = [
            ("EST", 59.437, 24.7536, Some("dense_urban_singles")),
            ("JPN", 35.680, 139.765, Some("aging_town")),
            ("CAN", 43.680, -79.413, Some("family_suburban")),
            ("ITA", 41.902, 12.496, None),
            ("IRL", 53.349, -6.260, Some("mixed_residential")),
            ("NZL", -41.286, 174.776, None),
        ];
        for (tag, lat, lon, reg) in sites {
            let mut map = Map {
                meta: Meta { lat, lon, half_size: 100.0, ..Default::default() },
                buildings: vec![Building {
                    id: 0,
                    class: "apartments".into(),
                    levels: 3.0,
                    rings: vec![vec![[0.0, 0.0], [15.0, 0.0], [15.0, 12.0], [0.0, 12.0], [0.0, 0.0]]],
                    ..Default::default()
                }],
                ..Default::default()
            };
            map.meta.fabric.demographic_regime = reg.map(str::to_string);
            map.meta.rates.insert("household_size".into(), (2.1, "census".into()));
            let c = census(&map).unwrap().expect("global/regime baseline must never hard-stop");
            let mut layer = GameLayer {
                seed: 42,
                homes: vec![Home { unit: 0, building: 0, ..Default::default() }, Home { unit: 1, building: 0, ..Default::default() }],
                ..Default::default()
            };
            let mut ledger = Ledger::default();
            let mut ctx = Ctx { map: &map, layer: &mut layer, ledger: &mut ledger, grid: None };
            run(&mut ctx, Some(c)).unwrap();
            assert!(!layer.homes[0].residents.is_empty(), "{tag} home 0 has no residents");
            assert!(!layer.homes[1].residents.is_empty(), "{tag} home 1 has no residents");
        }
    }
}
