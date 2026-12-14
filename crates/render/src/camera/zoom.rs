//! Zoom (GAM303): the mouse wheel narrows the view on foot and in flight (the field of view divided
//! by the zoom) and in third person brings the camera nearer the walker (its follow distance
//! divided by it), between the least and most zoom of defs/render/camera.toml [zoom].

use crate::defs::Defs;
use bevy::input::mouse::AccumulatedMouseScroll;
use bevy::prelude::*;
use serde::Deserialize;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct ZoomDef {
    /// least and most zoom, and the factor one wheel step changes it by
    pub range: [f64; 2],
    pub step: f64,
}

#[derive(Resource)]
pub struct Zoom(pub f64);

impl Default for Zoom {
    fn default() -> Self {
        Zoom(1.0)
    }
}

/// the zoom after `steps` wheel steps (up zooms in)
pub fn after(z: f64, steps: f64, d: &ZoomDef) -> f64 {
    (z * d.step.powf(steps)).clamp(d.range[0], d.range[1])
}

pub fn wheel(scroll: Res<AccumulatedMouseScroll>, defs: Res<Defs>, mut zoom: ResMut<Zoom>) {
    if scroll.delta.y != 0.0 {
        zoom.0 = after(zoom.0, scroll.delta.y.signum() as f64, &defs.camera.zoom);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wheel_zooms_within_its_range() {
        let d = ZoomDef { range: [1.0, 4.0], step: 1.25 };
        assert!((after(1.0, 1.0, &d) - 1.25).abs() < 1e-12);
        assert_eq!(after(1.0, -1.0, &d), 1.0);
        assert_eq!(after(3.9, 3.0, &d), 4.0);
    }
}
