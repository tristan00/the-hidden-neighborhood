use crate::Ctx;
use map::gx::P;
use map::ledger::Ledger;
use map::schema::{Fabric, Map};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    LocalNeighbour,
    SiteObservedDist,
    FabricPrior,
    GlobalDefault,
}

impl Tier {
    pub fn as_str(self) -> &'static str {
        match self {
            Tier::LocalNeighbour => "local_neighbour",
            Tier::SiteObservedDist => "site_observed_dist",
            Tier::FabricPrior => "fabric_prior",
            Tier::GlobalDefault => "global_default",
        }
    }

    pub fn fallback_reason(self) -> Option<&'static str> {
        match self {
            Tier::LocalNeighbour | Tier::SiteObservedDist => None,
            Tier::FabricPrior => Some("fabric_prior"),
            Tier::GlobalDefault => Some("global_default"),
        }
    }
}

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct TierCounts {
    pub local_neighbour: usize,
    pub site_observed_dist: usize,
    pub fabric_prior: usize,
    pub global_default: usize,
}

impl TierCounts {
    pub fn add(&mut self, tier: Tier, n: usize) {
        match tier {
            Tier::LocalNeighbour => self.local_neighbour += n,
            Tier::SiteObservedDist => self.site_observed_dist += n,
            Tier::FabricPrior => self.fabric_prior += n,
            Tier::GlobalDefault => self.global_default += n,
        }
    }

    pub fn total(&self) -> usize {
        self.local_neighbour + self.site_observed_dist + self.fabric_prior + self.global_default
    }

    pub fn shares(&self) -> BTreeMap<&'static str, f64> {
        let tot = self.total();
        let share = |v: usize| if tot == 0 { 0.0 } else { (v as f64 / tot as f64 * 10_000.0).round() / 10_000.0 };
        let mut out = BTreeMap::new();
        out.insert("local_neighbour", share(self.local_neighbour));
        out.insert("site_observed_dist", share(self.site_observed_dist));
        out.insert("fabric_prior", share(self.fabric_prior));
        out.insert("global_default", share(self.global_default));
        out
    }
}

pub fn record_provenance(ledger: &mut Ledger, layer: &str, metric: &str, tier: Tier, count: usize) {
    if count == 0 {
        return;
    }
    let path_id = format!("fill/{layer}/{metric}/{}", tier.as_str());
    let reason = tier.fallback_reason();
    ledger.record_path("fill", &path_id, reason);

    let root = ledger
        .output
        .entry("fill_provenance".into())
        .or_insert_with(|| json!({ "tiers": {}, "total": 0, "shares": {}, "by_layer": {} }));
    let Some(root_obj) = root.as_object_mut() else { return };
    let tier_key = tier.as_str();
    let tiers = root_obj.entry("tiers").or_insert_with(|| json!({})).as_object_mut();
    if let Some(tmap) = tiers {
        let cur = tmap.get(tier_key).and_then(Value::as_u64).unwrap_or(0);
        tmap.insert(tier_key.into(), json!(cur + count as u64));
    }
    let prev_tot = root_obj.get("total").and_then(Value::as_u64).unwrap_or(0);
    root_obj.insert("total".into(), json!(prev_tot + count as u64));

    if let Some(by_layer) = root_obj.entry("by_layer").or_insert_with(|| json!({})).as_object_mut() {
        let lobj = by_layer
            .entry(layer.to_string())
            .or_insert_with(|| json!({ "tiers": {}, "total": 0, "metrics": {} }));
        if let Some(lm) = lobj.as_object_mut() {
            let ltot = lm.get("total").and_then(Value::as_u64).unwrap_or(0);
            lm.insert("total".into(), json!(ltot + count as u64));
            if let Some(ltiers) = lm.entry("tiers").or_insert_with(|| json!({})).as_object_mut() {
                let c = ltiers.get(tier_key).and_then(Value::as_u64).unwrap_or(0);
                ltiers.insert(tier_key.into(), json!(c + count as u64));
            }
            if let Some(metrics) = lm.entry("metrics").or_insert_with(|| json!({})).as_object_mut() {
                let mobj = metrics.entry(metric.to_string()).or_insert_with(|| json!({}));
                if let Some(mm) = mobj.as_object_mut() {
                    let c = mm.get(tier_key).and_then(Value::as_u64).unwrap_or(0);
                    mm.insert(tier_key.into(), json!(c + count as u64));
                }
            }
        }
    }
}

pub fn finalize_provenance(ledger: &mut Ledger) {
    let Some(root) = ledger.output.get_mut("fill_provenance").and_then(Value::as_object_mut) else {
        return;
    };
    let tot = root.get("total").and_then(Value::as_u64).unwrap_or(0);
    let mut shares = serde_json::Map::new();
    for k in ["local_neighbour", "site_observed_dist", "fabric_prior", "global_default"] {
        let v = root.get("tiers").and_then(|t| t.get(k)).and_then(Value::as_u64).unwrap_or(0);
        let s = if tot == 0 { 0.0 } else { (v as f64 / tot as f64 * 10_000.0).round() / 10_000.0 };
        shares.insert(k.into(), json!(s));
    }
    root.insert("shares".into(), Value::Object(shares));
    if let Some(by_layer) = root.get_mut("by_layer").and_then(Value::as_object_mut) {
        for lval in by_layer.values_mut() {
            if let Some(lm) = lval.as_object_mut() {
                let ltot = lm.get("total").and_then(Value::as_u64).unwrap_or(0);
                let mut lshares = serde_json::Map::new();
                for k in ["local_neighbour", "site_observed_dist", "fabric_prior", "global_default"] {
                    let v = lm.get("tiers").and_then(|t| t.get(k)).and_then(Value::as_u64).unwrap_or(0);
                    let s = if ltot == 0 { 0.0 } else { (v as f64 / ltot as f64 * 10_000.0).round() / 10_000.0 };
                    lshares.insert(k.into(), json!(s));
                }
                lm.insert("shares".into(), Value::Object(lshares));
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct EnvSignals {
    pub soil_cfvo: Option<f64>,
    pub soil_bdod: Option<f64>,
    pub soil_nitrogen: Option<f64>,
    pub soil_phh2o: Option<f64>,
    pub soil_clay: Option<f64>,
    pub soil_sand: Option<f64>,
    pub soil_silt: Option<f64>,
    pub soil_soc: Option<f64>,
    pub lidar_mid_veg: Option<f64>,
    pub wood_prof: [Option<f64>; 7],
    pub cars_per_household: Option<f64>,
    pub no_car_share: Option<f64>,
    pub two_cars_share: Option<f64>,
    pub vacancy_share: Option<f64>,
    pub children_share: Option<f64>,
    pub seniors_share: Option<f64>,
    pub dwelling_m2: Option<f64>,
    pub social_share: Option<f64>,
    pub zoning_far_pct: Option<f64>,
    pub zoning_bcr_pct: Option<f64>,
    pub humidity_pct: Option<f64>,
    pub frost_days: Option<f64>,
    pub precip_mm: Option<f64>,
    pub freezing_months: usize,
    pub nightlights_luma: Option<f64>,
    pub phenology_green: Option<f64>,
    pub fabric: Fabric,
}

impl EnvSignals {
    pub fn from_map(m: &Map) -> Self {
        let r = |k: &str| m.meta.rates.get(k).map(|(v, _)| *v).filter(|v| v.is_finite());
        let frost_m = m.season.as_ref().map(|s| s.freezing_months.len()).unwrap_or(0);
        let precip_mm = m.season.as_ref().and_then(|s| s.precip_mm).filter(|v| v.is_finite());
        EnvSignals {
            soil_cfvo: r("soil_cfvo"),
            soil_bdod: r("soil_bdod"),
            soil_nitrogen: r("soil_nitrogen"),
            soil_phh2o: r("soil_phh2o"),
            soil_clay: r("soil_clay"),
            soil_sand: r("soil_sand"),
            soil_silt: r("soil_silt"),
            soil_soc: r("soil_soc"),
            lidar_mid_veg: r("lidar_mid_veg"),
            wood_prof: [
                r("wood_understory_prof0"),
                r("wood_understory_prof1"),
                r("wood_understory_prof2"),
                r("wood_understory_prof3"),
                r("wood_understory_prof4"),
                r("wood_understory_prof5"),
                r("wood_understory_prof6"),
            ],
            cars_per_household: r("cars_per_household"),
            no_car_share: r("no_car_share"),
            two_cars_share: r("two_cars_share"),
            vacancy_share: r("vacancy_share"),
            children_share: r("children_share"),
            seniors_share: r("seniors_share"),
            dwelling_m2: r("dwelling_m2"),
            social_share: r("social_share"),
            zoning_far_pct: r("zoning_far_pct"),
            zoning_bcr_pct: r("zoning_bcr_pct"),
            humidity_pct: r("climate_humidity_pct"),
            frost_days: r("climate_frost_days"),
            precip_mm,
            freezing_months: frost_m,
            nightlights_luma: r("nightlights_luma_built").or_else(|| r("nightlights_luma")),
            phenology_green: r("phenology_green_vegetated").or_else(|| r("phenology_green")),
            fabric: m.meta.fabric.clone(),
        }
    }

    pub fn from_ctx(c: &Ctx) -> Self {
        Self::from_map(c.map)
    }

    pub fn cfvo_share(&self) -> Option<f64> {
        self.soil_cfvo.map(|v| (v / 1000.0).clamp(0.0, 1.0))
    }

    pub fn clay_share(&self) -> Option<f64> {
        self.soil_clay.map(|v| (v / 1000.0).clamp(0.0, 1.0))
    }

    pub fn sand_share(&self) -> Option<f64> {
        self.soil_sand.map(|v| (v / 1000.0).clamp(0.0, 1.0))
    }

    pub fn silt_share(&self) -> Option<f64> {
        self.soil_silt.map(|v| (v / 1000.0).clamp(0.0, 1.0))
    }

    pub fn bulk_density(&self) -> Option<f64> {
        self.soil_bdod.map(|v| (v / 100.0).clamp(0.5, 2.5))
    }

    pub fn ph(&self) -> Option<f64> {
        self.soil_phh2o.map(|v| (v / 10.0).clamp(3.0, 10.0))
    }

    pub fn soc_g_kg(&self) -> Option<f64> {
        self.soil_soc.map(|v| (v / 10.0).clamp(0.0, 300.0))
    }

    pub fn nitrogen_g_kg(&self) -> Option<f64> {
        self.soil_nitrogen.map(|v| (v / 100.0).clamp(0.0, 30.0))
    }

    pub fn has_soil(&self) -> bool {
        self.soil_cfvo.is_some()
            || self.soil_clay.is_some()
            || self.soil_sand.is_some()
            || self.soil_soc.is_some()
            || self.soil_bdod.is_some()
            || self.soil_phh2o.is_some()
            || self.soil_nitrogen.is_some()
    }

    pub fn soil_surface_material(&self) -> Option<&'static str> {
        if !self.has_soil() {
            return None;
        }
        if self.cfvo_share().is_some_and(|v| v >= 0.22) {
            return Some("gravel");
        }
        if self.sand_share().is_some_and(|v| v >= 0.62) {
            return Some("sand");
        }
        if self.clay_share().is_some_and(|v| v >= 0.35) {
            return Some("clay");
        }
        if self.soc_g_kg().is_some_and(|v| v >= 20.0) || self.silt_share().is_some_and(|v| v >= 0.40) || self.bulk_density().is_some() {
            return Some("soil");
        }
        None
    }

    pub fn bare_open_ground_kind(&self) -> &'static str {
        let arid = self.fabric.climate_biome.as_deref() == Some("arid");
        let low_green = self.phenology_green.is_some_and(|g| g < 0.05);
        if self.cfvo_share().is_some_and(|v| v >= 0.25) && (arid || low_green || self.soc_g_kg().is_some_and(|s| s < 14.0)) {
            return "gravel";
        }
        if self.sand_share().is_some_and(|v| v >= 0.72) && (arid || low_green) {
            return "sand";
        }
        if arid && self.phenology_green.is_none_or(|g| g < 0.12) {
            return "bare";
        }
        "grass"
    }

    pub fn puddle_propensity(&self) -> f64 {
        let mut mul = 1.0;
        if let Some(clay) = self.clay_share() {
            mul *= 0.75 + clay * 1.5;
        }
        if let Some(sand) = self.sand_share() {
            mul *= (1.30 - sand * 0.85).clamp(0.35, 1.35);
        }
        if let Some(cfvo) = self.cfvo_share() {
            mul *= (1.05 - cfvo * 0.65).clamp(0.45, 1.1);
        }
        if let Some(hum) = self.humidity_pct {
            mul *= (0.45 + hum / 100.0).clamp(0.35, 1.45);
        }
        if self.fabric.climate_biome.as_deref() == Some("arid") {
            mul *= 0.25;
        }
        mul.clamp(0.15, 2.2)
    }

    pub fn understory_density(&self) -> Option<f64> {
        let mut sum = 0.0;
        let mut cnt = 0usize;
        for v in self.wood_prof.iter().flatten() {
            sum += *v;
            cnt += 1;
        }
        let prof_mean = (cnt > 0).then(|| sum / cnt as f64);
        match (prof_mean, self.lidar_mid_veg) {
            (Some(pm), Some(mv)) => Some((0.6 * pm + 0.4 * mv).clamp(0.0, 1.0)),
            (Some(pm), None) => Some(pm.clamp(0.0, 1.0)),
            (None, Some(mv)) => Some(mv.clamp(0.0, 1.0)),
            (None, None) => None,
        }
    }

    pub fn car_density_scale(&self) -> f64 {
        let mut mul = 1.0;
        if let Some(cph) = self.cars_per_household {
            mul *= (0.35 + 0.65 * (cph / 1.1)).clamp(0.20, 1.75);
        } else if let (Some(nc), Some(tc)) = (self.no_car_share, self.two_cars_share) {
            let implied = (1.0 - nc) + tc;
            mul *= (0.35 + 0.65 * (implied / 1.1)).clamp(0.20, 1.75);
        } else if let Some(nc) = self.no_car_share {
            mul *= (1.25 - nc * 0.95).clamp(0.20, 1.35);
        }
        mul
    }

    pub fn family_prop_scale(&self) -> f64 {
        let mut mul = 1.0;
        if let Some(ch) = self.children_share {
            mul *= (0.45 + ch * 2.8).clamp(0.35, 1.85);
        }
        if let Some(vac) = self.vacancy_share {
            mul *= (1.0 - vac * 0.85).clamp(0.25, 1.05);
        }
        mul
    }

    pub fn senior_prop_scale(&self) -> f64 {
        match self.seniors_share {
            Some(sr) => (0.60 + sr * 2.2).clamp(0.50, 1.75),
            None => 1.0,
        }
    }

    pub fn upkeep_scale(&self) -> f64 {
        let mut mul = 1.0;
        if let Some(vac) = self.vacancy_share {
            mul *= (1.0 - vac * 0.9).clamp(0.25, 1.05);
        }
        if let Some(soc) = self.social_share {
            mul *= (1.05 - soc * 0.35).clamp(0.55, 1.05);
        }
        mul
    }

    pub fn dampness_scale(&self) -> f64 {
        let mut mul = 1.0;
        if let Some(hum) = self.humidity_pct {
            mul *= (0.40 + hum / 95.0).clamp(0.30, 1.65);
        }
        if let Some(p) = self.precip_mm {
            mul *= (0.60 + p / 1500.0).clamp(0.45, 1.55);
        }
        if let Some(ph) = self.ph() {
            if ph < 5.8 {
                mul *= 1.25;
            }
        }
        mul.clamp(0.25, 2.2)
    }

    pub fn frost_severity(&self) -> f64 {
        if let Some(fd) = self.frost_days {
            (fd / 30.0).clamp(0.0, 2.5)
        } else {
            (self.freezing_months as f64 / 3.0).clamp(0.0, 2.0)
        }
    }

    pub fn lamp_spacing_scale(&self) -> f64 {
        match self.nightlights_luma {
            Some(l) if l >= 45.0 => 0.80,
            Some(l) if l >= 20.0 => 0.95,
            Some(l) if l <= 4.0 => 1.35,
            Some(l) => (1.20 - l / 100.0).clamp(0.80, 1.35),
            None => 1.0,
        }
    }

    pub fn greenness_scale(&self) -> f64 {
        let mut mul = 1.0;
        if let Some(g) = self.phenology_green {
            mul *= (0.65 + g * 1.8).clamp(0.35, 1.65);
        }
        if let Some(n) = self.nitrogen_g_kg() {
            mul *= (0.75 + n / 5.0).clamp(0.65, 1.45);
        }
        mul.clamp(0.35, 1.9)
    }

    pub fn zoning_levels_at(&self, c: &Ctx, p: P) -> Option<(f64, Tier)> {
        if let Some(area) = c.area {
            let pt = geo::Point(p);
            for lu in &area.landuse {
                if let (Some(far), Some(bcr)) = (lu.far_pct, lu.bcr_pct) {
                    if far > 0.0 && bcr > 0.0 {
                        let poly = map::gx::poly_of(&lu.rings);
                        if geo::Contains::contains(&poly, &pt) {
                            return Some(((far / bcr).round().clamp(1.0, 40.0), Tier::SiteObservedDist));
                        }
                    }
                }
            }
        }
        if let (Some(far), Some(bcr)) = (self.zoning_far_pct, self.zoning_bcr_pct) {
            if far > 0.0 && bcr > 0.0 {
                return Some(((far / bcr).round().clamp(1.0, 40.0), Tier::SiteObservedDist));
            }
        }
        None
    }
}
