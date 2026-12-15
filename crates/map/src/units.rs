pub const DEG_TURN: f64 = 360.0;
pub const DEG_HALF_TURN: f64 = 180.0;
pub const DEG_RIGHT: f64 = 90.0;
pub const MIN_PER_HOUR: f64 = 60.0;
pub const HOURS_PER_DAY: f64 = 24.0;
pub const NOON_HOUR: f64 = 12.0;
pub const MS_PER_DAY: f64 = 86_400_000.0;

pub const HEX_RADIX: u32 = 16;

pub fn bearing_gap(a: f64, b: f64) -> f64 {
    ((a - b + 540.0).rem_euclid(DEG_TURN) - DEG_HALF_TURN).abs()
}

pub fn decimal_scale(decimals: i32) -> f64 {
    10f64.powi(decimals)
}

pub fn round_dp(v: f64, decimals: i32) -> f64 {
    let dec = decimal_scale(decimals);
    (v * dec).round() / dec
}
