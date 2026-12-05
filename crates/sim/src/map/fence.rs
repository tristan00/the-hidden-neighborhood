use super::{Source, Vec2};
use area::geom::line_length;
pub use area::{BarrierBase, BarrierForm};

#[derive(Clone, Debug, PartialEq)]
pub struct Fence {
    pub points: Vec<Vec2>,
    pub height: f32,
    pub material: FenceMaterial,
    pub form: Option<BarrierForm>,
    pub colour: Option<[u8; 3]>,
    pub base: Option<BarrierBase>,
    pub top_width_cm: f32,
    pub see_through_cm: f32,
    pub source: Source,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FenceMaterial {
    Wood,
    Metal,
    ChainLink,
    Brick,
    Stone,
    Hedge,
    GuardRail,
    TrafficBarrier,
}

impl FenceMaterial {
    pub fn default_top_width_cm(self) -> f32 {
        match self {
            FenceMaterial::Wood => 9.0,
            FenceMaterial::Brick | FenceMaterial::Stone => 22.0,
            FenceMaterial::Metal => 3.0,
            FenceMaterial::ChainLink => 5.5,
            FenceMaterial::Hedge => 16.0,
            FenceMaterial::GuardRail => 8.0,
            FenceMaterial::TrafficBarrier => 24.0,
        }
    }

    pub fn default_see_through_cm(self) -> f32 {
        match self {
            FenceMaterial::ChainLink => 5.0,
            FenceMaterial::Metal => 11.0,
            _ => 0.0,
        }
    }
}

impl From<area::BarrierMaterial> for FenceMaterial {
    fn from(material: area::BarrierMaterial) -> Self {
        match material {
            area::BarrierMaterial::Wood => Self::Wood,
            area::BarrierMaterial::Metal => Self::Metal,
            area::BarrierMaterial::ChainLink => Self::ChainLink,
            area::BarrierMaterial::Brick => Self::Brick,
            area::BarrierMaterial::Stone => Self::Stone,
        }
    }
}

impl Fence {
    pub fn post_spacing(&self) -> f32 {
        match self.material {
            FenceMaterial::Brick | FenceMaterial::Stone if self.height < 1.2 => f32::MAX,
            FenceMaterial::Brick | FenceMaterial::Stone | FenceMaterial::ChainLink => 3.0,
            _ => 2.0,
        }
    }

    pub fn resolved_form(&self) -> BarrierForm {
        self.form.unwrap_or(match self.material {
            FenceMaterial::ChainLink => BarrierForm::ChainLink,
            FenceMaterial::Metal => BarrierForm::Picket,
            FenceMaterial::Wood if self.height < 1.5 || self.see_through_cm > 0.0 => BarrierForm::Picket,
            _ => BarrierForm::Panel,
        })
    }

    pub fn horizontal_members(&self) -> Vec<(f32, f32)> {
        let bottom = self.base.map_or(0.0, |b| b.height_m);
        let top = (self.height - 0.04).max(bottom);
        match self.resolved_form() {
            BarrierForm::Rail | BarrierForm::Slat => {
                let slat = self.resolved_form() == BarrierForm::Slat;
                let count = if slat { ((top - bottom) / 0.16).ceil().max(1.0) as usize } else { 3 };
                let half = if slat { 0.055 } else { 0.06 };
                (0..count).map(|i| { let y = bottom + (top - bottom) * (i as f32 + 0.5) / count as f32; ((y - half).max(bottom), (y + half).min(top)) }).collect()
            }
            BarrierForm::Picket if self.material == FenceMaterial::Metal => vec![(bottom + 0.06, bottom + 0.10), (top - 0.08, top - 0.04)],
            BarrierForm::Picket => [bottom + 0.3, bottom + (top - bottom) * 0.8].into_iter().filter(|&y| y < top).map(|y| ((y - 0.03).max(bottom), (y + 0.03).min(top))).collect(),
            _ => Vec::new(),
        }
    }

    pub fn upper_gap_cm(&self) -> f32 {
        match self.resolved_form() {
            BarrierForm::Panel => 0.0,
            BarrierForm::ChainLink => if self.see_through_cm > 0.0 { self.see_through_cm } else { 5.0 },
            BarrierForm::Picket => if self.see_through_cm > 0.0 { self.see_through_cm } else if self.material == FenceMaterial::Metal { 10.8 } else { 13.0 },
            _ => (self.points.windows(2).map(|s| s[0].dist(s[1])).fold(0.0, f32::max).min(2.0) - 0.1).max(0.0) * 100.0,
        }
    }

    pub fn aperture_bands(&self) -> Vec<(f32, f32, f32)> {
        let width = self.upper_gap_cm();
        let bottom = self.base.map_or(0.0, |b| b.height_m);
        let top = (self.height - 0.04).max(bottom);
        if width <= 0.0 { return Vec::new(); }
        if self.resolved_form() == BarrierForm::ChainLink {
            let height = width / 100.0;
            let rows = ((top - bottom) / (height + 0.007)).ceil().max(0.0) as usize;
            return (0..rows).map(|i| { let y = bottom + i as f32 * (height + 0.007); (y, (y + height).min(top), width) }).collect();
        }
        let mut bands = Vec::new();
        let mut y = bottom;
        for (lo, hi) in self.horizontal_members() {
            if lo > y { bands.push((y, lo, width)); }
            y = y.max(hi);
        }
        if y < top { bands.push((y, top, width)); }
        bands
    }

    pub fn material_at(&self, height_m: f32) -> FenceMaterial {
        self.base.filter(|b| height_m < b.height_m).map_or(if self.resolved_form() == BarrierForm::ChainLink { FenceMaterial::ChainLink } else { self.material }, |b| b.material.into())
    }

    pub fn new(points: Vec<Vec2>, height: f32) -> Fence {
        Fence::of(points, height, FenceMaterial::Wood)
    }

    pub fn of(points: Vec<Vec2>, height: f32, material: FenceMaterial) -> Fence {
        Fence { points, height, material, form: None, colour: None, base: None, top_width_cm: material.default_top_width_cm(), see_through_cm: material.default_see_through_cm(), source: Source::Generated }
    }

    pub fn length(&self) -> f32 {
        line_length(&self.points)
    }

    pub fn walkable_top_cm(&self) -> f32 {
        let form = self.resolved_form();
        if self.material == FenceMaterial::Wood && form == BarrierForm::Picket && self.height < 1.35 {
            5.5
        } else if matches!(form, BarrierForm::Rail | BarrierForm::Slat) {
            self.top_width_cm.min(7.0)
        } else if self.top_width_cm > 0.0 {
            self.top_width_cm
        } else {
            self.material.default_top_width_cm()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpeningKind {
    Gap,
    Hole,
    Gate,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Opening {
    pub source: Source,
    pub fence: u32,
    pub s0: f32,
    pub s1: f32,
    pub bottom_cm: f32,
    pub top_cm: f32,
    pub kind: OpeningKind,
}

impl Opening {
    pub fn human_passable(&self, fence_height_m: f32) -> bool {
        matches!(self.kind, OpeningKind::Gate | OpeningKind::Gap) && self.s1 - self.s0 >= 0.7 && self.bottom_cm < 10.0 && self.top_cm >= (fence_height_m * 100.0 - 5.0).min(175.0)
    }

    pub fn width_cm(&self) -> f32 {
        (self.s1 - self.s0) * 100.0
    }

    pub fn height_cm(&self) -> f32 {
        self.top_cm - self.bottom_cm
    }
}
