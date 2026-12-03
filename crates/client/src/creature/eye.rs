use bevy::prelude::*;
use serde::Deserialize;

use super::pelt::*;
use super::sdf::*;

#[derive(Clone, Copy, PartialEq, Deserialize)]
pub enum Pupil {
    Round(f32),
    Slit,
}

#[derive(Clone, Deserialize)]
pub struct Eye {
    pub at: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub r: f32,
    pub open: f32,
    pub slant: f32,
    pub sink: f32,
    pub iris: u32,
    pub pupil: Pupil,
    pub rim: u32,
}

pub type Sockets = [(Vec3, Quat); 2];

impl Eye {
    pub fn sockets(&self, f: &mut Field, head: Vec3, bone: u16) -> Sockets {
        let found = [-1.0, 1.0].map(|sx: f32| {
            let axis = Vec3::new(sx * self.yaw.sin() * self.pitch.cos(), self.pitch.sin(), -self.yaw.cos() * self.pitch.cos());
            let at = head + Vec3::new(self.at[0] * sx, self.at[1], self.at[2]);
            let hit = f.hit(at + axis * 0.15, -axis);
            let x = Vec3::Y.cross(axis).normalize();
            (hit - axis * (self.r * self.sink), Quat::from_mat3(&Mat3::from_cols(x, axis.cross(x), axis)) * Quat::from_rotation_z(-sx * self.slant))
        });
        for (c, rot) in found {
            f.blob(c, Vec3::splat(self.r * 1.16), rot, bone, Chain { bone: &|_| bone, part: Part::Head, s: (0.8, 0.8), k: self.r * 0.7, fur: (0.0, 0.0), lift: 0.0, up: Vec3::Z, per: 1 });
            f.carve(c + rot * Vec3::Z * self.r, Vec3::new(self.r * 1.1, self.r * 0.74 * self.open, self.r * 1.1), rot, self.r * 0.12);
        }
        found
    }

    pub fn line(&self, c: Pelt, p: Vec3, eyes: &Sockets) -> Pelt {
        let near = eyes.iter().map(|(e, q)| {
            let l = q.inverse() * (p - *e);
            Vec2::new(l.x / 1.12, l.y / (0.72 * self.open)).length() + if l.z < 0.0 { 1.0 } else { 0.0 }
        });
        c.to(hex(self.rim), 1.0 - step(self.r * 1.02, self.r * 1.2, near.fold(1.0, f32::min)))
    }

    pub fn zones(&self, eyes: &Sockets) -> [Zone; 2] {
        eyes.map(|(c, _)| Zone::around(c, Vec3::splat(self.r * 2.0), self.r * 0.16))
    }

    pub fn balls(&self, sheet: &mut Sheet, eyes: &Sockets) {
        let iris = hex(self.iris);
        for &(c, rot) in eyes {
            sheet.ball(c, Vec3::splat(self.r), rot, 40, 40, &|d| {
                let flat = Vec2::new(d.x, d.y);
                let rad = flat.length() + if d.z < 0.0 { 2.0 } else { 0.0 };
                let pupil = match self.pupil {
                    Pupil::Round(size) => 1.0 - step(size - 0.03, size + 0.03, rad),
                    Pupil::Slit => 1.0 - step(0.85, 1.1, Vec2::new(d.x / 0.14, d.y / 0.62).length()),
                };
                let fibre = 0.88 + 0.12 * (flat.y.atan2(flat.x) * 23.0).sin();
                let glow = iris * fibre * (0.85 + 0.5 * (-d.y).max(0.0)) * (1.0 - 0.55 * step(0.6, 0.8, rad));
                let white = hex(0x4a3f38).lerp(glow, 1.0 - step(0.78, 0.84, rad));
                white.lerp(hex(0x060505), if rad > 1.0 { 0.0 } else { pupil })
            });
            let glint = c + (rot * Vec3::Z * 0.82 + Vec3::new(0.12, 0.5, 0.0)).normalize() * (self.r * 0.99);
            sheet.ball(glint, Vec3::splat(self.r * 0.17), rot, 5, 8, &|_| Vec3::ONE);
        }
    }
}
