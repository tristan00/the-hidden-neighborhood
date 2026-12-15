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
    pub url: String,
    pub pointer: String,
    pub name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RulesParams {
    pub archive: String,
    pub member: String,
    pub max_bytes: u64,
    pub name: String,
}

fn zone_from(p: &ZoneParams, lat: f64, lon: f64, dir: &Path, named: bool) -> Result<(String, bool)> {
    let url = p.url.replace("{lat}", &format!("{lat:.4}")).replace("{lon}", &format!("{lon:.4}"));
    let (v, hit) = net::cached_json(&dir.join(format!("zone_{}.json", net::hash8(&url))), || {
        if named { net::get_json_named(&url) } else { net::get_json(&url) }
    })?;
    let z = v.pointer(&p.pointer).and_then(|z| z.as_str()).with_context(|| format!("no zone name at {} in {}", p.pointer, net::excerpt(v.to_string().as_bytes())))?;
    Ok((z.to_string(), hit))
}

pub fn zone_at<'a>(ps: &'a [ZoneParams], lat: f64, lon: f64, dir: &Path) -> Result<(String, bool, &'a ZoneParams)> {
    let mut errs = vec![];
    let named = ps.len() <= 1;
    for p in ps {
        match zone_from(p, lat, lon, dir, named) {
            Ok((z, hit)) => return Ok((z, hit, p)),
            Err(e) => errs.push(format!("{}: {e:#}", p.name)),
        }
    }
    bail!("no time zone service answered: {}", errs.join("; "))
}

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

pub fn this_year() -> Result<i16> {
    Ok(Timestamp::now().to_zoned(TimeZone::UTC).year())
}
