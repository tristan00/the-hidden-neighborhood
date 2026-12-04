use crate::layers::{arcgis_attributes, within};
use crate::net::HttpClient;
use area::Civic;

struct Provider {
    name: &'static str,
    covers: (f64, f64, f64, f64),
    url: &'static str,
    field: &'static str,
}

const PROVIDERS: &[Provider] = &[
    Provider {
        name: "DC DPW Solid Waste Collection Schedule (Open Data DC)",
        covers: (38.79, -77.12, 39.00, -76.90),
        url: "https://maps2.dcgis.dc.gov/dcgis/rest/services/DCGIS_DATA/Public_Service_WebMercator/MapServer/2",
        field: "DAY",
    },
    Provider {
        name: "Seattle SPU Residential Garbage Routes (Seattle Open Data)",
        covers: (47.49, -122.44, 47.74, -122.23),
        url: "https://services.arcgis.com/ZOyb2t4B0UYuYNYH/arcgis/rest/services/Residential_Garbage_Routes/FeatureServer/0",
        field: "PCKUP_DAY",
    },
    Provider {
        name: "NYC DSNY Refuse Collection Schedule (NYC Open Data)",
        covers: (40.49, -74.26, 40.92, -73.70),
        url: "https://services.arcgis.com/uKN48PkxmWiqJM9q/arcgis/rest/services/DSNY_FREQUENCIES/FeatureServer/0",
        field: "FREQ_REFUSE",
    },
];

pub fn covers(lat: f64, lon: f64) -> bool {
    PROVIDERS.iter().any(|p| within(lat, lon, p.covers))
}

fn parse_weekday(text: &str) -> Option<u8> {
    let t = text.to_ascii_lowercase();
    [("mon", 1), ("tue", 2), ("wed", 3), ("thu", 4), ("fri", 5), ("sat", 6), ("sun", 7)]
        .into_iter()
        .find(|(k, _)| t.contains(k))
        .map(|(_, d)| d)
}

pub fn fetch(http: &HttpClient, lat: f64, lon: f64, bbox: (f64, f64, f64, f64)) -> Result<Civic, String> {
    for p in PROVIDERS.iter().filter(|p| within(lat, lon, p.covers)) {
        let Ok(rows) = arcgis_attributes(http, &format!("{}/query", p.url), bbox, "1=1", p.field, 10) else { continue };
        if let Some(d) = rows.iter().find_map(|a| a.get(p.field)?.as_str().and_then(parse_weekday)) {
            return Ok(Civic { source: p.name.into(), waste_day: Some(d) });
        }
    }
    Err("no open municipal waste-collection schedule covers this location".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weekday_parser_reads_collection_day_strings() {
        assert_eq!(parse_weekday("Tuesday/Friday"), Some(2));
        assert_eq!(parse_weekday("Mon, Thu"), Some(1));
        assert_eq!(parse_weekday("MON"), Some(1));
        assert_eq!(parse_weekday("Thursday"), Some(4));
        assert_eq!(parse_weekday("unknown"), None);
    }
}
