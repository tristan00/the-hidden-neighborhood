//! The report of a built place: every configured check gathered into one `report.json`, each with
//! a number or a named reason (EVL-091). A check that was configured and gave neither fails the
//! run, so nothing drops out of a summary unseen. Also: determinism (a rebuild from the same
//! inputs gives the same bytes) and floor-plan sheets of the map's interiors.

use anyhow::{bail, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::Path;

pub mod determinism;
pub mod floorplan;

#[derive(Deserialize)]
struct VerifyNames {
    holdout: Vec<Named>,
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

#[derive(Deserialize)]
struct PhotoServices {
    services: Vec<String>,
}

#[derive(Deserialize)]
struct ServiceId {
    id: String,
}

/// a value that is a number (not NaN), or an object holding one somewhere
fn has_number(v: &Value) -> bool {
    match v {
        Value::Number(n) => n.as_f64().is_some_and(f64::is_finite),
        Value::Object(o) => o.values().any(has_number),
        Value::Array(a) => a.iter().any(has_number),
        _ => false,
    }
}

/// the reason a result gives for having no number, if any
fn reason(v: &Value) -> Option<String> {
    ["reason", "missing_truth", "not_compared"].iter().find_map(|k| v.get(*k).and_then(Value::as_str).map(String::from))
}

/// gather the place's results; returns the report and the configured items with neither a number
/// nor a reason
pub fn gather(dir: &Path) -> Result<(Value, Vec<String>)> {
    let read = |p: &Path| -> Option<Value> { serde_json::from_slice(&std::fs::read(p).ok()?).ok() };
    let mut missing = vec![];
    // coherence: every check tested something or says it found nothing to test
    let check = read(&dir.join("check.json"));
    match &check {
        None => missing.push("coherence: check.json (run `mapmaker check`)".into()),
        Some(c) => {
            for (k, v) in c.as_object().into_iter().flatten() {
                if v.is_object() && !has_number(v) && reason(v).is_none() {
                    missing.push(format!("coherence: {k}"));
                }
            }
        }
    }
    // held-out: every holdout of defs/verify.toml has a result with a number or a reason
    let names: VerifyNames = map::defs::load("verify")?;
    let held = read(&dir.join("verify.json"));
    let held_list = held.as_ref().and_then(Value::as_array).cloned().unwrap_or_default();
    if held.is_none() {
        missing.push("held-out: verify.json (run `mapmaker verify`)".into());
    } else if held.as_ref().is_some_and(|h| h["refused"].is_string()) {
        // the verification refused to run here (heldout::split guard): its reason stands for every holdout
    } else {
        for h in &names.holdout {
            match held_list.iter().find(|r| r["holdout"] == h.name.as_str()) {
                None => missing.push(format!("held-out: {} has no result", h.name)),
                Some(r) if !has_number(r) && reason(r).is_none() => missing.push(format!("held-out: {} has neither a number nor a reason", h.name)),
                _ => {}
            }
        }
    }
    // photos: every configured service has a report with photos compared, or a reason
    let svcs: PhotoServices = map::defs::load("photos")?;
    let mut photos = serde_json::Map::new();
    for path in &svcs.services {
        let id: ServiceId = serde_json::from_slice(&std::fs::read(map::defs::root().join(path)).with_context(|| path.clone())?)?;
        match read(&dir.join("photos").join(&id.id).join("report.json")) {
            None => missing.push(format!("photos: {} has no report (run `mapmaker photos`)", id.id)),
            Some(r) => {
                let n = r["compared"].as_u64().unwrap_or(0);
                if n == 0 && reason(&r).is_none() {
                    missing.push(format!("photos: {} compared nothing and gives no reason", id.id));
                }
                photos.insert(id.id.clone(), json!({"compared": n, "reason": reason(&r), "funnel": r["funnel"], "boundaries": r["boundaries"], "cameras_inside_map_geometry": r["cameras_inside_map_geometry"]["count"]}));
            }
        }
    }
    let pose = read(&dir.join("photos").join("pose_accuracy.json"));
    if pose.is_none() {
        missing.push("photos: pose_accuracy.json (run `mapmaker photos-pose`)".into());
    }
    // observation survival (observe/survival.rs, written in the ledger): integrity, not accuracy;
    // a kind that dropped observed claims with no ledger line naming why is listed as missing
    let survival = read(&dir.join("ledger.json")).map(|l| l["output"]["survival"].clone()).unwrap_or(Value::Null);
    match survival.as_object() {
        None => missing.push("survival: ledger.json has no survival (rebuild the place)".into()),
        Some(kinds) => {
            for (k, v) in kinds.iter().filter(|(_, v)| v["unexplained"].as_bool() == Some(true)) {
                missing.push(format!("survival: {k} dropped {} observed claims with no reason", v["dropped"]));
            }
        }
    }
    let report = json!({
        "coherence": check, "survival": survival, "held_out": held_list, "held_out_refused": held.as_ref().and_then(|h| h.get("refused").cloned()), "photos": photos,
        "pose_accuracy": pose.map(|p| json!({"cases": p["posed_cases"], "with_metadata_fov": p["with_metadata_fov"], "photo_only_fov": p["photo_only_fov"], "position_across_drive_m": p["position_across_drive_m"], "reason": reason(&p)})),
        "missing": missing,
    });
    Ok((report, missing))
}

/// `mapmaker report <map dir>`: writes report.json; fails when a configured check has neither a
/// number nor a reason
pub fn run(dir: &Path) -> Result<()> {
    let (report, missing) = gather(dir)?;
    std::fs::write(dir.join("report.json"), serde_json::to_vec_pretty(&report)?)?;
    if !missing.is_empty() {
        bail!("{} configured results have neither a number nor a reason:\n  {}", missing.len(), missing.join("\n  "));
    }
    println!("every configured check has a number or a reason -> {}", dir.join("report.json").display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_reasons() {
        assert!(has_number(&json!({"a": {"b": 0.3}})));
        assert!(!has_number(&json!({"a": f64::NAN.to_string()})));
        assert!(!has_number(&json!({"a": null})));
        assert_eq!(reason(&json!({"missing_truth": "no LoD2 here"})).as_deref(), Some("no LoD2 here"));
    }

    #[test]
    fn a_place_with_nothing_run_names_every_missing_result() {
        map::defs::init(&map::defs::test_root());
        let dir = std::env::temp_dir().join("verify_report_empty");
        std::fs::create_dir_all(&dir).unwrap();
        let (_, missing) = gather(&dir).unwrap();
        assert!(missing.iter().any(|m| m.starts_with("coherence")));
        assert!(missing.iter().any(|m| m.starts_with("held-out")));
        assert!(missing.iter().any(|m| m.contains("pose_accuracy")));
        assert!(run(&dir).is_err());
    }
}
