//! Crown geometry and habit measured from the lidar.
//!
//! A crown's profile: its radius at evenly spaced heights from its base to its top, each the radius
//! of the disc of the crown cells at least that tall (the canopy is seen from above, so this is the
//! crown's outline from its widest down to its top: a cone's radius shrinks evenly to its top, a
//! round crown keeps its width high up, a flat-topped one most of all).
//!
//! The habit of a genus at the place: the median crown per height and crown base per height of the
//! named trees of that genus whose crowns were measured; it sizes the trees of that genus no crown
//! was measured for (else the place's median over all measured crowns).
//!
//! Forms from profiles: the named trees with a measured crown and a form from their name teach a
//! nearest-centroid rule over three measured features (fullness of the profile, crown width per
//! crown depth, base per height). It names the form of unnamed measured crowns only when, left one
//! out, it beats always naming the commonest form among them; otherwise it is not used and the
//! ledger says so (at 0.5 m lidar the profile may not tell forms apart).

use map::schema::Tree;
use observe::world::World;
use std::collections::BTreeMap;

/// the crown's radius (m) at `levels` evenly spaced heights from `base` to `top`
pub fn profile(cells: &[f32], cell_m: f64, base: f64, top: f64, levels: usize) -> Vec<f64> {
    if levels < 2 || top <= base || cells.is_empty() {
        return vec![];
    }
    (0..levels)
        .map(|k| {
            let h = base + (top - base) * k as f64 / (levels - 1) as f64;
            let n = cells.iter().filter(|c| **c as f64 >= h).count().max(usize::from(k + 1 == levels));
            (n as f64 * cell_m * cell_m / std::f64::consts::PI).sqrt()
        })
        .collect()
}

/// the measured features of a tree: fullness (mean radius over the profile per its widest),
/// crown width per crown depth, crown base per height
pub fn features(t: &Tree) -> Option<[f64; 3]> {
    let widest = t.profile.iter().cloned().fold(0.0, f64::max);
    if t.profile.is_empty() || widest <= 0.0 || t.height <= t.crown_base || t.height <= 0.0 {
        return None;
    }
    let full = t.profile.iter().sum::<f64>() / t.profile.len() as f64 / widest;
    Some([full, t.crown / (t.height - t.crown_base), t.crown_base / t.height])
}

/// sizes per genus measured at the place: (crown per height, base per height, samples)
pub fn genus_habits(trees: &[Tree], measured: &[bool], min: usize) -> BTreeMap<String, (f64, f64, usize)> {
    let mut by: BTreeMap<String, (Vec<f64>, Vec<f64>)> = BTreeMap::new();
    for (t, m) in trees.iter().zip(measured) {
        if *m && !t.genus.is_empty() && t.height > 0.0 {
            let e = by.entry(t.genus.clone()).or_default();
            e.0.push(t.crown / t.height);
            e.1.push(t.crown_base / t.height);
        }
    }
    by.into_iter()
        .filter(|(_, (c, _))| c.len() >= min)
        .map(|(g, (mut c, mut b))| {
            let n = c.len();
            (g, (super::median(&mut c).unwrap(), super::median(&mut b).unwrap(), n))
        })
        .collect()
}

/// a nearest-centroid rule over standardised features
pub struct FormRule {
    centroids: Vec<(String, [f64; 3])>,
    mean: [f64; 3],
    sd: [f64; 3],
}

impl FormRule {
    fn fit(samples: &[([f64; 3], String)], min: usize) -> Option<FormRule> {
        let mut by: BTreeMap<&str, Vec<[f64; 3]>> = BTreeMap::new();
        for (f, form) in samples {
            by.entry(form).or_default().push(*f);
        }
        by.retain(|_, v| v.len() >= min);
        if by.len() < 2 {
            return None;
        }
        let all: Vec<[f64; 3]> = by.values().flatten().copied().collect();
        let n = all.len() as f64;
        let mut mean = [0.0; 3];
        let mut sd = [0.0; 3];
        for i in 0..mean.len() {
            mean[i] = all.iter().map(|f| f[i]).sum::<f64>() / n;
            sd[i] = (all.iter().map(|f| (f[i] - mean[i]).powi(2)).sum::<f64>() / n).sqrt().max(f64::EPSILON);
        }
        let centroids = by
            .into_iter()
            .map(|(form, v)| {
                let mut c = [0.0; 3];
                for (i, ci) in c.iter_mut().enumerate() {
                    *ci = v.iter().map(|f| (f[i] - mean[i]) / sd[i]).sum::<f64>() / v.len() as f64;
                }
                (form.to_string(), c)
            })
            .collect();
        Some(FormRule { centroids, mean, sd })
    }
    pub fn name(&self, f: &[f64; 3]) -> &str {
        let z: Vec<f64> = (0..f.len()).map(|i| (f[i] - self.mean[i]) / self.sd[i]).collect();
        let d = |c: &[f64; 3]| (0..c.len()).map(|i| (z[i] - c[i]).powi(2)).sum::<f64>();
        &self.centroids.iter().min_by(|a, b| d(&a.1).total_cmp(&d(&b.1))).unwrap().0
    }
}

/// Learn the rule from the named measured trees; name the forms of unnamed measured ones when the
/// rule, left one out, beats always naming the commonest form. Returns the number named.
pub fn forms_from_profiles(w: &mut World, trees: &mut [Tree], min: usize) -> usize {
    let named: Vec<([f64; 3], String)> = trees
        .iter()
        .filter(|t| ["species", "cultivar", "genus"].contains(&t.form_from.as_str()))
        .filter_map(|t| features(t).map(|f| (f, t.form.clone())))
        .collect();
    let Some(_) = FormRule::fit(&named, min) else {
        w.ledger.gap("tree forms from crown profiles", format!("fewer than two forms with {min} named measured trees each ({} named measured trees)", named.len()));
        return 0;
    };
    // left one out
    let mut right = 0;
    for i in 0..named.len() {
        let rest: Vec<([f64; 3], String)> = named.iter().enumerate().filter(|(k, _)| *k != i).map(|(_, x)| x.clone()).collect();
        if let Some(r) = FormRule::fit(&rest, min) {
            right += usize::from(r.name(&named[i].0) == named[i].1);
        }
    }
    let mut count: BTreeMap<&str, usize> = BTreeMap::new();
    for (_, f) in &named {
        *count.entry(f).or_default() += 1;
    }
    let (common, k) = count.iter().max_by_key(|x| *x.1).map(|(f, k)| (f.to_string(), *k)).unwrap();
    let (acc, base) = (right as f64 / named.len() as f64, k as f64 / named.len() as f64);
    w.ledger.param("tree.profile_rule_accuracy", serde_json::json!({"left_one_out": acc, "always_commonest": base, "commonest": common}), true, named.len());
    if acc <= base {
        w.ledger.gap("tree forms from crown profiles", format!("the profile rule ({acc:.2} left one out) does not beat always naming {common} ({base:.2})"));
        return 0;
    }
    let rule = FormRule::fit(&named, min).unwrap();
    let mut n = 0;
    for t in trees.iter_mut().filter(|t| t.form.is_empty()) {
        if let Some(f) = features(t) {
            t.form = rule.name(&f).to_string();
            t.form_from = "lidar".into();
            n += 1;
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cone_is_less_full_than_a_dome() {
        // a cone and a flat-topped crown of radius 5 m on 0.5 m cells, heights by distance
        let cells = |f: &dyn Fn(f64) -> f64| -> Vec<f32> {
            let mut v = vec![];
            for y in -10..=10 {
                for x in -10..=10 {
                    let r = ((x * x + y * y) as f64).sqrt() * 0.5;
                    if r <= 5.0 {
                        v.push(f(r) as f32);
                    }
                }
            }
            v
        };
        let cone = profile(&cells(&|r| 10.0 - r), 0.5, 5.0, 10.0, 5);
        let dome = profile(&cells(&|r| 5.0 + (25.0 - r * r).sqrt()), 0.5, 5.0, 10.0, 5);
        let full = |p: &[f64]| p.iter().sum::<f64>() / p.len() as f64 / p[0];
        assert!((cone[0] - 5.0).abs() < 0.3 && cone[4] < 0.5);
        assert!(full(&dome) > full(&cone) + 0.1, "{dome:?} {cone:?}");
    }

    #[test]
    fn the_rule_parts_two_forms() {
        let mut s = vec![];
        for i in 0..10 {
            let e = i as f64 * 0.01;
            s.push(([0.4 + e, 0.8, 0.2], "conical".to_string()));
            s.push(([0.8 + e, 1.2, 0.3], "round".to_string()));
        }
        let r = FormRule::fit(&s, 5).unwrap();
        assert_eq!(r.name(&[0.45, 0.85, 0.2]), "conical");
        assert_eq!(r.name(&[0.75, 1.1, 0.3]), "round");
        assert!(FormRule::fit(&s[..4], 5).is_none());
    }
}
