//! The camera: where it stands on the map and which way it looks (compass bearing and pitch, as
//! the command line gives them), and the engine's transform and projection for it; the modes it
//! moves in (walk, fly, third person behind the walker, top view), held out of solid pieces
//! (collide). Map coordinates (x east, y north, z up) are the engine's (x, z, -y): y up,
//! right-handed.

pub mod collide;
pub mod controls;

use bevy::camera::ScalingMode;
use bevy::prelude::*;
use map::schema::Map;
use render_kit::plane::line_near;

/// how the window's camera moves
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// on foot at eye height
    Walk,
    /// behind and above the walker, pulled in in front of solids
    Third,
    /// free flight
    Fly,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cam {
    pub x: f64,
    pub y: f64,
    /// height over the ground (over the map's datum when `absolute`)
    pub z: f64,
    /// `z` is over the map's datum, not the ground: upper-floor windows, drones
    pub absolute: bool,
    /// the ground's height under the camera
    pub ground: f64,
    /// compass bearing of the view (degrees, 0 north, 90 east)
    pub yaw: f64,
    /// degrees above the horizon
    pub pitch: f64,
    /// straight down, orthographic, `span` m across (vertically)
    pub top: Option<f64>,
}

/// a map point in the engine's coordinates
pub fn to_bevy(p: [f64; 3]) -> Vec3 {
    Vec3::new(p[0] as f32, p[2] as f32, -p[1] as f32)
}

/// a compass bearing in degrees, within one turn
pub fn bearing(deg: f64) -> f64 {
    deg.to_radians().rem_euclid(std::f64::consts::TAU).to_degrees()
}

impl Cam {
    pub fn at(x: f64, y: f64, yaw: f64, pitch: f64, z: f64) -> Cam {
        Cam { x, y, z, absolute: false, ground: 0.0, yaw, pitch, top: None }
    }

    /// x, y, yaw, pitch and an optional height (else `eye`)
    pub fn of(v: &[f64], eye: f64) -> anyhow::Result<Cam> {
        anyhow::ensure!(v.len() >= 4, "a camera is x, y, yaw, pitch[, z]");
        Ok(Cam::at(v[0], v[1], v[2], v[3], v.get(4).copied().unwrap_or(eye)))
    }

    /// on the street nearest the map's centre, looking along it
    pub fn start(map: &Map, eye: f64) -> Cam {
        let best = map.streets.iter().filter_map(|s| line_near(&s.line, [0.0, 0.0])).min_by(|a, b| a.0.total_cmp(&b.0));
        match best {
            Some((_, q, d)) => Cam::at(q[0], q[1], bearing(d[0].atan2(d[1]).to_degrees()), 0.0, eye),
            None => Cam::at(0.0, 0.0, 0.0, 0.0, eye),
        }
    }

    /// the view direction in map coordinates
    pub fn forward(&self) -> [f64; 3] {
        let (y, p) = (self.yaw.to_radians(), self.pitch.to_radians());
        [y.sin() * p.cos(), y.cos() * p.cos(), p.sin()]
    }

    /// the eye position (top view: `top_height` over the map's datum)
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

    /// perspective with the vertical field of view `fov` (degrees), or the top view's
    /// orthographic span; `far` bounds what is drawn
    pub fn projection(&self, fov: f64, near: f64, far: f64, top_height: f64) -> Projection {
        match self.top {
            Some(span) => Projection::Orthographic(OrthographicProjection {
                scaling_mode: ScalingMode::FixedVertical { viewport_height: span as f32 },
                near: near as f32,
                far: (top_height * 2.0) as f32,
                ..OrthographicProjection::default_3d()
            }),
            None => Projection::Perspective(PerspectiveProjection { fov: fov.to_radians() as f32, near: near as f32, far: far as f32, ..default() }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn views_point_where_the_bearing_says() {
        let c = Cam::at(10.0, 20.0, 90.0, 0.0, 1.6);
        let t = c.transform(600.0);
        // looking east: the engine's +x
        assert!((t.forward().as_vec3() - Vec3::X).length() < 1e-5);
        assert!((t.translation - Vec3::new(10.0, 1.6, -20.0)).length() < 1e-5);
        // north is the engine's -z; looking up 45 degrees
        let t = Cam::at(0.0, 0.0, 0.0, 45.0, 1.6).transform(600.0);
        let f = t.forward().as_vec3();
        assert!((f - Vec3::new(0.0, 1.0, -1.0).normalize()).length() < 1e-5);
        // the top view looks straight down with the bearing up the image
        let mut c = Cam::at(5.0, 5.0, 0.0, 0.0, 1.6);
        c.top = Some(200.0);
        let t = c.transform(600.0);
        assert!((t.forward().as_vec3() - Vec3::NEG_Y).length() < 1e-5);
        assert!((t.up().as_vec3() - Vec3::NEG_Z).length() < 1e-5);
        assert_eq!(t.translation.y, 600.0);
        assert_eq!(bearing(-90.0), 270.0);
        // an absolute height ignores the ground under the camera
        let mut c = Cam::at(0.0, 0.0, 0.0, 0.0, 30.0);
        c.ground = 12.0;
        assert_eq!(c.eye(600.0)[2], 42.0);
        c.absolute = true;
        assert_eq!(c.eye(600.0)[2], 30.0);
    }
}
