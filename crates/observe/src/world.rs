use crate::est;
use anyhow::Result;
use geo::MultiPolygon;
use map::area::{ObservedArea, ObservedBuilding, ObservedLot, ObservedSurface};
use map::claims::{ByKind, Claim};
use map::defs;
use map::gx::{self, rect_poly, P};
use map::ledger::Ledger;
use map::raster::Raster;
use serde::de::DeserializeOwned;

#[derive(Clone, Debug)]
pub struct Place {
    pub lat: f64,
    pub lon: f64,
    pub half: f64,
    pub label: String,
}

#[derive(Clone)]
pub struct Bld {
    pub b: ObservedBuilding,
    pub poly: MultiPolygon,
    pub claim: Claim,
}

#[derive(Clone, Debug)]
pub struct Edge {
    pub street: usize,
    pub pts: Vec<P>,
    pub hw: [Option<f64>; 2],
    pub verge: [Option<f64>; 2],
    pub walk: [Option<f64>; 2],
    pub bridge: bool,
    pub kerb_seen: [bool; 2],
    pub curbed: Option<bool>,
    pub shared: bool,
    pub walk_line: [Option<f64>; 2],
}

impl Default for Net {
    fn default() -> Self {
        Net { edges: vec![], carriage: gx::empty(), shared: gx::empty(), kerbside: gx::empty(), outer: gx::empty() }
    }
}

impl Edge {
    pub fn outer(&self, s: usize) -> f64 {
        self.hw[s].unwrap_or(0.0) + self.verge[s].unwrap_or(0.0) + self.walk[s].unwrap_or(0.0)
    }
}

#[derive(Clone)]
pub struct Net {
    pub edges: Vec<Edge>,
    pub carriage: MultiPolygon,
    pub shared: MultiPolygon,
    pub kerbside: MultiPolygon,
    pub outer: MultiPolygon,
}

#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub c: P,
    pub n: P,
    pub d_front: f64,
}

#[derive(Clone)]
pub struct LotW {
    pub rec: ObservedLot,
    pub poly: MultiPolygon,
    pub front: Vec<(P, P)>,
    pub access: Option<P>,
    pub drive: Option<MultiPolygon>,
    pub walk: Option<MultiPolygon>,
}

impl LotW {
    pub fn new(id: usize, poly: MultiPolygon, source: &str, land_use: Option<String>) -> Self {
        LotW {
            rec: ObservedLot { id, rings: gx::rings_of(&poly), land_use, source: source.into(), ..Default::default() },
            poly,
            front: vec![],
            access: None,
            drive: None,
            walk: None,
        }
    }
    pub fn flag(&mut self, f: &str) {
        if !self.rec.flags.iter().any(|x| x == f) {
            self.rec.flags.push(f.into());
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SolarCandidate {
    pub bld: usize,
    pub prob: f64,
}

pub struct World {
    pub place: Place,
    pub half: f64,
    pub bounds: MultiPolygon,
    pub facts: ByKind,
    pub evidence: ByKind,
    pub ledger: Ledger,
    pub rasters: Vec<Raster>,
    pub bld: Vec<Bld>,
    pub solar_candidates: Vec<SolarCandidate>,
    pub net: Net,
    pub blocks: MultiPolygon,
    pub lots: Vec<LotW>,
    pub paved: Vec<MultiPolygon>,
    pub cuts: Vec<MultiPolygon>,
    pub mapped: MultiPolygon,
    pub canopy_sees_small_trees: bool,
    pub lidar_veg_trusted: bool,
    pub cover: Option<crate::cover::Cover>,
    pub area: ObservedArea,
}

impl World {
    pub fn new(place: Place, facts: ByKind, evidence: Vec<Claim>, ledger: Ledger) -> Self {
        let half = place.half;
        World {
            place,
            half,
            bounds: gx::mp(rect_poly(-half, -half, half, half)),
            facts,
            evidence: ByKind::new(evidence),
            ledger,
            rasters: vec![],
            bld: vec![],
            solar_candidates: vec![],
            net: Net::default(),
            blocks: gx::empty(),
            lots: vec![],
            paved: vec![],
            cuts: vec![],
            mapped: gx::empty(),
            cover: None,
            canopy_sees_small_trees: false,
            lidar_veg_trusted: true,
            area: ObservedArea::default(),
        }
    }

    pub fn def<T: DeserializeOwned>(&mut self, name: &str) -> Result<T> {
        let key = format!("concepts/{name}");
        let mut v = defs::raw(&key)?;
        est::resolve(&mut v, name, &self.evidence, &mut self.ledger)?;
        defs::typed(v, &key)
    }

    pub fn raster(&self, source: &str) -> Option<&Raster> {
        self.rasters.iter().find(|r| r.source == source)
    }

    pub fn in_bounds(&self, p: P) -> bool {
        p.x.abs() <= self.half && p.y.abs() <= self.half
    }

    pub fn addresses(&self, include_unit: bool) -> Vec<(P, String)> {
        let text = |c: &map::claims::Claim, k: &str| -> Option<String> {
            match c.attrs.get(k)? {
                serde_json::Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
                serde_json::Value::Number(n) => Some(n.to_string()),
                _ => None,
            }
        };
        self.facts
            .get("address")
            .iter()
            .filter_map(|c| {
                let p = c.point()?;
                let hn = text(c, "housenumber")?;
                let st = c.s("street").unwrap_or("").trim().to_lowercase();
                let key = if include_unit {
                    format!("{st}|{}|{}", hn.to_lowercase(), text(c, "unit").unwrap_or_default().to_lowercase())
                } else {
                    format!("{st}|{}", hn.to_lowercase())
                };
                Some((p, key))
            })
            .collect()
    }

    pub fn surface(&mut self, kind: &str, m: &MultiPolygon, lot: Option<usize>, source: &str) {
        let m = gx::inter(m, &self.bounds);
        if m.0.is_empty() {
            return;
        }
        self.area.surfaces.push(ObservedSurface {
            kind: kind.into(),
            rings: gx::rings_of(&m),
            lot,
            source: source.into(),
            lift: None,
            area_use: None,
            material: None,
            colour: None,
        });
    }
}
