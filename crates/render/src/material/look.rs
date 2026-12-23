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
    StreamWater,
    VehicleGlass,
    VehiclePaint,
    Canopy,
    Willow,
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

#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub daylight_lux: f64,
    pub frost: f64,
    pub switch_lux: f64,
    pub sun_dir: Vec3,
}

impl Default for Place {
    fn default() -> Self {
        Self {
            daylight_lux: 0.0,
            frost: 0.0,
            switch_lux: 21.5,
            sun_dir: Vec3::new(0.4, 0.8, 0.4).normalize(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RowLook {
    pub look: Look,
    pub textured: bool,
    pub triplanar: bool,
    pub anti_tile: u8,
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
    u.bounce = Vec4::new(f32::from(row.anti_tile), nt.red, nt.green, nt.blue);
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
    let sd = place.sun_dir.normalize_or(Vec3::new(0.4, 0.8, 0.4).normalize());
    u.sun_dir = Vec4::new(sd.x, sd.y, sd.z, 0.0);
    u.env = Vec4::ZERO;
}

pub(crate) fn lit_cell_hash(cx: i32, cz: i32) -> u32 {
    let mut h = (cx as u32).wrapping_mul(374_761_393).wrapping_add((cz as u32).wrapping_mul(668_265_263));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^ (h >> 16)
}

pub(crate) fn pack_lit_table(points: &[Vec3]) -> Vec<[f32; 4]> {
    if points.is_empty() {
        return vec![[0.0; 4]];
    }
    const CELL_INV: f32 = 0.25;
    const PAD: f32 = 1.5;
    const MAX_PROBES: usize = 8;
    let mut entries: Vec<(i32, i32, Vec3)> = Vec::with_capacity(points.len() * 2);
    for &p in points {
        let x0 = ((p.x - PAD) * CELL_INV).floor() as i32;
        let x1 = ((p.x + PAD) * CELL_INV).floor() as i32;
        let z0 = ((p.z - PAD) * CELL_INV).floor() as i32;
        let z1 = ((p.z + PAD) * CELL_INV).floor() as i32;
        for cz in z0..=z1 {
            for cx in x0..=x1 {
                entries.push((cx, cz, p));
            }
        }
    }
    let cap = (entries.len().saturating_mul(2)).next_power_of_two().clamp(64, 2048);
    let mask = cap - 1;
    let mut table = vec![[0.0f32; 4]; cap];
    for (cx, cz, p) in entries {
        let base = (lit_cell_hash(cx, cz) as usize) & mask;
        for step in 0..MAX_PROBES {
            let slot = (base + step) & mask;
            if table[slot][3] <= 0.0 {
                table[slot] = [p.x, p.y, p.z, 1.0];
                break;
            }
            let d2 = (table[slot][0] - p.x).powi(2) + (table[slot][1] - p.y).powi(2) + (table[slot][2] - p.z).powi(2);
            if d2 < 0.04 {
                break;
            }
        }
    }
    table
}

pub fn lit_image(points: &[Vec3]) -> Image {
    let table = pack_lit_table(points);
    let n = table.len();
    let mut data: Vec<u8> = Vec::with_capacity(n * std::mem::size_of::<[f32; 4]>());
    for v in table {
        for c in v {
            data.extend_from_slice(&c.to_le_bytes());
        }
    }
    Image::new(
        Extent3d { width: n as u32, height: 1, depth_or_array_layers: 1 },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba32Float,
        RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lit_hash_table_finds_windows_across_cell_boundaries() {
        let pts = vec![Vec3::new(3.9, 2.0, -4.1), Vec3::new(-12.2, 5.0, 7.8)];
        let tbl = pack_lit_table(&pts);
        let mask = tbl.len() - 1;
        let query = |p: Vec3| -> bool {
            let cx = (p.x * 0.25).floor() as i32;
            let cz = (p.z * 0.25).floor() as i32;
            let base = (lit_cell_hash(cx, cz) as usize) & mask;
            for step in 0..8 {
                let w = tbl[(base + step) & mask];
                if w[3] <= 0.0 {
                    break;
                }
                if Vec3::new(w[0], w[1], w[2]).distance(p) < 1.0 {
                    return true;
                }
            }
            false
        };
        assert!(query(Vec3::new(4.2, 2.0, -3.9)));
        assert!(query(Vec3::new(-12.0, 5.0, 8.0)));
        assert!(!query(Vec3::new(20.0, 2.0, 20.0)));
    }
}
