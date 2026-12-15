//! The season plants are in at the place, from its climate normals (facts of kind `climate`:
//! twelve monthly mean temperatures in degrees Celsius and precipitation totals in millimetres,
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
    /// fact kind holding the climate normals
    kind: String,
    /// attribute names for the twelve monthly mean temperatures (C) and precipitation totals (mm)
    temp_attr: String,
    precip_attr: String,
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
    let normals = w.facts.get(&d.kind).iter().find_map(|c| Some((twelve(c.attrs.get(&d.temp_attr))?, twelve(c.attrs.get(&d.precip_attr))?, c.source.clone())));
    let Some((t, p, source)) = normals else {
        w.ledger.gap("season", format!("no climate normals (facts of kind {}) here: no leaf calendar or dry months", d.kind));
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
    use map::claims::{Claim, Geom};
    use serde_json::json;
    use std::collections::BTreeMap;

    #[test]
    fn reads_nasa_power_climate_facts() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let mut attrs = BTreeMap::new();
        // temperate oceanic climate (Netherlands-like monthly normals)
        attrs.insert("t_mean_monthly_c".into(), json!([2.5, 3.0, 6.0, 9.5, 13.5, 16.5, 18.5, 18.0, 14.5, 10.5, 6.0, 3.5]));
        attrs.insert("precip_monthly_mm".into(), json!([70.0, 55.0, 60.0, 45.0, 60.0, 70.0, 80.0, 75.0, 65.0, 70.0, 75.0, 80.0]));
        let mut facts = map::claims::ByKind::default();
        facts.push(Claim {
            source: "climate_nasa_power".into(),
            unit: "climate_nasa_power".into(),
            fid: "climate".into(),
            kind: "climate".into(),
            geom: Geom::Point(geo::Coord { x: 0.0, y: 0.0 }),
            attrs,
            priority: 0,
            attrs_only: false,
        });
        let mut w = World::new(observe::world::Place { lat: 52.0, lon: 5.9, half: 250.0, label: "test".into() }, facts, vec![], map::ledger::Ledger::default());
        run(&mut w).unwrap();
        let s = w.map.season.as_ref().expect("season populated from climate facts");
        assert_eq!(s.source, "climate_nasa_power");
        assert!(s.leaf_out.is_some());
        assert!(s.leaf_fall.is_some());
        assert_eq!(s.temp_c.len(), 12);
        assert!(s.precip_mm.unwrap() > 700.0);
    }
}
