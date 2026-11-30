use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use clap::{Args, ValueEnum};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::config;
use crate::hub::DEFAULT_HUB_PORT;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClientKind {
    ClaudeCode,
    Codex,
    Cursor,
    OpenCode,
    Antigravity,
}

impl ClientKind {
    pub const ALL: [ClientKind; 5] = [
        ClientKind::ClaudeCode,
        ClientKind::Codex,
        ClientKind::Cursor,
        ClientKind::OpenCode,
        ClientKind::Antigravity,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ClientKind::ClaudeCode => "claude-code",
            ClientKind::Codex => "codex",
            ClientKind::Cursor => "cursor",
            ClientKind::OpenCode => "opencode",
            ClientKind::Antigravity => "antigravity",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            ClientKind::ClaudeCode => "Claude Code",
            ClientKind::Codex => "Codex",
            ClientKind::Cursor => "Cursor",
            ClientKind::OpenCode => "OpenCode",
            ClientKind::Antigravity => "Antigravity",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Scope {
    User,
    Project,
}

impl Scope {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "user" => Ok(Scope::User),
            "project" => Ok(Scope::Project),
            other => Err(format!(
                "invalid --scope '{other}'; expected 'user' or 'project'"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Scope::User => "user",
            Scope::Project => "project",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentSelection {
    Auto,
    All,
    Single(ClientKind),
}

impl AgentSelection {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "auto" => Ok(AgentSelection::Auto),
            "all" => Ok(AgentSelection::All),
            "claude-code" | "claude" | "cc" | "claude_code" | "claudecode" => {
                Ok(AgentSelection::Single(ClientKind::ClaudeCode))
            }
            "codex" | "openai-codex" => Ok(AgentSelection::Single(ClientKind::Codex)),
            "cursor" => Ok(AgentSelection::Single(ClientKind::Cursor)),
            "opencode" | "open-code" | "open_code" => {
                Ok(AgentSelection::Single(ClientKind::OpenCode))
            }
            "antigravity" | "anti-gravity" | "agy" => {
                Ok(AgentSelection::Single(ClientKind::Antigravity))
            }
            other => Err(format!(
                "invalid --agent '{other}'; expected one of: auto, all, claude-code (claude, cc), codex, cursor, opencode, antigravity"
            )),
        }
    }
}

pub const RUN_IN_PINE_SKILL_MD: &str = include_str!("../../skills/run-in-pine/SKILL.md");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum SetupMode {
    SkillOnly,
    Full,
}

#[derive(Debug, Clone, Args)]
pub struct SetupArgs {
    /// Installation mode (defaults to skill-only; --hooks selects full)
    #[arg(long, value_enum)]
    pub mode: Option<SetupMode>,

    /// Target client: auto | all | claude-code | codex | cursor | opencode | antigravity
    #[arg(long, default_value = "auto")]
    pub agent: String,

    /// Config scope: user | project
    #[arg(long, default_value = "user")]
    pub scope: String,

    /// Select full mode and install Claude Code Pulse hooks
    #[arg(long, overrides_with = "no_hooks")]
    pub hooks: bool,

    /// Disable Pulse hook installation
    #[arg(long = "no-hooks", overrides_with = "hooks")]
    pub no_hooks: bool,

    /// Pineburst Hub port for Pulse hooks
    #[arg(long, default_value_t = DEFAULT_HUB_PORT)]
    pub port: u16,

    /// Path to `pine` binary (defaults to current_exe if named `pine`, else "pine")
    #[arg(long)]
    pub binary: Option<PathBuf>,

    /// Override $HOME directory (for isolated testing)
    #[arg(long)]
    pub home: Option<PathBuf>,

    /// Override project directory for --scope project (defaults to current working directory)
    #[arg(long)]
    pub project_dir: Option<PathBuf>,

    /// Show planned changes without modifying any files
    #[arg(long)]
    pub dry_run: bool,

    /// Output structured JSON
    #[arg(long)]
    pub json: bool,
}

impl SetupArgs {
    pub fn hooks_enabled(&self) -> bool {
        self.mode.unwrap_or(if self.hooks {
            SetupMode::Full
        } else {
            SetupMode::SkillOnly
        }) == SetupMode::Full
            && !self.no_hooks
    }
}

#[derive(Debug, Clone, Args)]
pub struct DoctorArgs {
    /// Optional client filter (defaults to inspecting all 5 clients)
    #[arg(long)]
    pub agent: Option<String>,

    /// Config scope to inspect: user | project
    #[arg(long, default_value = "user")]
    pub scope: String,

    /// Pineburst Hub port to probe
    #[arg(long, default_value_t = DEFAULT_HUB_PORT)]
    pub port: u16,

    /// Override $HOME directory (for isolated testing)
    #[arg(long)]
    pub home: Option<PathBuf>,

    /// Override project directory for --scope project (defaults to current working directory)
    #[arg(long)]
    pub project_dir: Option<PathBuf>,

    /// Output structured JSON
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Clone, Args)]
pub struct UninstallArgs {
    /// Target client: all | auto | claude-code | codex | cursor | opencode | antigravity
    #[arg(long, default_value = "all")]
    pub agent: String,

    /// Config scope: user | project
    #[arg(long, default_value = "user")]
    pub scope: String,

    /// Also remove Pulse hooks from Claude Code (enabled by default)
    #[arg(long, overrides_with = "no_hooks")]
    pub hooks: bool,

    /// Keep Pulse hooks when uninstalling MCP configuration
    #[arg(long = "no-hooks", overrides_with = "hooks")]
    pub no_hooks: bool,

    /// Override $HOME directory (for isolated testing)
    #[arg(long)]
    pub home: Option<PathBuf>,

    /// Override project directory for --scope project (defaults to current working directory)
    #[arg(long)]
    pub project_dir: Option<PathBuf>,

    /// Show planned removals without modifying any files
    #[arg(long)]
    pub dry_run: bool,

    /// Output structured JSON
    #[arg(long)]
    pub json: bool,
}

impl UninstallArgs {
    pub fn remove_hooks(&self) -> bool {
        !self.no_hooks
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FileChangeKind {
    Created,
    Updated,
    Unchanged,
    Removed,
    NotFound,
}

impl FileChangeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            FileChangeKind::Created => "created",
            FileChangeKind::Updated => "updated",
            FileChangeKind::Unchanged => "unchanged",
            FileChangeKind::Removed => "removed",
            FileChangeKind::NotFound => "not-found",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileActionReport {
    pub client: ClientKind,
    pub kind: String,
    pub path: String,
    pub action: FileChangeKind,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetupReport {
    pub mode: SetupMode,
    pub ok: bool,
    pub dry_run: bool,
    pub scope: Scope,
    pub hooks: bool,
    pub port: u16,
    pub binary: String,
    pub selected_clients: Vec<ClientKind>,
    pub changes: Vec<FileActionReport>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UninstallReport {
    pub ok: bool,
    pub dry_run: bool,
    pub scope: Scope,
    pub hooks: bool,
    pub selected_clients: Vec<ClientKind>,
    pub changes: Vec<FileActionReport>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BinaryCheck {
    pub found: bool,
    pub resolved: Option<String>,
    pub in_path: Option<String>,
    pub current_exe: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HubHealthCheck {
    pub url: String,
    pub reachable: bool,
    pub status_code: Option<u16>,
    pub workspace: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClientDoctorStatus {
    pub skill_path: String,
    pub skill_installed: bool,
    pub skill_up_to_date: bool,
    pub client: ClientKind,
    pub mcp_path: String,
    pub mcp_file_exists: bool,
    pub mcp_configured: bool,
    pub mcp_command: Option<String>,
    pub mcp_args: Option<Vec<String>>,
    pub hooks_path: Option<String>,
    pub hooks_file_exists: Option<bool>,
    pub pre_tool_use_hook: Option<bool>,
    pub post_tool_use_hook: Option<bool>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoctorReport {
    pub ok: bool,
    pub scope: Scope,
    pub port: u16,
    pub binary: BinaryCheck,
    pub hub: HubHealthCheck,
    pub clients: Vec<ClientDoctorStatus>,
}

pub fn resolve_home(override_home: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(p) = override_home {
        return Ok(p.to_path_buf());
    }
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .ok_or_else(|| "unable to determine home directory ($HOME)".to_string())
}

pub fn resolve_project_dir(override_dir: Option<&Path>) -> Result<PathBuf, String> {
    match override_dir {
        Some(p) => Ok(p.to_path_buf()),
        None => std::env::current_dir()
            .map_err(|e| format!("unable to determine current directory: {e}")),
    }
}

pub fn resolve_pine_binary(explicit: Option<&Path>) -> String {
    if let Some(p) = explicit {
        return p.to_string_lossy().into_owned();
    }
    if let Ok(exe) = std::env::current_exe() {
        let is_pine = exe
            .file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|stem| stem.eq_ignore_ascii_case("pine"));
        if is_pine {
            return exe.to_string_lossy().into_owned();
        }
    }
    "pine".to_string()
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn find_binary_in_path_env(name: &str, path_var: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    let path_var = path_var?;
    #[cfg(windows)]
    let bin_names = [
        format!("{name}.exe"),
        format!("{name}.cmd"),
        name.to_string(),
    ];
    #[cfg(not(windows))]
    let bin_names = [name.to_string()];

    for dir in std::env::split_paths(path_var) {
        for bin in &bin_names {
            let candidate = dir.join(bin);
            if is_executable_file(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

fn find_pine_in_path() -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH");
    find_binary_in_path_env("pine", path_var.as_deref())
}

pub fn check_pine_binary() -> BinaryCheck {
    let in_path = find_pine_in_path().map(|p| p.to_string_lossy().into_owned());
    let current_exe = std::env::current_exe().ok().and_then(|p| {
        let is_pine = p
            .file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|stem| stem.eq_ignore_ascii_case("pine"));
        is_pine.then(|| p.to_string_lossy().into_owned())
    });
    let resolved = in_path.clone().or_else(|| current_exe.clone());
    BinaryCheck {
        found: resolved.is_some(),
        resolved,
        in_path,
        current_exe,
    }
}

pub fn detect_clients(home: &Path, project_dir: Option<&Path>, scope: Scope) -> Vec<ClientKind> {
    let mut detected = BTreeSet::new();

    if home.join(".claude.json").exists() || home.join(".claude").exists() {
        detected.insert(ClientKind::ClaudeCode);
    }
    if home.join(".codex").exists() {
        detected.insert(ClientKind::Codex);
    }
    if home.join(".cursor").exists() {
        detected.insert(ClientKind::Cursor);
    }
    if home.join(".config").join("opencode").exists() {
        detected.insert(ClientKind::OpenCode);
    }
    if home.join(".gemini").join("antigravity").exists() {
        detected.insert(ClientKind::Antigravity);
    }

    if scope == Scope::Project {
        if let Some(proj) = project_dir {
            if proj.join(".mcp.json").exists() || proj.join(".claude").exists() {
                detected.insert(ClientKind::ClaudeCode);
            }
            if proj.join(".codex").exists() {
                detected.insert(ClientKind::Codex);
            }
            if proj.join(".cursor").exists() {
                detected.insert(ClientKind::Cursor);
            }
            if proj.join("opencode.json").exists() {
                detected.insert(ClientKind::OpenCode);
            }
            if proj.join(".gemini").join("antigravity").exists() {
                detected.insert(ClientKind::Antigravity);
            }
        }
    }

    if detected.is_empty() {
        vec![ClientKind::ClaudeCode, ClientKind::Codex]
    } else {
        detected.into_iter().collect()
    }
}

fn resolve_clients(
    selection: AgentSelection,
    home: &Path,
    project_dir: Option<&Path>,
    scope: Scope,
) -> Vec<ClientKind> {
    match selection {
        AgentSelection::Auto => detect_clients(home, project_dir, scope),
        AgentSelection::All => ClientKind::ALL.to_vec(),
        AgentSelection::Single(client) => vec![client],
    }
}

fn mcp_config_path(client: ClientKind, scope: Scope, home: &Path, project_dir: &Path) -> PathBuf {
    match (client, scope) {
        (ClientKind::ClaudeCode, Scope::User) => home.join(".claude.json"),
        (ClientKind::ClaudeCode, Scope::Project) => project_dir.join(".mcp.json"),
        (ClientKind::Codex, Scope::User) => home.join(".codex").join("config.toml"),
        (ClientKind::Codex, Scope::Project) => project_dir.join(".codex").join("config.toml"),
        (ClientKind::Cursor, Scope::User) => home.join(".cursor").join("mcp.json"),
        (ClientKind::Cursor, Scope::Project) => project_dir.join(".cursor").join("mcp.json"),
        (ClientKind::OpenCode, Scope::User) => {
            home.join(".config").join("opencode").join("opencode.json")
        }
        (ClientKind::OpenCode, Scope::Project) => project_dir.join("opencode.json"),
        (ClientKind::Antigravity, Scope::User) => {
            home.join(".gemini").join("antigravity").join("mcp_config.json")
        }
        (ClientKind::Antigravity, Scope::Project) => project_dir
            .join(".gemini")
            .join("antigravity")
            .join("mcp_config.json"),
    }
}

fn skill_path(client: ClientKind, scope: Scope, home: &Path, project_dir: &Path) -> PathBuf {
    let root = match scope {
        Scope::User => home,
        Scope::Project => project_dir,
    };
    let relative = match (client, scope) {
        (ClientKind::ClaudeCode, _) => ".claude",
        (ClientKind::Codex, _) => ".codex",
        (ClientKind::Cursor, _) => ".cursor",
        (ClientKind::OpenCode, Scope::User) => ".config/opencode",
        (ClientKind::OpenCode, Scope::Project) => ".opencode",
        (ClientKind::Antigravity, _) => ".agents",
    };
    root.join(relative).join("skills/run-in-pine/SKILL.md")
}

fn skill_contents(path: &Path) -> Result<Option<String>, String> {
    match std::fs::read_to_string(path) {
        Ok(contents) => Ok(Some(contents)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(format!("Could not read {}: {err}", path.display())),
    }
}

fn is_run_in_pine_skill(contents: &str) -> bool {
    let mut lines = contents.lines();
    if !lines.next().is_some_and(|line| line.trim() == "---") {
        return false;
    }
    let mut has_name = false;
    for line in lines {
        if line.trim() == "---" {
            return has_name;
        }
        if let Some(name) = line.strip_prefix("name:") {
            has_name = name.trim().trim_matches(['"', '\'']) == "run-in-pine";
        }
    }
    false
}

fn configure_skill(
    client: ClientKind,
    path: &Path,
    dry_run: bool,
    remove: bool,
) -> Result<FileActionReport, String> {
    let existing = skill_contents(path)?;
    let owned = existing.as_deref().is_some_and(is_run_in_pine_skill);
    let action = if remove {
        if owned {
            if !dry_run {
                std::fs::remove_file(path)
                    .map_err(|err| format!("Could not remove {}: {err}", path.display()))?;
                if let Some(parent) = path.parent() {
                    let _ = std::fs::remove_dir(parent);
                }
            }
            FileChangeKind::Removed
        } else {
            FileChangeKind::NotFound
        }
    } else {
        if existing.is_some() && !owned {
            return Err(format!(
                "{} already contains a different skill",
                path.display()
            ));
        }
        commit_text_change(
            path,
            existing.is_some(),
            existing.as_deref(),
            RUN_IN_PINE_SKILL_MD.to_owned(),
            dry_run,
        )?
    };
    Ok(FileActionReport {
        client,
        kind: "skill".into(),
        path: path.to_string_lossy().into_owned(),
        action,
        detail: "run-in-pine".into(),
    })
}

fn claude_hooks_path(scope: Scope, home: &Path, project_dir: &Path) -> PathBuf {
    match scope {
        Scope::User => home.join(".claude").join("settings.json"),
        Scope::Project => project_dir.join(".claude").join("settings.local.json"),
    }
}

fn read_json_object_or_empty(path: &Path) -> Result<(bool, Map<String, Value>, Option<String>), String> {
    if !path.exists() {
        return Ok((false, Map::new(), None));
    }
    let raw = std::fs::read_to_string(path)
        .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    if raw.trim().is_empty() {
        return Ok((true, Map::new(), Some(raw)));
    }
    let parsed: Value = serde_json::from_str(&raw)
        .map_err(|e| format!("failed to parse JSON in {}: {e}", path.display()))?;
    let obj = parsed.as_object().cloned().ok_or_else(|| {
        format!(
            "expected top-level JSON object in {}",
            path.display()
        )
    })?;
    Ok((true, obj, Some(raw)))
}

pub(crate) fn write_atomic(path: &Path, contents: &str) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("invalid target path without parent: {}", path.display()))?;
    std::fs::create_dir_all(parent)
        .map_err(|e| format!("failed to create directory {}: {e}", parent.display()))?;

    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("config");
    let tmp_path = parent.join(format!(".{file_name}.tmp.{}", Uuid::new_v4()));
    std::fs::write(&tmp_path, contents)
        .map_err(|e| format!("failed to write temp file {}: {e}", tmp_path.display()))?;

    if let Err(err) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!(
            "failed to rename {} -> {}: {err}",
            tmp_path.display(),
            path.display()
        ));
    }
    Ok(())
}

fn commit_text_change(
    path: &Path,
    existed: bool,
    original_raw: Option<&str>,
    new_raw: String,
    dry_run: bool,
) -> Result<FileChangeKind, String> {
    if existed && original_raw == Some(new_raw.as_str()) {
        return Ok(FileChangeKind::Unchanged);
    }
    if !dry_run {
        write_atomic(path, &new_raw)?;
    }
    Ok(if existed {
        FileChangeKind::Updated
    } else {
        FileChangeKind::Created
    })
}

fn ensure_json_object_field<'a>(
    root: &'a mut Map<String, Value>,
    key: &str,
    path: &Path,
) -> Result<&'a mut Map<String, Value>, String> {
    if !root.contains_key(key) {
        root.insert(key.to_string(), Value::Object(Map::new()));
    }
    root.get_mut(key)
        .and_then(Value::as_object_mut)
        .ok_or_else(|| format!("expected '{key}' to be a JSON object in {}", path.display()))
}

fn serialize_json_pretty(root: &Map<String, Value>) -> Result<String, String> {
    let mut s = serde_json::to_string_pretty(&Value::Object(root.clone()))
        .map_err(|e| format!("failed to serialize JSON: {e}"))?;
    s.push('\n');
    Ok(s)
}

fn configure_standard_json_mcp(
    client: ClientKind,
    path: &Path,
    binary: &str,
    dry_run: bool,
) -> Result<FileActionReport, String> {
    let (existed, mut root, original_raw) = read_json_object_or_empty(path)?;
    let entry = json!({
        "command": binary,
        "args": ["--mcp-stdio", "--agent", client.as_str()]
    });

    let changed = {
        let servers = ensure_json_object_field(&mut root, "mcpServers", path)?;
        let already_matches = servers.get("pineburst") == Some(&entry);
        if !already_matches {
            servers.insert("pineburst".to_string(), entry);
        }
        !already_matches
    };

    let action = if !changed && existed {
        FileChangeKind::Unchanged
    } else {
        let new_raw = serialize_json_pretty(&root)?;
        commit_text_change(path, existed, original_raw.as_deref(), new_raw, dry_run)?
    };

    Ok(FileActionReport {
        client,
        kind: "mcp".to_string(),
        path: path.to_string_lossy().into_owned(),
        action,
        detail: format!("mcpServers.pineburst -> {binary} --mcp-stdio --agent {}", client.as_str()),
    })
}

fn configure_opencode_mcp(
    path: &Path,
    binary: &str,
    dry_run: bool,
) -> Result<FileActionReport, String> {
    let (existed, mut root, original_raw) = read_json_object_or_empty(path)?;
    let entry = json!({
        "type": "local",
        "command": [binary, "--mcp-stdio", "--agent", ClientKind::OpenCode.as_str()],
        "enabled": true
    });

    let changed = {
        let mcp = ensure_json_object_field(&mut root, "mcp", path)?;
        let already_matches = mcp.get("pineburst") == Some(&entry);
        if !already_matches {
            mcp.insert("pineburst".to_string(), entry);
        }
        !already_matches
    };

    let action = if !changed && existed {
        FileChangeKind::Unchanged
    } else {
        let new_raw = serialize_json_pretty(&root)?;
        commit_text_change(path, existed, original_raw.as_deref(), new_raw, dry_run)?
    };

    Ok(FileActionReport {
        client: ClientKind::OpenCode,
        kind: "mcp".to_string(),
        path: path.to_string_lossy().into_owned(),
        action,
        detail: format!("mcp.pineburst -> [{binary}, --mcp-stdio, --agent, opencode]"),
    })
}

fn is_pineburst_hook_command(cmd: &str) -> bool {
    cmd.contains("/pulse")
        && (cmd.contains("claude-code") || cmd.contains("pineburst") || cmd.contains("127.0.0.1:"))
}

fn count_pineburst_hooks_in_array(arr: &[Value]) -> usize {
    let mut count = 0;
    for group in arr {
        if let Some(cmd) = group.get("command").and_then(Value::as_str) {
            if is_pineburst_hook_command(cmd) {
                count += 1;
            }
        }
        if let Some(inner) = group.get("hooks").and_then(Value::as_array) {
            for hook in inner {
                if let Some(cmd) = hook.get("command").and_then(Value::as_str) {
                    if is_pineburst_hook_command(cmd) {
                        count += 1;
                    }
                }
            }
        }
    }
    count
}

fn strip_pineburst_hooks_from_array(arr: &mut Vec<Value>) -> bool {
    let mut removed_any = false;
    let mut retained = Vec::with_capacity(arr.len());

    for mut group in arr.drain(..) {
        if let Some(cmd) = group.get("command").and_then(Value::as_str) {
            if is_pineburst_hook_command(cmd) {
                removed_any = true;
                continue;
            }
        }
        if let Some(inner) = group.get_mut("hooks").and_then(Value::as_array_mut) {
            let before = inner.len();
            inner.retain(|item| {
                !item
                    .get("command")
                    .and_then(Value::as_str)
                    .is_some_and(is_pineburst_hook_command)
            });
            if inner.len() != before {
                removed_any = true;
            }
            if inner.is_empty() {
                continue;
            }
        }
        retained.push(group);
    }

    *arr = retained;
    removed_any
}

fn merge_pineburst_hook_event(
    hooks_obj: &mut Map<String, Value>,
    event_name: &str,
    desired_entry: &Value,
    path: &Path,
) -> Result<bool, String> {
    if !hooks_obj.contains_key(event_name) {
        hooks_obj.insert(event_name.to_string(), Value::Array(Vec::new()));
    }
    let arr = hooks_obj
        .get_mut(event_name)
        .and_then(Value::as_array_mut)
        .ok_or_else(|| {
            format!(
                "expected 'hooks.{event_name}' to be an array in {}",
                path.display()
            )
        })?;

    let already_exact = count_pineburst_hooks_in_array(arr) == 1
        && arr.iter().any(|entry| entry == desired_entry);
    if already_exact {
        return Ok(false);
    }

    strip_pineburst_hooks_from_array(arr);
    arr.push(desired_entry.clone());
    Ok(true)
}

fn configure_claude_hooks(
    path: &Path,
    port: u16,
    dry_run: bool,
) -> Result<FileActionReport, String> {
    let (existed, mut root, original_raw) = read_json_object_or_empty(path)?;
    let generated = config::generate_hooks_config(port);
    let pre_entry = generated["claude_code"]["hooks"]["PreToolUse"]
        .as_array()
        .and_then(|a| a.first())
        .cloned()
        .ok_or_else(|| "missing generated PreToolUse hook".to_string())?;
    let post_entry = generated["claude_code"]["hooks"]["PostToolUse"]
        .as_array()
        .and_then(|a| a.first())
        .cloned()
        .ok_or_else(|| "missing generated PostToolUse hook".to_string())?;

    let mut changed = false;
    {
        let hooks_obj = ensure_json_object_field(&mut root, "hooks", path)?;
        if merge_pineburst_hook_event(hooks_obj, "PreToolUse", &pre_entry, path)? {
            changed = true;
        }
        if merge_pineburst_hook_event(hooks_obj, "PostToolUse", &post_entry, path)? {
            changed = true;
        }
    }

    let action = if !changed && existed {
        FileChangeKind::Unchanged
    } else {
        let new_raw = serialize_json_pretty(&root)?;
        commit_text_change(path, existed, original_raw.as_deref(), new_raw, dry_run)?
    };

    Ok(FileActionReport {
        client: ClientKind::ClaudeCode,
        kind: "hooks".to_string(),
        path: path.to_string_lossy().into_owned(),
        action,
        detail: format!("PreToolUse + PostToolUse -> http://127.0.0.1:{port}/pulse"),
    })
}

fn uninstall_standard_json_mcp(
    client: ClientKind,
    path: &Path,
    key: &str,
    dry_run: bool,
) -> Result<FileActionReport, String> {
    if !path.exists() {
        return Ok(FileActionReport {
            client,
            kind: "mcp".to_string(),
            path: path.to_string_lossy().into_owned(),
            action: FileChangeKind::NotFound,
            detail: "config file does not exist".to_string(),
        });
    }

    let (_, mut root, original_raw) = read_json_object_or_empty(path)?;
    let removed = root
        .get_mut(key)
        .and_then(Value::as_object_mut)
        .is_some_and(|servers| servers.remove("pineburst").is_some());

    let action = if !removed {
        FileChangeKind::Unchanged
    } else {
        let new_raw = serialize_json_pretty(&root)?;
        if original_raw.as_deref() == Some(new_raw.as_str()) {
            FileChangeKind::Unchanged
        } else {
            if !dry_run {
                write_atomic(path, &new_raw)?;
            }
            FileChangeKind::Removed
        }
    };

    Ok(FileActionReport {
        client,
        kind: "mcp".to_string(),
        path: path.to_string_lossy().into_owned(),
        action,
        detail: if action == FileChangeKind::Removed {
            format!("removed {key}.pineburst")
        } else {
            format!("{key}.pineburst not present")
        },
    })
}

fn uninstall_claude_hooks(path: &Path, dry_run: bool) -> Result<FileActionReport, String> {
    if !path.exists() {
        return Ok(FileActionReport {
            client: ClientKind::ClaudeCode,
            kind: "hooks".to_string(),
            path: path.to_string_lossy().into_owned(),
            action: FileChangeKind::NotFound,
            detail: "hooks file does not exist".to_string(),
        });
    }

    let (_, mut root, original_raw) = read_json_object_or_empty(path)?;
    let mut removed = false;
    if let Some(hooks_obj) = root.get_mut("hooks").and_then(Value::as_object_mut) {
        for event in ["PreToolUse", "PostToolUse"] {
            if let Some(arr) = hooks_obj.get_mut(event).and_then(Value::as_array_mut) {
                if strip_pineburst_hooks_from_array(arr) {
                    removed = true;
                }
                if arr.is_empty() {
                    hooks_obj.remove(event);
                }
            }
        }
        if hooks_obj.is_empty() {
            root.remove("hooks");
        }
    }

    let action = if !removed {
        FileChangeKind::Unchanged
    } else {
        let new_raw = serialize_json_pretty(&root)?;
        if original_raw.as_deref() == Some(new_raw.as_str()) {
            FileChangeKind::Unchanged
        } else {
            if !dry_run {
                write_atomic(path, &new_raw)?;
            }
            FileChangeKind::Removed
        }
    };

    Ok(FileActionReport {
        client: ClientKind::ClaudeCode,
        kind: "hooks".to_string(),
        path: path.to_string_lossy().into_owned(),
        action,
        detail: if action == FileChangeKind::Removed {
            "removed Pineburst /pulse hooks".to_string()
        } else {
            "Pineburst /pulse hooks not present".to_string()
        },
    })
}

// ============================================================================
// Section-aware TOML parser/updater for Codex `config.toml`
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
struct TomlHeader {
    path: Vec<String>,
    is_array: bool,
}

fn escape_toml_basic_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

fn strip_toml_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut in_double = false;
    let mut in_single = false;
    while i < bytes.len() {
        let b = bytes[i];
        if in_double {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_double = false;
            }
        } else if in_single {
            if b == b'\'' {
                in_single = false;
            }
        } else {
            match b {
                b'"' => in_double = true,
                b'\'' => in_single = true,
                b'#' => return &line[..i],
                _ => {}
            }
        }
        i += 1;
    }
    line
}

fn update_multiline_state(line: &str, state: &mut Option<&'static str>) {
    let mut rest = line;
    while !rest.is_empty() {
        if let Some(delim) = *state {
            if let Some(idx) = rest.find(delim) {
                if delim == "\"\"\"" && idx > 0 && rest.as_bytes()[idx - 1] == b'\\' {
                    rest = &rest[idx + 1..];
                    continue;
                }
                *state = None;
                rest = &rest[idx + delim.len()..];
            } else {
                break;
            }
        } else {
            let trimmed_comment = strip_toml_comment(rest);
            let dq = trimmed_comment.find("\"\"\"");
            let sq = trimmed_comment.find("'''");
            match (dq, sq) {
                (Some(d), Some(s)) if d < s => {
                    *state = Some("\"\"\"");
                    rest = &trimmed_comment[d + 3..];
                }
                (Some(_), Some(s)) => {
                    *state = Some("'''");
                    rest = &trimmed_comment[s + 3..];
                }
                (Some(d), None) => {
                    *state = Some("\"\"\"");
                    rest = &trimmed_comment[d + 3..];
                }
                (None, Some(s)) => {
                    *state = Some("'''");
                    rest = &trimmed_comment[s + 3..];
                }
                (None, None) => break,
            }
        }
    }
}

fn parse_toml_dotted_path(raw: &str) -> Option<Vec<String>> {
    let mut parts = Vec::new();
    let mut chars = raw.trim().chars().peekable();
    while let Some(&ch) = chars.peek() {
        if ch.is_whitespace() {
            chars.next();
            continue;
        }
        let seg = if ch == '"' || ch == '\'' {
            let quote = ch;
            chars.next();
            let mut val = String::new();
            let mut closed = false;
            while let Some(c) = chars.next() {
                if quote == '"' && c == '\\' {
                    if let Some(esc) = chars.next() {
                        val.push(esc);
                    }
                } else if c == quote {
                    closed = true;
                    break;
                } else {
                    val.push(c);
                }
            }
            if !closed {
                return None;
            }
            val
        } else {
            let mut val = String::new();
            while let Some(&c) = chars.peek() {
                if c == '.' || c.is_whitespace() {
                    break;
                }
                val.push(c);
                chars.next();
            }
            if val.is_empty() {
                return None;
            }
            val
        };
        parts.push(seg);

        while let Some(&c) = chars.peek() {
            if c.is_whitespace() {
                chars.next();
            } else {
                break;
            }
        }
        if let Some(&'.') = chars.peek() {
            chars.next();
        } else if chars.peek().is_some() {
            return None;
        }
    }
    (!parts.is_empty()).then_some(parts)
}

fn parse_toml_header(line: &str) -> Option<TomlHeader> {
    let trimmed = strip_toml_comment(line).trim();
    if trimmed.starts_with("[[") && trimmed.ends_with("]]") && trimmed.len() >= 4 {
        let inner = &trimmed[2..trimmed.len() - 2];
        let path = parse_toml_dotted_path(inner)?;
        return Some(TomlHeader {
            path,
            is_array: true,
        });
    }
    if trimmed.starts_with('[') && trimmed.ends_with(']') && trimmed.len() >= 2 {
        let inner = &trimmed[1..trimmed.len() - 1];
        let path = parse_toml_dotted_path(inner)?;
        return Some(TomlHeader {
            path,
            is_array: false,
        });
    }
    None
}

fn is_pineburst_codex_header(hdr: &TomlHeader) -> bool {
    !hdr.is_array && hdr.path.len() == 2 && hdr.path[0] == "mcp_servers" && hdr.path[1] == "pineburst"
}

fn is_pineburst_codex_subtable(hdr: &TomlHeader) -> bool {
    !hdr.is_array && hdr.path.len() >= 3 && hdr.path[0] == "mcp_servers" && hdr.path[1] == "pineburst"
}

fn format_codex_pineburst_block(binary: &str) -> Vec<String> {
    vec![
        "[mcp_servers.pineburst]".to_string(),
        format!("command = \"{}\"", escape_toml_basic_string(binary)),
        "args = [\"--mcp-stdio\", \"--agent\", \"codex\"]".to_string(),
    ]
}

fn split_lines_normalized(raw: &str) -> Vec<String> {
    raw.split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l).to_string())
        .collect()
}

pub fn upsert_codex_toml(raw: &str, binary: &str) -> String {
    let block = format_codex_pineburst_block(binary);
    if raw.trim().is_empty() {
        let mut out = block.join("\n");
        out.push('\n');
        return out;
    }

    let mut lines = split_lines_normalized(raw);
    if lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }

    let mut multiline = None;
    let mut target_start: Option<usize> = None;
    let mut target_end: Option<usize> = None;

    for (idx, line) in lines.iter().enumerate() {
        let was_multiline = multiline.is_some();
        if !was_multiline {
            if let Some(hdr) = parse_toml_header(line) {
                if target_start.is_some() && target_end.is_none() {
                    target_end = Some(idx);
                    break;
                }
                if is_pineburst_codex_header(&hdr) {
                    target_start = Some(idx);
                }
            }
        }
        update_multiline_state(line, &mut multiline);
    }

    let mut out_lines: Vec<String> = Vec::with_capacity(lines.len() + 4);
    if let Some(start) = target_start {
        let end = target_end.unwrap_or(lines.len());
        out_lines.extend_from_slice(&lines[..start]);
        out_lines.extend(block);
        if end < lines.len() {
            if !out_lines.last().is_some_and(|l| l.is_empty()) {
                out_lines.push(String::new());
            }
            out_lines.extend_from_slice(&lines[end..]);
        }
    } else {
        out_lines.extend(lines);
        while out_lines.last().is_some_and(|l| l.trim().is_empty()) {
            out_lines.pop();
        }
        if !out_lines.is_empty() {
            out_lines.push(String::new());
        }
        out_lines.extend(block);
    }

    let mut out = out_lines.join("\n");
    out.push('\n');
    out
}

pub fn remove_codex_toml(raw: &str) -> (String, bool) {
    if raw.trim().is_empty() {
        return (raw.to_string(), false);
    }

    let mut lines = split_lines_normalized(raw);
    let had_trailing_newline = raw.ends_with('\n');
    if had_trailing_newline && lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }

    let mut multiline = None;
    let mut skipping = false;
    let mut removed = false;
    let mut out_lines: Vec<String> = Vec::with_capacity(lines.len());

    for line in &lines {
        let was_multiline = multiline.is_some();
        if !was_multiline {
            if let Some(hdr) = parse_toml_header(line) {
                if is_pineburst_codex_header(&hdr) || is_pineburst_codex_subtable(&hdr) {
                    skipping = true;
                    removed = true;
                    update_multiline_state(line, &mut multiline);
                    continue;
                } else {
                    if skipping {
                        // Avoid leaving duplicate blank lines at the splice boundary.
                        while out_lines.last().is_some_and(|l| l.trim().is_empty()) {
                            out_lines.pop();
                        }
                        if !out_lines.is_empty() {
                            out_lines.push(String::new());
                        }
                    }
                    skipping = false;
                }
            }
        }
        update_multiline_state(line, &mut multiline);
        if !skipping {
            out_lines.push(line.clone());
        }
    }

    if !removed {
        return (raw.to_string(), false);
    }

    while out_lines.last().is_some_and(|l| l.trim().is_empty()) {
        out_lines.pop();
    }
    let mut out = out_lines.join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    (out, true)
}

fn unquote_toml_string(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2 {
        let inner = &trimmed[1..trimmed.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some('\\') => out.push('\\'),
                    Some('"') => out.push('"'),
                    Some(other) => out.push(other),
                    None => break,
                }
            } else {
                out.push(c);
            }
        }
        return Some(out);
    }
    if trimmed.starts_with('\'') && trimmed.ends_with('\'') && trimmed.len() >= 2 {
        return Some(trimmed[1..trimmed.len() - 1].to_string());
    }
    None
}

fn parse_toml_string_array(raw: &str) -> Option<Vec<String>> {
    let trimmed = raw.trim();
    if !(trimmed.starts_with('[') && trimmed.ends_with(']')) {
        return None;
    }
    let inner = trimmed[1..trimmed.len() - 1].trim();
    if inner.is_empty() {
        return Some(Vec::new());
    }
    let mut items = Vec::new();
    let mut cur = String::new();
    let mut in_double = false;
    let mut in_single = false;
    let mut escape = false;

    for ch in inner.chars() {
        if escape {
            cur.push(ch);
            escape = false;
            continue;
        }
        if in_double {
            cur.push(ch);
            if ch == '\\' {
                escape = true;
            } else if ch == '"' {
                in_double = false;
            }
        } else if in_single {
            cur.push(ch);
            if ch == '\'' {
                in_single = false;
            }
        } else if ch == '"' {
            in_double = true;
            cur.push(ch);
        } else if ch == '\'' {
            in_single = true;
            cur.push(ch);
        } else if ch == ',' {
            if let Some(val) = unquote_toml_string(&cur) {
                items.push(val);
            }
            cur.clear();
        } else {
            cur.push(ch);
        }
    }
    if !cur.trim().is_empty() {
        if let Some(val) = unquote_toml_string(&cur) {
            items.push(val);
        }
    }
    Some(items)
}

fn inspect_codex_toml(raw: &str) -> (bool, Option<String>, Option<Vec<String>>) {
    let mut multiline = None;
    let mut in_target = false;
    let mut found_section = false;
    let mut cmd = None;
    let mut args = None;

    for line in split_lines_normalized(raw) {
        let was_multiline = multiline.is_some();
        if !was_multiline {
            if let Some(hdr) = parse_toml_header(&line) {
                if is_pineburst_codex_header(&hdr) {
                    in_target = true;
                    found_section = true;
                    update_multiline_state(&line, &mut multiline);
                    continue;
                } else {
                    in_target = false;
                }
            } else if in_target {
                let code = strip_toml_comment(&line).trim();
                if let Some((k, v)) = code.split_once('=') {
                    let key = k.trim();
                    let val = v.trim();
                    if key == "command" {
                        cmd = unquote_toml_string(val);
                    } else if key == "args" {
                        args = parse_toml_string_array(val);
                    }
                }
            }
        }
        update_multiline_state(&line, &mut multiline);
    }

    (found_section, cmd, args)
}

fn configure_codex_toml(
    path: &Path,
    binary: &str,
    dry_run: bool,
) -> Result<FileActionReport, String> {
    let (existed, original_raw) = if path.exists() {
        let raw = std::fs::read_to_string(path)
            .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
        (true, Some(raw))
    } else {
        (false, None)
    };

    let updated = upsert_codex_toml(original_raw.as_deref().unwrap_or(""), binary);
    let action = commit_text_change(path, existed, original_raw.as_deref(), updated, dry_run)?;

    Ok(FileActionReport {
        client: ClientKind::Codex,
        kind: "mcp".to_string(),
        path: path.to_string_lossy().into_owned(),
        action,
        detail: format!("[mcp_servers.pineburst] -> {binary} --mcp-stdio --agent codex"),
    })
}

fn uninstall_codex_toml(path: &Path, dry_run: bool) -> Result<FileActionReport, String> {
    if !path.exists() {
        return Ok(FileActionReport {
            client: ClientKind::Codex,
            kind: "mcp".to_string(),
            path: path.to_string_lossy().into_owned(),
            action: FileChangeKind::NotFound,
            detail: "config file does not exist".to_string(),
        });
    }

    let raw = std::fs::read_to_string(path)
        .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    let (updated, removed) = remove_codex_toml(&raw);
    let action = if !removed || updated == raw {
        FileChangeKind::Unchanged
    } else {
        if !dry_run {
            write_atomic(path, &updated)?;
        }
        FileChangeKind::Removed
    };

    Ok(FileActionReport {
        client: ClientKind::Codex,
        kind: "mcp".to_string(),
        path: path.to_string_lossy().into_owned(),
        action,
        detail: if action == FileChangeKind::Removed {
            "removed [mcp_servers.pineburst]".to_string()
        } else {
            "[mcp_servers.pineburst] not present".to_string()
        },
    })
}

// ============================================================================
// Public entrypoints: setup / uninstall / doctor
// ============================================================================

pub fn run_setup(args: &SetupArgs) -> Result<SetupReport, String> {
    let selection = AgentSelection::parse(&args.agent)?;
    let scope = Scope::parse(&args.scope)?;
    let home = resolve_home(args.home.as_deref())?;
    let project_dir = resolve_project_dir(args.project_dir.as_deref())?;
    let binary = resolve_pine_binary(args.binary.as_deref());
    let hooks = args.hooks_enabled();
    if args.mode == Some(SetupMode::SkillOnly) && args.hooks {
        return Err("--hooks requires --mode full".into());
    }
    let mode = args.mode.unwrap_or(if args.hooks {
        SetupMode::Full
    } else {
        SetupMode::SkillOnly
    });

    let clients = resolve_clients(selection, &home, Some(&project_dir), scope);
    let mut changes = Vec::new();

    for &client in &clients {
        changes.push(configure_skill(
            client,
            &skill_path(client, scope, &home, &project_dir),
            args.dry_run,
            false,
        )?);
        if mode == SetupMode::SkillOnly {
            continue;
        }
        let mcp_path = mcp_config_path(client, scope, &home, &project_dir);
        let report = match client {
            ClientKind::ClaudeCode => {
                configure_standard_json_mcp(client, &mcp_path, &binary, args.dry_run)?
            }
            ClientKind::Codex => configure_codex_toml(&mcp_path, &binary, args.dry_run)?,
            ClientKind::Cursor | ClientKind::Antigravity => {
                configure_standard_json_mcp(client, &mcp_path, &binary, args.dry_run)?
            }
            ClientKind::OpenCode => configure_opencode_mcp(&mcp_path, &binary, args.dry_run)?,
        };
        changes.push(report);

        if client == ClientKind::ClaudeCode && hooks {
            let hooks_path = claude_hooks_path(scope, &home, &project_dir);
            changes.push(configure_claude_hooks(&hooks_path, args.port, args.dry_run)?);
        }
    }

    Ok(SetupReport {
        mode,
        ok: true,
        dry_run: args.dry_run,
        scope,
        hooks,
        port: args.port,
        binary,
        selected_clients: clients,
        changes,
    })
}

pub fn run_uninstall(args: &UninstallArgs) -> Result<UninstallReport, String> {
    let selection = AgentSelection::parse(&args.agent)?;
    let scope = Scope::parse(&args.scope)?;
    let home = resolve_home(args.home.as_deref())?;
    let project_dir = resolve_project_dir(args.project_dir.as_deref())?;
    let remove_hooks = args.remove_hooks();

    let clients = resolve_clients(selection, &home, Some(&project_dir), scope);
    let mut changes = Vec::new();

    for &client in &clients {
        changes.push(configure_skill(
            client,
            &skill_path(client, scope, &home, &project_dir),
            args.dry_run,
            true,
        )?);
        let mcp_path = mcp_config_path(client, scope, &home, &project_dir);
        let report = match client {
            ClientKind::ClaudeCode | ClientKind::Cursor | ClientKind::Antigravity => {
                uninstall_standard_json_mcp(client, &mcp_path, "mcpServers", args.dry_run)?
            }
            ClientKind::OpenCode => {
                uninstall_standard_json_mcp(client, &mcp_path, "mcp", args.dry_run)?
            }
            ClientKind::Codex => uninstall_codex_toml(&mcp_path, args.dry_run)?,
        };
        changes.push(report);

        if client == ClientKind::ClaudeCode && remove_hooks {
            let hooks_path = claude_hooks_path(scope, &home, &project_dir);
            changes.push(uninstall_claude_hooks(&hooks_path, args.dry_run)?);
        }
    }

    Ok(UninstallReport {
        ok: true,
        dry_run: args.dry_run,
        scope,
        hooks: remove_hooks,
        selected_clients: clients,
        changes,
    })
}

async fn check_hub_health(port: u16) -> HubHealthCheck {
    let url = format!("http://127.0.0.1:{port}/health");
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_millis(1500))
        .build()
    {
        Ok(c) => c,
        Err(err) => {
            return HubHealthCheck {
                url,
                reachable: false,
                status_code: None,
                workspace: None,
                error: Some(err.to_string()),
            };
        }
    };

    match client.get(&url).send().await {
        Ok(resp) => {
            let status = resp.status();
            let status_code = Some(status.as_u16());
            if !status.is_success() {
                return HubHealthCheck {
                    url,
                    reachable: false,
                    status_code,
                    workspace: None,
                    error: Some(format!("HTTP {}", status.as_u16())),
                };
            }
            let body = resp.json::<Value>().await.ok();
            let workspace = body
                .as_ref()
                .and_then(|v| v.get("workspace"))
                .and_then(Value::as_str)
                .map(ToString::to_string);
            let ok_flag = body
                .as_ref()
                .and_then(|v| v.get("ok"))
                .and_then(Value::as_bool)
                .unwrap_or(true);
            HubHealthCheck {
                url,
                reachable: ok_flag,
                status_code,
                workspace,
                error: (!ok_flag).then(|| "health response reported ok=false".to_string()),
            }
        }
        Err(err) => HubHealthCheck {
            url,
            reachable: false,
            status_code: None,
            workspace: None,
            error: Some(err.to_string()),
        },
    }
}

fn inspect_client_doctor(
    client: ClientKind,
    scope: Scope,
    home: &Path,
    project_dir: &Path,
) -> ClientDoctorStatus {
    let mcp_path = mcp_config_path(client, scope, home, project_dir);
    let mcp_path_str = mcp_path.to_string_lossy().into_owned();
    let skill = skill_path(client, scope, home, project_dir);
    let mut status = ClientDoctorStatus {
        skill_path: skill.to_string_lossy().into_owned(),
        skill_installed: false,
        skill_up_to_date: false,
        client,
        mcp_path: mcp_path_str,
        mcp_file_exists: mcp_path.exists(),
        mcp_configured: false,
        mcp_command: None,
        mcp_args: None,
        hooks_path: None,
        hooks_file_exists: None,
        pre_tool_use_hook: None,
        post_tool_use_hook: None,
        error: None,
    };

    if status.mcp_file_exists {
        match client {
            ClientKind::ClaudeCode | ClientKind::Cursor | ClientKind::Antigravity => {
                match read_json_object_or_empty(&mcp_path) {
                    Ok((_, root, _)) => {
                        if let Some(entry) = root
                            .get("mcpServers")
                            .and_then(Value::as_object)
                            .and_then(|m| m.get("pineburst"))
                            .and_then(Value::as_object)
                        {
                            status.mcp_configured = true;
                            status.mcp_command = entry
                                .get("command")
                                .and_then(Value::as_str)
                                .map(ToString::to_string);
                            status.mcp_args = entry
                                .get("args")
                                .and_then(Value::as_array)
                                .map(|arr| {
                                    arr.iter()
                                        .filter_map(Value::as_str)
                                        .map(ToString::to_string)
                                        .collect()
                                });
                        }
                    }
                    Err(err) => status.error = Some(err),
                }
            }
            ClientKind::OpenCode => match read_json_object_or_empty(&mcp_path) {
                Ok((_, root, _)) => {
                    if let Some(entry) = root
                        .get("mcp")
                        .and_then(Value::as_object)
                        .and_then(|m| m.get("pineburst"))
                        .and_then(Value::as_object)
                    {
                        status.mcp_configured = true;
                        if let Some(cmd_arr) = entry.get("command").and_then(Value::as_array) {
                            let parts: Vec<String> = cmd_arr
                                .iter()
                                .filter_map(Value::as_str)
                                .map(ToString::to_string)
                                .collect();
                            status.mcp_command = parts.first().cloned();
                            if parts.len() > 1 {
                                status.mcp_args = Some(parts[1..].to_vec());
                            }
                        }
                    }
                }
                Err(err) => status.error = Some(err),
            },
            ClientKind::Codex => match std::fs::read_to_string(&mcp_path) {
                Ok(raw) => {
                    let (configured, cmd, args) = inspect_codex_toml(&raw);
                    status.mcp_configured = configured;
                    status.mcp_command = cmd;
                    status.mcp_args = args;
                }
                Err(err) => {
                    status.error = Some(format!("failed to read {}: {err}", mcp_path.display()))
                }
            },
        }
    }

    if client == ClientKind::ClaudeCode {
        let hooks_path = claude_hooks_path(scope, home, project_dir);
        let hooks_exists = hooks_path.exists();
        status.hooks_path = Some(hooks_path.to_string_lossy().into_owned());
        status.hooks_file_exists = Some(hooks_exists);
        if hooks_exists {
            match read_json_object_or_empty(&hooks_path) {
                Ok((_, root, _)) => {
                    let hooks_obj = root.get("hooks").and_then(Value::as_object);
                    let pre = hooks_obj
                        .and_then(|h| h.get("PreToolUse"))
                        .and_then(Value::as_array)
                        .is_some_and(|arr| count_pineburst_hooks_in_array(arr) > 0);
                    let post = hooks_obj
                        .and_then(|h| h.get("PostToolUse"))
                        .and_then(Value::as_array)
                        .is_some_and(|arr| count_pineburst_hooks_in_array(arr) > 0);
                    status.pre_tool_use_hook = Some(pre);
                    status.post_tool_use_hook = Some(post);
                }
                Err(err) => {
                    status.error = Some(match status.error {
                        Some(prev) => format!("{prev}; {err}"),
                        None => err,
                    });
                }
            }
        } else {
            status.pre_tool_use_hook = Some(false);
            status.post_tool_use_hook = Some(false);
        }
    }

    match skill_contents(&skill) {
        Ok(Some(contents)) => {
            status.skill_installed = is_run_in_pine_skill(&contents);
            status.skill_up_to_date = contents == RUN_IN_PINE_SKILL_MD;
        }
        Ok(None) => {}
        Err(error) => {
            status.error.get_or_insert(error);
        }
    }
    status
}

pub async fn run_doctor(args: &DoctorArgs) -> Result<DoctorReport, String> {
    let scope = Scope::parse(&args.scope)?;
    let home = resolve_home(args.home.as_deref())?;
    let project_dir = resolve_project_dir(args.project_dir.as_deref())?;

    let clients_to_check = match args.agent.as_deref() {
        Some(raw) => resolve_clients(AgentSelection::parse(raw)?, &home, Some(&project_dir), scope),
        None => ClientKind::ALL.to_vec(),
    };

    let binary = check_pine_binary();
    let hub = check_hub_health(args.port).await;
    let clients: Vec<ClientDoctorStatus> = clients_to_check
        .into_iter()
        .map(|client| inspect_client_doctor(client, scope, &home, &project_dir))
        .collect();

    let any_configured = clients
        .iter()
        .any(|c| c.mcp_configured || c.skill_installed);
    let any_error = clients.iter().any(|c| c.error.is_some());
    let ok = binary.found && any_configured && !any_error;

    Ok(DoctorReport {
        ok,
        scope,
        port: args.port,
        binary,
        hub,
        clients,
    })
}

// ============================================================================
// Onboarding Detection & CLI Symlink Installer
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedCliAgent {
    pub id: String,
    pub display_name: String,
    pub command: String,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedLocalServer {
    pub id: String,
    pub display_name: String,
    pub endpoint: String,
    pub models: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SuggestedVerifyCmd {
    pub command: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CliInstallStatus {
    pub installed: bool,
    pub symlink_path: String,
    pub target_path: Option<String>,
    pub in_path: bool,
    pub shell_hint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvironmentDetectResult {
    pub workspace_root: String,
    pub is_standby_workspace: bool,
    pub has_config_file: bool,
    pub cli_agents: Vec<DetectedCliAgent>,
    pub local_servers: Vec<DetectedLocalServer>,
    pub suggested_verify_cmd: Option<SuggestedVerifyCmd>,
    pub cli_status: CliInstallStatus,
}

const CLI_AGENT_PROBES: &[(&str, &str, &str)] = &[
    ("claude", "Claude Code", "claude"),
    ("codex", "Codex", "codex"),
    ("opencode", "OpenCode", "opencode"),
    ("cursor", "Cursor", "cursor"),
    ("aider", "Aider", "aider"),
];

pub fn detect_cli_agents_in_path(path_var: Option<&std::ffi::OsStr>) -> Vec<DetectedCliAgent> {
    CLI_AGENT_PROBES
        .iter()
        .filter_map(|&(id, display_name, cmd)| {
            find_binary_in_path_env(cmd, path_var).map(|found| DetectedCliAgent {
                id: id.to_string(),
                display_name: display_name.to_string(),
                command: cmd.to_string(),
                path: found.to_string_lossy().into_owned(),
            })
        })
        .collect()
}

async fn probe_ollama(client: &reqwest::Client, base_url: &str) -> Option<DetectedLocalServer> {
    let url = format!("{}/api/tags", base_url.trim_end_matches('/'));
    let resp = client.get(&url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body = resp.json::<Value>().await.ok()?;
    let models = body
        .get("models")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|m| m.get("name").and_then(Value::as_str))
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .collect()
        })
        .unwrap_or_default();
    Some(DetectedLocalServer {
        id: "ollama".to_string(),
        display_name: "Ollama".to_string(),
        endpoint: base_url.trim_end_matches('/').to_string(),
        models,
    })
}

async fn probe_lmstudio(client: &reqwest::Client, base_url: &str) -> Option<DetectedLocalServer> {
    let url = format!("{}/v1/models", base_url.trim_end_matches('/'));
    let resp = client.get(&url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body = resp.json::<Value>().await.ok()?;
    let models = body
        .get("data")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|m| m.get("id").and_then(Value::as_str))
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .collect()
        })
        .unwrap_or_default();
    Some(DetectedLocalServer {
        id: "lmstudio".to_string(),
        display_name: "LM Studio".to_string(),
        endpoint: base_url.trim_end_matches('/').to_string(),
        models,
    })
}

pub async fn probe_local_servers_with(
    ollama_base: &str,
    lmstudio_base: &str,
) -> Vec<DetectedLocalServer> {
    let Ok(client) = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_millis(300))
        .build()
    else {
        return Vec::new();
    };

    let (ollama, lmstudio) = tokio::join!(
        probe_ollama(&client, ollama_base),
        probe_lmstudio(&client, lmstudio_base)
    );

    let mut out = Vec::new();
    if let Some(s) = ollama {
        out.push(s);
    }
    if let Some(s) = lmstudio {
        out.push(s);
    }
    out
}

pub fn suggest_verify_cmd(workspace_root: &Path) -> Option<SuggestedVerifyCmd> {
    if workspace_root.join("Cargo.toml").is_file() {
        return Some(SuggestedVerifyCmd {
            command: "cargo test".to_string(),
            reason: "Detected Cargo.toml".to_string(),
        });
    }

    let pkg_path = workspace_root.join("package.json");
    if pkg_path.is_file() {
        if let Ok(raw) = std::fs::read_to_string(&pkg_path) {
            if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                let has_test_script = val
                    .get("scripts")
                    .and_then(Value::as_object)
                    .and_then(|scripts| scripts.get("test"))
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.trim().is_empty());
                if has_test_script {
                    if workspace_root.join("pnpm-lock.yaml").is_file() {
                        return Some(SuggestedVerifyCmd {
                            command: "pnpm test".to_string(),
                            reason: "Detected package.json and pnpm-lock.yaml".to_string(),
                        });
                    }
                    return Some(SuggestedVerifyCmd {
                        command: "npm test".to_string(),
                        reason: "Detected package.json".to_string(),
                    });
                }
            }
        }
    }

    if workspace_root.join("pyproject.toml").is_file() {
        return Some(SuggestedVerifyCmd {
            command: "pytest".to_string(),
            reason: "Detected pyproject.toml".to_string(),
        });
    }
    if workspace_root.join("pytest.ini").is_file() {
        return Some(SuggestedVerifyCmd {
            command: "pytest".to_string(),
            reason: "Detected pytest.ini".to_string(),
        });
    }

    if workspace_root.join("go.mod").is_file() {
        return Some(SuggestedVerifyCmd {
            command: "go test ./...".to_string(),
            reason: "Detected go.mod".to_string(),
        });
    }

    None
}

fn is_standby_workspace_path(workspace_root: &Path, home: Option<&Path>) -> bool {
    let ws_canon = workspace_root
        .canonicalize()
        .unwrap_or_else(|_| workspace_root.to_path_buf());
    let mut candidates = vec![std::env::temp_dir().join("pineburst-standby")];
    if let Some(h) = home {
        candidates.push(h.join(".pineburst").join("standby"));
    }
    candidates.into_iter().any(|cand| {
        let cand_canon = cand.canonicalize().unwrap_or(cand);
        ws_canon == cand_canon
    })
}

fn cli_symlink_path(home: &Path) -> PathBuf {
    let bin_name = if cfg!(windows) { "pine.exe" } else { "pine" };
    home.join(".local").join("bin").join(bin_name)
}

fn is_dir_in_path(dir: &Path, path_var: Option<&std::ffi::OsStr>) -> bool {
    let Some(path_var) = path_var else {
        return false;
    };
    let dir_canon = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    std::env::split_paths(path_var).any(|entry| {
        if entry == dir {
            return true;
        }
        let entry_canon = entry.canonicalize().unwrap_or(entry);
        entry_canon == dir_canon
    })
}

pub fn cli_install_status_for(
    home: &Path,
    path_var: Option<&std::ffi::OsStr>,
) -> CliInstallStatus {
    let symlink_path = cli_symlink_path(home);
    let bin_dir = home.join(".local").join("bin");
    let in_path = is_dir_in_path(&bin_dir, path_var);
    let shell_hint = (!in_path).then(|| {
        if cfg!(windows) {
            "$env:Path = \"$env:USERPROFILE\\.local\\bin;$env:Path\"".to_string()
        } else {
            "export PATH=\"$HOME/.local/bin:$PATH\"".to_string()
        }
    });

    let (installed, target_path) = match std::fs::symlink_metadata(&symlink_path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            let target = std::fs::read_link(&symlink_path)
                .ok()
                .map(|p| p.to_string_lossy().into_owned());
            (symlink_path.exists(), target)
        }
        Ok(meta) if meta.is_file() => {
            (true, Some(symlink_path.to_string_lossy().into_owned()))
        }
        _ => (false, None),
    };

    CliInstallStatus {
        installed,
        symlink_path: symlink_path.to_string_lossy().into_owned(),
        target_path,
        in_path,
        shell_hint,
    }
}

pub fn get_cli_install_status() -> Result<CliInstallStatus, String> {
    let home = resolve_home(None)?;
    let path_var = std::env::var_os("PATH");
    Ok(cli_install_status_for(&home, path_var.as_deref()))
}

pub fn install_cli_symlink_for(
    home: &Path,
    path_var: Option<&std::ffi::OsStr>,
    target_exe: &Path,
) -> Result<CliInstallStatus, String> {
    let bin_dir = home.join(".local").join("bin");
    std::fs::create_dir_all(&bin_dir)
        .map_err(|e| format!("failed to create {}: {e}", bin_dir.display()))?;

    let symlink_path = cli_symlink_path(home);
    if let Ok(meta) = std::fs::symlink_metadata(&symlink_path) {
        if meta.file_type().is_symlink() {
            std::fs::remove_file(&symlink_path).map_err(|e| {
                format!(
                    "failed to remove existing symlink {}: {e}",
                    symlink_path.display()
                )
            })?;
        } else if !cfg!(windows) {
            return Err(format!(
                "{} already exists and is not a symlink",
                symlink_path.display()
            ));
        }
    }

    #[cfg(unix)]
    std::os::unix::fs::symlink(target_exe, &symlink_path).map_err(|e| {
        format!(
            "failed to create symlink {} -> {}: {e}",
            symlink_path.display(),
            target_exe.display()
        )
    })?;

    #[cfg(windows)]
    {
        // Symlinks need Developer Mode or elevation on Windows. Copy the binary instead.
        let same_file = std::fs::canonicalize(target_exe)
            .ok()
            .zip(std::fs::canonicalize(&symlink_path).ok())
            .is_some_and(|(target, installed)| target == installed);
        if !same_file {
            std::fs::copy(target_exe, &symlink_path).map_err(|e| {
                format!(
                    "failed to copy {} -> {}: {e}",
                    target_exe.display(),
                    symlink_path.display()
                )
            })?;
        }
    }

    Ok(cli_install_status_for(home, path_var))
}

#[cfg(windows)]
fn add_windows_user_path(dir: &Path) -> Result<(), String> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_EXPAND_SZ};
    use winreg::RegKey;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let env = hkcu
        .open_subkey_with_flags("Environment", KEY_READ | KEY_WRITE)
        .map_err(|e| format!("failed to open HKCU\\Environment: {e}"))?;

    let (current, value_type) = match env.get_raw_value("Path") {
        Ok(value) => {
            let units: Vec<u16> = value
                .bytes
                .chunks_exact(2)
                .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
                .collect();
            let text = String::from_utf16_lossy(&units)
                .trim_end_matches('\0')
                .to_string();
            (text, value.vtype)
        }
        Err(_) => (String::new(), REG_EXPAND_SZ),
    };

    if !std::env::split_paths(&current).any(|entry| entry == dir) {
        let dir_text = dir.to_string_lossy().to_string();
        let new_path = if current.trim().is_empty() {
            dir_text
        } else {
            format!("{};{}", current.trim_end_matches(';'), dir_text)
        };
        let mut bytes: Vec<u8> = new_path.encode_utf16().flat_map(u16::to_le_bytes).collect();
        bytes.extend_from_slice(&[0, 0]);
        env.set_raw_value(
            "Path",
            &winreg::RegValue {
                bytes: bytes.into(),
                vtype: value_type,
            },
        )
        .map_err(|e| format!("failed to update the user PATH: {e}"))?;
    }

    let path_var = std::env::var_os("PATH").unwrap_or_default();
    let mut parts: Vec<PathBuf> = std::env::split_paths(&path_var).collect();
    if !parts.iter().any(|entry| entry == dir) {
        parts.insert(0, dir.to_path_buf());
        let joined = std::env::join_paths(parts)
            .map_err(|e| format!("failed to update the process PATH: {e}"))?;
        std::env::set_var("PATH", joined);
    }
    Ok(())
}

#[cfg(windows)]
fn broadcast_environment_change() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
    };

    let parameter: Vec<u16> = "Environment\0".encode_utf16().collect();
    // SAFETY: The pointer is valid for the duration of the call.
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            parameter.as_ptr() as isize,
            SMTO_ABORTIFHUNG,
            5000,
            std::ptr::null_mut(),
        );
    }
}

pub fn install_cli_symlink() -> Result<CliInstallStatus, String> {
    let home = resolve_home(None)?;
    let exe = std::env::current_exe()
        .map_err(|e| format!("failed to locate current executable: {e}"))?;
    let path_var = std::env::var_os("PATH");
    install_cli_symlink_for(&home, path_var.as_deref(), &exe)?;

    #[cfg(windows)]
    {
        let bin_dir = home.join(".local").join("bin");
        add_windows_user_path(&bin_dir)?;
        broadcast_environment_change();
    }

    Ok(cli_install_status_for(
        &home,
        std::env::var_os("PATH").as_deref(),
    ))
}

pub async fn detect_environment_with(
    workspace_root: &Path,
    home: &Path,
    path_var: Option<&std::ffi::OsStr>,
    ollama_base: &str,
    lmstudio_base: &str,
) -> EnvironmentDetectResult {
    let cli_agents = detect_cli_agents_in_path(path_var);
    let local_servers = probe_local_servers_with(ollama_base, lmstudio_base).await;
    let suggested_verify_cmd = suggest_verify_cmd(workspace_root);
    let cli_status = cli_install_status_for(home, path_var);
    let is_standby_workspace = is_standby_workspace_path(workspace_root, Some(home));
    let has_config_file = config::config_path(workspace_root).is_file();

    EnvironmentDetectResult {
        workspace_root: workspace_root.to_string_lossy().into_owned(),
        is_standby_workspace,
        has_config_file,
        cli_agents,
        local_servers,
        suggested_verify_cmd,
        cli_status,
    }
}

pub async fn detect_environment(workspace_root: &Path) -> Result<EnvironmentDetectResult, String> {
    let home = resolve_home(None)?;
    let path_var = std::env::var_os("PATH");
    Ok(detect_environment_with(
        workspace_root,
        &home,
        path_var.as_deref(),
        "http://127.0.0.1:11434",
        "http://127.0.0.1:1234",
    )
    .await)
}

// ============================================================================
// CLI Printing Wrappers
// ============================================================================

fn print_json<T: Serialize>(value: &T) -> Result<(), String> {
    let out = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    println!("{out}");
    Ok(())
}

pub fn execute_setup(args: &SetupArgs) -> Result<(), String> {
    let report = run_setup(args)?;
    if args.json {
        return print_json(&report);
    }

    let prefix = if report.dry_run { "[dry-run] " } else { "" };
    println!(
        "{prefix}Pineburst setup (scope: {}, hooks: {}, port: {}, binary: {})",
        report.scope.as_str(),
        if report.hooks { "enabled" } else { "disabled" },
        report.port,
        report.binary
    );
    for c in &report.changes {
        println!(
            "  [{:>9}] {:<11} ({}) {} — {}",
            c.action.as_str(),
            c.client.as_str(),
            c.kind,
            c.path,
            c.detail
        );
    }
    Ok(())
}

pub fn execute_uninstall(args: &UninstallArgs) -> Result<(), String> {
    let report = run_uninstall(args)?;
    if args.json {
        return print_json(&report);
    }

    let prefix = if report.dry_run { "[dry-run] " } else { "" };
    println!(
        "{prefix}Pineburst uninstall (scope: {}, hooks: {})",
        report.scope.as_str(),
        if report.hooks { "remove" } else { "keep" }
    );
    for c in &report.changes {
        println!(
            "  [{:>9}] {:<11} ({}) {} — {}",
            c.action.as_str(),
            c.client.as_str(),
            c.kind,
            c.path,
            c.detail
        );
    }
    Ok(())
}

pub async fn execute_doctor(args: &DoctorArgs) -> Result<(), String> {
    let report = run_doctor(args).await?;
    if args.json {
        return print_json(&report);
    }

    println!("Pineburst Doctor (scope: {}, port: {})", report.scope.as_str(), report.port);
    if report.binary.found {
        println!(
            "  [ok]      binary: {} (in PATH: {})",
            report.binary.resolved.as_deref().unwrap_or("pine"),
            report.binary.in_path.as_deref().unwrap_or("no")
        );
    } else {
        println!("  [missing] binary: `pine` not found in PATH");
    }

    if report.hub.reachable {
        println!(
            "  [ok]      hub: {} (workspace: {})",
            report.hub.url,
            report.hub.workspace.as_deref().unwrap_or("-")
        );
    } else {
        println!("  [info]    hub: standby (auto-launches on pine call)");
    }

    println!("  Clients:");
    for c in &report.clients {
        let tag = if c.error.is_some() {
            "error"
        } else if c.mcp_configured {
            "ok"
        } else {
            "missing"
        };
        let cmd_info = match (&c.mcp_command, &c.mcp_args) {
            (Some(cmd), Some(args)) => format!(" ({} {})", cmd, args.join(" ")),
            (Some(cmd), None) => format!(" ({cmd})"),
            _ => String::new(),
        };
        println!(
            "    [{:<7}] {:<11} {}{}",
            tag,
            c.client.as_str(),
            c.mcp_path,
            cmd_info
        );
        let skill_tag = if c.skill_up_to_date {
            "ok"
        } else if c.skill_installed {
            "stale"
        } else {
            "missing"
        };
        println!(
            "    [{skill_tag:<7}] {:<11} {}",
            "run-in-pine", c.skill_path
        );
        if let Some(hooks_path) = &c.hooks_path {
            let pre = c.pre_tool_use_hook.unwrap_or(false);
            let post = c.post_tool_use_hook.unwrap_or(false);
            let hook_tag = if pre && post { "ok" } else { "missing" };
            println!(
                "    [{:<7}] {:<11} {} (PreToolUse={}, PostToolUse={})",
                hook_tag, "pulse-hooks", hooks_path, pre, post
            );
        }
        if let Some(err) = &c.error {
            println!("              error: {err}");
        }
    }

    Ok(())
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, routing::get};
    use clap::Parser;

    struct TempEnv {
        root: PathBuf,
        home: PathBuf,
        project: PathBuf,
    }

    impl TempEnv {
        fn new(label: &str) -> Self {
            let root = std::env::temp_dir().join(format!("pineburst-setup-{label}-{}", Uuid::new_v4()));
            let home = root.join("home");
            let project = root.join("project");
            std::fs::create_dir_all(&home).unwrap();
            std::fs::create_dir_all(&project).unwrap();
            Self { root, home, project }
        }
    }

    impl Drop for TempEnv {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn base_setup(home: &Path, project: &Path) -> SetupArgs {
        SetupArgs {
            mode: Some(SetupMode::Full),
            agent: "all".to_string(),
            scope: "user".to_string(),
            hooks: false,
            no_hooks: false,
            port: 47831,
            binary: Some(PathBuf::from("/usr/local/bin/pine")),
            home: Some(home.to_path_buf()),
            project_dir: Some(project.to_path_buf()),
            dry_run: false,
            json: false,
        }
    }

    #[test]
    fn agent_aliases_and_hooks_flags_parse() {
        assert_eq!(
            AgentSelection::parse("claude").unwrap(),
            AgentSelection::Single(ClientKind::ClaudeCode)
        );
        assert_eq!(
            AgentSelection::parse("CC").unwrap(),
            AgentSelection::Single(ClientKind::ClaudeCode)
        );
        assert_eq!(
            AgentSelection::parse("codex").unwrap(),
            AgentSelection::Single(ClientKind::Codex)
        );
        assert_eq!(
            AgentSelection::parse("agy").unwrap(),
            AgentSelection::Single(ClientKind::Antigravity)
        );
        assert!(AgentSelection::parse("unknown-agent").is_err());

        #[derive(Debug, clap::Parser)]
        struct TestParser {
            #[command(flatten)]
            setup: SetupArgs,
        }

        let default_args = TestParser::try_parse_from(["pine"]).unwrap();
        assert!(!default_args.setup.hooks_enabled());

        let explicit_hooks = TestParser::try_parse_from(["pine", "--hooks"]).unwrap();
        assert!(explicit_hooks.setup.hooks_enabled());

        let disabled_hooks = TestParser::try_parse_from(["pine", "--no-hooks"]).unwrap();
        assert!(!disabled_hooks.setup.hooks_enabled());

        let overridden = TestParser::try_parse_from(["pine", "--hooks", "--no-hooks"]).unwrap();
        assert!(!overridden.setup.hooks_enabled());
    }

    #[test]
    fn auto_detects_installed_clients_and_defaults_to_claude_and_codex() {
        let env = TempEnv::new("auto");

        // None exist yet -> defaults to claude-code + codex.
        assert_eq!(
            detect_clients(&env.home, Some(&env.project), Scope::User),
            vec![ClientKind::ClaudeCode, ClientKind::Codex]
        );

        // Create Cursor and Antigravity markers only -> detects only those two.
        std::fs::create_dir_all(env.home.join(".cursor")).unwrap();
        std::fs::create_dir_all(env.home.join(".gemini/antigravity")).unwrap();
        assert_eq!(
            detect_clients(&env.home, Some(&env.project), Scope::User),
            vec![ClientKind::Cursor, ClientKind::Antigravity]
        );
    }

    #[test]
    fn setup_all_five_clients_preserves_existing_entries_and_is_idempotent() {
        let env = TempEnv::new("all5");

        // Seed pre-existing configs across all 5 clients.
        std::fs::write(
            env.home.join(".claude.json"),
            r#"{
  "numStartups": 42,
  "mcpServers": {
    "filesystem": { "command": "npx", "args": ["-y", "fs"] }
  }
}"#,
        )
        .unwrap();

        std::fs::create_dir_all(env.home.join(".claude")).unwrap();
        std::fs::write(
            env.home.join(".claude/settings.json"),
            r#"{
  "model": "sonnet",
  "hooks": {
    "PreToolUse": [
      {
        "matcher": "Bash",
        "hooks": [{ "type": "command", "command": "echo check-bash" }]
      },
      {
        "matcher": "Read|Edit",
        "hooks": [{ "type": "command", "command": "python3 -c 'http://127.0.0.1:40000/pulse \"claude-code\"'" }]
      }
    ]
  }
}"#,
        )
        .unwrap();

        std::fs::create_dir_all(env.home.join(".codex")).unwrap();
        std::fs::write(
            env.home.join(".codex/config.toml"),
            r#"model = "gpt-5"

[mcp_servers.other]
command = "other-bin"
args = ["--stdio"]

[mcp_servers.pineburst]
command = "/old/pine"
args = ["--mcp-stdio"]

[profiles.default]
approval_policy = "on-request"
"#,
        )
        .unwrap();

        std::fs::create_dir_all(env.home.join(".cursor")).unwrap();
        std::fs::write(
            env.home.join(".cursor/mcp.json"),
            r#"{"mcpServers":{"playwright":{"command":"npx"}}}"#,
        )
        .unwrap();

        std::fs::create_dir_all(env.home.join(".config/opencode")).unwrap();
        std::fs::write(
            env.home.join(".config/opencode/opencode.json"),
            r#"{"theme":"warm","mcp":{"other":{"type":"local","command":["other"],"enabled":true}}}"#,
        )
        .unwrap();

        std::fs::create_dir_all(env.home.join(".gemini/antigravity")).unwrap();
        std::fs::write(
            env.home.join(".gemini/antigravity/mcp_config.json"),
            r#"{"mcpServers":{"github":{"command":"gh-mcp"}}}"#,
        )
        .unwrap();

        let args = base_setup(&env.home, &env.project);
        let first = run_setup(&args).unwrap();
        assert!(first.ok);
        assert_eq!(first.selected_clients.len(), 5);
        assert!(first.changes.iter().all(|c| c.action
            == if c.kind == "skill" {
                FileChangeKind::Created
            } else {
                FileChangeKind::Updated
            }));

        // Claude MCP & existing keys preserved
        let claude_json: Value =
            serde_json::from_str(&std::fs::read_to_string(env.home.join(".claude.json")).unwrap())
                .unwrap();
        assert_eq!(claude_json["numStartups"], 42);
        assert_eq!(claude_json["mcpServers"]["filesystem"]["command"], "npx");
        assert_eq!(
            claude_json["mcpServers"]["pineburst"],
            json!({"command": "/usr/local/bin/pine", "args": ["--mcp-stdio", "--agent", "claude-code"]})
        );

        // Claude hooks merged & old port deduplicated, unrelated Bash hook preserved
        let claude_settings: Value = serde_json::from_str(
            &std::fs::read_to_string(env.home.join(".claude/settings.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(claude_settings["model"], "sonnet");
        let pre = claude_settings["hooks"]["PreToolUse"].as_array().unwrap();
        assert_eq!(pre.len(), 2);
        assert_eq!(pre[0]["matcher"], "Bash");
        assert_eq!(count_pineburst_hooks_in_array(pre), 1);
        let post = claude_settings["hooks"]["PostToolUse"].as_array().unwrap();
        assert_eq!(count_pineburst_hooks_in_array(post), 1);

        // Codex TOML preserved other sections & replaced [mcp_servers.pineburst]
        let codex_toml = std::fs::read_to_string(env.home.join(".codex/config.toml")).unwrap();
        assert!(codex_toml.contains("model = \"gpt-5\""));
        assert!(codex_toml.contains("[mcp_servers.other]\ncommand = \"other-bin\""));
        assert!(codex_toml.contains("[profiles.default]\napproval_policy = \"on-request\""));
        assert!(codex_toml.contains("[mcp_servers.pineburst]\ncommand = \"/usr/local/bin/pine\"\nargs = [\"--mcp-stdio\", \"--agent\", \"codex\"]"));
        assert!(!codex_toml.contains("/old/pine"));

        // Cursor
        let cursor_json: Value = serde_json::from_str(
            &std::fs::read_to_string(env.home.join(".cursor/mcp.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(cursor_json["mcpServers"]["playwright"]["command"], "npx");
        assert_eq!(
            cursor_json["mcpServers"]["pineburst"]["args"],
            json!(["--mcp-stdio", "--agent", "cursor"])
        );

        // OpenCode
        let opencode_json: Value = serde_json::from_str(
            &std::fs::read_to_string(env.home.join(".config/opencode/opencode.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(opencode_json["theme"], "warm");
        assert_eq!(opencode_json["mcp"]["other"]["enabled"], true);
        assert_eq!(
            opencode_json["mcp"]["pineburst"],
            json!({
                "type": "local",
                "command": ["/usr/local/bin/pine", "--mcp-stdio", "--agent", "opencode"],
                "enabled": true
            })
        );

        // Antigravity
        let agy_json: Value = serde_json::from_str(
            &std::fs::read_to_string(env.home.join(".gemini/antigravity/mcp_config.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(agy_json["mcpServers"]["github"]["command"], "gh-mcp");
        assert_eq!(
            agy_json["mcpServers"]["pineburst"]["args"],
            json!(["--mcp-stdio", "--agent", "antigravity"])
        );

        // Second run must be 100% Unchanged!
        let second = run_setup(&args).unwrap();
        assert!(
            second
                .changes
                .iter()
                .all(|c| c.action == FileChangeKind::Unchanged)
        );
    }

    #[test]
    fn project_scope_and_dry_run_and_no_hooks() {
        let env = TempEnv::new("proj-dry");

        let mut dry = base_setup(&env.home, &env.project);
        dry.scope = "project".to_string();
        dry.dry_run = true;
        let dry_report = run_setup(&dry).unwrap();
        assert!(
            dry_report
                .changes
                .iter()
                .all(|c| c.action == FileChangeKind::Created)
        );
        // Nothing written on disk in dry_run!
        assert!(!env.project.join(".mcp.json").exists());
        assert!(!env.project.join(".claude/settings.local.json").exists());
        assert!(!env.project.join(".codex/config.toml").exists());
        assert!(!env.project.join(".cursor/mcp.json").exists());
        assert!(!env.project.join("opencode.json").exists());
        assert!(!env.project.join(".gemini/antigravity/mcp_config.json").exists());

        // Real run in project scope with --no-hooks
        let mut real = base_setup(&env.home, &env.project);
        real.scope = "project".to_string();
        real.no_hooks = true;
        let report = run_setup(&real).unwrap();
        assert!(!report.hooks);
        assert!(env.project.join(".mcp.json").exists());
        assert!(!env.project.join(".claude/settings.local.json").exists());
        assert!(env.project.join(".codex/config.toml").exists());
        assert!(env.project.join(".cursor/mcp.json").exists());
        assert!(env.project.join("opencode.json").exists());
        assert!(env.project.join(".gemini/antigravity/mcp_config.json").exists());
    }

    #[test]
    fn uninstall_removes_only_pineburst_and_preserves_everything_else() {
        let env = TempEnv::new("uninstall");

        // Setup all 5 clients alongside existing servers/hooks/sections.
        std::fs::write(
            env.home.join(".claude.json"),
            r#"{"mcpServers":{"keep-me":{"command":"keep"}}}"#,
        )
        .unwrap();
        std::fs::create_dir_all(env.home.join(".claude")).unwrap();
        std::fs::write(
            env.home.join(".claude/settings.json"),
            r#"{"hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"echo hi"}]}]}}"#,
        )
        .unwrap();
        std::fs::create_dir_all(env.home.join(".codex")).unwrap();
        std::fs::write(
            env.home.join(".codex/config.toml"),
            "model = \"o3\"\n\n[mcp_servers.keep]\ncommand = \"keep\"\n",
        )
        .unwrap();

        let setup_args = base_setup(&env.home, &env.project);
        run_setup(&setup_args).unwrap();

        // Dry-run uninstall should report Removed without modifying files.
        let dry_uninstall = UninstallArgs {
            agent: "all".to_string(),
            scope: "user".to_string(),
            hooks: false,
            no_hooks: false,
            home: Some(env.home.clone()),
            project_dir: Some(env.project.clone()),
            dry_run: true,
            json: false,
        };
        let dry_rep = run_uninstall(&dry_uninstall).unwrap();
        assert!(
            dry_rep
                .changes
                .iter()
                .all(|c| c.action == FileChangeKind::Removed)
        );
        let still_there: Value =
            serde_json::from_str(&std::fs::read_to_string(env.home.join(".claude.json")).unwrap())
                .unwrap();
        assert!(still_there["mcpServers"]["pineburst"].is_object());

        // Real uninstall
        let mut real_uninstall = dry_uninstall;
        real_uninstall.dry_run = false;
        let rep = run_uninstall(&real_uninstall).unwrap();
        assert!(
            rep.changes
                .iter()
                .all(|c| c.action == FileChangeKind::Removed)
        );

        let claude_json: Value =
            serde_json::from_str(&std::fs::read_to_string(env.home.join(".claude.json")).unwrap())
                .unwrap();
        assert!(claude_json["mcpServers"]["keep-me"].is_object());
        assert!(claude_json["mcpServers"].get("pineburst").is_none());

        let claude_settings: Value = serde_json::from_str(
            &std::fs::read_to_string(env.home.join(".claude/settings.json")).unwrap(),
        )
        .unwrap();
        let pre = claude_settings["hooks"]["PreToolUse"].as_array().unwrap();
        assert_eq!(pre.len(), 1);
        assert_eq!(pre[0]["matcher"], "Bash");
        assert!(claude_settings["hooks"].get("PostToolUse").is_none());

        let codex_toml = std::fs::read_to_string(env.home.join(".codex/config.toml")).unwrap();
        assert!(codex_toml.contains("model = \"o3\""));
        assert!(codex_toml.contains("[mcp_servers.keep]"));
        assert!(!codex_toml.contains("pineburst"));

        // Second uninstall is Unchanged
        let second = run_uninstall(&real_uninstall).unwrap();
        assert!(second.changes.iter().all(|c| c.action
            == if c.kind == "skill" {
                FileChangeKind::NotFound
            } else {
                FileChangeKind::Unchanged
            }));
    }

    #[tokio::test]
    async fn doctor_checks_health_and_all_client_configs() {
        let env = TempEnv::new("doctor");
        let setup_args = base_setup(&env.home, &env.project);
        run_setup(&setup_args).unwrap();

        // Bind a mock /health server on an ephemeral port
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let app = Router::new().route(
            "/health",
            get(move || async move {
                axum::Json(json!({
                    "ok": true,
                    "port": port,
                    "workspace": "/tmp/ws"
                }))
            }),
        );
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        let doc_args = DoctorArgs {
            agent: None,
            scope: "user".to_string(),
            port,
            home: Some(env.home.clone()),
            project_dir: Some(env.project.clone()),
            json: true,
        };
        let report = run_doctor(&doc_args).await.unwrap();
        assert!(report.hub.reachable);
        assert_eq!(report.hub.workspace.as_deref(), Some("/tmp/ws"));
        assert_eq!(report.clients.len(), 5);
        for c in &report.clients {
            assert!(c.mcp_configured, "expected {} configured", c.client.as_str());
            assert_eq!(c.mcp_command.as_deref(), Some("/usr/local/bin/pine"));
            if c.client == ClientKind::ClaudeCode {
                assert_eq!(c.pre_tool_use_hook, Some(true));
                assert_eq!(c.post_tool_use_hook, Some(true));
            }
        }

        server.abort();
    }

    #[test]
    fn suggest_verify_cmd_follows_inference_order() {
        let env = TempEnv::new("verify-cmd");
        assert_eq!(suggest_verify_cmd(&env.project), None);

        // go.mod
        std::fs::write(env.project.join("go.mod"), "module example.com/test\n").unwrap();
        assert_eq!(
            suggest_verify_cmd(&env.project).map(|s| s.command),
            Some("go test ./...".to_string())
        );

        // pytest.ini / pyproject.toml take precedence over go.mod
        std::fs::write(env.project.join("pytest.ini"), "[pytest]\n").unwrap();
        assert_eq!(
            suggest_verify_cmd(&env.project).map(|s| s.command),
            Some("pytest".to_string())
        );

        // package.json WITHOUT scripts.test falls through to pytest
        std::fs::write(
            env.project.join("package.json"),
            r#"{"name":"web","scripts":{"build":"vite build"}}"#,
        )
        .unwrap();
        assert_eq!(
            suggest_verify_cmd(&env.project).map(|s| s.command),
            Some("pytest".to_string())
        );

        // package.json WITH scripts.test -> npm test, or pnpm test when pnpm-lock.yaml exists
        std::fs::write(
            env.project.join("package.json"),
            r#"{"name":"web","scripts":{"test":"vitest run"}}"#,
        )
        .unwrap();
        assert_eq!(
            suggest_verify_cmd(&env.project).map(|s| s.command),
            Some("npm test".to_string())
        );
        std::fs::write(env.project.join("pnpm-lock.yaml"), "lockfileVersion: '9.0'\n").unwrap();
        assert_eq!(
            suggest_verify_cmd(&env.project).map(|s| s.command),
            Some("pnpm test".to_string())
        );

        // Cargo.toml takes highest precedence
        std::fs::write(env.project.join("Cargo.toml"), "[package]\nname=\"x\"\n").unwrap();
        assert_eq!(
            suggest_verify_cmd(&env.project).map(|s| s.command),
            Some("cargo test".to_string())
        );
    }

    #[tokio::test]
    async fn detect_environment_probes_agents_servers_standby_and_cli_symlink() {
        let env = TempEnv::new("detect-env");
        let bin_dir = env.root.join("mock-bin");
        std::fs::create_dir_all(&bin_dir).unwrap();

        let make_exec = |dir: &Path, name: &str| {
            let p = dir.join(name);
            std::fs::write(&p, "#!/bin/sh\nexit 0\n").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mut perms = std::fs::metadata(&p).unwrap().permissions();
                perms.set_mode(0o755);
                std::fs::set_permissions(&p, perms).unwrap();
            }
            p
        };
        let claude_path = make_exec(&bin_dir, "claude");
        let aider_path = make_exec(&bin_dir, "aider");
        let fake_exe = make_exec(&env.root, "pine-app-binary");
        let fake_exe_v2 = make_exec(&env.root, "pine-app-binary-v2");

        // Mock Ollama + LM Studio servers
        let ollama_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let ollama_url = format!("http://127.0.0.1:{}", ollama_listener.local_addr().unwrap().port());
        let ollama_srv = tokio::spawn(async move {
            let app = Router::new().route(
                "/api/tags",
                get(|| async {
                    axum::Json(json!({ "models": [{ "name": "qwen2.5-coder:7b" }] }))
                }),
            );
            axum::serve(ollama_listener, app).await.unwrap();
        });

        let lms_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let lms_url = format!("http://127.0.0.1:{}", lms_listener.local_addr().unwrap().port());
        let lms_srv = tokio::spawn(async move {
            let app = Router::new().route(
                "/v1/models",
                get(|| async {
                    axum::Json(json!({ "data": [{ "id": "deepseek-coder-v2" }] }))
                }),
            );
            axum::serve(lms_listener, app).await.unwrap();
        });

        std::fs::write(env.project.join("Cargo.toml"), "[package]\nname=\"demo\"\n").unwrap();
        let path_os = std::ffi::OsString::from(bin_dir.as_os_str());
        let detected = detect_environment_with(
            &env.project,
            &env.home,
            Some(&path_os),
            &ollama_url,
            &lms_url,
        )
        .await;

        assert!(!detected.is_standby_workspace);
        assert!(!detected.has_config_file);
        assert_eq!(detected.cli_agents.len(), 2);
        assert_eq!(detected.cli_agents[0].id, "claude");
        assert_eq!(detected.cli_agents[0].path, claude_path.to_string_lossy());
        assert_eq!(detected.cli_agents[1].id, "aider");
        assert_eq!(detected.cli_agents[1].path, aider_path.to_string_lossy());
        assert_eq!(detected.local_servers.len(), 2);
        assert_eq!(detected.local_servers[0].id, "ollama");
        assert_eq!(detected.local_servers[0].models, vec!["qwen2.5-coder:7b"]);
        assert_eq!(detected.local_servers[1].id, "lmstudio");
        assert_eq!(detected.local_servers[1].models, vec!["deepseek-coder-v2"]);
        assert_eq!(
            detected.suggested_verify_cmd.as_ref().map(|s| s.command.as_str()),
            Some("cargo test")
        );
        assert!(!detected.cli_status.installed);
        assert!(!detected.cli_status.in_path);
        let expected_hint = if cfg!(windows) {
            "$env:Path = \"$env:USERPROFILE\\.local\\bin;$env:Path\""
        } else {
            "export PATH=\"$HOME/.local/bin:$PATH\""
        };
        assert_eq!(detected.cli_status.shell_hint.as_deref(), Some(expected_hint));

        // Standby detection + .pineburst.json presence
        let standby_dir = env.home.join(".pineburst").join("standby");
        std::fs::create_dir_all(&standby_dir).unwrap();
        std::fs::write(standby_dir.join(".pineburst.json"), "{}").unwrap();
        let standby_detect = detect_environment_with(
            &standby_dir,
            &env.home,
            Some(&path_os),
            "http://127.0.0.1:1",
            "http://127.0.0.1:2",
        )
        .await;
        assert!(standby_detect.is_standby_workspace);
        assert!(standby_detect.has_config_file);
        assert!(standby_detect.local_servers.is_empty());

        // CLI installation + replacement + PATH check
        let installed = install_cli_symlink_for(&env.home, Some(&path_os), &fake_exe).unwrap();
        assert!(installed.installed);
        let expected_installed = if cfg!(windows) {
            env.home.join(".local").join("bin").join("pine.exe")
        } else {
            fake_exe.clone()
        };
        assert_eq!(
            installed.target_path.as_deref(),
            Some(expected_installed.to_string_lossy().as_ref())
        );
        assert!(!installed.in_path);
        assert!(installed.shell_hint.is_some());

        let local_bin = env.home.join(".local").join("bin");
        let with_local_bin = std::env::join_paths([local_bin.as_path(), bin_dir.as_path()]).unwrap();
        let replaced =
            install_cli_symlink_for(&env.home, Some(&with_local_bin), &fake_exe_v2).unwrap();
        assert!(replaced.installed);
        let expected_replaced = if cfg!(windows) {
            env.home.join(".local").join("bin").join("pine.exe")
        } else {
            fake_exe_v2.clone()
        };
        assert_eq!(
            replaced.target_path.as_deref(),
            Some(expected_replaced.to_string_lossy().as_ref())
        );
        assert!(replaced.in_path);
        assert_eq!(replaced.shell_hint, None);

        ollama_srv.abort();
        lms_srv.abort();
    }
}
