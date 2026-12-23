pub mod area;
pub mod building;
pub mod lot;
pub mod room;
pub mod street;

use anyhow::{bail, Result};
use map::gx::P;
use map::schema::Map;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Line,
    Area,
    Point,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Host {
    None,
    Wall { building: usize, edge: usize, along: f64 },
    Building(usize),
    Barrier { barrier: usize, along: f64 },
    Room { interior: usize, level: usize, room: usize },
}

#[derive(Clone, Debug)]
pub struct Site {
    pub p: P,
    pub dir: P,
    pub group: usize,
    pub z: f64,
    pub w: f64,
    pub host: Host,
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

pub struct Args<'a> {
    pub name: &'a str,
    pub step: f64,
    pub offset: f64,
    pub opt: &'a toml::Table,
    pub when: Option<&'a BTreeMap<String, Vec<String>>>,
    pub need_tags: bool,
}

impl Args<'_> {
    pub fn s(&self, k: &str) -> Option<&str> {
        self.opt.get(k).and_then(|v| v.as_str())
    }
    pub fn f(&self, k: &str) -> Option<f64> {
        self.opt.get(k).and_then(crate::common::num)
    }
    #[inline]
    pub fn allows(&self, k: &str, v: &str) -> bool {
        match self.when.and_then(|w| w.get(k)) {
            Some(vals) => matches_vals(vals, v),
            None => true,
        }
    }
}

pub type Family = fn(&Map, &Args) -> Option<Sites>;

pub const FAMILIES: &[Family] = &[street::sites, lot::sites, building::sites, area::sites, room::sites];

pub fn shape_of(name: &str) -> Option<Shape> {
    match name {
        "curb" | "sidewalk" | "carriageway" | "verge" | "lot_line" | "wall" | "water_edge" | "barrier" | "room_wall" | "room_opposite" => Some(Shape::Line),
        "lot_area" | "area" | "room_grid" => Some(Shape::Area),
        "corner" | "dead_end" | "lane_start" | "kerb_parking" | "island" | "lot_point" | "driveway" | "parking_bay" | "building_corner" | "door" | "tree" | "room_centre" | "room_corner" => Some(Shape::Point),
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

fn matches_vals(vals: &[String], v: &str) -> bool {
    let mut has_pos = false;
    let mut pos_ok = false;
    for x in vals {
        if let Some(neg) = x.strip_prefix('!') {
            if neg == v {
                return false;
            }
        } else {
            has_pos = true;
            if x == v || (x == "*" && !v.is_empty()) {
                pos_ok = true;
            }
        }
    }
    !has_pos || pos_ok
}

pub fn selects(s: &Site, when: &BTreeMap<String, Vec<String>>) -> bool {
    when.iter().all(|(k, vals)| {
        let v = s.tags.get(k).map(String::as_str).unwrap_or("");
        matches_vals(vals, v)
    })
}
