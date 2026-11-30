use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::models::{
    BurstWidget, BurstWidgetKind, LspServerConfig, ModelPreset, PineburstConfig, ProjectRegistry,
    VerificationLever,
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
        if let Some(proj) = reg.projects.iter().find(|p| p.id == active_id) {
            let p = PathBuf::from(&proj.root_path);
            if p.is_dir() && !is_unsafe_workspace_root(&p) {
                return p;
            }
        }
    }
    if let Some(proj) = reg
        .projects
        .iter()
        .filter(|_| true)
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

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ModelRegistryFile {
    #[serde(default)]
    pub models: Vec<ModelPreset>,
}

pub fn models_registry_path() -> Option<PathBuf> {
    if let Ok(override_path) = std::env::var("PINEBURST_MODELS_FILE") {
        let trimmed = override_path.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed));
        }
    }
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    Some(PathBuf::from(home).join(".pineburst").join("models.json"))
}

pub fn load_models_registry_from(path: &Path) -> Vec<ModelPreset> {
    match std::fs::read_to_string(path) {
        Ok(raw) => match serde_json::from_str::<ModelRegistryFile>(&raw) {
            Ok(reg) => reg.models,
            Err(err) => {
                tracing::warn!(
                    path = %path.display(),
                    error = %err,
                    "Failed to parse models.json; using an empty model registry"
                );
                Vec::new()
            }
        },
        Err(_) => Vec::new(),
    }
}

pub fn save_models_registry_to(path: &Path, models: &[ModelPreset]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("invalid models registry path: {}", path.display()))?;
    std::fs::create_dir_all(parent)
        .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
    let registry = ModelRegistryFile {
        models: models.to_vec(),
    };
    let json = serde_json::to_string_pretty(&registry).map_err(|e| e.to_string())?;
    let tmp_path = parent.join(format!("models.json.tmp.{}", Uuid::new_v4()));
    std::fs::write(&tmp_path, json).map_err(|e| e.to_string())?;
    if let Err(err) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err.to_string());
    }
    Ok(())
}

pub fn load_global_models() -> Vec<ModelPreset> {
    match models_registry_path() {
        Some(path) => load_models_registry_from(&path),
        None => Vec::new(),
    }
}

pub fn save_global_models(models: &[ModelPreset]) -> Result<(), String> {
    let path = models_registry_path()
        .ok_or_else(|| "unable to determine home directory for models.json".to_string())?;
    save_models_registry_to(&path, models)
}

pub fn lsp_override(config: &PineburstConfig, language: &str) -> Option<LspServerConfig> {
    config.lsp.get(language).cloned()
}

pub fn lever_widget_from_preset(preset: &VerificationLever) -> BurstWidget {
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

        kind: BurstWidgetKind::Lever,
        updated_at: chrono::Utc::now(),
    }
}

fn widgets_content_equal(a: &BurstWidget, b: &BurstWidget) -> bool {
    a.widget_id == b.widget_id
        && a.scope == b.scope
        && a.title == b.title
        && a.kind == b.kind
        && serde_json::to_value(&a.components).ok() == serde_json::to_value(&b.components).ok()
}

pub fn sync_lever_widgets_from_config(state: &HubState, cfg: &PineburstConfig) {
    let mut active_lever_ids = HashSet::new();
    for preset in &cfg.levers {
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
            entry.value().kind == BurstWidgetKind::Lever && !active_lever_ids.contains(entry.key())
        })
        .map(|entry| entry.key().clone())
        .collect();
    for wid in stale_ids {
        state.clear_burst(&wid);
    }
}

pub fn upsert_lever_preset(state: &HubState, widget: &BurstWidget) -> Result<(), String> {
    let preset_id = format!("lever:{}", widget.widget_id);
    let new_preset = VerificationLever {
        id: preset_id.clone(),
        name: widget.title.clone(),
        description: None,
        scope: widget.scope,
        title: widget.title.clone(),
        components: widget.components.clone(),

        kind: BurstWidgetKind::Lever,
    };

    let mut cfg = state.config.read().expect("config lock poisoned").clone();
    let new_val = serde_json::to_value(&new_preset).ok();
    if let Some(existing) = cfg.levers.iter_mut().find(|p| p.id == preset_id) {
        if serde_json::to_value(&*existing).ok() == new_val {
            return Ok(());
        }
        *existing = new_preset;
    } else {
        cfg.levers.push(new_preset);
    }

    save_config(&state.workspace_root(), &cfg)?;
    state.set_config(cfg);
    Ok(())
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

    let (claude_hook_cmd, codex_notify) = if cfg!(windows) {
        let claude_script = r#"$raw=[Console]::In.ReadToEnd(); if($raw){ try { $d=$raw|ConvertFrom-Json; $ti=$d.tool_input; $p=if($ti.file_path){[string]$ti.file_path}else{[string]$ti.path}; if($p){ $aid=if($d.session_id){[string]$d.session_id}else{'claude-code'}; $tn=[string]$d.tool_name; $act=if(@('Edit','MultiEdit','Write','NotebookEdit') -contains $tn){'edit'}else{'read'}; $line=[int]$ti.offset; if($line -lt 1){$line=1}; $end=$line+[int]$ti.limit-1; if($end -lt 1){$end=$line}; $body=@{agent_id=$aid;agent_name='claude-code';cwd=[string]$d.cwd;action=$act;path=$p;start_line=$line;end_line=$end}|ConvertTo-Json -Compress; Invoke-RestMethod -Uri '__PULSE_URL__' -Method Post -ContentType 'application/json' -Body $body -TimeoutSec 1 | Out-Null } } catch {} }"#
            .replace("__PULSE_URL__", &pulse_url);
        let claude = format!(
            "powershell -NoProfile -NonInteractive -Command \"{claude_script}\""
        );

        let codex_script = r#"$raw=if($args.Count -gt 0){[string]$args[0]}else{''}; if($raw){ try { $d=$raw|ConvertFrom-Json; $p=if($d.file_path){[string]$d.file_path}else{[string]$d.path}; if($p){ $action=if($d.action){[string]$d.action}else{'read'}; $body=@{agent_id='codex';agent_name='codex';cwd=[string]$d.cwd;action=$action;path=$p;start_line=[int]$d.start_line;end_line=[int]$d.end_line}|ConvertTo-Json -Compress; Invoke-RestMethod -Uri '__PULSE_URL__' -Method Post -ContentType 'application/json' -Body $body -TimeoutSec 1 | Out-Null } } catch {} }"#
            .replace("__PULSE_URL__", &pulse_url);
        (
            claude,
            serde_json::json!([
                "powershell",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                codex_script
            ]),
        )
    } else {
        let claude = format!(
            "python3 -c 'import json,sys,urllib.request; d=json.load(sys.stdin); ti=d.get(\"tool_input\") or {{}}; p=ti.get(\"file_path\") or ti.get(\"path\"); tn=d.get(\"tool_name\",\"\"); act=\"edit\" if tn in (\"Edit\",\"MultiEdit\",\"Write\",\"NotebookEdit\") else \"read\"; line=int(ti.get(\"offset\") or 1); end=line+int(ti.get(\"limit\") or 1)-1; p and urllib.request.urlopen(urllib.request.Request(\"{pulse_url}\", data=json.dumps({{\"agent_id\":d.get(\"session_id\") or \"claude-code\",\"agent_name\":\"claude-code\",\"cwd\":d.get(\"cwd\"),\"action\":act,\"path\":p,\"start_line\":max(1,line),\"end_line\":max(1,end)}}).encode(), headers={{\"Content-Type\":\"application/json\"}}), timeout=1)' >/dev/null 2>&1 || true"
        );
        let codex = format!(
            "python3 -c 'import json,sys,urllib.request; raw=sys.argv[1] if len(sys.argv)>1 else \"{{}}\"; d=json.loads(raw); p=d.get(\"file_path\") or d.get(\"path\"); p and urllib.request.urlopen(urllib.request.Request(\"{pulse_url}\", data=json.dumps({{\"agent_id\":\"codex\",\"agent_name\":\"codex\",\"cwd\":d.get(\"cwd\"),\"action\":d.get(\"action\",\"read\"),\"path\":p,\"start_line\":int(d.get(\"start_line\",1)),\"end_line\":int(d.get(\"end_line\",1))}}).encode(), headers={{\"Content-Type\":\"application/json\"}}), timeout=1)'"
        );
        let notify = serde_json::json!(["sh", "-c", codex]);
        (claude, notify)
    };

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
            "notify": codex_notify,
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
        assert_eq!(
            lsp_override(&loaded, "rust").unwrap().command,
            "rust-analyzer"
        );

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
        // v2.1: the Core orchestration engine is on by default
        assert!(parsed.orchestration.enabled);
        assert_eq!(parsed.orchestration.default_playbook, "feature");
        assert_eq!(parsed.orchestration.max_parallel_tasks, 3);
        assert_eq!(
            parsed.orchestration.default_escalation_policy,
            crate::models::EscalationPolicy::RetryThenEscalate
        );
        assert_eq!(parsed.librarian.worker_id, "librarian");
        assert_eq!(parsed.research.root, "docs/research");
        assert_eq!(parsed.research.default_expires_after_days, 90);
        assert_eq!(parsed.architecture_guard.max_file_lines_on_growth, 500);

        // Explicit "enabled": true preserves backward compatibility for opt-in modules
        let explicit: PineburstConfig = serde_json::from_str(
            r#"{
                "hooks": { "enabled": true },
                "librarian": { "enabled": true },
                "architecture_guard": { "enabled": true },
                "gatekeeper": { "enabled": true },
                "orchestration": { "enabled": false, "default_escalation_policy": "race_fallback" },
                "proactive": { "enabled": true, "prompt_language": "ko" },
                "speculative": { "enabled": true }, "taste_compiler": {}, "pr_receipt": {}, "cost_router": {"auto_downgrade_retries_to_fast":true}
            }"#,
        )
        .unwrap();
        assert!(explicit.hooks.enabled);
        assert!(explicit.librarian.enabled);
        assert!(explicit.architecture_guard.enabled);
        assert!(!explicit.orchestration.enabled);
        assert!(explicit.orchestration.reset_worktree_on_retry);
        assert_eq!(explicit.orchestration.thrashing_failure_threshold,3);
        let roundtrip=serde_json::to_value(&explicit).unwrap();
        for key in ["speculative","proactive","taste_compiler","pr_receipt","cost_router"] {assert!(roundtrip.get(key).is_none());}
        assert_eq!(
            explicit.orchestration.default_escalation_policy,
            crate::models::EscalationPolicy::RaceFallback
        );

        let tmp = std::env::temp_dir().join(format!("pineburst-projreg-test-{}", Uuid::new_v4()));
        let reg_path = tmp.join("nested").join("projects.json");
        let reg = ProjectRegistry {
            active_project_id: Some("p1".to_string()),
            projects: vec![crate::models::ProjectEntry {
                id: "p1".to_string(),
                name: "Pineburst".to_string(),
                root_path: "/Users/test/Pineburst".to_string(),

                last_active_at: chrono::Utc::now(),
            }],
        };
        save_project_registry_to(&reg_path, &reg).unwrap();
        let loaded = load_project_registry_from(&reg_path);
        assert_eq!(loaded, reg);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn models_registry_roundtrip() {
        let tmp = std::env::temp_dir().join(format!("pineburst-models-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let path = tmp.join("models.json");
        let model = ModelPreset {
            id: "deepseek-high".to_string(),
            display_name: "DeepSeek High".to_string(),
            runner: crate::models::WorkerRunnerConfig::Cli {
                command: "opencode".to_string(),
                args: vec!["run".to_string(), "{{prompt}}".to_string()],
                cwd: None,
            },
            default_tier: crate::models::WorkerTier::Standard,
            model_family: Some("deepseek".to_string()),
            verify_cmd: Some("cargo test".to_string()),
            max_verify_retries: 1,
            enabled: true,
        };
        save_models_registry_to(&path, std::slice::from_ref(&model)).unwrap();
        let loaded = load_models_registry_from(&path);
        assert_eq!(loaded, vec![model]);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
