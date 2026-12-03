use std::sync::Arc;

use crate::tuning::tuning;
use crate::{named, Command, Gait, Play};
use sim::map::{MapData, Vec2};
use sim::motion::Paths;

use super::Game;

const SIDESTEPS: [f32; 8] = [0.0, 0.0, 60.0, -60.0, 100.0, -100.0, 150.0, 0.0];

named!(Nav { Idle => "idle", Moving => "moving", Arrived => "arrived", Blocked => "blocked" });

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Drive {
    Idle,
    Dir { x: i16, y: i16, gait: Gait },
    Goto { to: Vec2, level: Option<usize>, gait: Gait, path: Vec<Way>, planned: u64, best: f32, stuck: u32 },
}

impl Drive {
    pub(super) fn route(&self) -> Vec<Vec2> {
        match self {
            Drive::Goto { path, .. } => path.iter().map(|w| w.at).collect(),
            _ => Vec::new(),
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
    let (map, w, snap) = (p.map(), p.world(), tuning().nav.goal_snap_m);
    let outdoors = |b: Vec2| Some(paths.find(me, b, snap)?.into_iter().map(|(at, over)| Way { at, up: over.map(|h| map.ground_height(at) + h), fine: false }).collect::<Vec<_>>());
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

fn axes(from: Vec2, to: Vec2) -> (i16, i16) {
    let d = (to - from).norm();
    ((d.x * 1000.0) as i16, (d.y * 1000.0) as i16)
}

impl Game {
    pub(super) fn set_dir(&mut self, dir: Vec2, gait: Gait) {
        let (x, y) = axes(Vec2::ZERO, dir);
        self.drive = Drive::Dir { x, y, gait };
    }

    pub(super) fn set_goto(&mut self, to: Vec2, level: Option<usize>, gait: Gait) -> Result<(), String> {
        let indoors = level.is_some() && house(self.play().map(), to).is_some();
        let to = if indoors {
            to
        } else {
            self.paths().snap(to, tuning().nav.goal_snap_m).ok_or_else(|| format!("there is no ground to stand on near ({:.0}, {:.0})", to.x, to.y))?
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
        let t = &tuning().nav;
        let (me, tick) = (self.me(), self.play().tick());
        if matches!(self.drive, Drive::Goto { stuck, .. } if (stuck + 1) % (t.stuck_jump * 2) == 0) {
            self.paths = None;
        }
        let paths = matches!(self.drive, Drive::Goto { .. }).then(|| self.paths());
        let Game { drive, rec, nav, queue, .. } = self;
        match drive {
            Drive::Idle => None,
            Drive::Dir { x, y, gait } => Some(Command::Move { x: *x, y: *y, gait: *gait }),
            Drive::Goto { to, level, gait, path, planned, best, stuck } => {
                let inside = rec.sim().modules.indoors.inside;
                if me.dist(*to) <= t.arrive_m && level.is_none_or(|l| inside.is_some_and(|i| i.level as usize == l)) {
                    (*nav, *drive) = (Nav::Arrived, Drive::Idle);
                    return None;
                }
                *stuck += 1;
                if *stuck >= t.stuck_give_up {
                    (*nav, *drive) = (Nav::Blocked, Drive::Idle);
                    return None;
                }
                if *stuck % t.stuck_jump == 0 {
                    queue.push_back(Command::Jump);
                }
                let z = rec.sim().world().shared.bodies[&rec.sim().world().shared.player].z;
                let reached = |path: &[Way]| path.first().is_some_and(|w| me.dist(w.at) <= if w.fine { t.door_m } else { t.waypoint_m } && w.up.is_none_or(|up| !w.fine || (up - z).abs() <= 0.7));
                if path.is_empty() || tick >= *planned + t.replan_ticks || *stuck % (t.stuck_jump * 2) == 0 || path.len() == 1 && reached(path) {
                    *planned = tick;
                    *path = plan(rec.sim(), &paths.expect("made for a goto"), me, *to, *level).filter(|p| !p.is_empty()).unwrap_or_else(|| vec![Way { at: *to, up: None, fine: false }]);
                    *best = left(me, z, path);
                }
                while path.len() > 1 && reached(path) {
                    path.remove(0);
                }
                if left(me, z, path) < *best - t.progress_m {
                    *best = left(me, z, path);
                    *stuck = 0;
                }
                if path[0].up.is_some_and(|up| up - z > t.hop_m && me.dist(path[0].at) <= t.hop_from_m) && tick % t.hop_every == 0 {
                    queue.push_back(Command::Jump);
                }
                let turn = if path[0].fine { 0.0 } else { SIDESTEPS[(*stuck / t.sidestep_ticks) as usize % SIDESTEPS.len()].to_radians() };
                let dir = (path[0].at - me).norm().rot(turn);
                Some(Command::Move { x: (dir.x * 1000.0) as i16, y: (dir.y * 1000.0) as i16, gait: *gait })
            }
        }
    }
}
