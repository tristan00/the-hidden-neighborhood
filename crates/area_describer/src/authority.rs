use crate::scene::WalkSides;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SourceKind {
    #[default]
    Default,
    Prior,
    CoarseModel,
    AerialHeuristic,
    FineModel,
    Overture,
    Mapillary,
    Osm,
    Sensor,
    Register,
}

impl SourceKind {
    pub fn is_modelled(self) -> bool {
        matches!(self, Self::Prior | Self::CoarseModel | Self::AerialHeuristic | Self::FineModel)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Attr {
    RoadWidth,
    Sidewalk,
    RoadMeta,
    BuildingHeight,
    BuildingStoreys,
    RoofShape,
    RoofMaterial,
    BuildingWall,
    BuildingStyle,
    BuildingYear,
    BuildingGarage,
    BuildingBasement,
    BuildingUnits,
    BuildingFrame,
    BuildingPurpose,
    BuildingSolar,
    Surface,
    Geometry,
}

pub fn rank(source: SourceKind, attr: Attr) -> u8 {
    use SourceKind::*;
    let order: &[SourceKind] = match attr {
        Attr::BuildingHeight | Attr::RoofShape => &[Register, Osm, Sensor, Overture, FineModel, AerialHeuristic, CoarseModel, Prior],
        Attr::BuildingStoreys
        | Attr::BuildingWall
        | Attr::RoofMaterial
        | Attr::BuildingStyle
        | Attr::BuildingYear
        | Attr::BuildingGarage
        | Attr::BuildingBasement
        | Attr::BuildingUnits
        | Attr::BuildingFrame
        | Attr::BuildingPurpose => &[Register, Osm, Overture, Sensor, FineModel, AerialHeuristic, CoarseModel, Prior],
        Attr::BuildingSolar => &[Register, Osm, FineModel, CoarseModel, Prior],
        Attr::RoadWidth | Attr::Sidewalk => &[Register, Osm, Sensor, FineModel, AerialHeuristic, CoarseModel, Prior],
        Attr::RoadMeta => &[Osm, Register, Overture, Mapillary, Prior],
        Attr::Surface => &[Register, Osm, FineModel, AerialHeuristic, CoarseModel, Prior],
        Attr::Geometry => &[Register, Sensor, Osm, Mapillary, Overture, FineModel, CoarseModel, AerialHeuristic, Prior],
    };
    order.iter().position(|&s| s == source).map_or(0, |i| (order.len() - i) as u8)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Claim<T> {
    pub value: Option<T>,
    pub source: SourceKind,
}

impl<T> Default for Claim<T> {
    fn default() -> Self {
        Self { value: None, source: SourceKind::Default }
    }
}

impl<T> Claim<T> {
    pub fn known(source: SourceKind, value: T) -> Self {
        Self { value: Some(value), source }
    }

    pub fn from_opt(source: SourceKind, value: Option<T>) -> Self {
        match value {
            Some(v) => Self { value: Some(v), source },
            None => Self::default(),
        }
    }

    pub fn can_set(&self, attr: Attr, source: SourceKind) -> bool {
        self.value.is_none() || rank(source, attr) >= rank(self.source, attr)
    }

    pub fn set(&mut self, attr: Attr, source: SourceKind, value: T) -> bool {
        if self.value.is_none() || rank(source, attr) > rank(self.source, attr) {
            self.value = Some(value);
            self.source = source;
            true
        } else {
            false
        }
    }

    pub fn update(&mut self, attr: Attr, source: SourceKind, value: T) -> bool {
        if self.can_set(attr, source) {
            self.value = Some(value);
            self.source = source;
            true
        } else {
            false
        }
    }

    pub fn is_known(&self) -> bool {
        self.value.is_some()
    }

    pub fn is_modelled(&self) -> bool {
        self.value.is_some() && self.source.is_modelled()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SidewalkClaim {
    Present { walk_m: Option<f32>, verge_m: Option<f32>, sides: WalkSides },
    SeparatePaths,
    Absent,
}

impl Claim<SidewalkClaim> {
    pub fn apply_sidewalk(&mut self, source: SourceKind, next: SidewalkClaim) -> bool {
        let r_new = rank(source, Attr::Sidewalk);
        let r_old = if self.value.is_some() { rank(self.source, Attr::Sidewalk) } else { 0 };
        if r_new > r_old || (r_new == r_old && matches!(next, SidewalkClaim::SeparatePaths) && !matches!(self.value, Some(SidewalkClaim::SeparatePaths))) {
            self.value = Some(next);
            self.source = source;
            return true;
        }
        if let (Some(SidewalkClaim::Present { walk_m, verge_m, sides }), SidewalkClaim::Present { walk_m: nw, verge_m: nv, sides: _ }) = (&mut self.value, next) {
            let mut changed = false;
            if walk_m.is_none() && nw.is_some() {
                *walk_m = nw;
                changed = true;
            }
            if verge_m.is_none() && nv.is_some() {
                *verge_m = nv;
                changed = true;
            }
            let _ = sides;
            return changed;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn higher_authority_overrides_lower_and_lower_cannot_clobber_higher() {
        let mut c = Claim::default();
        assert!(c.set(Attr::BuildingWall, SourceKind::Prior, "wood"));
        assert!(c.is_modelled());
        assert!(c.set(Attr::BuildingWall, SourceKind::Osm, "brick"));
        assert!(!c.is_modelled());
        assert_eq!(c.value, Some("brick"));
        assert!(!c.set(Attr::BuildingWall, SourceKind::FineModel, "stone"));
        assert_eq!(c.value, Some("brick"));
        assert!(c.set(Attr::BuildingWall, SourceKind::Register, "plaster"));
        assert_eq!(c.value, Some("plaster"));
    }

    #[test]
    fn sidewalk_presence_from_osm_refines_width_without_allowing_model_to_erase_it() {
        let mut c: Claim<SidewalkClaim> = Claim::default();
        assert!(c.apply_sidewalk(SourceKind::Osm, SidewalkClaim::Present { walk_m: None, verge_m: None, sides: WalkSides::Left }));
        assert!(!c.apply_sidewalk(SourceKind::Prior, SidewalkClaim::Absent));
        assert!(c.apply_sidewalk(SourceKind::FineModel, SidewalkClaim::Present { walk_m: Some(1.8), verge_m: Some(0.5), sides: WalkSides::Both }));
        assert_eq!(c.value, Some(SidewalkClaim::Present { walk_m: Some(1.8), verge_m: Some(0.5), sides: WalkSides::Left }));
        assert!(!c.is_modelled());
    }

    #[test]
    fn separate_osm_paths_override_modelled_sidewalk_and_block_prior() {
        let mut c: Claim<SidewalkClaim> = Claim::default();
        assert!(c.apply_sidewalk(SourceKind::FineModel, SidewalkClaim::Present { walk_m: Some(1.5), verge_m: Some(0.0), sides: WalkSides::Both }));
        assert!(c.apply_sidewalk(SourceKind::Osm, SidewalkClaim::SeparatePaths));
        assert!(!c.apply_sidewalk(SourceKind::Prior, SidewalkClaim::Absent));
        assert_eq!(c.value, Some(SidewalkClaim::SeparatePaths));
        assert!(!c.is_modelled());
    }

    #[test]
    fn aerial_heuristic_is_modelled_and_osm_separate_paths_override_osm_present() {
        assert!(SourceKind::AerialHeuristic.is_modelled());
        assert!(Claim::known(SourceKind::AerialHeuristic, 7.0f32).is_modelled());
        let mut c: Claim<SidewalkClaim> = Claim::default();
        assert!(c.apply_sidewalk(SourceKind::Osm, SidewalkClaim::Present { walk_m: Some(1.5), verge_m: None, sides: WalkSides::Both }));
        assert!(c.apply_sidewalk(SourceKind::Osm, SidewalkClaim::SeparatePaths));
        assert_eq!(c.value, Some(SidewalkClaim::SeparatePaths));
        assert!(!c.apply_sidewalk(SourceKind::Osm, SidewalkClaim::Present { walk_m: Some(1.5), verge_m: None, sides: WalkSides::Both }));
    }
}
