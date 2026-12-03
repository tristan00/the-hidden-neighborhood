use bevy::prelude::*;
use serde::Deserialize;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
pub enum Part {
    Head,
    Neck,
    Torso,
    Tail,
    Leg,
    Foot,
    Nose,
    Mouth,
    Ear,
}

pub const PARTS: usize = 9;

#[derive(Clone, Copy)]
pub struct Prim {
    pub a: Vec3,
    pub frame: Mat3,
    pub len: f32,
    pub ra: Vec3,
    pub rb: Vec3,
    pub k: f32,
    pub cut: bool,
    pub bones: [u16; 2],
    pub share: [f32; 2],
    pub part: Part,
    pub s: [f32; 2],
    pub fur: [f32; 2],
    pub lift: f32,
    pub flow: Vec3,
    pub group: u16,
}

impl Prim {
    pub fn dist(&self, p: Vec3) -> (f32, f32) {
        let mut q = self.frame.transpose() * (p - self.a);
        let h = if self.len > 0.0 { (q.z / self.len).clamp(0.0, 1.0) } else { 0.0 };
        q.z -= h * self.len;
        let r = self.ra.lerp(self.rb, h);
        let (g0, g1) = (q / r, q / (r * r));
        let k1 = g1.length();
        if k1 < 1e-6 {
            return (-r.min_element(), h);
        }
        let k0 = g0.length();
        (k0 * (k0 - 1.0) / k1, h)
    }
}

#[derive(Clone, Copy, Default)]
pub struct Site {
    pub p: Vec3,
    pub n: Vec3,
    pub joints: [u16; 4],
    pub weights: [f32; 4],
    pub part: [f32; PARTS],
    pub s: [f32; PARTS],
    pub fur: f32,
    pub lift: f32,
    pub flow: Vec3,
    pub ao: f32,
    pub give: f32,
    pub col: Vec3,
}

impl Site {
    pub fn is(&self, p: Part) -> f32 {
        self.part[p as usize]
    }
    pub fn at(&self, p: Part) -> f32 {
        self.s[p as usize]
    }
    pub fn blend(v: [&Site; 3], u: f32, w: f32) -> Site {
        let o = 1.0 - u - w;
        let best = if o >= u && o >= w { v[0] } else if u >= w { v[1] } else { v[2] };
        let f = |g: fn(&Site) -> f32| g(v[0]) * o + g(v[1]) * u + g(v[2]) * w;
        let g = |g: fn(&Site) -> Vec3| g(v[0]) * o + g(v[1]) * u + g(v[2]) * w;
        Site {
            p: g(|s| s.p),
            n: g(|s| s.n).normalize_or(best.n),
            flow: g(|s| s.flow).normalize_or(best.flow),
            col: g(|s| s.col),
            fur: f(|s| s.fur),
            lift: f(|s| s.lift),
            ao: f(|s| s.ao),
            give: f(|s| s.give),
            ..*best
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Zone {
    pub min: Vec3,
    pub max: Vec3,
    pub h: f32,
}

impl Zone {
    pub fn around(c: Vec3, r: Vec3, h: f32) -> Zone {
        Zone { min: c - r, max: c + r, h }
    }
    fn holds(&self, p: Vec3, shrink: f32) -> bool {
        p.cmpgt(self.min + shrink).all() && p.cmplt(self.max - shrink).all()
    }
}

#[derive(Default, Clone)]
pub struct Field {
    pub prims: Vec<Prim>,
}

const BLOCK: usize = 8;

struct Block {
    at: [usize; 3],
    values: Vec<f32>,
    cells: Vec<(usize, Site)>,
}

struct Grid {
    zone: Zone,
    blocks: [usize; 3],
    value: Vec<f32>,
    index: Vec<u32>,
    sites: Vec<Site>,
}

impl Grid {
    fn new(zone: Zone) -> Grid {
        let cells = ((zone.max - zone.min) / zone.h).ceil().as_uvec3() + 1;
        let blocks = cells.to_array().map(|c| (c as usize).div_ceil(BLOCK));
        let n = blocks.iter().map(|b| b * BLOCK + 1).product();
        Grid { zone, blocks, value: vec![1.0; n], index: vec![u32::MAX; n], sites: Vec::new() }
    }

    fn point(&self, at: [usize; 3]) -> Vec3 {
        self.zone.min + Vec3::from_array(at.map(|v| v as f32)) * self.zone.h
    }

    fn cell(&self, at: [usize; 3]) -> usize {
        (at[2] * (self.blocks[1] * BLOCK + 1) + at[1]) * (self.blocks[0] * BLOCK + 1) + at[0]
    }

    fn take(&mut self, b: &Block) {
        let side = BLOCK + 1;
        for (n, v) in b.values.iter().enumerate() {
            let at = self.cell([b.at[0] + n % side, b.at[1] + n / side % side, b.at[2] + n / side / side]);
            self.value[at] = *v;
        }
        for (cell, site) in &b.cells {
            self.index[*cell] = self.sites.len() as u32;
            self.sites.push(*site);
        }
    }

    fn faces(&self, o: [usize; 3], finer: &[Zone]) -> Vec<[u32; 3]> {
        let mut out = Vec::new();
        for n in 0..BLOCK * BLOCK * BLOCK {
            let [i, j, k] = [o[0] + n % BLOCK, o[1] + n / BLOCK % BLOCK, o[2] + n / BLOCK / BLOCK];
            if i * j * k == 0 {
                continue;
            }
            let here = self.value[self.cell([i, j, k])];
            for (next, ring) in [
                ([i + 1, j, k], [[i, j - 1, k - 1], [i, j, k - 1], [i, j, k], [i, j - 1, k]]),
                ([i, j + 1, k], [[i - 1, j, k - 1], [i - 1, j, k], [i, j, k], [i, j, k - 1]]),
                ([i, j, k + 1], [[i - 1, j - 1, k], [i, j - 1, k], [i, j, k], [i - 1, j, k]]),
            ] {
                let v = ring.map(|r| self.index[self.cell(r)]);
                if (here < 0.0) == (self.value[self.cell(next)] < 0.0) || v.contains(&u32::MAX) {
                    continue;
                }
                let mid = v.iter().map(|&i| self.sites[i as usize].p).sum::<Vec3>() * 0.25;
                if finer.iter().any(|z| z.holds(mid, self.zone.h * 1.2)) {
                    continue;
                }
                let v = if here < 0.0 { v } else { [v[0], v[3], v[2], v[1]] };
                let side = |a: usize, b: usize| self.sites[v[a] as usize].p.distance_squared(self.sites[v[b] as usize].p);
                out.extend(if side(0, 2) < side(1, 3) { [[v[0], v[1], v[2]], [v[0], v[2], v[3]]] } else { [[v[0], v[1], v[3]], [v[1], v[2], v[3]]] });
            }
        }
        out
    }
}

impl Field {
    pub fn bounds(&self) -> (Vec3, Vec3) {
        let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for p in self.prims.iter().filter(|p| !p.cut) {
            let b = p.a + p.frame.z_axis * p.len;
            for (c, r) in [(p.a, p.ra.max_element()), (b, p.rb.max_element())] {
                lo = lo.min(c - r);
                hi = hi.max(c + r);
            }
        }
        (lo, hi)
    }

    fn near(&self, c: Vec3, reach: f32) -> Vec<u16> {
        let d: Vec<f32> = self.prims.iter().map(|p| p.dist(c).0).collect();
        let least = self.prims.iter().zip(&d).filter(|(p, _)| !p.cut).map(|(_, d)| *d).fold(f32::MAX, f32::min);
        (0..self.prims.len() as u16)
            .filter(|&i| {
                let (p, d) = (&self.prims[i as usize], d[i as usize]);
                d - reach - p.k < if p.cut { reach } else { least + reach }
            })
            .collect()
    }

    fn eval(&self, ids: &[u16], p: Vec3) -> f32 {
        let smin = |x: f32, y: f32, k: f32| {
            let h = (k - (x - y).abs()).max(0.0);
            x.min(y) - h * h / k * 0.25
        };
        let mut d = 1e3_f32;
        for run in ids.chunk_by(|a, b| self.prims[*a as usize].group == self.prims[*b as usize].group) {
            let q = &self.prims[run[0] as usize];
            let e = run.iter().map(|&i| self.prims[i as usize].dist(p).0).reduce(|x, y| smin(x, y, q.k * 0.15)).unwrap();
            d = if q.cut { -smin(-d, e, q.k) } else { smin(d, e, q.k) };
        }
        d
    }

    fn gradient(&self, ids: &[u16], p: Vec3, e: f32) -> Vec3 {
        let mut g = Vec3::ZERO;
        for s in [Vec3::new(1.0, -1.0, -1.0), Vec3::new(-1.0, -1.0, 1.0), Vec3::new(-1.0, 1.0, -1.0), Vec3::ONE] {
            g += s * self.eval(ids, p + s * e);
        }
        g.normalize_or(Vec3::Y)
    }

    fn site_of(&self, ids: &[u16], p: Vec3, n: Vec3) -> Site {
        let mut bone = [0.0_f32; 64];
        let mut out = Site { p, n, ao: 1.0, ..default() };
        let (mut total, mut flow) = (1e-12, Vec3::ZERO);
        for &i in ids {
            let q = &self.prims[i as usize];
            if q.cut {
                continue;
            }
            let (d, h) = q.dist(p);
            let soft = (q.ra.max(q.rb).max_element() * 0.26).clamp(0.004, 0.026);
            let w = (soft / (d.max(0.0) + soft)).powi(5);
            let t = q.share[0] + (q.share[1] - q.share[0]) * h;
            bone[q.bones[0] as usize] += w * (1.0 - t);
            bone[q.bones[1] as usize] += w * t;
            out.part[q.part as usize] += w;
            out.s[q.part as usize] += w * (q.s[0] + (q.s[1] - q.s[0]) * h);
            out.fur += w * (q.fur[0] + (q.fur[1] - q.fur[0]) * h);
            out.lift += w * q.lift;
            flow += q.flow * w;
            total += w;
        }
        for i in 0..PARTS {
            out.s[i] /= out.part[i].max(1e-12);
            out.part[i] /= total;
        }
        out.fur /= total;
        out.lift /= total;
        out.flow = (flow - n * flow.dot(n)).normalize_or(n.any_orthonormal_vector());
        for k in 0..4 {
            let (i, w) = bone.iter().copied().enumerate().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
            out.joints[k] = i as u16;
            out.weights[k] = w;
            bone[i] = 0.0;
        }
        let sum: f32 = out.weights.iter().sum::<f32>().max(1e-12);
        out.weights = out.weights.map(|w| w / sum);
        for (reach, k) in [(0.02, 0.3), (0.07, 0.4)] {
            out.ao -= k * (1.0 - self.eval(ids, p + n * reach) / reach).clamp(0.0, 1.0);
        }
        out
    }

    pub fn surface(&self, zones: &[Zone]) -> Vec<(Vec<Site>, Vec<[u32; 3]>)> {
        let mut grids: Vec<Grid> = zones.iter().map(|z| Grid::new(*z)).collect();
        let mut jobs = Vec::new();
        for (i, g) in grids.iter().enumerate() {
            for b in 0..g.blocks[0] * g.blocks[1] * g.blocks[2] {
                let o = [b % g.blocks[0] * BLOCK, b / g.blocks[0] % g.blocks[1] * BLOCK, b / g.blocks[0] / g.blocks[1] * BLOCK];
                let reach = BLOCK as f32 * g.zone.h * 0.87;
                let c = g.point(o) + BLOCK as f32 * g.zone.h * 0.5;
                if !zones[i + 1..].iter().any(|z| z.holds(c, reach * 1.4)) {
                    jobs.push((i, o));
                }
            }
        }
        let next = std::sync::atomic::AtomicUsize::new(0);
        let workers = std::thread::available_parallelism().map_or(4, |n| n.get().min(12));
        let mut done: Vec<(usize, Block)> = std::thread::scope(|scope| {
            let crew: Vec<_> = (0..workers)
                .map(|_| {
                    scope.spawn(|| {
                        let mut out = Vec::new();
                        while let Some(&(i, o)) = jobs.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                            out.extend(self.block(&grids[i], o).map(|b| (i, b)));
                        }
                        out
                    })
                })
                .collect();
            crew.into_iter().flat_map(|c| c.join().unwrap()).collect()
        });
        done.sort_by_key(|(i, b)| (*i, b.at));
        for (i, b) in &done {
            grids[*i].take(b);
        }
        let mut out = Vec::new();
        for (i, g) in grids.into_iter().enumerate() {
            let faces = done.iter().filter(|(k, _)| *k == i).flat_map(|(_, b)| g.faces(b.at, &zones[i + 1..])).collect();
            out.push((g.sites, faces));
        }
        out
    }

    fn block(&self, g: &Grid, o: [usize; 3]) -> Option<Block> {
        let h = g.zone.h;
        let reach = BLOCK as f32 * h * 0.87;
        let c = g.point(o) + BLOCK as f32 * h * 0.5;
        let ids = self.near(c, reach * 1.7);
        if self.eval(&ids, c).abs() > reach * 2.0 {
            return None;
        }
        let side = BLOCK + 1;
        let values: Vec<f32> = (0..side * side * side).map(|n| self.eval(&ids, g.point([o[0] + n % side, o[1] + n / side % side, o[2] + n / side / side]))).collect();
        let mut cells = Vec::new();
        for n in 0..BLOCK * BLOCK * BLOCK {
            let at = [n % BLOCK, n / BLOCK % BLOCK, n / BLOCK / BLOCK];
            let corner = |c: usize| [at[0] + (c & 1), at[1] + (c >> 1 & 1), at[2] + (c >> 2)];
            let v: [f32; 8] = std::array::from_fn(|c| {
                let [i, j, k] = corner(c);
                values[(k * side + j) * side + i]
            });
            let (mut sum, mut hits) = (Vec3::ZERO, 0.0);
            for a in 0..8 {
                for b in [1, 2, 4].map(|bit| a | bit) {
                    if b != a && (v[a] < 0.0) != (v[b] < 0.0) {
                        let place = |c: usize| g.point(std::array::from_fn(|k| o[k] + corner(c)[k]));
                        sum += place(a).lerp(place(b), v[a] / (v[a] - v[b]));
                        hits += 1.0;
                    }
                }
            }
            if hits == 0.0 {
                continue;
            }
            let mut p = sum / hits;
            let close: Vec<u16> = ids.iter().copied().filter(|&i| self.prims[i as usize].dist(p).0 < self.prims[i as usize].k + h * 3.0).collect();
            let n = self.gradient(&close, p, h * 0.4);
            p -= n * self.eval(&close, p).clamp(-h, h);
            cells.push((g.cell(std::array::from_fn(|k| o[k] + at[k])), self.site_of(&ids, p, self.gradient(&close, p, h * 0.4))));
        }
        Some(Block { at: o, values, cells })
    }

    pub fn hit(&self, from: Vec3, dir: Vec3) -> Vec3 {
        let ids: Vec<u16> = (0..self.prims.len() as u16).collect();
        let mut t = 0.0;
        for _ in 0..120 {
            let d = self.eval(&ids, from + dir * t);
            if d < 1e-4 {
                break;
            }
            t += d * 0.6;
        }
        from + dir * t
    }

    fn group(&self) -> u16 {
        self.prims.last().map_or(0, |p| p.group + 1)
    }

    pub fn chain(&mut self, pts: &[Knot], c: Chain) {
        let bone = c.bone;
        self.limb(pts, c, &|a, b| ([bone(a), bone(b)], [0.0, 1.0]));
    }

    pub fn limb(&mut self, pts: &[Knot], c: Chain, bind: &dyn Fn(f32, f32) -> ([u16; 2], [f32; 2])) {
        let n = (pts.len() - 1) * c.per;
        let group = self.group();
        let get = |i: isize| pts[i.clamp(0, pts.len() as isize - 1) as usize];
        let sample = |i: usize| {
            let seg = (i / c.per).min(pts.len() - 2);
            let f = i as f32 / c.per as f32 - seg as f32;
            let q: [Knot; 4] = std::array::from_fn(|k| get(seg as isize + k as isize - 1));
            let cr = |g: &dyn Fn(Knot) -> f32| {
                let [a, b, c, d] = q.map(g);
                0.5 * (2.0 * b + (c - a) * f + (2.0 * a - 5.0 * b + 4.0 * c - d) * f * f + (3.0 * b - a - 3.0 * c + d) * f * f * f)
            };
            let p = Vec3::new(cr(&|k| k.0.x), cr(&|k| k.0.y), cr(&|k| k.0.z));
            (p, cr(&|k| k.1).max(q[1].1.min(q[2].1) * 0.9), cr(&|k| k.2).max(q[1].2.min(q[2].2) * 0.9))
        };
        for i in 0..n {
            let ((a, ax, au), (b, bx, bu)) = (sample(i), sample(i + 1));
            let t = (b - a).normalize_or(Vec3::Z);
            let x = t.cross(c.up).normalize_or(t.any_orthonormal_vector());
            let (fa, fb) = (i as f32 / n as f32, (i + 1) as f32 / n as f32);
            let (bones, share) = bind(fa, fb);
            let along = |r: (f32, f32)| [r.0 + (r.1 - r.0) * fa, r.0 + (r.1 - r.0) * fb];
            self.prims.push(Prim {
                a,
                frame: Mat3::from_cols(x, x.cross(t), t),
                len: a.distance(b),
                ra: Vec3::new(ax, au, ax.min(au)),
                rb: Vec3::new(bx, bu, bx.min(bu)),
                k: c.k,
                cut: false,
                bones,
                share,
                part: c.part,
                s: along(c.s),
                fur: along(c.fur),
                lift: c.lift,
                flow: t,
                group,
            });
        }
    }

    pub fn blob(&mut self, at: Vec3, r: Vec3, rot: Quat, bone: u16, c: Chain) {
        let group = self.group();
        self.prims.push(Prim {
            a: at,
            frame: Mat3::from_quat(rot),
            len: 0.0,
            ra: r,
            rb: r,
            k: c.k,
            cut: false,
            bones: [bone; 2],
            share: [0.0; 2],
            part: c.part,
            s: [c.s.0; 2],
            fur: [c.fur.0; 2],
            lift: c.lift,
            flow: c.up,
            group,
        });
    }

    pub fn carve(&mut self, at: Vec3, r: Vec3, rot: Quat, k: f32) {
        let hole = Chain { bone: &|_| 0, part: Part::Head, s: (0.0, 0.0), k, fur: (0.0, 0.0), lift: 0.0, up: Vec3::Z, per: 1 };
        self.blob(at, r, rot, 0, hole);
        self.prims.last_mut().unwrap().cut = true;
    }
}

#[derive(Clone, Copy)]
pub struct Knot(pub Vec3, pub f32, pub f32);

#[derive(Clone, Copy)]
pub struct Chain<'a> {
    pub bone: &'a dyn Fn(f32) -> u16,
    pub part: Part,
    pub s: (f32, f32),
    pub k: f32,
    pub fur: (f32, f32),
    pub lift: f32,
    pub up: Vec3,
    pub per: usize,
}
