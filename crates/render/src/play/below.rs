use super::Play;
use crate::camera::to_bevy;
use crate::defs::Defs;
use crate::material::{self, Table, World};
use bevy::prelude::*;
use map::schema::Map;
use render_kit::{Builder, Paint, Rgb};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct BelowDef {
    pub under: f64,
    pub reach: f64,
    pub step: f64,
    pub hole: f64,
    pub soil_below: f64,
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
    pub soil_colour: Rgb,
    pub den_reach: f64,
    pub den: BTreeMap<String, DenShape>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct DenShape {
    pub shape: String,
    pub size: [f64; 3],
    pub inward: f64,
    pub drop: f64,
    pub material: String,
    pub colour: Rgb,
}

fn tube(b: &mut Builder, a: [f64; 3], e: [f64; 3], r: f64, sides: usize, paint: &Paint) {
    let d = [e[0] - a[0], e[1] - a[1], e[2] - a[2]];
    let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if l <= 0.0 {
        return;
    }
    let u = [d[0] / l, d[1] / l, d[2] / l];
    let h = (u[0] * u[0] + u[1] * u[1]).sqrt();
    let s = if h > 0.0 { [-u[1] / h, u[0] / h, 0.0] } else { [1.0, 0.0, 0.0] };
    let t = [u[1] * s[2] - u[2] * s[1], u[2] * s[0] - u[0] * s[2], u[0] * s[1] - u[1] * s[0]];
    let at = |c: [f64; 3], k: usize| {
        let a = std::f64::consts::TAU * k as f64 / sides as f64;
        let (x, y) = (a.cos() * r, a.sin() * r);
        [c[0] + s[0] * x + t[0] * y, c[1] + s[1] * x + t[1] * y, c[2] + s[2] * x + t[2] * y]
    };
    for k in 0..sides {
        let (p0, p1, q0, q1) = (at(a, k), at(a, k + 1), at(e, k), at(e, k + 1));
        b.quad(p0, p1, q1, q0, paint);
        b.quad(p0, q0, q1, p1, paint);
    }
}

fn lerp(a: [f64; 3], e: [f64; 3], f: f64) -> [f64; 3] {
    [a[0] + (e[0] - a[0]) * f, a[1] + (e[1] - a[1]) * f, a[2] + (e[2] - a[2]) * f]
}

fn drains(b: &mut Builder, map: &Map, d: &BelowDef, at: [f64; 2]) {
    let ground = |p: [f64; 2]| map.terrain.as_ref().map_or(0.0, |t| t.at(p));
    let near = |p: [f64; 2]| (p[0] - at[0]).hypot(p[1] - at[1]) <= d.reach;
    let (pipe, water, soil) = (Paint::new("concrete", d.pipe_colour), Paint::new("water", d.water_colour), Paint::new("soil", d.soil_colour));
    let mut deepest = ground(at);
    for n in map.networks.iter().filter(|n| d.drains.contains(&n.kind)) {
        let z = |i: usize| ground(n.nodes[i].p) + n.nodes[i].z;
        for l in n.links.iter().filter(|l| l.a < n.nodes.len() && l.b < n.nodes.len()) {
            let (pa, pb) = (n.nodes[l.a].p, n.nodes[l.b].p);
            if !near(pa) && !near(pb) {
                continue;
            }
            let r = l.size / 2.0;
            let (a, e) = ([pa[0], pa[1], z(l.a) + r], [pb[0], pb[1], z(l.b) + r]);
            deepest = deepest.min(z(l.a)).min(z(l.b));
            tube(b, a, e, r + d.wall, d.sides, &pipe);
            let len = (pb[0] - pa[0]).hypot(pb[1] - pa[1]);
            let mut s = d.joint;
            while s < len {
                let f = s / len;
                let g = (s + d.collar) / len;
                tube(b, lerp(a, e, f), lerp(a, e, g.min(1.0)), r + d.wall + d.lip, d.sides, &pipe);
                s += d.joint;
            }
            let depth = l.size * d.water;
            let half = (r * r - (r - depth).powi(2)).max(0.0).sqrt();
            let (dx, dy) = ((pb[0] - pa[0]) / len.max(f64::EPSILON), (pb[1] - pa[1]) / len.max(f64::EPSILON));
            let side = [-dy * half, dx * half];
            let (za, zb) = (z(l.a) + depth, z(l.b) + depth);
            b.quad([pa[0] - side[0], pa[1] - side[1], za], [pa[0] + side[0], pa[1] + side[1], za], [pb[0] + side[0], pb[1] + side[1], zb], [pb[0] - side[0], pb[1] - side[1], zb], &water);
        }
        for (i, node) in n.nodes.iter().enumerate().filter(|(_, x)| near(x.p)) {
            b.cylinder(node.p, d.chamber / 2.0, z(i), ground(node.p), d.sides, &pipe);
        }
    }
    let top = ground(at);
    tube(b, [at[0], at[1], deepest - d.soil_below], [at[0], at[1], top], d.hole, d.sides, &soil);
}

fn dens(b: &mut Builder, map: &Map, layer: &map::game::GameLayer, d: &BelowDef, at: [f64; 2], under: bool) {
    let ground = |p: [f64; 2]| map.terrain.as_ref().map_or(0.0, |t| t.at(p));
    for den in layer.dens.iter().filter(|x| (x.p[0] - at[0]).hypot(x.p[1] - at[1]) <= d.den_reach) {
        let Some(s) = d.den.get(&den.kind) else { continue };
        if !under && (s.shape == "tunnel" || den.kind == "under") {
            continue;
        }
        let paint = Paint::new(&s.material, s.colour);
        let f = den.facing;
        let z = den.z;
        let c = [den.p[0] - f[0] * s.inward, den.p[1] - f[1] * s.inward];
        let [w, dd, h] = s.size;
        match s.shape.as_str() {
            "box" => {
                let (u, v) = ([f[1], -f[0]], [-f[0], -f[1]]);
                let corner = |a: f64, e: f64, zz: f64| [c[0] + u[0] * a + v[0] * e, c[1] + u[1] * a + v[1] * e, zz];
                let (x, y, z0, z1) = (w / 2.0, dd / 2.0, z - s.drop, z - s.drop + h);
                for (p, q, r, t) in [
                    (corner(-x, -y, z0), corner(x, -y, z0), corner(x, y, z0), corner(-x, y, z0)),
                    (corner(-x, -y, z1), corner(x, -y, z1), corner(x, y, z1), corner(-x, y, z1)),
                    (corner(-x, -y, z0), corner(x, -y, z0), corner(x, -y, z1), corner(-x, -y, z1)),
                    (corner(x, -y, z0), corner(x, y, z0), corner(x, y, z1), corner(x, -y, z1)),
                    (corner(x, y, z0), corner(-x, y, z0), corner(-x, y, z1), corner(x, y, z1)),
                    (corner(-x, y, z0), corner(-x, -y, z0), corner(-x, -y, z1), corner(-x, y, z1)),
                ] {
                    b.quad(p, q, r, t, &paint);
                    b.quad(p, t, r, q, &paint);
                }
            }
            "cylinder" => tube(b, [c[0], c[1], z - s.drop], [c[0], c[1], z - s.drop + h], w / 2.0, d.sides, &paint),
            "tunnel" => {
                let chamber = [c[0], c[1], ground(den.p) - s.drop];
                for hole in std::iter::once(den.p).chain(den.holes.iter().copied()) {
                    tube(b, [hole[0], hole[1], ground(hole) - h * 0.55], chamber, h / 2.0, d.sides, &paint);
                }
                tube(b, [chamber[0] - f[0] * dd / 2.0, chamber[1] - f[1] * dd / 2.0, chamber[2]], [chamber[0] + f[0] * dd / 2.0, chamber[1] + f[1] * dd / 2.0, chamber[2]], w / 2.0, d.sides, &paint);
            }
            _ => {}
        }
    }
}

#[derive(Default)]
pub struct Shown {
    key: Option<(bool, [i64; 2])>,
    entities: Vec<Entity>,
    light: Option<Entity>,
}

pub fn below(play: &Play, d: &BelowDef) -> Option<([f64; 2], f64, bool)> {
    let s = &play.rec.sim;
    let body = &s.agents[s.player?].body;
    let g = s.map.terrain.as_ref().map_or(0.0, |t| t.at(body.p));
    Some((body.p, body.z, body.z < g - d.under))
}

#[allow(clippy::too_many_arguments)]
pub fn draw(
    mut commands: Commands,
    play: Res<Play>,
    defs: Res<Defs>,
    mut table: ResMut<Table>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<World>>,
    cams: Query<&Transform, (With<Camera3d>, Without<crate::ui::minimap::PlanCamera>)>,
    mut shown: Local<Shown>,
) {
    let d = &defs.below;
    let Some((p, z, under)) = below(&play, d) else { return };
    let key = (under, [(p[0] / d.step).round() as i64, (p[1] / d.step).round() as i64]);
    let eye = to_bevy([p[0], p[1], z + d.light_lift]);
    if under {
        let camera = cams.iter().map(|t| t.translation).next().unwrap_or(eye);
        material::cut(&table, &mut materials, eye, camera, d.hole as f32);
    }
    if shown.key == Some(key) {
        if let Some(l) = shown.light {
            commands.entity(l).insert(Transform::from_translation(eye));
        }
        return;
    }
    if shown.key.is_some_and(|k| k.0) && !under {
        material::cut(&table, &mut materials, eye, eye, 0.0);
    }
    shown.key = Some(key);
    for e in shown.entities.drain(..) {
        commands.entity(e).despawn();
    }
    if let Some(l) = shown.light.take() {
        commands.entity(l).despawn();
    }
    let s = &play.rec.sim;
    let mut b = Builder::new(None);
    if under {
        drains(&mut b, &s.map, d, p);
        shown.light = Some(commands.spawn((PointLight { intensity: d.light as f32, range: d.light_range as f32, ..default() }, Transform::from_translation(eye))).id());
    }
    dens(&mut b, &s.map, &s.layer, d, p, under);
    let pieces = b.finish();
    table.ensure(
        pieces.iter().filter_map(|p| defs.materials.row(&p.material).ok().map(|(r, _)| r)),
        &defs.materials,
        &defs.weather,
        &mut images,
        &mut materials,
    );
    for piece in pieces {
        let Some(mat) = defs.materials.row(&piece.material).ok().and_then(|(r, _)| table.handles.get(r)).cloned() else { continue };
        shown.entities.push(commands.spawn((Mesh3d(meshes.add(crate::stream::dynamic_mesh(piece.mesh, None))), MeshMaterial3d(mat), Transform::default())).id());
    }
}
