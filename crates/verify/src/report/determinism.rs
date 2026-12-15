use anyhow::Result;
use serde_json::{json, Value};
use std::path::Path;

fn differing_layers(a: &[u8], b: &[u8]) -> Vec<String> {
    let (Ok(Value::Object(a)), Ok(Value::Object(b))) = (serde_json::from_slice::<Value>(a), serde_json::from_slice::<Value>(b)) else {
        return vec!["(not both JSON objects)".into()];
    };
    let mut keys: Vec<&String> = a.keys().chain(b.keys()).collect();
    keys.sort();
    keys.dedup();
    keys.into_iter().filter(|k| a.get(*k) != b.get(*k)).cloned().collect()
}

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
