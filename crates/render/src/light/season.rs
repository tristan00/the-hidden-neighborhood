//! The season at the render date over the map's place (defs/render/light.toml [season]): how much
//! of their leaf the deciduous trees carry, how much of it has turned, how much of the flowering
//! trees is in blossom. Dates are a temperate northern site's at the reference latitude, moved by
//! Hopkins' bioclimatic law with latitude and by half a year in the southern hemisphere.

use super::sky::RenderTime;
use map::calendar::year_days;
use render_plants::Season;
use serde::Deserialize;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct SeasonDef {
    /// day of the year leaf-out starts and is complete, colour turns from and to (leaf fall ends
    /// with the turn), blossom opens, peaks and is over
    pub leaf_out: [f64; 2],
    pub turn: [f64; 2],
    pub bloom: [f64; 3],
    /// the latitude those days are for (degrees) and the days spring comes later (autumn earlier)
    /// per degree poleward
    pub reference_lat: f64,
    pub days_per_degree: f64,
}

/// 0 before a, 1 after b, straight between
fn ramp(d: f64, a: f64, b: f64) -> f64 {
    ((d - a) / (b - a).max(f64::EPSILON)).clamp(0.0, 1.0)
}

pub fn at(t: &RenderTime, lat: f64, d: &SeasonDef) -> Season {
    let year = year_days(t.year) as f64;
    // the southern hemisphere's seasons are the northern's half a year on
    let mut day = t.day as f64;
    if lat < 0.0 {
        day = (day + year / 2.0 - 1.0).rem_euclid(year) + 1.0;
    }
    let late = (lat.abs() - d.reference_lat) * d.days_per_degree;
    let (spring, autumn) = (day - late, day + late);
    let fall = ramp(autumn, d.turn[0], d.turn[1]);
    let leaf = ramp(spring, d.leaf_out[0], d.leaf_out[1]) * (1.0 - fall);
    let bloom = ramp(spring, d.bloom[0], d.bloom[1]) * (1.0 - ramp(spring, d.bloom[1], d.bloom[2]));
    Season { leaf, turn: fall, bloom }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::light::LightDef;

    #[test]
    fn bare_in_winter_green_in_summer_turned_in_autumn_and_flipped_south() {
        map::defs::init(&map::defs::test_root());
        let d = LightDef::load().unwrap().season;
        let on = |day: u32, lat: f64| at(&RenderTime { year: 2025, day, minutes_utc: 0.0 }, lat, &d);
        let (jan, jul, oct) = (on(15, 45.0), on(196, 45.0), on(300, 45.0));
        assert!(jan.leaf < 0.05 && jul.leaf > 0.95 && jul.turn < 0.05, "{jan:?} {jul:?}");
        assert!(oct.turn > 0.3 && oct.leaf < jul.leaf, "{oct:?}");
        let south = on(15, -34.0);
        assert!(south.leaf > 0.95, "{south:?}");
        // spring comes later further north
        assert!(on(110, 55.0).leaf <= on(110, 40.0).leaf);
    }
}
