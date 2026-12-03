use bevy::prelude::*;
use serde::Deserialize;

use super::pelt::*;
use super::sdf::{Part, Site};

#[derive(Clone, Copy, Deserialize)]
pub struct Guard {
    pub cover: f32,
    pub len: f32,
    pub width: f32,
    pub lift: f32,
}

#[derive(Clone, Copy, Deserialize)]
pub struct Fleece {
    pub cover: f32,
    pub width: f32,
    pub rough: f32,
    pub clump: f32,
    pub shade: f32,
    #[serde(default)]
    pub sag: f32,
    #[serde(default)]
    pub guard: Option<Guard>,
}

struct Strand {
    site: Site,
    dir: Vec3,
    len: f32,
    width: f32,
    droop: f32,
    cols: [Vec3; 3],
}

fn grow(sites: &[Site], faces: &[[u32; 3]], f: &Fleece, guard: Option<Guard>, coat: Coat) -> Vec<Strand> {
    let mut rng = Rng(faces.first().map_or(1, |f| f[0].wrapping_mul(7919) + if guard.is_some() { 31 } else { 9177 }));
    let mut due = 0.0;
    let mut out = Vec::new();
    let (cover, scale, wide, extra) = guard.map_or((f.cover, 1.0, 1.0, 0.0), |g| (g.cover, g.len, g.width, g.lift));
    for face in faces {
        let v = face.map(|i| &sites[i as usize]);
        let fur = (v[0].fur + v[1].fur + v[2].fur) / 3.0 * scale;
        if fur < 0.0035 {
            continue;
        }
        let width = f.width * wide * (0.5 + fur * 14.0).min(1.2);
        due += (v[1].p - v[0].p).cross(v[2].p - v[0].p).length() * 0.5 * cover * (fur * 18.0).max(1.0) * (1.0 + 1.3 * (v[0].give + v[1].give + v[2].give) / 3.0) / (fur * width * 0.5);
        while due > 0.0 {
            due -= 0.7 + 0.6 * rng.unit();
            let (mut a, mut b) = (rng.unit(), rng.unit());
            if a + b > 1.0 {
                (a, b) = (1.0 - a, 1.0 - b);
            }
            let s = Site::blend(v, a, b);
            let c = coat(&s);
            if c.bare > 0.45 {
                continue;
            }
            let side = s.flow.cross(s.n);
            let q = s.p * (0.55 / fur.max(0.012));
            let (c1, c2) = (noise(q), noise(q + Vec3::splat(17.3)));
            let lift = (s.lift + extra + (1.0 - s.ao) * 0.9 + (0.22 - fur * 9.0).max(0.0) + f.clump * 0.3 * c2 + f.rough * 0.4 * rng.signed()).clamp(0.04, 1.3);
            let flow = s.flow + side * (f.clump * 0.7 * c1 + f.rough * 0.6 * rng.signed()) + Vec3::NEG_Y * 0.14;
            let flow = (flow - s.n * flow.dot(s.n)).normalize_or(s.flow);
            let light = (0.6 + 0.4 * s.ao) * (1.0 + f.shade * (0.6 * rng.signed() + 0.5 * c2));
            let root = c.base.lerp(c.tip, 0.18);
            let tip = if guard.is_some() { c.tip } else { c.base.lerp(c.tip, 0.35 + 0.65 * rng.unit()) };
            out.push(Strand {
                site: s,
                dir: flow * lift.cos() + s.n * lift.sin(),
                len: s.fur * scale * (0.72 + 0.5 * rng.unit()),
                width: width * (0.8 + 0.4 * rng.unit()),
                droop: lift * 0.5 * (1.0 - s.lift * 0.6).max(0.2),
                cols: [root * light, root.lerp(tip, 0.6) * light, tip * light],
            });
        }
    }
    out
}

pub fn fleece(sheet: &mut Sheet, surface: &Surface, f: &Fleece, coat: Coat) {
    let grown: Vec<Vec<Strand>> = std::thread::scope(|scope| {
        let layers = [(None, true), (f.guard, f.guard.is_some())];
        let crew: Vec<_> = layers
            .into_iter()
            .filter(|l| l.1)
            .flat_map(|l| surface.iter().flat_map(move |(sites, faces)| faces.chunks(5000).map(move |part| (l.0, sites, part))))
            .map(|(guard, sites, part)| scope.spawn(move || grow(sites, part, f, guard, coat)))
            .collect();
        crew.into_iter().map(|c| c.join().unwrap()).collect()
    });
    for t in grown.iter().flatten() {
        let s = &t.site;
        let side = t.dir.cross(s.n).normalize_or(t.dir.any_orthonormal_vector());
        let root = s.p - s.n * (0.04 * t.len);
        let sag = f.sag * s.is(Part::Tail);
        let at = |u: f32| root + t.dir * (t.len * u) - (s.n * t.droop + Vec3::Y * sag) * (u * u * t.len);
        let mid = at(0.42);
        let half = side * (t.width * 0.5);
        let a = sheet.vertex(root, s.n, t.cols[0]);
        let b = sheet.vertex(mid - half, (s.n - side * 0.22).normalize(), t.cols[1]);
        let c = sheet.vertex(mid + half, (s.n + side * 0.22).normalize(), t.cols[1]);
        let d = sheet.vertex(at(1.0), s.n, t.cols[2]);
        sheet.geo.face([a, c, b]);
        sheet.geo.face([b, c, d]);
        sheet.bind(s.joints, s.weights);
    }
}
