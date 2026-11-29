use std::path::{Path, PathBuf};

use crate::models::PineburstConfig;

pub const CONFIG_FILE_NAME: &str = ".pineburst.json";

pub fn config_path(workspace_root: &Path) -> PathBuf {
    workspace_root.join(CONFIG_FILE_NAME)
}

pub fn load_config(workspace_root: &Path) -> PineburstConfig {
    let path = config_path(workspace_root);
    match std::fs::read_to_string(&path) {
        Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
        Err(_) => PineburstConfig::default(),
    }
}

pub fn save_config(workspace_root: &Path, config: &PineburstConfig) -> Result<(), String> {
    let path = config_path(workspace_root);
    let json = serde_json::to_string_pretty(config).map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| e.to_string())
}
