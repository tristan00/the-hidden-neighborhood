use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use tracing::field::{Field, Visit};
use tracing::Subscriber;
use tracing_subscriber::layer::{Context as LayerContext, Layer};
use tracing_subscriber::registry::LookupSpan;

const EXAMPLE_CAP: usize = 10;

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct PathEntry {
    pub site_stage: String,
    pub path_id: String,
    pub category: String,
    pub count: usize,
    pub fallback_count: usize,
    pub silent_default_count: usize,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub by_reason: BTreeMap<String, usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub examples: Vec<String>,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct StageSummary {
    pub executed_count: usize,
    pub unique_paths: usize,
    pub fallback_count: usize,
    pub silent_default_count: usize,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct PathReport {
    pub total_events: usize,
    pub unique_paths: usize,
    pub fallback_count: usize,
    pub silent_default_count: usize,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub by_stage: BTreeMap<String, StageSummary>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub by_category: BTreeMap<String, usize>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub paths: BTreeMap<String, PathEntry>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub spans_ms: BTreeMap<String, f64>,
}

fn classify(fallback_reason: Option<&str>) -> (&'static str, bool, bool) {
    match fallback_reason {
        Some(r) if !r.is_empty() => {
            let silent_default = r.contains("default")
                || r.contains("silent")
                || r.contains("fallback")
                || r.contains("unknown")
                || r.contains("alias");
            let category = if silent_default { "silent_default" } else { "fallback" };
            (category, true, silent_default)
        }
        _ => ("executed", false, false),
    }
}

fn entry_key(site_stage: &str, path_id: &str) -> String {
    if site_stage.is_empty() {
        path_id.to_string()
    } else {
        format!("{site_stage}::{path_id}")
    }
}

impl PathReport {
    pub fn is_empty(&self) -> bool {
        self.total_events == 0 && self.paths.is_empty() && self.spans_ms.is_empty()
    }

    pub fn record(&mut self, site_stage: &str, path_id: &str, fallback_reason: Option<&str>) {
        self.record_with_sample(site_stage, path_id, fallback_reason, None);
    }

    pub fn record_with_sample(&mut self, site_stage: &str, path_id: &str, fallback_reason: Option<&str>, sample: Option<&str>) {
        let stage_key = if site_stage.is_empty() { "unknown" } else { site_stage };
        let (category, is_fallback, is_silent_default) = classify(fallback_reason);
        let key = entry_key(stage_key, path_id);
        let is_new = !self.paths.contains_key(&key);
        self.total_events += 1;
        if is_fallback {
            self.fallback_count += 1;
        }
        if is_silent_default {
            self.silent_default_count += 1;
        }
        *self.by_category.entry(category.to_string()).or_default() += 1;

        let stage = self.by_stage.entry(stage_key.to_string()).or_default();
        stage.executed_count += 1;
        if is_new {
            stage.unique_paths += 1;
        }
        if is_fallback {
            stage.fallback_count += 1;
        }
        if is_silent_default {
            stage.silent_default_count += 1;
        }

        let entry = self.paths.entry(key).or_insert_with(|| PathEntry {
            site_stage: stage_key.to_string(),
            path_id: path_id.to_string(),
            category: category.to_string(),
            count: 0,
            fallback_count: 0,
            silent_default_count: 0,
            by_reason: BTreeMap::new(),
            examples: Vec::new(),
        });
        entry.count += 1;
        if is_fallback {
            entry.fallback_count += 1;
            if entry.category == "executed" {
                entry.category = category.to_string();
            }
        }
        if is_silent_default {
            entry.silent_default_count += 1;
            entry.category = "silent_default".to_string();
        }
        if let Some(reason) = fallback_reason.filter(|r| !r.is_empty()) {
            *entry.by_reason.entry(reason.to_string()).or_default() += 1;
        }
        if let Some(s) = sample.filter(|s| !s.is_empty()) {
            if entry.examples.len() < EXAMPLE_CAP && !entry.examples.iter().any(|x| x == s) {
                entry.examples.push(s.to_string());
            }
        }
        self.unique_paths = self.paths.len();
    }

    pub fn record_span_ms(&mut self, span: &str, ms: f64) {
        *self.spans_ms.entry(span.to_string()).or_default() += ms;
    }

    pub fn merge(&mut self, other: &PathReport) {
        self.total_events += other.total_events;
        self.fallback_count += other.fallback_count;
        self.silent_default_count += other.silent_default_count;
        for (cat, n) in &other.by_category {
            *self.by_category.entry(cat.clone()).or_default() += *n;
        }
        for (key, src) in &other.paths {
            let is_new = !self.paths.contains_key(key);
            if is_new {
                let stage = self.by_stage.entry(src.site_stage.clone()).or_default();
                stage.unique_paths += 1;
            }
            let stage = self.by_stage.entry(src.site_stage.clone()).or_default();
            stage.executed_count += src.count;
            stage.fallback_count += src.fallback_count;
            stage.silent_default_count += src.silent_default_count;

            let dst = self.paths.entry(key.clone()).or_insert_with(|| PathEntry {
                site_stage: src.site_stage.clone(),
                path_id: src.path_id.clone(),
                category: src.category.clone(),
                count: 0,
                fallback_count: 0,
                silent_default_count: 0,
                by_reason: BTreeMap::new(),
                examples: Vec::new(),
            });
            dst.count += src.count;
            dst.fallback_count += src.fallback_count;
            dst.silent_default_count += src.silent_default_count;
            if src.silent_default_count > 0 {
                dst.category = "silent_default".to_string();
            } else if src.fallback_count > 0 && dst.category == "executed" {
                dst.category = "fallback".to_string();
            }
            for (r, n) in &src.by_reason {
                *dst.by_reason.entry(r.clone()).or_default() += *n;
            }
            for ex in &src.examples {
                if dst.examples.len() < EXAMPLE_CAP && !dst.examples.iter().any(|x| x == ex) {
                    dst.examples.push(ex.clone());
                }
            }
        }
        for (k, ms) in &other.spans_ms {
            *self.spans_ms.entry(k.clone()).or_default() += *ms;
        }
        self.unique_paths = self.paths.len();
    }

    pub fn write_to(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
            }
        }
        let bytes = serde_json::to_vec_pretty(self).context("serializing path report")?;
        std::fs::write(path, bytes).with_context(|| format!("writing {}", path.display()))
    }
}

#[derive(Clone, Default, Debug)]
pub struct PathRegistry {
    inner: Arc<Mutex<PathReport>>,
}

impl PathRegistry {
    fn lock_report(&self) -> MutexGuard<'_, PathReport> {
        match self.inner.lock() {
            Ok(g) => g,
            Err(e) => e.into_inner(),
        }
    }

    pub fn record(&self, site_stage: &str, path_id: &str, fallback_reason: Option<&str>) {
        self.lock_report().record(site_stage, path_id, fallback_reason);
    }

    pub fn record_with_sample(&self, site_stage: &str, path_id: &str, fallback_reason: Option<&str>, sample: Option<&str>) {
        self.lock_report().record_with_sample(site_stage, path_id, fallback_reason, sample);
    }

    pub fn record_span_ms(&self, span: &str, ms: f64) {
        self.lock_report().record_span_ms(span, ms);
    }

    pub fn snapshot(&self) -> PathReport {
        self.lock_report().clone()
    }

    pub fn clear(&self) {
        *self.lock_report() = PathReport::default();
    }

    pub fn merge_into(&self, dst: &mut PathReport) {
        let snap = self.snapshot();
        dst.merge(&snap);
    }

    pub fn write_to(&self, path: &Path) -> Result<()> {
        self.snapshot().write_to(path)
    }
}

static GLOBAL_REGISTRY: OnceLock<PathRegistry> = OnceLock::new();

pub fn global() -> &'static PathRegistry {
    GLOBAL_REGISTRY.get_or_init(PathRegistry::default)
}

pub fn record_path(site_stage: &str, path_id: &str, fallback_reason: Option<&str>) {
    global().record(site_stage, path_id, fallback_reason);
}

pub fn record_path_sample(site_stage: &str, path_id: &str, fallback_reason: Option<&str>, sample: Option<&str>) {
    global().record_with_sample(site_stage, path_id, fallback_reason, sample);
}

pub fn snapshot() -> PathReport {
    global().snapshot()
}

pub fn clear() {
    global().clear();
}

pub fn write_report(dir: &Path) -> Result<PathBuf> {
    let out = dir.join("path_report.json");
    global().write_to(&out)?;
    Ok(out)
}

struct PathVisitor {
    site_stage: Option<String>,
    path_id: Option<String>,
    fallback_reason: Option<String>,
    sample: Option<String>,
}

impl Visit for PathVisitor {
    fn record_str(&mut self, field: &Field, value: &str) {
        match field.name() {
            "site_stage" => self.site_stage = Some(value.to_string()),
            "path_id" | "path_key" => self.path_id = Some(value.to_string()),
            "fallback_reason" | "reason" => self.fallback_reason = Some(value.to_string()),
            "sample" => self.sample = Some(value.to_string()),
            _ => {}
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        let s = format!("{value:?}");
        self.record_str(field, s.trim_matches('"'));
    }
}

pub struct PathLayer {
    pub registry: PathRegistry,
}

impl PathLayer {
    pub fn global() -> Self {
        Self { registry: global().clone() }
    }
}

impl<S> Layer<S> for PathLayer
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    fn on_event(&self, event: &tracing::Event<'_>, _ctx: LayerContext<'_, S>) {
        let mut v = PathVisitor { site_stage: None, path_id: None, fallback_reason: None, sample: None };
        event.record(&mut v);
        if let Some(path_id) = v.path_id {
            let site_stage = match v.site_stage.as_deref() {
                Some(s) if !s.is_empty() => s,
                _ => event.metadata().target(),
            };
            self.registry.record_with_sample(site_stage, &path_id, v.fallback_reason.as_deref(), v.sample.as_deref());
        }
    }
}

#[macro_export]
macro_rules! fallback {
    ($key:expr, $reason:expr) => {
        ::tracing::warn!(target: "hk_path", site_stage = "runtime", path_id = $key, fallback_reason = $reason)
    };
    ($stage:expr, $key:expr, $reason:expr) => {
        ::tracing::warn!(target: "hk_path", site_stage = $stage, path_id = $key, fallback_reason = $reason)
    };
    ($stage:expr, $key:expr, $reason:expr, $sample:expr) => {
        ::tracing::warn!(target: "hk_path", site_stage = $stage, path_id = $key, fallback_reason = $reason, sample = %$sample)
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracing_subscriber::prelude::*;

    #[test]
    fn registry_records_stages_categories_and_examples() {
        let reg = PathRegistry::default();
        reg.record("observe", "building.height_lidar", None);
        reg.record("observe", "building.height_lidar", None);
        reg.record_with_sample("fill", "complete.building_eave", Some("default_class_height"), Some("b:101"));
        reg.record_with_sample("fill", "complete.building_eave", Some("default_class_height"), Some("b:101"));
        reg.record_with_sample("fill", "complete.building_eave", Some("near_median"), Some("b:102"));
        reg.record_span_ms("fill.complete", 42.5);

        let r = reg.snapshot();
        assert_eq!(r.total_events, 5);
        assert_eq!(r.unique_paths, 2);
        assert_eq!(r.fallback_count, 3);
        assert_eq!(r.silent_default_count, 2);
        assert_eq!(r.by_category.get("executed"), Some(&2));
        assert_eq!(r.by_category.get("silent_default"), Some(&2));
        assert_eq!(r.by_category.get("fallback"), Some(&1));

        let fill_stage = r.by_stage.get("fill").unwrap();
        assert_eq!(fill_stage.executed_count, 3);
        assert_eq!(fill_stage.unique_paths, 1);
        assert_eq!(fill_stage.fallback_count, 3);
        assert_eq!(fill_stage.silent_default_count, 2);

        let eave = r.paths.get("fill::complete.building_eave").unwrap();
        assert_eq!(eave.examples, vec!["b:101".to_string(), "b:102".to_string()]);
        assert_eq!(r.spans_ms.get("fill.complete"), Some(&42.5));
    }

    #[test]
    fn registry_is_thread_safe_and_writes_json() {
        let reg = PathRegistry::default();
        let mut handles = Vec::new();
        for t in 0..4 {
            let r = reg.clone();
            handles.push(std::thread::spawn(move || {
                for i in 0..25 {
                    r.record("fill", &format!("p.{}", i % 5), if i % 2 == 0 { None } else { Some("default") });
                    r.record_with_sample("sources", "fetch", Some("timed_out"), Some(&format!("t{t}")));
                }
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        let r = reg.snapshot();
        assert_eq!(r.total_events, 200);
        assert_eq!(r.fallback_count, 148);
        assert_eq!(r.silent_default_count, 48);

        let dir = std::env::temp_dir().join(format!("hk_paths_test_{}", std::process::id()));
        let file = dir.join("path_report.json");
        reg.write_to(&file).unwrap();
        let parsed: PathReport = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(parsed, r);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn path_layer_captures_tracing_events() {
        let reg = PathRegistry::default();
        let subscriber = tracing_subscriber::registry().with(PathLayer { registry: reg.clone() });
        tracing::subscriber::with_default(subscriber, || {
            crate::fallback!("render.assets", "missing_glb", "io_error", "props/fern");
            tracing::info!(site_stage = "observe", path_id = "census.direct", "ok");
        });
        let r = reg.snapshot();
        assert_eq!(r.total_events, 2);
        assert_eq!(r.fallback_count, 1);
        let entry = r.paths.get("render.assets::missing_glb").unwrap();
        assert_eq!(entry.examples, vec!["props/fern".to_string()]);
    }
}
