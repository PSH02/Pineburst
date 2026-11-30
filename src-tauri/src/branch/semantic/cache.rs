//! `.pineburst/semantic-graph-cache.json` persistence (per-scope graph + Merkle leaf hashes).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::models::SemanticGraph;

pub const CACHE_FILE_VERSION: u32 = 1;

/// Serializes read-modify-write cycles on the cache file across builds and watcher updates.
pub static CACHE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedScope {
    pub graph: SemanticGraph,
    /// symbol key → sha256(normalized body)
    #[serde(default)]
    pub symbol_hashes: BTreeMap<String, String>,
    /// L1 id → member symbol keys
    #[serde(default)]
    pub l1_members: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticCacheFile {
    pub version: u32,
    #[serde(default)]
    pub scopes: BTreeMap<String, CachedScope>,
}

impl Default for SemanticCacheFile {
    fn default() -> Self {
        Self {
            version: CACHE_FILE_VERSION,
            scopes: BTreeMap::new(),
        }
    }
}

pub fn cache_path(workspace_root: &Path) -> PathBuf {
    workspace_root.join(".pineburst").join("semantic-graph-cache.json")
}

pub fn load(workspace_root: &Path) -> SemanticCacheFile {
    let path = cache_path(workspace_root);
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return SemanticCacheFile::default();
    };
    match serde_json::from_str::<SemanticCacheFile>(&raw) {
        Ok(file) if file.version == CACHE_FILE_VERSION => file,
        _ => SemanticCacheFile::default(),
    }
}

pub fn save(workspace_root: &Path, file: &SemanticCacheFile) -> Result<(), String> {
    let path = cache_path(workspace_root);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create cache dir: {e}"))?;
    }
    let data = serde_json::to_string(file).map_err(|e| format!("serialize cache: {e}"))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, data).map_err(|e| format!("write cache: {e}"))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("commit cache: {e}"))
}

pub fn load_scope(workspace_root: &Path, scope: &str) -> Option<CachedScope> {
    let _guard = CACHE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    load(workspace_root).scopes.remove(scope)
}

pub fn store_scope(workspace_root: &Path, scope: &str, entry: CachedScope) -> Result<(), String> {
    let _guard = CACHE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut file = load(workspace_root);
    file.scopes.insert(scope.to_string(), entry);
    save(workspace_root, &file)
}

/// Apply `f` to every cached scope under the lock and persist if it returns true for any scope.
pub fn update_scopes<F>(workspace_root: &Path, mut f: F) -> Result<Vec<String>, String>
where
    F: FnMut(&str, &mut CachedScope) -> bool,
{
    let _guard = CACHE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut file = load(workspace_root);
    let mut changed = Vec::new();
    for (scope, entry) in file.scopes.iter_mut() {
        if f(scope, entry) {
            changed.push(scope.clone());
        }
    }
    if !changed.is_empty() {
        save(workspace_root, &file)?;
    }
    Ok(changed)
}
