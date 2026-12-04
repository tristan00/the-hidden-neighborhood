
use sim::humans::{Calendar, Daylight, Season};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct When {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
}

impl When {
    pub fn parse(s: &str) -> Result<When, String> {
        let s = s.trim().replace('T', " ");
        let (d, t) = s.split_once(' ').unwrap_or((s.as_str(), "12:00"));
        let dp: Vec<&str> = d.split('-').collect();
        let tp: Vec<&str> = t.trim().split(':').collect();
        let num = |x: Option<&&str>, what: &str| -> Result<i64, String> { x.ok_or(format!("--when: no {what} in '{s}'"))?.parse::<i64>().map_err(|_| format!("--when: bad {what} in '{s}'")) };
        let w = When { year: num(dp.first(), "year")? as i32, month: num(dp.get(1), "month")? as u32, day: num(dp.get(2), "day")? as u32, hour: num(tp.first(), "hour")? as u32, minute: num(tp.get(1), "minute").unwrap_or(0) as u32 };
        if !(1..=12).contains(&w.month) || !(1..=31).contains(&w.day) || w.hour > 23 || w.minute > 59 {
            return Err(format!("--when: '{s}' is not a date and time"));
        }
        Ok(w)
    }

    pub fn days_from_epoch(&self) -> i64 {
        let (y, m, d) = (self.year as i64 - if self.month <= 2 { 1 } else { 0 }, self.month as i64, self.day as i64);
        let era = if y >= 0 { y } else { y - 399 } / 400;
        let yoe = y - era * 400;
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    pub fn weekday(&self) -> u8 {
        ((self.days_from_epoch() + 3).rem_euclid(7) + 1) as u8
    }

    pub fn day_of_year(&self) -> u16 {
        let jan1 = When { month: 1, day: 1, ..*self };
        (self.days_from_epoch() - jan1.days_from_epoch() + 1) as u16
    }
}

pub fn season(month: u32, latitude: f64) -> Season {
    let north = [Season::Winter, Season::Winter, Season::Spring, Season::Spring, Season::Spring, Season::Summer, Season::Summer, Season::Summer, Season::Autumn, Season::Autumn, Season::Autumn, Season::Winter][(month - 1) as usize];
    if latitude >= 0.0 {
        north
    } else {
        match north {
            Season::Winter => Season::Summer,
            Season::Summer => Season::Winter,
            Season::Spring => Season::Autumn,
            Season::Autumn => Season::Spring,
        }
    }
}

fn summer_time(lat: f64, day_of_year: u16) -> bool {
    if lat >= 0.0 {
        (70..=307).contains(&day_of_year)
    } else {
        !(96..=276).contains(&day_of_year)
    }
}

pub fn daylight(lat: f64, lon: f64, utc_offset_min: i16, observes_dst: bool, day_of_year: u16) -> Daylight {
    let g = 2.0 * std::f64::consts::PI / 365.0 * (day_of_year as f64 - 1.0);
    let eqtime = 229.18 * (0.000075 + 0.001868 * g.cos() - 0.032077 * g.sin() - 0.014615 * (2.0 * g).cos() - 0.040849 * (2.0 * g).sin());
    let decl = 0.006918 - 0.399912 * g.cos() + 0.070257 * g.sin() - 0.006758 * (2.0 * g).cos() + 0.000907 * (2.0 * g).sin() - 0.002697 * (3.0 * g).cos() + 0.00148 * (3.0 * g).sin();
    let phi = lat.to_radians();
    let cos_ha = (90.833_f64.to_radians().cos() / (phi.cos() * decl.cos())) - phi.tan() * decl.tan();
    let offset_min = utc_offset_min as f64 + if observes_dst && summer_time(lat, day_of_year) { 60.0 } else { 0.0 };
    let noon = 720.0 - 4.0 * lon - eqtime + offset_min;
    let (rise, set) = if cos_ha >= 1.0 {
        (noon, noon)
    } else if cos_ha <= -1.0 {
        (noon - 720.0, noon + 720.0)
    } else {
        let ha = cos_ha.acos().to_degrees();
        (noon - 4.0 * ha, noon + 4.0 * ha)
    };
    let s = |m: f64| (m.clamp(0.0, 1439.0) * 60.0) as u32;
    Daylight { sunrise_s: s(rise), sunset_s: s(set) }
}

pub fn calendar(w: &When, lat: f64) -> Calendar {
    Calendar { year: w.year, day_of_year: w.day_of_year(), weekday: w.weekday(), start_s: w.hour * 3600 + w.minute * 60, season: season(w.month, lat) }
}
