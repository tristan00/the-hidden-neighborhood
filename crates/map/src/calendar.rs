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
