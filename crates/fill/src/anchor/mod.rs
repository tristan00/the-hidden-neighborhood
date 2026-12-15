//! Anchors: where a kind of object can stand. An anchor family turns the map into sites (a point,
//! the way it faces, what it belongs to, and tags a table row can select on). `place` measures how
//! often the observed objects of a kind stand at an anchor's sites and fills the rest; `street`
//! and `network` use the same sites.
//!
//! A family is one file with one function; add a file and list its function in `FAMILIES` to give
//! the table new anchor names (`room`: the rooms of interiors).

pub mod area;
pub mod building;
pub mod lot;
pub mod room;
pub mod street;

use anyhow::{bail, Result};
use map::gx::P;
use map::schema::Map;
use std::collections::BTreeMap;

/// how a site stands for its anchor: a step along a line, a cell of an area, or one point
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// `w` is the length (m) the site stands for
    Line,
    /// `w` is the area (m²) the site stands for
    Area,
    /// one site per feature (a door, a junction, a roof)
    Point,
}

/// what a site is fixed to, for objects drawn on it
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Host {
    None,
    /// a building's wall: ring edge index and distance along it
    Wall { building: usize, edge: usize, along: f64 },
    /// a building as a whole (its roof)
    Building(usize),
    /// a barrier line and the distance along it
    Barrier { barrier: usize, along: f64 },
    /// a room of a building's interior (indices into `interiors`, its levels, the level's rooms)
    Room { interior: usize, level: usize, room: usize },
}

#[derive(Clone, Debug)]
pub struct Site {
    pub p: P,
    /// unit direction the site faces (out from a wall, towards a street, along a line)
    pub dir: P,
    /// what the site belongs to (a street, a lot, a building, an area): shares are measured per group
    pub group: usize,
    /// height (m) over the ground (a roof's ridge)
    pub z: f64,
    /// the length or area the site stands for (see `Shape`)
    pub w: f64,
    pub host: Host,
    /// what a row can select on (class, side, use, kind, ...)
    pub tags: BTreeMap<String, String>,
}

impl Site {
    pub fn new(p: P, dir: P, group: usize, w: f64) -> Self {
        Site { p, dir, group, z: 0.0, w, host: Host::None, tags: BTreeMap::new() }
    }
    pub fn tag(mut self, k: &str, v: impl Into<String>) -> Self {
        self.tags.insert(k.into(), v.into());
        self
    }
}

pub struct Sites {
    pub shape: Shape,
    pub list: Vec<Site>,
}

/// what a row asks of an anchor
pub struct Args<'a> {
    pub name: &'a str,
    /// step (m) between sites along lines, or cell size (m) of area grids
    pub step: f64,
    /// distance (m) out from the anchor's line along the site's direction
    pub offset: f64,
    /// anchor options from the table row (`at`)
    pub opt: &'a toml::Table,
    /// optional `when` filter from the row so anchors can reject unmatched features before building sites
    pub when: Option<&'a BTreeMap<String, Vec<String>>>,
    /// whether the caller reads `Site.tags` after filtering (e.g. `@tag` attrs or `with`)
    pub need_tags: bool,
}

impl Args<'_> {
    pub fn s(&self, k: &str) -> Option<&str> {
        self.opt.get(k).and_then(|v| v.as_str())
    }
    pub fn f(&self, k: &str) -> Option<f64> {
        self.opt.get(k).and_then(crate::common::num)
    }
    /// whether `when` allows value `v` for tag key `k`
    #[inline]
    pub fn allows(&self, k: &str, v: &str) -> bool {
        match self.when.and_then(|w| w.get(k)) {
            Some(vals) => vals.iter().any(|x| x == v || x.strip_prefix('!').is_some_and(|n| n != v) || x == "*" && !v.is_empty()),
            None => true,
        }
    }
}

/// a family: Some(sites) when it knows the anchor's name
pub type Family = fn(&Map, &Args) -> Option<Sites>;

pub const FAMILIES: &[Family] = &[street::sites, lot::sites, building::sites, area::sites, room::sites];

/// the shape an anchor produces, if known statically (lets `place` skip discarded probe passes)
pub fn shape_of(name: &str) -> Option<Shape> {
    match name {
        "curb" | "sidewalk" | "carriageway" | "verge" | "lot_line" | "wall" | "water_edge" | "bridge" | "barrier" | "room_wall" | "room_opposite" => Some(Shape::Line),
        "lot_area" | "area" | "room_grid" => Some(Shape::Area),
        "corner" | "dead_end" | "lane_start" | "lot_point" | "building_corner" | "door" | "roof" | "tree" | "room_centre" | "room_corner" => Some(Shape::Point),
        _ => None,
    }
}

pub fn sites(m: &Map, a: &Args) -> Result<Sites> {
    for f in FAMILIES {
        if let Some(mut s) = f(m, a) {
            if let Some(w) = a.when {
                if !matches!(a.name, "area" | "room_wall" | "room_opposite" | "room_centre" | "room_corner" | "room_grid") {
                    s.list.retain(|x| selects(x, w));
                }
            }
            return Ok(s);
        }
    }
    bail!("no anchor {} (crates/fill/src/anchor)", a.name)
}

/// whether a site's tags hold one of the listed values for every key of `when`
pub fn selects(s: &Site, when: &BTreeMap<String, Vec<String>>) -> bool {
    when.iter().all(|(k, vals)| {
        let v = s.tags.get(k).map(String::as_str).unwrap_or("");
        vals.iter().any(|x| x == v || x.strip_prefix('!').is_some_and(|n| n != v) || x == "*" && !v.is_empty())
    })
}
