use crate::paths::PathReport;
use anyhow::{Context, Result};
use serde::Serialize;
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Instant;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    examples: usize,
}

static D: OnceLock<Def> = OnceLock::new();

pub fn examples<I: IntoIterator>(items: I) -> Vec<I::Item> {
    items.into_iter().take(crate::defs::once(&D, "ledger").examples).collect()
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Fetched,
    Cached,
    Empty,
    Failed,
    TimedOut,
    OutOfCoverage,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ProgressEvent {
    SourcesPlanned { total: usize },
    SourceStarted { id: String },
    SourceDone { id: String, status: Status, claims: usize, secs: f64 },
    StageStarted { phase: String, name: String, index: usize, total: usize },
    StageDone { phase: String, name: String, secs: f64, index: usize, total: usize },
}

#[derive(Clone)]
struct ProgressHook(Arc<dyn Fn(ProgressEvent) + Send + Sync>);

impl fmt::Debug for ProgressHook {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ProgressHook(..)")
    }
}

#[derive(Serialize, Clone, Debug)]
pub struct SourceRec {
    pub status: Status,
    pub claims: usize,
    pub seconds: f64,
    pub note: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub keys: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

#[derive(Serialize, Clone, Debug)]
pub struct Param {
    pub value: serde_json::Value,
    pub how: &'static str,
    pub samples: usize,
}

#[derive(Serialize, Default, Clone, Debug)]
pub struct Ledger {
    pub sources: BTreeMap<String, SourceRec>,
    pub params: BTreeMap<String, Param>,
    pub inferred: BTreeMap<String, usize>,
    pub observed: BTreeMap<String, usize>,
    pub conflicts: Vec<String>,
    pub gaps: BTreeMap<String, String>,
    pub stages: Vec<(String, f64)>,
    pub traffic: BTreeMap<String, (usize, usize)>,
    pub output: BTreeMap<String, serde_json::Value>,
    #[serde(default, skip_serializing_if = "PathReport::is_empty")]
    pub paths: PathReport,
    #[serde(skip)]
    pub progress: bool,
    #[serde(skip)]
    on_progress: Option<ProgressHook>,
    #[serde(skip)]
    cancel: Option<Arc<AtomicBool>>,
    #[serde(skip)]
    report_dir: Option<PathBuf>,
}

fn stage_from_key<'a>(key: &str, default: &'a str) -> &'a str {
    if key.contains("fill/") {
        "fill"
    } else if key.contains("observe/") {
        "observe"
    } else if key.contains("game/") {
        "game"
    } else if key.contains("sources/") {
        "sources"
    } else if key.contains("render/") {
        "render"
    } else {
        default
    }
}

impl Ledger {
    pub fn with_progress(mut self, cb: Arc<dyn Fn(ProgressEvent) + Send + Sync>) -> Self {
        self.on_progress = Some(ProgressHook(cb));
        self
    }

    pub fn with_cancel(mut self, flag: Arc<AtomicBool>) -> Self {
        self.cancel = Some(flag);
        self
    }

    pub fn with_report_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.report_dir = Some(dir.into());
        self
    }

    pub fn record_path(&mut self, site_stage: &str, path_id: &str, fallback_reason: Option<&str>) {
        self.paths.record(site_stage, path_id, fallback_reason);
    }

    pub fn record_path_sample(&mut self, site_stage: &str, path_id: &str, fallback_reason: Option<&str>, sample: Option<&str>) {
        self.paths.record_with_sample(site_stage, path_id, fallback_reason, sample);
    }

    pub fn path_report(&self) -> PathReport {
        let mut report = self.paths.clone();
        crate::paths::global().merge_into(&mut report);
        report
    }

    pub fn write_path_report(&self, dir: &Path) -> Result<PathBuf> {
        let out = dir.join("path_report.json");
        self.path_report().write_to(&out)?;
        Ok(out)
    }

    pub fn write_json(&self, dir: &Path) -> Result<()> {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        let ledger_bytes = serde_json::to_vec_pretty(self).context("serializing ledger")?;
        std::fs::write(dir.join("ledger.json"), ledger_bytes).with_context(|| format!("writing {}", dir.join("ledger.json").display()))?;
        self.write_path_report(dir)?;
        Ok(())
    }

    pub fn emit(&self, ev: ProgressEvent) {
        if let Some(hook) = &self.on_progress {
            (hook.0)(ev);
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.as_ref().is_some_and(|f| f.load(Ordering::Acquire))
    }

    pub fn source(&mut self, id: &str, status: Status, claims: usize, took: std::time::Duration, note: impl Into<String>) {
        let note = note.into();
        if self.progress {
            eprintln!("source {id} {status:?} {claims} claims {:.1}s {note}", took.as_secs_f64());
        }
        let (path_id, reason) = match status {
            Status::Fetched | Status::Cached => (format!("source.{id}"), None),
            Status::Empty => (format!("source.{id}"), Some("empty")),
            Status::Failed => (format!("source.{id}"), Some("failed")),
            Status::TimedOut => (format!("source.{id}"), Some("timed_out")),
            Status::OutOfCoverage => (format!("source.{id}.out_of_coverage"), None),
        };
        let sample = if note.is_empty() { None } else { Some(note.as_str()) };
        self.paths.record_with_sample("sources", &path_id, reason, sample);
        self.sources.insert(id.into(), SourceRec { status, claims, seconds: took.as_secs_f64(), note, keys: 0 });
    }
    pub fn keys(&mut self, id: &str, n: usize) {
        if let Some(r) = self.sources.get_mut(id) {
            r.keys = n;
        }
    }
    pub fn param(&mut self, path: &str, value: serde_json::Value, measured: bool, samples: usize) {
        let stage = stage_from_key(path, "params");
        let reason = if measured { None } else { Some("default") };
        let sample = format!("samples={samples}");
        self.paths.record_with_sample(stage, path, reason, Some(&sample));
        self.params.insert(path.into(), Param { value, how: if measured { "measured" } else { "default" }, samples });
    }
    pub fn infer(&mut self, what: &str, n: usize) {
        if n > 0 {
            let stage = stage_from_key(what, "infer");
            let reason = if what.contains("default") || what.contains("assumed") { "inferred_default" } else { "inferred" };
            let sample = format!("n={n}");
            self.paths.record_with_sample(stage, what, Some(reason), Some(&sample));
            *self.inferred.entry(what.into()).or_default() += n;
        }
    }
    pub fn observe(&mut self, what: &str, n: usize) {
        if n > 0 {
            let stage = stage_from_key(what, "observe");
            let sample = format!("n={n}");
            self.paths.record_with_sample(stage, what, None, Some(&sample));
            *self.observed.entry(what.into()).or_default() += n;
        }
    }
    pub fn gap(&mut self, what: &str, looked: impl Into<String>) {
        let looked = looked.into();
        let stage = stage_from_key(what, "gaps");
        self.paths.record_with_sample(stage, what, Some("gap"), Some(&looked));
        self.gaps.insert(what.into(), looked);
    }
    pub fn stage(&mut self, name: &str, t: Instant) {
        let secs = t.elapsed().as_secs_f64();
        if self.progress {
            eprintln!("stage {name} {secs:.1}s");
        }
        self.paths.record("stage", name, None);
        self.paths.record_span_ms(name, secs * 1000.0);
        self.stages.push((name.into(), secs));
        if let Some(ref dir) = self.report_dir {
            let _ = self.write_path_report(dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn ledger_emits_progress_events_and_tracks_cancellation() {
        let events: Arc<Mutex<Vec<ProgressEvent>>> = Arc::default();
        let sink = events.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let ledger = Ledger::default()
            .with_progress(Arc::new(move |ev| {
                sink.lock().unwrap().push(ev);
            }))
            .with_cancel(cancel.clone());

        assert!(!ledger.is_cancelled());
        ledger.emit(ProgressEvent::SourcesPlanned { total: 4 });
        ledger.emit(ProgressEvent::SourceStarted { id: "osm".into() });
        ledger.emit(ProgressEvent::SourceDone { id: "osm".into(), status: Status::Fetched, claims: 120, secs: 0.42 });
        ledger.emit(ProgressEvent::StageStarted { phase: "observe".into(), name: "terrain".into(), index: 0, total: 3 });
        ledger.emit(ProgressEvent::StageDone { phase: "observe".into(), name: "terrain".into(), secs: 0.15, index: 0, total: 3 });

        cancel.store(true, Ordering::Release);
        assert!(ledger.is_cancelled());

        let got = events.lock().unwrap();
        assert_eq!(got.len(), 5);
        assert_eq!(got[0], ProgressEvent::SourcesPlanned { total: 4 });
        assert_eq!(got[1], ProgressEvent::SourceStarted { id: "osm".into() });
        assert_eq!(got[2], ProgressEvent::SourceDone { id: "osm".into(), status: Status::Fetched, claims: 120, secs: 0.42 });
        assert_eq!(got[3], ProgressEvent::StageStarted { phase: "observe".into(), name: "terrain".into(), index: 0, total: 3 });
        assert_eq!(got[4], ProgressEvent::StageDone { phase: "observe".into(), name: "terrain".into(), secs: 0.15, index: 0, total: 3 });

        let serialized = serde_json::to_value(&ledger).unwrap();
        assert!(serialized.get("on_progress").is_none());
        assert!(serialized.get("cancel").is_none());
        assert!(serialized.get("report_dir").is_none());
    }

    #[test]
    fn ledger_records_paths_and_writes_path_report() {
        let dir = std::env::temp_dir().join(format!("hk_ledger_paths_test_{}", std::process::id()));
        let mut ledger = Ledger::default().with_report_dir(&dir);
        let t = Instant::now();
        ledger.source("osm", Status::Cached, 10, std::time::Duration::from_millis(12), "");
        ledger.source("lidar", Status::TimedOut, 0, std::time::Duration::from_millis(500), "timeout");
        ledger.source("wfs", Status::OutOfCoverage, 0, std::time::Duration::from_millis(1), "");
        ledger.param("fill/height", serde_json::json!(4.5), false, 0);
        ledger.observe("observe/buildings", 5);
        ledger.infer("default curb height assumed (fill/complete)", 1);
        ledger.gap("fill/roof", "missing");
        ledger.stage("complete", t);

        let serialized = serde_json::to_value(&ledger).unwrap();
        assert_eq!(serialized["paths"]["total_events"], 8);
        assert!(serialized["paths"]["paths"]["sources::source.wfs.out_of_coverage"]["fallback_count"] == 0);
        assert_eq!(serialized["paths"]["fallback_count"], 4);
        assert_eq!(serialized["paths"]["silent_default_count"], 2);
        assert!(dir.join("path_report.json").is_file());

        ledger.write_json(&dir).unwrap();
        assert!(dir.join("ledger.json").is_file());
        assert!(dir.join("path_report.json").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
