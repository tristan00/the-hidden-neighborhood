//! Vectors and rotations in the figure's frame: x forward, y left, z up (right-handed). Angles in
//! the tables are degrees about those axes: roll about x, pitch about y, yaw about z; a positive
//! pitch tips a forward-pointing bone down, an upward bone forward and a hanging bone back.

pub type V3 = [f64; 3];

pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn mul(a: V3, k: f64) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}

pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub fn len(a: V3) -> f64 {
    dot(a, a).sqrt()
}

/// the unit vector along `a`, or `a` itself when it has no length
pub fn unit(a: V3) -> V3 {
    let l = len(a);
    if l > 0.0 {
        mul(a, 1.0 / l)
    } else {
        a
    }
}

pub fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// `x` mapped through a table of (x, y) points, linear between them, held at its ends
pub fn interp(table: &[[f64; 2]], x: f64) -> f64 {
    let Some(first) = table.first() else { return 0.0 };
    if x <= first[0] {
        return first[1];
    }
    for w in table.windows(2) {
        if x <= w[1][0] {
            let t = (x - w[0][0]) / (w[1][0] - w[0][0]);
            return lerp(w[0][1], w[1][1], t);
        }
    }
    table[table.len() - 1][1]
}

/// a unit quaternion
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quat {
    pub w: f64,
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Default for Quat {
    fn default() -> Quat {
        Quat::IDENTITY
    }
}

impl Quat {
    pub const IDENTITY: Quat = Quat { w: 1.0, x: 0.0, y: 0.0, z: 0.0 };

    pub fn axis_angle(axis: V3, angle: f64) -> Quat {
        let a = unit(axis);
        let (s, c) = (angle * 0.5).sin_cos();
        Quat { w: c, x: a[0] * s, y: a[1] * s, z: a[2] * s }
    }

    /// roll, pitch, yaw in radians, applied roll first: Rz(yaw) Ry(pitch) Rx(roll)
    pub fn euler(e: V3) -> Quat {
        Quat::axis_angle([0.0, 0.0, 1.0], e[2]).mul(Quat::axis_angle([0.0, 1.0, 0.0], e[1])).mul(Quat::axis_angle([1.0, 0.0, 0.0], e[0]))
    }

    pub fn mul(self, o: Quat) -> Quat {
        Quat {
            w: self.w * o.w - self.x * o.x - self.y * o.y - self.z * o.z,
            x: self.w * o.x + self.x * o.w + self.y * o.z - self.z * o.y,
            y: self.w * o.y - self.x * o.z + self.y * o.w + self.z * o.x,
            z: self.w * o.z + self.x * o.y - self.y * o.x + self.z * o.w,
        }
    }

    pub fn conj(self) -> Quat {
        Quat { w: self.w, x: -self.x, y: -self.y, z: -self.z }
    }

    pub fn rotate(self, v: V3) -> V3 {
        let q = [self.x, self.y, self.z];
        let t = mul(cross(q, v), 2.0);
        add(add(v, mul(t, self.w)), cross(q, t))
    }

    /// the shortest rotation taking direction `a` to direction `b`
    pub fn between(a: V3, b: V3) -> Quat {
        let (a, b) = (unit(a), unit(b));
        let c = cross(a, b);
        let d = dot(a, b);
        if d < -1.0 + f64::EPSILON.sqrt() {
            // opposite: half a turn about any axis square to `a`
            let side = if a[0].abs() < 0.5 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
            return Quat::axis_angle(cross(a, side), std::f64::consts::PI);
        }
        let q = Quat { w: 1.0 + d, x: c[0], y: c[1], z: c[2] };
        let n = (q.w * q.w + q.x * q.x + q.y * q.y + q.z * q.z).sqrt();
        Quat { w: q.w / n, x: q.x / n, y: q.y / n, z: q.z / n }
    }

    /// the 3x3 rotation matrix, rows
    pub fn matrix(self) -> [V3; 3] {
        let (w, x, y, z) = (self.w, self.x, self.y, self.z);
        [
            [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - w * z), 2.0 * (x * z + w * y)],
            [2.0 * (x * y + w * z), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - w * x)],
            [2.0 * (x * z - w * y), 2.0 * (y * z + w * x), 1.0 - 2.0 * (x * x + y * y)],
        ]
    }
}

/// a rigid placement: rotate, then move
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    pub at: V3,
    pub rot: Quat,
}

impl Frame {
    pub fn apply(&self, v: V3) -> V3 {
        add(self.at, self.rot.rotate(v))
    }

    pub fn then(&self, inner: &Frame) -> Frame {
        Frame { at: self.apply(inner.at), rot: self.rot.mul(inner.rot) }
    }

    /// as a column-major 4x4 matrix (the layout GPU skinning reads)
    pub fn matrix(&self) -> [[f32; 4]; 4] {
        let m = self.rot.matrix();
        let mut out = [[0.0f32; 4]; 4];
        for c in 0..3 {
            for r in 0..3 {
                out[c][r] = m[r][c] as f32;
            }
            out[3][c] = self.at[c] as f32;
        }
        out[3][3] = 1.0;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotations_follow_the_stated_convention() {
        let close = |a: V3, b: V3| len(sub(a, b)) < 1e-9;
        let p = Quat::euler([0.0, std::f64::consts::FRAC_PI_2, 0.0]);
        assert!(close(p.rotate([1.0, 0.0, 0.0]), [0.0, 0.0, -1.0]), "pitch tips forward down");
        assert!(close(p.rotate([0.0, 0.0, -1.0]), [-1.0, 0.0, 0.0]), "pitch swings a hanging bone back");
        let q = Quat::between([0.0, 0.0, -1.0], [1.0, 0.0, 0.0]);
        assert!(close(q.rotate([0.0, 0.0, -1.0]), [1.0, 0.0, 0.0]));
        assert!(close(Quat::between([1.0, 0.0, 0.0], [-1.0, 0.0, 0.0]).rotate([1.0, 0.0, 0.0]), [-1.0, 0.0, 0.0]));
        assert_eq!(interp(&[[0.0, 1.0], [10.0, 3.0]], 5.0), 2.0);
    }
}
