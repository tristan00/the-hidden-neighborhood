//! The proleptic Gregorian calendar (ISO 8601-1:2019, 3.2.1): fixed by definition, so its numbers
//! are here and not in defs/.

/// the Gregorian leap-year rule: every fourth year, except centuries not divisible by 400
pub fn leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

/// days in each month of a common year, January first
const COMMON_MONTH_DAYS: [u32; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];

/// days in each month of year `y`, January first: February has a day more in a leap year
pub fn month_days(y: i64) -> [u32; COMMON_MONTH_DAYS.len()] {
    let mut m = COMMON_MONTH_DAYS;
    m[1] += u32::from(leap(y));
    m
}

/// days in year `y`
pub fn year_days(y: i64) -> u32 {
    month_days(y).iter().sum()
}

/// the year of a day counted from 1970-01-01: Howard Hinnant, "chrono-Compatible Low-Level Date
/// Algorithms" (2013), `civil_from_days`, which counts 400-year eras of 146 097 days from
/// 0000-03-01 (719 468 days before 1970-01-01) with years starting in March
pub fn civil_year(days: i64) -> i64 {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    yoe + era * 400 + if mp < 10 { 0 } else { 1 }
}

/// days in an ISO week (ISO 8601-1:2019, 3.2.1)
pub const WEEK_DAYS: i64 = 7;
/// the ISO weekday of 1970-01-01: a Thursday (Monday is 1)
const EPOCH_WEEKDAY: i64 = 4;
/// the year the day count starts in (1970-01-01 is day 0)
const EPOCH_YEAR: i64 = 1970;

/// the ISO weekday (1 Monday .. 7 Sunday) of a day counted from 1970-01-01
pub fn weekday(days: i64) -> u32 {
    ((days + EPOCH_WEEKDAY - 1).rem_euclid(WEEK_DAYS) + 1) as u32
}

/// the day of the year (1-based) of a day counted from 1970-01-01
pub fn day_of_year(days: i64) -> u32 {
    let y = civil_year(days);
    let mut start: i64 = 0;
    if y >= EPOCH_YEAR {
        for k in EPOCH_YEAR..y {
            start += year_days(k) as i64;
        }
    } else {
        for k in y..EPOCH_YEAR {
            start -= year_days(k) as i64;
        }
    }
    (days - start + 1) as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn weekdays_and_days_of_year() {
        assert_eq!(weekday(0), 4); // 1970-01-01, a Thursday
        assert_eq!(weekday(20_821), 7); // 2027-01-03, a Sunday
        assert_eq!(day_of_year(0), 1);
        assert_eq!(day_of_year(365 + 365 + 59), 60); // 1972-02-29
    }
}
