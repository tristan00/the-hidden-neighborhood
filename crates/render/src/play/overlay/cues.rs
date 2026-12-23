use super::*;

#[derive(Component)]
pub struct VfxNode;

const PUFFS: usize = 24;
const NEAR_CAMERA_M: f32 = 2.4;
const SPRAY_EMIT_S: f32 = 0.32;
const SPRAY_TRAVEL_S: f32 = 0.38;
const SPRAY_ALPHA: f32 = 0.58;
const SPRAY_GLOW: f32 = 0.55;
const SOIL_GLOW: f32 = 0.35;
const SOIL_NEAR_CAMERA_M: f32 = 0.18;
const SOIL_LOFT_M: f32 = 0.22;
const SOIL_SPREAD_RAD: f64 = 1.9;

fn near_camera(p: Vec3, cam: Vec3) -> bool {
    p.distance_squared(cam) < NEAR_CAMERA_M * NEAR_CAMERA_M
}

#[derive(Default)]
pub struct VfxPool {
    mesh: Option<Handle<Mesh>>,
    puff_tex: Option<Handle<Image>>,
    nodes: Vec<(Entity, Handle<StandardMaterial>)>,
}

fn make_soft_puff_image(images: &mut Assets<Image>) -> Handle<Image> {
    let size = 64u32;
    let mut data = Vec::with_capacity((size * size * 4) as usize);
    let half = (size as f32 - 1.0) * 0.5;
    for y in 0..size {
        for x in 0..size {
            let nx = (x as f32 - half) / half;
            let ny = (y as f32 - half) / half;
            let r2 = nx * nx + ny * ny;
            let a = (1.0 - r2).max(0.0).powf(2.4);
            let u = (a * 255.0).round().clamp(0.0, 255.0) as u8;
            data.extend_from_slice(&[255, 255, 255, u]);
        }
    }
    images.add(bevy::image::Image::new(
        bevy::render::render_resource::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 1,
        },
        bevy::render::render_resource::TextureDimension::D2,
        data,
        bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
        bevy::asset::RenderAssetUsages::default(),
    ))
}

impl VfxPool {
    fn ensure(
        &mut self,
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        images: &mut Assets<Image>,
        materials: &mut Assets<StandardMaterial>,
        need: usize,
    ) {
        let mesh = self.mesh.get_or_insert_with(|| meshes.add(Rectangle::new(1.0, 1.0))).clone();
        let tex = self.puff_tex.get_or_insert_with(|| make_soft_puff_image(images)).clone();
        while self.nodes.len() < need {
            let mat = materials.add(StandardMaterial {
                base_color: Color::NONE,
                base_color_texture: Some(tex.clone()),
                emissive: LinearRgba::BLACK,
                unlit: true,
                cull_mode: None,
                alpha_mode: AlphaMode::Blend,
                depth_bias: 0.0,
                ..default()
            });
            let entity = commands
                .spawn((
                    Mesh3d(mesh.clone()),
                    MeshMaterial3d(mat.clone()),
                    Transform::default(),
                    Visibility::Hidden,
                    VfxNode,
                    DespawnOnExit(crate::AppState::Playing),
                ))
                .id();
            self.nodes.push((entity, mat));
        }
    }
}

const TRAIL_PUFFS: usize = 180;
const ANIMAL_SCENT_M: f64 = 22.0;
const TRACK_PUFFS: usize = 48;
const TRAIL_DRIFT_MS: f64 = 0.6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scent {
    Food,
    Shelter,
    Animal,
    Ally,
    Danger,
    Water,
}

impl Scent {
    #[cfg(test)]
    pub(crate) const ALL: [Scent; 6] = [Scent::Food, Scent::Shelter, Scent::Animal, Scent::Ally, Scent::Danger, Scent::Water];

    pub(crate) fn rgb(self, d: &crate::play::PlayDef) -> [u8; 3] {
        match self {
            Scent::Food => d.cue_scent_food,
            Scent::Shelter => d.cue_scent_shelter,
            Scent::Animal => d.cue_scent_animal,
            Scent::Ally => d.cue_track_ally,
            Scent::Danger => d.cue_strike,
            Scent::Water => d.cue_scent_water,
        }
    }
}

#[derive(Clone, Copy)]
enum Motion {
    Wisp,
    Blot,
    Stream(Vec3),
}

struct Plume {
    pos: Vec3,
    height: f32,
    radius: f32,
    rgb: [u8; 3],
    alpha: f32,
    seed: f64,
    layers: usize,
    motion: Motion,
}

struct Trail {
    end: [f64; 3],
    rgb: [u8; 3],
    width: f32,
    seed: f64,
}

#[derive(Default)]
pub struct CueCache {
    key: Option<(u64, u32, Option<usize>, sim::kingdom::PartyGroup, bool, bool, Option<(u32, u32)>)>,
    rings: Vec<(Vec3, f32, Color)>,
    den_cues: Vec<(Vec3, f32, Color)>,
    plumes: Vec<Plume>,
    trails: Vec<Trail>,
    links: Vec<(Vec3, Vec3, [u8; 3], f32, f64)>,
    beacons: Vec<(Vec3, f32, Color)>,
}

fn puff_material(materials: &mut Assets<StandardMaterial>, mat_h: &Handle<StandardMaterial>, rgb: [u8; 3], alpha: f32, glow: f32) {
    if let Some(mut mat) = materials.get_mut(mat_h) {
        let c = Color::srgba_u8(rgb[0], rgb[1], rgb[2], (alpha * 255.0).clamp(0.0, 255.0) as u8);
        mat.alpha_mode = AlphaMode::Blend;
        mat.unlit = true;
        mat.base_color = c;
        mat.emissive = LinearRgba::from(c) * glow;
    }
}

#[allow(clippy::too_many_arguments)]
pub fn cues(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut vfx_q: Query<(&mut Transform, &mut Visibility), With<VfxNode>>,
    cams: Query<&GlobalTransform, (With<Camera3d>, Without<crate::ui::minimap::PlanCamera>)>,
    mut pool: Local<VfxPool>,
    play: Res<Play>,
    defs: Res<Defs>,
    time: Res<Time<Real>>,
    mut gizmos: Gizmos,
    mut cache: Local<CueCache>,
) {
    let d = &defs.play;
    let s = &play.rec.sim;
    let Some((me_idx, me)) = s.player.map(|i| (i, &s.agents[i])) else {
        return;
    };
    let (cam_pos, cam_rot) = cams
        .iter()
        .next()
        .map(|gt| {
            let (_, rot, tr) = gt.to_scale_rotation_translation();
            (tr, rot)
        })
        .unwrap_or((to_bevy([me.body.p[0], me.body.p[1], me.body.z + 1.0]), Quat::IDENTITY));
    let now_real = time.elapsed_secs_f64();
    let blend = play.scent_blend;
    let trail_blend = play.trail_blend;
    let scent_shown = play.scent_active || blend > 0.02;
    let trail_shown = trail_blend > 0.02;
    let quest_key = s.active_quest.as_ref().map(|q| (q.giver_id, q.progress));
    let key = (s.clock.tick, me.id, me.body.indoor, play.party_group, scent_shown, trail_shown, quest_key);
    if cache.key != Some(key) {
        let cache = &mut *cache;
        cache.key = Some(key);
        cache.rings.clear();
        cache.den_cues.clear();
        cache.plumes.clear();
        cache.links.clear();
        cache.beacons.clear();
        if play.scent_active || !trail_shown {
            cache.trails.clear();
        }
        let refresh_trails = play.scent_active;
        let rings = &mut cache.rings;
        let den_cues = &mut cache.den_cues;
        let plumes = &mut cache.plumes;
        let trails = &mut cache.trails;
        let links = &mut cache.links;
        let beacons = &mut cache.beacons;
        let ground = |p: [f64; 2]| s.map.terrain.as_ref().map_or(0.0, |t| t.at(p));
        let visible_scent = |q: [f64; 2]| s.can_interact_point(me_idx, q, ground(q) + 0.35, None, false);
        let smellable = |q: [f64; 2]| {
            let gz = ground(q);
            let dist = (q[0] - me.body.p[0]).hypot(q[1] - me.body.p[1]);
            s.solids.clear(me.body.p, me.body.z + 1.1, q, gz + 1.1, me.body.indoor) > 0.0 || dist <= 9.0
        };
        let reach2 = d.cue_reach * d.cue_reach;
        if scent_shown || trail_shown {
            for &ti in s.food_things() {
                let t = &s.things[ti];
                if t.food == 0 || t.indoor != me.body.indoor {
                    continue;
                }
                let d2 = (t.p[0] - me.body.p[0]).powi(2) + (t.p[1] - me.body.p[1]).powi(2);
                if d2 <= reach2 {
                    let z = t.z.max(ground(t.p));
                    let c = Scent::Food.rgb(d);
                    rings.push((to_bevy([t.p[0], t.p[1], z + d.cue_lift]), (d.cue_ring * 0.85) as f32, Color::srgba_u8(c[0], c[1], c[2], 175)));
                }
            }
        }
        let food_reach = super::super::FOOD_SCENT_M;
        let smelled_food: Vec<(f64, [f64; 2], f64)> = if scent_shown {
            super::super::smelled_food(s, me_idx, food_reach).into_iter().filter(|f| f.0 > reach2).take(6).collect()
        } else {
            Vec::new()
        };
        for (i, (d2, p, z)) in smelled_food.into_iter().enumerate() {
            let dist = d2.sqrt();
            let fade = (1.0 - (dist / food_reach.max(1.0)) * 0.6).clamp(0.3, 1.0) as f32;
            plumes.push(Plume {
                pos: to_bevy([p[0], p[1], z + 0.10]),
                height: 0.7,
                radius: 0.26,
                rgb: Scent::Food.rgb(d),
                alpha: 0.30 * fade,
                seed: i as f64 * 1.9 + p[0] * 0.3,
                layers: 3,
                motion: Motion::Wisp,
            });
            if refresh_trails && i < 3 {
                trails.push(Trail { end: [p[0], p[1], z], rgb: Scent::Food.rgb(d), width: 0.22, seed: i as f64 * 1.7 });
            }
        }
        if scent_shown {
            let water_reach = 18.0;
            let water_reach2 = water_reach * water_reach;
            let mut waters: Vec<(f64, [f64; 2], f64)> = Vec::new();
            for t in &s.things {
                if !t.active || t.indoor != me.body.indoor {
                    continue;
                }
                if !matches!(t.kind.as_str(), "puddle" | "garden_pond" | "swimming_pool" | "pet_bowl") {
                    continue;
                }
                let dx = t.p[0] - me.body.p[0];
                let dy = t.p[1] - me.body.p[1];
                let d2 = dx * dx + dy * dy;
                if d2 <= water_reach2 && smellable(t.p) {
                    waters.push((d2, t.p, t.z.max(ground(t.p))));
                }
            }
            waters.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (i, (d2, p, z)) in waters.into_iter().take(4).enumerate() {
                let fade = (1.0 - (d2.sqrt() / water_reach) * 0.6).clamp(0.3, 1.0) as f32;
                plumes.push(Plume {
                    pos: to_bevy([p[0], p[1], z + 0.10]),
                    height: 0.44,
                    radius: 0.22,
                    rgb: Scent::Water.rgb(d),
                    alpha: 0.22 * fade,
                    seed: 11.0 + i as f64 * 2.3 + p[1] * 0.3,
                    layers: 2,
                    motion: Motion::Wisp,
                });
            }
        }
        for dr in &s.drops {
            let dx = dr.p[0] - me.body.p[0];
            let dy = dr.p[1] - me.body.p[1];
            if dx * dx + dy * dy <= 14.0 * 14.0 {
                let z = dr.z.max(ground(dr.p));
                let c = d.cue_dropped;
                rings.push((to_bevy([dr.p[0], dr.p[1], z + d.cue_lift]), (d.cue_ring * 0.8) as f32, Color::srgba_u8(c[0], c[1], c[2], 70)));
            }
        }
        let now = s.now();
        if !me.body.t.person {
            let mut near_dens: Vec<(f64, [f64; 2], f64, bool)> = Vec::new();
            for di in 0..s.layer.dens.len() {
                let den = &s.layer.dens[di];
                let spot = s.den_spot(di).unwrap_or(den.p);
                let dx = spot[0] - me.body.p[0];
                let dy = spot[1] - me.body.p[1];
                let d2 = dx * dx + dy * dy;
                let is_home = s.player_home_den == Some(di);
                let is_vacant = sim::kingdom::is_vacant_den(s, di);
                let is_friendly = is_home || (me.kingdom.is_some() && sim::kingdom::den_owner(s, di) == me.kingdom);
                let gz = den.z.max(ground(spot));
                let aware = s.awareness_of_den(Some(me_idx), di);
                let cue_r = 5.5;
                if scent_shown && (is_vacant || is_friendly) && d2 <= cue_r * cue_r && (aware != sim::Awareness::Unknown || s.can_interact_point(me_idx, spot, gz + 0.25, None, false)) {
                    let dist = d2.sqrt();
                    let proximity = (1.0 - (dist / cue_r.max(0.1))).clamp(0.18, 1.0) as f32;
                    let warm = [224u8, 172, 92];
                    let col = Color::srgba_u8(warm[0], warm[1], warm[2], (92.0 * proximity) as u8);
                    let ring_r = if den.kind == "hollow" { 0.34 } else { 0.42 };
                    let ring_z = if den.kind == "hollow" { gz + 0.03 } else { ground(spot) + d.cue_lift };
                    den_cues.push((to_bevy([spot[0], spot[1], ring_z]), ring_r, col));
                }
                if scent_shown && d2 <= 22.0 * 22.0 && smellable(spot) {
                    near_dens.push((d2, spot, gz, is_home || is_friendly));
                }
            }
            near_dens.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (i, (d2, spot, gz, _)) in near_dens.into_iter().take(6).enumerate() {
                let dist = d2.sqrt();
                let fade = (1.0 - (dist / 22.0) * 0.55).clamp(0.32, 1.0) as f32;
                let rgb = Scent::Shelter.rgb(d);
                let toward = Vec3::new((spot[0] - me.body.p[0]) as f32, 0.0, -(spot[1] - me.body.p[1]) as f32).normalize_or(Vec3::X);
                plumes.push(Plume {
                    pos: to_bevy([spot[0], spot[1], gz + 0.12]),
                    height: 0.3,
                    radius: 0.3,
                    rgb,
                    alpha: 0.32 * fade,
                    seed: 23.0 + i as f64 * 1.7,
                    layers: 4,
                    motion: Motion::Stream(toward),
                });
                if refresh_trails && i < 2 {
                    trails.push(Trail { end: [spot[0], spot[1], gz], rgb, width: 0.28, seed: 7.0 + i as f64 * 2.1 });
                }
            }
        }
        if scent_shown {
            let mut near_animals: Vec<(f64, [f64; 2], f64, bool)> = Vec::new();
            for (oi, o) in s.agents.iter().enumerate() {
                if o.body.t.person || oi == me_idx || o.body.indoor != me.body.indoor || !o.present || o.sheltered || o.vitals.health <= 0.0 {
                    continue;
                }
                if !sim::senses::Senses::smells(&me.body.t, me.body.p, o.body.p, false) {
                    continue;
                }
                let dx = o.body.p[0] - me.body.p[0];
                let dy = o.body.p[1] - me.body.p[1];
                let d2 = dx * dx + dy * dy;
                if d2 <= ANIMAL_SCENT_M * ANIMAL_SCENT_M {
                    let hostile = o.role == "dog"
                        || o.mind.react.as_ref().is_some_and(|r| r.at == me.id && matches!(r.does.as_str(), "chase" | "stalk" | "warn"));
                    near_animals.push((d2, o.body.p, o.body.z.max(ground(o.body.p)), hostile));
                }
            }
            near_animals.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (i, (d2, p, z, hostile)) in near_animals.into_iter().take(6).enumerate() {
                let fade = (1.0 - (d2.sqrt() / ANIMAL_SCENT_M) * 0.45).clamp(0.45, 1.0) as f32;
                plumes.push(Plume {
                    pos: to_bevy([p[0], p[1], z + 0.04]),
                    height: if hostile { 0.6 } else { 0.1 },
                    radius: if hostile { 0.26 } else { 0.62 },
                    rgb: if hostile { Scent::Danger.rgb(d) } else { Scent::Animal.rgb(d) },
                    alpha: if hostile { 0.3 * fade } else { 0.7 * fade },
                    seed: 37.0 + i as f64 * 2.1,
                    layers: if hostile { 2 } else { 3 },
                    motion: if hostile { Motion::Wisp } else { Motion::Blot },
                });
            }
            let track_reach = 26.0f64;
            let track_reach2 = track_reach * track_reach;
            let mut tr_picked = Vec::new();
            for tr in &s.tracks {
                let dx = tr.p[0] - me.body.p[0];
                let dy = tr.p[1] - me.body.p[1];
                let d2 = dx * dx + dy * dy;
                if d2 < 1.2 * 1.2 || d2 > track_reach2 {
                    continue;
                }
                let strength = tr.strength(now);
                if strength <= 0.14 || !smellable(tr.p) {
                    continue;
                }
                tr_picked.push((d2, tr));
            }
            tr_picked.sort_by(|a, b| a.0.total_cmp(&b.0));
            let tr_picked: Vec<_> = tr_picked.into_iter().take(32).collect();
            for (i, &(d2, tr)) in tr_picked.iter().enumerate() {
                let strength = tr.strength(now) as f32;
                let dist_fade = (1.0 - (d2.sqrt() / track_reach) * 0.55).clamp(0.32, 1.0) as f32;
                let z = ground(tr.p) + 0.03;
                let class = if me.kingdom.is_some() && me.kingdom == tr.kingdom {
                    Scent::Ally
                } else if tr.species == "wildlife" || tr.kingdom.is_none() {
                    Scent::Animal
                } else {
                    Scent::Danger
                };
                let rgb = class.rgb(d);
                plumes.push(Plume {
                    pos: to_bevy([tr.p[0], tr.p[1], z]),
                    height: 0.1,
                    radius: 0.3 * strength.clamp(0.75, 1.05),
                    rgb,
                    alpha: (0.3f32 * strength * dist_fade).clamp(0.1, 0.32),
                    seed: i as f64 * 1.37 + tr.p[0] * 0.2 + tr.p[1] * 0.17,
                    layers: 1,
                    motion: Motion::Blot,
                });
                if let Some((_, nxt)) = tr_picked.iter().enumerate().filter(|&(j, &(_, o))| {
                    j > i && o.species == tr.species && o.kingdom == tr.kingdom && {
                        let seg_d = (o.p[0] - tr.p[0]).hypot(o.p[1] - tr.p[1]);
                        (0.8..=5.5).contains(&seg_d)
                    }
                }).min_by(|a, b| {
                    let da = (a.1.1.p[0] - tr.p[0]).hypot(a.1.1.p[1] - tr.p[1]);
                    let db = (b.1.1.p[0] - tr.p[0]).hypot(b.1.1.p[1] - tr.p[1]);
                    da.total_cmp(&db)
                }) {
                    let za = ground(tr.p) + 0.08;
                    let zb = ground(nxt.1.p) + 0.08;
                    let seg_a = (0.3 * strength * dist_fade).clamp(0.1, 0.3);
                    links.push((to_bevy([tr.p[0], tr.p[1], za]), to_bevy([nxt.1.p[0], nxt.1.p[1], zb]), rgb, seg_a, i as f64 * 0.91));
                }
            }
        }
        if let Some(q) = &s.active_quest {
            if let Some(tp) = q.target_point {
                let dx = tp[0] - me.body.p[0];
                let dy = tp[1] - me.body.p[1];
                let dist = dx.hypot(dy);
                if dist <= 18.0 && (scent_shown || dist <= 9.0) && visible_scent(tp) {
                    let gz = q.den_idx.and_then(|di| s.layer.dens.get(di)).map_or(0.0, |dn| dn.z).max(ground(tp));
                    let c = d.cue_den_ally;
                    let col = Color::srgba_u8(c[0], c[1], c[2], 185);
                    rings.push((to_bevy([tp[0], tp[1], gz + d.cue_lift + 0.02]), 0.56, col));
                }
            }
        }
        if let Some(c) = sim::kingdom::active_for_agent(s, me.id).filter(|_| sim::kingdom::can_command_party(s, me_idx)) {
            let (_, heavy_n, agile_n) = super::party_member_counts(s, c);
            for (grp, ord, count, rgb) in [
                (sim::kingdom::PartyGroup::Heavy, c.heavy_order, heavy_n, [242u8, 186u8, 82u8]),
                (sim::kingdom::PartyGroup::Agile, c.agile_order, agile_n, [110u8, 210u8, 255u8]),
            ] {
                if count == 0 && play.party_group != grp {
                    continue;
                }
                let op = ord.order_point;
                let z = ground(op) + d.cue_lift;
                let sel = play.party_group == sim::kingdom::PartyGroup::All || play.party_group == grp;
                let alpha = if sel { 215u8 } else { 120u8 };
                let ring_r = if grp == sim::kingdom::PartyGroup::Heavy { 0.85 } else { 0.68 };
                let b_col = Color::srgba_u8(rgb[0], rgb[1], rgb[2], alpha);
                beacons.push((to_bevy([op[0], op[1], z]), ring_r, b_col));
                let slots = count.max(1);
                let slot_col = Color::srgba_u8(rgb[0], rgb[1], rgb[2], if sel { 165 } else { 85 });
                for si in 0..slots {
                    let sp = sim::kingdom::formation_slot(op, ord.facing, ord.formation, si, slots);
                    rings.push((to_bevy([sp[0], sp[1], ground(sp) + d.cue_lift]), 0.28, slot_col));
                }
            }
        }
    }

    let flat = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    for &(pos, r, col) in &cache.rings {
        gizmos.circle(Isometry3d::new(pos, flat), r, col);
    }
    let den_pulse = 0.72 + 0.28 * (now_real * 2.4).sin() as f32;
    for &(pos, r, col) in &cache.den_cues {
        let r_outer = r * (0.96 + 0.06 * den_pulse);
        gizmos.circle(Isometry3d::new(pos, flat), r_outer, col.with_alpha(col.alpha() * den_pulse));
    }
    for (idx, &(pos, r, col)) in cache.beacons.iter().enumerate() {
        let pulse = 1.0 + 0.08 * (now_real * 1.8 + idx as f64).sin() as f32;
        gizmos.circle(Isometry3d::new(pos, flat), r * pulse, col);
    }

    let mut active_sprays = 0usize;
    for fx in &play.fx {
        let u = ((now_real - fx.started) / fx.duration.max(1e-3)).clamp(0.0, 1.0) as f32;
        if u >= 1.0 {
            continue;
        }
        let ease = 1.0 - (1.0 - u) * (1.0 - u);
        let alpha = (1.0 - u).powf(1.3);
        let col = Color::srgba_u8(fx.colour[0], fx.colour[1], fx.colour[2], (alpha * 165.0) as u8);
        let center = to_bevy(fx.p);
        match fx.kind {
            super::FxKind::Ring => {
                gizmos.circle(Isometry3d::new(center, flat), 0.12 + fx.max_radius * ease, col);
            }
            super::FxKind::DualRing => {
                gizmos.circle(Isometry3d::new(center, flat), 0.18 + fx.max_radius * 0.78 * ease, col.with_alpha(alpha * 0.52));
            }
            super::FxKind::Slash => {
                let sweep = 1.45f64;
                let head = (u as f64 * 1.45).min(1.0);
                let tail = ((u as f64 - 0.22) * 1.35).clamp(0.0, head);
                let segs = 7usize;
                let rad = 0.34 + fx.max_radius * ease;
                let mut prev = None;
                for s_i in 0..=segs {
                    let t_seg = tail + (head - tail) * (s_i as f64 / segs as f64);
                    let ang = fx.yaw + (t_seg - 0.5) * sweep;
                    let pt = to_bevy([fx.p[0] + ang.cos() * rad as f64, fx.p[1] + ang.sin() * rad as f64, fx.p[2] + 0.16]);
                    if let Some(p0) = prev {
                        gizmos.line(p0, pt, col);
                    }
                    prev = Some(pt);
                }
            }
            super::FxKind::Burst | super::FxKind::Spray | super::FxKind::Soil => {
                active_sprays += 1;
            }
        }
    }

    let plume_instances: usize = if blend > 0.02 { cache.plumes.iter().map(|p| p.layers).sum::<usize>() + TRACK_PUFFS } else { 0 };
    let trail_instances = if trail_shown { TRAIL_PUFFS } else { 0 };
    let spray_puffs = active_sprays.min(4) * PUFFS;
    let total_need = plume_instances + trail_instances + spray_puffs;
    if total_need > pool.nodes.len() {
        pool.ensure(&mut commands, &mut meshes, &mut images, &mut materials, total_need);
    }

    let mut used = 0usize;
    if trail_shown {
        let smooth = trail_blend * trail_blend * (3.0 - 2.0 * trail_blend);
        let ground = |p: [f64; 2]| s.map.terrain.as_ref().map_or(me.body.z, |t| t.at(p));
        let fwd = [me.body.yaw.cos(), me.body.yaw.sin()];
        let nose = [me.body.p[0] + fwd[0] * me.body.t.length * 0.5, me.body.p[1] + fwd[1] * me.body.t.length * 0.5];
        let spacing = d.trail_puff_m.max(0.2);
        let budget = TRAIL_PUFFS / cache.trails.len().max(1);
        for tr in &cache.trails {
            let (dx, dy) = (tr.end[0] - nose[0], tr.end[1] - nose[1]);
            let len = dx.hypot(dy);
            if len < 0.9 {
                continue;
            }
            let dir = [dx / len, dy / len];
            let side = [-dir[1], dir[0]];
            let shift = (now_real * TRAIL_DRIFT_MS + tr.seed).rem_euclid(spacing);
            let mut placed = 0usize;
            let mut along = 0.45 + shift;
            while along < len - 0.25 && placed < budget && used < pool.nodes.len() {
                let u = (along / len) as f32;
                let wave = ((now_real * 0.8 + tr.seed + along * 0.9).sin() * 0.07) as f64;
                let q = [nose[0] + dir[0] * along + side[0] * wave, nose[1] + dir[1] * along + side[1] * wave];
                let pos = to_bevy([q[0], q[1], ground(q).max(tr.end[2].min(me.body.z + 0.6)) + 0.15]);
                along += spacing;
                if near_camera(pos, cam_pos) {
                    continue;
                }
                let start_fade = (((along - spacing) / 1.2) as f32).clamp(0.0, 1.0);
                let alpha = (0.18 + 0.34 * u) * start_fade * smooth;
                let w = tr.width * (0.8 + 0.4 * u);
                let (entity, mat_h) = &pool.nodes[used];
                used += 1;
                placed += 1;
                puff_material(&mut materials, mat_h, tr.rgb, alpha, 0.25);
                if let Ok((mut tf, mut vis)) = vfx_q.get_mut(*entity) {
                    tf.translation = pos;
                    tf.rotation = cam_rot;
                    tf.scale = Vec3::new(w * 1.5, w, 1.0);
                    *vis = if alpha > 0.01 { Visibility::Visible } else { Visibility::Hidden };
                }
            }
        }
    }
    if blend > 0.02 {
        let smooth_blend = blend * blend * (3.0 - 2.0 * blend);
        let mut track_used = 0usize;
        for &(a, b, rgb, link_alpha, seed) in &cache.links {
            let len = a.distance(b);
            if len < 0.6 {
                continue;
            }
            let n = (len / 0.9).floor() as usize;
            for k in 1..=n {
                if track_used >= TRACK_PUFFS || used >= pool.nodes.len() {
                    break;
                }
                let u = k as f32 / (n + 1) as f32;
                let pos = a.lerp(b, u);
                if near_camera(pos, cam_pos) {
                    continue;
                }
                let pulse = 0.85 + 0.15 * ((now_real * 1.1 + seed + k as f64) .sin() as f32);
                let alpha = link_alpha * smooth_blend * pulse;
                let (entity, mat_h) = &pool.nodes[used];
                used += 1;
                track_used += 1;
                puff_material(&mut materials, mat_h, rgb, alpha, 0.2);
                if let Ok((mut tf, mut vis)) = vfx_q.get_mut(*entity) {
                    tf.translation = pos;
                    tf.rotation = flat;
                    tf.scale = Vec3::splat(0.22 * pulse);
                    *vis = if alpha > 0.01 { Visibility::Visible } else { Visibility::Hidden };
                }
            }
        }
        for pl in &cache.plumes {
            if near_camera(pl.pos, cam_pos) {
                continue;
            }
            for layer in 0..pl.layers {
                if used >= pool.nodes.len() {
                    break;
                }
                let phase = (now_real * 0.36 + pl.seed * 0.29 + layer as f64 / pl.layers as f64).rem_euclid(1.0) as f32;
                let env = (phase * std::f32::consts::PI).sin().max(0.0);
                let (world_pos, rotation, scale, alpha) = match pl.motion {
                    Motion::Wisp => {
                        let lift = phase * pl.height;
                        let sway_x = ((now_real * 0.9 + pl.seed + layer as f64 * 1.7).sin() as f32) * 0.10 * phase;
                        let sway_z = ((now_real * 0.75 + pl.seed * 1.3 + layer as f64 * 1.1).cos() as f32) * 0.10 * phase;
                        let w = pl.radius * (0.68 + 0.58 * phase);
                        (pl.pos + Vec3::new(sway_x, lift, sway_z), cam_rot, Vec3::new(w, w * (0.85 + 0.20 * phase), 1.0), pl.alpha * env)
                    }
                    Motion::Blot => {
                        let beat = (now_real * 0.7 + pl.seed + layer as f64 * 1.9).sin() as f32;
                        let w = pl.radius * (0.85 + 0.25 * beat) * (1.0 + 0.5 * layer as f32);
                        let off = Vec3::new(((pl.seed * 3.1 + layer as f64).sin() * 0.12) as f32, pl.height * 0.2 * layer as f32, ((pl.seed * 2.3 + layer as f64).cos() * 0.12) as f32);
                        (pl.pos + off, flat, Vec3::splat(w), pl.alpha * (0.7 + 0.3 * beat) / (1.0 + layer as f32))
                    }
                    Motion::Stream(toward) => {
                        let back = toward * (-(1.0 - phase) * 1.6);
                        let side = Vec3::new(-toward.z, 0.0, toward.x) * (((pl.seed + layer as f64 * 2.2).sin() as f32) * 0.25 * (1.0 - phase));
                        let lift = pl.height * (1.0 - phase) * 0.8 + 0.05;
                        let w = pl.radius * (0.55 + 0.6 * (1.0 - phase));
                        (pl.pos + back + side + Vec3::Y * lift, cam_rot, Vec3::new(w * 1.3, w, 1.0), pl.alpha * env)
                    }
                };
                if near_camera(world_pos, cam_pos) {
                    continue;
                }
                let alpha = alpha * smooth_blend;
                let (entity, mat_h) = &pool.nodes[used];
                used += 1;
                puff_material(&mut materials, mat_h, pl.rgb, alpha, 0.10);
                if let Ok((mut tf, mut vis)) = vfx_q.get_mut(*entity) {
                    tf.translation = world_pos;
                    tf.rotation = rotation;
                    tf.scale = scale;
                    *vis = if alpha > 0.01 { Visibility::Visible } else { Visibility::Hidden };
                }
            }
        }
    }

    let mut drawn = [0usize; 3];
    for fx in &play.fx {
        let slot = match fx.kind {
            super::FxKind::Spray => 0,
            super::FxKind::Burst => 1,
            super::FxKind::Soil => 2,
            _ => continue,
        };
        if drawn[slot] >= 2 {
            continue;
        }
        let u = ((now_real - fx.started) / fx.duration.max(1e-3)).clamp(0.0, 1.0) as f32;
        if u >= 1.0 {
            continue;
        }
        drawn[slot] += 1;
        let spray = slot == 0;
        let soil = slot == 2;
        let origin = to_bevy(fx.p);
        let half_angle = sim::kingdom::def().spray_half_angle_deg.to_radians() * 0.6;
        let size_k = (fx.max_radius / 3.0).clamp(0.28, 1.05);
        for k in 0..PUFFS {
            if used >= pool.nodes.len() {
                break;
            }
            let fk = k as f64;
            let lag = (k as f32) * 0.012;
            let uk = ((u - lag) / (1.0 - lag).max(0.1)).clamp(0.0, 1.0);
            let (offset, puff_s, alpha) = if spray {
                let age = (now_real - fx.started) as f32;
                let emit = SPRAY_EMIT_S * k as f32 / PUFFS as f32;
                let life = (age - emit).max(0.0);
                let fly = (life / SPRAY_TRAVEL_S).min(1.0);
                let reach = fx.max_radius * (0.82 + 0.18 * ((fk * 2.39).sin() as f32 * 0.5 + 0.5));
                let travel = reach * (1.0 - (1.0 - fly).powi(2));
                let jitter = ((fk * 1.618).fract() as f32 * 2.0 - 1.0) * half_angle as f32 * 0.55;
                let ang = fx.yaw + jitter as f64 * fly as f64;
                let drift = (life - SPRAY_TRAVEL_S).max(0.0);
                let rise = -0.04 * fly + 0.10 * drift + ((fk * 1.71).cos() as f32) * 0.03 * fly;
                let offset = Vec3::new((ang.cos() * travel as f64) as f32, rise, (-ang.sin() * travel as f64) as f32);
                let puff_s = 0.10 + 0.38 * fly + 0.26 * drift;
                let fade_at = fx.duration as f32 - emit;
                let fade = (1.0 - life / fade_at.max(0.2)).clamp(0.0, 1.0);
                let alpha = if age < emit { 0.0 } else { SPRAY_ALPHA * (life / 0.05).min(1.0) * fade.powf(1.3) };
                (offset, puff_s, alpha)
            } else if soil {
                let spread = ((fk * 2.399).rem_euclid(1.0) - 0.5) * SOIL_SPREAD_RAD;
                let ang = fx.yaw + std::f64::consts::PI + spread;
                let clod = k % 3 != 0;
                let reach = fx.max_radius * (0.35 + 0.65 * ((fk * 1.618).rem_euclid(1.0) as f32));
                let travel = reach * (1.0 - (1.0 - uk).powi(2));
                let arc = (std::f32::consts::PI * uk).sin();
                let rise = if clod { SOIL_LOFT_M * arc * (0.6 + 0.4 * ((fk * 0.73).sin() as f32).abs()) } else { 0.05 + 0.12 * uk };
                let offset = Vec3::new((ang.cos() * travel as f64) as f32, rise, (-ang.sin() * travel as f64) as f32);
                let puff_s = if clod { 0.045 + 0.035 * ((fk * 3.1).cos() as f32).abs() } else { 0.12 + 0.2 * uk.powf(0.6) };
                let alpha = if clod { 0.95 * (1.0 - uk).powf(0.4) } else { 0.55 * (uk / 0.1).min(1.0) * (1.0 - uk).powf(1.3) };
                (offset, puff_s, alpha)
            } else {
                let ang = (fk / PUFFS as f64) * std::f64::consts::TAU;
                let travel = fx.max_radius * (0.35 + ((k % 4) as f32 / 3.0) * 0.65) * (1.0 - (1.0 - uk).powf(2.2));
                let rise = (0.02 + 0.12 * uk) * size_k;
                let offset = Vec3::new((ang.cos() * travel as f64) as f32, rise, (-ang.sin() * travel as f64) as f32);
                let puff_s = (0.06 + 0.18 * uk.powf(0.65)) * size_k;
                let alpha = 0.3 * (uk / 0.08).min(1.0) * (1.0 - uk).powf(1.55);
                (offset, puff_s, alpha)
            };
            let pos = origin + offset;
            if if soil { pos.distance_squared(cam_pos) < SOIL_NEAR_CAMERA_M * SOIL_NEAR_CAMERA_M } else { near_camera(pos, cam_pos) } {
                continue;
            }
            let (entity, mat_h) = &pool.nodes[used];
            used += 1;
            if let Some(mut mat) = materials.get_mut(mat_h) {
                let c = Color::srgba_u8(fx.colour[0], fx.colour[1], fx.colour[2], (alpha * 255.0).clamp(0.0, 255.0) as u8);
                mat.alpha_mode = AlphaMode::Blend;
                mat.unlit = false;
                mat.perceptual_roughness = 1.0;
                mat.base_color = c;
                mat.emissive = LinearRgba::from(c) * if spray { SPRAY_GLOW } else if soil { SOIL_GLOW } else { 0.03 };
            }
            if let Ok((mut tf, mut vis)) = vfx_q.get_mut(*entity) {
                tf.translation = pos;
                tf.rotation = cam_rot;
                tf.scale = Vec3::new(puff_s * if spray { 1.6 } else { 1.0 }, puff_s, 1.0);
                *vis = if alpha > 0.01 { Visibility::Visible } else { Visibility::Hidden };
            }
        }
    }

    for (entity, _) in &pool.nodes[used..] {
        if let Ok((_, mut vis)) = vfx_q.get_mut(*entity) {
            *vis = Visibility::Hidden;
        }
    }
}
