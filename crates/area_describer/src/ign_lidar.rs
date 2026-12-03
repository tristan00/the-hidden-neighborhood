use crate::build::Projection;
use crate::crs::lambert93;
use crate::layers::{self, Endpoint};
use crate::lidar::{self, asprs_standard, Cloud, CloudBuilder};
use crate::net::HttpClient;
use serde_json::Value;

pub fn covers(lat: f64, lon: f64) -> bool {
    (41.3..51.1).contains(&lat) && (-5.2..9.6).contains(&lon) && !crate::swiss::covers(lat, lon)
}

fn tiles_over(http: &HttpClient, bbox: (f64, f64, f64, f64)) -> Result<Vec<(String, String)>, String> {
    let ep = Endpoint::wfs("https://data.geopf.fr/wfs/ows", "IGNF_LIDAR-HD_METADONNEE:metadata", "application/json");
    let j = layers::fetch(http, "ign_lidar", &ep, bbox)?;
    let feats = j.get("features").and_then(Value::as_array).ok_or("LiDAR HD index: no features in the answer")?;
    let mut out: Vec<(String, String)> = feats
        .iter()
        .filter_map(|f| {
            let p = f.get("properties")?;
            let url = p.get("url_npl")?.as_str()?.to_string();
            let date = p.get("date_debut_acquisition").and_then(Value::as_str).unwrap_or("").trim_end_matches('Z').to_string();
            Some((url, date))
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out.dedup_by(|a, b| a.0 == b.0);
    Ok(out)
}

pub fn fetch_full(http: &HttpClient, bbox: (f64, f64, f64, f64), proj: &Projection) -> Result<Cloud, String> {
    let tiles = tiles_over(http, lidar::buffered(bbox, lidar::BUFFER_M))?;
    if tiles.is_empty() {
        return Err("no IGN LiDAR HD tile covers the square yet".into());
    }
    let mut cb = CloudBuilder::new(proj, lambert93)?;
    let mut dates: Vec<String> = Vec::new();
    for (url, date) in &tiles {
        let bytes = http.get_retry(url, 900, 3)?;
        cb.push_las(&bytes, asprs_standard)?;
        if !date.is_empty() {
            dates.push(date.clone());
        }
    }
    dates.sort();
    dates.dedup();
    let date = match (dates.first(), dates.last()) {
        (Some(a), Some(z)) if a != z => format!("{a}/{z}"),
        (Some(a), _) => a.clone(),
        _ => String::new(),
    };
    cb.finish_full("IGN_LiDAR_HD", 0, Some(date), "IGN LiDAR HD tiles hold no points over the square")
}

pub fn fetch(http: &HttpClient, bbox: (f64, f64, f64, f64), proj: &Projection) -> Result<Cloud, String> {
    let full = fetch_full(http, bbox, proj)?;
    Ok(lidar::thin_to(&full, lidar::budget_for(proj.size)))
}
