use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::time::Instant;

#[derive(Deserialize)]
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
    OutOfCoverage,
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
    #[serde(skip)]
    pub progress: bool,
}

impl Ledger {
    pub fn source(&mut self, id: &str, status: Status, claims: usize, took: std::time::Duration, note: impl Into<String>) {
        let note = note.into();
        if self.progress {
            eprintln!("source {id} {status:?} {claims} claims {:.1}s {note}", took.as_secs_f64());
        }
        self.sources.insert(id.into(), SourceRec { status, claims, seconds: took.as_secs_f64(), note, keys: 0 });
    }
    pub fn keys(&mut self, id: &str, n: usize) {
        if let Some(r) = self.sources.get_mut(id) {
            r.keys = n;
        }
    }
    pub fn param(&mut self, path: &str, value: serde_json::Value, measured: bool, samples: usize) {
        self.params.insert(path.into(), Param { value, how: if measured { "measured" } else { "default" }, samples });
    }
    pub fn infer(&mut self, what: &str, n: usize) {
        if n > 0 {
            *self.inferred.entry(what.into()).or_default() += n;
        }
    }
    pub fn observe(&mut self, what: &str, n: usize) {
        if n > 0 {
            *self.observed.entry(what.into()).or_default() += n;
        }
    }
    pub fn gap(&mut self, what: &str, looked: impl Into<String>) {
        self.gaps.insert(what.into(), looked.into());
    }
    pub fn stage(&mut self, name: &str, t: Instant) {
        if self.progress {
            eprintln!("stage {name} {:.1}s", t.elapsed().as_secs_f64());
        }
        self.stages.push((name.into(), t.elapsed().as_secs_f64()));
    }
}
