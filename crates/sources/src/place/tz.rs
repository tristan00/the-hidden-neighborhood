//! The place's time zone: its IANA name from a keyless point service (the manifest's url and the
//! JSON pointer to the name; several equivalent services are asked in turn until one answers), then the zone's rules from a compiled tz database (the manifest
//! names an archive holding one TZif file per zone, RFC 8536) read through jiff: the standard UTC
//! offset, the UTC offset under daylight saving time, and the year's two transitions. Nothing is
//! computed from the longitude or a fixed window of days.

use anyhow::{bail, Context, Result};
use jiff::tz::TimeZone;
use jiff::Timestamp;
use serde::Deserialize;
use serde_json::{json, Value};
use sources_core::{net, zip};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZoneParams {
    /// the zone at a point: {lat} {lon}
    pub url: String,
    /// JSON pointer to the IANA name in the answer
    pub pointer: String,
    /// how the claim names this source
    pub name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RulesParams {
    /// a ZIP archive of compiled zone files (TZif)
    pub archive: String,
    /// the member holding one zone: {zone}
    pub member: String,
    /// the largest member read (bytes)
    pub max_bytes: u64,
    /// how the claim names this source (with its edition)
    pub name: String,
}

/// the zone's name at the point from one service
fn zone_from(p: &ZoneParams, lat: f64, lon: f64, dir: &Path) -> Result<(String, bool)> {
    let url = p.url.replace("{lat}", &format!("{lat:.4}")).replace("{lon}", &format!("{lon:.4}"));
    let (v, hit) = net::cached_json(&dir.join(format!("zone_{}.json", net::hash8(&url))), || net::get_json_named(&url))?;
    let z = v.pointer(&p.pointer).and_then(|z| z.as_str()).with_context(|| format!("no zone name at {} in {}", p.pointer, net::excerpt(v.to_string().as_bytes())))?;
    Ok((z.to_string(), hit))
}

/// the zone's name at the point from the first service that answers, with that service
pub fn zone_at<'a>(ps: &'a [ZoneParams], lat: f64, lon: f64, dir: &Path) -> Result<(String, bool, &'a ZoneParams)> {
    let mut errs = vec![];
    for p in ps {
        match zone_from(p, lat, lon, dir) {
            Ok((z, hit)) => return Ok((z, hit, p)),
            Err(e) => errs.push(format!("{}: {e:#}", p.name)),
        }
    }
    bail!("no time zone service answered: {}", errs.join("; "))
}

/// the compiled rules of one zone (TZif bytes), from the archive (cached whole: it is small and
/// shared by every place)
pub fn tzif(p: &RulesParams, zone: &str, dir: &Path) -> Result<(Vec<u8>, bool)> {
    if zone.split('/').any(|s| s.is_empty() || s == "..") {
        bail!("zone name {zone} is not an IANA zone name");
    }
    let (ar, hit) = net::cached_bytes(&dir.join(format!("tzdb_{}.zip", net::hash8(&p.archive))), || net::get(&p.archive))?;
    let src = zip::Source::Bytes(&ar);
    let want = p.member.replace("{zone}", zone);
    let ms = zip::members(&src)?;
    let m = ms.iter().find(|m| m.name == want).with_context(|| format!("{} holds no {want}", p.archive))?;
    Ok((zip::read_member(&src, m, p.max_bytes)?, hit))
}

/// the zone's facts for one year: utc_offset_s (standard time), and where the zone keeps daylight
/// saving time that year dst_offset_s (the UTC offset during it) with dst_start and dst_end (the
/// UTC instants it begins and ends; south of the equator the end comes first in the year)
pub fn facts(zone: &str, tzif: &[u8], year: i16) -> Result<BTreeMap<String, Value>> {
    let tz = TimeZone::tzif(zone, tzif).with_context(|| format!("TZif of {zone}"))?;
    let at = |y: i16| -> Result<Timestamp> { Ok(jiff::civil::date(y, 1, 1).to_zoned(TimeZone::UTC)?.timestamp()) };
    let (from, to) = (at(year)?, at(year + 1)?);
    let ts: Vec<_> = tz.following(from).take_while(|t| t.timestamp() < to).collect();
    let mut a = BTreeMap::new();
    let first = tz.to_offset_info(from);
    let standard = if first.dst().is_dst() { ts.iter().find(|t| !t.dst().is_dst()).map(|t| t.offset()) } else { Some(first.offset()) };
    let standard = standard.with_context(|| format!("{zone} keeps daylight saving time all of {year}: no standard offset"))?;
    a.insert("utc_offset_s".into(), json!(standard.seconds()));
    let on = ts.iter().find(|t| t.dst().is_dst());
    let off = ts.iter().find(|t| !t.dst().is_dst());
    if let (Some(on), Some(off)) = (on, off) {
        a.insert("dst_offset_s".into(), json!(on.offset().seconds()));
        a.insert("dst_start".into(), json!(on.timestamp().to_string()));
        a.insert("dst_end".into(), json!(off.timestamp().to_string()));
    }
    Ok(a)
}

/// the current year (UTC): the year the map is built for
pub fn this_year() -> Result<i16> {
    Ok(Timestamp::now().to_zoned(TimeZone::UTC).year())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// recorded TZif files of the tz database (tzdata 2026.6): a northern zone with daylight
    /// saving (spring forward and fall back in the year), a southern one (the end comes first),
    /// and one without (no dst attributes)
    #[test]
    fn transitions_and_offsets_from_tzif() {
        let ny = facts("America/New_York", include_bytes!("../../tests/data/tz_new_york.tzif"), 2026).unwrap();
        assert_eq!(ny["utc_offset_s"], json!(-18000));
        assert_eq!(ny["dst_offset_s"], json!(-14400));
        assert_eq!(ny["dst_start"], json!("2026-03-08T07:00:00Z"));
        assert_eq!(ny["dst_end"], json!("2026-11-01T06:00:00Z"));
        let syd = facts("Australia/Sydney", include_bytes!("../../tests/data/tz_sydney.tzif"), 2026).unwrap();
        assert_eq!(syd["utc_offset_s"], json!(36000));
        assert_eq!(syd["dst_offset_s"], json!(39600));
        assert_eq!(syd["dst_end"], json!("2026-04-04T16:00:00Z"));
        assert_eq!(syd["dst_start"], json!("2026-10-03T16:00:00Z"));
        let tok = facts("Asia/Tokyo", include_bytes!("../../tests/data/tz_tokyo.tzif"), 2026).unwrap();
        assert_eq!(tok["utc_offset_s"], json!(32400));
        assert!(tok.get("dst_start").is_none() && tok.get("dst_offset_s").is_none());
    }
}
