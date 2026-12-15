//! What the world shader does to a surface beyond the engine's standard material
//! (defs/render/materials.toml `look` on a row, values in [look.*]): rooms seen through a pane,
//! swell and ripples on water, light through leaves and their sway in the wind, weathering of
//! walls, and surfaces drawn with their own light only. The values reach the shader in the
//! surface uniform (`uniform`); the windows lit by the people inside (the sim's lights) reach it as
//! a small texture of points (`lit_image`).

use super::SurfaceUniform;
use crate::light::weather::Weather;
use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use serde::Deserialize;

/// a row's look, its code in the shader (world.wesl `look.x`)
#[derive(Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Look {
    /// the standard material and the render's conditions
    #[default]
    Plain,
    /// a pane with rooms behind it, drawn by interior mapping (van Dongen 2008) where the map has no
    /// interior; lit by daylight through the window, or by its lamp when the sim says it is lit
    Rooms,
    /// natural water: swell, ripples in rain, roughness that grows as the waves shrink under a pixel
    Water,
    /// water seen to its floor (pools): the same, its body brighter
    ClearWater,
    /// leaves and blades: light through them, sway in the wind
    Foliage,
    /// its own light only (the colour as given): lit faces, the sky's own surfaces
    Unlit,
}

impl Look {
    /// the shader's code: the variant's place in the list above, from 0 (world.wesl reads them in
    /// this order)
    pub fn code(self) -> f32 {
        f32::from(self as u8)
    }
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct RoomsDef {
    /// a room's width along the pane and its depth behind it, and a storey's height (m)
    pub room: [f32; 3],
    pub daylight_factor: f32,
    /// the floor's, ceiling's and side walls' shades of the room's colour
    pub floor_shade: f32,
    pub ceiling_shade: f32,
    pub side_shade: f32,
    /// illuminance (lux) on a lit room's walls
    pub lamp_lux: f32,
    /// a lit window's light reaches this far (m) from the point the sim gives
    pub lit_radius: f32,
    /// share of rooms lit at night when no live sim supplies lit windows, and their warm lamp tint
    pub night_share: f32,
    pub night_tint: [u8; 3],
    /// the lit room's lamp under the ceiling's middle: its shade's radius (m) and luminance (cd/m2)
    pub lamp: [f32; 2],
    /// share of the light from the room the pane lets through
    pub transmittance: f32,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct WaterDef {
    /// mean square slope of the sea surface by wind speed U (m/s): a + b U (Cox & Munk 1954)
    pub slope: [f32; 2],
    /// the swell's wavelengths (m) and their bearings off the wind (degrees)
    pub waves: [[f32; 2]; 3],
    pub gravity: f32,
    /// how much brighter a clear body shows its floor
    pub clear_body: f32,
    /// rain ripples: a ring every `ripple_cell` m, `ripple_rate` rings a second, the slope a ring
    /// gives and its width (share of the cell)
    pub ripple_cell: f32,
    pub ripple_rate: f32,
    pub ripple_slope: f32,
    pub ripple_width: f32,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct FoliageDef {
    pub diffuse_transmission: f32,
    /// sway (m) per m/s of wind, the gusts' period (s), the shiver (m per m/s of wind) and its
    /// frequency (Hz)
    pub sway: f32,
    pub gust_s: f32,
    pub shiver: [f32; 2],
    /// leaf cards fade out within this distance of the camera (m) and seen edge-on (facing, the
    /// cosine between the card and the view, under this)
    pub fade_near: f32,
    pub fade_edge: f32,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct WearDef {
    /// how much rain streaks darken a fully worn wall, their spacing along it and their length (m)
    pub streak: [f32; 3],
    /// rising damp: its height (m) over the foot, how much it darkens, and how far its tide line
    /// wanders (share of the height)
    pub damp: [f32; 3],
    /// grime at the foot: its height (m) and how far it pulls the colour to `grime_colour`
    pub grime: [f32; 2],
    pub grime_colour: [u8; 3],
    /// frost chalk: how far a fully worn wall in a place freezing all year whitens in the damp band
    pub chalk: f32,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct LookDef {
    pub rooms: RoomsDef,
    pub water: WaterDef,
    pub foliage: FoliageDef,
    pub wear: WearDef,
    /// textured rows break their repeat with a second sample, turned and shifted, mixed in by noise
    /// this coarse (m)
    pub anti_tile_m: f32,
    /// large-scale surface variation scale (m), tone amplitude and roughness delta
    pub macro_m: f32,
    pub macro_tone: f32,
    pub macro_rough: f32,
}

/// the conditions every look reads, beside the weather
#[derive(Clone, Copy, Debug, Default)]
pub struct Place {
    /// daylight illuminance (lux) on the ground now
    pub daylight_lux: f64,
    /// share of the year's months that freeze (the map's climate)
    pub frost: f64,
    /// daylight threshold (lux) below which lamps and night rooms switch on
    pub switch_lux: f64,
}

/// the look's part of a row's uniform
/// what a row is, for its look's part of the uniform
#[derive(Clone, Copy, Debug)]
pub struct RowLook {
    pub look: Look,
    /// textured, and laid from three sides with its repeat broken (an irregular ground texture)
    pub textured: bool,
    pub triplanar: bool,
    /// impervious surface that pools standing puddles in rain
    pub puddles: bool,
}

/// the look's part of a row's uniform: what each vector holds is written beside it in world.wesl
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

/// the windows lit now, as points (engine coordinates) in one row of RGBA floats: x, y, z and 1;
/// an empty list is one texel of zeros (the shader skips a point whose w is 0)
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
