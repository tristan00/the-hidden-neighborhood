use std::sync::Arc;

use crate::{Command, Gait, Play};
use sim::map::{MapData, Vec2};
use sim::motion::Paths;

use super::Game;

const SIDESTEPS: [f32; 8] = [0.0, 0.0, 60.0, -60.0, 100.0, -100.0, 150.0, 0.0];
const GOAL_SNAP_M: f32 = 3.0;
const ARRIVE_M: f32 = 0.85;
const WAYPOINT_M: f32 = 0.9;
const DOOR_M: f32 = 0.45;
const REPLAN_TICKS: u64 = 40;
const STUCK_JUMP: u32 = 24;
const STUCK_GIVE_UP: u32 = 120;
const SIDESTEP_TICKS: u32 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nav {
    Idle,
    Moving,
    Arrived,
    Blocked,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Drive {
    Idle,
    Goto { to: Vec2, level: Option<usize>, gait: Gait, path: Vec<Way>, planned: u64, best: f32, stuck: u32 },
}

impl Drive {
    pub(super) fn route(&self) -> Vec<Vec2> {
        match self {
            Drive::Goto { path, .. } => path.iter().map(|w| w.at).collect(),
            Drive::Idle => Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Way {
    at: Vec2,
    up: Option<f32>,
    fine: bool,
}

fn house(map: &MapData, p: Vec2) -> Option<&sim::map::Interior> {
    map.interiors.iter().find(|it| sim::map::point_in_polygon(p, &map.buildings[it.building as usize].footprint))
}

fn plan(p: &Play, paths: &Paths, me: Vec2, to: Vec2, level: Option<usize>) -> Option<Vec<Way>> {
    let (map, w) = (p.map(), p.world());
    let outdoors = |b: Vec2| Some(paths.find(me, b, GOAL_SNAP_M)?.into_iter().map(|(at, over)| Way { at, up: over.map(|h| map.ground_height(at) + h), fine: false }).collect::<Vec<_>>());
    let here = p.modules.indoors.inside.map(|i| (i.building as usize, i.level as usize));
    let there = level.and_then(|l| house(map, to).map(|it| (it.building as usize, l)));
    let route = |b: usize, from: Option<(Vec2, usize)>, goal: Option<(Vec2, usize)>| {
        let d = w.shared.movers.drivers.get(&w.shared.player)?;
        Some(sim::motion::indoors::route(&w.shared.movers.world, d.traits(), b, from, goal)?.into_iter().map(|(at, z)| Way { at, up: Some(z), fine: true }).collect::<Vec<_>>())
    };
    match (here, there) {
        (Some((a, la)), Some((b, lb))) if a == b => route(a, Some((me, la)), Some((to, lb))).or_else(|| route(a, Some((me, la)), None)),
        (Some((a, la)), _) => route(a, Some((me, la)), None).or_else(|| outdoors(to)),
        (None, Some((b, lb))) => route(b, None, Some((to, lb))).and_then(|r| Some(outdoors(r[0].at)?.into_iter().chain(r).collect())),
        (None, None) => outdoors(to),
    }
}

fn left(me: Vec2, z: f32, path: &[Way]) -> f32 {
    path.first().map_or(0.0, |w| me.dist(w.at) + w.up.filter(|_| w.fine).map_or(0.0, |u| (u - z).abs()))
        + path.windows(2).map(|w| w[0].at.dist(w[1].at)).sum::<f32>()
}

impl Game {
    pub fn set_goto(&mut self, to: Vec2, level: Option<usize>, gait: Gait) -> Result<(), String> {
        let indoors = level.is_some() && house(self.play().map(), to).is_some();
        let to = if indoors {
            to
        } else {
            self.paths().snap(to, GOAL_SNAP_M).ok_or_else(|| format!("nowhere to stand near ({:.0}, {:.0})", to.x, to.y))?
        };
        self.drive = Drive::Goto { to, level, gait, path: Vec::new(), planned: 0, best: f32::MAX, stuck: 0 };
        self.nav = Nav::Moving;
        Ok(())
    }

    fn paths(&mut self) -> Arc<Paths> {
        let sh = &self.rec.sim().world().shared;
        let d = &sh.movers.drivers[&sh.player];
        self.paths.get_or_insert_with(|| Arc::new(Paths::build(&sh.movers.world, d.traits(), &d.body.shape, &sh.movers.fixed))).clone()
    }

    pub(super) fn steer(&mut self) -> Option<Command> {
        let (me, tick) = (self.me(), self.play().tick());
        if matches!(self.drive, Drive::Goto { stuck, .. } if (stuck + 1) % (STUCK_JUMP * 2) == 0) {
            self.paths = None;
        }
        let paths = matches!(self.drive, Drive::Goto { .. }).then(|| self.paths());
        let Game { drive, rec, nav, queue, .. } = self;
        match drive {
            Drive::Idle => None,
            Drive::Goto { to, level, gait, path, planned, best, stuck } => {
                let inside = rec.sim().modules.indoors.inside;
                if me.dist(*to) <= ARRIVE_M && level.is_none_or(|l| inside.is_some_and(|i| i.level as usize == l)) {
                    (*nav, *drive) = (Nav::Arrived, Drive::Idle);
                    return None;
                }
                *stuck += 1;
                if *stuck >= STUCK_GIVE_UP {
                    (*nav, *drive) = (Nav::Blocked, Drive::Idle);
                    return None;
                }
                if *stuck % STUCK_JUMP == 0 {
                    queue.push_back(Command::Jump);
                }
                let z = rec.sim().world().shared.bodies[&rec.sim().world().shared.player].z;
                let reached = |path: &[Way]| path.first().is_some_and(|w| me.dist(w.at) <= if w.fine { DOOR_M } else { WAYPOINT_M } && w.up.is_none_or(|up| !w.fine || (up - z).abs() <= 0.7));
                if path.is_empty() || tick >= *planned + REPLAN_TICKS || *stuck % (STUCK_JUMP * 2) == 0 || path.len() == 1 && reached(path) {
                    *planned = tick;
                    *path = plan(rec.sim(), &paths.expect("goto paths"), me, *to, *level).filter(|p| !p.is_empty()).unwrap_or_else(|| vec![Way { at: *to, up: None, fine: false }]);
                    *best = left(me, z, path);
                }
                while path.len() > 1 && reached(path) {
                    path.remove(0);
                }
                if left(me, z, path) < *best - 0.15 {
                    *best = left(me, z, path);
                    *stuck = 0;
                }
                if path[0].up.is_some_and(|up| up - z > 0.35 && me.dist(path[0].at) <= 1.2) && tick % 12 == 0 {
                    queue.push_back(Command::Jump);
                }
                let turn = if path[0].fine { 0.0 } else { SIDESTEPS[(*stuck / SIDESTEP_TICKS) as usize % SIDESTEPS.len()].to_radians() };
                let dir = (path[0].at - me).norm().rot(turn);
                Some(Command::Move { x: (dir.x * 1000.0) as i16, y: (dir.y * 1000.0) as i16, gait: *gait })
            }
        }
    }
}
