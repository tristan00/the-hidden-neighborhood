pub fn leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

const COMMON_MONTH_DAYS: [u32; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];

pub fn month_days(y: i64) -> [u32; COMMON_MONTH_DAYS.len()] {
    let mut m = COMMON_MONTH_DAYS;
    m[1] += u32::from(leap(y));
    m
}

pub fn year_days(y: i64) -> u32 {
    month_days(y).iter().sum()
}

pub fn civil_year(days: i64) -> i64 {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    yoe + era * 400 + if mp < 10 { 0 } else { 1 }
}

pub const WEEK_DAYS: i64 = 7;
const EPOCH_WEEKDAY: i64 = 4;
const EPOCH_YEAR: i64 = 1970;

pub fn weekday(days: i64) -> u32 {
    ((days + EPOCH_WEEKDAY - 1).rem_euclid(WEEK_DAYS) + 1) as u32
}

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
