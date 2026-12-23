pub mod collide;
pub mod controls;
pub mod views;
pub mod zoom;

use bevy::camera::ScalingMode;
use bevy::prelude::*;
use map::schema::Map;
use render_kit::plane::line_near;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Walk,
    Third,
    Fly,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cam {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub absolute: bool,
    pub ground: f64,
    pub yaw: f64,
    pub pitch: f64,
    pub top: Option<f64>,
}

pub fn to_bevy(p: [f64; 3]) -> Vec3 {
    Vec3::new(p[0] as f32, p[2] as f32, -p[1] as f32)
}

pub fn from_bevy(v: Vec3) -> [f64; 3] {
    [v.x as f64, -v.z as f64, v.y as f64]
}

pub fn bearing(deg: f64) -> f64 {
    deg.to_radians().rem_euclid(std::f64::consts::TAU).to_degrees()
}

impl Cam {
    pub fn at(x: f64, y: f64, yaw: f64, pitch: f64, z: f64) -> Cam {
        Cam { x, y, z, absolute: false, ground: 0.0, yaw, pitch, top: None }
    }

    pub fn of(v: &[f64], eye: f64) -> anyhow::Result<Cam> {
        anyhow::ensure!(v.len() >= 4, "a camera is x, y, yaw, pitch[, z]");
        Ok(Cam::at(v[0], v[1], v[2], v[3], v.get(4).copied().unwrap_or(eye)))
    }

    pub fn start(map: &Map, eye: f64) -> Cam {
        let best = map.streets.iter().filter_map(|s| line_near(&s.line, [0.0, 0.0])).min_by(|a, b| a.0.total_cmp(&b.0));
        match best {
            Some((_, q, d)) => Cam::at(q[0], q[1], bearing(d[0].atan2(d[1]).to_degrees()), 0.0, eye),
            None => Cam::at(0.0, 0.0, 0.0, 0.0, eye),
        }
    }

    pub fn forward(&self) -> [f64; 3] {
        let (y, p) = (self.yaw.to_radians(), self.pitch.to_radians());
        [y.sin() * p.cos(), y.cos() * p.cos(), p.sin()]
    }

    pub fn eye(&self, top_height: f64) -> [f64; 3] {
        match self.top {
            Some(_) => [self.x, self.y, top_height],
            None if self.absolute => [self.x, self.y, self.z],
            None => [self.x, self.y, self.ground + self.z],
        }
    }

    pub fn transform(&self, top_height: f64) -> Transform {
        let eye = to_bevy(self.eye(top_height));
        match self.top {
            Some(_) => {
                let y = self.yaw.to_radians();
                Transform::from_translation(eye).looking_to(Vec3::NEG_Y, to_bevy([y.sin(), y.cos(), 0.0]))
            }
            None => Transform::from_translation(eye).looking_to(to_bevy(self.forward()), Vec3::Y),
        }
    }

    pub fn projection(&self, fov: f64, near: f64, far: f64, top_height: f64) -> Projection {
        match self.top {
            Some(span) => Projection::Orthographic(OrthographicProjection {
                scaling_mode: ScalingMode::FixedVertical { viewport_height: span as f32 },
                near: near as f32,
                far: (top_height * 2.0) as f32,
                ..OrthographicProjection::default_3d()
            }),
            None => Projection::Perspective(PerspectiveProjection { fov: fov.to_radians() as f32, near: near as f32, far: (far * 1.25).max(far + 1000.0) as f32, ..default() }),
        }
    }
}
