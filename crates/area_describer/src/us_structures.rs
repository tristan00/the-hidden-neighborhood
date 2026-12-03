
use crate::layers::{self, Endpoint};
use crate::overture::Footprint;
use serde_json::Value;

const LAYER: Endpoint = Endpoint::arcgis(
    "https://services2.arcgis.com/FiaPA4ga0iQKduv3/arcgis/rest/services/USA_Structures_View/FeatureServer/0",
    "1=1",
    "OCC_CLS,PRIM_OCC,HEIGHT,OUTBLDG",
);

pub fn fetch(http: &crate::net::HttpClient, bbox: (f64, f64, f64, f64)) -> Result<Vec<Footprint>, String> {
    let j = layers::fetch(http, "FEMA USA Structures", &LAYER, bbox)?;
    let feats = j.get("features").and_then(Value::as_array).ok_or("FEMA USA Structures: no features")?;
    let mut out = Vec::new();
    for f in feats {
        let Some(ring) = f.get("geometry").and_then(layers::geojson_outer_ring) else { continue };
        let p = f.get("properties");
        let s = |k: &str| p.and_then(|p| p.get(k)).and_then(Value::as_str).unwrap_or("").to_string();
        let prim = s("PRIM_OCC");
        let outbuilding = !s("OUTBLDG").is_empty();
        let class = if outbuilding {
            "shed"
        } else if prim.starts_with("Single Family") || prim.starts_with("Manufactured") {
            "house"
        } else if prim.starts_with("Multi") {
            "apartments"
        } else {
            "yes"
        };
        out.push(Footprint {
            ring,
            height_m: p.and_then(|p| p.get("HEIGHT")).and_then(Value::as_f64).filter(|h| *h > 0.0),
            class: class.to_string(),
            source: "FEMA USA Structures".into(),
            subtype: s("OCC_CLS").to_lowercase(),
            ..Default::default()
        });
    }
    Ok(out)
}
