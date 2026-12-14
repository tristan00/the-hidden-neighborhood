//! mapmaker floorplan <map dir> <building id> <out.png> [--json cams.json]: a floor-plan sheet of
//! one building's interior (map.json `interiors`, crates/map/src/layers.rs): one panel per level,
//! rooms coloured by kind, inner walls, doors, stairs and furniture; and a camera per room at the
//! room's centre, at eye height over its floor, looking along the room's long axis, written as a
//! `mapview --poses` list. Values in `defs/cli/floorplan.toml`.

use crate::sheet::{bearing, bounds, centre, heading, Rgb3, Sheet, View};
use crate::{arg, pos, read_map};
use anyhow::{bail, Context, Result};
use map::defs;
use map::layers::{Interior, Level};
use map::schema::{Building, Map, Pt};
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    px_per_m: f64,
    margin_m: f64,
    gap_px: u32,
    floor: Rgb3,
    outer_wall_px: f64,
    room_outline_px: f64,
    inner_wall: Rgb3,
    inner_wall_min_px: f64,
    door: Rgb3,
    door_px: f64,
    stair: Rgb3,
    stair_head_px: f64,
    furniture: Rgb3,
    furniture_px: f64,
    camera: Rgb3,
    camera_px: f64,
    camera_ray_m: f64,
    eye: f64,
    fov: f64,
    room: BTreeMap<String, Rgb3>,
}

/// a room camera: where it stands, which way it looks (compass bearing), its height over the ground
#[derive(Debug, Clone)]
pub struct RoomCam {
    pub level: usize,
    pub room: usize,
    pub kind: String,
    pub p: Pt,
    pub yaw: f64,
    pub z: f64,
}

/// one camera per room: at its centre, looking along its long axis toward its farther end
fn cameras(int: &Interior, d: &Def) -> Vec<RoomCam> {
    let mut out = vec![];
    for (li, l) in int.levels.iter().enumerate() {
        for (ri, r) in l.rooms.iter().enumerate() {
            let (Some(c), Some((mid, axis, ..))) = (centre(&r.rings), map::gx::obb(&map::gx::poly_of(&r.rings))) else { continue };
            // the camera looks away from the end it is nearer to
            let past = (c[0] - mid.x) * axis.x + (c[1] - mid.y) * axis.y;
            let dir = if past > 0.0 { [-axis.x, -axis.y] } else { [axis.x, axis.y] };
            out.push(RoomCam { level: li, room: ri, kind: r.kind.clone(), p: c, yaw: bearing(dir), z: l.z + d.eye });
        }
    }
    out
}

/// the cameras as a `mapview --poses` list; each shot is written beside the list
fn poses(cams: &[RoomCam], building: usize, d: &Def, dir: &Path) -> serde_json::Value {
    let list: Vec<serde_json::Value> = cams
        .iter()
        .map(|c| {
            let out = dir.join(format!("floorplan_b{building}_l{}_r{}_{}.png", c.level, c.room, c.kind));
            json!({"out": out.to_string_lossy().replace('\\', "/"), "cam": [c.p[0], c.p[1], c.yaw, 0.0, c.z], "fov": d.fov, "building": building, "level": c.level, "room": c.room, "kind": c.kind})
        })
        .collect();
    serde_json::Value::Array(list)
}

fn draw_level(sh: &mut Sheet, v: &View, b: &Building, l: &Level, cams: &[&RoomCam], d: &Def) -> Result<()> {
    let ink = sh.d.ink;
    sh.fill(&v.rings(&b.rings), d.floor);
    for r in &l.rooms {
        let c = *d.room.get(&r.kind).with_context(|| format!("defs/cli/floorplan.toml has no colour for room kind {}", r.kind))?;
        sh.fill(&v.rings(&r.rings), c);
        sh.outline(&v.rings(&r.rings), d.room_outline_px, ink);
    }
    for w in &l.walls {
        sh.line(&v.line(&w.line), (w.thickness * v.k).max(d.inner_wall_min_px), d.inner_wall);
    }
    sh.outline(&v.rings(&b.rings), d.outer_wall_px, ink);
    for door in &l.doors {
        // the wall runs across the door's direction
        let along = [door.dir[1], -door.dir[0]];
        let half = door.width / 2.0;
        let a = [door.p[0] - along[0] * half, door.p[1] - along[1] * half];
        let e = [door.p[0] + along[0] * half, door.p[1] + along[1] * half];
        sh.line(&v.line(&[a, e]), d.door_px, d.door);
        // the leaf, swung open from one jamb
        let leaf = [a[0] + door.dir[0] * door.width, a[1] + door.dir[1] * door.width];
        sh.line(&v.line(&[a, leaf]), d.room_outline_px, ink);
    }
    for s in &l.stairs {
        let run = [s.to[0] - s.from[0], s.to[1] - s.from[1]];
        let n = run[0].hypot(run[1]).max(f64::EPSILON);
        let side = [-run[1] / n * s.width / 2.0, run[0] / n * s.width / 2.0];
        let quad = vec![vec![
            [s.from[0] + side[0], s.from[1] + side[1]],
            [s.to[0] + side[0], s.to[1] + side[1]],
            [s.to[0] - side[0], s.to[1] - side[1]],
            [s.from[0] - side[0], s.from[1] - side[1]],
            [s.from[0] + side[0], s.from[1] + side[1]],
        ]];
        sh.fill(&v.rings(&quad), d.stair);
        sh.outline(&v.rings(&quad), d.room_outline_px, ink);
        sh.line(&v.line(&[s.from, s.to]), d.room_outline_px, ink);
        sh.dot(v.px(s.to), d.stair_head_px, ink);
    }
    for f in &l.furniture {
        sh.dot(v.px(f.p), d.furniture_px + sh.d.mark_outline_px / 2.0, ink);
        sh.dot(v.px(f.p), d.furniture_px, d.furniture);
    }
    for c in cams {
        let h = heading(c.yaw);
        sh.line(&v.line(&[c.p, [c.p[0] + h[0] * d.camera_ray_m, c.p[1] + h[1] * d.camera_ray_m]]), d.room_outline_px * 2.0, d.camera);
        sh.dot(v.px(c.p), d.camera_px, d.camera);
    }
    Ok(())
}

/// the sheet: one panel per level side by side, titled, with a legend of the room kinds on it
fn sheet(m: &Map, building: usize, d: &Def, cams: &[RoomCam]) -> Result<Sheet> {
    let b = m.buildings.iter().find(|b| b.id == building).with_context(|| format!("no building {building} in the map"))?;
    let Some(int) = m.interiors.iter().find(|i| i.building == building) else {
        bail!("building {building} has no interior in map.json ({} interiors in this map; the fill stage writes them)", m.interiors.len())
    };
    let mut all = b.rings.clone();
    for l in &int.levels {
        all.extend(l.rooms.iter().flat_map(|r| r.rings.iter().cloned()));
    }
    let [x0, y0, x1, y1] = bounds(&all);
    let (wm, hm) = (x1 - x0 + d.margin_m * 2.0, y1 - y0 + d.margin_m * 2.0);
    let (pw, ph) = ((wm * d.px_per_m).ceil() as u32, (hm * d.px_per_m).ceil() as u32);
    let n = int.levels.len().max(1) as u32;
    let probe = Sheet::blank(1, 1)?;
    let title = (probe.row_h()).ceil() as u32;
    let mut sh = Sheet::blank(n * pw + (n + 1) * d.gap_px, ph + title + d.gap_px * 2)?;
    let ink = sh.d.ink;
    let scale = sh.d.text_scale;
    for (li, l) in int.levels.iter().enumerate() {
        let ox = (d.gap_px + li as u32 * (pw + d.gap_px)) as f64;
        let oy = (d.gap_px + title) as f64;
        let v = View { k: d.px_per_m, x0: x0 - d.margin_m, y1: y1 + d.margin_m, ox, oy };
        sh.text((ox, d.gap_px as f64), &format!("LEVEL {li} {} Z {:.1} M", l.kind, l.z), scale, ink);
        let here: Vec<&RoomCam> = cams.iter().filter(|c| c.level == li).collect();
        draw_level(&mut sh, &v, b, l, &here, d)?;
    }
    let mut at = sh.add_legend();
    sh.legend_text(&mut at, &format!("BUILDING {} {}", b.id, b.class));
    let mut kinds: Vec<&str> = int.levels.iter().flat_map(|l| l.rooms.iter().map(|r| r.kind.as_str())).collect();
    kinds.sort();
    kinds.dedup();
    for k in kinds {
        let c = d.room[k];
        let count = int.levels.iter().flat_map(|l| &l.rooms).filter(|r| r.kind == k).count();
        let half = sh.text_h(scale) / 2.0;
        sh.legend_row(&mut at, &format!("{k} {count}"), |s, q| s.fill(&[vec![(q.0 - half, q.1 - half), (q.0 + half, q.1 - half), (q.0 + half, q.1 + half), (q.0 - half, q.1 + half), (q.0 - half, q.1 - half)]], c));
    }
    let (fc, fr, cc) = (d.furniture, d.furniture_px, d.camera);
    sh.legend_row(&mut at, "FURNITURE", |s, q| s.dot(q, fr, fc));
    sh.legend_row(&mut at, "STAIR HEAD", |s, q| s.dot(q, d.stair_head_px, ink));
    sh.legend_row(&mut at, "ROOM CAMERA", |s, q| s.dot(q, d.camera_px, cc));
    Ok(sh)
}

pub fn run(args: &[String]) -> Result<()> {
    let d: Def = defs::load("cli/floorplan")?;
    let dir = Path::new(pos(args, 1, "map directory")?);
    let building: usize = pos(args, 2, "building id")?.parse().context("building id is a number")?;
    let out = Path::new(pos(args, 3, "out.png")?);
    let m = read_map(dir)?;
    let int = m.interiors.iter().find(|i| i.building == building);
    let cams = int.map(|i| cameras(i, &d)).unwrap_or_default();
    let sh = sheet(&m, building, &d, &cams)?;
    sh.save(out)?;
    if let Some(i) = int {
        println!("building {building}: {} levels, {} rooms, {} doors, {} stairs, {} furniture -> {}", i.levels.len(), cams.len(), i.levels.iter().map(|l| l.doors.len()).sum::<usize>(), i.levels.iter().map(|l| l.stairs.len()).sum::<usize>(), i.levels.iter().map(|l| l.furniture.len()).sum::<usize>(), out.display());
    }
    if let Some(j) = arg(args, "--json") {
        let jp = Path::new(&j);
        let shots = jp.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        std::fs::write(jp, serde_json::to_vec_pretty(&poses(&cams, building, &d, shots))?)?;
        println!("{} room cameras -> {j}", cams.len());
    }
    Ok(())
}
