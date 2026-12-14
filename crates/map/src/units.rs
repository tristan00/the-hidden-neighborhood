//! Conventions fixed by definition, not values of the world: angle and time units, and the decimal
//! base of rounding. Each is named once here so code reads its meaning; nothing here is tuned, so
//! none of it lives in defs/.

/// degrees in a full turn (SI Brochure, 9th ed., table 8: 1 degree = pi/180 rad); compass bearings
/// run 0-360
pub const DEG_TURN: f64 = 360.0;
/// degrees in half a turn: longitudes run -180..180, and a signed angle between two bearings too
pub const DEG_HALF_TURN: f64 = 180.0;
/// degrees in a right angle: from the zenith to the horizon
pub const DEG_RIGHT: f64 = 90.0;
/// minutes in an hour (SI Brochure, 9th ed., table 8)
pub const MIN_PER_HOUR: f64 = 60.0;
/// hours in a day (SI Brochure, 9th ed., table 8)
pub const HOURS_PER_DAY: f64 = 24.0;
/// the hour of noon on a 24-hour clock (ISO 8601-1:2019, 5.3)
pub const NOON_HOUR: f64 = 12.0;
/// milliseconds in a day of 86 400 s (SI Brochure, 9th ed., table 8; Unix time has no leap seconds)
pub const MS_PER_DAY: f64 = 86_400_000.0;

/// hexadecimal notation (ISO/IEC 9899 6.4.4.1; XML 1.0 4.1 character references; CSS colours):
/// digits in base sixteen
pub const HEX_RADIX: u32 = 16;

/// the unsigned angle (degrees, 0-180) between two compass bearings in degrees: the difference is
/// moved up by a turn and a half (540 degrees) so it is positive, folded into one turn, and taken
/// back by half a turn to -180..180
pub fn bearing_gap(a: f64, b: f64) -> f64 {
    ((a - b + 540.0).rem_euclid(DEG_TURN) - DEG_HALF_TURN).abs()
}

/// the factor that moves `decimals` decimal places: 10^decimals (decimal notation is base ten)
pub fn decimal_scale(decimals: i32) -> f64 {
    10f64.powi(decimals)
}

/// `v` rounded to `decimals` decimal places
pub fn round_dp(v: f64, decimals: i32) -> f64 {
    let dec = decimal_scale(decimals);
    (v * dec).round() / dec
}
