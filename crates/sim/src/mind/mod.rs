//! Minds: needs, threat and routines for people and animals alike. A mind perceives (sight and
//! hearing, defs/sim/senses.toml), is frightened or reacts to what it notices, and otherwise picks
//! the first activity of one table (defs/sim/mind.toml) whose conditions hold: flee, sleep, work,
//! drink, eat, garden, gather, roam, stay home. The table decides; the code only reads it. Bodies
//! go there with the one walker (crates/sim/src/body/nav.rs).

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
    /// awareness a household's person gains of an animal its camera saw (a phone alert)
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
    /// optional kingdom relationship filter: "same_kingdom" or "rival_kingdom"
    #[serde(default)]
    pub relation: Option<String>,
    /// only when the other body stands inside this body's own kingdom territory
    #[serde(default)]
    pub own_turf: bool,
}

static D: OnceLock<Def> = OnceLock::new();
pub fn def() -> &'static Def {
    map::defs::once(&D, "sim/mind")
}

/// where an activity takes a body
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    None,
    Point(Pt),
    /// a game layer thing (index into the run's things)
    Thing(usize),
    /// a dropped food morsel (index into the run's drops)
    Drop(usize),
    /// the kingdom's seat food cache
    Stash,
    /// inside a building
    Inside(usize),
}

/// what a mind is doing in reaction to another body
#[derive(Clone, Debug, PartialEq)]
pub struct Reaction {
    pub does: String,
    pub at: u32,
    pub until: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Mind {
    /// the activity row (index into the table), if any
    pub act: Option<usize>,
    pub target: Option<Target>,
    pub walker: Option<Walker>,
    /// the walk at a body it reacts to
    pub chase: Option<Walker>,
    /// when the stay at the target ends (s of game time); set on arrival
    pub until: Option<f64>,
    pub next_think: f64,
    /// awareness of other bodies by id
    pub aware: BTreeMap<u32, f64>,
    /// what frightens it now
    pub threat: Option<u32>,
    pub hide_until: f64,
    /// using its kind's defence until
    pub defence_until: f64,
    pub react: Option<Reaction>,
    /// a pet's or wild animal's nerve: below 0 it breaks off and retreats
    pub nerve: f64,
    /// point and expiry (s) of a same-kingdom rally call this body heard
    pub rally: Option<(Pt, f64)>,
    /// cooldown (s) before greeting another same-kingdom ally
    pub greet_until: f64,
    /// personal memory of other individuals by id: trust/familiarity in [-1.0, 1.0]
    pub memory: BTreeMap<u32, f64>,
    /// rival individual warned in a border stand-off, and until when (s) lingering escalates to chase
    pub warned: Option<(u32, f64)>,
    /// activity rows it gave up on, and until when it leaves each alone
    pub gave_up: BTreeMap<usize, f64>,
}

impl Mind {
    pub fn activity(&self) -> Option<&'static Activity> {
        self.act.map(|i| &def().activity[i])
    }
    /// the pose and prop to draw (render_figures keys)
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

/// whether a table's `who` list names this body: its kind, its resident role, "animal" (wild),
/// "person" or "*"
pub fn names(who: &[String], kind: &str, role: &str) -> bool {
    let wild = role.is_empty() && kind != traits::PERSON;
    who.iter().any(|w| w == "*" || w == kind || (!role.is_empty() && w == role) || (w == "animal" && wild) || (w == "person" && kind == traits::PERSON))
}
