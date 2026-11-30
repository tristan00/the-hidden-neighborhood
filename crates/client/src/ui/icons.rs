use bevy::asset::RenderAssetUsages;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

const PX: usize = 64;
const SUB: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    Heart,
    Food,
    Drop,
    Moon,
    Flame,
    Eye,
    Paw,
    Home,
    Sack,
    Target,
}

const ALL: [Icon; 10] = [Icon::Heart, Icon::Food, Icon::Drop, Icon::Moon, Icon::Flame, Icon::Eye, Icon::Paw, Icon::Home, Icon::Sack, Icon::Target];

fn disc(p: Vec2, x: f32, y: f32, r: f32) -> bool {
    p.distance(Vec2::new(x, y)) <= r
}

fn oval(p: Vec2, x: f32, y: f32, rx: f32, ry: f32) -> bool {
    ((p - Vec2::new(x, y)) / Vec2::new(rx, ry)).length() <= 1.0
}

fn capsule(p: Vec2, a: Vec2, b: Vec2, r: f32) -> bool {
    let t = ((p - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
    p.distance(a + (b - a) * t) <= r
}

fn inside(icon: Icon, p: Vec2) -> bool {
    let v = Vec2::new;
    match icon {
        Icon::Heart => {
            let q = v(p.x.abs(), p.y);
            disc(q, 0.4, 0.26, 0.42) || (q.y <= 0.3 && q.y >= -0.8 && q.x <= 0.8 * ((q.y + 0.8) / 1.0).clamp(0.0, 1.0).powf(0.8))
        }
        Icon::Food => {
            let meat = oval(p, 0.2, 0.22, 0.6, 0.52) || capsule(p, v(0.0, 0.0), v(-0.35, -0.35), 0.28);
            meat || capsule(p, v(-0.3, -0.3), v(-0.62, -0.62), 0.1) || disc(p, -0.72, -0.58, 0.16) || disc(p, -0.58, -0.74, 0.16)
        }
        Icon::Drop => disc(p, 0.0, -0.28, 0.56) || (p.y >= -0.2 && p.y <= 0.9 && p.x.abs() <= 0.55 * (1.0 - (p.y + 0.2) / 1.1)),
        Icon::Moon => disc(p, 0.0, 0.0, 0.8) && !disc(p, 0.36, 0.22, 0.68),
        Icon::Flame => {
            let w = if p.y < -0.25 { (0.3136 - (p.y + 0.3).powi(2)).max(0.0).sqrt() } else { 0.56 * (1.0 - ((p.y + 0.25) / 1.15).clamp(0.0, 1.0)).powf(0.8) };
            (p.x - 0.16 * (p.y * 3.2).sin()).abs() <= w && p.y > -0.86 && !oval(p, 0.0, -0.5, 0.18, 0.28)
        }
        Icon::Eye => p.y.abs() <= 0.52 * (1.0 - (p.x / 0.95).powi(2)).max(0.0) && (disc(p, 0.0, 0.0, 0.2) || !disc(p, 0.0, 0.0, 0.36)),
        Icon::Paw => oval(p, 0.0, -0.34, 0.48, 0.4) || oval(p, -0.62, 0.02, 0.17, 0.24) || oval(p, -0.24, 0.44, 0.18, 0.27) || oval(p, 0.24, 0.44, 0.18, 0.27) || oval(p, 0.62, 0.02, 0.17, 0.24),
        Icon::Home => (p.y >= 0.0 && p.y <= 0.8 && p.x.abs() <= 0.95 * (0.8 - p.y) / 0.8) || (p.y < 0.02 && p.y >= -0.75 && p.x.abs() <= 0.62 && (p.x.abs() > 0.2 || p.y > -0.2)),
        Icon::Sack => oval(p, 0.0, -0.25, 0.68, 0.56) || (p.y > 0.2 && p.y < 0.75 && p.x.abs() < 0.22 + (p.y - 0.42).max(0.0) * 0.8),
        Icon::Target => disc(p, 0.0, 0.0, 0.26) || (disc(p, 0.0, 0.0, 0.8) && !disc(p, 0.0, 0.0, 0.56)),
    }
}

fn draw(icon: Icon) -> Image {
    let mut px = Vec::with_capacity(PX * PX * 4);
    for i in 0..PX * PX {
        let hits = (0..SUB * SUB).filter(|k| {
            let at = Vec2::new((i % PX * SUB + k % SUB) as f32 + 0.5, (i / PX * SUB + k / SUB) as f32 + 0.5) / (PX * SUB) as f32 * 2.0 - 1.0;
            inside(icon, Vec2::new(at.x, -at.y))
        });
        px.extend([255, 255, 255, (hits.count() * 255 / (SUB * SUB)) as u8]);
    }
    Image::new(Extent3d { width: PX as u32, height: PX as u32, depth_or_array_layers: 1 }, TextureDimension::D2, px, TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::RENDER_WORLD)
}

#[derive(Resource)]
pub struct Icons(HashMap<Icon, Handle<Image>>);

impl FromWorld for Icons {
    fn from_world(world: &mut World) -> Self {
        let mut images = world.resource_mut::<Assets<Image>>();
        Icons(ALL.into_iter().map(|i| (i, images.add(draw(i)))).collect())
    }
}

impl Icons {
    pub fn node(&self, icon: Icon, colour: Color) -> ImageNode {
        ImageNode { image: self.0[&icon].clone(), color: colour, ..default() }
    }
}
