//! The Koppen-Geiger class of a place from its twelve monthly mean temperatures and precipitation
//! totals, by Peel et al. (2007), Table 1, in the order of Beck et al. (2018) (defs/climate.toml).
//! Summer is the warmer of the two half-years the rule compares, so nothing depends on which side
//! of the equator the place is.

use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Koppen {
    half_years: Vec<Vec<usize>>,
    polar_thot: f64,
    tundra_thot: f64,
    arid_factor: f64,
    desert_factor: f64,
    hot_arid_mat: f64,
    pthreshold_mat_factor: f64,
    pthreshold_share: f64,
    pthreshold_summer_add: f64,
    pthreshold_neither_add: f64,
    tropical_tcold: f64,
    af_pdry: f64,
    am_intercept: f64,
    am_map_divisor: f64,
    temperate_thot: f64,
    cold_tcold: f64,
    dry_summer_p: f64,
    dry_summer_divisor: f64,
    dry_winter_divisor: f64,
    hot_summer_thot: f64,
    warm_month_t: f64,
    warm_summer_months: usize,
    cool_summer_months: usize,
    very_cold_tcold: f64,
}

fn max(v: impl Iterator<Item = f64>) -> f64 {
    v.fold(f64::NEG_INFINITY, f64::max)
}
fn min(v: impl Iterator<Item = f64>) -> f64 {
    v.fold(f64::INFINITY, f64::min)
}

impl Koppen {
    /// the class code (e.g. "Cfa") from monthly mean temperatures (C) and precipitation (mm),
    /// January first; empty when the series are not of the months the half-years name
    pub fn class(&self, t: &[f64], p: &[f64]) -> String {
        let months = self.half_years.iter().flatten().count();
        if self.half_years.len() != 2 || t.len() != months || p.len() != months || self.half_years.iter().flatten().any(|&m| m == 0 || m > months) {
            return String::new();
        }
        let n = t.len() as f64;
        let mat = t.iter().sum::<f64>() / n;
        let map: f64 = p.iter().sum();
        let (thot, tcold) = (max(t.iter().copied()), min(t.iter().copied()));
        let idx = |h: &[usize]| -> Vec<usize> { h.iter().map(|m| m - 1).collect() };
        let (a, b) = (idx(&self.half_years[0]), idx(&self.half_years[1]));
        let mean = |h: &[usize]| h.iter().map(|&i| t[i]).sum::<f64>();
        let (summer, winter) = if mean(&a) >= mean(&b) { (a, b) } else { (b, a) };
        let (ps, pw): (Vec<f64>, Vec<f64>) = (summer.iter().map(|&i| p[i]).collect(), winter.iter().map(|&i| p[i]).collect());
        let (psum_s, psum_w): (f64, f64) = (ps.iter().sum(), pw.iter().sum());
        let (psdry, pswet, pwdry, pwwet) = (min(ps.iter().copied()), max(ps.iter().copied()), min(pw.iter().copied()), max(pw.iter().copied()));
        let pdry = min(p.iter().copied());
        let pth = self.pthreshold_mat_factor * mat
            + if psum_w > self.pthreshold_share * map {
                0.0
            } else if psum_s > self.pthreshold_share * map {
                self.pthreshold_summer_add
            } else {
                self.pthreshold_neither_add
            };
        if thot < self.polar_thot {
            return if thot > self.tundra_thot { "ET" } else { "EF" }.into();
        }
        if map < self.arid_factor * pth {
            let w = if map < self.desert_factor * pth { "BW" } else { "BS" };
            return format!("{w}{}", if mat >= self.hot_arid_mat { "h" } else { "k" });
        }
        if tcold >= self.tropical_tcold {
            return if pdry >= self.af_pdry {
                "Af"
            } else if pdry >= self.am_intercept - map / self.am_map_divisor {
                "Am"
            } else {
                "Aw"
            }
            .into();
        }
        let group = if tcold > self.cold_tcold { "C" } else { "D" };
        if thot <= self.temperate_thot {
            // hottest month exactly at the E/C limit: Table 1 leaves it unclassed
            return String::new();
        }
        let season = if psdry < self.dry_summer_p && psdry < pwwet / self.dry_summer_divisor {
            "s"
        } else if pwdry < pswet / self.dry_winter_divisor {
            "w"
        } else {
            "f"
        };
        let warm = t.iter().filter(|&&x| x > self.warm_month_t).count();
        let heat = if thot >= self.hot_summer_thot {
            "a"
        } else if warm >= self.warm_summer_months {
            "b"
        } else if group == "D" && tcold < self.very_cold_tcold {
            "d"
        } else if warm >= self.cool_summer_months {
            "c"
        } else {
            ""
        };
        format!("{group}{season}{heat}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// monthly normals of three NASA POWER climatologies (2001-2025) and their classes on the
    /// Peel et al. world map: Columbus OH (Dfa), Montpellier (Csa), Sydney (Cfa)
    #[test]
    fn classes_of_known_places() {
        map::defs::init(&map::defs::test_root());
        let k = map::defs::load::<super::super::ClimateDef>("climate").unwrap().koppen;
        let col_t = [-2.62, -1.42, 4.04, 10.7, 16.53, 21.16, 23.41, 23.09, 19.29, 12.09, 5.25, -0.1];
        let col_p = [64.78, 61.99, 85.22, 94.55, 105.13, 103.47, 92.92, 77.42, 77.43, 77.31, 70.9, 74.42];
        assert_eq!(k.class(&col_t, &col_p), "Dfa");
        let mtp_t = [7.1, 7.41, 10.29, 13.4, 17.02, 21.78, 24.48, 24.09, 20.21, 16.3, 11.4, 7.94];
        let mtp_p = [51.92, 38.79, 48.11, 59.04, 49.39, 29.83, 19.97, 24.64, 51.34, 82.2, 73.28, 46.36];
        assert_eq!(k.class(&mtp_t, &mtp_p), "Csa");
        let syd_t = [22.93, 22.75, 21.8, 19.82, 17.13, 15.05, 14.0, 14.47, 16.55, 18.41, 19.93, 21.38];
        let syd_p = [83.25, 134.71, 104.48, 73.16, 53.63, 86.67, 44.33, 46.35, 42.87, 64.19, 82.89, 71.9];
        assert_eq!(k.class(&syd_t, &syd_p), "Cfa");
    }
}
