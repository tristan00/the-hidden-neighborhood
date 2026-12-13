//! Camera and the few matrices it needs (column-major, as WGSL reads them). Depth is reversed
//! (near 1, far 0) for precision across a map half a kilometre wide.

pub type M4 = [[f32; 4]; 4];

#[derive(Clone, Copy, Debug)]
pub struct Cam {
    pub x: f64,
    pub y: f64,
    /// height over the ground
    pub z: f64,
    /// the ground's height under the camera
    pub ground: f64,
    /// compass bearing of the view (degrees, 0 north, 90 east)
    pub yaw: f64,
    /// degrees above the horizon
    pub pitch: f64,
    /// straight down, orthographic, `span` m across
    pub top: Option<f64>,
}

impl Cam {
    pub fn forward(&self) -> [f64; 3] {
        let (y, p) = (self.yaw.to_radians(), self.pitch.to_radians());
        [y.sin() * p.cos(), y.cos() * p.cos(), p.sin()]
    }
    /// view-projection for vertices given relative to the eye
    pub fn view_proj(&self, aspect: f64, fov: f64, near: f64, top_height: f64) -> M4 {
        match self.top {
            Some(span) => {
                let y = self.yaw.to_radians();
                let view = look([0.0, 0.0, -1.0], [y.sin(), y.cos(), 0.0]);
                mul(&ortho(span * aspect, span, near, top_height * 2.0), &view)
            }
            None => {
                let view = look(self.forward(), [0.0, 0.0, 1.0]);
                mul(&persp(fov.to_radians(), aspect, near), &view)
            }
        }
    }
    /// the eye position (top view: above the camera's ground point)
    pub fn eye(&self, top_height: f64) -> [f64; 3] {
        match self.top {
            Some(_) => [self.x, self.y, top_height],
            None => [self.x, self.y, self.ground + self.z],
        }
    }
}

fn norm(v: [f64; 3]) -> [f64; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    [v[0] / l, v[1] / l, v[2] / l]
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// rows given, stored column-major
fn rows(r: [[f64; 4]; 4]) -> M4 {
    let mut m = [[0f32; 4]; 4];
    for (i, row) in r.iter().enumerate() {
        for (j, v) in row.iter().enumerate() {
            m[j][i] = *v as f32;
        }
    }
    m
}

/// right-handed view at the origin looking along `fwd`
fn look(fwd: [f64; 3], up: [f64; 3]) -> M4 {
    let f = norm(fwd);
    let s = norm(cross(f, up));
    let u = cross(s, f);
    rows([[s[0], s[1], s[2], 0.0], [u[0], u[1], u[2], 0.0], [-f[0], -f[1], -f[2], 0.0], [0.0, 0.0, 0.0, 1.0]])
}

/// reversed-depth perspective with no far plane
fn persp(fovy: f64, aspect: f64, near: f64) -> M4 {
    let f = 1.0 / (fovy / 2.0).tan();
    rows([[f / aspect, 0.0, 0.0, 0.0], [0.0, f, 0.0, 0.0], [0.0, 0.0, 0.0, near], [0.0, 0.0, -1.0, 0.0]])
}

/// reversed-depth orthographic
fn ortho(w: f64, h: f64, near: f64, far: f64) -> M4 {
    rows([[2.0 / w, 0.0, 0.0, 0.0], [0.0, 2.0 / h, 0.0, 0.0], [0.0, 0.0, 1.0 / (far - near), far / (far - near)], [0.0, 0.0, 0.0, 1.0]])
}

fn mul(a: &M4, b: &M4) -> M4 {
    let mut m = [[0f32; 4]; 4];
    for c in 0..4 {
        for r in 0..4 {
            m[c][r] = (0..4).map(|k| a[k][r] * b[c][k]).sum();
        }
    }
    m
}
