//! Schedules: a weekday and a weekend day for every resident (by role, from the templates of
//! `defs/game/schedule.toml`, shifted by each person's chronotype), bins out the evening before
//! the waste day, gardening by tendency on long days, pets' days, and the street's visitors (shop
//! staff and shoppers by the stores' hours, passers-by on the walkways). Tendencies and the
//! reflexes the sim reads are drawn here too.

use crate::households::Country;
use crate::rng::Rng;
use crate::{def, households, plan, Ctx};
use anyhow::Result;
use map::game::{Act, Visitor};
use serde::Deserialize;
use std::collections::BTreeMap;

type Template = Vec<(f64, String, String)>;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct RoleDef {
    pub weekday: Template,
    pub weekend: Template,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct VisitorsDef {
    pub staff: usize,
    pub shoppers: usize,
    pub visit_h: f64,
    pub passers: usize,
    pub passer_hours: [f64; 2],
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ReflexDef {
    pub investigate_m: f64,
    pub chase_territorial: f64,
    pub dogs_chase: bool,
    pub cat_chase_length: f64,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ScheduleDef {
    pub chronotype_sd: f64,
    pub jitter: f64,
    pub gardener: f64,
    pub garden_daylight: f64,
    pub garden_before_sunset: f64,
    pub garden_h: f64,
    pub bins_out: f64,
    pub bins_in: f64,
    pub light_above_h: f64,
    pub warm_below_h: f64,
    pub role: BTreeMap<String, RoleDef>,
    pub cat_range_m: f64,
    pub sleep_rooms: Vec<String>,
    pub day_rooms: Vec<String>,
    pub cat_own_share: f64,
    pub tendencies: Vec<String>,
    pub shift: BTreeMap<String, BTreeMap<String, f64>>,
    pub reflex: ReflexDef,
    pub visitors: VisitorsDef,
}

pub fn sd() -> Result<ScheduleDef> {
    def("schedule")
}

fn day(t: &Template, shift: f64, jitter: f64, rng: &mut Rng, school: Option<[f64; 2]>) -> Vec<Act> {
    let mut out: Vec<Act> = vec![];
    let mut after_school = false;
    for (at, what, place) in t {
        let mut h = if *at <= 0.0 { 0.0 } else { (at + shift + rng.range(-jitter, jitter)).max(0.0) };
        if let Some(s) = school {
            if what == "school" {
                h = s[0];
                after_school = true;
            } else if after_school {
                h = s[1];
                after_school = false;
            }
        }
        if let Some(last) = out.last() {
            h = h.max(last.at);
        }
        out.push(Act { at: h, what: what.clone(), place: place.clone() });
    }
    out
}

/// an errand from home: at `at`, or when the person is next home; back to what they were doing
/// after `back_after` hours unless their next act starts sooner
fn insert(acts: &mut Vec<Act>, at: f64, what: &str, place: &str, back_after: f64) {
    let active = |t: f64, acts: &[Act]| acts.iter().rposition(|a| a.at <= t);
    let at = match active(at, acts) {
        Some(i) if acts[i].place != "home" => match acts.iter().skip(i + 1).find(|a| a.place == "home") {
            Some(a) => a.at,
            None => return,
        },
        _ => at,
    };
    let back = active(at, acts).map(|i| (acts[i].what.clone(), acts[i].place.clone()));
    let next = acts.iter().map(|a| a.at).filter(|t| *t > at).fold(f64::INFINITY, f64::min);
    acts.push(Act { at, what: what.into(), place: place.into() });
    if let Some((w, p)) = back.filter(|_| at + back_after < next) {
        acts.push(Act { at: at + back_after, what: w, place: p });
    }
    acts.sort_by(|a, b| a.at.total_cmp(&b.at));
}

pub fn run(c: &mut Ctx) -> Result<()> {
    let d = sd()?;
    let cal = plan::calendar(c.map, c.layer.seed)?;
    let census: Option<Country> = households::census(c.map)?;
    let school = census.as_ref().map(|k| k.school);
    let daylight = cal.sunset - cal.sunrise;
    let mut rng = Rng::new(c.layer.seed, "schedule");
    let nstores = c.layer.stores.len();
    // the rooms of each home where the map has the building's interior: (building, unit) -> room
    // kind -> route node
    let mut rooms: BTreeMap<(usize, Option<usize>), BTreeMap<String, usize>> = BTreeMap::new();
    for (ni, n) in c.layer.route.nodes.iter().enumerate().filter(|(_, n)| n.kind == "room") {
        let Some((ii, li, ri)) = room_of(&n.from) else { continue };
        let Some(int) = c.map.interiors.get(ii) else { continue };
        let Some(rm) = int.levels.get(li).and_then(|l| l.rooms.get(ri)) else { continue };
        rooms.entry((int.building, rm.unit)).or_default().entry(rm.kind.clone()).or_insert(ni);
    }
    for h in c.layer.homes.iter_mut() {
        let mut bins_done = false;
        for r in h.residents.iter_mut() {
            let Some(role) = d.role.get(&r.role) else { continue };
            for t in &d.tendencies {
                let v = rng.f64() + d.shift.get(&r.role).and_then(|s| s.get(t)).copied().unwrap_or(0.0);
                r.traits.insert(t.clone(), v.clamp(0.0, 1.0));
            }
            let shift = rng.normal() * d.chronotype_sd;
            let sch = if r.role == "child" { school } else { None };
            let mut week = [day(&role.weekday, shift, d.jitter, &mut rng, sch), day(&role.weekend, shift, d.jitter, &mut rng, None)];
            for acts in week.iter_mut() {
                for a in acts.iter_mut() {
                    if a.place == "store" {
                        a.place = if nstores > 0 { format!("store:{}", rng.below(nstores)) } else { "away".into() };
                    }
                    if a.place == "neighbours" && !rng.chance(1.0 - d.cat_own_share) {
                        a.place = "yard".into();
                    }
                }
            }
            if r.traits.get("gardener").copied().unwrap_or(0.0) > d.gardener && daylight >= d.garden_daylight && !h.garden.is_empty() {
                insert(&mut week[1], cal.sunset - d.garden_before_sunset, "garden", "garden", d.garden_h);
            }
            // the first adult takes the bins out the evening before the waste day
            if !bins_done && r.role != "child" && r.role != "dog" && r.role != "cat" {
                insert(&mut week[0], d.bins_in, "bins_in", "kerb", d.jitter);
                insert(&mut week[0], d.bins_out, "bins_out", "kerb", d.jitter);
                bins_done = true;
            }
            // at home in the home's own rooms: sleeping in a bedroom, else in the living room
            let own = rooms.get(&(h.building, Some(h.unit as usize))).or_else(|| rooms.get(&(h.building, None)));
            if let Some(own) = own {
                for a in week.iter_mut().flatten().filter(|a| a.place == "home") {
                    let want: &[String] = if a.what == "sleep" { &d.sleep_rooms } else { &d.day_rooms };
                    if let Some(n) = want.iter().find_map(|k| own.get(k)) {
                        a.place = format!("node:{n}");
                    }
                }
            }
            r.week = week;
        }
    }
    // the street's visitors
    let v = &d.visitors;
    let mut visitors = vec![];
    for (si, s) in c.layer.stores.iter().enumerate() {
        let w = crate::hours::parse(&s.hours);
        let span = |day: u32| -> Option<(f64, f64)> {
            let w = w.as_ref()?;
            let spans = &w[day.saturating_sub(1) as usize % w.len()];
            Some((spans.iter().map(|x| x.0).fold(f64::INFINITY, f64::min), spans.iter().map(|x| x.1).fold(f64::NEG_INFINITY, f64::max))).filter(|(a, b)| a < b)
        };
        let weekday = span(1);
        let weekend = span(cal.weekend.first().copied().unwrap_or(1));
        let shift_acts = |sp: Option<(f64, f64)>| sp.map(|(a, b)| vec![Act { at: 0.0, what: "away".into(), place: "away".into() }, Act { at: a, what: "work".into(), place: format!("store:{si}") }, Act { at: b, what: "away".into(), place: "away".into() }]).unwrap_or_default();
        for _ in 0..v.staff {
            visitors.push(Visitor { role: "staff".into(), store: Some(si), walkway: None, week: [shift_acts(weekday), shift_acts(weekend)] });
        }
        for _ in 0..v.shoppers {
            let mut visit = |sp: Option<(f64, f64)>| {
                sp.map(|(a, b)| {
                    let at = rng.range(a, (b - v.visit_h).max(a));
                    vec![Act { at: 0.0, what: "away".into(), place: "away".into() }, Act { at, what: "shop".into(), place: format!("store:{si}") }, Act { at: at + v.visit_h, what: "away".into(), place: "away".into() }]
                })
                .unwrap_or_default()
            };
            let week = [visit(weekday), visit(weekend)];
            visitors.push(Visitor { role: "shopper".into(), store: Some(si), walkway: None, week });
        }
    }
    for wi in 0..c.layer.roads.walkways.len() {
        for _ in 0..v.passers {
            let mut walk = || {
                let at = rng.range(v.passer_hours[0], v.passer_hours[1]);
                vec![Act { at: 0.0, what: "away".into(), place: "away".into() }, Act { at, what: "out".into(), place: format!("walkway:{wi}") }, Act { at: at + v.visit_h, what: "away".into(), place: "away".into() }]
            };
            let week = [walk(), walk()];
            visitors.push(Visitor { role: "passer".into(), store: None, walkway: Some(wi), week });
        }
    }
    c.layer.visitors = visitors;
    let r = &d.reflex;
    c.layer.reflexes = [("investigate_m", r.investigate_m), ("chase_territorial", r.chase_territorial), ("dogs_chase", if r.dogs_chase { 1.0 } else { 0.0 }), ("cat_chase_length", r.cat_chase_length)].into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    Ok(())
}

/// (interior, level, room) of a room node's `from` ("interior:i/l/room:r")
fn room_of(from: &str) -> Option<(usize, usize, usize)> {
    let rest = from.strip_prefix("interior:")?;
    let (il, r) = rest.split_once("/room:")?;
    let (i, l) = il.split_once('/')?;
    Some((i.parse().ok()?, l.parse().ok()?, r.parse().ok()?))
}

/// the clothing of the day from its length: light on long days, warm on short ones
pub fn clothing(d: &ScheduleDef, daylight: f64) -> &'static str {
    if daylight >= d.light_above_h {
        "light"
    } else if daylight <= d.warm_below_h {
        "warm"
    } else {
        "mid"
    }
}
