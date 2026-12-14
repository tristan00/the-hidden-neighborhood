//! The season at the render date over the map's place: how much of their leaf the deciduous trees
//! carry, how much of it has turned, how much of the flowering trees is in blossom, and whether
//! the grass is dry. Every date comes from the map's own calendar (map.season, made from the
//! place's climate normals by observe_land plants/season): leaf-out, the start of colouring, leaf
//! fall and the dry months. A map with no cold season (or no climate) is always in leaf. The spans
//! of leaf unfolding and of blossom around leaf-out are in defs/render/light.toml [season].

use super::sky::RenderTime;
use map::calendar::month_days;
use render_plants::Season;
use serde::Deserialize;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct SeasonDef {
    /// days leaf unfolding takes from the map's leaf-out day to full leaf
    pub unfold_days: f64,
    /// blossom opens, peaks and is over, in days from the map's leaf-out day (before it: negative)
    pub bloom: [f64; 3],
}

/// 0 before a, 1 after b, straight between
fn ramp(d: f64, a: f64, b: f64) -> f64 {
    ((d - a) / (b - a).max(f64::EPSILON)).clamp(0.0, 1.0)
}

/// days from `from` forward to `day`, over the year's end where the calendar wraps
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
    // blossom counts from leaf-out, before or after it
    let rel = { let x = since(day, on, year); if x > year as f64 / 2.0 { x - year as f64 } else { x } };
    let bloom = ramp(rel, d.bloom[0], d.bloom[1]) * (1.0 - ramp(rel, d.bloom[1], d.bloom[2]));
    Season { leaf, turn: fall, bloom }
}

/// whether the render date falls in one of the map's dry months (its grass is dry)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::light::LightDef;

    #[test]
    fn leaf_follows_the_maps_calendar_wherever_it_falls_in_the_year() {
        map::defs::init(&map::defs::test_root());
        let d = LightDef::load().unwrap().season;
        let north = map::land::Season { leaf_out: Some(110), colour: Some(280), leaf_fall: Some(320), dry_months: vec![7], ..Default::default() };
        let south = map::land::Season { leaf_out: Some(280), colour: Some(100), leaf_fall: Some(140), ..Default::default() };
        let on = |day: u32, c: &map::land::Season| at(&RenderTime { year: 2025, day, minutes_utc: 0.0 }, Some(c), &d);
        let (jan, jul, oct) = (on(15, &north), on(196, &north), on(300, &north));
        assert!(jan.leaf < 0.05 && jul.leaf > 0.95 && jul.turn < 0.05, "{jan:?} {jul:?}");
        assert!(oct.turn > 0.3 && oct.leaf < jul.leaf, "{oct:?}");
        assert!(on(15, &south).leaf > 0.95 && on(196, &south).leaf < 0.05);
        assert_eq!(at(&RenderTime { year: 2025, day: 15, minutes_utc: 0.0 }, None, &d).leaf, 1.0);
        assert!(dry(&RenderTime { year: 2025, day: 196, minutes_utc: 0.0 }, Some(&north)));
        assert!(!dry(&RenderTime { year: 2025, day: 15, minutes_utc: 0.0 }, Some(&north)));
    }
}
