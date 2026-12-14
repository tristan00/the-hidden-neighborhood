//! Bodies: what a walker can get past. People from human proportions of their stature
//! (`defs/game/bodies.toml`), animals from their species row (`defs/game/wildlife.toml`). The grid,
//! the route graph and the checks ask the same body the same questions.

use crate::def;
use anyhow::Result;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct HumanDef {
    /// reference stature (m) for checks that ask about "a person"
    pub stature: f64,
    /// shoulder width as a share of stature
    pub shoulder: f64,
    /// knee height as a share of stature
    pub knee: f64,
    /// the highest step a person walks up unaided (m), and the shallowest tread
    pub riser: f64,
    pub tread: f64,
    /// height (m) a person drops down without climbing
    pub drop: f64,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct BodiesDef {
    pub human: HumanDef,
}

/// what a body can get past
#[derive(Clone, Debug, Default)]
pub struct Body {
    pub name: String,
    /// the narrowest gap (m) it squeezes through
    pub width: f64,
    /// standing height (m): under a solid higher than this it walks
    pub height: f64,
    /// the highest step (m) it walks up, and the steepest grade it walks
    pub step: f64,
    pub grade: f64,
    /// the highest drop (m) it jumps down
    pub drop: f64,
    /// the highest barrier (m) it gets over without climbing
    pub hop: f64,
    /// wall, tree, pipe, fence, roof: what it climbs
    pub climbs: Vec<String>,
    /// the deepest water (m) it wades, and whether it swims deeper
    pub wade: f64,
    pub swims: bool,
    /// the widest gap (m) it jumps across, and the steepest roof (degrees) it walks
    pub jump: f64,
    pub roof_pitch: f64,
    /// people keep out of other people's lots (`access`)
    pub human: bool,
    /// a vehicle: it keeps to drivable ground and passes vehicle gates, crossing public ground
    /// only of these walk classes
    pub drives: bool,
    pub crosses: Vec<String>,
}

impl Body {
    /// a car of a width and height that mounts a kerb up to `step` and crosses public ground of
    /// the walk classes `crosses` (kept in `climbs`)
    pub fn car(width: f64, height: f64, step: f64, crosses: &[String]) -> Body {
        Body { name: "car".into(), width, height, step, drop: step, drives: true, crosses: crosses.to_vec(), ..Default::default() }
    }
    pub fn climbs(&self, what: &str) -> bool {
        self.climbs.iter().any(|c| c == what)
    }
    /// a person of a stature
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
            // people in the game keep out of water deeper than their knees
            swims: false,
            jump: 0.0,
            roof_pitch: 0.0,
            human: true,
            drives: false,
            crosses: vec![],
        }
    }
}

/// the species table's body columns (`defs/game/wildlife.toml` [[species]])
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
            human: false,
            drives: false,
            crosses: vec![],
        }
    }
}

/// the reference person and every species' body, by name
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
