use super::sky::RenderTime;
use map::calendar::month_days;
use render_plants::Season;
use serde::Deserialize;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct SeasonDef {
    pub unfold_days: f64,
    pub bloom: [f64; 3],
}

fn ramp(d: f64, a: f64, b: f64) -> f64 {
    ((d - a) / (b - a).max(f64::EPSILON)).clamp(0.0, 1.0)
}

fn since(day: u32, from: u32, year: u32) -> f64 {
    ((day + year - from.min(year)) % year) as f64
}

pub fn at(t: &RenderTime, cal: Option<&map::land::Season>, d: &SeasonDef) -> Season {
    let year = month_days(t.year).iter().sum::<u32>();
    let Some((on, colour, off)) = cal.and_then(|c| Some((c.leaf_out?, c.colour?, c.leaf_fall?))) else {
        return Season::SUMMER;
    };
    let day = t.day.min(year);
    let (t_on, t_colour, t_off) = (since(day, on, year), since(colour, on, year), since(off, on, year));
    let fall = if t_on < t_colour { 0.0 } else { ramp(t_on, t_colour, t_off) };
    let leaf = if t_on >= t_off { 0.0 } else { ramp(t_on, 0.0, d.unfold_days) * (1.0 - fall) };
    let rel = { let x = since(day, on, year); if x > year as f64 / 2.0 { x - year as f64 } else { x } };
    let bloom = ramp(rel, d.bloom[0], d.bloom[1]) * (1.0 - ramp(rel, d.bloom[1], d.bloom[2]));
    Season { leaf, turn: fall, bloom }
}

pub fn dry(t: &RenderTime, cal: Option<&map::land::Season>) -> bool {
    let Some(c) = cal else { return false };
    let mut left = t.day;
    for (m, n) in month_days(t.year).iter().enumerate() {
        if left <= *n {
            return c.dry_months.contains(&(m as u32 + 1));
        }
        left -= n;
    }
    false
}
