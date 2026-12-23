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
    pub weekday_anchor: (String, u32),
    pub operation: Vec<OpDef>,
}

pub const YEAR_DIGITS: usize = 4;

pub fn pd() -> Result<PlanDef> {
    def("plan")
}

pub fn seed() -> Result<u64> {
    Ok(pd()?.seed)
}

pub struct Calendar {
    pub start: String,
    pub days: u32,
    pub sunrise: f64,
    pub sunset: f64,
    pub weekend: Vec<u32>,
    pub waste_day: u32,
    pub waste_day_from: String,
    pub day: u32,
    pub hour: f64,
}

fn ymd(s: &str) -> Option<(i64, u32, u32)> {
    let mut d = s.get(..s.find('T').unwrap_or(s.len()))?.split('-');
    Some((d.next()?.parse().ok()?, d.next()?.parse().ok()?, d.next()?.parse().ok()?))
}

fn day_number(y: i64, m: u32, d: u32) -> i64 {
    let before: i64 = (0..y).map(|yy| map::calendar::year_days(yy) as i64).sum();
    before + map::calendar::month_days(y)[..m as usize - 1].iter().map(|x| *x as i64).sum::<i64>() + d as i64
}

pub fn weekday(p: &PlanDef, date: &str) -> Result<u32> {
    let (y, m, d) = ymd(date).with_context(|| format!("date {date}"))?;
    let (ay, am, ad) = ymd(&p.weekday_anchor.0).context("defs/game/plan.toml weekday_anchor")?;
    let week = crate::hours::DAYS.len() as i64;
    let off = (day_number(y, m, d) - day_number(ay, am, ad)).rem_euclid(week);
    Ok(((p.weekday_anchor.1 as i64 - 1 + off) % week + 1) as u32)
}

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

fn stated_waste_day(map: &Map) -> Option<u32> {
    let mut count = [0usize; map::calendar::WEEK_DAYS as usize];
    for l in &map.lots {
        let Some(first) = l.facts.get("waste_days").and_then(|s| s.split([',', ' ', '/']).find(|w| !w.is_empty())) else { continue };
        let w = first.to_lowercase();
        if let Some(i) = crate::hours::DAYS.iter().position(|d| w.starts_with(&d.to_lowercase())) {
            count[i] += 1;
        }
    }
    let (i, n) = count.iter().enumerate().max_by_key(|(i, n)| (**n, std::cmp::Reverse(*i)))?;
    (*n > 0).then_some(i as u32 + 1)
}

pub fn calendar(map: &Map, seed: u64) -> Result<Calendar> {
    let p = pd()?;
    let (sunrise, sunset) = sun(map, &p, &p.start);
    let census = households::census(map)?;
    let weekend = census.as_ref().map(|k| k.weekend.clone()).unwrap_or_default();
    let (waste_day, waste_day_from) = match stated_waste_day(map) {
        Some(d) => (d, "observed".to_string()),
        None => {
            let mut rng = Rng::new(seed, "plan/waste_day");
            let work: Vec<u32> = (1..=crate::hours::DAYS.len() as u32).filter(|d| !weekend.contains(d)).collect();
            (work.get(rng.below(work.len())).copied().unwrap_or(1), "filled".to_string())
        }
    };
    let day = weekday(&p, &p.start)?;
    let hour = p.start.split('T').nth(1).and_then(|t| t.split_once(':')).and_then(|(h, m)| Some(h.parse::<f64>().ok()? + m.parse::<f64>().ok()? / MIN_PER_HOUR)).unwrap_or(0.0);
    Ok(Calendar { start: p.start.clone(), days: p.days, sunrise, sunset, weekend, waste_day, waste_day_from, day, hour })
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
    let pd = path::pd()?;
    let kerbs: std::collections::BTreeSet<usize> =
        c.layer.homes.iter().filter(|h| h.unit == 0).filter_map(|h| path::nearest(&w, h.kerb, pd.snap)).filter(|k| g.lot[*k] == 0).collect();
    let mut spawn_pool: Vec<usize> = kerbs
        .iter()
        .copied()
        .filter(|k| Some(parts[*k]) == main && clear_spot(&w, *k))
        .collect();
    if spawn_pool.is_empty() {
        let step = (g.f.len() / 256).max(1);
        for k in (0..g.f.len()).step_by(step) {
            if Some(parts[k]) == main && clear_spot(&w, k) {
                spawn_pool.push(k);
            }
        }
    }
    let half = c.map.meta.half_size;
    let margin = if half >= 120.0 { half - 35.0 } else { half - 8.0 };
    let spawn = spawn_pool
        .into_iter()
        .map(|k| (g.f.centre(k), k))
        .max_by(|(pa, ka), (pb, kb)| {
            let score = |p: [f64; 2]| -> f64 {
                let r = p[0].hypot(p[1]);
                let band = if (40.0..=80.0).contains(&r) {
                    35.0
                } else if (25.0..=95.0).contains(&r) {
                    18.0 - (r - 60.0).abs() * 0.25
                } else {
                    -(r - 60.0).abs() * 0.5
                };
                let edge_pen = if p[0].abs() > margin || p[1].abs() > margin { -45.0 } else { 0.0 };
                let cover = c.map.trees.iter().any(|t| (t.p[0] - p[0]).hypot(t.p[1] - p[1]) <= 10.0)
                    || c.map.shrubs.iter().any(|sh| sh.rings.first().and_then(|ring| ring.first()).is_some_and(|&q| (q[0] - p[0]).hypot(q[1] - p[1]) <= 10.0));
                let near_dens = c.layer.dens.iter().filter(|dn| (dn.p[0] - p[0]).hypot(dn.p[1] - p[1]) <= 65.0).take(4).count() as f64;
                band + edge_pen + if cover { 16.0 } else { 0.0 } + near_dens * 8.0
            };
            score(*pa).total_cmp(&score(*pb)).then(kb.cmp(ka))
        })
        .map(|x| x.0)
        .unwrap_or([0.0, 0.0]);
    let clothing = schedule::clothing(&schedule::sd()?, cal.sunset - cal.sunrise).to_string();
    c.layer.plan = Plan { start: cal.start, days: cal.days, sunrise: cal.sunrise, sunset: cal.sunset, weekend: cal.weekend, waste_day: cal.waste_day, waste_day_from: cal.waste_day_from, operations, spawn, clothing };
    c.note("plan", "waste day", "the day most lots' published waste-collection zones name first (observed), else drawn from the seed among the working days (filled)");
    Ok(())
}
