use map::calendar;
use map::land::Season;
use observe::world::World;
use anyhow::Result;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    kind: String,
    temp_attr: String,
    precip_attr: String,
    growing_base: f64,
    active_base: f64,
    dry_factor: f64,
    freezing_c: f64,
}

fn daily(monthly: &[f64]) -> Vec<f64> {
    let days = calendar::month_days(1);
    let n = days.len();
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
            let k = (0..n).rev().find(|k| mid[*k] <= t).unwrap_or(n - 1);
            let (a, b) = (k, (k + 1) % n);
            let (ta, tb) = (mid[a], if b == 0 { mid[0] + year } else { mid[b] });
            let tt = if t < ta { t + year } else { t };
            monthly[a] + (monthly[b] - monthly[a]) * (tt - ta) / (tb - ta)
        })
        .collect()
}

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
    let prev = w.area.season.take().unwrap_or_default();
    s.imagery_leaf = prev.imagery_leaf;
    if let Some(c) = w.facts.get(&d.kind).iter().find(|c| twelve(c.attrs.get(&d.temp_attr)).is_some() && twelve(c.attrs.get(&d.precip_attr)).is_some()) {
        for (attr, rate_key) in [
            ("t_min_c", "climate_t_min_c"),
            ("t_max_c", "climate_t_max_c"),
            ("humidity_pct", "climate_humidity_pct"),
            ("frost_days", "climate_frost_days"),
        ] {
            if let Some(v) = c.f(attr) {
                w.area.meta.rates.insert(rate_key.into(), (v, c.source.clone()));
            }
        }
        let hum_m = twelve(c.attrs.get("humidity_monthly_pct"));
        let frost_m = twelve(c.attrs.get("frost_days_monthly"));
        if let Some(fm) = &frost_m {
            for (m, &days) in fm.iter().enumerate() {
                let month = m as u32 + 1;
                if days >= 15.0 && !s.freezing_months.contains(&month) {
                    s.freezing_months.push(month);
                }
            }
            s.freezing_months.sort_unstable();
        }
        if hum_m.is_some() || frost_m.is_some() {
            w.ledger.param(
                "season.climate_extremes",
                serde_json::json!({
                    "t_min_c": c.f("t_min_c"),
                    "t_max_c": c.f("t_max_c"),
                    "humidity_pct": c.f("humidity_pct"),
                    "humidity_monthly_pct": hum_m,
                    "frost_days": c.f("frost_days"),
                    "frost_days_monthly": frost_m,
                }),
                true,
                12,
            );
        }
    }
    w.ledger.param("season.calendar", serde_json::json!({"leaf_out": s.leaf_out, "colour": s.colour, "leaf_fall": s.leaf_fall, "dry_months": s.dry_months, "precip_mm": s.precip_mm, "freezing_months": s.freezing_months}), true, t.len());
    w.area.season = Some(s);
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
        attrs.insert("t_mean_monthly_c".into(), json!([2.5, 3.0, 6.0, 9.5, 13.5, 16.5, 18.5, 18.0, 14.5, 10.5, 6.0, 3.5]));
        attrs.insert("precip_monthly_mm".into(), json!([70.0, 55.0, 60.0, 45.0, 60.0, 70.0, 80.0, 75.0, 65.0, 70.0, 75.0, 80.0]));
        attrs.insert("t_min_c".into(), json!(-8.2));
        attrs.insert("t_max_c".into(), json!(31.4));
        attrs.insert("humidity_pct".into(), json!(76.0));
        attrs.insert("humidity_monthly_pct".into(), json!([84.0, 80.0, 76.0, 72.0, 70.0, 71.0, 73.0, 75.0, 78.0, 81.0, 84.0, 85.0]));
        attrs.insert("frost_days".into(), json!(45.0));
        attrs.insert("frost_days_monthly".into(), json!([16.0, 12.0, 6.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 3.0, 7.0]));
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
        let s = w.area.season.as_ref().expect("season populated from climate facts");
        assert_eq!(s.source, "climate_nasa_power");
        assert!(s.leaf_out.is_some());
        assert!(s.leaf_fall.is_some());
        assert_eq!(s.temp_c.len(), 12);
        assert!(s.precip_mm.unwrap() > 700.0);
        assert_eq!(w.area.meta.rates["climate_humidity_pct"].0, 76.0);
        assert_eq!(w.area.meta.rates["climate_t_min_c"].0, -8.2);
        assert_eq!(w.area.meta.rates["climate_t_max_c"].0, 31.4);
        assert_eq!(w.area.meta.rates["climate_frost_days"].0, 45.0);
        assert!(s.freezing_months.contains(&1));
    }
}
