
use std::collections::BTreeMap;

use bevy::prelude::*;
use sim::humans::Alert;
use sim::map::{MapData, Vec2 as MapVec2};
use sim::{EntityId, TICKS_PER_SECOND};

use crate::session::Session;
use crate::ui::humans::{figures, FigureKind, FigureView};
use crate::ui::overhead::Overhead;

pub const CELL: f32 = 5.0;
pub const SIGHT: f32 = 30.0;
pub const ALERT_MEMORY_TICKS: u64 = 8 * TICKS_PER_SECOND as u64;

#[derive(Clone, Debug, PartialEq)]
pub struct Marker {
    pub kind: FigureKind,
    pub pos: MapVec2,
    pub seen_tick: u64,
    pub alert: Alert,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum PlaceKind {
    Den,
    Cache,
}

#[derive(Clone, Debug, PartialEq)]
pub struct KnownPlace {
    pub kind: PlaceKind,
    pub pos: MapVec2,
    pub label: String,
}

#[derive(Resource, Clone, Debug)]
pub struct Knowledge {
    pub cols: usize,
    pub rows: usize,
    explored: Vec<bool>,
    pub markers: BTreeMap<EntityId, Marker>,
    pub places: Vec<KnownPlace>,
    pub you: MapVec2,
    pub revision: u64,
    last_observed: Option<MapVec2>,
}

fn dist(a: MapVec2, b: MapVec2) -> f32 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
}

fn in_poly(p: MapVec2, poly: &[MapVec2]) -> bool {
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn nearby_buildings(map: &MapData, from: MapVec2) -> Vec<&[MapVec2]> {
    let r = SIGHT + 2.0;
    map.buildings
        .iter()
        .filter(|b| {
            let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for p in &b.footprint {
                x0 = x0.min(p.x);
                y0 = y0.min(p.y);
                x1 = x1.max(p.x);
                y1 = y1.max(p.y);
            }
            x1 >= from.x - r && x0 <= from.x + r && y1 >= from.y - r && y0 <= from.y + r
        })
        .map(|b| b.footprint.as_slice())
        .collect()
}

fn first_wall(buildings: &[&[MapVec2]], from: MapVec2, to: MapVec2) -> f32 {
    let d = dist(from, to);
    let steps = (d / 1.0).ceil().max(1.0) as u32;
    for i in 0..=steps {
        let f = i as f32 / steps as f32;
        let p = MapVec2::new(from.x + (to.x - from.x) * f, from.y + (to.y - from.y) * f);
        if buildings.iter().any(|b| in_poly(p, b)) {
            return d * f;
        }
    }
    f32::INFINITY
}

impl Knowledge {
    pub fn new(map: &MapData) -> Knowledge {
        let cols = (map.width / CELL).ceil() as usize + 1;
        let rows = (map.height / CELL).ceil() as usize + 1;
        Knowledge {
            cols,
            rows,
            explored: vec![false; cols * rows],
            markers: BTreeMap::new(),
            places: Vec::new(),
            you: map.spawn,
            revision: 0,
            last_observed: None,
        }
    }

    pub fn cell_explored(&self, cx: i64, cy: i64) -> bool {
        cx >= 0 && cy >= 0 && (cx as usize) < self.cols && (cy as usize) < self.rows && self.explored[cy as usize * self.cols + cx as usize]
    }

    pub fn is_explored(&self, p: MapVec2) -> bool {
        self.cell_explored((p.x / CELL).floor() as i64, (p.y / CELL).floor() as i64)
    }

    pub fn explored_cells(&self) -> usize {
        self.explored.iter().filter(|e| **e).count()
    }

    pub fn learn_place(&mut self, kind: PlaceKind, pos: MapVec2, label: impl Into<String>) {
        let label = label.into();
        self.places.retain(|p| !(p.kind == kind && dist(p.pos, pos) < 1.0));
        self.places.push(KnownPlace { kind, pos, label });
        self.revision += 1;
    }

    pub fn observe(&mut self, map: &MapData, you: MapVec2, figs: &[FigureView], tick: u64) -> bool {
        let mut changed = self.last_observed.is_none_or(|p| dist(p, you) > 0.01);
        self.you = you;
        self.last_observed = Some(you);
        let walls = nearby_buildings(map, you);
        let (c0, c1) = (((you.x - SIGHT) / CELL).floor() as i64, ((you.x + SIGHT) / CELL).ceil() as i64);
        let (r0, r1) = (((you.y - SIGHT) / CELL).floor() as i64, ((you.y + SIGHT) / CELL).ceil() as i64);
        for cy in r0..=r1 {
            for cx in c0..=c1 {
                if cx < 0 || cy < 0 || cx as usize >= self.cols || cy as usize >= self.rows {
                    continue;
                }
                let i = cy as usize * self.cols + cx as usize;
                if self.explored[i] {
                    continue;
                }
                let centre = MapVec2::new((cx as f32 + 0.5) * CELL, (cy as f32 + 0.5) * CELL);
                let d = dist(you, centre);
                if d <= SIGHT && d <= first_wall(&walls, you, centre) + CELL {
                    self.explored[i] = true;
                    changed = true;
                }
            }
        }
        for f in figs {
            if !f.visible || dist(you, f.pos) > SIGHT || dist(you, f.pos) > first_wall(&walls, you, f.pos) + 1.5 {
                continue;
            }
            let m = Marker { kind: f.kind, pos: f.pos, seen_tick: tick, alert: f.alert };
            if self.markers.get(&f.id) != Some(&m) {
                self.markers.insert(f.id, m);
                changed = true;
            }
        }
        if changed {
            self.revision += 1;
        }
        changed
    }

    pub fn alert_level(&self, now: u64) -> Alert {
        let rank = |a: Alert| match a {
            Alert::Unaware => 0,
            Alert::Curious => 1,
            Alert::Searching => 2,
            Alert::Chasing => 3,
        };
        self.markers
            .values()
            .filter(|m| now.saturating_sub(m.seen_tick) <= ALERT_MEMORY_TICKS)
            .map(|m| m.alert)
            .max_by_key(|a| rank(*a))
            .unwrap_or(Alert::Unaware)
    }
}

pub struct KnowledgePlugin;

impl Plugin for KnowledgePlugin {
    fn build(&self, app: &mut App) {
        let knowledge = Knowledge::new(app.world().resource::<Session>().sim().map());
        app.insert_resource(knowledge).add_systems(Update, observe);
    }
}

fn observe(session: Res<Session>, overhead: Res<Overhead>, mut knowledge: ResMut<Knowledge>) {
    if overhead.on {
        return;
    }
    let w = session.sim().world();
    let you = w.shared.bodies[&w.shared.player].pos;
    let figs = figures(w);
    knowledge.observe(session.sim().map(), you, &figs, w.shared.tick);
}
