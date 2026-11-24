//! The calendar of a place: the day of the week, the season (by hemisphere) and sunrise and sunset in local clock
//! time (a time zone and summer time guessed from where the place is: good to a quarter of an hour in North America,
//! Europe and Australasia, which is what the people's routines need).

use sim::town::{Calendar, Daylight, Season};

/// A local date and time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct When {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
}

impl When {
    /// "2026-05-16 14:00" (or "2026-05-16T14:00").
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

    /// Days since 1970-01-01.
    pub fn days_from_epoch(&self) -> i64 {
        // Howard Hinnant's days_from_civil.
        let (y, m, d) = (self.year as i64 - if self.month <= 2 { 1 } else { 0 }, self.month as i64, self.day as i64);
        let era = if y >= 0 { y } else { y - 399 } / 400;
        let yoe = y - era * 400;
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    /// 1 = Monday .. 7 = Sunday.
    pub fn weekday(&self) -> u8 {
        // 1970-01-01 was a Thursday.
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

/// Local standard offset from UTC in hours, and whether summer time is kept, guessed from the place.
pub fn zone(lat: f64, lon: f64) -> (f64, bool) {
    // Western and central Europe keep Central European Time west to Spain; Britain, Ireland and Portugal UTC.
    if lat > 35.0 && (-11.0..32.0).contains(&lon) {
        let uk = lat > 49.8 && lon < 1.8 && !(lat < 51.0 && lon > 1.0);
        let portugal = lat < 42.2 && lon < -6.2;
        return (if uk || portugal { 0.0 } else if lon > 22.0 { 2.0 } else { 1.0 }, true);
    }
    // North America: the four main zones by longitude (Arizona keeps standard time all year).
    if lat > 24.0 && (-170.0..-50.0).contains(&lon) {
        let z = if lon > -87.5 { -5.0 } else if lon > -101.5 { -6.0 } else if lon > -115.0 { -7.0 } else { -8.0 };
        let arizona = (31.3..37.0).contains(&lat) && (-114.8..-109.0).contains(&lon);
        return (z, !arizona);
    }
    // Australia and New Zealand.
    if lat < -10.0 && (110.0..180.0).contains(&lon) {
        if lon > 165.0 {
            return (12.0, true);
        }
        let z = if lon > 141.0 { 10.0 } else if lon > 129.0 { 9.5 } else { 8.0 };
        let dst = lat < -28.0 && lon > 129.0 && !(lon < 141.0 && lat > -26.0);
        return (z, dst && lon > 135.0 || dst && lat < -32.0);
    }
    ((lon / 15.0).round(), false)
}

/// Whether summer time is in force on `day_of_year` (northern: mid-March to early November; southern: early
/// October to early April).
fn summer_time(lat: f64, day_of_year: u16) -> bool {
    if lat >= 0.0 {
        (70..=307).contains(&day_of_year)
    } else {
        !(96..=276).contains(&day_of_year)
    }
}

/// Sunrise and sunset in local clock seconds on `day_of_year` (NOAA's simple solar position). Polar day or night
/// clamps to a full or empty day.
pub fn daylight(lat: f64, lon: f64, day_of_year: u16) -> Daylight {
    let g = 2.0 * std::f64::consts::PI / 365.0 * (day_of_year as f64 - 1.0);
    let eqtime = 229.18 * (0.000075 + 0.001868 * g.cos() - 0.032077 * g.sin() - 0.014615 * (2.0 * g).cos() - 0.040849 * (2.0 * g).sin());
    let decl = 0.006918 - 0.399912 * g.cos() + 0.070257 * g.sin() - 0.006758 * (2.0 * g).cos() + 0.000907 * (2.0 * g).sin() - 0.002697 * (3.0 * g).cos() + 0.00148 * (3.0 * g).sin();
    let phi = lat.to_radians();
    let cos_ha = (90.833_f64.to_radians().cos() / (phi.cos() * decl.cos())) - phi.tan() * decl.tan();
    let (zone_h, keeps_dst) = zone(lat, lon);
    let offset_min = (zone_h + if keeps_dst && summer_time(lat, day_of_year) { 1.0 } else { 0.0 }) * 60.0;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weekdays_and_days_of_year() {
        let w = When::parse("2026-11-24 10:00").unwrap();
        assert_eq!(w.weekday(), 2, "24 November 2026 is a Tuesday");
        assert_eq!(When::parse("2026-01-01").unwrap().weekday(), 4);
        assert_eq!(When::parse("2024-12-31 00:00").unwrap().day_of_year(), 366);
    }

    #[test]
    fn sunrise_and_sunset_are_where_they_should_be() {
        // Toronto on 21 June: sunrise 05:36, sunset 21:03 (EDT).
        let d = daylight(43.65, -79.38, When::parse("2026-06-21").unwrap().day_of_year());
        assert!((d.sunrise_s as i64 - (5 * 3600 + 36 * 60)).abs() < 600, "{d:?}");
        assert!((d.sunset_s as i64 - (21 * 3600 + 3 * 60)).abs() < 600, "{d:?}");
        // Melbourne on 21 June (winter): sunrise about 07:35, sunset 17:08 (AEST).
        let d = daylight(-37.81, 144.96, When::parse("2026-06-21").unwrap().day_of_year());
        assert!((d.sunrise_s as i64 - (7 * 3600 + 35 * 60)).abs() < 900, "{d:?}");
        assert!((d.sunset_s as i64 - (17 * 3600 + 8 * 60)).abs() < 900, "{d:?}");
    }

    #[test]
    fn seasons_flip_south_of_the_equator() {
        assert_eq!(season(5, 45.0), Season::Spring);
        assert_eq!(season(5, -35.0), Season::Autumn);
        assert_eq!(season(1, -35.0), Season::Summer);
    }
}
