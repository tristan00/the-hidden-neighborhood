use crate::def;
use anyhow::Result;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct HumanDef {
    pub stature: f64,
    pub shoulder: f64,
    pub knee: f64,
    pub riser: f64,
    pub tread: f64,
    pub drop: f64,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct BodiesDef {
    pub human: HumanDef,
}

#[derive(Clone, Debug, Default)]
pub struct Body {
    pub name: String,
    pub width: f64,
    pub height: f64,
    pub step: f64,
    pub grade: f64,
    pub drop: f64,
    pub hop: f64,
    pub climbs: Vec<String>,
    pub wade: f64,
    pub swims: bool,
    pub jump: f64,
    pub roof_pitch: f64,
    pub can_fly: bool,
    pub fly_speed: f64,
    pub human: bool,
    pub drives: bool,
    pub crosses: Vec<String>,
}

impl Body {
    pub fn car(width: f64, height: f64, step: f64, crosses: &[String]) -> Body {
        Body { name: "car".into(), width, height, step, drop: step, drives: true, crosses: crosses.to_vec(), ..Default::default() }
    }
    pub fn climbs(&self, what: &str) -> bool {
        self.climbs.iter().any(|c| c == what)
    }
    pub fn person(h: &HumanDef, stature: f64) -> Body {
        Body {
            name: "person".into(),
            width: h.shoulder * stature,
            height: stature,
            step: h.riser,
            grade: h.riser / h.tread,
            drop: h.drop,
            hop: 0.0,
            climbs: vec![],
            wade: h.knee * stature,
            swims: false,
            jump: 0.0,
            roof_pitch: 0.0,
            can_fly: false,
            fly_speed: 0.0,
            human: true,
            drives: false,
            crosses: vec![],
        }
    }
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct SpeciesBody {
    pub squeeze_cm: f64,
    pub height_cm: f64,
    pub step_m: f64,
    pub drop_m: f64,
    pub hop_m: f64,
    pub jump_m: f64,
    #[serde(default)]
    pub climbs: Vec<String>,
    pub wade_m: f64,
    pub swims: bool,
    pub roof_pitch_deg: f64,
    #[serde(default)]
    pub can_fly: bool,
    #[serde(default)]
    pub fly_mps: f64,
}

pub const CM: f64 = 100.0;

impl SpeciesBody {
    pub fn body(&self, name: &str, grade: f64) -> Body {
        Body {
            name: name.into(),
            width: self.squeeze_cm / CM,
            height: self.height_cm / CM,
            step: self.step_m,
            grade,
            drop: self.drop_m,
            hop: self.hop_m,
            climbs: self.climbs.clone(),
            wade: self.wade_m,
            swims: self.swims,
            jump: self.jump_m,
            roof_pitch: self.roof_pitch_deg,
            can_fly: self.can_fly,
            fly_speed: self.fly_mps,
            human: false,
            drives: false,
            crosses: vec![],
        }
    }
}

pub fn all() -> Result<BTreeMap<String, Body>> {
    let b: BodiesDef = def("bodies")?;
    let mut out = BTreeMap::new();
    out.insert("person".to_string(), Body::person(&b.human, b.human.stature));
    let w = crate::wildlife::wd()?;
    for s in &w.species {
        out.insert(s.name.clone(), s.body.body(&s.name, w.grade));
    }
    Ok(out)
}

pub fn human() -> Result<HumanDef> {
    Ok(def::<BodiesDef>("bodies")?.human)
}
