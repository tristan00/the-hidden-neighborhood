use super::SurfaceUniform;
use crate::light::weather::Weather;
use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use serde::Deserialize;

#[derive(Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Look {
    #[default]
    Plain,
    Rooms,
    Water,
    ClearWater,
    Foliage,
    Unlit,
}

impl Look {
    pub fn code(self) -> f32 {
        f32::from(self as u8)
    }
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct RoomsDef {
    pub room: [f32; 3],
    pub daylight_factor: f32,
    pub floor_shade: f32,
    pub ceiling_shade: f32,
    pub side_shade: f32,
    pub lamp_lux: f32,
    pub lit_radius: f32,
    pub night_share: f32,
    pub night_tint: [u8; 3],
    pub lamp: [f32; 2],
    pub transmittance: f32,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct WaterDef {
    pub slope: [f32; 2],
    pub waves: [[f32; 2]; 3],
    pub gravity: f32,
    pub clear_body: f32,
    pub ripple_cell: f32,
    pub ripple_rate: f32,
    pub ripple_slope: f32,
    pub ripple_width: f32,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct FoliageDef {
    pub diffuse_transmission: f32,
    pub sway: f32,
    pub gust_s: f32,
    pub shiver: [f32; 2],
    pub fade_near: f32,
    pub fade_edge: f32,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct WearDef {
    pub streak: [f32; 3],
    pub damp: [f32; 3],
    pub grime: [f32; 2],
    pub grime_colour: [u8; 3],
    pub chalk: f32,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct LookDef {
    pub rooms: RoomsDef,
    pub water: WaterDef,
    pub foliage: FoliageDef,
    pub wear: WearDef,
    pub anti_tile_m: f32,
    pub macro_m: f32,
    pub macro_tone: f32,
    pub macro_rough: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Place {
    pub daylight_lux: f64,
    pub frost: f64,
    pub switch_lux: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct RowLook {
    pub look: Look,
    pub textured: bool,
    pub triplanar: bool,
    pub puddles: bool,
}

pub fn uniform(u: &mut SurfaceUniform, row: RowLook, d: &LookDef, w: &Weather, place: Place) {
    let (r, wa, f, we) = (&d.rooms, &d.water, &d.foliage, &d.wear);
    let flag = |b: bool| if b { 1.0 } else { 0.0 };
    u.look = Vec4::new(row.look.code(), flag(row.look == Look::Foliage), flag(row.textured), flag(row.triplanar));
    u.tex = Vec4::new(d.anti_tile_m, d.macro_m, d.macro_tone, d.macro_rough);
    u.rooms = Vec4::new(r.room[0], r.room[1], r.room[2], r.daylight_factor);
    u.rooms_light = Vec4::new(r.floor_shade, r.ceiling_shade, r.lamp_lux, r.lit_radius);
    u.lamp = Vec4::new(r.lamp[0], r.lamp[1], r.transmittance, r.night_share);
    let nt = LinearRgba::from(Color::srgb_u8(r.night_tint[0], r.night_tint[1], r.night_tint[2]));
    u.bounce = Vec4::new(u.bounce.x, nt.red, nt.green, nt.blue);
    let mss = wa.slope[0] + wa.slope[1] * w.wind as f32;
    u.water = Vec4::new(mss.sqrt(), wa.gravity, wa.clear_body, flag(row.puddles));
    for (k, wave) in wa.waves.iter().enumerate() {
        u.waves[k] = Vec4::new(wave[0], wave[1].to_radians(), 0.0, 0.0);
    }
    u.ripples = Vec4::new(wa.ripple_cell, wa.ripple_rate, wa.ripple_slope, wa.ripple_width);
    u.wind = Vec4::new(w.wind as f32, f.sway, f.gust_s, 0.0);
    u.shiver = Vec4::new(f.shiver[0], f.shiver[1], f.fade_near, f.fade_edge);
    let g = LinearRgba::from(Color::srgb_u8(we.grime_colour[0], we.grime_colour[1], we.grime_colour[2]));
    u.wear = Vec4::new(we.streak[0], we.streak[1], we.streak[2], r.side_shade);
    u.damp = Vec4::new(we.damp[0], we.damp[1], we.damp[2], we.chalk);
    u.grime = Vec4::new(g.red, g.green, g.blue, we.grime[1]);
    u.place = Vec4::new(place.daylight_lux as f32, place.frost as f32, we.grime[0], place.switch_lux as f32);
}

pub fn lit_image(points: &[Vec3]) -> Image {
    let n = points.len().max(1);
    let mut data: Vec<u8> = Vec::with_capacity(n * std::mem::size_of::<[f32; 4]>());
    for k in 0..n {
        let v = points.get(k).map_or([0.0f32; 4], |p| [p.x, p.y, p.z, 1.0]);
        for c in v {
            data.extend_from_slice(&c.to_le_bytes());
        }
    }
    Image::new(Extent3d { width: n as u32, height: 1, depth_or_array_layers: 1 }, TextureDimension::D2, data, TextureFormat::Rgba32Float, RenderAssetUsages::RENDER_WORLD)
}
