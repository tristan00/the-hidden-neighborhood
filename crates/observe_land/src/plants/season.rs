//! The season plants are in at the place, from its climate normals (evidence of kind `climate`:
//! monthly mean temperature `tmean` in degrees Celsius and precipitation `precip` in millimetres,
//! January first), never from where the place is:
//! - leaf-out and leaf fall: the days the mean daily temperature (the monthly normals read as the
//!   values of mid-month and joined linearly around the year) crosses the growing-season base up and
//!   down; colouring starts where it falls below the active-growth threshold. A place whose mean never
//!   falls below the base has no cold season that sets leaf fall (plants stay in leaf);
//! - dry months: months whose precipitation is below a factor times their temperature (the
//!   ombrothermic rule of Walter-Lieth climate diagrams); their grass is dry.
//!
//! The orthophoto's own leaf state (judged by the tree concept from green crowns) is kept beside it.
//! A place with no climate evidence has no calendar: the ledger says so.

use map::calendar;
use map::land::Season;
use observe::world::World;
use anyhow::Result;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// evidence kind holding the climate normals
    kind: String,
    /// mean daily temperature (C) above which plants grow
    growing_base: f64,
    /// mean daily temperature (C) below which deciduous leaves start to colour
    active_base: f64,
    /// a month is dry when its precipitation (mm) is below this times its mean temperature (C)
    dry_factor: f64,
    /// a month whose mean temperature (C) is at or under this freezes (frost on walls)
    freezing_c: f64,
}

/// the days of a common year with their mean temperature, from twelve monthly normals
fn daily(monthly: &[f64]) -> Vec<f64> {
    let days = calendar::month_days(1);
    let n = days.len();
    // mid-month days (0-based) around the year
    let mut start = 0.0;
    let mut mid = vec![];
    for d in days {
        mid.push(start + d as f64 / 2.0);
        start += d as f64;
    }
    let year = start;
    (0..year as usize)
        .map(|t| {
            let t = t as f64 + 0.5;
            // the month whose mid-point is the last at or before t (wrapping)
            let k = (0..n).rev().find(|k| mid[*k] <= t).unwrap_or(n - 1);
            let (a, b) = (k, (k + 1) % n);
            let (ta, tb) = (mid[a], if b == 0 { mid[0] + year } else { mid[b] });
            let tt = if t < ta { t + year } else { t };
            monthly[a] + (monthly[b] - monthly[a]) * (tt - ta) / (tb - ta)
        })
        .collect()
}

/// the first day (1-based) the series crosses `level` upward (up = true) or downward, around the year
fn crossing(v: &[f64], level: f64, up: bool) -> Option<u32> {
    let n = v.len();
    (0..n).find(|&i| {
        let (a, b) = (v[(i + n - 1) % n], v[i]);
        if up {
            a < level && b >= level
        } else {
            a >= level && b < level
        }
    }).map(|i| i as u32 + 1)
}

/// the calendar from monthly normals
pub fn calendar_of(tmean: &[f64], precip: &[f64], growing: f64, active: f64, dry: f64) -> Season {
    let d = daily(tmean);
    let leaf_out = crossing(&d, growing, true);
    let leaf_fall = crossing(&d, growing, false);
    let colour = crossing(&d, active, false).or(leaf_fall);
    let dry_months = tmean.iter().zip(precip).enumerate().filter(|(_, (t, p))| **p < dry * **t).map(|(m, _)| m as u32 + 1).collect();
    match (leaf_out, leaf_fall) {
        (Some(_), Some(_)) => Season { leaf_out, colour, leaf_fall, dry_months, ..Default::default() },
        _ => Season { dry_months, ..Default::default() },
    }
}

fn twelve(v: Option<&serde_json::Value>) -> Option<Vec<f64>> {
    let a: Vec<f64> = v?.as_array()?.iter().filter_map(|x| x.as_f64()).collect();
    (a.len() == calendar::month_days(1).len()).then_some(a)
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("season")?;
    let normals = w.evidence.get(&d.kind).iter().find_map(|c| Some((twelve(c.attrs.get("tmean"))?, twelve(c.attrs.get("precip"))?, c.source.clone())));
    let Some((t, p, source)) = normals else {
        w.ledger.gap("season", format!("no climate normals (evidence of kind {}) here: no leaf calendar or dry months", d.kind));
        return Ok(());
    };
    let mut s = calendar_of(&t, &p, d.growing_base, d.active_base, d.dry_factor);
    s.source = source;
    s.precip_mm = Some(p.iter().sum());
    s.temp_c = t.to_vec();
    s.freezing_months = t.iter().enumerate().filter(|(_, x)| **x <= d.freezing_c).map(|(m, _)| m as u32 + 1).collect();
    let prev = w.map.season.take().unwrap_or_default();
    s.imagery_leaf = prev.imagery_leaf;
    w.ledger.param("season.calendar", serde_json::json!({"leaf_out": s.leaf_out, "colour": s.colour, "leaf_fall": s.leaf_fall, "dry_months": s.dry_months, "precip_mm": s.precip_mm, "freezing_months": s.freezing_months}), true, t.len());
    w.map.season = Some(s);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_temperate_calendar_and_a_mild_one() {
        // a temperate continental year: cold winters, warm summers, rain every month
        let t = [-3.0, -1.0, 5.0, 11.0, 17.0, 22.0, 24.0, 23.0, 19.0, 12.0, 6.0, -1.0];
        let p = [70.0; 12];
        let s = calendar_of(&t, &p, 5.0, 10.0, 2.0);
        let (on, c, off) = (s.leaf_out.unwrap(), s.colour.unwrap(), s.leaf_fall.unwrap());
        assert!(on > 60 && on < 110, "leaf-out in spring: {on}");
        assert!(c > 270 && c < off && off < 340, "colour then fall in autumn: {c} {off}");
        assert!(s.dry_months.is_empty());
        // a mild, summer-dry year: never below the base, dry in summer
        let t = [8.0, 9.0, 11.0, 14.0, 18.0, 22.0, 25.0, 25.0, 21.0, 17.0, 12.0, 9.0];
        let p = [60.0, 50.0, 40.0, 50.0, 40.0, 25.0, 10.0, 20.0, 60.0, 90.0, 70.0, 60.0];
        let s = calendar_of(&t, &p, 5.0, 10.0, 2.0);
        assert!(s.leaf_out.is_none() && s.leaf_fall.is_none());
        assert_eq!(s.dry_months, vec![6, 7, 8]);
        // the southern half of the year: the same climate shifted by six months leafs out in spring there
        let south: Vec<f64> = (0..12).map(|m| [-3.0, -1.0, 5.0, 11.0, 17.0, 22.0, 24.0, 23.0, 19.0, 12.0, 6.0, -1.0][(m + 6) % 12]).collect();
        let s = calendar_of(&south, &[70.0; 12], 5.0, 10.0, 2.0);
        assert!(s.leaf_out.unwrap() > 240, "{:?}", s.leaf_out);
    }
}
