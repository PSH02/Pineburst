use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::models::{
    BurstPreset, BurstWidget, BurstWidgetKind, LspServerConfig, PineburstConfig, ProjectRegistry,
};
use crate::state::HubState;

pub const CONFIG_FILE_NAME: &str = ".pineburst.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HubDiscoveryInfo {
    pub port: u16,
    pub pid: u32,
    pub workspace: String,
}

pub fn is_unsafe_workspace_root(path: &Path) -> bool {
    let canon = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    if canon == Path::new("/") {
        return true;
    }
    if let Some(home) = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
    {
        let canon_home = home.canonicalize().unwrap_or(home);
        if canon == canon_home {
            return true;
        }
    }
    false
}

pub fn resolve_default_workspace() -> PathBuf {
    if let Ok(cwd) = std::env::current_dir() {
        if !is_unsafe_workspace_root(&cwd) {
            return cwd;
        }
    }
    let reg = load_project_registry();
    if let Some(active_id) = reg.active_project_id.as_deref() {
        if let Some(proj) = reg
            .projects
            .iter()
            .find(|p| p.id == active_id && !p.hidden)
        {
            let p = PathBuf::from(&proj.root_path);
            if p.is_dir() && !is_unsafe_workspace_root(&p) {
                return p;
            }
        }
    }
    if let Some(proj) = reg
        .projects
        .iter()
        .filter(|p| !p.hidden)
        .max_by_key(|p| p.last_active_at)
    {
        let p = PathBuf::from(&proj.root_path);
        if p.is_dir() && !is_unsafe_workspace_root(&p) {
            return p;
        }
    }
    if let Some(home) = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
    {
        let standby = home.join(".pineburst").join("standby");
        let _ = std::fs::create_dir_all(&standby);
        return standby;
    }
    std::env::temp_dir().join("pineburst-standby")
}

pub fn config_path(workspace_root: &Path) -> PathBuf {
    workspace_root.join(CONFIG_FILE_NAME)
}

pub fn load_config(workspace_root: &Path) -> PineburstConfig {
    let path = config_path(workspace_root);
    match std::fs::read_to_string(&path) {
        Ok(raw) => match serde_json::from_str(&raw) {
            Ok(cfg) => cfg,
            Err(err) => {
                tracing::warn!(path = %path.display(), error = %err, "Failed to parse .pineburst.json; using defaults");
                PineburstConfig::default()
            }
        },
        Err(_) => PineburstConfig::default(),
    }
}

pub fn save_config(workspace_root: &Path, config: &PineburstConfig) -> Result<(), String> {
    let path = config_path(workspace_root);
    let json = serde_json::to_string_pretty(config).map_err(|e| e.to_string())?;
    let tmp_path = workspace_root.join(format!(".pineburst.json.tmp.{}", Uuid::new_v4()));
    std::fs::write(&tmp_path, json).map_err(|e| e.to_string())?;
    if let Err(err) = std::fs::rename(&tmp_path, &path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err.to_string());
    }
    Ok(())
}

pub fn hub_discovery_path() -> Option<PathBuf> {
    if let Ok(override_path) = std::env::var("PINEBURST_HUB_FILE") {
        let trimmed = override_path.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed));
        }
    }
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    Some(PathBuf::from(home).join(".pineburst").join("hub.json"))
}

pub fn write_hub_discovery(info: &HubDiscoveryInfo) -> Result<PathBuf, String> {
    let path = hub_discovery_path()
        .ok_or_else(|| "unable to determine home directory for hub.json".to_string())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
    }
    let payload = serde_json::to_string_pretty(info).map_err(|e| e.to_string())?;
    std::fs::write(&path, payload)
        .map_err(|e| format!("failed to write {}: {e}", path.display()))?;
    Ok(path)
}

pub fn read_hub_discovery() -> Option<HubDiscoveryInfo> {
    let path = hub_discovery_path()?;
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn projects_registry_path() -> Option<PathBuf> {
    if let Ok(override_path) = std::env::var("PINEBURST_PROJECTS_FILE") {
        let trimmed = override_path.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed));
        }
    }
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    Some(PathBuf::from(home).join(".pineburst").join("projects.json"))
}

pub fn load_project_registry_from(path: &Path) -> ProjectRegistry {
    match std::fs::read_to_string(path) {
        Ok(raw) => match serde_json::from_str(&raw) {
            Ok(reg) => reg,
            Err(err) => {
                tracing::warn!(
                    path = %path.display(),
                    error = %err,
                    "Failed to parse projects.json; using default empty registry"
                );
                ProjectRegistry::default()
            }
        },
        Err(_) => ProjectRegistry::default(),
    }
}

pub fn save_project_registry_to(path: &Path, registry: &ProjectRegistry) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("invalid projects registry path: {}", path.display()))?;
    std::fs::create_dir_all(parent)
        .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
    let json = serde_json::to_string_pretty(registry).map_err(|e| e.to_string())?;
    let tmp_path = parent.join(format!("projects.json.tmp.{}", Uuid::new_v4()));
    std::fs::write(&tmp_path, json).map_err(|e| e.to_string())?;
    if let Err(err) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err.to_string());
    }
    Ok(())
}

pub fn load_project_registry() -> ProjectRegistry {
    match projects_registry_path() {
        Some(path) => load_project_registry_from(&path),
        None => ProjectRegistry::default(),
    }
}

pub fn save_project_registry(registry: &ProjectRegistry) -> Result<(), String> {
    let path = projects_registry_path()
        .ok_or_else(|| "unable to determine home directory for projects.json".to_string())?;
    save_project_registry_to(&path, registry)
}

pub fn lsp_override(config: &PineburstConfig, language: &str) -> Option<LspServerConfig> {
    config.lsp.get(language).cloned()
}

pub fn save_preset(
    state: &HubState,
    widget: BurstWidget,
    name: Option<String>,
) -> Result<PineburstConfig, String> {
    let mut cfg = state.config.read().expect("config lock poisoned").clone();
    let preset = BurstPreset {
        id: Uuid::new_v4().to_string(),
        name: name
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| widget.title.clone()),
        description: None,
        scope: widget.scope,
        title: widget.title,
        components: widget.components,
        ui_uri: widget.ui_uri,
        ui_html: widget.ui_html,
        kind: widget.kind,
    };
    cfg.presets.push(preset);
    save_config(&state.workspace_root(), &cfg)?;
    state.set_config(cfg.clone());
    Ok(cfg)
}

pub fn apply_preset(state: &HubState, preset_id: &str) -> Result<BurstWidget, String> {
    let cfg = state.config.read().expect("config lock poisoned").clone();
    let preset = cfg
        .presets
        .into_iter()
        .find(|p| p.id == preset_id)
        .ok_or_else(|| format!("preset not found: {preset_id}"))?;
    let widget = BurstWidget {
        widget_id: if preset.kind == BurstWidgetKind::Lever {
            preset
                .id
                .strip_prefix("lever:")
                .unwrap_or(&preset.id)
                .to_string()
        } else {
            format!("preset:{}", preset.id)
        },
        scope: preset.scope,
        agent_id: None,
        agent_name: None,
        title: preset.title,
        components: preset.components,
        ui_uri: preset.ui_uri,
        ui_html: preset.ui_html,
        kind: preset.kind,
        updated_at: chrono::Utc::now(),
    };
    state.upsert_burst(widget.clone());
    Ok(widget)
}

pub fn lever_widget_from_preset(preset: &BurstPreset) -> BurstWidget {
    let widget_id = preset
        .id
        .strip_prefix("lever:")
        .unwrap_or(&preset.id)
        .to_string();
    BurstWidget {
        widget_id,
        scope: preset.scope,
        agent_id: None,
        agent_name: None,
        title: preset.title.clone(),
        components: preset.components.clone(),
        ui_uri: preset.ui_uri.clone(),
        ui_html: preset.ui_html.clone(),
        kind: BurstWidgetKind::Lever,
        updated_at: chrono::Utc::now(),
    }
}

fn widgets_content_equal(a: &BurstWidget, b: &BurstWidget) -> bool {
    a.widget_id == b.widget_id
        && a.scope == b.scope
        && a.title == b.title
        && a.ui_uri == b.ui_uri
        && a.ui_html == b.ui_html
        && a.kind == b.kind
        && serde_json::to_value(&a.components).ok() == serde_json::to_value(&b.components).ok()
}

pub fn sync_lever_widgets_from_config(state: &HubState, cfg: &PineburstConfig) {
    let mut active_lever_ids = HashSet::new();
    for preset in &cfg.presets {
        if preset.kind != BurstWidgetKind::Lever {
            continue;
        }
        let widget = lever_widget_from_preset(preset);
        active_lever_ids.insert(widget.widget_id.clone());
        let unchanged = state
            .widgets
            .get(&widget.widget_id)
            .is_some_and(|existing| widgets_content_equal(existing.value(), &widget));
        if !unchanged {
            state.upsert_burst(widget);
        }
    }

    let stale_ids: Vec<String> = state
        .widgets
        .iter()
        .filter(|entry| {
            entry.value().kind == BurstWidgetKind::Lever
                && !active_lever_ids.contains(entry.key())
        })
        .map(|entry| entry.key().clone())
        .collect();
    for wid in stale_ids {
        state.clear_burst(&wid);
    }
}

pub fn upsert_lever_preset(state: &HubState, widget: &BurstWidget) -> Result<(), String> {
    let preset_id = format!("lever:{}", widget.widget_id);
    let new_preset = BurstPreset {
        id: preset_id.clone(),
        name: widget.title.clone(),
        description: None,
        scope: widget.scope,
        title: widget.title.clone(),
        components: widget.components.clone(),
        ui_uri: widget.ui_uri.clone(),
        ui_html: widget.ui_html.clone(),
        kind: BurstWidgetKind::Lever,
    };

    let mut cfg = state.config.read().expect("config lock poisoned").clone();
    let new_val = serde_json::to_value(&new_preset).ok();
    if let Some(existing) = cfg.presets.iter_mut().find(|p| p.id == preset_id) {
        if serde_json::to_value(&*existing).ok() == new_val {
            return Ok(());
        }
        *existing = new_preset;
    } else {
        cfg.presets.push(new_preset);
    }

    save_config(&state.workspace_root(), &cfg)?;
    state.set_config(cfg);
    Ok(())
}

pub fn delete_preset(state: &HubState, preset_id: &str) -> Result<PineburstConfig, String> {
    let mut cfg = state.config.read().expect("config lock poisoned").clone();
    cfg.presets.retain(|p| p.id != preset_id);
    save_config(&state.workspace_root(), &cfg)?;
    state.set_config(cfg.clone());
    sync_lever_widgets_from_config(state, &cfg);
    Ok(cfg)
}

pub fn update_workspace_config(
    state: &HubState,
    config: PineburstConfig,
) -> Result<PineburstConfig, String> {
    save_config(&state.workspace_root(), &config)?;
    state.set_config(config.clone());
    sync_lever_widgets_from_config(state, &config);
    crate::worker_pool::sync_workers_from_config(state);
    Ok(config)
}

pub fn generate_hooks_config(port: u16) -> serde_json::Value {
    let pulse_url = format!("http://127.0.0.1:{port}/pulse");
    let mcp_url = format!("http://127.0.0.1:{port}/mcp");

    let claude_hook_cmd = format!(
        "python3 -c 'import json,sys,urllib.request; d=json.load(sys.stdin); ti=d.get(\"tool_input\") or {{}}; p=ti.get(\"file_path\") or ti.get(\"path\"); tn=d.get(\"tool_name\",\"\"); act=\"edit\" if tn in (\"Edit\",\"MultiEdit\",\"Write\",\"NotebookEdit\") else \"read\"; line=int(ti.get(\"offset\") or 1); end=line+int(ti.get(\"limit\") or 1)-1; p and urllib.request.urlopen(urllib.request.Request(\"{pulse_url}\", data=json.dumps({{\"agent_id\":d.get(\"session_id\") or \"claude-code\",\"agent_name\":\"claude-code\",\"cwd\":d.get(\"cwd\"),\"action\":act,\"path\":p,\"start_line\":max(1,line),\"end_line\":max(1,end)}}).encode(), headers={{\"Content-Type\":\"application/json\"}}), timeout=1)' >/dev/null 2>&1 || true"
    );

    let codex_hook_cmd = format!(
        "python3 -c 'import json,sys,urllib.request; raw=sys.argv[1] if len(sys.argv)>1 else \"{{}}\"; d=json.loads(raw); p=d.get(\"file_path\") or d.get(\"path\"); p and urllib.request.urlopen(urllib.request.Request(\"{pulse_url}\", data=json.dumps({{\"agent_id\":\"codex\",\"agent_name\":\"codex\",\"cwd\":d.get(\"cwd\"),\"action\":d.get(\"action\",\"read\"),\"path\":p,\"start_line\":int(d.get(\"start_line\",1)),\"end_line\":int(d.get(\"end_line\",1))}}).encode(), headers={{\"Content-Type\":\"application/json\"}}), timeout=1)'"
    );

    serde_json::json!({
        "port": port,
        "pulse_url": pulse_url,
        "mcp_url": mcp_url,
        "claude_code": {
            "hooks": {
                "PreToolUse": [
                    {
                        "matcher": "Read|Edit|MultiEdit|Write",
                        "hooks": [
                            {
                                "type": "command",
                                "command": claude_hook_cmd
                            }
                        ]
                    }
                ],
                "PostToolUse": [
                    {
                        "matcher": "Edit|MultiEdit|Write",
                        "hooks": [
                            {
                                "type": "command",
                                "command": claude_hook_cmd
                            }
                        ]
                    }
                ]
            },
            "mcpServers": {
                "pineburst": {
                    "command": "pine",
                    "args": ["--mcp-stdio", "--agent", "claude-code"]
                }
            }
        },
        "codex": {
            "mcp_servers": {
                "pineburst": {
                    "command": "pine",
                    "args": ["--mcp-stdio", "--agent", "codex"]
                }
            },
            "notify": [
                "sh",
                "-c",
                codex_hook_cmd
            ],
            "pulse_example": {
                "method": "POST",
                "url": pulse_url,
                "body": {
                    "agent_id": "codex",
                    "agent_name": "codex",
                    "action": "edit",
                    "path": "src/main.rs",
                    "start_line": 1,
                    "end_line": 10
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_roundtrip_and_hooks_generation() {
        let tmp = std::env::temp_dir().join(format!("pineburst-cfg-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let mut cfg = PineburstConfig::default();
        cfg.lsp.insert(
            "rust".to_string(),
            LspServerConfig {
                command: "rust-analyzer".to_string(),
                args: vec![],
            },
        );
        save_config(&tmp, &cfg).unwrap();
        let loaded = load_config(&tmp);
        assert_eq!(lsp_override(&loaded, "rust").unwrap().command, "rust-analyzer");

        let hooks = generate_hooks_config(47831);
        assert_eq!(hooks["pulse_url"], "http://127.0.0.1:47831/pulse");
        assert!(hooks["claude_code"]["hooks"]["PreToolUse"].is_array());
        assert!(hooks["claude_code"]["hooks"]["PostToolUse"].is_array());
        assert!(hooks["codex"]["mcp_servers"]["pineburst"].is_object());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn phase6_config_defaults_and_project_registry_roundtrip() {
        let parsed: PineburstConfig = serde_json::from_str("{}").unwrap();
        assert!(parsed.worker_pool.enabled);
        assert!(!parsed.hooks.enabled);
        assert!(!parsed.librarian.enabled);
        assert!(!parsed.architecture_guard.enabled);
        assert!(!parsed.gatekeeper.enabled);
        // v2.1: the Core orchestration engine is on by default
        assert!(parsed.orchestration.enabled);
        assert_eq!(parsed.orchestration.default_playbook, "feature");
        assert_eq!(parsed.orchestration.max_parallel_tasks, 3);
        assert_eq!(
            parsed.orchestration.default_escalation_policy,
            crate::models::EscalationPolicy::RetryThenEscalate
        );
        assert!(!parsed.proactive.enabled);
        assert_eq!(parsed.librarian.worker_id, "librarian");
        assert_eq!(parsed.librarian.tidy_rules.max_moves_per_plan, 20);
        assert!(parsed.librarian.tidy_rules.require_approval);
        assert_eq!(parsed.research.root, "docs/research");
        assert_eq!(parsed.research.default_expires_after_days, 90);
        assert_eq!(parsed.architecture_guard.max_file_lines_on_growth, 500);
        assert_eq!(parsed.gatekeeper.default_lease_ttl_sec, 300);
        assert_eq!(parsed.proactive.prompt_language, "en");
        assert_eq!(parsed.proactive.max_per_hour, 3);
        assert_eq!(parsed.proactive.triggers.thrashing.failure_threshold, 3);

        // Explicit "enabled": true preserves backward compatibility for opt-in modules
        let explicit: PineburstConfig = serde_json::from_str(
            r#"{
                "hooks": { "enabled": true },
                "librarian": { "enabled": true },
                "architecture_guard": { "enabled": true },
                "gatekeeper": { "enabled": true },
                "orchestration": { "enabled": false, "default_escalation_policy": "race_fallback" },
                "proactive": { "enabled": true, "prompt_language": "ko" }
            }"#,
        )
        .unwrap();
        assert!(explicit.hooks.enabled);
        assert!(explicit.librarian.enabled);
        assert!(explicit.architecture_guard.enabled);
        assert!(explicit.gatekeeper.enabled);
        assert!(!explicit.orchestration.enabled);
        assert_eq!(
            explicit.orchestration.default_escalation_policy,
            crate::models::EscalationPolicy::RaceFallback
        );
        assert!(explicit.proactive.enabled);
        assert_eq!(explicit.proactive.prompt_language, "ko");

        let tmp = std::env::temp_dir().join(format!("pineburst-projreg-test-{}", Uuid::new_v4()));
        let reg_path = tmp.join("nested").join("projects.json");
        let reg = ProjectRegistry {
            active_project_id: Some("p1".to_string()),
            projects: vec![crate::models::ProjectEntry {
                id: "p1".to_string(),
                name: "Pineburst".to_string(),
                root_path: "/Users/test/Pineburst".to_string(),
                pinned: true,
                hidden: false,
                last_active_at: chrono::Utc::now(),
            }],
        };
        save_project_registry_to(&reg_path, &reg).unwrap();
        let loaded = load_project_registry_from(&reg_path);
        assert_eq!(loaded, reg);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
