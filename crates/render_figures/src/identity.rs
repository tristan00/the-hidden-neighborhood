use crate::defs::{people, Kind};
use crate::math::interp;
use crate::random::Rng;
use crate::term::Params;
use crate::Spec;
use anyhow::{bail, Result};
use render_kit::Rgb;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default)]
pub struct Look {
    pub flags: BTreeSet<String>,
    pub colours: BTreeMap<String, Rgb>,
}

pub struct Body {
    pub scale: f64,
    pub mass: f64,
    pub params: Params,
    pub look: Look,
}

fn at_age(age: f64) -> (f64, f64, f64, f64, f64, f64) {
    let rows = &people().ages;
    let col = |f: &dyn Fn(&crate::defs::AgeRow) -> f64| interp(&rows.iter().map(|r| [r.age, f(r)]).collect::<Vec<_>>(), age);
    (col(&|r| r.m), col(&|r| r.f), col(&|r| r.head), col(&|r| r.leg), col(&|r| r.arm), col(&|r| r.bmi))
}

pub fn person(spec: &Spec) -> Result<Body> {
    let pe = people();
    let mut r = Rng::new(spec.seed, "person");
    let sexes: Vec<(&String, &crate::defs::Sex)> = pe.sex.iter().collect();
    let (sex_key, sex) = sexes[r.pick(&sexes.iter().map(|(_, s)| s.share).collect::<Vec<_>>())];
    let age = spec.age_years.max(0.0);
    let (hm, hf, head, leg, arm, bmi) = at_age(age);
    let median = if sex_key == "f" { hf } else { hm };
    let height = if spec.height_m > 0.0 { spec.height_m } else { median * (1.0 + pe.height_sd * r.normal()) };
    let mass = if spec.mass_kg > 0.0 { spec.mass_kg } else { bmi * height * height };
    let mut params: Params = sex.params.clone();
    params.insert("head".into(), head);
    params.insert("leg".into(), leg);
    params.insert("arm".into(), arm);
    params.insert("girth".into(), (mass / height.powi(3) / sex.rohrer).sqrt());
    let mut look = Look::default();
    look.flags.insert(format!("sex:{sex_key}"));
    let tone = (r.unit() * pe.skin.len() as f64) as usize;
    look.colours.insert("skin".into(), pe.skin[tone.min(pe.skin.len() - 1)]);
    let hairs: Vec<Rgb> = pe.hair.iter().filter(|h| (h.tones[0]..=h.tones[1]).contains(&tone)).map(|h| h.colour).collect();
    if hairs.is_empty() {
        bail!("defs/render/figures_people.toml: no hair colour is listed for skin tone {tone}");
    }
    let mut hair = hairs[(r.unit() * hairs.len() as f64) as usize % hairs.len()];
    if r.unit() < interp(&pe.grey, age) {
        hair = pe.grey_colour;
    }
    look.colours.insert("hair".into(), hair);
    look.colours.insert("brow".into(), hair);
    for (k, c) in &pe.features {
        look.colours.insert(k.clone(), *c);
    }
    let styles: Vec<&crate::defs::Style> = pe.styles.iter().filter(|s| age >= s.min_age).collect();
    if !styles.is_empty() {
        let w: Vec<f64> = styles.iter().map(|s| if sex_key == "f" { s.f } else { s.m }).collect();
        look.flags.insert(format!("hair:{}", styles[r.pick(&w)].name));
    }
    if sex_key == "m" && age >= pe.beard.min_age && r.unit() < pe.beard.share {
        look.flags.insert("beard".into());
    }
    if r.unit() < interp(&pe.glasses, age) {
        look.flags.insert("glasses".into());
    }
    Ok(Body { scale: height, mass, params, look })
}

pub fn animal(kind_key: &str, kind: &Kind, spec: &Spec) -> Result<Body> {
    if kind.length <= 0.0 || kind.mass <= 0.0 {
        bail!("defs/render/figures_kinds.toml: {kind_key} needs a length and a mass");
    }
    let mass = if spec.mass_kg > 0.0 { spec.mass_kg } else { kind.mass };
    let scale = kind.length * (mass / kind.mass).cbrt();
    let mut r = Rng::new(spec.seed, "coat");
    let mut look = Look::default();
    if !kind.coats.is_empty() {
        let coat = &kind.coats[(r.unit() * kind.coats.len() as f64) as usize % kind.coats.len()];
        look.colours = coat.clone();
    }
    Ok(Body { scale, mass, params: kind.params.clone(), look })
}
