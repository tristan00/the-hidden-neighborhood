//! Roof planes fitted to one roof's samples (deterministic RANSAC, crate::fit), each with its share
//! of the samples, slope, the compass bearing it falls towards, and its samples' height range; each
//! sample labelled with the plane it lies on; and how well the planes explain the samples.

use super::sample::quantile;
use crate::fit::{self, z_at};
use serde::Deserialize;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct PlaneDef {
    /// a sample within this (m, vertically) of a plane lies on it
    pub tol: f64,
    pub tries: usize,
    /// a plane holds at least this many samples and this share of them
    pub min_points: usize,
    pub min_share: f64,
    pub max_planes: usize,
    /// the planes are kept when they explain at least this share of the samples
    pub fitted_share: f64,
    /// fit diagnostics: the share of samples within this (m) of the plane they are given
    pub within: f64,
    /// the quantiles of a plane's sample heights its height range is read at (its lowest and highest
    /// samples are often returns from the next plane's eave or ridge)
    pub range_q: [f64; 2],
}

#[derive(Clone, Debug)]
pub struct Pl {
    pub c: fit::Plane,
    pub share: f64,
    /// degrees from level
    pub slope: f64,
    /// compass bearing (degrees from north, clockwise) the plane falls towards
    pub az: f64,
    /// low and high quantiles of its samples' heights
    pub lo: f64,
    pub hi: f64,
}

pub struct Fit {
    pub planes: Vec<Pl>,
    /// each sample's plane
    pub label: Vec<Option<usize>>,
    /// share of samples on a plane
    pub fitted: f64,
    /// diagnostics against the samples that built it: median and RMS residual (m) of the labelled
    /// samples, share of all samples within `within`
    pub median: f64,
    pub rms: f64,
    pub close: f64,
}

pub fn fit(pts: &[[f64; 3]], d: &PlaneDef) -> Fit {
    let n = pts.len();
    let min_points = d.min_points.max((d.min_share * n as f64).ceil() as usize);
    let r = fit::Ransac { tol: d.tol, tries: d.tries, min_points, max_planes: d.max_planes };
    let found = fit::ransac(pts, &r);
    let mut label = vec![None; n];
    let mut planes = vec![];
    for (k, (c, idx)) in found.iter().enumerate() {
        for &i in idx {
            label[i] = Some(k);
        }
        let mut zs: Vec<f64> = idx.iter().map(|&i| pts[i][2]).collect();
        let (a, b) = (c[1], c[2]);
        planes.push(Pl {
            c: *c,
            share: idx.len() as f64 / n.max(1) as f64,
            slope: a.hypot(b).atan().to_degrees(),
            az: (-a).atan2(-b).rem_euclid(std::f64::consts::TAU).to_degrees(),
            lo: quantile(&mut zs, d.range_q[0]),
            hi: quantile(&mut zs, d.range_q[1]),
        });
    }
    let mut res: Vec<f64> = (0..n).filter_map(|i| label[i].map(|k| (z_at(&found[k].0, pts[i][0], pts[i][1]) - pts[i][2]).abs())).collect();
    let fitted = res.len() as f64 / n.max(1) as f64;
    let rms = (res.iter().map(|r| r * r).sum::<f64>() / res.len().max(1) as f64).sqrt();
    let close = (0..n).filter(|&i| found.iter().any(|(c, _)| (z_at(c, pts[i][0], pts[i][1]) - pts[i][2]).abs() <= d.within)).count() as f64 / n.max(1) as f64;
    Fit { planes, label, fitted, median: quantile(&mut res, 0.5), rms, close }
}

/// the smaller angle (degrees) between two bearings
pub fn ang(a: f64, b: f64) -> f64 {
    let full = std::f64::consts::TAU.to_degrees();
    let d = (a - b).rem_euclid(full);
    d.min(full - d)
}
