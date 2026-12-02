use crate::json::{self, Json};
use std::path::Path;

fn s(o: &Json, k: &str) -> String {
    o.get(k).and_then(Json::as_str).unwrap_or("").to_string()
}

fn load_aerial(o: &Json, size: f64) -> crate::aerial::Aerial {
    let w = o.get("w").and_then(Json::as_f64).unwrap() as usize;
    let h = o.get("h").and_then(Json::as_f64).unwrap() as usize;
    let has_nir = o.get("has_nir").and_then(|v| match v { Json::Bool(b) => Some(*b), _ => None }).unwrap_or(false);
    let raw = std::fs::read(s(o, "path")).unwrap();
    let n = w * h;
    let (rgb, nir) = if has_nir {
        let mut rgb = Vec::with_capacity(n * 3);
        let mut nir = Vec::with_capacity(n);
        for i in 0..n {
            rgb.extend_from_slice(&raw[i * 4..i * 4 + 3]);
            nir.push(raw[i * 4 + 3]);
        }
        (rgb, nir)
    } else {
        (raw[..n * 3].to_vec(), vec![0u8; n])
    };
    crate::aerial::Aerial { w, h, size, rgb, nir, date: s(o, "date"), items: s(o, "items") }
}

fn load_overture(path: &str) -> Vec<crate::overture::Footprint> {
    let j = json::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
    j.as_arr().unwrap().iter().map(|o| {
        let ring = o.get("ring").unwrap().as_arr().unwrap().iter().map(|p| {
            let a = p.as_arr().unwrap();
            (a[0].as_f64().unwrap(), a[1].as_f64().unwrap())
        }).collect();
        crate::overture::Footprint {
            ring,
            height_m: o.get("height_m").and_then(Json::as_f64),
            floors: o.get("floors").and_then(Json::as_f64),
            class: s(o, "class"),
            source: s(o, "source"),
            subtype: s(o, "subtype"),
            roof_shape: s(o, "roof_shape"),
            roof_height_m: o.get("roof_height_m").and_then(Json::as_f64),
            roof_material: s(o, "roof_material"),
            facade_material: s(o, "facade_material"),
            height_source: s(o, "height_source"),
        }
    }).collect()
}

fn load_parcels(path: &str) -> Vec<crate::parcels::Parcel> {
    let j = json::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
    j.as_arr().unwrap().iter().map(|o| {
        let ring = o.get("ring").unwrap().as_arr().unwrap().iter().map(|p| {
            let a = p.as_arr().unwrap();
            (a[0].as_f64().unwrap(), a[1].as_f64().unwrap())
        }).collect();
        let b = |k: &str| o.get(k).and_then(|v| match v { Json::Bool(b) => Some(*b), _ => None }).unwrap_or(false);
        crate::parcels::Parcel {
            ring,
            storeys: o.get("storeys").and_then(Json::as_f64).map(|v| v as f32),
            year_built: o.get("year_built").and_then(Json::as_f64).map(|v| v as u16),
            residential: b("residential"),
            surveyed: b("surveyed"),
            source: s(o, "source"),
        }
    }).collect()
}

fn load_cloud(o: &Json, size: f64) -> crate::lidar::Cloud {
    let raw = std::fs::read(s(o, "path")).unwrap();
    let n = raw.len() / 16;
    let f = |i: usize, k: usize| f32::from_le_bytes(raw[i * 16 + k * 4..i * 16 + k * 4 + 4].try_into().unwrap());
    let mut points = Vec::with_capacity(n);
    for i in 0..n {
        points.push(crate::lidar::Point {
            x: f(i, 0),
            y: f(i, 1),
            z: f(i, 2),
            class: raw[i * 16 + 12],
            ret: raw[i * 16 + 13],
            nret: raw[i * 16 + 14],
        });
    }
    crate::lidar::Cloud {
        raw_points: points.len() as u64,
        points,
        size,
        work_unit: s(o, "work_unit"),
        year: o.get("year").and_then(Json::as_f64).unwrap_or(2020.0) as u32,
        date: String::new(),
        raster: false,
    }
}

fn load_hag(o: &Json, size: f64) -> crate::lidar::Cloud {
    let w = o.get("w").and_then(Json::as_f64).unwrap() as usize;
    let h = o.get("h").and_then(Json::as_f64).unwrap() as usize;
    let raw = std::fs::read(s(o, "path")).unwrap();
    let v: Vec<f32> = (0..w * h).map(|i| f32::from_le_bytes(raw[i * 4..i * 4 + 4].try_into().unwrap())).collect();
    let dtm = crate::elevation::Raster { w, h, v: vec![0.0; w * h] };
    crate::elevation::raster_cloud(&crate::elevation::Raster { w, h, v }, &dtm, size, "offline", 2020)
}

pub fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let job_path = Path::new(&args[0]);
    let out_path = Path::new(&args[1]);
    let meta = json::parse(&std::fs::read_to_string(job_path).unwrap()).unwrap();
    let lat = meta.get("lat").and_then(Json::as_f64).unwrap();
    let lon = meta.get("lon").and_then(Json::as_f64).unwrap();
    let size = meta.get("size").and_then(Json::as_f64).unwrap();
    let osm_text = std::fs::read_to_string(s(&meta, "osm")).unwrap_or_default();
    let buildings = meta.get("overture").and_then(Json::as_str).map(load_overture);
    let parcels = meta.get("parcels").and_then(Json::as_str).map(load_parcels);
    let aerial = meta.get("photo").map(|o| load_aerial(o, size));
    let fine = meta.get("fine").map(|o| load_aerial(o, size));
    let lidar = meta.get("cloud").map(|o| load_cloud(o, size)).or_else(|| meta.get("hag").map(|o| load_hag(o, size)));
    let src = crate::Sources {
        overpass: &osm_text,
        parcels: parcels.as_deref(),
        aerial: aerial.as_ref(),
        lidar: lidar.as_ref(),
        fine: fine.as_ref(),
        places: None,
        buildings: buildings.as_deref(),
        layers: &[],
        cover: None,
        canopy: None,
        fr_buildings: None,
        ch: None,
        de: None,
        lod2: None,
        british_buildings: None,
    };
    let area = crate::describe_from(lat, lon, size, &src).unwrap();
    std::fs::write(out_path, area.to_json()).unwrap();
}
