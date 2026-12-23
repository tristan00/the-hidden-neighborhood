use map::schema::Tree;
use render_plants::Season;

pub fn place_hash(p: [f64; 2], salt: f64) -> f64 {
    let v = (p[0] + p[1] * salt).sin() * salt.powi(4);
    v - v.floor()
}

pub fn tree_model_key(t: &Tree, season: Season, salt: f64) -> &'static str {
    let form = t.form.to_ascii_lowercase();
    let leaf = t.leaf.to_ascii_lowercase();
    let sp = format!("{} {}", t.genus, t.species).to_ascii_lowercase();
    let h = place_hash(t.p, salt);
    let pick2 = |a: &'static str, b: &'static str| if h < 0.5 { a } else { b };

    if form == "saguaro" || sp.contains("saguaro") || sp.contains("carnegiea") {
        return "flora/tree_saguaro_0";
    }
    if form == "agave" || sp.contains("agave") || sp.contains("yucca") {
        return "flora/tree_agave_0";
    }
    if form == "fan_palm"
        || sp.contains("washingtonia")
        || sp.contains("sabal")
        || sp.contains("trachycarpus")
        || sp.contains("chamaerops")
        || sp.contains("livistona")
    {
        return "flora/tree_fan_palm_0";
    }
    if form == "palm" || leaf == "palm" || sp.contains("palm") || sp.contains("phoenix") || sp.contains("cocos") || sp.contains("roystonea") {
        return "flora/tree_palm_0";
    }
    if (form == "blossom" && season.bloom > 0.20)
        || (season.bloom > 0.20
            && (sp.contains("prunus") || sp.contains("cherry") || sp.contains("magnolia") || sp.contains("malus") || sp.contains("pyrus")))
    {
        return "flora/tree_blossom_0";
    }
    if form == "weeping" || sp.contains("salix") || sp.contains("willow") || sp.contains("weeping") {
        return "flora/tree_weeping_0";
    }
    if t.form_from == "fill/complete" && form == "round" && leaf == "broadleaved" && sp.trim().is_empty() {
        let slender = t.crown / t.height.max(0.1);
        if t.crown_base > t.height * 0.38 && slender < 0.82 {
            return "flora/tree_vase_0";
        }
    }
    if form == "columnar" || form == "fastigiate" || sp.contains("cupressus") || sp.contains("cypress") || sp.contains("lombardy") {
        return "flora/tree_columnar_0";
    }
    if form == "eucalyptus"
        || sp.contains("eucalyptus")
        || sp.contains("corymbia")
        || sp.contains("angophora")
        || sp.contains("melaleuca")
    {
        return "flora/tree_eucalyptus_0";
    }
    if form == "casuarina"
        || sp.contains("casuarina")
        || sp.contains("allocasuarina")
        || sp.contains("sheoak")
        || sp.contains("she-oak")
    {
        return "flora/tree_casuarina_0";
    }
    if form == "conical"
        || form == "pyramidal"
        || leaf == "needleleaved"
        || leaf == "needle"
        || sp.contains("pinus")
        || sp.contains("picea")
        || sp.contains("abies")
        || sp.contains("cedrus")
        || sp.contains("thuja")
        || sp.contains("sequoia")
        || sp.contains("pseudotsuga")
        || sp.contains("larix")
        || sp.contains("tsuga")
    {
        return pick2("flora/tree_conical_0", "flora/tree_conical_1");
    }
    if form == "vase" || sp.contains("ulmus") || sp.contains("elm") || sp.contains("zelkova") {
        return "flora/tree_vase_0";
    }
    if form == "spreading"
        || form == "broad"
        || form == "umbrella"
        || t.crown > t.height * 0.85
        || sp.contains("quercus")
        || sp.contains("oak")
        || sp.contains("platanus")
        || sp.contains("fagus")
        || sp.contains("ficus")
    {
        return pick2("flora/tree_spreading_0", "flora/tree_spreading_1");
    }
    pick2("flora/tree_round_0", "flora/tree_round_1")
}

pub fn is_deciduous(t: &Tree, model_key: &str) -> bool {
    match t.leaf_cycle.to_ascii_lowercase().as_str() {
        "evergreen" => return false,
        "deciduous" if t.genus.eq_ignore_ascii_case("larix") || !matches!(model_key,
            "flora/tree_eucalyptus_0" | "flora/tree_casuarina_0" | "flora/tree_palm_0" |
            "flora/tree_fan_palm_0" | "flora/tree_agave_0" | "flora/tree_saguaro_0") => return true,
        _ => {}
    }
    if matches!(
        model_key,
        "flora/tree_conical_0"
            | "flora/tree_conical_1"
            | "flora/tree_columnar_0"
            | "flora/tree_eucalyptus_0"
            | "flora/tree_casuarina_0"
            | "flora/tree_palm_0"
            | "flora/tree_fan_palm_0"
            | "flora/tree_agave_0"
            | "flora/tree_saguaro_0"
    ) {
        return false;
    }
    let lc = t.leaf_cycle.to_ascii_lowercase();
    let leaf = t.leaf.to_ascii_lowercase();
    lc != "evergreen" && leaf != "needleleaved" && leaf != "needle"
}

pub fn foliage_tint(t: &Tree, model_key: &str, season: Season, salt: f64) -> Option<[u8; 3]> {
    let h = place_hash([t.p[0] + 7.1, t.p[1] - 3.7], salt);
    if model_key == "flora/tree_blossom_0" {
        return None;
    }
    if is_deciduous(t, model_key) {
        if season.turn > 0.10 {
            const AUTUMN: [[u8; 3]; 5] = [
                [220, 168, 62],
                [214, 128, 48],
                [192, 86, 44],
                [232, 192, 76],
                [172, 132, 56],
            ];
            let target = AUTUMN[(h * AUTUMN.len() as f64) as usize % AUTUMN.len()];
            let k = season.turn.clamp(0.0, 1.0);
            let blend = |b: u8| (255.0 * (1.0 - k) + b as f64 * k).round().clamp(0.0, 255.0) as u8;
            return Some([blend(target[0]), blend(target[1]), blend(target[2])]);
        }
        if season.leaf < 0.70 {
            return Some([216, 248, 178]);
        }
    }
    const TONES: [[u8; 3]; 4] = [
        [224, 232, 218],
        [242, 246, 238],
        [255, 255, 255],
        [236, 244, 214],
    ];
    Some(TONES[(h * TONES.len() as f64) as usize % TONES.len()])
}

pub fn shrub_model_key(species: &str, form: &str, p: [f64; 2], salt: f64) -> &'static str {
    let s = format!("{species} {form}").to_ascii_lowercase();
    if s.contains("fern") {
        return "flora/fern";
    }
    if s.contains("flower") || s.contains("rose") || s.contains("lavender") || s.contains("hydrangea") {
        return "flora/flower_clump";
    }
    if s.contains("bramble") || s.contains("blackberry") || s.contains("rubus") {
        return "flora/bramble";
    }
    if s.contains("spread") || s.contains("ground") || s.contains("low") {
        return "flora/shrub_spread_0";
    }
    if place_hash(p, salt) < 0.5 {
        "flora/shrub_round_0"
    } else {
        "flora/shrub_round_1"
    }
}

pub struct TreeFit {
    pub leaf_share: f32,
    pub seed: u16,
    crown: f32,
    root_flare: bool,
    lower_scale: f32,
    upper_scale: f32,
    trunk: f32,
    taper: f32,
}

impl TreeFit {
    pub fn new(t: &Tree, model: &crate::assets::LoadedModel, key: &str, scale: bevy::prelude::Vec3, season: Season, salt: f64) -> Self {
        let top = model.bounds_max.y.max(0.1);
        let crown = model.parts.iter().filter(|p| p.is_foliage)
            .map(|p| p.bounds_min.y).fold(top, f32::min).clamp(top * 0.07, top * 0.90);
        let target = if t.crown_base > 0.0 && t.crown_base < t.height && !key.contains("palm") {
            (t.crown_base as f32 / scale.y).clamp((crown * 0.52).max(top * 0.06), (crown * 2.1).min(top * 0.78))
        } else {
            crown
        };
        let nominal = match key {
            "flora/tree_round_0" | "flora/tree_round_1" | "flora/tree_blossom_0" => 0.42,
            "flora/tree_spreading_0" | "flora/tree_spreading_1" => 0.46,
            "flora/tree_vase_0" => 0.39,
            "flora/tree_weeping_0" => 0.69,
            "flora/tree_columnar_0" => 0.40,
            "flora/tree_conical_0" | "flora/tree_conical_1" => 0.40,
            _ => 0.0,
        };
        let trunk = if nominal > 0.0 && t.trunk > 0.0 {
            (t.trunk as f32 / (nominal * scale.x)).clamp(0.44, 1.55)
        } else {
            1.0
        };
        let taper = if t.profile.len() >= 3 && t.profile[0] > 0.0 {
            let fullness = t.profile[t.profile.len()-2] / t.profile[0];
            ((fullness as f32 - 0.64) * 0.47).clamp(-0.18, 0.16)
        } else { 0.0 };
        let leaf_share = if is_deciduous(t, key) {
            let leaf = season.leaf.clamp(0.0,1.0);
            if key == "flora/tree_blossom_0" { leaf.max(season.bloom) } else { leaf }
        } else { 1.0 };
        Self {
            leaf_share: leaf_share as f32,
            seed: (place_hash(t.p, salt + 15.41) * 65535.0) as u16,
            crown,
            root_flare: matches!(key, "flora/tree_round_0" | "flora/tree_round_1" | "flora/tree_spreading_0"
                | "flora/tree_spreading_1" | "flora/tree_vase_0" | "flora/tree_blossom_0"),
            lower_scale: target / crown,
            upper_scale: (top - target) / (top - crown),
            trunk,
            taper: taper / (top - crown),
        }
    }

    pub fn deform(&self, p: &mut bevy::prelude::Vec3, n: &mut bevy::prelude::Vec3) {
        let above = (p.y - self.crown).max(0.0);
        let radial = (p.x*p.x + p.z*p.z).min(1.0);
        let stem = (1.0-radial) * (1.0-(p.y-1.35).clamp(0.0,1.0));
        let mut width = 1.0+(self.trunk-1.0)*stem+self.taper*above;
        if self.root_flare && p.y < 0.8 {
            let t = (p.y / 0.8).clamp(0.0, 1.0);
            let weight = 1.0 - t * t * (3.0 - 2.0 * t);
            let radius = radial.sqrt();
            let excess = (radius - 0.215).max(0.0);
            let compression = 1.0 + 2.8 * excess;
            let ratio = (0.215 + excess / compression) / radius.max(0.215);
            let collar = self.trunk * ratio;
            let gradient = (collar - width) * (-7.5 * t * (1.0 - t));
            width += weight * (collar - width);
            let radial_scale = width + weight * (self.trunk / compression.powi(2) - collar);
            let dot = (n.x * p.x + n.z * p.z) / radial_scale.max(0.01);
            let correction = dot * (width - radial_scale) / radial.max(0.0001);
            n.x += p.x * correction;
            n.z += p.z * correction;
            n.y -= gradient * dot;
        }
        let vertical = if p.y <= self.crown { self.lower_scale } else { self.upper_scale };
        p.x *= width;
        p.z *= width;
        p.y = p.y.min(self.crown)*self.lower_scale + above*self.upper_scale;
        n.y *= width / vertical;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::prelude::Vec3;

    #[test]
    fn crown_changes_keep_branch_attachments_continuous() {
        let fit = TreeFit { leaf_share: 0.6, seed: 0, crown: 2.0, root_flare: true, lower_scale: 1.5, upper_scale: 0.875, trunk: 0.7, taper: 0.0 };
        let mut root = Vec3::new(0.62, 0.0, 0.0);
        let mut normal = Vec3::X;
        fit.deform(&mut root, &mut normal);
        assert!((0.23..0.31).contains(&root.x));
        assert!(normal.is_finite() && normal.x > 0.0);
        for (h,expected) in [(0.0,0.0), (2.0,3.0), (10.0,10.0)] {
            let mut p = Vec3::new(0.0, h, 0.0);
            let mut n = Vec3::Y;
            fit.deform(&mut p,&mut n);
            assert!((p.y-expected).abs()<1e-5);
        }
    }
}
