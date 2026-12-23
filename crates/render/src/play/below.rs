use super::Play;
use crate::assets::ModelLibrary;
use crate::camera::to_bevy;
use crate::defs::Defs;
use crate::material::{self, Table, World};
use crate::TheMap;
use bevy::prelude::*;
use map::schema::Map;
use render_kit::{Builder, Paint, Rgb};
use serde::Deserialize;
use sim::body::solids::{DenBurrow, Solids};
use sim::kingdom::DenBuild;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct BelowDef {
    pub under: f64,
    pub reach: f64,
    pub step: f64,
    pub hole: f64,
    pub sides: usize,
    pub drains: Vec<String>,
    pub wall: f64,
    pub joint: f64,
    pub collar: f64,
    pub lip: f64,
    pub water: f64,
    pub chamber: f64,
    pub light: f64,
    pub light_range: f64,
    pub light_lift: f64,
    pub pipe_colour: Rgb,
    pub water_colour: Rgb,
    pub den_reach: f64,
    pub den_warm: Rgb,
    pub den_light_gain: f64,
    pub den_light_range: f64,
    pub den: BTreeMap<String, DenShape>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DenRoom {
    pub c: [f64; 2],
    pub f: [f64; 2],
    pub z0: f64,
    pub w: f64,
    pub d: f64,
    pub h: f64,
    pub mouth: [f64; 3],
    pub throat: [f64; 3],
    pub r: f64,
}

impl DenRoom {
    pub fn along(&self, p: [f64; 3]) -> (f64, f64) {
        let a = self.mouth;
        let ab = [self.throat[0] - a[0], self.throat[1] - a[1], self.throat[2] - a[2]];
        let l2 = (ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2]).max(1e-9);
        let t = (((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1] + (p[2] - a[2]) * ab[2]) / l2).clamp(0.0, 1.0);
        let q = self.axis(t);
        (t, ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt())
    }

    pub fn axis(&self, t: f64) -> [f64; 3] {
        let (a, b) = (self.mouth, self.throat);
        [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
    }

    pub fn holds(&self, p: [f64; 3], pad: f64) -> bool {
        self.contains(p, pad) || (self.r > 0.0 && self.along(p).1 <= self.r + pad)
    }

    pub fn local(&self, p: [f64; 3]) -> [f64; 3] {
        let u = [self.f[1], -self.f[0]];
        let r = [p[0] - self.c[0], p[1] - self.c[1]];
        [r[0] * u[0] + r[1] * u[1], r[0] * self.f[0] + r[1] * self.f[1], p[2] - self.z0]
    }

    pub fn world(&self, l: [f64; 3]) -> [f64; 3] {
        let u = [self.f[1], -self.f[0]];
        [self.c[0] + u[0] * l[0] + self.f[0] * l[1], self.c[1] + u[1] * l[0] + self.f[1] * l[1], self.z0 + l[2]]
    }

    pub fn clamp(&self, p: [f64; 3], margin: f64) -> [f64; 3] {
        let l = self.local(p);
        let hw = (self.w * 0.5 - margin).max(0.05);
        let hd = (self.d * 0.5 - margin).max(0.05);
        let top = (self.h - margin).max(margin + 0.05);
        self.world([l[0].clamp(-hw, hw), l[1].clamp(-hd, hd), l[2].clamp(margin, top)])
    }

    pub fn contains(&self, p: [f64; 3], pad: f64) -> bool {
        let l = self.local(p);
        l[0].abs() <= self.w * 0.5 + pad && l[1].abs() <= self.d * 0.5 + pad && l[2] >= -pad && l[2] <= self.h + pad
    }
}

pub fn den_room(db: &DenBurrow) -> (DenRoom, f64) {
    let (c, f, z0, w, d, h) = (db.chamber, db.facing, db.floor_z, db.width, db.depth, db.ceil_z - db.floor_z);
    if db.is_box {
        let mid = [c[0], c[1], z0 + h * 0.5];
        return (DenRoom { c, f, z0, w, d, h, mouth: mid, throat: mid, r: 0.0 }, 0.0);
    }
    let r = db.tunnel_r();
    let front = [c[0] + f[0] * d * 0.5, c[1] + f[1] * d * 0.5];
    let mouth = [db.mouth[0], db.mouth[1], db.mouth_z - r * 0.42];
    let throat = [front[0], front[1], z0 + r * TUNNEL_THROAT_LIFT];
    (DenRoom { c, f, z0, w, d, h, mouth, throat, r }, r)
}

pub fn hole_bore(db: &DenBurrow, room: &DenRoom, tunnel_r: f64, hole: [f64; 2], hz: f64) -> Vec<[f64; 3]> {
    let l = room.local([hole[0], hole[1], room.z0]);
    let k = ((room.w * 0.5) / l[0].abs().max(1e-6)).min((room.d * 0.5) / l[1].abs().max(1e-6));
    let end = room.world([l[0] * k, l[1] * k, tunnel_r * TUNNEL_THROAT_LIFT]);
    let top = [hole[0], hole[1], hz - tunnel_r - 0.08];
    let to_c = [db.chamber[0] - hole[0], db.chamber[1] - hole[1]];
    let len = to_c[0].hypot(to_c[1]).max(1e-4);
    let ramp = (len - db.depth * 0.5).clamp(HOLE_RAMP_MIN_M, HOLE_RAMP_M);
    let run = (end[0] - hole[0]).hypot(end[1] - hole[1]);
    if ramp + HOLE_FLAT_MIN_M >= run {
        return vec![top, end];
    }
    let mid = [hole[0] + to_c[0] / len * ramp, hole[1] + to_c[1] / len * ramp, end[2]];
    vec![top, mid, end]
}

pub fn hole_room(db: &DenBurrow, room: &DenRoom, tunnel_r: f64, hole: [f64; 2], hz: f64) -> DenRoom {
    let path = hole_bore(db, room, tunnel_r, hole, hz);
    let (top, end) = (path[0], path[path.len() - 1]);
    let throat = if path.len() > 2 { path[1] } else { end };
    let out = [hole[0] - db.chamber[0], hole[1] - db.chamber[1]];
    let ol = out[0].hypot(out[1]).max(1e-6);
    let f = [out[0] / ol, out[1] / ol];
    let flat = (throat[0] - end[0]).hypot(throat[1] - end[1]);
    let c = [(throat[0] + end[0]) * 0.5, (throat[1] + end[1]) * 0.5];
    DenRoom { c, f, z0: room.z0, w: (tunnel_r + HOLE_ROOM_SLACK_M) * 2.0, d: flat.max(HOLE_FLAT_MIN_M), h: room.h, mouth: top, throat, r: tunnel_r }
}

const HOLE_RAMP_M: f64 = 2.0;
const HOLE_RAMP_MIN_M: f64 = 0.3;
const HOLE_FLAT_MIN_M: f64 = 0.3;
const HOLE_ROOM_SLACK_M: f64 = 0.12;
const TUNNEL_LIP_M: f64 = 0.12;
const TUNNEL_THROAT_LIFT: f64 = 1.08;
const TUNNEL_LIP_SINK_M: f64 = 0.04;
const TUNNEL_INSET_R: f64 = 0.6;
const POCKET_AROUND: usize = 36;
const POCKET_UP: usize = 8;
const POCKET_ROUND: f64 = 4.0;
const POCKET_BULGE: f64 = 0.5;
const POCKET_JITTER: [f64; 2] = [-0.03, 0.07];
const POCKET_CALM_M: [f64; 2] = [0.08, 0.3];
const POCKET_SEAM_SEARCH_M: [f64; 2] = [-0.6, 0.4];
const APPLE_R_M: f64 = 0.036;
const BRACE_STEP_M: f64 = 0.4;
const APPLE_PILE_M: f64 = 0.075;
const APPLES_SHOWN: usize = 6;

pub fn den_room_at(solids: &Solids, d: &BelowDef, p: [f64; 2], z: f64) -> Option<DenRoom> {
    let q = [p[0], p[1], z];
    let rooms: Vec<DenRoom> = solids
        .den_burrows
        .iter()
        .filter(|db| (db.mouth[0] - p[0]).hypot(db.mouth[1] - p[1]) <= d.den_reach || db.holes.iter().any(|(h, _)| (h[0] - p[0]).hypot(h[1] - p[1]) <= d.den_reach))
        .flat_map(|db| {
            let (room, r) = den_room(db);
            let holes = if db.is_box { vec![] } else { db.holes.iter().map(|&(h, hz)| hole_room(db, &room, r, h, hz)).collect() };
            std::iter::once(room).chain(holes)
        })
        .filter(|room| room.holds(q, 0.3))
        .collect();
    let miss = |room: &DenRoom| if room.contains(q, 0.0) { 0.0 } else if room.r > 0.0 { room.along(q).1 } else { f64::INFINITY };
    rooms.into_iter().min_by(|a, b| miss(a).total_cmp(&miss(b)).then(a.local(q)[1].abs().total_cmp(&b.local(q)[1].abs())))
}

pub fn den_light_lumens(d: &BelowDef, ev100: f64) -> f32 {
    (d.den_light_gain * ev100.exp2()) as f32
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct DenShape {
    pub material: String,
    pub colour: Rgb,
}

pub struct RoomLightState {
    pub lit_windows: Vec<Vec3>,
    pub open_stores: BTreeSet<usize>,
    pub sleeping_buildings: BTreeSet<usize>,
    pub has_sim_lights: bool,
}

fn parse_hours_open(hours: &str, hour: f64) -> bool {
    let h = hours.trim();
    if h.is_empty() {
        return (8.0..20.5).contains(&hour);
    }
    if h.contains("24/7") {
        return true;
    }
    if let Some((a, b)) = h.split_once('-') {
        let parse_t = |s: &str| -> Option<f64> {
            let tok = s.split_whitespace().last().unwrap_or(s).trim_matches(|c: char| !c.is_ascii_digit() && c != ':');
            let (hh, mm) = tok.split_once(':').unwrap_or((tok, "0"));
            Some(hh.parse::<f64>().ok()? + mm.parse::<f64>().ok()? / 60.0)
        };
        if let (Some(open), Some(close)) = (parse_t(a), parse_t(b)) {
            return if close >= open { hour >= open && hour < close } else { hour >= open || hour < close };
        }
    }
    (8.0..20.5).contains(&hour)
}

pub fn room_light_state(play: &Play) -> RoomLightState {
    let s = &play.rec.sim;
    let sim_lights = s.lights();
    let lit_windows: Vec<Vec3> = sim_lights
        .iter()
        .filter_map(|l| match l {
            sim::senses::Light::Window { p, z } => Some(to_bevy([p[0], p[1], *z])),
            _ => None,
        })
        .collect();
    let hour = s.clock.hour();
    let mut open_stores = BTreeSet::new();
    for st in &s.layer.stores {
        if parse_hours_open(&st.hours, hour) {
            open_stores.insert(st.building);
        }
    }
    let mut awake_in: BTreeSet<usize> = BTreeSet::new();
    let mut asleep_in: BTreeSet<usize> = BTreeSet::new();
    for (idx, a) in s.agents.iter().enumerate() {
        if let Some(bi) = a.body.indoor {
            if sim::kingdom::is_asleep(s, idx) || a.sheltered {
                asleep_in.insert(bi);
            } else {
                awake_in.insert(bi);
            }
        }
    }
    let sleeping_buildings: BTreeSet<usize> = asleep_in.into_iter().filter(|bi| !awake_in.contains(bi)).collect();
    RoomLightState {
        has_sim_lights: !lit_windows.is_empty(),
        lit_windows,
        open_stores,
        sleeping_buildings,
    }
}

pub fn indoor_cut_box(play: &Play) -> Option<([f32; 4], f32)> {
    let s = &play.rec.sim;
    let focus = s.player.map(|i| &s.agents[i])?;
    let bi = focus.body.indoor?;
    let bl = s.map.buildings.get(bi)?;
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for p in bl.rings.iter().flatten() {
        lo[0] = lo[0].min(p[0]);
        lo[1] = lo[1].min(p[1]);
        hi[0] = hi[0].max(p[0]);
        hi[1] = hi[1].max(p[1]);
    }
    if !lo[0].is_finite() {
        return None;
    }
    let pad = 0.55;
    let bevy_bb = [
        (lo[0] - pad) as f32,
        -(hi[1] + pad) as f32,
        (hi[0] + pad) as f32,
        -(lo[1] - pad) as f32,
    ];
    let bg = bl.ground.unwrap_or(0.0) + bl.base;
    let agent_z = focus.body.z;
    let ceil_z = s
        .map
        .interiors
        .iter()
        .find(|it| it.building == bi)
        .and_then(|it| {
            it.levels
                .iter()
                .filter(|lvl| agent_z >= bg + lvl.z - 0.35 && agent_z <= bg + lvl.z + lvl.height + 0.25)
                .min_by(|a, b| ((bg + a.z) - agent_z).abs().total_cmp(&((bg + b.z) - agent_z).abs()))
                .map(|lvl| bg + lvl.z + lvl.height - 0.08)
        })
        .unwrap_or(agent_z + 2.55);
    Some((bevy_bb, ceil_z as f32))
}

fn tube_frame(a: [f64; 3], e: [f64; 3]) -> Option<([f64; 3], [f64; 3], [f64; 3])> {
    let d = [e[0] - a[0], e[1] - a[1], e[2] - a[2]];
    let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if l <= 1e-4 {
        return None;
    }
    let u = [d[0] / l, d[1] / l, d[2] / l];
    let h = (u[0] * u[0] + u[1] * u[1]).sqrt();
    let s = if h > 0.0 { [-u[1] / h, u[0] / h, 0.0] } else { [1.0, 0.0, 0.0] };
    let t = [u[1] * s[2] - u[2] * s[1], u[2] * s[0] - u[0] * s[2], u[0] * s[1] - u[1] * s[0]];
    Some((u, s, t))
}

fn tube(b: &mut Builder, a: [f64; 3], e: [f64; 3], r: f64, sides: usize, paint: &Paint) {
    let Some((_, s, t)) = tube_frame(a, e) else { return };
    let rad = |k: usize| {
        let ang = std::f64::consts::TAU * k as f64 / sides as f64;
        let (ca, sa) = (ang.cos(), ang.sin());
        [s[0] * ca + t[0] * sa, s[1] * ca + t[1] * sa, s[2] * ca + t[2] * sa]
    };
    let at = |c: [f64; 3], n: [f64; 3]| [c[0] + n[0] * r, c[1] + n[1] * r, c[2] + n[2] * r];
    for k in 0..sides {
        let (n0, n1) = (rad(k), rad(k + 1));
        let (ni0, ni1) = ([-n0[0], -n0[1], -n0[2]], [-n1[0], -n1[1], -n1[2]]);
        let (p0, p1, q0, q1) = (at(a, n0), at(a, n1), at(e, n0), at(e, n1));
        b.quad_n(p0, p1, q1, q0, [n0, n1, n1, n0], paint);
        b.quad_n(p0, q0, q1, p1, [ni0, ni0, ni1, ni1], paint);
    }
}

fn pipe_collar(b: &mut Builder, c: [f64; 3], dir: [f64; 3], r_in: f64, r_out: f64, sides: usize, paint: &Paint) {
    let Some((_, s, t)) = tube_frame(c, [c[0] + dir[0], c[1] + dir[1], c[2] + dir[2]]) else { return };
    let pt = |k: usize, r: f64| {
        let ang = std::f64::consts::TAU * k as f64 / sides as f64;
        let (ca, sa) = (ang.cos(), ang.sin());
        [c[0] + (s[0] * ca + t[0] * sa) * r, c[1] + (s[1] * ca + t[1] * sa) * r, c[2] + (s[2] * ca + t[2] * sa) * r]
    };
    for k in 0..sides {
        let (i0, i1, o0, o1) = (pt(k, r_in), pt(k + 1, r_in), pt(k, r_out), pt(k + 1, r_out));
        b.quad(i0, o0, o1, i1, paint);
        b.quad(i0, i1, o1, o0, paint);
    }
}

fn pipe_cap(b: &mut Builder, c: [f64; 3], dir: [f64; 3], r: f64, sides: usize, paint: &Paint) {
    let Some((_, s, t)) = tube_frame(c, [c[0] + dir[0], c[1] + dir[1], c[2] + dir[2]]) else { return };
    let pt = |k: usize| {
        let ang = std::f64::consts::TAU * k as f64 / sides as f64;
        let (ca, sa) = (ang.cos(), ang.sin());
        [c[0] + (s[0] * ca + t[0] * sa) * r, c[1] + (s[1] * ca + t[1] * sa) * r, c[2] + (s[2] * ca + t[2] * sa) * r]
    };
    for k in 0..sides {
        let (p0, p1) = (pt(k), pt(k + 1));
        b.tri(c, p0, p1, paint);
        b.tri(c, p1, p0, paint);
    }
}

fn lerp(a: [f64; 3], e: [f64; 3], f: f64) -> [f64; 3] {
    [a[0] + (e[0] - a[0]) * f, a[1] + (e[1] - a[1]) * f, a[2] + (e[2] - a[2]) * f]
}

struct PortalLight {
    pos: Vec3,
    dir: Vec3,
    intensity: f32,
    range: f32,
}

#[derive(Clone)]
struct PipeHole {
    angle: f64,
    z_mid: f64,
    radius: f64,
}

fn ang_diff(a: f64, b: f64) -> f64 {
    let mut d = (a - b).rem_euclid(std::f64::consts::TAU);
    if d > std::f64::consts::PI {
        d -= std::f64::consts::TAU;
    }
    d.abs()
}

#[allow(clippy::too_many_arguments)]
fn draw_chamber(
    b: &mut Builder,
    p: [f64; 2],
    cr: f64,
    z_sump: f64,
    z_inv: f64,
    z_top: f64,
    sides: usize,
    holes: &[PipeHole],
    pipe: &Paint,
    bench_paint: &Paint,
    water: &Paint,
    iron: &Paint,
    earth: &Paint,
    is_manhole: bool,
) {
    let cone_h = if is_manhole && (z_top - z_inv) > 1.35 { 0.62 } else { 0.0 };
    let z_cyl_top = (z_top - cone_h).max(z_inv + 0.4);
    let nz = (((z_cyl_top - z_sump) / 0.28).ceil() as usize).clamp(3, 24);
    let dz = (z_cyl_top - z_sump) / nz as f64;
    let rad_n = |k: usize| {
        let a = std::f64::consts::TAU * k as f64 / sides as f64;
        [a.cos(), a.sin(), 0.0]
    };
    let ring = |k: usize, rad: f64, z: f64| {
        let n = rad_n(k);
        [p[0] + n[0] * rad, p[1] + n[1] * rad, z]
    };
    let outer_r = cr + 0.22;
    for iz in 0..nz {
        let z0 = z_sump + iz as f64 * dz;
        let z1 = z0 + dz;
        let zm = 0.5 * (z0 + z1);
        for k in 0..sides {
            let am = std::f64::consts::TAU * (k as f64 + 0.5) / sides as f64;
            let cut = holes.iter().any(|h| {
                let half_ang = (h.radius / cr.max(0.25)).min(0.95).asin() * 1.06;
                let da = ang_diff(am, h.angle);
                let dz_h = (zm - h.z_mid).abs();
                da < half_ang && dz_h < h.radius * 1.04
            });
            let (n0, n1) = (rad_n(k), rad_n(k + 1));
            let (ni0, ni1) = ([-n0[0], -n0[1], 0.0], [-n1[0], -n1[1], 0.0]);
            if !cut {
                let (p0, p1, q0, q1) = (ring(k, cr, z0), ring(k + 1, cr, z0), ring(k, cr, z1), ring(k + 1, cr, z1));
                b.quad_n(p0, q0, q1, p1, [ni0, ni0, ni1, ni1], pipe);
                b.quad_n(p0, p1, q1, q0, [n0, n1, n1, n0], pipe);
            }
            let cut_outer = holes.iter().any(|h| {
                let half_ang = ((h.radius * 0.94) / outer_r.max(0.25)).min(0.92).asin();
                let da = ang_diff(am, h.angle);
                let dz_h = (zm - h.z_mid).abs();
                da < half_ang && dz_h < h.radius * 0.92
            });
            if !cut_outer {
                let (o0, o1, u0, u1) = (ring(k, outer_r, z0), ring(k + 1, outer_r, z0), ring(k, outer_r, z1), ring(k + 1, outer_r, z1));
                b.quad(o0, u0, u1, o1, earth);
            }
        }
    }
    let collar_r = cr + 0.48;
    let z_shell_top = z_top - 0.03;
    if cone_h > 0.0 {
        let neck_r = (cr * 0.52).clamp(0.28, 0.36);
        for k in 0..sides {
            let (n0, n1) = (rad_n(k), rad_n(k + 1));
            let (ni0, ni1) = ([-n0[0], -n0[1], 0.0], [-n1[0], -n1[1], 0.0]);
            let (p0, p1, q0, q1) = (ring(k, cr, z_cyl_top), ring(k + 1, cr, z_cyl_top), ring(k, neck_r, z_top), ring(k + 1, neck_r, z_top));
            b.quad_n(p0, q0, q1, p1, [ni0, ni0, ni1, ni1], pipe);
            b.quad_n(p0, p1, q1, q0, [n0, n1, n1, n0], pipe);
            let (o0, o1, u0, u1) = (ring(k, outer_r, z_cyl_top), ring(k + 1, outer_r, z_cyl_top), ring(k, outer_r, z_shell_top), ring(k + 1, outer_r, z_shell_top));
            b.quad(o0, u0, u1, o1, earth);
        }
        let lid_z = z_top - 0.04;
        for k in 0..sides {
            b.tri([p[0], p[1], lid_z], ring(k + 1, neck_r, lid_z), ring(k, neck_r, lid_z), iron);
            b.tri([p[0], p[1], z_shell_top], ring(k + 1, collar_r, z_shell_top), ring(k, collar_r, z_shell_top), earth);
        }
    } else {
        for k in 0..sides {
            let (p0, p1, q0, q1) = (ring(k, cr, z_shell_top), ring(k + 1, cr, z_shell_top), ring(k, collar_r, z_shell_top), ring(k + 1, collar_r, z_shell_top));
            b.quad(p0, q0, q1, p1, earth);
        }
    }
    let z_earth_bot = z_sump - 0.28;
    for k in 0..sides {
        b.tri([p[0], p[1], z_sump], ring(k, cr, z_sump), ring(k + 1, cr, z_sump), bench_paint);
        b.tri([p[0], p[1], z_earth_bot], ring(k, outer_r, z_earth_bot), ring(k + 1, outer_r, z_earth_bot), earth);
        let (o0, o1, u0, u1) = (ring(k, outer_r, z_earth_bot), ring(k + 1, outer_r, z_earth_bot), ring(k, outer_r, z_sump), ring(k + 1, outer_r, z_sump));
        b.quad(o0, u0, u1, o1, earth);
    }
    let flow_ang = holes.first().map_or(0.0, |h| h.angle);
    let flow_dir = [flow_ang.cos(), flow_ang.sin()];
    let side_dir = [-flow_dir[1], flow_dir[0]];
    let chan_hw = (cr * 0.34).clamp(0.14, 0.38);
    let bench_z = z_inv + 0.14;
    for sgn in [-1.0, 1.0] {
        let a = [p[0] - flow_dir[0] * cr * 0.85 + side_dir[0] * sgn * chan_hw, p[1] - flow_dir[1] * cr * 0.85 + side_dir[1] * sgn * chan_hw];
        let c = [p[0] + flow_dir[0] * cr * 0.85 + side_dir[0] * sgn * chan_hw, p[1] + flow_dir[1] * cr * 0.85 + side_dir[1] * sgn * chan_hw];
        let out_a = [a[0] + side_dir[0] * sgn * (cr - chan_hw).max(0.08), a[1] + side_dir[1] * sgn * (cr - chan_hw).max(0.08)];
        let out_c = [c[0] + side_dir[0] * sgn * (cr - chan_hw).max(0.08), c[1] + side_dir[1] * sgn * (cr - chan_hw).max(0.08)];
        if sgn > 0.0 {
            b.quad([a[0], a[1], z_inv], [c[0], c[1], z_inv], [out_c[0], out_c[1], bench_z], [out_a[0], out_a[1], bench_z], bench_paint);
        } else {
            b.quad([out_a[0], out_a[1], bench_z], [out_c[0], out_c[1], bench_z], [c[0], c[1], z_inv], [a[0], a[1], z_inv], bench_paint);
        }
    }
    let wz = z_inv + 0.06;
    b.quad(
        [p[0] - flow_dir[0] * cr * 0.88 - side_dir[0] * chan_hw * 0.94, p[1] - flow_dir[1] * cr * 0.88 - side_dir[1] * chan_hw * 0.94, wz],
        [p[0] - flow_dir[0] * cr * 0.88 + side_dir[0] * chan_hw * 0.94, p[1] - flow_dir[1] * cr * 0.88 + side_dir[1] * chan_hw * 0.94, wz],
        [p[0] + flow_dir[0] * cr * 0.88 + side_dir[0] * chan_hw * 0.94, p[1] + flow_dir[1] * cr * 0.88 + side_dir[1] * chan_hw * 0.94, wz],
        [p[0] + flow_dir[0] * cr * 0.88 - side_dir[0] * chan_hw * 0.94, p[1] + flow_dir[1] * cr * 0.88 - side_dir[1] * chan_hw * 0.94, wz],
        water,
    );
    if is_manhole && (z_top - z_inv) > 0.9 {
        let ladder_ang = flow_ang + std::f64::consts::FRAC_PI_2;
        let ln = [ladder_ang.cos(), ladder_ang.sin()];
        let lt = [-ln[1], ln[0]];
        let mut rz = z_inv + 0.35;
        while rz < z_top - 0.25 {
            let wall_r = if rz > z_cyl_top && cone_h > 0.0 {
                let frac = ((rz - z_cyl_top) / cone_h).clamp(0.0, 1.0);
                let neck_r = (cr * 0.52).clamp(0.28, 0.36);
                cr * (1.0 - frac) + neck_r * frac
            } else {
                cr
            };
            let stand_r = (wall_r - 0.11).max(0.12);
            let p_l = [p[0] + ln[0] * stand_r - lt[0] * 0.16, p[1] + ln[1] * stand_r - lt[1] * 0.16, rz];
            let p_r = [p[0] + ln[0] * stand_r + lt[0] * 0.16, p[1] + ln[1] * stand_r + lt[1] * 0.16, rz];
            let w_l = [p[0] + ln[0] * wall_r - lt[0] * 0.16, p[1] + ln[1] * wall_r - lt[1] * 0.16, rz];
            let w_r = [p[0] + ln[0] * wall_r + lt[0] * 0.16, p[1] + ln[1] * wall_r + lt[1] * 0.16, rz];
            tube(b, p_l, p_r, 0.014, 6, iron);
            tube(b, p_l, w_l, 0.012, 6, iron);
            tube(b, p_r, w_r, 0.012, 6, iron);
            rz += 0.30;
        }
    }
}

fn round_opening(openings: &[([f64; 2], f64)], cell: [f64; 4]) -> bool {
    let (xm, ym) = (0.5 * (cell[0] + cell[2]), 0.5 * (cell[1] + cell[3]));
    openings.iter().any(|(op, rad)| (xm - op[0]).hypot(ym - op[1]) < *rad)
}

fn bore_meets_cell(a: [f64; 2], e: [f64; 2], rad: f64, cell: [f64; 4]) -> bool {
    let n = (((e[0] - a[0]).hypot(e[1] - a[1]) / BORE_STEP_M).ceil() as usize).max(1);
    (0..=n).any(|i| {
        let t = i as f64 / n as f64;
        let q = [a[0] + (e[0] - a[0]) * t, a[1] + (e[1] - a[1]) * t];
        let dx = (cell[0] - q[0]).max(q[0] - cell[2]).max(0.0);
        let dy = (cell[1] - q[1]).max(q[1] - cell[3]).max(0.0);
        dx.hypot(dy) < rad
    })
}

const BORE_STEP_M: f64 = 0.1;
const BORE_PAD_M: f64 = 0.15;

fn draw_soil_enclosure(
    b: &mut Builder,
    ground: &dyn Fn([f64; 2]) -> f64,
    at: [f64; 2],
    span: f64,
    z_floor: f64,
    open_cell: &dyn Fn([f64; 4]) -> bool,
    earth: &Paint,
) {
    let step = 2.5;
    let n = ((span * 2.0 / step).ceil() as usize).clamp(8, 36);
    let cell = (span * 2.0) / n as f64;
    let x0 = at[0] - span;
    let y0 = at[1] - span;
    let ceil_at = |x: f64, y: f64| ground([x, y]) - 0.18;

    for j in 0..n {
        let ya = y0 + j as f64 * cell;
        let yb = ya + cell;
        for i in 0..n {
            let xa = x0 + i as f64 * cell;
            let xb = xa + cell;
            if open_cell([xa, ya, xb, yb]) {
                continue;
            }
            let p00 = [xa, ya, ceil_at(xa, ya)];
            let p10 = [xb, ya, ceil_at(xb, ya)];
            let p11 = [xb, yb, ceil_at(xb, yb)];
            let p01 = [xa, yb, ceil_at(xa, yb)];
            b.quad(p00, p01, p11, p10, earth);
        }
    }

    let x1 = x0 + span * 2.0;
    let y1 = y0 + span * 2.0;
    b.quad([x0, y0, z_floor], [x1, y0, z_floor], [x1, y1, z_floor], [x0, y1, z_floor], earth);

    for i in 0..n {
        let xa = x0 + i as f64 * cell;
        let xb = xa + cell;
        b.quad([xa, y0, ceil_at(xa, y0)], [xb, y0, ceil_at(xb, y0)], [xb, y0, z_floor], [xa, y0, z_floor], earth);
        b.quad([xb, y1, ceil_at(xb, y1)], [xa, y1, ceil_at(xa, y1)], [xa, y1, z_floor], [xb, y1, z_floor], earth);
    }
    for j in 0..n {
        let ya = y0 + j as f64 * cell;
        let yb = ya + cell;
        b.quad([x0, yb, ceil_at(x0, yb)], [x0, ya, ceil_at(x0, ya)], [x0, ya, z_floor], [x0, yb, z_floor], earth);
        b.quad([x1, ya, ceil_at(x1, ya)], [x1, yb, ceil_at(x1, yb)], [x1, yb, z_floor], [x1, ya, z_floor], earth);
    }
}

fn drains(b: &mut Builder, map: &Map, d: &BelowDef, at: [f64; 2]) -> (Vec<PortalLight>, bool) {
    let ground = |p: [f64; 2]| map.terrain.as_ref().map_or(0.0, |t| t.at(p));
    let near = |p: [f64; 2]| (p[0] - at[0]).hypot(p[1] - at[1]) <= d.reach;
    let pipe = Paint::new("concrete", d.pipe_colour);
    let bench_paint = Paint::new("concrete", [118, 116, 110]);
    let water = Paint::new("water", d.water_colour);
    let iron = Paint::new("rail", [68, 72, 76]);
    let earth = Paint::new("floor/earth", [42, 34, 26]);
    let sides = d.sides.max(16);
    let mut portals = Vec::new();
    let mut openings: Vec<([f64; 2], f64)> = Vec::new();
    let mut has_active = false;
    let mut min_z = f64::INFINITY;

    for n in map.networks.iter().filter(|n| d.drains.contains(&n.kind)) {
        let node_inv = |i: usize| ground(n.nodes[i].p) + n.nodes[i].z;
        let node_rad = |i: usize| {
            let r = n.nodes[i].radius;
            if r > 0.12 { r } else { d.chamber * 0.5 }
        };
        let mut node_holes: Vec<Vec<PipeHole>> = vec![Vec::new(); n.nodes.len()];
        for l in n.links.iter().filter(|l| l.a < n.nodes.len() && l.b < n.nodes.len()) {
            let (pa, pb) = (n.nodes[l.a].p, n.nodes[l.b].p);
            if !near(pa) && !near(pb) {
                continue;
            }
            let r = (l.size * 0.5).max(0.12);
            let (za_inv, zb_inv) = if l.from_z != 0.0 || l.to_z != 0.0 {
                (l.from_z, l.to_z)
            } else {
                (node_inv(l.a), node_inv(l.b))
            };
            let dx = pb[0] - pa[0];
            let dy = pb[1] - pa[1];
            let len = dx.hypot(dy);
            if len <= 0.15 {
                continue;
            }
            has_active = true;
            min_z = min_z.min(za_inv).min(zb_inv);
            let ux = dx / len;
            let uy = dy / len;
            node_holes[l.a].push(PipeHole { angle: uy.atan2(ux), z_mid: za_inv + r, radius: r });
            node_holes[l.b].push(PipeHole { angle: (-uy).atan2(-ux), z_mid: zb_inv + r, radius: r });

            let portal_a = matches!(n.nodes[l.a].kind.as_str(), "outfall" | "culvert_portal");
            let portal_b = matches!(n.nodes[l.b].kind.as_str(), "outfall" | "culvert_portal");
            let trim_a = if portal_a { 0.0 } else { (node_rad(l.a) * 0.88).min(len * 0.3) };
            let trim_b = if portal_b { 0.0 } else { (node_rad(l.b) * 0.88).min(len * 0.3) };
            let f0 = trim_a / len;
            let f1 = 1.0 - trim_b / len;
            let a_full = [pa[0], pa[1], za_inv + r];
            let e_full = [pb[0], pb[1], zb_inv + r];
            let a = lerp(a_full, e_full, f0);
            let e = lerp(a_full, e_full, f1);
            let pipe_r = r + d.wall;
            tube(b, a, e, pipe_r, sides, &pipe);

            let sleeve_trim_a = if portal_a { 0.18_f64.min(len * 0.25) } else { (node_rad(l.a) * 0.98).min(len * 0.34) };
            let sleeve_trim_b = if portal_b { 0.18_f64.min(len * 0.25) } else { (node_rad(l.b) * 0.98).min(len * 0.34) };
            let sf0 = sleeve_trim_a / len;
            let sf1 = 1.0 - sleeve_trim_b / len;
            let sleeve_r = pipe_r + 0.16;
            if sf1 > sf0 + 1e-3 {
                let sa = lerp(a_full, e_full, sf0);
                let se = lerp(a_full, e_full, sf1);
                tube(b, sa, se, sleeve_r, sides, &earth);
                let axis = [e_full[0] - a_full[0], e_full[1] - a_full[1], e_full[2] - a_full[2]];
                if !portal_a {
                    pipe_collar(b, sa, axis, pipe_r * 0.96, sleeve_r + 0.26, sides, &earth);
                }
                if !portal_b {
                    pipe_collar(b, se, axis, pipe_r * 0.96, sleeve_r + 0.26, sides, &earth);
                }
            }
            if !portal_a && !near(pa) {
                pipe_cap(b, a, [e[0] - a[0], e[1] - a[1], e[2] - a[2]], sleeve_r, sides, &earth);
            }
            if !portal_b && !near(pb) {
                pipe_cap(b, e, [a[0] - e[0], a[1] - e[1], a[2] - e[2]], sleeve_r, sides, &earth);
            }

            let mut s = d.joint;
            while s < len - trim_a - trim_b {
                let f = s / (len - trim_a - trim_b).max(0.1);
                let g = ((s + d.collar) / (len - trim_a - trim_b).max(0.1)).min(1.0);
                tube(b, lerp(a, e, f), lerp(a, e, g), pipe_r + d.lip, sides, &pipe);
                s += d.joint;
            }
            let depth = (l.size * d.water).clamp(0.03, r * 0.55);
            let chord_half = (r * r - (r - depth).powi(2)).max(0.0).sqrt();
            let half = chord_half * 0.94;
            let side = [-uy * half, ux * half];
            let za = za_inv + (zb_inv - za_inv) * f0 + depth;
            let zb = za_inv + (zb_inv - za_inv) * f1 + depth;
            let qa = [pa[0] + dx * f0, pb[1] - dy * (1.0 - f0)];
            let qb = [pa[0] + dx * f1, pb[1] - dy * (1.0 - f1)];
            b.quad(
                [qa[0] - side[0], qa[1] - side[1], za],
                [qa[0] + side[0], qa[1] + side[1], za],
                [qb[0] + side[0], qb[1] + side[1], zb],
                [qb[0] - side[0], qb[1] - side[1], zb],
                &water,
            );
        }

        for (i, node) in n.nodes.iter().enumerate() {
            if !near(node.p) {
                continue;
            }
            has_active = true;
            let z_top = ground(node.p);
            let z_inv = z_top + node.z;
            min_z = min_z.min(z_inv - node.sump.max(0.25));
            let cr = node_rad(i);
            let fl = node.facing[0].hypot(node.facing[1]);
            let f = if fl > 1e-4 { [node.facing[0] / fl, node.facing[1] / fl] } else { [0.0, 1.0] };
            let side = [-f[1], f[0]];

            match node.kind.as_str() {
                "outfall" | "culvert_portal" => {
                    let pr = cr.max(0.42);
                    openings.push(([node.p[0] + f[0] * 1.1, node.p[1] + f[1] * 1.1], pr + 2.4));
                    let hw = pr * 1.55;
                    let hh = pr * 2.25;
                    let z0 = z_inv - 0.15;
                    let z1 = (z_inv + hh).max(z_top + 0.15);
                    b.boxy([node.p[0] - f[0] * 0.12, node.p[1] - f[1] * 0.12], side, hw * 2.0, 0.24, z_inv + pr * 1.95, z1, &pipe);
                    for sgn in [-1.0, 1.0] {
                        let wx = node.p[0] + side[0] * sgn * (pr + 0.22);
                        let wy = node.p[1] + side[1] * sgn * (pr + 0.22);
                        b.boxy([wx, wy], f, 0.95, 0.26, z0, z1, &pipe);
                    }
                    let back_c = [node.p[0] - f[0] * 0.24, node.p[1] - f[1] * 0.24, z_inv + pr];
                    pipe_collar(b, back_c, [f[0], f[1], 0.0], pr + d.wall * 0.85, hw * 1.35, sides, &earth);
                    b.quad(
                        [node.p[0] - side[0] * pr, node.p[1] - side[1] * pr, z_inv],
                        [node.p[0] + side[0] * pr, node.p[1] + side[1] * pr, z_inv],
                        [node.p[0] + f[0] * 1.2 + side[0] * pr, node.p[1] + f[1] * 1.2 + side[1] * pr, z_inv - 0.04],
                        [node.p[0] + f[0] * 1.2 - side[0] * pr, node.p[1] + f[1] * 1.2 - side[1] * pr, z_inv - 0.04],
                        &bench_paint,
                    );
                    if node.barred {
                        let bars = ((pr * 2.0 / 0.12).floor() as i32).clamp(3, 14);
                        for k in 0..=bars {
                            let s = -pr * 0.88 + (pr * 1.76) * k as f64 / bars as f64;
                            let h_here = (pr * pr - s * s).max(0.0).sqrt();
                            let bx = node.p[0] + side[0] * s + f[0] * 0.04;
                            let by = node.p[1] + side[1] * s + f[1] * 0.04;
                            tube(b, [bx, by, z_inv + pr - h_here], [bx, by, z_inv + pr + h_here], 0.015, 6, &iron);
                        }
                    }
                    let inward = node_holes[i].first().map_or([-f[0], -f[1]], |h| [h.angle.cos(), h.angle.sin()]);
                    portals.push(PortalLight {
                        pos: to_bevy([node.p[0] + f[0] * 0.5, node.p[1] + f[1] * 0.5, z_inv + pr * 1.25]),
                        dir: to_bevy([inward[0], inward[1], -0.25]).normalize_or(Vec3::NEG_Y),
                        intensity: 14_000.0,
                        range: 18.0,
                    });
                }
                "curb_inlet" | "curb" | "grate_inlet" | "grate" | "storm_inlet" => {
                    let z_sump = z_inv - node.sump.max(0.25);
                    let aw = if node.aperture_w > 0.05 { node.aperture_w } else { 0.72 };
                    let ah = if node.aperture_h > 0.05 { node.aperture_h } else { 0.16 };
                    openings.push((node.p, (aw.max(ah) * 0.55).max(0.45)));
                    draw_chamber(b, node.p, cr, z_sump, z_inv, z_top, sides, &node_holes[i], &pipe, &bench_paint, &water, &iron, &earth, false);
                    let chute_z0 = (z_top - 0.42).max(z_inv + 0.15);
                    let lip_a = [node.p[0] + f[0] * (cr + 0.14) - side[0] * aw * 0.5, node.p[1] + f[1] * (cr + 0.14) - side[1] * aw * 0.5, z_top - 0.02];
                    let lip_b = [node.p[0] + f[0] * (cr + 0.14) + side[0] * aw * 0.5, node.p[1] + f[1] * (cr + 0.14) + side[1] * aw * 0.5, z_top - 0.02];
                    let in_a = [node.p[0] - side[0] * aw * 0.45, node.p[1] - side[1] * aw * 0.45, chute_z0];
                    let in_b = [node.p[0] + side[0] * aw * 0.45, node.p[1] + side[1] * aw * 0.45, chute_z0];
                    b.quad(lip_a, lip_b, in_b, in_a, &bench_paint);
                    b.quad(lip_a, in_a, in_b, lip_b, &bench_paint);
                    let bars = 6usize;
                    for k in 0..bars {
                        let s = -aw * 0.45 + aw * 0.90 * k as f64 / (bars - 1) as f64;
                        let p0 = [node.p[0] + side[0] * s - f[0] * ah * 0.5, node.p[1] + side[1] * s - f[1] * ah * 0.5, z_top - 0.01];
                        let p1 = [node.p[0] + side[0] * s + f[0] * ah * 0.5, node.p[1] + side[1] * s + f[1] * ah * 0.5, z_top - 0.01];
                        tube(b, p0, p1, 0.012, 6, &iron);
                    }
                    portals.push(PortalLight {
                        pos: to_bevy([node.p[0], node.p[1], z_top + 0.15]),
                        dir: Vec3::NEG_Y,
                        intensity: 6500.0,
                        range: 9.0,
                    });
                }
                _ => {
                    let z_sump = z_inv - node.sump.max(0.0);
                    draw_chamber(b, node.p, cr, z_sump, z_inv, z_top, sides, &node_holes[i], &pipe, &bench_paint, &water, &iron, &earth, true);
                }
            }
        }
    }
    let enclosed = has_active && min_z.is_finite();
    if enclosed {
        draw_soil_enclosure(b, &ground, at, d.reach + 14.0, min_z - 4.0, &|cell| round_opening(&openings, cell), &earth);
    }
    (portals, enclosed)
}

fn inward_quad(b: &mut Builder, p: [f64; 3], q: [f64; 3], r: [f64; 3], t: [f64; 3], centre: [f64; 3], paint: &Paint) {
    let mid = [
        (p[0] + q[0] + r[0] + t[0]) * 0.25,
        (p[1] + q[1] + r[1] + t[1]) * 0.25,
        (p[2] + q[2] + r[2] + t[2]) * 0.25,
    ];
    let e1 = [q[0] - p[0], q[1] - p[1], q[2] - p[2]];
    let e2 = [t[0] - p[0], t[1] - p[1], t[2] - p[2]];
    let n = [
        e1[1] * e2[2] - e1[2] * e2[1],
        e1[2] * e2[0] - e1[0] * e2[2],
        e1[0] * e2[1] - e1[1] * e2[0],
    ];
    let to_c = [centre[0] - mid[0], centre[1] - mid[1], centre[2] - mid[2]];
    if n[0] * to_c[0] + n[1] * to_c[1] + n[2] * to_c[2] >= 0.0 {
        b.quad(p, q, r, t, paint);
    } else {
        b.quad(p, t, r, q, paint);
    }
}

type Seam<'a> = &'a dyn Fn([f64; 3], [f64; 3]) -> [f64; 3];

fn tunnel_path(b: &mut Builder, pts: &[[f64; 3]], side: [f64; 3], r: f64, sides: usize, end: Option<Seam>, paint: &Paint) -> Vec<[f64; 3]> {
    let unit = |v: [f64; 3]| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-9);
        [v[0] / l, v[1] / l, v[2] / l]
    };
    let seg = |i: usize| unit([pts[i + 1][0] - pts[i][0], pts[i + 1][1] - pts[i][1], pts[i + 1][2] - pts[i][2]]);
    let n = pts.len();
    let rings: Vec<Vec<[f64; 3]>> = (0..n)
        .map(|i| {
            let dir = if i == 0 {
                seg(0)
            } else if i + 1 == n {
                seg(n - 2)
            } else {
                let (a, e) = (seg(i - 1), seg(i));
                unit([a[0] + e[0], a[1] + e[1], a[2] + e[2]])
            };
            let up = unit([dir[1] * side[2] - dir[2] * side[1], dir[2] * side[0] - dir[0] * side[2], dir[0] * side[1] - dir[1] * side[0]]);
            (0..=sides)
                .map(|k| {
                    let ang = std::f64::consts::TAU * k as f64 / sides as f64;
                    let (ca, sa) = (ang.cos(), ang.sin());
                    let q = [pts[i][0] + (side[0] * ca + up[0] * sa) * r, pts[i][1] + (side[1] * ca + up[1] * sa) * r, pts[i][2] + (side[2] * ca + up[2] * sa) * r];
                    match end.filter(|_| i + 1 == n) {
                        Some(onto) => onto(q, seg(n - 2)),
                        None => q,
                    }
                })
                .collect()
        })
        .collect();
    for i in 0..n - 1 {
        let (ra, rb) = (&rings[i], &rings[i + 1]);
        let ca = pts[i];
        let cb = pts[i + 1];
        for k in 0..sides {
            let out = |p: [f64; 3], c: [f64; 3]| unit([p[0] - c[0], p[1] - c[1], p[2] - c[2]]);
            let (n0, n1, m0, m1) = (out(ra[k], ca), out(ra[k + 1], ca), out(rb[k], cb), out(rb[k + 1], cb));
            let neg = |v: [f64; 3]| [-v[0], -v[1], -v[2]];
            b.quad_n(ra[k], ra[k + 1], rb[k + 1], rb[k], [n0, n1, m1, m0], paint);
            b.quad_n(ra[k], rb[k], rb[k + 1], ra[k + 1], [neg(n0), neg(m0), neg(m1), neg(n1)], paint);
        }
    }
    rings[n - 1].clone()
}

fn inward_tri(b: &mut Builder, p: [f64; 3], q: [f64; 3], r: [f64; 3], centre: [f64; 3], paint: &Paint) {
    let e1 = [q[0] - p[0], q[1] - p[1], q[2] - p[2]];
    let e2 = [r[0] - p[0], r[1] - p[1], r[2] - p[2]];
    let n = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
    let mid = [(p[0] + q[0] + r[0]) / 3.0, (p[1] + q[1] + r[1]) / 3.0, (p[2] + q[2] + r[2]) / 3.0];
    let to_c = [centre[0] - mid[0], centre[1] - mid[1], centre[2] - mid[2]];
    if n[0] * to_c[0] + n[1] * to_c[1] + n[2] * to_c[2] >= 0.0 {
        b.tri(p, q, r, paint);
    } else {
        b.tri(p, r, q, paint);
    }
}

fn front_with_hole(b: &mut Builder, corners: [[f64; 3]; 4], hole: &[[f64; 3]], centre: [f64; 3], paint: &Paint) {
    let [bl, br, _, tl] = corners;
    let width = [br[0] - bl[0], br[1] - bl[1], br[2] - bl[2]];
    let wl = (width[0] * width[0] + width[1] * width[1] + width[2] * width[2]).sqrt().max(1e-9);
    let ux = [width[0] / wl, width[1] / wl, width[2] / wl];
    let (z0, z1) = (bl[2], tl[2]);
    let local = |p: [f64; 3]| ((p[0] - bl[0]) * ux[0] + (p[1] - bl[1]) * ux[1] + (p[2] - bl[2]) * ux[2], p[2]);
    let world = |x: f64, z: f64| [bl[0] + ux[0] * x, bl[1] + ux[1] * x, z];
    let n = hole.len().saturating_sub(1);
    if n < 3 {
        return;
    }
    let hc = hole[..n].iter().fold([0.0; 2], |acc, p| {
        let (x, z) = local(*p);
        [acc[0] + x / n as f64, acc[1] + z / n as f64]
    });
    let edge = |x: f64, z: f64| -> [f64; 2] {
        let (dx, dz) = (x - hc[0], z - hc[1]);
        let mut t = f64::INFINITY;
        if dx > 1e-9 {
            t = t.min((wl - hc[0]) / dx);
        } else if dx < -1e-9 {
            t = t.min(-hc[0] / dx);
        }
        if dz > 1e-9 {
            t = t.min((z1 - hc[1]) / dz);
        } else if dz < -1e-9 {
            t = t.min((z0 - hc[1]) / dz);
        }
        [hc[0] + dx * t, hc[1] + dz * t]
    };
    let corner_pts = [[0.0, z0], [wl, z0], [wl, z1], [0.0, z1]];
    let angle = |p: [f64; 2]| (p[1] - hc[1]).atan2(p[0] - hc[0]);
    for k in 0..n {
        let (xa, za) = local(hole[k]);
        let (xb, zb) = local(hole[k + 1]);
        let (ea, eb) = (edge(xa, za), edge(xb, zb));
        inward_quad(b, hole[k], world(ea[0], ea[1]), world(eb[0], eb[1]), hole[k + 1], centre, paint);
        let (a0, a1) = (angle([xa, za]), angle([xb, zb]));
        let span = (a1 - a0).rem_euclid(std::f64::consts::TAU);
        let (from, sweep) = if span <= std::f64::consts::PI { (a0, span) } else { (a1, std::f64::consts::TAU - span) };
        for c in corner_pts {
            let off = (angle(c) - from).rem_euclid(std::f64::consts::TAU);
            if off > 1e-9 && off < sweep - 1e-9 {
                inward_tri(b, world(ea[0], ea[1]), world(c[0], c[1]), world(eb[0], eb[1]), centre, paint);
            }
        }
    }
}

fn warm_chamber_box(b: &mut Builder, c: [f64; 2], f: [f64; 2], z0: f64, w: f64, dd: f64, h: f64, door_front: Option<&[[f64; 3]]>, paint: &Paint) {
    let (u, v) = ([f[1], -f[0]], [-f[0], -f[1]]);
    let corner = |a: f64, e: f64, zz: f64| [c[0] + u[0] * a + v[0] * e, c[1] + u[1] * a + v[1] * e, zz];
    let (x, y, z1) = (w / 2.0, dd / 2.0, z0 + h);
    let centre = [c[0], c[1], z0 + h * 0.5];
    for (p, q, r, t) in [
        (corner(-x, -y, z0), corner(x, -y, z0), corner(x, y, z0), corner(-x, y, z0)),
        (corner(-x, -y, z1), corner(x, -y, z1), corner(x, y, z1), corner(-x, y, z1)),
        (corner(x, -y, z0), corner(x, y, z0), corner(x, y, z1), corner(x, -y, z1)),
        (corner(x, y, z0), corner(-x, y, z0), corner(-x, y, z1), corner(x, y, z1)),
        (corner(-x, y, z0), corner(-x, -y, z0), corner(-x, -y, z1), corner(-x, y, z1)),
    ] {
        inward_quad(b, p, q, r, t, centre, paint);
    }
    if let Some(hole) = door_front {
        front_with_hole(b, [corner(-x, -y, z0), corner(x, -y, z0), corner(x, -y, z1), corner(-x, -y, z1)], hole, centre, paint);
    } else {
        inward_quad(b, corner(-x, -y, z0), corner(x, -y, z0), corner(x, -y, z1), corner(-x, -y, z1), centre, paint);
    }
}

pub(crate) use sim::body::solids::hash01;

fn seg_dist(p: [f64; 3], a: [f64; 3], e: [f64; 3]) -> f64 {
    let ab = [e[0] - a[0], e[1] - a[1], e[2] - a[2]];
    let l2 = (ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2]).max(1e-9);
    let t = (((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1] + (p[2] - a[2]) * ab[2]) / l2).clamp(0.0, 1.0);
    let q = [a[0] + ab[0] * t, a[1] + ab[1] * t, a[2] + ab[2] * t];
    ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt()
}

fn pocket_jitter(seed: usize, j: usize, k: usize) -> f64 {
    if k == POCKET_UP {
        0.0
    } else {
        POCKET_JITTER[0] + (POCKET_JITTER[1] - POCKET_JITTER[0]) * hash01(seed, j % POCKET_AROUND, k)
    }
}

fn pocket_at(room: &DenRoom, j: usize, k: usize, jit: f64) -> [f64; 3] {
    let az = std::f64::consts::TAU * j as f64 / POCKET_AROUND as f64;
    let beta = std::f64::consts::FRAC_PI_2 * k as f64 / POCKET_UP as f64;
    pocket_surface(room, az, beta, jit, k > 0)
}

fn pocket_surface(room: &DenRoom, az: f64, beta: f64, jit: f64, lift: bool) -> [f64; 3] {
    let (ca, sa) = (az.cos(), az.sin());
    let round = 2.0 / POCKET_ROUND;
    let ox = ca.signum() * ca.abs().powf(round) * room.w * 0.5;
    let oy = sa.signum() * sa.abs().powf(round) * room.d * 0.5;
    let (s, z) = (beta.cos().max(0.0).powf(POCKET_BULGE), beta.sin().max(0.0).powf(POCKET_BULGE));
    let grow = 1.0 + jit;
    room.world([ox * s * grow, oy * s * grow, room.h * z * (1.0 + jit * 0.5 * lift as u8 as f64)])
}

fn pocket_reach(room: &DenRoom, q: [f64; 3]) -> f64 {
    let l = room.local(q);
    let sin_b = (l[2] / room.h).clamp(0.0, 1.0).powf(1.0 / POCKET_BULGE);
    let s = (1.0 - sin_b * sin_b).max(1e-9).powf(POCKET_BULGE * 0.5);
    (l[0].abs() / (room.w * 0.5 * s)).powf(POCKET_ROUND) + (l[1].abs() / (room.d * 0.5 * s)).powf(POCKET_ROUND)
}

fn onto_pocket(room: &DenRoom, q: [f64; 3], d: [f64; 3]) -> [f64; 3] {
    let at = |t: f64| [q[0] + d[0] * t, q[1] + d[1] * t, q[2] + d[2] * t];
    let inside = |t: f64| pocket_reach(room, at(t)) <= 1.0;
    let (mut lo, steps) = (POCKET_SEAM_SEARCH_M[0], 120usize);
    if inside(lo) {
        return q;
    }
    let dt = (POCKET_SEAM_SEARCH_M[1] - POCKET_SEAM_SEARCH_M[0]) / steps as f64;
    let Some(mut hi) = (1..=steps).map(|i| POCKET_SEAM_SEARCH_M[0] + dt * i as f64).find(|&t| inside(t)) else { return q };
    lo = hi - dt;
    for _ in 0..12 {
        let mid = 0.5 * (lo + hi);
        if inside(mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    at(hi)
}

type Segment = ([f64; 3], [f64; 3]);

#[derive(Clone)]
struct Bore {
    path: Vec<[f64; 3]>,
    side: [f64; 3],
    r: f64,
}

impl Bore {
    fn dir(&self) -> [f64; 3] {
        let n = self.path.len();
        let (a, e) = (self.path[n - 2], self.path[n - 1]);
        let v = [e[0] - a[0], e[1] - a[1], e[2] - a[2]];
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-9);
        [v[0] / l, v[1] / l, v[2] / l]
    }

    fn up(&self) -> [f64; 3] {
        let (d, s) = (self.dir(), self.side);
        let v = [d[1] * s[2] - d[2] * s[1], d[2] * s[0] - d[0] * s[2], d[0] * s[1] - d[1] * s[0]];
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-9);
        [v[0] / l, v[1] / l, v[2] / l]
    }

    fn segments(&self, room: &DenRoom) -> Vec<Segment> {
        let n = self.path.len();
        let end = onto_pocket(room, self.path[n - 1], self.dir());
        let mut out: Vec<_> = self.path.windows(2).map(|w| (w[0], w[1])).collect();
        out.push((self.path[n - 1], end));
        out
    }
}

fn bore_gaps(room: &DenRoom, bores: &[Bore]) -> impl Fn([f64; 3]) -> Vec<(f64, f64)> {
    let segs: Vec<(Vec<Segment>, f64)> = bores.iter().map(|bo| (bo.segments(room), bo.r)).collect();
    move |q| segs.iter().map(|(ss, r)| (ss.iter().map(|&(a, e)| seg_dist(q, a, e)).fold(f64::MAX, f64::min), *r)).collect()
}

fn snap_to_rim(room: &DenRoom, bore: &Bore, v: [f64; 3]) -> Option<[f64; 3]> {
    let (d, s, up, r) = (bore.dir(), bore.side, bore.up(), bore.r);
    let o = bore.path[bore.path.len() - 1];
    let rel = [v[0] - o[0], v[1] - o[1], v[2] - o[2]];
    let along = rel[0] * d[0] + rel[1] * d[1] + rel[2] * d[2];
    let lat = [rel[0] - d[0] * along, rel[1] - d[1] * along, rel[2] - d[2] * along];
    if !(POCKET_SEAM_SEARCH_M[0]..=POCKET_SEAM_SEARCH_M[1]).contains(&along) || (lat[0] * lat[0] + lat[1] * lat[1] + lat[2] * lat[2]).sqrt() >= r {
        return None;
    }
    let ang = (lat[0] * up[0] + lat[1] * up[1] + lat[2] * up[2]).atan2(lat[0] * s[0] + lat[1] * s[1] + lat[2] * s[2]);
    let (ca, sa) = (ang.cos(), ang.sin());
    let q = [o[0] + (s[0] * ca + up[0] * sa) * r, o[1] + (s[1] * ca + up[1] * sa) * r, o[2] + (s[2] * ca + up[2] * sa) * r];
    Some(onto_pocket(room, q, d))
}

fn pocket_grid(room: &DenRoom, seed: usize, bores: &[Bore]) -> Vec<Vec<([f64; 3], bool)>> {
    let gaps = bore_gaps(room, bores);
    let calm = |q: [f64; 3]| gaps(q).into_iter().map(|(g, r)| ((g - r - POCKET_CALM_M[0]) / (POCKET_CALM_M[1] - POCKET_CALM_M[0])).clamp(0.0, 1.0)).fold(1.0, f64::min);
    (0..=POCKET_UP)
        .map(|k| {
            (0..=POCKET_AROUND)
                .map(|j| {
                    let bare = pocket_at(room, j, k, 0.0);
                    let snap = if k < POCKET_UP { bores.iter().find_map(|bo| snap_to_rim(room, bo, bare)) } else { None };
                    match snap {
                        Some(rim) => (rim, true),
                        None => (pocket_at(room, j, k, pocket_jitter(seed, j, k) * calm(bare)), false),
                    }
                })
                .collect()
        })
        .collect()
}

fn pocket_quads(room: &DenRoom, pts: &[Vec<([f64; 3], bool)>], bores: &[Bore]) -> Vec<(usize, usize)> {
    let gaps = bore_gaps(room, bores);
    let mut out = Vec::new();
    for k in 0..POCKET_UP {
        for j in 0..POCKET_AROUND {
            let quad = [pts[k][j], pts[k][j + 1], pts[k + 1][j + 1], pts[k + 1][j]];
            let rimmed = quad.iter().all(|&(_, sn)| sn);
            let inside = quad.iter().any(|&(v, sn)| !sn && gaps(v).into_iter().any(|(g, r)| g < r));
            if !rimmed && !inside {
                out.push((k, j));
            }
        }
    }
    out
}

fn pocket_normals(room: &DenRoom, pts: &[Vec<([f64; 3], bool)>]) -> Vec<Vec<[f64; 3]>> {
    let centre = [room.c[0], room.c[1], room.z0 + room.h * 0.45];
    let normal = |j: usize, k: usize, v: [f64; 3]| {
        let az = std::f64::consts::TAU * j as f64 / POCKET_AROUND as f64;
        let beta = (std::f64::consts::FRAC_PI_2 * k as f64 / POCKET_UP as f64).clamp(1e-3, std::f64::consts::FRAC_PI_2 - 0.02);
        let e = 1e-4;
        let at = |a: f64, b: f64| pocket_surface(room, a, b, 0.0, false);
        let (a0, a1, b0, b1) = (at(az - e, beta), at(az + e, beta), at(az, beta - e), at(az, beta + e));
        let du = [a1[0] - a0[0], a1[1] - a0[1], a1[2] - a0[2]];
        let dv = [b1[0] - b0[0], b1[1] - b0[1], b1[2] - b0[2]];
        let n = [du[1] * dv[2] - du[2] * dv[1], du[2] * dv[0] - du[0] * dv[2], du[0] * dv[1] - du[1] * dv[0]];
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-12);
        let n = [n[0] / l, n[1] / l, n[2] / l];
        if n[0] * (centre[0] - v[0]) + n[1] * (centre[1] - v[1]) + n[2] * (centre[2] - v[2]) >= 0.0 { n } else { [-n[0], -n[1], -n[2]] }
    };
    pts.iter().enumerate().map(|(k, row)| row.iter().enumerate().map(|(j, &(v, _))| if k == POCKET_UP { [0.0, 0.0, -1.0] } else { normal(j, k, v) }).collect()).collect()
}

fn pocket(b: &mut Builder, room: &DenRoom, seed: usize, bores: &[Bore], paint: &Paint) {
    let centre = [room.c[0], room.c[1], room.z0 + room.h * 0.45];
    let pts = pocket_grid(room, seed, bores);
    let nrm = pocket_normals(room, &pts);
    for (k, j) in pocket_quads(room, &pts, bores) {
        let ids = [(k, j), (k, j + 1), (k + 1, j + 1), (k + 1, j)];
        let [p, q, r, t] = ids.map(|(a, c)| pts[a][c].0);
        let [np, nq, nr, nt] = ids.map(|(a, c)| nrm[a][c]);
        let e1 = [q[0] - p[0], q[1] - p[1], q[2] - p[2]];
        let e2 = [t[0] - p[0], t[1] - p[1], t[2] - p[2]];
        let n = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
        let to_c = [centre[0] - p[0], centre[1] - p[1], centre[2] - p[2]];
        if n[0] * to_c[0] + n[1] * to_c[1] + n[2] * to_c[2] >= 0.0 {
            b.quad_n(p, q, r, t, [np, nq, nr, nt], paint);
        } else {
            b.quad_n(p, t, r, q, [np, nt, nr, nq], paint);
        }
    }
    let floor_c = [room.c[0], room.c[1], room.z0];
    for j in 0..POCKET_AROUND {
        inward_tri(b, floor_c, pts[0][j].0, pts[0][j + 1].0, centre, paint);
    }
}

fn apple(b: &mut Builder, c: [f64; 3], r: f64, skin: &Paint, stalk: &Paint) {
    let (around, up) = (10usize, 6usize);
    let at = |j: usize, k: usize| {
        let lat = -std::f64::consts::FRAC_PI_2 + std::f64::consts::PI * k as f64 / up as f64;
        let lon = std::f64::consts::TAU * j as f64 / around as f64;
        let dimple = 1.0 - 0.18 * lat.sin().powi(8);
        let n = [lat.cos() * lon.cos(), lat.cos() * lon.sin(), lat.sin()];
        ([c[0] + n[0] * r * dimple, c[1] + n[1] * r * dimple, c[2] + n[2] * r * 0.9 * dimple], n)
    };
    for k in 0..up {
        for j in 0..around {
            let (p0, n0) = at(j, k);
            let (p1, n1) = at(j + 1, k);
            let (p2, n2) = at(j + 1, k + 1);
            let (p3, n3) = at(j, k + 1);
            b.quad_n(p0, p1, p2, p3, [n0, n1, n2, n3], skin);
        }
    }
    let top = [c[0], c[1], c[2] + r * 0.75];
    tube(b, top, [top[0] + r * 0.12, top[1], top[2] + r * 0.55], r * 0.09, 5, stalk);
}

#[allow(clippy::too_many_arguments)]
fn dens(b: &mut Builder, map: &Map, layer: &map::game::GameLayer, solids: &Solids, d: &BelowDef, at: [f64; 2], den_stash: &[u32], den_build: &[DenBuild], enclose: bool) -> bool {
    let ground = |p: [f64; 2]| map.terrain.as_ref().map_or(0.0, |t| t.at(p));
    let sides = d.sides.max(16);
    let mut near_den = false;
    let mut min_floor_z = f64::INFINITY;
    let mut openings: Vec<([f64; 2], f64)> = Vec::new();
    let mut bores: Vec<([f64; 2], [f64; 2], f64)> = Vec::new();
    let bedding_paint = Paint::new("moss", [198, 174, 112]);
    let lush_bed_paint = Paint::new("moss", [218, 192, 118]);
    let nursery_paint = Paint::new("moss", [204, 182, 128]);
    let apple_paints = [Paint::new("floor/wood", [178, 34, 28]), Paint::new("floor/wood", [196, 58, 30]), Paint::new("floor/wood", [150, 168, 52])];
    let stalk_paint = Paint::new("floor/wood", [92, 64, 36]);
    let cover_paint = Paint::new("moss", [72, 112, 58]);
    let litter_paint = Paint::new("moss", [142, 102, 56]);
    let stick_paint = Paint::new("bark", [96, 70, 46]);
    let bark_paint = Paint::new("bark", [74, 56, 38]);
    let root_paint = Paint::new("bark", [128, 100, 72]);
    for db in solids.den_burrows.iter().filter(|db| (db.mouth[0] - at[0]).hypot(db.mouth[1] - at[1]) <= d.den_reach || db.holes.iter().any(|(h, _)| (h[0] - at[0]).hypot(h[1] - at[1]) <= d.den_reach)) {
        let di = db.den;
        let Some(den) = layer.dens.get(di) else { continue };
        let Some(s) = d.den.get(&den.kind) else { continue };
        if (db.mouth[0] - at[0]).hypot(db.mouth[1] - at[1]) <= 6.0 || db.holes.iter().any(|(hp, _)| (hp[0] - at[0]).hypot(hp[1] - at[1]) <= 4.0) {
            near_den = true;
        }
        let warm_col = [
            s.colour[0].saturating_add(d.den_warm[0]),
            s.colour[1].saturating_add(d.den_warm[1]),
            s.colour[2].saturating_add(d.den_warm[2]),
        ];
        let paint = Paint::new(&s.material, warm_col);
        let f = db.facing;
        let u = db.side();
        let c = db.chamber;
        let (room, tunnel_r) = den_room(db);
        let (w, floor_z) = (room.w, room.z0);
        let mut braced: Vec<([f64; 2], Bore)> = Vec::new();
        if db.is_box {
            warm_chamber_box(b, room.c, room.f, room.z0, room.w, room.d, room.h, None, &paint);
        } else {
            let inset = |q: [f64; 3], dir: [f64; 2]| [q[0] - dir[0] * tunnel_r * TUNNEL_INSET_R, q[1] - dir[1] * tunnel_r * TUNNEL_INSET_R, q[2]];
            let lip = [db.mouth[0] + f[0] * TUNNEL_LIP_M, db.mouth[1] + f[1] * TUNNEL_LIP_M, ground(db.mouth) - TUNNEL_LIP_SINK_M];
            let inner = inset(room.throat, f);
            let seam = |q: [f64; 3], d: [f64; 3]| onto_pocket(&room, q, d);
            let mut open = vec![Bore { path: vec![lip, room.mouth, room.throat, inner], side: [u[0], u[1], 0.0], r: tunnel_r }];
            for &(hole, hz) in &db.holes {
                let mut path = hole_bore(db, &room, tunnel_r, hole, hz);
                let n = path.len();
                let dir = [path[n - 1][0] - room.c[0], path[n - 1][1] - room.c[1]];
                let dl = dir[0].hypot(dir[1]).max(1e-6);
                path[n - 1] = inset(path[n - 1], [dir[0] / dl, dir[1] / dl]);
                let run = [path[n - 1][0] - path[0][0], path[n - 1][1] - path[0][1]];
                let rl = run[0].hypot(run[1]).max(1e-6);
                open.push(Bore { path, side: [run[1] / rl, -run[0] / rl, 0.0], r: tunnel_r });
            }
            for (k, &(hole, _)) in db.holes.iter().enumerate() {
                braced.push((hole, open[k + 1].clone()));
            }
            for bore in &open {
                tunnel_path(b, &bore.path, bore.side, bore.r, sides, Some(&seam), &paint);
                let p = &bore.path;
                bores.push(([p[0][0], p[0][1]], [p[p.len() - 1][0], p[p.len() - 1][1]], bore.r + BORE_PAD_M));
            }
            pocket(b, &room, di, &open, &paint);
        }
        let stash_n = den_stash.get(di).copied().unwrap_or(0);
        let build = den_build.get(di);
        let bed = db.bed();
        let ring = bed.len().saturating_sub(if db.lined >= 2 { 2 } else { 1 });
        for (k, hp) in bed.iter().enumerate() {
            let paint = if k >= ring {
                if k == ring { &bedding_paint } else { &lush_bed_paint }
            } else if k % 3 == 1 {
                &litter_paint
            } else if k % 2 == 0 {
                &bedding_paint
            } else {
                &lush_bed_paint
            };
            super::den_mouths::heap(b, [hp.c[0], hp.c[1], floor_z - 0.01], hp.rx, hp.ry, hp.h, hp.yaw, hp.seed, paint);
        }
        if build.is_some_and(|x| x.cover) {
            for side in [-1.0, 1.0] {
                let bp = [db.mouth[0] + u[0] * side * (w * 0.34), db.mouth[1] + u[1] * side * (w * 0.34)];
                tube(b, [bp[0], bp[1], ground(bp)], [bp[0], bp[1], ground(bp) + 0.38], 0.22, sides, &cover_paint);
            }
        }
        for bh in build.map_or(&[][..], |x| x.holes.as_slice()).iter().filter(|bh| bh.braced) {
            let Some(bore) = braced.iter().find(|(hp, _)| (hp[0] - bh.p[0]).hypot(hp[1] - bh.p[1]) < 0.05).map(|(_, bo)| bo) else { continue };
            let side = bore.side;
            let r = bore.r * 0.92;
            let ribs = bore.path.windows(2).flat_map(|seg| {
                let (top, end) = (seg[0], seg[1]);
                let run = [end[0] - top[0], end[1] - top[1], end[2] - top[2]];
                let len = (run[0] * run[0] + run[1] * run[1] + run[2] * run[2]).sqrt();
                let steps = (len / BRACE_STEP_M).floor() as usize;
                (1..steps.max(1)).map(move |k| {
                    let t = k as f64 * BRACE_STEP_M / len;
                    [top[0] + run[0] * t, top[1] + run[1] * t, top[2] + run[2] * t]
                })
            });
            for (n, m) in ribs.enumerate() {
                let j = |c: usize| hash01(di * 131 + n, c, 61) - 0.5;
                let foot = |s: f64| [m[0] + side[0] * r * s, m[1] + side[1] * r * s, m[2] - r * 0.85];
                let head = |s: f64| [m[0] + side[0] * r * s * 0.8, m[1] + side[1] * r * s * 0.8, m[2] + r * 0.62];
                for (k, s0) in [-0.82f64, 0.82].into_iter().enumerate() {
                    let (lo, hi) = (foot(s0 + 0.1 * j(k)), head(s0 + 0.12 * j(k + 2)));
                    let knee = [(lo[0] + hi[0]) * 0.5 + side[0] * 0.035 * j(k + 4), (lo[1] + hi[1]) * 0.5 + side[1] * 0.035 * j(k + 4), (lo[2] + hi[2]) * 0.5];
                    let thick = 0.02 + 0.012 * (j(k + 6) + 0.5);
                    let paint = if k == 0 { &stick_paint } else { &bark_paint };
                    tube(b, lo, knee, thick, 6, paint);
                    tube(b, knee, hi, thick * 0.8, 6, paint);
                }
                let (l, rr) = (head(-1.0 - 0.15 * j(8)), head(1.0 + 0.15 * j(9)));
                let sag = [(l[0] + rr[0]) * 0.5, (l[1] + rr[1]) * 0.5, (l[2] + rr[2]) * 0.5 - 0.025 - 0.02 * j(10)];
                tube(b, l, sag, 0.019, 6, &bark_paint);
                tube(b, sag, rr, 0.016, 6, &bark_paint);
                for k in 0..3 {
                    let s0 = -0.6 + 0.6 * k as f64 + 0.2 * j(11 + k);
                    let top = head(s0);
                    let drop = 0.06 + 0.08 * (j(14 + k) + 0.5);
                    let bend = [top[0] + side[0] * 0.03 * j(17 + k), top[1] + side[1] * 0.03 * j(17 + k), top[2] - drop * 0.55];
                    tube(b, top, bend, 0.008, 4, &root_paint);
                    tube(b, bend, [bend[0] - side[0] * 0.02 * j(20 + k), bend[1] - side[1] * 0.02 * j(20 + k), top[2] - drop], 0.005, 4, &root_paint);
                }
            }
        }
        if den.nursery {
            let nurs_c = [c[0] - u[0] * (w * 0.22), c[1] - u[1] * (w * 0.22)];
            tube(b, [nurs_c[0], nurs_c[1], floor_z + 0.01], [nurs_c[0], nurs_c[1], floor_z + 0.08], (w * 0.2).max(0.14), sides, &nursery_paint);
        }
        for (k, ap) in apple_pile(db.stash_spot(), stash_n as usize).into_iter().enumerate() {
            let lift = if k >= 4 { APPLE_R_M * 1.5 } else { 0.0 };
            apple(b, [ap[0], ap[1], floor_z + db.bed_at(ap) + APPLE_R_M * 0.9 + lift], APPLE_R_M, &apple_paints[k % apple_paints.len()], &stalk_paint);
        }
        min_floor_z = min_floor_z.min(floor_z);
        openings.push((db.mouth, 0.38));
        for (hp, _) in &db.holes {
            openings.push((*hp, 0.38));
        }
    }
    if enclose && near_den && min_floor_z.is_finite() {
        let open_cell = |cell: [f64; 4]| round_opening(&openings, cell) || bores.iter().any(|&(a, e, rad)| bore_meets_cell(a, e, rad, cell));
        draw_soil_enclosure(b, &ground, at, d.den_reach + 6.0, min_floor_z - 1.5, &open_cell, &Paint::new("floor/earth", [52, 40, 30]));
    }
    near_den
}

pub fn apple_pile(at: [f64; 2], n: usize) -> Vec<[f64; 2]> {
    (0..n.min(APPLES_SHOWN))
        .map(|k| {
            if k == 0 || k == 4 {
                return at;
            }
            let ang = std::f64::consts::TAU * k as f64 / 3.0 + 0.4;
            let rad = if k > 4 { APPLE_PILE_M * 0.5 } else { APPLE_PILE_M };
            [at[0] + ang.cos() * rad, at[1] + ang.sin() * rad]
        })
        .collect()
}

#[derive(Default)]
pub struct Shown {
    key: Option<(bool, bool, [i64; 2], u32, u64)>,
    last_cut: Option<(bool, Vec3, Vec3)>,
    entities: Vec<Entity>,
    light: Option<Entity>,
    den_lit: bool,
    mats: BTreeMap<String, Handle<World>>,
}

fn below_mat(key: &str, table: &Table, materials: &mut Assets<World>, cache: &mut BTreeMap<String, Handle<World>>) -> Option<Handle<World>> {
    if let Some(h) = cache.get(key) {
        return Some(h.clone());
    }
    let src = table.handles.get(key)?;
    let mut mat = materials.get(src)?.clone();
    mat.extension.u.cut = Vec4::ZERO;
    mat.extension.u.cut_from = Vec4::ZERO;
    mat.extension.u.indoor_meta = Vec4::ZERO;
    let h = materials.add(mat);
    cache.insert(key.to_string(), h.clone());
    Some(h)
}

pub fn below(play: &Play, d: &BelowDef) -> Option<([f64; 2], f64, bool)> {
    let s = &play.rec.sim;
    let body = &s.agents[s.player?].body;
    let g = s.map.terrain.as_ref().map_or(0.0, |t| t.at(body.p));
    Some((body.p, body.z, (body.indoor.is_none() && body.z < g - d.under.min(0.25)) || s.solids.in_burrow(body.p, body.z)))
}

pub fn in_burrow(play: &Play, p: [f64; 2], z: f64) -> bool {
    play.rec.sim.solids.in_burrow(p, z)
}

#[allow(clippy::too_many_arguments)]
fn rebuild_below(
    commands: &mut Commands,
    map: &Map,
    layer: Option<(&map::game::GameLayer, &Solids)>,
    defs: &Defs,
    table: &mut Table,
    images: &mut Assets<Image>,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<World>,
    shown: &mut Shown,
    p: [f64; 2],
    eye: Vec3,
    under: bool,
    lit: bool,
    portals_on: bool,
    den_stash: &[u32],
    den_build: &[DenBuild],
    ev100: f64,
) {
    let d = &defs.below;
    for e in shown.entities.drain(..) {
        commands.entity(e).despawn();
    }
    if let Some(l) = shown.light.take() {
        commands.entity(l).despawn();
    }
    let mut b = Builder::new(None);
    if under {
        let (portals, enclosed) = drains(&mut b, map, d, p);
        let in_den = layer.is_some_and(|(l, so)| dens(&mut b, map, l, so, d, p, den_stash, den_build, !enclosed));
        shown.den_lit = in_den;
        let (light_col, light_int, light_range, l_pos) = if in_den {
            (Color::srgb(1.0, 0.80, 0.55), den_light_lumens(d, ev100), d.den_light_range as f32, eye)
        } else {
            (Color::srgb(0.92, 0.95, 1.0), d.light as f32, d.light_range as f32, eye)
        };
        let light_int = if lit { light_int } else { 0.0 };
        shown.light = Some(
            commands
                .spawn((
                    PointLight {
                        intensity: light_int,
                        range: light_range,
                        color: light_col,
                        ..default()
                    },
                    Transform::from_translation(l_pos),
                    DespawnOnExit(crate::AppState::Playing),
                ))
                .id(),
        );
        for pl in portals.into_iter().filter(|_| portals_on).take(6) {
            let e = commands
                .spawn((
                    SpotLight {
                        intensity: pl.intensity,
                        range: pl.range,
                        color: Color::srgb(0.84, 0.92, 1.0),
                        outer_angle: 0.95,
                        inner_angle: 0.45,
                        shadow_maps_enabled: false,
                        ..default()
                    },
                    Transform::from_translation(pl.pos).looking_to(pl.dir, Vec3::Y),
                    DespawnOnExit(crate::AppState::Playing),
                ))
                .id();
            shown.entities.push(e);
        }
    }
    if !under {
        shown.den_lit = false;
    }
    let pieces = b.finish();
    table.ensure(
        pieces.iter().filter_map(|p| defs.materials.row(&p.material).ok().map(|(r, _)| r)),
        &defs.materials,
        &defs.weather,
        images,
        materials,
    );
    for piece in pieces {
        let Some((row, _)) = defs.materials.row(&piece.material).ok() else { continue };
        let Some(mat) = below_mat(row, table, materials, &mut shown.mats) else { continue };
        shown.entities.push(
            commands
                .spawn((
                    Mesh3d(meshes.add(crate::stream::dynamic_mesh(piece.mesh, None))),
                    MeshMaterial3d(mat),
                    Transform::default(),
                    DespawnOnExit(crate::AppState::Playing),
                ))
                .id(),
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw(
    mut commands: Commands,
    play: Res<Play>,
    defs: Res<Defs>,
    models: Option<Res<ModelLibrary>>,
    mut table: ResMut<Table>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<World>>,
    mut frame: ResMut<material::frame::Frame>,
    cams: Query<&Transform, (With<Camera3d>, Without<crate::ui::minimap::PlanCamera>)>,
    world_gen: Option<Res<crate::WorldGen>>,
    lighting: Option<Res<crate::light::Lighting>>,
    mut seen_gen: Local<u64>,
    mut shown: Local<Shown>,
) {
    let gen = world_gen.as_deref().map_or(0, |g| g.0);
    if *seen_gen != gen {
        *seen_gen = gen;
        *shown = Shown::default();
    }
    let d = &defs.below;
    let Some((p, z, under)) = below(&play, d) else { return };
    let extra = models.as_deref().map_or(&[][..], ModelLibrary::all_materials);
    let home_stash = play.rec.sim.player_home_den.and_then(|di| play.rec.sim.den_stash.get(di).copied()).unwrap_or(0);
    let home_fort = play.rec.sim.player_home_den.and_then(|di| play.rec.sim.den_build.get(di)).map_or(0, |bd| {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        std::hash::Hash::hash(&(bd.lined, bd.cover, bd.entrance_repaired, bd.holes.len()), &mut h);
        std::hash::Hasher::finish(&h)
    });
    let in_burrow = play.rec.sim.solids.in_burrow(p, z);
    let near_burrow = in_burrow
        || play.rec.sim.solids.den_burrows.iter().any(|db| {
            (db.mouth[0] - p[0]).hypot(db.mouth[1] - p[1]) <= 4.5 || db.holes.iter().any(|(hp, _)| (hp[0] - p[0]).hypot(hp[1] - p[1]) <= 4.5)
        });
    let build = under || near_burrow;
    let key = (build, under && !near_burrow, [(p[0] / d.step).round() as i64, (p[1] / d.step).round() as i64], home_stash, home_fort);
    let g_here = play.rec.sim.map.terrain.as_ref().map_or(0.0, |t| t.at(p));
    let walker = to_bevy([p[0], p[1], z + 0.14]);
    let cam_below = cams.iter().next().is_some_and(|c| {
        let e = crate::camera::from_bevy(c.translation);
        !play.indoor() && e[2] < play.rec.sim.map.terrain.as_ref().map_or(0.0, |t| t.at([e[0], e[1]])) - CAM_BELOW_M
    });
    let glow = under || (near_burrow && cam_below);
    let light_z = if near_burrow && under { (z + 0.30).min(g_here + 0.05) } else if near_burrow { z + MOUTH_GLOW_LIFT_M } else { z + d.light_lift };
    let body_light = to_bevy([p[0], p[1], light_z]);
    let light_pos = cams.iter().map(|t| t.translation).next().map_or(body_light, |c| {
        let flat = Vec3::new(c.x - body_light.x, 0.0, c.z - body_light.z);
        let l = flat.length();
        if l > 1e-3 { body_light + flat * (BURROW_FILL_M.min(l * 0.5) / l) } else { body_light }
    });
    let cut_r = if near_burrow { 0.0 } else { d.hole as f32 };
    if under && cut_r > 0.0 {
        let camera = cams.iter().map(|t| t.translation).next().unwrap_or(light_pos);
        let need_cut = shown.last_cut.is_none_or(|(was_u, prev_eye, prev_cam)| {
            !was_u || prev_eye.distance_squared(walker) > 0.15 * 0.15 || prev_cam.distance_squared(camera) > 0.15 * 0.15
        });
        if need_cut {
            material::cut(&table, extra, &mut materials, &mut frame, walker, camera, Some(cut_r), None);
            shown.last_cut = Some((true, walker, camera));
        }
    } else if shown.last_cut.is_some_and(|(was_u, _, _)| was_u) {
        material::cut(&table, extra, &mut materials, &mut frame, walker, walker, Some(0.0), None);
        shown.last_cut = Some((false, walker, walker));
    }
    let ev100 = lighting.as_deref().map_or(0.0, |l| l.ev100);
    if shown.key == Some(key) {
        if let Some(l) = shown.light {
            commands.entity(l).insert(Transform::from_translation(light_pos));
            if shown.den_lit {
                commands.entity(l).insert(PointLight {
                    intensity: if glow { den_light_lumens(d, ev100) } else { 0.0 },
                    range: d.den_light_range as f32,
                    color: Color::srgb(1.0, 0.80, 0.55),
                    ..default()
                });
            }
        }
        return;
    }
    shown.key = Some(key);
    let s = &play.rec.sim;
    rebuild_below(&mut commands, &s.map, Some((&*s.layer, &s.solids)), &defs, &mut table, &mut images, &mut meshes, &mut materials, &mut shown, p, light_pos, build, glow, key.1, &s.den_stash, &s.den_build, ev100);
}

const BURROW_FILL_M: f32 = 0.45;
const CAM_BELOW_M: f64 = 0.05;
const MOUTH_GLOW_LIFT_M: f64 = 0.3;

#[allow(clippy::too_many_arguments)]
pub fn draw_camera(
    mut commands: Commands,
    map: Res<TheMap>,
    defs: Res<Defs>,
    play: Option<Res<Play>>,
    mut table: ResMut<Table>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<World>>,
    cams: Query<&Transform, (With<Camera3d>, Without<crate::ui::minimap::PlanCamera>)>,
    world_gen: Option<Res<crate::WorldGen>>,
    mut seen_gen: Local<u64>,
    mut shown: Local<Shown>,
) {
    let gen = world_gen.as_deref().map_or(0, |g| g.0);
    if *seen_gen != gen {
        *seen_gen = gen;
        *shown = Shown::default();
    }
    if play.is_some() {
        return;
    }
    let Some(cam) = cams.iter().next().map(|t| t.translation) else { return };
    let p = [cam.x as f64, -cam.z as f64];
    let g = map.0.terrain.as_ref().map_or(0.0, |t| t.at(p));
    let under = (cam.y as f64) < g - defs.below.under.min(0.25) && crate::light::roofed(&map.0, cam).is_none();
    let key = (under, under, [(p[0] / defs.below.step).round() as i64, (p[1] / defs.below.step).round() as i64], 0, 0);
    if shown.key == Some(key) {
        return;
    }
    shown.key = Some(key);
    rebuild_below(&mut commands, &map.0, None, &defs, &mut table, &mut images, &mut meshes, &mut materials, &mut shown, p, cam, under, under, under, &[], &[], 0.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn badger_earth() -> (map::game::GameLayer, Solids) {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut m = Map::default();
        m.meta.half_size = 20.0;
        let mut layer = map::game::GameLayer::default();
        layer.dens.push(map::game::Den {
            species: "badger".into(),
            kind: "earth".into(),
            p: [0.0, 0.0],
            z: 0.0,
            facing: [-0.305, -0.952],
            entrance: [0.2, 0.26],
            holes: vec![[1.73, 2.9]],
            sleeps: 1,
            nursery: false,
            latrine: None,
            from: String::new(),
        });
        let solids = Solids::from_map(&m, &layer, &[], sim::body::def());
        (layer, solids)
    }

    #[test]
    fn the_drawn_den_room_is_the_walkable_sim_chamber() {
        let (_, solids) = badger_earth();
        let db = &solids.den_burrows[0];
        let (room, r) = den_room(db);
        let close = |a: f64, b: f64| (a - b).abs() < 0.01;
        assert!(close(room.c[0], db.chamber[0]) && close(room.c[1], db.chamber[1]));
        assert!(close(room.w, db.width) && close(room.d, db.depth) && close(room.z0, db.floor_z) && close(room.z0 + room.h, db.ceil_z));
        assert!(room.w <= 1.2 && room.d <= 1.2, "earth room {:.2} x {:.2} m", room.w, room.d);
        assert!(r > 0.1 && r * 2.0 < room.h + 0.01);
        for j in 0..POCKET_AROUND {
            for k in 0..=POCKET_UP {
                let q = room.local(pocket_at(&room, j, k, pocket_jitter(0, j, k)));
                assert!(q[0].abs() <= room.w * 0.5 * 1.08 && q[1].abs() <= room.d * 0.5 * 1.08 && q[2] <= room.h * 1.05 && q[2] >= -1e-9, "pocket wall {q:?} strays from the chamber");
            }
        }
        let floor = sim::body::solids::den_size(&map::game::Den { species: "badger".into(), kind: "earth".into(), ..Default::default() }).unwrap();
        assert!(close(floor[0], room.w));
    }

    #[test]
    fn a_dug_hole_tunnel_follows_the_sim_floor_and_the_camera_room_holds_it() {
        let (_, solids) = badger_earth();
        let mut dug = solids.den_burrows[0].clone();
        let back = [dug.chamber[0] - dug.facing[1] * 4.5, dug.chamber[1] + dug.facing[0] * 4.5];
        dug.holes = vec![(back, dug.mouth_z)];
        let db = &dug;
        let (room, r) = den_room(db);
        let &(hole, hz) = db.holes.first().expect("hole");
        let path = hole_bore(db, &room, r, hole, hz);
        let hr = hole_room(db, &room, r, hole, hz);
        for seg in path.windows(2) {
            for k in 0..=10 {
                let t = k as f64 / 10.0;
                let q = [seg[0][0] + (seg[1][0] - seg[0][0]) * t, seg[0][1] + (seg[1][1] - seg[0][1]) * t, seg[0][2] + (seg[1][2] - seg[0][2]) * t];
                let Some((fz, cz)) = db.span_at([q[0], q[1]]) else { continue };
                let body = [q[0], q[1], fz + 0.2];
                assert!(hr.holds(body, 0.3) || room.holds(body, 0.3), "a badger at {body:?} in the dug tunnel has a camera room");
                if (q[0] - hole[0]).hypot(q[1] - hole[1]) < 0.9 {
                    continue;
                }
                assert!(q[2] - r > fz - 2.0 * r - 0.15 && q[2] - r < fz + 0.25, "bore floor {:.2} strays from the sim floor {fz:.2} at {q:?}", q[2] - r);
                assert!(q[2] < cz + 0.1, "bore centre above the sim ceiling at {q:?}");
            }
        }
    }

    #[test]
    fn the_tunnel_ends_flush_on_the_chamber_wall_without_a_stub() {
        let (_, solids) = badger_earth();
        let (room, r) = den_room(&solids.den_burrows[0]);
        let inward = [-room.f[0], -room.f[1], 0.0];
        let u = [room.f[1], -room.f[0]];
        for k in 0..24 {
            let a = std::f64::consts::TAU * k as f64 / 24.0;
            let q = [room.throat[0] + u[0] * r * a.cos(), room.throat[1] + u[1] * r * a.cos(), room.throat[2] + r * a.sin()];
            let e = onto_pocket(&room, q, inward);
            assert!((pocket_reach(&room, e) - 1.0).abs() < 0.02, "ring vertex {k} ends off the wall: {:.3}", pocket_reach(&room, e));
            let back = [e[0] - inward[0] * 0.02, e[1] - inward[1] * 0.02, e[2]];
            assert!(pocket_reach(&room, back) > 1.0, "ring vertex {k} pokes into the chamber");
        }
    }

    #[test]
    fn the_chamber_wall_meets_the_tunnel_rim_with_no_gap_and_no_lip() {
        let (_, solids) = badger_earth();
        let db = &solids.den_burrows[0];
        let (room, r) = den_room(db);
        let f = db.facing;
        let u = db.side();
        let inner = [room.throat[0] - f[0] * r * TUNNEL_INSET_R, room.throat[1] - f[1] * r * TUNNEL_INSET_R, room.throat[2]];
        let lip = [db.mouth[0] + f[0] * TUNNEL_LIP_M, db.mouth[1] + f[1] * TUNNEL_LIP_M, -TUNNEL_LIP_SINK_M];
        let bores = [Bore { path: vec![lip, room.mouth, room.throat, inner], side: [u[0], u[1], 0.0], r }];
        let gaps = bore_gaps(&room, &bores);
        let pts = pocket_grid(&room, 0, &bores);
        let quads = pocket_quads(&room, &pts, &bores);
        let rim = pts.iter().flatten().filter(|p| p.1).count();
        assert!(rim >= 6, "the tunnel must open the wall, {rim} rim vertices");
        for row in &pts[..POCKET_UP] {
            for &(v, sn) in row {
                let g = gaps(v)[0].0;
                if sn {
                    assert!((g - r).abs() < 0.01 && (pocket_reach(&room, v) - 1.0).abs() < 0.02, "rim vertex {v:?} is off the tunnel end: {g:.3}");
                } else {
                    assert!(g >= r, "wall vertex {v:?} stands {g:.3} m from the axis, inside the {r:.3} m tunnel");
                }
            }
        }
        for k in 0..POCKET_UP {
            for j in 0..POCKET_AROUND {
                if !quads.contains(&(k, j)) {
                    assert!([pts[k][j], pts[k][j + 1], pts[k + 1][j + 1], pts[k + 1][j]].iter().all(|p| p.1), "a cut wall quad at {k},{j} leaves a gap beside the tunnel");
                }
            }
        }
        for &(k, j) in &quads {
            let q = [pts[k][j].0, pts[k][j + 1].0, pts[k + 1][j + 1].0, pts[k + 1][j].0];
            let m = q.iter().fold([0.0; 3], |acc, p| [acc[0] + p[0] * 0.25, acc[1] + p[1] * 0.25, acc[2] + p[2] * 0.25]);
            assert!(gaps(m)[0].0 > r * 0.75, "wall quad centred {m:?} covers the tunnel opening");
        }
        let nrm = pocket_normals(&room, &pts);
        let centre = [room.c[0], room.c[1], room.z0 + room.h * 0.45];
        for &(k, j) in &quads {
            let (a, b) = (nrm[k][j], nrm[k][j + 1]);
            let (v, w) = (pts[k][j].0, pts[k][j + 1].0);
            let into = |n: [f64; 3], p: [f64; 3]| n[0] * (centre[0] - p[0]) + n[1] * (centre[1] - p[1]) + n[2] * (centre[2] - p[2]);
            assert!(into(a, v) > 0.0, "wall normal at {k},{j} faces out of the chamber");
            let turn = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]).clamp(-1.0, 1.0).acos().to_degrees();
            assert!(turn < 40.0, "wall shading jumps {turn:.0} deg between neighbours at {k},{j} by {w:?}");
        }
    }

    #[test]
    fn the_soil_lid_never_crosses_the_den_tunnel() {
        let (layer, solids) = badger_earth();
        let map = Map::default();
        let d = &crate::defs::Defs::load().expect("render defs").below;
        let db = &solids.den_burrows[0];
        let (room, r) = den_room(db);
        let mut b = Builder::new(None);
        assert!(dens(&mut b, &map, &layer, &solids, d, db.mouth, &[0], &[DenBuild::default()], true));
        let lid: Vec<[f64; 4]> = b
            .finish()
            .iter()
            .flat_map(|p| {
                p.mesh
                    .positions
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .filter(|t| t.iter().all(|v| (v[2] + 0.18).abs() < 1e-3))
                    .map(|t| {
                        let xs = t.iter().map(|v| v[0] as f64);
                        let ys = t.iter().map(|v| v[1] as f64);
                        [xs.clone().fold(f64::MAX, f64::min), ys.clone().fold(f64::MAX, f64::min), xs.fold(f64::MIN, f64::max), ys.fold(f64::MIN, f64::max)]
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        assert!(!lid.is_empty(), "the den is enclosed by a soil lid");
        let lip = [db.mouth[0] + room.f[0] * TUNNEL_LIP_M, db.mouth[1] + room.f[1] * TUNNEL_LIP_M];
        for bb in &lid {
            for k in 0..=40 {
                let t = k as f64 / 40.0;
                let q = [lip[0] + (room.throat[0] - lip[0]) * t, lip[1] + (room.throat[1] - lip[1]) * t];
                let inside = q[0] > bb[0] - r && q[0] < bb[2] + r && q[1] > bb[1] - r && q[1] < bb[3] + r;
                assert!(!inside, "a lid tile {bb:?} crosses the tunnel at {q:?}");
            }
        }
    }

    #[test]
    fn a_vacant_earth_draws_only_its_main_tunnel_and_a_bare_floor() {
        let (layer, mut solids) = badger_earth();
        let map = Map::default();
        let d = &crate::defs::Defs::load().expect("render defs").below;
        let mut count = |stash: u32, lined: u8| {
            let mut b = Builder::new(None);
            solids.rebuild_den(&layer, 0, lined, &[]);
            let build = DenBuild { lined, ..DenBuild::default() };
            dens(&mut b, &map, &layer, &solids, d, [0.0, 0.0], &[stash], &[build], false);
            b.finish().iter().map(|p| (p.material.clone(), p.mesh.positions.len())).collect::<Vec<_>>()
        };
        let bare = count(0, 0);
        assert!(bare.iter().all(|(m, _)| m != "moss"), "an unlined chamber has no bedding: {bare:?}");
        let tris = |v: &[(String, usize)]| v.iter().map(|(_, n)| n).sum::<usize>();
        assert!(tris(&count(2, 0)) > tris(&bare), "stored apples must show on the floor");
        assert!(count(0, 1).iter().any(|(m, _)| m == "moss"), "carried-in bedding heaps on the floor");
        assert!(tris(&count(0, 2)) > tris(&count(0, 1)), "a second load raises a bed against the back wall");
        assert!(apple_pile([0.0, 0.0], 9).len() == APPLES_SHOWN);
    }
}

