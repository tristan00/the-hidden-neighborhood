//! Coordinates between coordinate systems named by EPSG code, through PROJ (pyproj, run by
//! tools/reproject.py): national registers answer in their own projected systems (UTM zones,
//! Gauss-Boaga, LV95, LAEA), the map is in lon/lat.

use crate::net;
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::io::Write;
use std::process::{Command, Stdio};

/// how to run the transformation (as the lidar adapters run their scripts)
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Runner {
    /// tools/reproject.py
    pub script: String,
    pub python: String,
    /// pinned packages: import name -> pip requirement
    pub packages: Vec<(String, String)>,
}

/// EPSG:4326, longitude/latitude on WGS 84 (EPSG Geodetic Parameter Dataset, code 4326)
pub const WGS84: u32 = 4326;
/// coordinates `bboxes_to` sends per box: its 4 corners and 4 edge midpoints, x and y each
const BOX_RING_COORDS: usize = 16;

/// the EPSG code in a CRS name as services write it: "EPSG:25830", "urn:ogc:def:crs:EPSG::25830",
/// "http://www.opengis.net/def/crs/EPSG/0/25830", "http://www.opengis.net/gml/srs/epsg.xml#25830";
/// OGC's CRS84 is lon/lat on WGS 84 (EPSG 4326 with the axes swapped, which callers state)
pub fn epsg_of(name: &str) -> Option<u32> {
    let l = name.to_lowercase();
    if l.ends_with("crs84") {
        return Some(WGS84);
    }
    if !l.contains("epsg") {
        return None;
    }
    let digits: String = l.chars().rev().take_while(|c| c.is_ascii_digit()).collect::<Vec<_>>().into_iter().rev().collect();
    digits.parse().ok()
}

/// x/y pairs (easting or longitude first) from EPSG `from` to EPSG `to`; a point PROJ cannot
/// transform is an error
pub fn transform(r: &Runner, from: u32, to: u32, xy: &[f64]) -> Result<Vec<f64>> {
    if from == to || xy.is_empty() {
        return Ok(xy.to_vec());
    }
    if net::offline() {
        // PROJ runs locally: offline only forbids the network, and the packages must be there
        for (module, _) in &r.packages {
            let ok = Command::new(&r.python).args(["-c", &format!("import {module}")]).output().with_context(|| format!("running {}", r.python))?.status.success();
            if !ok {
                bail!("python package {module} missing and offline");
            }
        }
    } else {
        crate::model::ensure(&r.python, &r.packages)?;
    }
    let script = map::defs::root().join(&r.script);
    let input = serde_json::json!({"from": format!("EPSG:{from}"), "to": format!("EPSG:{to}"), "xy": xy}).to_string();
    let mut child = Command::new(&r.python).arg(&script).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().with_context(|| format!("running {}", script.display()))?;
    let mut stdin = child.stdin.take().context("stdin")?;
    let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    let o = child.wait_with_output()?;
    writer.join().map_err(|_| anyhow::anyhow!("writing to {}", r.script))??;
    if !o.status.success() {
        bail!("{} failed: {}", r.script, String::from_utf8_lossy(&o.stderr).lines().rev().take(3).collect::<Vec<_>>().join(" | "));
    }
    let j: serde_json::Value = serde_json::from_slice(&o.stdout).with_context(|| format!("{} answered no JSON", r.script))?;
    let out: Vec<Option<f64>> = j["xy"].as_array().context("no xy in the answer")?.iter().map(|v| v.as_f64()).collect();
    if out.len() != xy.len() {
        bail!("{} gave {} numbers for {}", r.script, out.len(), xy.len());
    }
    if let Some(k) = out.iter().position(|v| v.is_none()) {
        bail!("EPSG:{from} -> EPSG:{to}: point ({}, {}) cannot be transformed", xy[k / 2 * 2], xy[k / 2 * 2 + 1]);
    }
    Ok(out.into_iter().flatten().collect())
}

/// lon/lat boxes (s, w, n, e) in EPSG `to` as (minx, miny, maxx, maxy), easting first: from each
/// box's corners and edge midpoints, whose extremes bound it (a projected box's edges bow, by far
/// less than a metre over the few hundred metres a place asks for); one transformation for all
pub fn bboxes_to(r: &Runner, boxes: &[(f64, f64, f64, f64)], to: u32) -> Result<Vec<(f64, f64, f64, f64)>> {
    let mut pts = vec![];
    for &(s, w, n, e) in boxes {
        let (mlat, mlon) = ((s + n) / 2.0, (w + e) / 2.0);
        pts.extend([w, s, mlon, s, e, s, e, mlat, e, n, mlon, n, w, n, w, mlat]);
    }
    let t = transform(r, WGS84, to, &pts)?;
    Ok(t.chunks(BOX_RING_COORDS)
        .map(|c| {
            let xs = c.iter().step_by(2);
            let ys = c.iter().skip(1).step_by(2);
            (xs.clone().copied().fold(f64::INFINITY, f64::min), ys.clone().copied().fold(f64::INFINITY, f64::min), xs.copied().fold(f64::NEG_INFINITY, f64::max), ys.copied().fold(f64::NEG_INFINITY, f64::max))
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn epsg_codes_from_service_names() {
        assert_eq!(epsg_of("urn:ogc:def:crs:EPSG::25830"), Some(25830));
        assert_eq!(epsg_of("http://www.opengis.net/def/crs/EPSG/0/6706"), Some(6706));
        assert_eq!(epsg_of("EPSG:3003"), Some(3003));
        assert_eq!(epsg_of("http://www.opengis.net/gml/srs/epsg.xml#2056"), Some(2056));
        assert_eq!(epsg_of("urn:ogc:def:crs:OGC:1.3:CRS84"), Some(4326));
        assert_eq!(epsg_of("LOCAL"), None);
    }
}
