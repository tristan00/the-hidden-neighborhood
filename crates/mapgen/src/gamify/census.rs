#[derive(Clone, Debug)]
pub struct Census {
    pub code: String,
    pub source: String,
    pub size: [f32; 5],
    pub mean_size: f32,
    pub children: f32,
    pub senior: f32,
    pub dogs: f32,
    pub cats: f32,
    pub no_car: f32,
    pub second_car: f32,
}

fn default_census() -> Census {
    Census {
        code: "GLOBAL".into(),
        source: "neutral default".into(),
        size: [0.30, 0.33, 0.16, 0.13, 0.08],
        mean_size: 2.4,
        children: 0.28,
        senior: 0.25,
        dogs: 0.25,
        cats: 0.25,
        no_car: 0.22,
        second_car: 0.30,
    }
}

pub fn from_demographics(d: Option<&area::Demographics>) -> Census {
    let base = default_census();
    let Some(d) = d else { return base };
    if !d.mean_size.is_finite() || d.mean_size <= 0.0 {
        return base;
    }
    let size = d
        .size
        .and_then(|raw| {
            let sum: f32 = raw.iter().copied().filter(|x| x.is_finite() && *x >= 0.0).sum();
            (sum > 0.0).then(|| raw.map(|x| x.max(0.0) / sum))
        })
        .unwrap_or(base.size);
    Census {
        code: base.code,
        source: d.source.clone(),
        size,
        mean_size: d.mean_size,
        children: d.children.map_or(base.children, |v| v.clamp(0.0, 0.95)),
        senior: d.senior.map_or(base.senior, |v| v.clamp(0.0, 0.95)),
        dogs: base.dogs,
        cats: base.cats,
        no_car: d.no_car.map_or(base.no_car, |v| v.clamp(0.0, 0.95)),
        second_car: d.second_car.map_or(base.second_car, |v| v.clamp(0.0, 0.95)),
    }
}
