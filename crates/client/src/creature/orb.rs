use bevy::prelude::*;
use serde::Deserialize;

use super::eye::{Pupil, Sockets};
use super::pelt::*;
use super::sdf::*;

#[derive(Clone, Deserialize)]
pub struct Orb {
    pub at: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub r: f32,
    pub wide: f32,
    pub open: f32,
    pub slant: f32,
    pub sink: f32,
    pub iris: u32,
    pub pupil: Pupil,
    pub rim: u32,
}

impl Orb {
    pub fn sockets(&self, f: &mut Field, head: Vec3, tilt: Quat, bone: u16) -> Sockets {
        let found = [-1.0, 1.0].map(|sx: f32| {
            let axis = tilt * Vec3::new(sx * self.yaw.sin() * self.pitch.cos(), self.pitch.sin(), -self.yaw.cos() * self.pitch.cos());
            let at = head + tilt * Vec3::new(self.at[0] * sx, self.at[1], self.at[2]);
            let hit = f.hit(at + axis * 0.15, -axis);
            let x = Vec3::Y.cross(axis).normalize();
            (hit - axis * (self.r * self.sink), Quat::from_mat3(&Mat3::from_cols(x, axis.cross(x), axis)) * Quat::from_rotation_z(-sx * self.slant))
        });
        for (i, (c, rot)) in found.into_iter().enumerate() {
            let inner = if i == 0 { -1.0 } else { 1.0 };
            let r = self.r;
            f.blob(c, Vec3::splat(r * 1.1), rot, bone, Chain { bone: &|_| bone, part: Part::Head, s: (0.8, 0.8), k: r * 0.55, fur: (0.0, 0.0), lift: 0.0, up: Vec3::Z, per: 1 });
            f.carve(c + rot * Vec3::new(0.0, -r * 0.07, r), Vec3::new(r * self.wide, r * self.open, r * 1.1), rot, r * 0.1);
            f.carve(c + rot * Vec3::new(inner * r * self.wide * 0.86, -r * 0.16, r * 0.75), Vec3::new(r * 0.34, r * 0.17, r * 0.5), rot * Quat::from_rotation_z(inner * -0.35), r * 0.08);
        }
        found
    }

    fn rim(&self, p: Vec3, eyes: &Sockets) -> (f32, Vec3) {
        let mut best = (f32::MAX, Vec3::Z);
        for (i, (c, rot)) in eyes.iter().enumerate() {
            let inner = if i == 0 { -1.0 } else { 1.0 };
            let l = rot.inverse() * (p - *c) / self.r;
            let lid = Vec2::new(l.x / self.wide, (l.y + 0.07) / self.open).length();
            let duct = Vec2::new((l.x - inner * self.wide * 0.9) / 0.42, (l.y + 0.18) / 0.24).length();
            let d = lid.min(duct) + if l.z < 0.0 { 9.0 } else { 0.0 };
            if d < best.0 {
                best = (d, rot.mul_vec3(Vec3::new(l.x, l.y, 0.0)).normalize_or(Vec3::Y));
            }
        }
        best
    }

    pub fn line(&self, c: Pelt, p: Vec3, eyes: &Sockets) -> Pelt {
        let (d, _) = self.rim(p, eyes);
        c.mix(Pelt { bare: 1.0, ..Pelt::plain(hex(self.rim)) }, 1.0 - step(1.1, 1.26, d))
    }

    pub fn groom(&self, surface: &mut Surface, eyes: &Sockets) {
        for s in surface.iter_mut().flat_map(|(sites, _)| sites) {
            let (d, away) = self.rim(s.p, eyes);
            if d < 4.0 {
                s.fur *= 0.3 + 0.7 * step(1.2, 3.2, d);
                let pull = 1.0 - step(1.6, 3.4, d);
                s.flow = s.flow.lerp((away - s.n * away.dot(s.n)).normalize_or(s.flow), pull).normalize_or(s.flow);
                s.lift *= 1.0 - 0.6 * pull;
                s.fur *= if d < 1.15 { 0.0 } else { 1.0 };
            }
        }
    }

    pub fn zones(&self, eyes: &Sockets) -> [Zone; 2] {
        eyes.map(|(c, _)| Zone::around(c, Vec3::splat(self.r * 1.9), self.r * 0.15))
    }

    pub fn balls(&self, sheet: &mut Sheet, eyes: &Sockets) {
        let iris = hex(self.iris);
        for &(c, rot) in eyes {
            let lamp = rot.inverse() * (rot * Vec3::Z * 0.8 + Vec3::new(0.22, 0.55, 0.0)).normalize();
            let up = rot.inverse() * Vec3::Y;
            sheet.ball(c, Vec3::splat(self.r), rot, 48, 48, &|d| {
                let flat = Vec2::new(d.x, d.y);
                let rad = flat.length() + if d.z < 0.0 { 2.0 } else { 0.0 };
                let pupil = match self.pupil {
                    Pupil::Round(size) => 1.0 - step(size - 0.03, size + 0.03, rad),
                    Pupil::Slit => 1.0 - step(0.85, 1.12, Vec2::new(d.x / 0.24, d.y / 0.58).length()),
                };
                let fibre = 0.9 + 0.1 * (flat.y.atan2(flat.x) * 31.0).sin();
                let shade = 1.0 - 0.6 * step(-0.1, 0.62, d.dot(up));
                let glow = iris * fibre * (1.0 - 0.72 * step(0.74, 0.94, rad)) * shade * (0.9 + 0.35 * (-d.dot(up)).max(0.0));
                let white = hex(0x3a302a).lerp(glow, 1.0 - step(0.95, 0.985, rad));
                let eye = white.lerp(hex(0x050404), if rad > 1.2 { 0.0 } else { pupil });
                eye.lerp(Vec3::splat(0.92), step(0.972, 0.99, d.dot(lamp)) * 0.9)
            });
        }
    }
}
