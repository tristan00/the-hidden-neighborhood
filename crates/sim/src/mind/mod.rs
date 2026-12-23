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

fn default_telegraph_s() -> f64 {
    1.15
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThreatDef {
    pub pet_m: f64,
    pub leashed_m: f64,
    pub hide_s: f64,
    pub hide_person_s: f64,
    pub shun_h: f64,
    pub corner_m: f64,
    pub defence_s: f64,
    pub heard: f64,
    pub react_s: f64,
    pub reach_m: f64,
    pub camera: f64,
    pub notice: f64,
    #[serde(default = "default_telegraph_s")]
    pub telegraph_s: f64,
    pub look_s: f64,
    pub shoo_s: f64,
    pub habituate_s: f64,
    pub shoo_follow_m: f64,
    pub engage_gap_s: f64,
    pub rest_s: f64,
    pub cat_warn_s: f64,
    pub retreat_s: f64,
    pub outsized_ratio: f64,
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
    #[serde(default)]
    pub own_garden: bool,
}

static D: OnceLock<Def> = OnceLock::new();
pub fn def() -> &'static Def {
    map::defs::once(&D, "sim/mind")
}

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    None,
    Point(Pt),
    Tree(Pt),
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
    pub departure: Option<f64>,
    pub aware: BTreeMap<u32, f64>,
    pub threat: Option<u32>,
    pub hide_until: f64,
    pub defence_until: f64,
    pub react: Option<Reaction>,
    pub investigate: Option<(Pt, Option<usize>, f64)>,
    pub stomp_until: f64,
    pub telegraph_until: f64,
    pub nerve: f64,
    pub rally: Option<(Pt, f64)>,
    pub greet_until: f64,
    pub memory: BTreeMap<u32, f64>,
    pub warned: BTreeMap<u32, f64>,
    pub chase_blocked: Option<(u32, f64)>,
    pub gave_up: BTreeMap<usize, f64>,
    pub idle_pose: Option<&'static str>,
    pub bored: BTreeMap<u32, f64>,
    pub engaged: Option<Engaged>,
    pub forage_left: u8,
    pub rest_until: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Engaged {
    pub at: u32,
    pub since: f64,
    pub last: f64,
    pub from: Pt,
}

impl Mind {
    pub fn is_bored_of(&self, id: u32, now: f64) -> bool {
        self.bored.get(&id).is_some_and(|u| now < *u)
    }
    pub fn tire_of(&mut self, id: u32, now: f64, for_s: f64) {
        self.bored.retain(|_, u| now < *u);
        self.bored.insert(id, now + for_s);
        if self.engaged.is_some_and(|e| e.at == id) {
            self.engaged = None;
        }
    }
}

impl Mind {
    pub fn activity(&self) -> Option<&'static Activity> {
        self.act.map(|i| &def().activity[i])
    }
    pub fn pose(&self, now: f64) -> (&'static str, &'static str) {
        if now < self.telegraph_until {
            return ("hiss", "");
        }
        if let Some(r) = &self.react {
            if r.does == "wary" {
                return (if r.until - now > WARY_BACK_S { "look" } else { "recoil" }, "");
            }
            return (r.does_pose(), "");
        }
        if self.investigate.is_some_and(|(_, _, until)| now < until) {
            return ("look", "");
        }
        match self.activity() {
            Some(a) if self.until.is_some_and(|u| u > now) => {
                let pose = self.idle_pose.unwrap_or(a.pose.as_str());
                let prop = if self.idle_pose.is_some() {
                    if a.prop == "tote" { "tote" } else { "" }
                } else {
                    a.prop.as_str()
                };
                (pose, prop)
            }
            Some(a) if a.prop == "tote" => ("", "tote"),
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
            "bark" => "shoo",
            "chat" => "chat",
            "greet" => "greet",
            "recoil" => "recoil",
            "wait" => "look",
            "stalk" | "chase" => "",
            _ => "",
        }
    }
}

pub const RECOIL_S: f64 = 4.5;
pub const STARTLE_S: f64 = 0.6;
pub const WARY_S: f64 = 4.5;
pub const WARY_BACK_S: f64 = 1.0;

pub fn is_adult_role(role: &str) -> bool {
    matches!(role, "adult" | "commuter" | "home_worker" | "shift" | "at_home" | "student")
}

pub fn names(who: &[String], kind: &str, role: &str) -> bool {
    let wild = role.is_empty() && kind != traits::PERSON;
    who.iter().any(|w| {
        w == "*"
            || w == kind
            || (!role.is_empty() && w == role)
            || (w == "adult" && is_adult_role(role))
            || (w == "animal" && wild)
            || (w == "person" && kind == traits::PERSON)
    })
}
