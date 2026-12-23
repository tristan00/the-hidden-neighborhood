use super::*;
use bevy::ecs::system::SystemParam;

#[derive(Component)]
pub struct WildlifePreviewCam;

#[derive(Resource)]
pub struct WildlifePreview {
    pub species: String,
    pub model_key: String,
    pub root: Option<Entity>,
    pub joints: Vec<Entity>,
    pub model: Option<LoadedSkinnedModel>,
    pub clip: usize,
    pub pose: Vec<Transform>,
    pub table: Table,
    pub preview_image: Handle<Image>,
    pub cam_focus: Vec3,
    pub cam_pos: Vec3,
}


#[derive(SystemParam)]
pub struct WildlifePreviewAssets<'w> {
    lib: Option<ResMut<'w, ModelLibrary>>,
    images: Option<ResMut<'w, Assets<Image>>>,
    meshes: Option<ResMut<'w, Assets<Mesh>>>,
    materials: Option<ResMut<'w, Assets<WorldMat>>>,
    bindposes: Option<ResMut<'w, Assets<SkinnedMeshInverseBindposes>>>,
}

#[allow(clippy::too_many_arguments)]
pub fn sync_wildlife_preview(
    mut commands: Commands,
    time: Res<Time<Real>>,
    defs: Res<Defs>,
    menu: Res<MenuState>,
    handles: Option<Res<MenuUiHandles>>,
    preview: Option<ResMut<WildlifePreview>>,
    mut assets: WildlifePreviewAssets,
    mut cam_q: Query<(&mut Camera, &mut Transform), With<WildlifePreviewCam>>,
    mut transforms: Query<&mut Transform, Without<WildlifePreviewCam>>,
    mut nodes: Query<&mut Node>,
    mut img_nodes: Query<&mut ImageNode>,
) {
    let Some(mut preview) = preview else { return };
    let active = menu.screen == MenuScreen::Wildlife;
    for (mut cam, _) in &mut cam_q {
        if cam.is_active != active {
            cam.is_active = active;
        }
    }
    if !active {
        return;
    }
    let elapsed = time.elapsed_secs();
    let species = menu.selected_species().to_string();
    if preview.species != species {
        if let Some(old) = preview.root.take() {
            commands.entity(old).despawn();
        }
        preview.joints.clear();
        preview.model = None;
        preview.species = species.clone();
        preview.model_key = figure_model_key(&species);

        let loaded = if let (Some(lib), Some(images), Some(meshes), Some(materials), Some(bindposes)) = (
            assets.lib.as_deref_mut(),
            assets.images.as_deref_mut(),
            assets.meshes.as_deref_mut(),
            assets.materials.as_deref_mut(),
            assets.bindposes.as_deref_mut(),
        ) {
            let table = preview.table.clone_ref_table();
            let weather = defs
                .weather
                .get(&defs.weather.default)
                .unwrap_or(Weather { name: "clear".into(), cloud: 0.0, visibility: 1.0, wet: 0.0, snow: 0.0, wind: 0.0 });
            lib.get_or_load_skinned(
                &preview.model_key,
                &table,
                &defs,
                &weather,
                look::Place::default(),
                images,
                meshes,
                materials,
                bindposes,
            )
        } else {
            None
        };

        if let Some(model) = loaded {
            let size = (model.bounds_max - model.bounds_min).max(Vec3::splat(0.05));
            let center = (model.bounds_min + model.bounds_max) * 0.5;
            let max_dim = size.x.max(size.y).max(size.z).max(0.1);
            let norm_scale = 1.05 / max_dim;
            let y_lift = -model.bounds_min.y * norm_scale;
            let focus_y = (center.y - model.bounds_min.y) * norm_scale;
            preview.cam_focus = Vec3::new(0.0, focus_y * 0.92, 0.0);
            preview.cam_pos = Vec3::new(0.0, focus_y + 0.34, 1.55);
            for (_, mut ct) in &mut cam_q {
                *ct = Transform::from_translation(preview.cam_pos).looking_at(preview.cam_focus, Vec3::Y);
            }
            let clip = model.clip("idle").unwrap_or(0);
            preview.clip = clip;
            let mut pose = Vec::new();
            model.sample_pose(clip, elapsed, &mut pose);
            let root_xform = Transform::from_translation(Vec3::new(0.0, y_lift, 0.0))
                .with_rotation(Quat::from_rotation_y(-0.55 + elapsed * 0.45))
                .with_scale(Vec3::splat(norm_scale));
            let root = commands
                .spawn((root_xform, Visibility::default(), DespawnOnExit(AppState::Menu)))
                .id();
            let mut joints = Vec::with_capacity(model.joints.len());
            for (ji, j) in model.joints.iter().enumerate() {
                let tr = pose.get(ji).copied().unwrap_or(j.rest);
                joints.push(commands.spawn((tr, Visibility::default())).id());
            }
            for (ji, j) in model.joints.iter().enumerate() {
                let parent = j.parent.and_then(|pi| joints.get(pi).copied()).unwrap_or(root);
                commands.entity(joints[ji]).insert(ChildOf(parent));
            }
            for part in &model.parts {
                commands.spawn((
                    ChildOf(root),
                    Mesh3d(part.mesh.clone()),
                    MeshMaterial3d(part.mat.clone()),
                    SkinnedMesh {
                        inverse_bindposes: model.inverse_bindposes.clone(),
                        joints: joints.clone(),
                    },
                    Transform::IDENTITY,
                ));
            }
            preview.root = Some(root);
            preview.joints = joints;
            preview.pose = pose;
            preview.model = Some(model);
        }
    }

    if let (Some(root), Some(model)) = (preview.root, preview.model.clone()) {
        if let Ok(mut rt) = transforms.get_mut(root) {
            rt.rotation = Quat::from_rotation_y(-0.55 + elapsed * 0.45);
        }
        model.sample_pose(preview.clip, elapsed, &mut preview.pose);
        for (&je, &jt) in preview.joints.iter().zip(preview.pose.iter()) {
            if let Ok(mut tr) = transforms.get_mut(je) {
                *tr = jt;
            }
        }
    }

    if let Some(h) = handles {
        let has_3d = preview.root.is_some();
        set_disp(&mut nodes, h.stage_preview, if has_3d { Display::Flex } else { Display::None });
        set_disp(&mut nodes, h.stage_medallion, if has_3d { Display::None } else { Display::Flex });
        if has_3d {
            if let Ok(mut im) = img_nodes.get_mut(h.stage_preview) {
                if im.image != preview.preview_image {
                    im.image = preview.preview_image.clone();
                }
            }
        }
    }
}

trait TableRefExt {
    fn clone_ref_table(&self) -> Table;
}

impl TableRefExt for Table {
    fn clone_ref_table(&self) -> Table {
        let mut table = Table::default();
        table.handles = self.handles.clone();
        table.lit = self.lit.clone();
        table
    }
}

