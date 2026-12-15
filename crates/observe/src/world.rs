//! The world: the shared state every concept reads and writes while a map is built.

use map::claims::{ByKind, Claim};
use map::defs;
use crate::est;
use map::gx::{self, rect_poly, P};
use map::ledger::Ledger;
use map::schema::{Building, Lot, Map, Surface};
use map::raster::Raster;
use anyhow::Result;
use geo::MultiPolygon;
use serde::de::DeserializeOwned;

#[derive(Clone, Debug)]
pub struct Place {
    pub lat: f64,
    pub lon: f64,
    pub half: f64,
    pub label: String,
}

/// a building while the map is built
#[derive(Clone)]
pub struct Bld {
    pub b: Building,
    pub poly: MultiPolygon,
    pub claim: Claim,
}

/// one street edge of the network
#[derive(Clone, Debug)]
pub struct Edge {
    pub street: usize,
    pub pts: Vec<P>,
    /// carriageway half-widths, left and right
    pub hw: [f64; 2],
    /// the narrowest the carriageway may be (its lanes)
    pub min_hw: f64,
    /// the narrowest the carriageway's half can be made by walls beside it
    pub floor_hw: f64,
    pub verge: [f64; 2],
    pub walk: [f64; 2],
    pub bridge: bool,
    pub width_inferred: bool,
    /// the width is stated by a tag or observed in mapped kerbs
    pub width_stated: bool,
    /// the carriageway's edge on each side is a mapped kerb (or carriageway area): walls never move it
    pub kerb_seen: [bool; 2],
    /// a raised curb lines the carriageway
    pub curbed: bool,
    /// the street has no traffic lanes: its whole width is walking surface
    pub shared: bool,
    /// offset of a separately mapped sidewalk line on each side, if any
    pub walk_line: [Option<f64>; 2],
}

impl Default for Net {
    fn default() -> Self {
        Net { edges: vec![], carriage: gx::empty(), shared: gx::empty(), kerbside: gx::empty(), outer: gx::empty() }
    }
}

impl Edge {
    /// distance from the centreline to the outer edge (property line) on side s (0 left, 1 right)
    pub fn outer(&self, s: usize) -> f64 {
        self.hw[s] + self.verge[s] + self.walk[s]
    }
}

#[derive(Clone)]
pub struct Net {
    pub edges: Vec<Edge>,
    /// carriageways of streets with traffic lanes
    pub carriage: MultiPolygon,
    /// the whole width of streets with no traffic lanes (pedestrian streets, shared living streets):
    /// walking surface, not carriageway
    pub shared: MultiPolygon,
    pub kerbside: MultiPolygon,
    pub outer: MultiPolygon,
}

/// the house's frame: centre, front normal (toward the street), tangent
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub c: P,
    pub n: P,
    /// distance from the centre to the front wall along n
    pub d_front: f64,
}

#[derive(Clone)]
pub struct LotW {
    pub rec: Lot,
    pub poly: MultiPolygon,
    pub house: Option<usize>,
    /// frontage segments (on the lot boundary, facing a street)
    pub front: Vec<(P, P)>,
    pub frame: Option<Frame>,
    /// point where the lot is entered from the street when it has no frontage
    pub access: Option<P>,
    pub drive: Option<MultiPolygon>,
    pub walk: Option<MultiPolygon>,
}

impl LotW {
    pub fn new(id: usize, poly: MultiPolygon, source: &str, land_use: &str) -> Self {
        LotW {
            rec: Lot { id, rings: gx::rings_of(&poly), land_use: land_use.into(), source: source.into(), ..Default::default() },
            poly,
            house: None,
            front: vec![],
            frame: None,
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

pub struct World {
    pub place: Place,
    pub half: f64,
    pub bounds: MultiPolygon,
    pub facts: ByKind,
    pub evidence: ByKind,
    pub ledger: Ledger,
    pub rasters: Vec<Raster>,
    pub bld: Vec<Bld>,
    pub net: Net,
    pub blocks: MultiPolygon,
    pub lots: Vec<LotW>,
    /// surfaces drawn by lot concepts outside lots (drive aprons): verge and open land keep clear
    pub paved: Vec<MultiPolygon>,
    /// where the curb is lowered (drive aprons, crossings)
    pub cuts: Vec<MultiPolygon>,
    /// land surfaced by mapped areas (pitches, parking, water)
    pub mapped: MultiPolygon,
    /// aerial land cover, when imagery exists
    /// the canopy raster sees young, small trees (set by the canopy concept)
    pub canopy_sees_small_trees: bool,
    pub cover: Option<crate::cover::Cover>,
    pub map: Map,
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
            net: Net::default(),
            blocks: gx::empty(),
            lots: vec![],
            paved: vec![],
            cuts: vec![],
            mapped: gx::empty(),
            cover: None,
            canopy_sees_small_trees: false,
            map: Map::default(),
        }
    }

    /// a concept's definition, with measured values resolved from this place's evidence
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

    /// mapped address points carrying a house number, keyed consistently as normalized `(street, housenumber[, unit])`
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

    pub fn surface(&mut self, kind: &str, m: &MultiPolygon, lot: Option<usize>, inferred: bool, source: &str) {
        let m = gx::inter(m, &self.bounds);
        if m.0.is_empty() {
            return;
        }
        self.map.surfaces.push(Surface { kind: kind.into(), rings: gx::rings_of(&m), lot, inferred, source: source.into(), lift: 0.0, area_use: String::new(), filled_by: String::new(), material: String::new(), colour: Vec::new() });
    }
}
