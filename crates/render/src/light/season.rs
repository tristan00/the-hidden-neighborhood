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

fn from_calendar(day: u32, year: u32, on: u32, colour: u32, off: u32, d: &SeasonDef) -> Season {
    let day = day.min(year);
    let (t_on, t_colour, t_off) = (since(day, on, year), since(colour, on, year), since(off, on, year));
    let fall = if t_on < t_colour { 0.0 } else { ramp(t_on, t_colour, t_off) };
    let leaf = if t_on >= t_off { 0.0 } else { ramp(t_on, 0.0, d.unfold_days) * (1.0 - fall) };
    let rel = { let x = since(day, on, year); if x > year as f64 / 2.0 { x - year as f64 } else { x } };
    let bloom = ramp(rel, d.bloom[0], d.bloom[1]) * (1.0 - ramp(rel, d.bloom[1], d.bloom[2]));
    Season { leaf, turn: fall, bloom }
}

pub fn at(t: &RenderTime, cal: Option<&map::land::Season>, d: &SeasonDef) -> Season {
    let year = month_days(t.year).iter().sum::<u32>();
    let Some((on, colour, off)) = cal.and_then(|c| Some((c.leaf_out?, c.colour?, c.leaf_fall?))) else {
        return Season::SUMMER;
    };
    from_calendar(t.day, year, on, colour, off, d)
}

fn calendar_from_temps(cal_year: i64, year: u32, temp_c: &[f64]) -> Option<(u32, u32, u32)> {
    let min_t = temp_c.iter().copied().fold(f64::INFINITY, f64::min);
    let max_t = temp_c.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let on_t = (min_t + 2.5).clamp(5.0, 9.5);
    if max_t <= on_t + 1.0 {
        return None;
    }
    let turn_t = (on_t + (max_t - on_t) * 0.28).clamp(on_t + 2.0, 15.0);
    let temps: Vec<f64> = (1..=year)
        .map(|day| temp_at_day(&RenderTime { year: cal_year, day, minutes_utc: 720.0, zone_min: 0.0 }, temp_c))
        .collect::<Option<Vec<_>>>()?;
    let cold_idx = temps.iter().enumerate().min_by(|(_, a), (_, b)| a.total_cmp(b))?.0;
    let warm_idx = temps.iter().enumerate().max_by(|(_, a), (_, b)| a.total_cmp(b))?.0;
    let y = year as usize;
    let on_off = (0..y).find(|&k| temps[(cold_idx + k) % y] >= on_t)?;
    let off_off = (0..y).find(|&k| temps[(warm_idx + k) % y] <= on_t)?;
    let turn_off = (0..=off_off).find(|&k| temps[(warm_idx + k) % y] <= turn_t).unwrap_or(off_off);
    let day_of = |idx: usize| (idx % y) as u32 + 1;
    Some((day_of(cold_idx + on_off), day_of(warm_idx + turn_off), day_of(warm_idx + off_off)))
}

pub fn at_meta(t: &RenderTime, meta: &map::schema::Meta, cal: Option<&map::land::Season>, d: &SeasonDef) -> Season {
    let year = month_days(t.year).iter().sum::<u32>();
    if let Some((on, colour, off)) = cal.and_then(|c| Some((c.leaf_out?, c.colour?, c.leaf_fall?))) {
        return from_calendar(t.day, year, on, colour, off, d);
    }
    if matches!(meta.fabric.climate_biome.as_deref(), Some("tropical" | "arid")) || meta.lat.abs() < 28.0 {
        return Season::SUMMER;
    }
    if let Some(c) = cal.filter(|c| c.temp_c.len() == 12) {
        let min_t = c.temp_c.iter().copied().fold(f64::INFINITY, f64::min);
        if min_t >= 9.5 {
            return Season::SUMMER;
        }
        if let Some((on, colour, off)) = calendar_from_temps(t.year, year, &c.temp_c) {
            return from_calendar(t.day, year, on, colour, off, d);
        }
    }
    let cold = ((meta.lat.abs() - 28.0) / 22.0).clamp(0.0, 1.0);
    let lerp = |a: f64, b: f64| (a + (b - a) * cold).round() as u32;
    let shift = if meta.lat >= 0.0 { 0 } else { year / 2 };
    let wrap = |day: u32| ((day - 1 + shift) % year) + 1;
    from_calendar(t.day, year, wrap(lerp(50.0, 105.0)), wrap(lerp(305.0, 285.0)), wrap(lerp(345.0, 320.0)), d)
}

pub fn month_of(t: &RenderTime) -> u32 {
    let mut left = t.day.max(1);
    for (m, n) in month_days(t.year).iter().enumerate() {
        if left <= *n {
            return m as u32 + 1;
        }
        left -= n;
    }
    12
}

fn temp_at_day(t: &RenderTime, monthly: &[f64]) -> Option<f64> {
    let days = month_days(t.year);
    if monthly.len() != days.len() {
        return None;
    }
    let n = days.len();
    let mut start = 0.0;
    let mut mid = Vec::with_capacity(n);
    for d in days {
        mid.push(start + d as f64 * 0.5);
        start += d as f64;
    }
    let year = start;
    let day = (t.day.max(1) as f64 - 0.5).clamp(0.0, year);
    let a = (0..n).rev().find(|&k| mid[k] <= day).unwrap_or(n - 1);
    let b = (a + 1) % n;
    let ta = if mid[a] > day { mid[a] - year } else { mid[a] };
    let tb = if b == 0 { mid[0] + year } else { mid[b] };
    let u = ((day - ta) / (tb - ta).max(1.0)).clamp(0.0, 1.0);
    Some(monthly[a] + (monthly[b] - monthly[a]) * u)
}

pub fn snow_cover(t: &RenderTime, meta: &map::schema::Meta, cal: Option<&map::land::Season>) -> f64 {
    let month = month_of(t);
    if let Some(c) = cal {
        if c.precip_mm.is_some_and(|p| p < 120.0) {
            return 0.0;
        }
        let freezing = c.freezing_months.contains(&month);
        if let Some(temp) = temp_at_day(t, &c.temp_c) {
            if temp <= -3.0 {
                return 0.90;
            }
            if temp <= 0.0 {
                return 0.50 + 0.40 * (-temp / 3.0);
            }
            if freezing && temp <= 0.5 {
                return 0.50 * ((0.5 - temp) / 0.5);
            }
            return 0.0;
        }
        return if freezing { 0.75 } else { 0.0 };
    }
    if meta.fabric.climate_biome.as_deref() == Some("continental") {
        let winter = if meta.lat >= 0.0 { month == 12 || month <= 2 } else { (6..=8).contains(&month) };
        if winter {
            return 0.65;
        }
    }
    0.0
}

pub fn dry(t: &RenderTime, cal: Option<&map::land::Season>) -> bool {
    let Some(c) = cal else { return false };
    c.dry_months.contains(&month_of(t))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn winter_snow_and_bare_deciduous_follow_timestamp_and_climate() {
        let d = SeasonDef { unfold_days: 30.0, bloom: [-15.0, 0.0, 20.0] };
        let alpine = map::land::Season {
            leaf_out: Some(120),
            colour: Some(275),
            leaf_fall: Some(305),
            freezing_months: vec![1, 2, 3, 11, 12],
            temp_c: vec![-5.5, -4.5, -1.5, 2.5, 7.5, 11.5, 14.0, 13.5, 9.5, 4.5, -0.5, -4.0],
            precip_mm: Some(1150.0),
            ..Default::default()
        };
        let meta = map::schema::Meta { lat: 45.57, lon: 6.8, ..Default::default() };
        let feb = RenderTime::utc("2023-02-14T10:30:00Z").unwrap();
        let jul = RenderTime::utc("2023-07-15T12:00:00Z").unwrap();
        assert!(snow_cover(&feb, &meta, Some(&alpine)) > 0.8);
        assert_eq!(snow_cover(&jul, &meta, Some(&alpine)), 0.0);
        assert_eq!(at_meta(&feb, &meta, Some(&alpine), &d).leaf, 0.0);
        assert_eq!(at_meta(&jul, &meta, Some(&alpine), &d).leaf, 1.0);
        let fallback_winter = at_meta(&feb, &meta, None, &d);
        assert_eq!(fallback_winter.leaf, 0.0);
        let mut trop_meta = map::schema::Meta { lat: 1.3, lon: 103.8, ..Default::default() };
        trop_meta.fabric.climate_biome = Some("tropical".into());
        assert_eq!(at_meta(&feb, &trop_meta, None, &d).leaf, 1.0);

        let mild_south = map::land::Season {
            temp_c: vec![6.42, 8.57, 13.65, 18.26, 22.9, 26.8, 28.1, 27.6, 24.5, 18.7, 12.6, 7.61],
            precip_mm: Some(1250.0),
            ..Default::default()
        };
        let mild_meta = map::schema::Meta { lat: 33.07, lon: -84.0, ..Default::default() };
        let apr10 = RenderTime::utc("2018-04-10T16:00:00Z").unwrap();
        assert_eq!(at_meta(&apr10, &mild_meta, Some(&mild_south), &d).leaf, 1.0);

        let maritime_winter = map::land::Season {
            freezing_months: vec![1, 2, 12],
            temp_c: vec![0.86, 1.07, 3.2, 7.5, 12.0, 15.5, 17.5, 17.0, 14.0, 9.5, 5.0, 1.8],
            precip_mm: Some(680.0),
            ..Default::default()
        };
        let jan = RenderTime::utc("2022-01-15T12:00:00Z").unwrap();
        assert_eq!(snow_cover(&jan, &meta, Some(&maritime_winter)), 0.0);
    }
}
