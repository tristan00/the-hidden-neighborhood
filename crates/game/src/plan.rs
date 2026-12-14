//! The plan: the seed, when the game starts (local solar time, from the place's longitude), the
//! first day's sunrise and sunset, the weekend and the waste-collection day, how people dress,
//! where a player starts, and which operations the place offers (those whose targets it has).
//! Values: `defs/game/plan.toml`.

use crate::grid::pass::{clear_spot, Walker};
use crate::rng::Rng;
use crate::{access, body, def, households, path, schedule, Ctx};
use anyhow::{Context, Result};
use map::game::{Operation, Plan};
use map::schema::Map;
use map::units::{DEG_TURN, HOURS_PER_DAY, MIN_PER_HOUR};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct OpDef {
    pub name: String,
    pub targets: Vec<String>,
    pub roles: Vec<String>,
    pub night_only: bool,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct PlanDef {
    pub seed: u64,
    pub start: String,
    pub days: u32,
    pub horizon_deg: f64,
    pub search_min: f64,
    /// a date and its ISO weekday, from which every other date's weekday is counted
    pub weekday_anchor: (String, u32),
    pub operation: Vec<OpDef>,
}

/// an ISO 8601 date starts with its four-digit year
pub const YEAR_DIGITS: usize = 4;

pub fn pd() -> Result<PlanDef> {
    def("plan")
}

pub fn seed() -> Result<u64> {
    Ok(pd()?.seed)
}

/// what the schedules need of the calendar
pub struct Calendar {
    pub start: String,
    pub days: u32,
    pub sunrise: f64,
    pub sunset: f64,
    pub weekend: Vec<u32>,
    pub waste_day: u32,
    pub waste_day_from: String,
    /// ISO weekday and hour of the start
    pub day: u32,
    pub hour: f64,
}

fn ymd(s: &str) -> Option<(i64, u32, u32)> {
    let mut d = s.get(..s.find('T').unwrap_or(s.len()))?.split('-');
    Some((d.next()?.parse().ok()?, d.next()?.parse().ok()?, d.next()?.parse().ok()?))
}

/// days from 1 January of year 0 of the proleptic Gregorian calendar
fn day_number(y: i64, m: u32, d: u32) -> i64 {
    let before: i64 = (0..y).map(|yy| map::calendar::year_days(yy) as i64).sum();
    before + map::calendar::month_days(y)[..m as usize - 1].iter().map(|x| *x as i64).sum::<i64>() + d as i64
}

/// the ISO weekday (1 Monday .. 7 Sunday) of a date
pub fn weekday(p: &PlanDef, date: &str) -> Result<u32> {
    let (y, m, d) = ymd(date).with_context(|| format!("date {date}"))?;
    let (ay, am, ad) = ymd(&p.weekday_anchor.0).context("defs/game/plan.toml weekday_anchor")?;
    let week = crate::hours::DAYS.len() as i64;
    let off = (day_number(y, m, d) - day_number(ay, am, ad)).rem_euclid(week);
    Ok(((p.weekday_anchor.1 as i64 - 1 + off) % week + 1) as u32)
}

/// sunrise and sunset (local solar hours) on a date at the map's place
fn sun(map: &Map, p: &PlanDef, date: &str) -> (f64, f64) {
    let hours_per_deg = HOURS_PER_DAY / DEG_TURN;
    let off = map.meta.lon * hours_per_deg;
    let sign = if off < 0.0 { '-' } else { '+' };
    let (oh, om) = (off.abs().floor(), ((off.abs() - off.abs().floor()) * MIN_PER_HOUR).round());
    let day = date.get(..date.find('T').unwrap_or(date.len())).unwrap_or(date);
    let up = |h: f64| {
        let (hh, mm) = (h.floor(), ((h - h.floor()) * MIN_PER_HOUR).floor());
        let s = format!("{day} {hh:02}:{mm:02}:00{sign}{oh:02}:{om:02}");
        map::sun::elevation(&s, map.meta.lat, map.meta.lon).is_some_and(|e| e > p.horizon_deg)
    };
    let step = p.search_min / MIN_PER_HOUR;
    let n = (HOURS_PER_DAY / step) as usize;
    let hs: Vec<f64> = (0..n).map(|i| i as f64 * step).collect();
    let rise = hs.iter().copied().find(|h| up(*h)).unwrap_or(0.0);
    let set = hs.iter().copied().rev().find(|h| up(*h)).map(|h| h + step).unwrap_or(HOURS_PER_DAY);
    (rise, set)
}

pub fn calendar(map: &Map, seed: u64) -> Result<Calendar> {
    let p = pd()?;
    let (sunrise, sunset) = sun(map, &p, &p.start);
    let census = households::census(map)?;
    let weekend = census.as_ref().map(|k| k.weekend.clone()).unwrap_or_default();
    // no waste-collection source is a manifest: the day is drawn among the working days, filled
    let mut rng = Rng::new(seed, "plan/waste_day");
    let work: Vec<u32> = (1..=crate::hours::DAYS.len() as u32).filter(|d| !weekend.contains(d)).collect();
    let waste_day = work.get(rng.below(work.len())).copied().unwrap_or(1);
    let day = weekday(&p, &p.start)?;
    let hour = p.start.split('T').nth(1).and_then(|t| t.split_once(':')).and_then(|(h, m)| Some(h.parse::<f64>().ok()? + m.parse::<f64>().ok()? / MIN_PER_HOUR)).unwrap_or(0.0);
    Ok(Calendar { start: p.start.clone(), days: p.days, sunrise, sunset, weekend, waste_day, waste_day_from: "filled".into(), day, hour })
}

pub fn run(c: &mut Ctx) -> Result<()> {
    let p = pd()?;
    let cal = calendar(c.map, c.layer.seed)?;
    let mut have: BTreeMap<&str, usize> = BTreeMap::new();
    for t in &c.layer.things {
        *have.entry(t.kind.as_str()).or_default() += 1;
    }
    let operations = p
        .operation
        .iter()
        .filter_map(|o| {
            let targets: BTreeMap<String, usize> = o.targets.iter().filter_map(|t| have.get(t.as_str()).map(|n| (t.clone(), *n))).collect();
            (!targets.is_empty()).then(|| Operation { name: o.name.clone(), targets, roles: o.roles.clone(), night_only: o.night_only })
        })
        .collect();
    // the player starts on the largest piece of ground a person walks, nearest the map's centre
    let g = c.grid()?;
    let private = access::private_lots(c.map)?;
    let person = body::all()?.remove("person").context("the person body")?;
    let w = Walker::new(g, &person, c.map, &private);
    let parts = path::parts(&w);
    let mut size: BTreeMap<u32, usize> = BTreeMap::new();
    for pt in parts.iter().filter(|p| **p != u32::MAX) {
        *size.entry(*pt).or_default() += 1;
    }
    let main = size.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0))).map(|x| *x.0);
    // and on ground beside the buildings and lots, not an island between carriageways: the
    // pieces of standing room the carriageway cuts apart, kept where one touches a lot or a wall
    let mut piece = vec![u32::MAX; g.f.len()];
    let mut beside: Vec<bool> = vec![];
    let mut nb = vec![];
    for k0 in 0..g.f.len() {
        if piece[k0] != u32::MAX || g.road[k0] || !w.stand(k0) {
            continue;
        }
        let id = beside.len() as u32;
        let mut touches = false;
        let mut stack = vec![k0];
        piece[k0] = id;
        while let Some(k) = stack.pop() {
            touches |= g.lot[k] != 0;
            w.next(k, &mut nb);
            for (m, _, _) in &nb {
                touches |= g.bld[*m] != 0;
                if piece[*m] == u32::MAX && !g.road[*m] {
                    piece[*m] = id;
                    stack.push(*m);
                }
            }
            let (i, j) = g.f.ij(k);
            for (di, dj) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                touches |= g.f.k(i + di, j + dj).is_some_and(|m| g.bld[m] != 0 && g.top[m] > 0.0);
            }
        }
        beside.push(touches);
    }
    let spawn = (0..g.f.len())
        .filter(|k| Some(parts[*k]) == main && clear_spot(&w, *k) && g.lot[*k] == 0 && piece[*k] != u32::MAX && beside[piece[*k] as usize])
        .map(|k| (g.f.centre(k), k))
        .min_by(|a, b| a.0[0].hypot(a.0[1]).total_cmp(&b.0[0].hypot(b.0[1])).then(a.1.cmp(&b.1)))
        .map(|x| x.0)
        .unwrap_or([0.0, 0.0]);
    let clothing = schedule::clothing(&schedule::sd()?, cal.sunset - cal.sunrise).to_string();
    c.layer.plan = Plan { start: cal.start, days: cal.days, sunrise: cal.sunrise, sunset: cal.sunset, weekend: cal.weekend, waste_day: cal.waste_day, waste_day_from: cal.waste_day_from, operations, spawn, clothing };
    c.note("plan", "waste day", "no waste-collection source is a manifest: the day is drawn from the seed among the working days, marked filled");
    Ok(())
}
