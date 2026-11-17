//! The sandbox's two "read it all" views of what traversal knows:
//!
//! * the **reach view** (`G`): for the animal being played, the ground it can walk to (green) and cannot (red), the
//!   roofs it can get onto, the fence tops it can stand on and the tree canopies it can reach, drawn over the map;
//! * the **roster ledger** (`L`): one row per individual with the numbers that decide where they can go, sortable
//!   (`O` cycles the sort column).
//!
//! Both read the same `traverse::reach` flood the mapgen route tests use, so what the screen shows is what the rules say.

use bevy::asset::RenderAssetUsages;
use bevy::image::ImageSampler;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use sim::map::Vec2 as MapVec2;
use traverse::reach::{reachable_roofs, Grid, GroundReach, CELL_M};
use traverse::World3D;

use crate::drive::{Driver, Member};
use crate::geom::Geo;
use crate::ui::style::{panel, panel_border, text, INK, INK_DIM, PANEL_BG, SMALL_SIZE, TEXT_SIZE, WARN};

/// Height of the reach layer over the ground, metres: above kerbs, below a fence top.
const LAYER_Y: f32 = 0.16;
const REACHED: [u8; 4] = [40, 200, 255, 100];
const NOT_REACHED: [u8; 4] = [255, 40, 70, 120];

/// What one individual can get to from the start.
pub struct MemberReach {
    pub cols: usize,
    pub rows: usize,
    /// See `GroundReach::cells`.
    pub cells: Vec<Option<bool>>,
    /// One flag per building: its roof can be reached.
    pub roofs: Vec<bool>,
    pub ground_m2: f32,
}

impl MemberReach {
    pub fn roofs_reached(&self) -> usize {
        self.roofs.iter().filter(|&&r| r).count()
    }
}

/// The flood for every roster member from `from`. The one expensive step of either view; callers do it once.
pub fn compute(world: &World3D, roster: &[Member], from: MapVec2) -> Vec<MemberReach> {
    let grid = Grid::build(world);
    roster
        .iter()
        .map(|m| {
            let ground = GroundReach::flood(&grid, &m.traits, from);
            let roofs = reachable_roofs(world, &m.traits, &ground);
            let (cols, rows, cells) = ground.cells();
            MemberReach { cols, rows, cells, roofs, ground_m2: ground.count() as f32 * CELL_M * CELL_M }
        })
        .collect()
}

#[derive(Resource, Default)]
pub struct ReachState {
    pub on: bool,
    pub ledger: bool,
    pub sort: usize,
    pub data: Option<Vec<MemberReach>>,
    /// The roster index the reach layer was built for.
    built_for: Option<usize>,
    ledger_for: Option<(usize, usize)>,
}

impl ReachState {
    /// Flood now if it has not been done.
    fn ensure(&mut self, d: &Driver, from: MapVec2) {
        if self.data.is_none() {
            let t = std::time::Instant::now();
            self.data = Some(compute(&d.world, &d.roster, from));
            println!("sandbox: reach computed for {} individuals in {:.0} ms", d.roster.len(), t.elapsed().as_secs_f64() * 1000.0);
        }
    }
}

/// Where the flood starts: the spot the animal started the run on.
#[derive(Resource, Clone, Copy)]
pub struct ReachFrom(pub MapVec2);

#[derive(Component)]
struct ReachLayer;

#[derive(Component)]
struct LedgerRoot;

pub struct ReachViewPlugin;

impl Plugin for ReachViewPlugin {
    fn build(&self, app: &mut App) {
        let on = app.world().resource::<crate::Settings>().reach;
        app.insert_resource(ReachState { on, ..default() })
            .add_systems(Update, (reach_keys, update_layer, update_ledger).chain().after(crate::sandbox::drive_player));
    }
}

fn reach_keys(keys: Res<ButtonInput<KeyCode>>, mut state: ResMut<ReachState>) {
    if keys.just_pressed(KeyCode::KeyG) {
        state.on = !state.on;
    }
    if keys.just_pressed(KeyCode::KeyL) {
        state.ledger = !state.ledger;
    }
    if state.ledger && keys.just_pressed(KeyCode::KeyO) {
        state.sort = (state.sort + 1) % COLUMNS.len();
    }
}

fn reach_image(r: &MemberReach) -> Image {
    let mut px = vec![0u8; r.cols * r.rows * 4];
    for cy in 0..r.rows {
        // Row 0 of a picture is the north edge; cell row 0 is the south edge.
        let row = r.rows - 1 - cy;
        for cx in 0..r.cols {
            let c = match r.cells[cy * r.cols + cx] {
                Some(true) => REACHED,
                Some(false) => NOT_REACHED,
                None => continue,
            };
            px[(row * r.cols + cx) * 4..][..4].copy_from_slice(&c);
        }
    }
    let mut img = Image::new(
        Extent3d { width: r.cols as u32, height: r.rows as u32, depth_or_array_layers: 1 },
        TextureDimension::D2,
        px,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    img.sampler = ImageSampler::nearest();
    img
}

/// Flat plates over the roofs, fence tops and canopies: green when this body can get on them, red when not.
fn plates(world: &World3D, m: &Member, r: &MemberReach) -> Geo {
    use traverse::{judge, Grip, LinkKind};
    let (ok, no) = (Color::srgba(0.15, 0.8, 1.0, 0.7), Color::srgba(1.0, 0.2, 0.3, 0.65));
    let mut g = Geo::default();
    let map = world.map();
    for (bi, b) in map.buildings.iter().enumerate() {
        g.colour(if r.roofs[bi] { ok } else { no });
        // Over the highest point of the roof: its ridge, if it has one.
        let top = sim::map::pitched_roof(b).map_or(b.height, |r| r.ridge.max(b.height));
        g.polygon(&b.footprint, top + 0.08);
    }
    for f in &map.fences {
        g.colour(if world.top_ok(&m.traits, f) { ok } else { no });
        g.strip(&f.points, 0.16, f.height + 0.05);
    }
    let trunk = judge(&m.traits, &LinkKind::Climb { grip: Grip::Trunk }).allowed();
    for t in world.trees() {
        g.colour(if trunk { ok } else { no });
        let ring: Vec<MapVec2> = (0..24)
            .map(|i| {
                let a = i as f32 * std::f32::consts::TAU / 24.0;
                MapVec2::new(t.pos.x + a.cos() * t.crown_radius_m, t.pos.y + a.sin() * t.crown_radius_m)
            })
            .collect();
        g.polygon(&ring, t.canopy_z() + 0.05);
    }
    g
}

#[allow(clippy::too_many_arguments)]
fn update_layer(
    mut commands: Commands,
    mut state: ResMut<ReachState>,
    driver: Res<Driver>,
    from: Res<ReachFrom>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    layer: Query<Entity, With<ReachLayer>>,
) {
    let want = state.on.then_some(driver.who);
    if state.built_for == want {
        return;
    }
    for e in &layer {
        commands.entity(e).despawn();
    }
    state.built_for = want;
    let Some(who) = want else { return };
    state.ensure(&driver, from.0);
    let r = &state.data.as_ref().expect("computed")[who];
    let (w, h) = (r.cols as f32 * CELL_M, r.rows as f32 * CELL_M);
    let tex = images.add(reach_image(r));
    let ground = mats.add(StandardMaterial {
        base_color_texture: Some(tex),
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        cull_mode: None,
        double_sided: true,
        fog_enabled: false,
        ..default()
    });
    commands.spawn((
        ReachLayer,
        Mesh3d(meshes.add(Rectangle::new(w, h))),
        MeshMaterial3d(ground),
        Transform::from_xyz(w / 2.0, LAYER_Y, -h / 2.0).with_rotation(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2)),
    ));
    let flat = mats.add(StandardMaterial {
        base_color: Color::WHITE,
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        cull_mode: None,
        double_sided: true,
        fog_enabled: false,
        ..default()
    });
    commands.spawn((ReachLayer, Mesh3d(meshes.add(plates(&driver.world, &driver.roster[who], r).into_mesh())), MeshMaterial3d(flat)));
}

/// The ledger's columns: header, and the value of a row for that column.
const COLUMNS: [&str; 10] =
    ["name", "species", "mass kg", "squeeze cm", "take-off m/s", "run m/s", "gap reach m", "hop-up m", "ground m2", "roofs"];

pub struct Row {
    pub who: usize,
    pub name: String,
    pub species: String,
    pub values: [f32; 7],
    pub roofs: Option<usize>,
}

/// One row per roster member: mass, squeeze, take-off, run, level-gap reach (with run-up), hop-up, ground area
/// reached, roofs reached.
pub fn rows(roster: &[Member], reach: Option<&[MemberReach]>) -> Vec<Row> {
    roster
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let t = &m.traits;
            Row {
                who: i,
                name: m.who.name.clone(),
                species: m.who.species.replace('_', " "),
                values: [
                    t.mass_kg,
                    t.squeeze_cm,
                    t.take_off_ms,
                    t.run_ms,
                    traverse::judge::best_jump(t, 0.0, true).1,
                    t.hop_up_m(),
                    reach.map_or(f32::NAN, |r| r[i].ground_m2),
                ],
                roofs: reach.map(|r| r[i].roofs_reached()),
            }
        })
        .collect()
}

/// Sort rows by column `col` (0 name, 1 species, then numbers, biggest first).
pub fn sort_rows(rows: &mut [Row], col: usize) {
    match col {
        0 => rows.sort_by(|a, b| a.name.cmp(&b.name)),
        1 => rows.sort_by(|a, b| a.species.cmp(&b.species).then(a.name.cmp(&b.name))),
        2..=8 => rows.sort_by(|a, b| b.values[col - 2].total_cmp(&a.values[col - 2]).then(a.name.cmp(&b.name))),
        _ => rows.sort_by(|a, b| b.roofs.cmp(&a.roofs).then(a.name.cmp(&b.name))),
    }
}

fn cell_text(r: &Row, col: usize) -> String {
    match col {
        0 => r.name.clone(),
        1 => r.species.clone(),
        2 | 3 | 5 => format!("{:.1}", r.values[col - 2]),
        4 | 6 | 7 => format!("{:.2}", r.values[col - 2]),
        8 => if r.values[6].is_nan() { "-".into() } else { format!("{:.0}", r.values[6]) },
        _ => r.roofs.map_or("-".into(), |n| n.to_string()),
    }
}

fn update_ledger(
    mut commands: Commands,
    mut state: ResMut<ReachState>,
    driver: Res<Driver>,
    from: Res<ReachFrom>,
    old: Query<Entity, With<LedgerRoot>>,
) {
    let want = state.ledger.then_some((driver.who, state.sort));
    let had_data = state.data.is_some();
    if state.ledger_for == want && (had_data || want.is_none()) {
        return;
    }
    for e in &old {
        commands.entity(e).despawn();
    }
    state.ledger_for = want;
    let Some((who, sort)) = want else { return };
    state.ensure(&driver, from.0);
    let mut rs = rows(&driver.roster, state.data.as_deref());
    sort_rows(&mut rs, sort);
    let mut root = panel();
    root.bottom = Val::Px(8.0);
    root.right = Val::Px(8.0);
    commands
        .spawn((LedgerRoot, root, BackgroundColor(PANEL_BG), panel_border()))
        .with_children(|p| {
            p.spawn((Text::new(format!("Roster ledger   sorted by {}   (O sorts, L closes)", COLUMNS[sort])), text(SMALL_SIZE, INK_DIM)));
            p.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(16.0), ..default() }).with_children(|row| {
                for (c, title) in COLUMNS.iter().enumerate() {
                    row.spawn(Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(2.0), ..default() }).with_children(|col| {
                        let head = if c == sort { format!("{title} v") } else { (*title).to_string() };
                        col.spawn((Text::new(head), text(SMALL_SIZE, if c == sort { WARN } else { INK_DIM })));
                        for r in &rs {
                            col.spawn((Text::new(cell_text(r, c)), text(TEXT_SIZE - 2.0, if r.who == who { WARN } else { INK })));
                        }
                    });
                }
            });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn members() -> Vec<Member> {
        let (map, course) = traverse::course::course_map();
        let d = Driver::new(&map, crate::drive::Script::start(&course), Some("Pip"), "raccoon").unwrap();
        d.roster
    }

    #[test]
    fn ledger_rows_carry_the_design_numbers_and_sort() {
        let m = members();
        let mut rs = rows(&m, None);
        assert_eq!(rs.len(), 5);
        sort_rows(&mut rs, 3); // squeeze cm, biggest first
        assert_eq!(rs[0].name, "Ember");
        assert_eq!(rs[4].name, "Tuck");
        sort_rows(&mut rs, 0);
        assert_eq!(rs.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["Biscuit", "Ember", "Moss", "Pip", "Tuck"]);
        let biscuit = &rs[0];
        assert!((biscuit.values[1] - 13.3).abs() < 0.1, "squeeze {}", biscuit.values[1]);
        assert!(biscuit.values[4] < 1.6, "a fat raccoon reaches {} m", biscuit.values[4]);
    }

    #[test]
    fn reach_differs_by_body_on_the_course() {
        let (map, course) = traverse::course::course_map();
        let d = Driver::new(&map, crate::drive::Script::start(&course), Some("Pip"), "raccoon").unwrap();
        let r = compute(&d.world, &d.roster, crate::drive::Script::start(&course));
        let (pip, biscuit) = (&r[1], &r[0]);
        assert!(pip.ground_m2 > 0.0 && biscuit.ground_m2 > 0.0);
        // Pip reaches both garages (pipe and tree); the fat raccoon only what the tree and a cast roof give it.
        assert_eq!(pip.roofs.len(), 2);
        assert!(pip.roofs_reached() >= biscuit.roofs_reached());
        let img = reach_image(pip);
        assert_eq!(img.width() as usize, pip.cols);
    }
}
