use crate::net::HttpClient;
use area::Climate;
use serde_json::Value;

const MONTHS: [&str; 12] = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];

pub fn fetch(http: &HttpClient, lat: f64, lon: f64) -> Result<Climate, String> {
    let url = format!(
        "https://power.larc.nasa.gov/api/temporal/climatology/point?parameters=T2M,T2M_MIN,T2M_MAX,PRECTOTCORR,RH2M&community=RE&longitude={lon:.4}&latitude={lat:.4}&format=JSON"
    );
    parse_value(&http.get_json(&url, 30, 2)?)
}

fn parse_value(v: &Value) -> Result<Climate, String> {
    let param = v.get("properties").and_then(|p| p.get("parameter")).ok_or("NASA POWER: missing properties.parameter")?;
    let val = |series: &str, key: &str| {
        param.get(series).and_then(|s| s.get(key)).and_then(Value::as_f64).filter(|x| x.is_finite() && *x > -900.0)
    };
    let mean_temp_c = val("T2M", "ANN").ok_or("NASA POWER: missing T2M.ANN")? as f32;
    let precip_day = val("PRECTOTCORR", "ANN").ok_or("NASA POWER: missing PRECTOTCORR.ANN")? as f32;
    let precip_mm_yr = (precip_day * 365.25).max(0.0);
    let humidity_pct = val("RH2M", "ANN").unwrap_or(55.0).clamp(0.0, 100.0) as f32;
    let mins: Vec<f32> = MONTHS.iter().filter_map(|m| val("T2M_MIN", m).map(|x| x as f32)).collect();
    let maxs: Vec<f32> = MONTHS.iter().filter_map(|m| val("T2M_MAX", m).map(|x| x as f32)).collect();
    let min_temp_c = mins.iter().copied().reduce(f32::min).unwrap_or(mean_temp_c - 10.0);
    let max_temp_c = maxs.iter().copied().reduce(f32::max).unwrap_or(mean_temp_c + 10.0);
    let frost_months = mins.iter().filter(|&&t| t < 0.0).count() as u8;
    let arid = precip_mm_yr < 15.0 * (mean_temp_c + 10.0).max(10.0);
    Ok(Climate {
        source: "NASA POWER Climatology (2001-2020, public domain)".into(),
        mean_temp_c: r1(mean_temp_c),
        min_temp_c: r1(min_temp_c),
        max_temp_c: r1(max_temp_c),
        precip_mm_yr: precip_mm_yr.round(),
        humidity_pct: r1(humidity_pct),
        frost_months,
        arid,
    })
}

fn r1(v: f32) -> f32 {
    (v * 10.0).round() / 10.0
}
