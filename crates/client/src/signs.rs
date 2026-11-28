//! Lettered signs: each store's own name painted on its fascia (and on a hanging sign where the place has them), in
//! its brand's colour where the data knows it. Every sign in the map shares one texture atlas and one mesh, so they
//! cost one draw call; they light up after dark.

use std::sync::OnceLock;

use ab_glyph::{point, Font, FontVec, PxScale, ScaleFont};
use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

/// One lettered face: its corners in world space (bottom left, bottom right, top right, top left as seen from the
/// front), what it says and how it is painted.
#[derive(Clone, Debug)]
pub struct SignFace {
    pub corners: [Vec3; 4],
    /// The way the face looks (towards its reader).
    pub normal: Vec3,
    pub text: String,
    pub bg: [u8; 3],
    pub fg: [u8; 3],
    pub serif: bool,
    pub caps: bool,
}

const CELL_W: u32 = 512;
const CELL_H: u32 = 64;
const ATLAS_W: u32 = 4096;
const PER_ROW: u32 = ATLAS_W / CELL_W;
const MAX_SIGNS: usize = (PER_ROW * (8192 / CELL_H)) as usize;

struct Fonts {
    sans: FontVec,
    serif: FontVec,
}

/// The system's own typefaces where it has them (a bold sans for chains, a bold serif for cafés and independents),
/// else the font Bevy ships.
fn fonts() -> &'static Fonts {
    static FONTS: OnceLock<Fonts> = OnceLock::new();
    FONTS.get_or_init(|| {
        let load = |paths: &[&str]| paths.iter().find_map(|p| std::fs::read(p).ok().and_then(|b| FontVec::try_from_vec(b).ok()));
        let fallback = || FontVec::try_from_vec(include_bytes!("fonts/FiraMono-subset.ttf").to_vec()).expect("the bundled font parses");
        let sans = load(&[
            "C:/Windows/Fonts/arialbd.ttf",
            "C:/Windows/Fonts/segoeuib.ttf",
            "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
        ])
        .unwrap_or_else(fallback);
        let serif = load(&[
            "C:/Windows/Fonts/georgiab.ttf",
            "C:/Windows/Fonts/timesbd.ttf",
            "/System/Library/Fonts/Supplemental/Georgia Bold.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSerif-Bold.ttf",
            "/usr/share/fonts/TTF/DejaVuSerif-Bold.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSerif-Bold.ttf",
        ])
        .unwrap_or_else(fallback);
        Fonts { sans, serif }
    })
}

/// Letters that read on the board: dark on a light board, white on a dark one.
pub fn ink_for(bg: [u8; 3]) -> [u8; 3] {
    let l = 0.2126 * bg[0] as f32 + 0.7152 * bg[1] as f32 + 0.0722 * bg[2] as f32;
    if l > 150.0 {
        [28, 28, 30]
    } else {
        [250, 248, 240]
    }
}

/// An independent's fascia: one of the traditional sign-writer's paints, with gold or cream letters.
pub fn traditional(key: &str) -> ([u8; 3], [u8; 3]) {
    const PAINTS: [([u8; 3], [u8; 3]); 7] = [
        ([30, 52, 40], [226, 200, 130]),
        ([26, 32, 54], [244, 240, 228]),
        ([22, 22, 24], [222, 190, 110]),
        ([98, 28, 32], [240, 228, 200]),
        ([234, 228, 212], [36, 36, 38]),
        ([62, 76, 92], [244, 240, 228]),
        ([118, 92, 56], [246, 238, 216]),
    ];
    let h = key.bytes().fold(2166136261u32, |h, b| (h ^ b as u32).wrapping_mul(16777619));
    PAINTS[h as usize % PAINTS.len()]
}

fn blend(px: &mut [u8], c: [u8; 3], a: f32) {
    for k in 0..3 {
        px[k] = (px[k] as f32 * (1.0 - a) + c[k] as f32 * a).round() as u8;
    }
}

fn draw_cell(buf: &mut [u8], stride: u32, x0: u32, y0: u32, face: &SignFace) {
    let set = |buf: &mut [u8], x: u32, y: u32, c: [u8; 3], a: f32| {
        let i = ((y0 + y) * stride + x0 + x) as usize * 4;
        blend(&mut buf[i..i + 4], c, a);
    };
    for y in 0..CELL_H {
        for x in 0..CELL_W {
            let i = ((y0 + y) * stride + x0 + x) as usize * 4;
            buf[i..i + 4].copy_from_slice(&[face.bg[0], face.bg[1], face.bg[2], 255]);
        }
    }
    // A painted border line just inside the edge, as sign-writers frame a board.
    let inset = 4;
    for x in inset..CELL_W - inset {
        for y in [inset, CELL_H - inset - 1] {
            set(buf, x, y, face.fg, 0.35);
        }
    }
    let text: String = if face.caps { face.text.to_uppercase() } else { face.text.clone() };
    let text = text.trim();
    if text.is_empty() {
        return;
    }
    let (w_m, h_m) = (face.corners[0].distance(face.corners[1]), face.corners[0].distance(face.corners[3]));
    // How much wider a pixel is than it is tall once the cell is stretched over the board.
    let r = (w_m / CELL_W as f32) / (h_m / CELL_H as f32).max(1e-4);
    let font = if face.serif { &fonts().serif } else { &fonts().sans };
    let width_at = |s: f32| {
        let sc = font.as_scaled(PxScale { x: s / r, y: s });
        let mut w = 0.0;
        let mut prev = None;
        for ch in text.chars() {
            let id = font.glyph_id(ch);
            if let Some(p) = prev {
                w += sc.kern(p, id);
            }
            w += sc.h_advance(id);
            prev = Some(id);
        }
        w
    };
    let mut s = CELL_H as f32 * if face.caps { 0.68 } else { 0.74 };
    let room = CELL_W as f32 * 0.9;
    let w = width_at(s);
    if w > room {
        s *= room / w;
    }
    let scale = PxScale { x: s / r, y: s };
    let sc = font.as_scaled(scale);
    let total = width_at(s);
    let baseline = CELL_H as f32 * 0.5 + (sc.ascent() + sc.descent()) * 0.5;
    let mut x = (CELL_W as f32 - total) * 0.5;
    let mut prev = None;
    for ch in text.chars() {
        let id = font.glyph_id(ch);
        if let Some(p) = prev {
            x += sc.kern(p, id);
        }
        let glyph = id.with_scale_and_position(scale, point(x, baseline));
        x += sc.h_advance(id);
        prev = Some(id);
        if let Some(og) = font.outline_glyph(glyph) {
            let b = og.px_bounds();
            og.draw(|gx, gy, cov| {
                let (px, py) = (b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32);
                if px >= 0 && py >= 0 && (px as u32) < CELL_W && (py as u32) < CELL_H {
                    set(buf, px as u32, py as u32, face.fg, cov.min(1.0));
                }
            });
        }
    }
}

/// Halves an RGBA image (box filter), for the mip chain that keeps distant lettering from shimmering.
fn halve(src: &[u8], w: u32, h: u32) -> (Vec<u8>, u32, u32) {
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let mut out = vec![0u8; (nw * nh * 4) as usize];
    for y in 0..nh {
        for x in 0..nw {
            for k in 0..4 {
                let at = |xx: u32, yy: u32| src[((yy.min(h - 1) * w + xx.min(w - 1)) * 4 + k) as usize] as u32;
                let v = at(2 * x, 2 * y) + at(2 * x + 1, 2 * y) + at(2 * x, 2 * y + 1) + at(2 * x + 1, 2 * y + 1);
                out[((y * nw + x) * 4 + k) as usize] = (v / 4) as u8;
            }
        }
    }
    (out, nw, nh)
}

/// The atlas of every sign's lettering and the mesh of their faces, or nothing when the map has no signs.
pub fn build(faces: &[SignFace]) -> Option<(Image, Mesh)> {
    let faces = &faces[..faces.len().min(MAX_SIGNS)];
    if faces.is_empty() {
        return None;
    }
    let rows = (faces.len() as u32).div_ceil(PER_ROW);
    let (w, h) = (ATLAS_W, (rows * CELL_H).next_power_of_two().max(CELL_H));
    let mut base = vec![0u8; (w * h * 4) as usize];
    let (mut pos, mut norm, mut uv, mut idx) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (k, f) in faces.iter().enumerate() {
        let (cx, cy) = ((k as u32 % PER_ROW) * CELL_W, (k as u32 / PER_ROW) * CELL_H);
        draw_cell(&mut base, w, cx, cy, f);
        let (u0, u1) = ((cx as f32 + 1.0) / w as f32, (cx + CELL_W) as f32 / w as f32 - 1.0 / w as f32);
        let (v0, v1) = ((cy as f32 + 1.0) / h as f32, (cy + CELL_H) as f32 / h as f32 - 1.0 / h as f32);
        let n = f.normal.normalize_or_zero();
        let wound = (f.corners[1] - f.corners[0]).cross(f.corners[3] - f.corners[0]);
        let b = pos.len() as u32;
        for (c, t) in f.corners.iter().zip([[u0, v1], [u1, v1], [u1, v0], [u0, v0]]) {
            pos.push(c.to_array());
            norm.push(n.to_array());
            uv.push(t);
        }
        if wound.dot(n) >= 0.0 {
            idx.extend([b, b + 1, b + 2, b, b + 2, b + 3]);
        } else {
            idx.extend([b, b + 2, b + 1, b, b + 3, b + 2]);
        }
    }
    let mut data = base.clone();
    let (mut level, mut lw, mut lh, mut mips) = (base, w, h, 1u32);
    while lw > 1 || lh > 1 {
        let (next, nw, nh) = halve(&level, lw, lh);
        data.extend_from_slice(&next);
        (level, lw, lh) = (next, nw, nh);
        mips += 1;
    }
    let mut img = Image::new(Extent3d { width: w, height: h, depth_or_array_layers: 1 }, TextureDimension::D2, data, TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::RENDER_WORLD);
    img.texture_descriptor.mip_level_count = mips;
    img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::ClampToEdge,
        address_mode_v: ImageAddressMode::ClampToEdge,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        anisotropy_clamp: 8,
        ..default()
    });
    let mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, norm)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
        .with_inserted_indices(Indices::U32(idx));
    Some((img, mesh))
}

/// The signs' material: painted boards by day, lit after dark.
#[derive(Resource)]
pub struct SignMat(pub Handle<StandardMaterial>);

pub fn spawn(commands: &mut Commands, meshes: &mut Assets<Mesh>, mats: &mut Assets<StandardMaterial>, images: &mut Assets<Image>, faces: &[SignFace]) {
    println!("signs: {} lettered faces ({} fit the atlas)", faces.len(), faces.len().min(MAX_SIGNS));
    let Some((img, mesh)) = build(faces) else { return };
    let tex = images.add(img);
    let mat = mats.add(StandardMaterial {
        base_color_texture: Some(tex.clone()),
        emissive_texture: Some(tex),
        emissive: LinearRgba::BLACK,
        perceptual_roughness: 0.55,
        reflectance: 0.3,
        ..default()
    });
    commands.spawn((crate::scene::StaticMap, bevy::light::NotShadowCaster, Mesh3d(meshes.add(mesh)), MeshMaterial3d(mat.clone())));
    commands.insert_resource(SignMat(mat));
}

/// After dark the boards glow, as lit fascias do.
pub fn light_signs(tod: Res<crate::lighting::TimeOfDay>, sign: Option<Res<SignMat>>, mut mats: ResMut<Assets<StandardMaterial>>) {
    let Some(sign) = sign else { return };
    let night = 1.0 - crate::lighting::sky(tod.hour).daylight;
    let k = 0.04 + 2.2 * night;
    if let Some(mut m) = mats.get_mut(&sign.0) {
        if (m.emissive.red - k).abs() > 0.01 {
            m.emissive = LinearRgba::rgb(k, k, k);
        }
    }
}
