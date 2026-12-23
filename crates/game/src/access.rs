use crate::def;
use anyhow::Result;
use map::schema::Map;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccessDef {
    pub public_use: Vec<String>,
}

pub fn private_lots(map: &Map) -> Result<Vec<bool>> {
    let d: AccessDef = def("access")?;
    Ok(map
        .lots
        .iter()
        .map(|l| {
            let u = l.land_use.to_lowercase();
            let public = d.public_use.iter().any(|w| u.contains(w.as_str()));
            !public && (l.house.is_some() || !l.buildings.is_empty())
        })
        .collect())
}
