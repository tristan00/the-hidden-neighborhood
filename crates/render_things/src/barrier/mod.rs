mod form;
mod retaining;

use anyhow::{ensure, Result};
use form::{parts, Form};
use map::schema::{Barrier, FenceHole, Map};
use render_kit::{Builder, Paint, Pt, Rgb};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub end_post_share: f64,
    pub footing: f64,
    pub gate_frame: f64,
    pub sides: usize,
    material: BTreeMap<String, Rgb>,
    form: BTreeMap<String, Form>,
}

impl Def {
    pub fn load() -> Result<Def> {
        let d: Def = map::defs::load("render/barriers")?;
        ensure!(d.material.contains_key(UNSTATED) && d.form.contains_key(UNSTATED), "defs/render/barriers.toml: [material] and [form] need an {UNSTATED} entry");
        Ok(d)
    }

    fn colour(&self, material: &str) -> Rgb {
        *self.material.get(material).unwrap_or(&self.material[UNSTATED])
    }

    pub fn plant(&self, form: &str) -> bool {
        self.form.get(form).is_some_and(|f| f.plant)
    }
}

const UNSTATED: &str = "unstated";

pub fn draw(b: &mut Builder, map: &Map, ground: Option<&map::ground::Ground>) -> Result<()> {
    let d = Def::load()?;
    b.stand(None);
    for br in map.barriers.iter().filter(|br| !d.plant(&br.form)) {
        one(b, br, &d, ground);
    }
    Ok(())
}

fn material_key(material: &str, form: &str) -> &'static str {
    match material {
        "wood" => "floor/boards",
        "brick" => "wall/brick",
        "stone" => "wall/stone",
        "concrete" => "wall/concrete",
        "metal" => "wall/metal",
        "vinyl" => "wall/siding",
        "glass" => "glass/clear",
        _ => match form {
            "guard_rail" | "railing" | "chain_link" | "chain" => "wall/metal",
            "wall" | "wall_piers" | "solid" | "jersey" | "plinth" => "wall/concrete",
            _ => "floor/boards",
        },
    }
}

fn is_masonry_barrier(br: &Barrier) -> bool {
    matches!(br.kind.as_str(), "wall" | "retaining_wall" | "city_wall")
        || matches!(br.material.as_str(), "concrete" | "brick" | "stone")
        || matches!(br.form.as_str(), "wall" | "wall_piers" | "jersey" | "plinth")
}

fn resolve_style<'a>(br: &Barrier, d: &'a Def) -> (&'a Form, &'static str, Rgb) {
    let masonry = is_masonry_barrier(br);
    let form_name = if !masonry && matches!(br.form.as_str(), "" | "unknown" | "unstated" | "solid") {
        "panel"
    } else if masonry && matches!(br.form.as_str(), "" | "unknown" | "unstated") {
        "wall"
    } else {
        br.form.as_str()
    };
    let mat_name = if !masonry && matches!(br.material.as_str(), "" | "unknown" | "unstated") && matches!(form_name, "panel" | "picket" | "rail" | "open") {
        "wood"
    } else {
        br.material.as_str()
    };
    let f = d.form.get(form_name).unwrap_or(&d.form[UNSTATED]);
    let mat = material_key(mat_name, form_name);
    let col = if br.colour.len() == 3 {
        [br.colour[0], br.colour[1], br.colour[2]]
    } else if form_name == "chain_link" && matches!(mat_name, "" | "unknown" | "metal") {
        [145, 150, 154]
    } else if d.material.contains_key(mat_name) {
        d.colour(mat_name)
    } else if masonry {
        d.colour("concrete")
    } else {
        d.colour(UNSTATED)
    };
    (f, mat, col)
}

enum Opening<'a> {
    Gate,
    Hole(&'a FenceHole),
}

fn one(b: &mut Builder, br: &Barrier, d: &Def, ground: Option<&map::ground::Ground>) {
    let (f, mat, col) = resolve_style(br, d);
    let paint = Paint::new(mat, col);
    if br.kind == map::ground::RETAINING && retaining::draw(b, br, f, ground, d, &paint) {
        return;
    }
    let (runs, spans) = split_openings(br);
    let plinth = br.base.as_ref().filter(|x| x.height > 0.0 && x.height < br.height);
    let z0 = plinth.map_or(-d.footing, |x| x.height);
    for run in &runs {
        if let (Some(x), Some(pf)) = (plinth, d.form.get("plinth")) {
            parts(b, run, pf, -d.footing, x.height, None, d, &Paint::new(material_key(&x.material, "plinth"), d.colour(&x.material)), ground);
        }
        parts(b, run, f, z0, br.height, br.thickness, d, &paint, ground);
    }
    for (a, e, opening) in spans {
        match opening {
            Opening::Gate => leaf(b, a, e, f, br, d, &paint, ground),
            Opening::Hole(h) => hole_span(b, a, e, h, f, br, z0, plinth, d, &paint, ground),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn hole_span(
    b: &mut Builder,
    a: Pt,
    e: Pt,
    h: &FenceHole,
    f: &Form,
    br: &Barrier,
    z0: f64,
    plinth: Option<&map::schema::BarrierBase>,
    d: &Def,
    paint: &Paint,
    ground: Option<&map::ground::Ground>,
) {
    if h.kind == "gap" || h.top >= br.height - 0.04 {
        return;
    }
    let fill = Form { post: 0.0, spacing: 0.0, ..f.clone() };
    let hole_bot = h.bottom.max(0.0);
    let hole_top = h.top.clamp(hole_bot + 0.06, br.height);
    if let (Some(x), Some(pf)) = (plinth, d.form.get("plinth")) {
        let p_paint = Paint::new(material_key(&x.material, "plinth"), d.colour(&x.material));
        if hole_bot > 0.02 {
            parts(b, &[a, e], pf, -d.footing, x.height.min(hole_bot), None, d, &p_paint, ground);
        }
        if x.height > hole_top + 0.02 {
            parts(b, &[a, e], pf, hole_top, x.height, None, d, &p_paint, ground);
        }
    }
    if hole_bot > z0.max(0.0) + 0.02 {
        parts(b, &[a, e], &fill, z0, hole_bot, br.thickness, d, paint, ground);
    }
    if br.height > hole_top + 0.02 {
        parts(b, &[a, e], &fill, hole_top, br.height, br.thickness, d, paint, ground);
    }
    if h.kind == "hedgehog" {
        if let Some((u, _)) = render_kit::plane::dir(a, e) {
            let thick = br.thickness.filter(|t| *t > 0.0).unwrap_or(f.slab.max(f.board_depth).max(0.04)) + 0.015;
            let trim = Paint::new("floor/boards", [92, 68, 46]);
            b.bar(a, e, thick * 0.5, hole_top, (hole_top + 0.03).min(br.height), &trim);
            b.boxy(a, u, 0.025, thick, hole_bot, hole_top, &trim);
            b.boxy(e, u, 0.025, thick, hole_bot, hole_top, &trim);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn leaf(b: &mut Builder, a: Pt, e: Pt, f: &Form, br: &Barrier, d: &Def, paint: &Paint, ground: Option<&map::ground::Ground>) {
    let fw = d.gate_frame;
    let Some((u, len)) = render_kit::plane::dir(a, e) else { return };
    if len <= 2.0 * fw {
        return;
    }
    let (a1, e1) = ([a[0] + u[0] * fw / 2.0, a[1] + u[1] * fw / 2.0], [e[0] - u[0] * fw / 2.0, e[1] - u[1] * fw / 2.0]);
    let base = br.base.as_ref().map_or(0.0, |x| x.height.min(br.height));
    for p in [a1, e1] {
        b.boxy(p, u, fw, fw, base, br.height, paint);
    }
    for z in [base, br.height - fw] {
        b.bar(a1, e1, fw / 2.0, z, z + fw, paint);
    }
    let fill = Form { post: 0.0, spacing: 0.0, ..f.clone() };
    parts(b, &[a1, e1], &fill, base, br.height, br.thickness, d, paint, ground);
}

fn split_openings(br: &Barrier) -> (Vec<Vec<Pt>>, Vec<(Pt, Pt, Opening<'_>)>) {
    let mut intervals: Vec<(f64, f64, Opening<'_>)> = Vec::with_capacity(br.gates.len() + br.holes.len());
    for g in &br.gates {
        if g.to > g.from + 0.02 {
            intervals.push((g.from, g.to, Opening::Gate));
        }
    }
    for h in &br.holes {
        let half = h.width * 0.5;
        let (a, e) = ((h.at - half).max(0.0), h.at + half);
        if e > a + 0.02 {
            intervals.push((a, e, Opening::Hole(h)));
        }
    }
    intervals.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut filtered: Vec<(f64, f64, Opening<'_>)> = Vec::with_capacity(intervals.len());
    let mut cursor = 0.0_f64;
    for (a, e, kind) in intervals {
        let s = a.max(cursor);
        if e > s + 0.02 {
            cursor = e;
            filtered.push((s, e, kind));
        }
    }
    let gaps: Vec<(f64, f64)> = filtered.iter().map(|(a, e, _)| (*a, *e)).collect();
    let (runs, endpoints) = render_kit::plane::split_gaps(&br.line, &gaps);
    let spans = endpoints.into_iter().zip(filtered.into_iter().map(|(_, _, k)| k)).map(|((a, e), k)| (a, e, k)).collect();
    (runs, spans)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn barrier_material_maps_to_pbr_keys() {
        assert_eq!(material_key("wood", "panel"), "floor/boards");
        assert_eq!(material_key("brick", "wall"), "wall/brick");
        assert_eq!(material_key("metal", "guard_rail"), "wall/metal");
        assert_eq!(material_key("unknown", "guard_rail"), "wall/metal");
        assert_eq!(material_key("unknown", "open"), "floor/boards");
        assert_eq!(material_key("unknown", "solid"), "wall/concrete");
    }

    #[test]
    fn untyped_fence_defaults_to_wooden_panel_not_concrete_wall() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let d = Def::load().unwrap();
        for (kind, form, mat) in [("fence", "unknown", "unknown"), ("barrier", "solid", "unknown"), ("barrier", "unknown", "unknown")] {
            let br = Barrier { kind: kind.into(), form: form.into(), material: mat.into(), line: vec![[0.0, 0.0], [6.0, 0.0]], height: 1.8, ..Default::default() };
            let (f, key, _) = resolve_style(&br, &d);
            assert_eq!(key, "floor/boards", "{kind}|{form}|{mat} should render as wood boards");
            assert!(f.board > 0.0, "{kind}|{form}|{mat} should use individual vertical boards");
            assert_eq!(f.slab, 0.0, "{kind}|{form}|{mat} should not use a masonry slab");
        }
        let wall = Barrier { kind: "wall".into(), form: "unknown".into(), material: "brick".into(), line: vec![[0.0, 0.0], [6.0, 0.0]], height: 1.8, ..Default::default() };
        let (wf, wkey, _) = resolve_style(&wall, &d);
        assert_eq!(wkey, "wall/brick");
        assert!(wf.slab > 0.0);
    }

    #[test]
    fn barrier_cuts_out_hedgehog_hole_and_gap() {
        let br = Barrier {
            kind: "fence".into(),
            material: "wood".into(),
            form: "panel".into(),
            line: vec![[0.0, 0.0], [10.0, 0.0]],
            height: 1.8,
            holes: vec![
                FenceHole { at: 3.0, width: 0.13, bottom: 0.0, top: 0.13, kind: "hedgehog".into() },
                FenceHole { at: 7.0, width: 0.8, bottom: 0.0, top: 1.8, kind: "gap".into() },
            ],
            ..Default::default()
        };
        let (runs, spans) = split_openings(&br);
        assert_eq!(runs.len(), 3);
        assert_eq!(spans.len(), 2);
    }

    #[test]
    fn retaining_wall_infers_orientation_and_emits_coping_plinth_pilasters() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let (nx, ny, cell) = (11, 11, 2.0);
        let mut z = vec![0.0f32; nx * ny];
        for j in 0..ny {
            let y = -10.0 + j as f64 * cell;
            for i in 0..nx {
                z[j * nx + i] = if y >= 0.0 { 3.0 } else { 0.0 };
            }
        }
        let map = Map {
            terrain: Some(map::schema::Terrain { cell, x0: -10.0, y0: -10.0, nx, ny, datum: 0.0, z, filled: vec![] }),
            barriers: vec![Barrier { kind: "retaining_wall".into(), line: vec![[-8.0, 0.0], [8.0, 0.0]], height: 1.0, ..Default::default() }],
            ..Default::default()
        };
        let mut b = Builder::new(None);
        draw(&mut b, &map, map::ground::Ground::new(&map).as_ref()).unwrap();
        let pieces = b.finish();
        assert!(pieces.iter().any(|p| p.material == "wall/concrete"));
        assert!(pieces.iter().any(|p| p.material == "trim"));
        assert!(pieces.iter().any(|p| p.material == "plinth"));
        let wall = pieces.iter().find(|p| p.material == "wall/concrete").unwrap();
        assert!(wall.mesh.uvs.iter().any(|uv| uv[0] > 5.0), "retaining wall must have continuous along-wall UVs");
    }

    #[test]
    fn steep_slope_fences_and_walls_ground_below_lowest_local_dem() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let (nx, ny, cell) = (11, 11, 2.0);
        let mut z = vec![0.0f32; nx * ny];
        for j in 0..ny {
            let y = -10.0 + j as f64 * cell;
            for i in 0..nx {
                z[j * nx + i] = (0.75 * y) as f32;
            }
        }
        let map = Map {
            terrain: Some(map::schema::Terrain { cell, x0: -10.0, y0: -10.0, nx, ny, datum: 0.0, z, filled: vec![] }),
            barriers: vec![
                Barrier { kind: "fence".into(), form: "panel".into(), material: "wood".into(), line: vec![[-6.0, 0.0], [6.0, 0.0]], height: 1.8, ..Default::default() },
                Barrier { kind: "wall".into(), form: "wall".into(), material: "brick".into(), line: vec![[-6.0, 3.0], [6.0, 3.0]], height: 1.5, ..Default::default() },
            ],
            ..Default::default()
        };
        let grid = render_kit::Grid {
            cell,
            x0: -10.0,
            y0: -10.0,
            nx,
            ny,
            z: std::sync::Arc::from(map.terrain.as_ref().unwrap().z.as_slice()),
        };
        let mut b = Builder::new(Some(grid.clone()));
        draw(&mut b, &map, map::ground::Ground::new(&map).as_ref()).unwrap();
        let pieces = b.finish();
        let wood = pieces.iter().find(|p| p.material == "floor/boards").expect("wood fence emitted");
        let min_wood_z = wood.mesh.positions.iter().map(|p| p[2]).fold(f32::INFINITY, f32::min);
        assert!(min_wood_z < -1.55, "wood fence boards/posts must extend below lowest local DEM vertex (-1.5 m), got {min_wood_z}");
        let brick = pieces.iter().find(|p| p.material == "wall/brick").expect("brick wall emitted");
        let min_brick_z = brick.mesh.positions.iter().map(|p| p[2]).fold(f32::INFINITY, f32::min);
        assert!(min_brick_z < 1.45, "brick wall at y=3 must extend downhill below lowest local DEM (1.50 m at y=2), got {min_brick_z}");
    }
}
