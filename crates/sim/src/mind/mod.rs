pub mod choose;
pub mod needs;
pub mod perceive;
pub mod traits;

use crate::body::nav::Walker;
use crate::geom::Pt;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub needs: needs::NeedsDef,
    pub threat: ThreatDef,
    pub roam: RoamDef,
    pub activity: Vec<Activity>,
    pub react: Vec<React>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThreatDef {
    pub pet_m: f64,
    pub hide_s: f64,
    pub shun_h: f64,
    pub corner_m: f64,
    pub defence_s: f64,
    pub heard: f64,
    pub react_s: f64,
    pub reach_m: f64,
    pub camera: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoamDef {
    pub radius_m: f64,
    pub rest_s: [f64; 2],
    pub retry_s: f64,
    pub yard_m: f64,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Activity {
    pub name: String,
    pub who: Vec<String>,
    pub when: String,
    #[serde(default)]
    pub hours: Option<[f64; 2]>,
    #[serde(default)]
    pub days: Option<Vec<u32>>,
    #[serde(default)]
    pub share: Option<f64>,
    #[serde(default)]
    pub dry: bool,
    #[serde(default)]
    pub need: String,
    #[serde(default)]
    pub at: f64,
    pub target: String,
    pub gait: String,
    pub pose: String,
    #[serde(default)]
    pub prop: String,
    pub secs: [f64; 2],
    #[serde(default)]
    pub away: bool,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct React {
    pub who: Vec<String>,
    pub to: Vec<String>,
    pub does: String,
    #[serde(default)]
    pub own_m: Option<f64>,
    #[serde(default)]
    pub relation: Option<String>,
    #[serde(default)]
    pub own_turf: bool,
}

static D: OnceLock<Def> = OnceLock::new();
pub fn def() -> &'static Def {
    map::defs::once(&D, "sim/mind")
}

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    None,
    Point(Pt),
    Thing(usize),
    Drop(usize),
    Stash,
    Inside(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reaction {
    pub does: String,
    pub at: u32,
    pub until: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Mind {
    pub act: Option<usize>,
    pub target: Option<Target>,
    pub walker: Option<Walker>,
    pub chase: Option<Walker>,
    pub until: Option<f64>,
    pub next_think: f64,
    pub aware: BTreeMap<u32, f64>,
    pub threat: Option<u32>,
    pub hide_until: f64,
    pub defence_until: f64,
    pub react: Option<Reaction>,
    pub nerve: f64,
    pub rally: Option<(Pt, f64)>,
    pub greet_until: f64,
    pub memory: BTreeMap<u32, f64>,
    pub warned: Option<(u32, f64)>,
    pub gave_up: BTreeMap<usize, f64>,
}

impl Mind {
    pub fn activity(&self) -> Option<&'static Activity> {
        self.act.map(|i| &def().activity[i])
    }
    pub fn pose(&self, now: f64) -> (&'static str, &'static str) {
        if let Some(r) = &self.react {
            return (r.does_pose(), "");
        }
        match self.activity() {
            Some(a) if self.until.is_some_and(|u| u > now) => (a.pose.as_str(), a.prop.as_str()),
            _ => ("", ""),
        }
    }
}

impl Reaction {
    fn does_pose(&self) -> &'static str {
        match self.does.as_str() {
            "shoo" => "shoo",
            "look" => "look",
            "warn" => "hiss",
            "greet" => "sniff",
            "stalk" | "chase" => "",
            _ => "",
        }
    }
}

pub fn names(who: &[String], kind: &str, role: &str) -> bool {
    let wild = role.is_empty() && kind != traits::PERSON;
    who.iter().any(|w| w == "*" || w == kind || (!role.is_empty() && w == role) || (w == "animal" && wild) || (w == "person" && kind == traits::PERSON))
}
