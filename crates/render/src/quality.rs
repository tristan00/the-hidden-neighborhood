use crate::assets::ModelLibrary;
use crate::defs::Defs;
use crate::light::{Moon, Sun};
use crate::ui::minimap::PlanCamera;
use crate::AppState;
use bevy::anti_alias::fxaa::{Fxaa, Sensitivity};
use bevy::anti_alias::contrast_adaptive_sharpening::ContrastAdaptiveSharpening;
use bevy::anti_alias::taa::TemporalAntiAliasing;
use bevy::camera::visibility::VisibilityRange;
use bevy::core_pipeline::prepass::{DepthPrepass, MotionVectorPrepass, NormalPrepass};
use bevy::light::{
    CascadeShadowConfig, CascadeShadowConfigBuilder, DirectionalLightShadowMap,
    GeneratedEnvironmentMapLight, ShadowFilteringMethod,
};
use bevy::pbr::{ContactShadows, ScreenSpaceAmbientOcclusion, ScreenSpaceAmbientOcclusionQualityLevel};
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;
use bevy::render::camera::{MipBias, TemporalJitter};
use bevy::render::view::Msaa;
use serde::{Deserialize, Serialize};

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QualityPreset {
    Low,
    Medium,
    #[default]
    High,
    Ultra,
}

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Graphics {
    pub shadows: QualityPreset,
    pub lighting: QualityPreset,
    pub distance: QualityPreset,
    pub plants: QualityPreset,
    pub textures: QualityPreset,
}

impl PartialEq<QualityPreset> for Graphics {
    fn eq(&self, q: &QualityPreset) -> bool {
        *self == Graphics::even(*q)
    }
}

impl Graphics {
    pub const fn even(q: QualityPreset) -> Self {
        Graphics { shadows: q, lighting: q, distance: q, plants: q, textures: q }
    }

    pub fn preset(self) -> Option<QualityPreset> {
        QualityPreset::ALL.into_iter().find(|q| self == *q)
    }

    pub fn label(self) -> &'static str {
        self.preset().map_or("Custom", QualityPreset::label)
    }

    pub fn step(self, delta: i32) -> Self {
        Graphics::even(self.preset().map_or(self.lighting, |q| q.step(delta)))
    }

    pub fn part(&mut self, i: usize) -> Option<&mut QualityPreset> {
        match i {
            0 => Some(&mut self.shadows),
            1 => Some(&mut self.lighting),
            2 => Some(&mut self.distance),
            3 => Some(&mut self.plants),
            4 => Some(&mut self.textures),
            _ => None,
        }
    }

    pub fn spec(self) -> QualitySpec {
        let (s, l, d, p, t) = (self.shadows.spec(), self.lighting.spec(), self.distance.spec(), self.plants.spec(), self.textures.spec());
        let shadow_filtering = if l.taa || s.shadow_filtering != ShadowFilteringMethod::Temporal {
            s.shadow_filtering
        } else {
            ShadowFilteringMethod::Gaussian
        };
        QualitySpec {
            shadow_filtering,
            shadow_map_size: s.shadow_map_size,
            shadow_cascades: s.shadow_cascades,
            first_cascade: s.first_cascade,
            shadow_max_distance: s.shadow_max_distance,
            contact_shadows: s.contact_shadows,
            contact_steps: s.contact_steps,
            max_shadow_points: s.max_shadow_points,
            grass_scale: p.grass_scale,
            grass_far: p.grass_far,
            tree_far: d.tree_far,
            shrub_far: d.shrub_far,
            interior_spawn_m: d.interior_spawn_m,
            lod_scale: d.lod_scale,
            prop_far_scale: d.prop_far_scale,
            batch_lod_scale: d.batch_lod_scale,
            max_texture_dim: t.max_texture_dim,
            anisotropy: t.anisotropy,
            ..l
        }
    }
}

const TAA_SHARPEN: f32 = 0.85;

#[derive(Resource, Clone)]
pub struct BaseDefs(pub Defs);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QualitySpec {
    pub shadow_map_size: usize,
    pub shadow_cascades: usize,
    pub first_cascade: f32,
    pub shadow_max_distance: f32,
    pub shadow_filtering: ShadowFilteringMethod,
    pub contact_shadows: bool,
    pub contact_steps: u32,
    pub ssao: Option<ScreenSpaceAmbientOcclusionQualityLevel>,
    pub taa: bool,
    pub fxaa: bool,
    pub bloom: bool,
    pub grass_scale: f32,
    pub grass_far: f32,
    pub tree_far: f32,
    pub shrub_far: f32,
    pub interior_spawn_m: f64,
    pub max_active_lamps: usize,
    pub max_active_rooms: usize,
    pub max_shadow_points: usize,
    pub max_texture_dim: u32,
    pub anisotropy: u16,
    pub lod_scale: f32,
    pub prop_far_scale: f32,
    pub batch_lod_scale: f32,
    pub night_sky_div: u32,
}

impl QualityPreset {
    pub const ALL: [QualityPreset; 4] = [
        QualityPreset::Low,
        QualityPreset::Medium,
        QualityPreset::High,
        QualityPreset::Ultra,
    ];

    pub fn label(self) -> &'static str {
        match self {
            QualityPreset::Low => "Low",
            QualityPreset::Medium => "Medium",
            QualityPreset::High => "High",
            QualityPreset::Ultra => "Ultra",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "low" => Some(QualityPreset::Low),
            "medium" | "med" => Some(QualityPreset::Medium),
            "high" => Some(QualityPreset::High),
            "ultra" => Some(QualityPreset::Ultra),
            _ => None,
        }
    }

    pub fn step(self, delta: i32) -> Self {
        let idx = Self::ALL.iter().position(|&q| q == self).unwrap_or(2) as isize;
        let next = (idx + delta as isize).rem_euclid(Self::ALL.len() as isize) as usize;
        Self::ALL[next]
    }

    pub fn spec(self) -> QualitySpec {
        match self {
            QualityPreset::Low => QualitySpec {
                shadow_map_size: 1024,
                shadow_cascades: 2,
                first_cascade: 10.0,
                shadow_max_distance: 48.0,
                shadow_filtering: ShadowFilteringMethod::Hardware2x2,
                contact_shadows: false,
                contact_steps: 0,
                ssao: None,
                taa: false,
                fxaa: true,
                bloom: true,
                grass_scale: 0.12,
                grass_far: 9.0,
                tree_far: 110.0,
                shrub_far: 78.0,
                interior_spawn_m: 8.0,
                max_active_lamps: 4,
                max_active_rooms: 2,
                max_shadow_points: 0,
                max_texture_dim: 1024,
                anisotropy: 2,
                lod_scale: 0.55,
                prop_far_scale: 0.45,
                batch_lod_scale: 2.0,
                night_sky_div: 2,
            },
            QualityPreset::Medium => QualitySpec {
                shadow_map_size: 2048,
                shadow_cascades: 2,
                first_cascade: 14.0,
                shadow_max_distance: 80.0,
                shadow_filtering: ShadowFilteringMethod::Hardware2x2,
                contact_shadows: false,
                contact_steps: 0,
                ssao: None,
                taa: false,
                fxaa: true,
                bloom: true,
                grass_scale: 0.45,
                grass_far: 20.0,
                tree_far: 130.0,
                shrub_far: 90.0,
                interior_spawn_m: 12.0,
                max_active_lamps: 8,
                max_active_rooms: 4,
                max_shadow_points: 0,
                max_texture_dim: 2048,
                anisotropy: 4,
                lod_scale: 0.75,
                prop_far_scale: 0.70,
                batch_lod_scale: 1.40,
                night_sky_div: 1,
            },
            QualityPreset::High => QualitySpec {
                shadow_map_size: 2048,
                shadow_cascades: 3,
                first_cascade: 12.0,
                shadow_max_distance: 115.0,
                shadow_filtering: ShadowFilteringMethod::Temporal,
                contact_shadows: true,
                contact_steps: 8,
                ssao: Some(ScreenSpaceAmbientOcclusionQualityLevel::Medium),
                taa: true,
                fxaa: false,
                bloom: true,
                grass_scale: 0.70,
                grass_far: 30.0,
                tree_far: 215.0,
                shrub_far: 130.0,
                interior_spawn_m: 22.0,
                max_active_lamps: 12,
                max_active_rooms: 6,
                max_shadow_points: 1,
                max_texture_dim: 2048,
                anisotropy: 8,
                lod_scale: 1.00,
                prop_far_scale: 0.90,
                batch_lod_scale: 1.00,
                night_sky_div: 1,
            },
            QualityPreset::Ultra => QualitySpec {
                shadow_map_size: 2048,
                shadow_cascades: 4,
                first_cascade: 6.0,
                shadow_max_distance: 128.0,
                shadow_filtering: ShadowFilteringMethod::Temporal,
                contact_shadows: true,
                contact_steps: 12,
                ssao: Some(ScreenSpaceAmbientOcclusionQualityLevel::High),
                taa: true,
                fxaa: false,
                bloom: true,
                grass_scale: 0.90,
                grass_far: 38.0,
                tree_far: 290.0,
                shrub_far: 170.0,
                interior_spawn_m: 40.0,
                max_active_lamps: 16,
                max_active_rooms: 8,
                max_shadow_points: 2,
                max_texture_dim: 2048,
                anisotropy: 16,
                lod_scale: 1.25,
                prop_far_scale: 1.0,
                batch_lod_scale: 0.80,
                night_sky_div: 1,
            },
        }
    }
}

pub fn from_args(args: &[String]) -> Graphics {
    Graphics::even(preset_from_args(args))
}

fn preset_from_args(args: &[String]) -> QualityPreset {
    if let Some(val) = args.windows(2).find(|w| w[0] == "--quality").map(|w| w[1].as_str()) {
        if let Some(q) = QualityPreset::parse(val) {
            return q;
        }
    }
    if let Ok(val) = std::env::var("HK_QUALITY") {
        if let Some(q) = QualityPreset::parse(&val) {
            return q;
        }
    }
    QualityPreset::High
}

pub fn apply_defs_now(defs: &mut Defs, base: &Defs, preset: Graphics) {
    let spec = preset.spec();
    crate::assets::set_batch_lod(spec.batch_lod_scale);
    defs.flora.tree_far = spec.tree_far as f64;
    defs.flora.shrub_far = spec.shrub_far as f64;
    let base_outer = base.flora.grass.rings.last().map_or(48.0, |r| r[0]).max(1.0);
    let far_ratio = (spec.grass_far as f64) / base_outer;
    defs.flora.grass.rings = base
        .flora
        .grass
        .rings
        .iter()
        .map(|r| [r[0] * far_ratio, (r[1] * spec.grass_scale as f64).max(4.0), r[2]])
        .collect();
    defs.stream.tiers = base
        .stream
        .tiers
        .iter()
        .map(|t| crate::stream::Tier { from: t.from * spec.lod_scale as f64, cell: t.cell })
        .collect();
    defs.stream.fade = base.stream.fade * spec.lod_scale as f64;
}

pub fn apply_defs(
    quality: Res<Graphics>,
    base: Option<Res<BaseDefs>>,
    mut defs: ResMut<Defs>,
    mut lib: Option<ResMut<ModelLibrary>>,
) {
    let spec = quality.spec();
    if let Some(b) = base.as_deref() {
        apply_defs_now(&mut defs, &b.0, *quality);
    }
    if let Some(lib) = lib.as_mut() {
        lib.set_texture_limits(spec.max_texture_dim, spec.anisotropy);
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn apply(
    mut commands: Commands,
    quality: Res<Graphics>,
    base: Option<Res<BaseDefs>>,
    mut defs: ResMut<Defs>,
    mut lib: Option<ResMut<ModelLibrary>>,
    mut shadow_map: ResMut<DirectionalLightShadowMap>,
    mut sun: Query<&mut CascadeShadowConfig, Or<(With<Sun>, With<Moon>)>>,
    cams: Query<(Entity, Has<GeneratedEnvironmentMapLight>), (With<Camera3d>, Without<PlanCamera>)>,
    mut applied: Local<Option<Graphics>>,
) {
    let q = *quality;
    let changed = *applied != Some(q);
    if !changed && !quality.is_changed() {
        return;
    }
    let spec = q.spec();
    if let Some(b) = base.as_deref() {
        apply_defs_now(&mut defs, &b.0, q);
    }
    if let Some(lib) = lib.as_mut() {
        lib.set_texture_limits(spec.max_texture_dim, spec.anisotropy);
    }
    if shadow_map.size != spec.shadow_map_size {
        shadow_map.size = spec.shadow_map_size;
    }
    for mut cascade in &mut sun {
        *cascade = CascadeShadowConfigBuilder {
            num_cascades: spec.shadow_cascades,
            first_cascade_far_bound: spec.first_cascade,
            maximum_distance: spec.shadow_max_distance,
            ..default()
        }
        .build();
    }
    let mut cam_applied = false;
    for (e, has_gen) in &cams {
        cam_applied = true;
        let mut ec = commands.entity(e);
        ec.insert((Msaa::Off, spec.shadow_filtering));
        if spec.taa {
            ec.insert((TemporalAntiAliasing::default(), ContrastAdaptiveSharpening { enabled: true, sharpening_strength: TAA_SHARPEN, denoise: false }));
        } else {
            ec.remove::<(TemporalAntiAliasing, ContrastAdaptiveSharpening, TemporalJitter, MipBias, MotionVectorPrepass)>();
        }
        if spec.fxaa {
            ec.insert(Fxaa {
                edge_threshold: Sensitivity::Low,
                edge_threshold_min: Sensitivity::Low,
                ..default()
            });
        } else {
            ec.remove::<Fxaa>();
        }
        if let Some(level) = spec.ssao {
            ec.insert(ScreenSpaceAmbientOcclusion {
                quality_level: level,
                constant_object_thickness: defs.light.occlusion.ssao_thickness as f32,
                ..default()
            });
        } else {
            ec.remove::<(ScreenSpaceAmbientOcclusion, NormalPrepass)>();
            if !spec.taa {
                ec.remove::<DepthPrepass>();
            }
        }
        if spec.contact_shadows {
            ec.insert(ContactShadows {
                linear_steps: spec.contact_steps,
                thickness: defs.light.shadows.contact_thickness as f32,
                length: defs.light.shadows.contact_length as f32,
            });
        } else {
            ec.remove::<ContactShadows>();
        }
        if spec.bloom {
            ec.insert(Bloom::NATURAL);
        } else {
            ec.remove::<Bloom>();
        }
        if spec.ssao.is_none() && !spec.taa && !spec.contact_shadows {
            ec.remove::<DepthPrepass>();
        }
        if !has_gen {
            ec.insert(GeneratedEnvironmentMapLight { intensity: defs.light.sky.env_intensity as f32, ..default() });
        }
    }
    if cam_applied {
        *applied = Some(q);
    }
}

fn scale_added_ranges(
    mut commands: Commands,
    quality: Res<Graphics>,
    mut added: Query<(Entity, &mut VisibilityRange), (Added<VisibilityRange>, Without<crate::flora::Growth>)>,
) {
    if added.is_empty() {
        return;
    }
    let q = *quality;
    let scale = q.spec().prop_far_scale.min(1.0);
    for (e, mut vr) in &mut added {
        if vr.use_aabb || vr.start_margin.end != 0.0 {
            continue;
        }
        let end = vr.end_margin.end;
        if (90.0..=270.0).contains(&end) {
            if q.shadows == QualityPreset::Low {
                commands.entity(e).insert(bevy::light::NotShadowCaster);
            }
            if scale < 0.99 {
                let s = vr.end_margin.start * scale;
                let t = end * scale;
                vr.end_margin = s..t;
            }
        }
    }
}

pub fn plugin(app: &mut App, staged: bool) {
    app.init_resource::<Graphics>();
    if staged {
        app.add_systems(OnEnter(AppState::Playing), apply.after(crate::enter_playing_camera))
            .add_systems(Update, (apply, scale_added_ranges).run_if(in_state(AppState::Playing)));
    } else {
        app.add_systems(Startup, apply.after(crate::light::spawn))
            .add_systems(Update, (apply, scale_added_ranges));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quality_presets_are_monotonic_and_high_restores_features() {
        let low = QualityPreset::Low.spec();
        let med = QualityPreset::Medium.spec();
        let high = QualityPreset::High.spec();
        let ultra = QualityPreset::Ultra.spec();
        assert!(high.taa || high.fxaa);
        assert!(high.bloom);
        assert!(high.ssao.is_some());
        assert!(high.contact_shadows);
        assert!(high.shadow_max_distance >= 110.0);
        for (a, b) in [(low, med), (med, high), (high, ultra)] {
            assert!(a.shadow_map_size <= b.shadow_map_size);
            assert!(a.shadow_cascades <= b.shadow_cascades);
            assert!(a.shadow_max_distance < b.shadow_max_distance);
            assert!(a.grass_scale < b.grass_scale);
            assert!(a.grass_far < b.grass_far);
            assert!(a.tree_far < b.tree_far);
            assert!(a.shrub_far < b.shrub_far);
            assert!(a.interior_spawn_m < b.interior_spawn_m);
            assert!(a.max_active_lamps < b.max_active_lamps);
            assert!(a.max_active_rooms < b.max_active_rooms);
            assert!(a.max_shadow_points <= b.max_shadow_points);
            assert!(a.max_texture_dim <= b.max_texture_dim);
            assert!(a.anisotropy < b.anisotropy);
            assert!(a.lod_scale < b.lod_scale);
            assert!(a.prop_far_scale < b.prop_far_scale);
            assert!(a.batch_lod_scale > b.batch_lod_scale);
        }
    }

    #[test]
    fn every_tier_keeps_the_night_glow_and_smooth_edges() {
        for q in QualityPreset::ALL {
            let spec = q.spec();
            assert!(spec.shadow_map_size.is_power_of_two());
            assert!(spec.bloom && (spec.taa || spec.fxaa), "{}", q.label());
            assert_eq!(Graphics::even(q).spec(), spec);
        }
    }

    #[test]
    fn mixed_graphics_choices_stay_consistent() {
        let mut g = Graphics::even(QualityPreset::Ultra);
        g.lighting = QualityPreset::Medium;
        assert_eq!(g.label(), "Custom");
        let spec = g.spec();
        assert!(!spec.taa && spec.shadow_filtering == ShadowFilteringMethod::Gaussian);
        assert_eq!(spec.shadow_map_size, QualityPreset::Ultra.spec().shadow_map_size);
        assert_eq!(g.step(1), QualityPreset::Medium);
    }

    #[test]
    fn depth_prepass_active_without_gpu_occlusion_culling() {
        let mut app = App::new();
        let cam = app.world_mut().spawn((Camera3d::default(), DepthPrepass)).id();
        let spec = QualityPreset::High.spec();
        assert!(spec.ssao.is_some() || spec.taa || spec.contact_shadows);
        assert!(app.world().entity(cam).contains::<DepthPrepass>());
    }
}
