use bevy::prelude::*;
use sim::map::{vary, BarrierForm, Fence, FenceMaterial, Opening, OpeningKind, Vec2 as MapVec2, WallKind, COPING, FENCE_CAP as CAP, HEDGE_REACH, PIER};

use crate::engine::look;
use crate::flora::leaves::{Card, LeafGeo};
use crate::flora::plant::hedge;
use crate::flora::sprig::Sprig;
use crate::geom::{to_bevy, unit, Geo};
use crate::kit::Kit;
use crate::paint::{candy, mix, shade, tone};
use crate::props::STEEL;
use crate::surface::Surface as S;
use crate::vernacular;
use crate::world_mesh::{rgb3, Layers};

struct Skin {
    wood: Color,
    iron: Color,
    brick: Color,
    stone: Color,
    coping: Color,
}

pub struct Run<'a> {
    f: &'a Fence,
    skin: Skin,
    seed: u32,
}

pub struct Span {
    pub p: MapVec2,
    pub q: MapVec2,
    pub y0: f32,
    pub y1: f32,
}

impl Span {
    fn len(&self) -> f32 {
        self.p.dist(self.q)
    }

    fn yaw(&self) -> f32 {
        (self.q.y - self.p.y).atan2(self.q.x - self.p.x)
    }

    fn kit<'a>(&self, g: &'a mut Geo) -> Kit<'a> {
        Kit::new(g, to_bevy(self.p.lerp(self.q, 0.5), 0.0), self.yaw())
    }
}

fn chain_sheet(leaf: &mut LeafGeo, k: &Kit, len: f32, y0: f32, y1: f32) {
    let wire = Card { at: Vec3::ZERO, u: Vec3::ZERO, v: Vec3::ZERO, n: k.q * Vec3::Z, sprig: Sprig::Wire, petal: 0, tint: Vec3::splat(0.42), ao: 1.0, flex: 0.0 };
    leaf.sheet(&wire, k.p(Vec3::X * -len * 0.5) + Vec3::Y * y0, (k.q * Vec3::X) * len, Vec3::Y * (y1 - y0), 0.6);
}

impl<'a> Run<'a> {
    pub fn new(f: &'a Fence, fi: usize) -> Run<'a> {
        let seed = vary(f.points[0].x, f.points[0].y, fi as u32 + 7);
        let dye = f.colour.map(rgb3);
        let aged = [candy(156, 122, 88), candy(142, 120, 98), candy(168, 128, 86), candy(132, 118, 102)][seed as usize % 4];
        let picket = f.resolved_form() == BarrierForm::Picket && f.height < 1.35;
        let skin = Skin {
            wood: dye.unwrap_or(if picket { candy(232, 230, 222) } else { aged }),
            iron: dye.unwrap_or(candy(30, 32, 32)),
            brick: dye.unwrap_or([candy(164, 92, 74), candy(148, 84, 70), candy(176, 116, 88)][(seed >> 4) as usize % 3]),
            stone: dye.unwrap_or(candy(164, 156, 140)),
            coping: tone(&look::CONCRETE, 1.2),
        };
        Run { f, skin, seed }
    }

    fn form(&self) -> FenceMaterial {
        if matches!(self.f.material, FenceMaterial::GuardRail | FenceMaterial::TrafficBarrier) {
            self.f.material
        } else if self.f.resolved_form() == BarrierForm::ChainLink {
            FenceMaterial::ChainLink
        } else {
            self.f.material
        }
    }

    fn masonry(&self) -> bool {
        matches!(self.f.material, FenceMaterial::Brick | FenceMaterial::Stone)
    }

    fn board(&self, k: &mut Kit, x: f32, y0: f32, y1: f32, w: f32, z: f32, pointed: bool) {
        let c = shade(self.skin.wood, 0.86 + 0.22 * unit(vary(x * 7.3, y0, self.seed)));
        k.paint(c, if self.f.colour.is_some() || pointed { S::Paint } else { S::Timber }, if pointed { 0.6 } else { 0.1 });
        if pointed {
            let tip = w * 0.6;
            k.plate(Vec3::new(x, y0, z), &[(-w * 0.5, 0.0), (w * 0.5, 0.0), (w * 0.5, y1 - y0 - tip), (0.0, y1 - y0), (-w * 0.5, y1 - y0 - tip)], 0.02);
        } else {
            k.boxed(Vec3::new(x, (y0 + y1) * 0.5, z), Vec3::new(w, y1 - y0, 0.02));
        }
    }

    fn rails(&self, k: &mut Kit, s: &Span, depth: f32, z: f32) {
        for (lo, hi) in self.f.horizontal_members() {
            let (lo, hi) = (lo.max(s.y0), hi.min(s.y1));
            if hi > lo {
                k.boxed(Vec3::new(0.0, (lo + hi) * 0.5, z), Vec3::new(s.len(), hi - lo, depth));
            }
        }
    }

    pub fn panel(&self, l: &mut Layers, mut s: Span) {
        let (f, len) = (self.f, s.len());
        if len < 1e-3 || s.y1 - s.y0 < 1e-3 {
            return;
        }
        if f.material == FenceMaterial::GuardRail {
            let top = f.height.clamp(0.65, 1.1);
            let yc = (top - 0.16).max(0.46);
            let steel = f.colour.map(rgb3).unwrap_or(candy(166, 172, 176));
            let mut k = s.kit(&mut l.solid);
            k.paint(shade(steel, 0.8), S::Galvanised, 0.0)
                .boxed(Vec3::new(0.0, yc, 0.0), Vec3::new(len, 0.09, 0.044));
            k.paint(steel, S::Galvanised, 0.0);
            for dy in [-0.082f32, 0.082] {
                let y = yc + dy;
                k.extrude(&[
                    (-0.044, y - 0.044), (0.044, y - 0.044),
                    (0.068, y - 0.016), (0.068, y + 0.016),
                    (0.044, y + 0.044), (-0.044, y + 0.044),
                    (-0.068, y + 0.016), (-0.068, y - 0.016),
                ], -len * 0.5, len * 0.5);
            }
            k.paint(shade(steel, 0.9), S::Galvanised, 0.0);
            for dy in [-0.142f32, 0.142] {
                k.boxed(Vec3::new(0.0, yc + dy, 0.0), Vec3::new(len, 0.026, 0.062));
            }
            let splices = (len / 3.8).floor() as i32;
            k.paint(shade(steel, 0.86), S::Metal, 0.2);
            for j in 1..splices {
                let x = -len * 0.5 + j as f32 * 3.8;
                k.boxed(Vec3::new(x, yc, 0.0), Vec3::new(0.11, 0.3, 0.142));
            }
            return;
        }
        if f.material == FenceMaterial::TrafficBarrier {
            let h = f.height.clamp(0.75, 1.2);
            let base_col = f.colour.map(rgb3).unwrap_or_else(|| tone(&look::CONCRETE, 0.96));
            let segs = (len / 3.0).round().max(1.0) as i32;
            let sl = len / segs as f32;
            let gap = if segs > 1 { 0.014 } else { 0.0 };
            let mut k = s.kit(&mut l.solid);
            for j in 0..segs {
                let x0 = -len * 0.5 + j as f32 * sl + gap;
                let x1 = -len * 0.5 + (j + 1) as f32 * sl - gap;
                if x1 - x0 < 0.05 {
                    continue;
                }
                let tv = 0.93 + 0.14 * unit(vary(s.p.x + x0, s.p.y + j as f32, self.seed));
                k.paint(shade(base_col, tv), S::Concrete, 0.0)
                    .extrude(&[(-0.29, 0.0), (0.29, 0.0), (0.29, 0.08), (0.145, 0.34), (-0.145, 0.34), (-0.29, 0.08)], x0, x1)
                    .extrude(&[(-0.145, 0.335), (0.145, 0.335), (0.09, h), (-0.09, h)], x0, x1)
                    .paint(candy(238, 188, 36), S::Paint, 0.22)
                    .boxed(Vec3::new((x0 + x1) * 0.5, h + 0.028, 0.0), Vec3::new(0.08, 0.056, 0.036));
            }
            return;
        }
        if let Some(base) = f.base {
            let top = s.y1.min(base.height_m);
            if top > s.y0 {
                let (material, colour, v) = match base.material {
                    area::BarrierMaterial::Brick => (S::Brick, self.skin.brick, 0.2),
                    area::BarrierMaterial::Stone => (S::Stone, self.skin.stone, 0.2),
                    area::BarrierMaterial::Wood => (S::Timber, self.skin.wood, 0.9),
                    _ => (S::Paint, self.skin.iron, 0.5),
                };
                let mut k = s.kit(&mut l.solid);
                k.paint(base.colour.map(rgb3).unwrap_or(colour), material, v);
                k.g.cuboid(k.at + Vec3::Y * (s.y0 + top) * 0.5, Vec3::new(len, top - s.y0, 0.24), s.yaw());
                if top == base.height_m {
                    k.paint(self.skin.coping, S::Concrete, 0.0).boxed(Vec3::Y * (top - 0.025), Vec3::new(len, 0.05, 0.3));
                }
            }
            s.y0 = s.y0.max(base.height_m);
            if s.y1 <= s.y0 { return; }
        }
        let (full, y0, y1, form, metal) = (s.y1 >= f.height - CAP - 1e-3, s.y0, s.y1, f.resolved_form(), f.material == FenceMaterial::Metal);
        if f.material == FenceMaterial::Hedge {
            let reach = |p: MapVec2| if f.points.iter().any(|q| q.dist(p) < 1e-3) { HEDGE_REACH / len } else { 0.0 };
            let at = |t: f32| to_bevy(s.p.lerp(s.q, t), y0);
            hedge(&mut l.stands, at(-reach(s.p)), at(1.0 + reach(s.q)), (y1 - y0).max(0.3), sim::map::hedge_half(y1.max(y0 + 0.3)), self.seed);
            return;
        }
        let mut k = s.kit(&mut l.solid);
        if self.masonry() {
            let brick = f.material == FenceMaterial::Brick;
            let (surface, bond) = vernacular::wall(if brick { WallKind::Brick } else { WallKind::Stone }, 0);
            k.paint(if brick { self.skin.brick } else { self.skin.stone }, surface, if brick { bond } else { 0.2 });
            k.g.cuboid(k.at + Vec3::Y * (y0 + y1) * 0.5, Vec3::new(len, y1 - y0, 0.22), s.yaw());
            return;
        }
        if matches!(form, BarrierForm::Rail | BarrierForm::Slat) {
            k.paint(if metal { self.skin.iron } else { self.skin.wood }, if metal { S::Paint } else { S::Timber }, if metal { 0.5 } else { 0.9 });
            self.rails(&mut k, &s, 0.07, 0.0);
            return;
        }
        match self.form() {
            FenceMaterial::ChainLink => {
                chain_sheet(&mut l.leaf, &k, len, y0, y1);
                k.paint(STEEL, S::Galvanised, 0.0).rod(Vec3::new(-len * 0.5, y0 + 0.03, 0.0), Vec3::new(len * 0.5, y0 + 0.03, 0.0), 0.005);
            }
            FenceMaterial::Metal if form == BarrierForm::Panel => {
                k.paint(self.skin.iron, S::Metal, 0.0);
                k.g.cuboid(k.at + Vec3::Y * (y0 + y1) * 0.5, Vec3::new(len, y1 - y0, 0.04), s.yaw());
            }
            FenceMaterial::Metal => {
                k.paint(self.skin.iron, S::Paint, 0.45);
                self.rails(&mut k, &s, 0.03, 0.0);
                let m = (len / (f.upper_gap_cm() / 100.0 + 0.022)).floor().max(1.0) as i32;
                for j in 0..m {
                    let x = ((j as f32 + 0.5) / m as f32 - 0.5) * len;
                    k.g.cuboid(k.at + k.q * Vec3::X * x + Vec3::Y * (y0 + y1) * 0.5, Vec3::new(0.02, y1 - y0, 0.02), s.yaw());
                    if full { k.turn(Vec3::new(x, y1, 0.0), Vec3::Y, &[(0.012, 0.0), (0.022, 0.035), (0.0, 0.11)], 4); }
                }
            }
            _ => {
                let (solid, pointed) = (form == BarrierForm::Panel || f.upper_gap_cm() < 1.5, full && form == BarrierForm::Picket && f.height < 1.35);
                k.paint(shade(self.skin.wood, 0.85), S::Timber, 0.9);
                self.rails(&mut k, &s, 0.045, -0.035);
                let (w, gap) = if solid { (0.145, 0.0) } else { (0.09, f.upper_gap_cm() / 100.0) };
                let m = (len / (w + gap)).round().max(1.0) as i32;
                let w = if solid { len / m as f32 * 0.985 } else { w };
                for j in 0..m {
                    self.board(&mut k, ((j as f32 + 0.5) / m as f32 - 0.5) * len, y0, y1 + if pointed { CAP * 0.9 } else { 0.0 }, w, if solid && j % 2 == 1 { 0.016 } else { 0.0 }, pointed);
                }
            }
        }
    }

    pub fn cap(&self, l: &mut Layers, s: &Span) {
        if matches!(self.f.resolved_form(), BarrierForm::Rail | BarrierForm::Slat) { return; }
        let (len, y) = (s.len(), self.f.height - CAP * 0.5);
        let mut k = s.kit(&mut l.solid);
        match self.form() {
            FenceMaterial::Hedge | FenceMaterial::GuardRail | FenceMaterial::TrafficBarrier => {}
            FenceMaterial::ChainLink => { k.paint(STEEL, S::Galvanised, 0.0).rod(Vec3::new(-len * 0.5, y, 0.0), Vec3::new(len * 0.5, y, 0.0), 0.021); }
            FenceMaterial::Metal => { k.paint(self.skin.iron, S::Paint, 0.45).boxed(Vec3::Y * (y - 0.02), Vec3::new(len, 0.025, 0.04)); }
            FenceMaterial::Brick | FenceMaterial::Stone => { k.paint(self.skin.coping, S::Concrete, 0.0).extrude(&[(-0.16, y - 0.03), (0.16, y - 0.03), (0.16, y + 0.005), (0.0, y + 0.02), (-0.16, y + 0.005)], -len * 0.5, len * 0.5); }
            _ if self.f.resolved_form() == BarrierForm::Picket && self.f.height < 1.35 => {}
            _ => { k.paint(shade(self.skin.wood, 0.92), S::Timber, 0.9).boxed(Vec3::Y * y, Vec3::new(len, CAP, sim::map::FENCE_TOP_HALF_WIDTH * 2.0)); }
        }
    }

    pub fn post(&self, l: &mut Layers, at: MapVec2, yaw: f32) {
        let h = self.f.height;
        let mut k = Kit::new(&mut l.solid, to_bevy(at, 0.0), yaw);
        match self.form() {
            FenceMaterial::Hedge | FenceMaterial::TrafficBarrier => {}
            FenceMaterial::GuardRail => {
                let top = h.clamp(0.65, 1.1);
                let yc = (top - 0.16).max(0.46);
                k.paint(candy(148, 154, 158), S::Galvanised, 0.0)
                    .boxes(&[
                        (Vec3::new(0.0, (top - 0.04) * 0.5, 0.0), Vec3::new(0.024, top + 0.08, 0.11)),
                        (Vec3::new(0.0, (top - 0.04) * 0.5, 0.052), Vec3::new(0.095, top + 0.08, 0.016)),
                        (Vec3::new(0.0, (top - 0.04) * 0.5, -0.052), Vec3::new(0.095, top + 0.08, 0.016)),
                        (Vec3::new(0.0, yc, 0.0), Vec3::new(0.085, 0.28, 0.12)),
                        (Vec3::new(0.0, top + 0.055, 0.0), Vec3::new(0.032, 0.08, 0.072)),
                    ])
                    .paint(candy(244, 242, 234), S::Paint, 0.18)
                    .boxed(Vec3::new(0.0, top + 0.064, 0.038), Vec3::new(0.026, 0.052, 0.008))
                    .paint(candy(242, 182, 32), S::Paint, 0.18)
                    .boxed(Vec3::new(0.0, top + 0.064, -0.038), Vec3::new(0.026, 0.052, 0.008));
            }
            FenceMaterial::ChainLink => { k.paint(STEEL, S::Galvanised, 0.0).turn(Vec3::Y * -0.05, Vec3::Y, &[(0.03, 0.0), (0.03, h + 0.05), (0.034, h + 0.055), (0.026, h + 0.085), (0.0, h + 0.095)], 12); }
            FenceMaterial::Metal => {
                let foot = self.f.base.map_or(0.0, |b| b.height_m);
                k.paint(self.skin.iron, S::Paint, 0.45).boxed(Vec3::Y * (h + foot) * 0.5, Vec3::new(0.06, h - foot, 0.06)).ball(Vec3::Y * (h + 0.035), Vec3::splat(0.042));
            }
            FenceMaterial::Brick | FenceMaterial::Stone => {
                let brick = self.f.material == FenceMaterial::Brick;
                k.paint(if brick { shade(self.skin.brick, 0.95) } else { self.skin.stone }, if brick { S::Brick } else { S::Stone }, 0.2);
                k.g.cuboid(k.at + Vec3::Y * (h + 0.06) * 0.5, Vec3::new(PIER, h + 0.06, PIER), yaw);
                k.paint(self.skin.coping, S::Concrete, 0.0)
                    .boxes(&[(Vec3::Y * (h + 0.085), Vec3::new(COPING, 0.06, COPING)), (Vec3::Y * (h + 0.125), Vec3::new(COPING - 0.14, 0.04, COPING - 0.14))]);
            }
            _ => {
                let white = self.f.resolved_form() == BarrierForm::Picket && h < 1.35;
                k.paint(shade(self.skin.wood, 0.9), if white { S::Paint } else { S::Timber }, if white { 0.6 } else { 0.1 })
                    .boxes(&[(Vec3::new(0.0, (h - CAP) * 0.5, -0.03), Vec3::new(0.1, h - CAP, 0.1)), (Vec3::new(0.0, h - CAP * 0.25, -0.03), Vec3::new(0.13, 0.03, 0.13))])
                    .turn(Vec3::new(0.0, h, -0.03), Vec3::Y, &[(0.07, 0.0), (0.0, 0.04)], 4);
            }
        }
    }

    pub fn gate(&self, l: &mut Layers, o: &Opening, p: MapVec2, q: MapVec2, yaw: f32, hi: f32) {
        let (height, timber, chain) = (self.f.height, self.f.material == FenceMaterial::Wood, self.form() == FenceMaterial::ChainLink);
        let mut s = Span { p, q, y0: hi, y1: (height - 0.05).max(hi + 0.3) };
        if o.kind == OpeningKind::Gate && hi >= height - CAP - 0.05 {
            let ((sn, cs), dx, dy) = (sim::map::GATE_SWING.sin_cos(), q.x - p.x, q.y - p.y);
            s = Span { p, q: MapVec2::new(p.x + dx * cs - dy * sn, p.y + dx * sn + dy * cs), y0: 0.05, y1: height - 0.05 };
        } else if o.kind != OpeningKind::Gate {
            s.q = MapVec2::new(p.x + yaw.cos() * s.len(), p.y + yaw.sin() * s.len());
        }
        let (len, y0, y1) = (s.len() - 0.04, s.y0, s.y1);
        let mut k = s.kit(&mut l.solid);
        if timber {
            let pointed = self.f.resolved_form() == BarrierForm::Picket && height < 1.35;
            let m = (len / 0.12).round().max(2.0) as i32;
            for j in 0..m {
                self.board(&mut k, ((j as f32 + 0.5) / m as f32 - 0.5) * len, y0, y1, if pointed { 0.085 } else { len / m as f32 * 0.97 }, 0.0, pointed);
            }
            let rise = y1 - y0 - 0.38;
            k.paint(shade(self.skin.wood, 0.85), if pointed { S::Paint } else { S::Timber }, if pointed { 0.6 } else { 0.9 })
                .boxes(&[(Vec3::new(0.0, y0 + 0.14, -0.03), Vec3::new(len, 0.09, 0.035)), (Vec3::new(0.0, y1 - 0.16, -0.03), Vec3::new(len, 0.09, 0.035))])
                .turned(Vec3::new(0.0, (y0 + y1) * 0.5 - 0.01, -0.03), Vec3::new(len.hypot(rise) * 0.94, 0.08, 0.03), Quat::from_rotation_z(rise.atan2(len)))
                .paint(candy(26, 27, 28), S::Paint, 0.5)
                .boxes(&[(Vec3::new(-len * 0.36, y0 + 0.14, 0.016), Vec3::new(len * 0.28, 0.04, 0.008)), (Vec3::new(-len * 0.36, y1 - 0.16, 0.016), Vec3::new(len * 0.28, 0.04, 0.008)), (Vec3::new(len * 0.46, (y0 + y1) * 0.55, 0.02), Vec3::new(0.03, 0.12, 0.02))])
                .rod(Vec3::new(len * 0.42, (y0 + y1) * 0.55, 0.03), Vec3::new(len * 0.5, (y0 + y1) * 0.55, 0.03), 0.01);
            return;
        }
        let (col, surface, v) = if chain { (STEEL, S::Galvanised, 0.0) } else { (self.skin.iron, S::Paint, 0.45) };
        k.paint(col, surface, v)
            .boxes(&[(Vec3::new(0.0, y0 + 0.05, 0.0), Vec3::new(len, 0.04, 0.035)), (Vec3::new(0.0, (y0 + y1) * 0.5, 0.0), Vec3::new(len, 0.04, 0.035)), (Vec3::new(0.0, y1 - 0.04, 0.0), Vec3::new(len, 0.04, 0.035))])
            .pair_x(len * 0.5 - 0.02, (y0 + y1) * 0.5, 0.0, Vec3::new(0.04, y1 - y0, 0.04));
        if chain {
            return chain_sheet(&mut l.leaf, &k, len, y0, y1);
        }
        let bars = (len / 0.12) as i32;
        for j in 0..bars {
            let x = ((j as f32 + 0.5) / bars as f32 - 0.5) * len;
            k.boxed(Vec3::new(x, (y0 + y1) * 0.5, 0.0), Vec3::new(0.02, y1 - y0, 0.02)).turn(Vec3::new(x, y1, 0.0), Vec3::Y, &[(0.012, 0.0), (0.022, 0.035), (0.0, 0.1)], 4);
        }
    }

    pub fn is_gate(&self, o: &Opening) -> bool {
        o.kind == OpeningKind::Gate || o.kind == OpeningKind::Hole && o.width_cm() >= 90.0 && o.bottom_cm < 1.0 && matches!(self.f.material, FenceMaterial::Brick | FenceMaterial::Stone | FenceMaterial::Metal)
    }

    pub fn worn(&self, g: &mut Geo, at: Vec3, seed: u32) {
        g.paint(mix(candy(112, 90, 62), candy(128, 116, 84), unit(seed)), S::Soil, 0.0);
        let rim = |k: u32| { let a = k as f32 * 0.7854; Vec3::new(a.cos(), 0.0, a.sin()) * (0.28 + 0.12 * unit(vary(at.x + k as f32, at.z, seed))) };
        for k in 0..8 {
            g.tri(at + Vec3::Y * 0.018, at + rim(k) + Vec3::Y * 0.014, at + rim((k + 1) % 8) + Vec3::Y * 0.014, Vec3::Y);
        }
    }
}

impl LeafGeo {
    pub fn sheet(&mut self, c: &Card, at: Vec3, u: Vec3, v: Vec3, cell: f32) {
        let (nx, ny) = ((u.length() / cell).ceil() as i32, (v.length() / cell).ceil() as i32);
        for i in 0..nx {
            for j in 0..ny {
                let (s0, t0) = (i as f32 * cell / u.length(), j as f32 * cell / v.length());
                let (s1, t1) = ((s0 + cell / u.length()).min(1.0), (t0 + cell / v.length()).min(1.0));
                let (fu, fv) = ((s1 - s0) * u.length() / cell, (t1 - t0) * v.length() / cell);
                let ids = [(s0, t0, 0.0, 1.0), (s1, t0, fu, 1.0), (s1, t1, fu, 1.0 - fv), (s0, t1, 0.0, 1.0 - fv)].map(|(s, t, x, y)| self.vertex(at + u * s + v * t, [x, y], c, 0.0, 1.0));
                self.faces(ids);
            }
        }
    }
}
