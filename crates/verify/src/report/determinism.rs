//! Determinism (EVL-056): the same inputs give the same map. The place is rebuilt from the same
//! cached sources (by the caller, which runs the whole pipeline) and the new map.json and game.json
//! are compared byte for byte with the ones on disk; where they differ, the first differing top
//! level layers are named so the cause can be found. Fill's random choices carry their seed in the
//! ledger, so a rebuild with the same seed must give the same bytes too.

use anyhow::Result;
use serde_json::{json, Value};
use std::path::Path;

/// top-level keys whose values differ between two JSON documents
fn differing_layers(a: &[u8], b: &[u8]) -> Vec<String> {
    let (Ok(Value::Object(a)), Ok(Value::Object(b))) = (serde_json::from_slice::<Value>(a), serde_json::from_slice::<Value>(b)) else {
        return vec!["(not both JSON objects)".into()];
    };
    let mut keys: Vec<&String> = a.keys().chain(b.keys()).collect();
    keys.sort();
    keys.dedup();
    keys.into_iter().filter(|k| a.get(*k) != b.get(*k)).cloned().collect()
}

/// compare a rebuild's files with the ones in `dir`; writes determinism.json and returns whether
/// every file is identical
pub fn compare(dir: &Path, rebuilt: &[(&str, Vec<u8>)]) -> Result<bool> {
    let mut files = serde_json::Map::new();
    let mut same = true;
    for (name, bytes) in rebuilt {
        let old = std::fs::read(dir.join(name))?;
        let eq = old == *bytes;
        same &= eq;
        files.insert((*name).into(), json!({"identical": eq, "bytes_on_disk": old.len(), "bytes_rebuilt": bytes.len(), "differing_layers": if eq { vec![] } else { differing_layers(&old, bytes) }}));
    }
    std::fs::write(dir.join("determinism.json"), serde_json::to_vec_pretty(&json!({"identical": same, "files": files}))?)?;
    Ok(same)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_layers_that_differ() {
        assert_eq!(differing_layers(br#"{"a":1,"b":[1,2]}"#, br#"{"a":1,"b":[2,1]}"#), vec!["b".to_string()]);
        let dir = std::env::temp_dir().join("verify_determinism");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("map.json"), br#"{"a":1}"#).unwrap();
        assert!(compare(&dir, &[("map.json", br#"{"a":1}"#.to_vec())]).unwrap());
        assert!(!compare(&dir, &[("map.json", br#"{"a":2}"#.to_vec())]).unwrap());
    }
}
