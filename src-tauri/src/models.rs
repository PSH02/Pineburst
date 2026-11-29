use std::collections::HashMap;

use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AgentStatus {
    Reading,
    Editing,
    Idle,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentSession {
    pub id: String,
    pub name: String,
    pub color: String,
    pub cwd: Option<String>,
    pub client_name: Option<String>,
    pub status: AgentStatus,
    pub last_seen: DateTime<Utc>,
    pub active_file: Option<String>,
    pub active_line: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodeLocation {
    pub path: String,
    pub start_line: u32,
    pub end_line: u32,
    pub title: Option<String>,
    pub note: Option<String>,
    pub agent_id: String,
    pub agent_name: String,
    pub agent_color: String,
    pub opened_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PulseAction {
    Read,
    Edit,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PulseCursor {
    pub agent_id: String,
    pub agent_name: String,
    pub agent_color: String,
    pub action: PulseAction,
    pub path: String,
    pub start_line: u32,
    pub end_line: u32,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineDiffKind {
    Added,
    Modified,
    Deleted,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LineDiff {
    pub line: u32,
    pub kind: LineDiffKind,
    pub old_text: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InlineNote {
    pub id: String,
    pub path: String,
    pub start_line: u32,
    pub end_line: u32,
    pub title: Option<String>,
    pub note: String,
    pub agent_id: String,
    pub agent_name: String,
    pub agent_color: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FilePayload {
    pub path: String,
    pub content: String,
    pub language: String,
    pub diffs: Vec<LineDiff>,
    pub notes: Vec<InlineNote>,
    pub pulses: Vec<PulseCursor>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BranchNode {
    pub id: String,
    pub label: String,
    pub kind: String,
    pub path: String,
    pub start_line: u32,
    pub end_line: u32,
    pub is_root: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BranchEdge {
    pub id: String,
    pub source: String,
    pub target: String,
    pub relation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BranchGraph {
    pub root_symbol: String,
    pub path: String,
    pub depth: u32,
    pub source: String,
    pub nodes: Vec<BranchNode>,
    pub edges: Vec<BranchEdge>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BurstScope {
    Agent,
    Global,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BurstComponent {
    Button {
        id: String,
        label: String,
        command: String,
        #[serde(default)]
        destructive: bool,
        #[serde(default)]
        variant: Option<String>,
        #[serde(default)]
        cwd: Option<String>,
    },
    Checkbox {
        id: String,
        label: String,
        #[serde(default)]
        default_value: bool,
        #[serde(default)]
        description: Option<String>,
    },
    Input {
        id: String,
        label: String,
        #[serde(default)]
        placeholder: Option<String>,
        #[serde(default)]
        default_value: Option<String>,
    },
    Select {
        id: String,
        label: String,
        options: Vec<String>,
        #[serde(default)]
        default_value: Option<String>,
    },
    Text {
        id: String,
        content: String,
        #[serde(default)]
        variant: Option<String>,
    },
    Badge {
        id: String,
        label: String,
        #[serde(default)]
        variant: Option<String>,
    },
    Divider {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        label: Option<String>,
    },
    UiResource {
        id: String,
        uri: String,
        #[serde(default)]
        html: Option<String>,
        #[serde(default)]
        height: Option<u32>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BurstWidget {
    pub widget_id: String,
    pub scope: BurstScope,
    pub agent_id: Option<String>,
    pub agent_name: Option<String>,
    pub title: String,
    pub components: Vec<BurstComponent>,
    pub ui_uri: Option<String>,
    pub ui_html: Option<String>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamStatus {
    Running,
    Success,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamSource {
    Stdout,
    Stderr,
    System,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamChunk {
    pub run_id: String,
    pub stream: StreamSource,
    pub line: String,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamRun {
    pub run_id: String,
    pub widget_id: Option<String>,
    pub label: String,
    pub command: String,
    pub cwd: Option<String>,
    pub status: StreamStatus,
    pub exit_code: Option<i32>,
    pub started_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    pub chunks: Vec<StreamChunk>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BurstPreset {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    pub scope: BurstScope,
    pub title: String,
    #[serde(default)]
    pub components: Vec<BurstComponent>,
    #[serde(default)]
    pub ui_uri: Option<String>,
    #[serde(default)]
    pub ui_html: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LspServerConfig {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct HooksConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub auto_follow: bool,
    #[serde(default)]
    pub destructive_patterns: Vec<String>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PineburstConfig {
    #[serde(default)]
    pub presets: Vec<BurstPreset>,
    #[serde(default)]
    pub lsp: HashMap<String, LspServerConfig>,
    #[serde(default)]
    pub hooks: HooksConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PulseRequest {
    pub agent_id: String,
    #[serde(default)]
    pub agent_name: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    pub action: PulseAction,
    pub path: String,
    pub start_line: u32,
    #[serde(default)]
    pub end_line: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunCommandRequest {
    #[serde(default)]
    pub widget_id: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
    pub command: String,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub inputs: Option<HashMap<String, serde_json::Value>>,
    #[serde(default)]
    pub destructive: Option<bool>,
    #[serde(default)]
    pub confirmed: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HubStateSnapshot {
    pub workspace_root: String,
    pub hub_port: u16,
    pub agents: Vec<AgentSession>,
    pub history: Vec<CodeLocation>,
    pub active_location: Option<CodeLocation>,
    pub pulses: Vec<PulseCursor>,
    pub notes: HashMap<String, Vec<InlineNote>>,
    pub diffs: HashMap<String, Vec<LineDiff>>,
    pub active_branch: Option<BranchGraph>,
    pub widgets: Vec<BurstWidget>,
    pub streams: Vec<StreamRun>,
    pub config: PineburstConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload", rename_all = "snake_case")]
pub enum HubEvent {
    AgentUpdated(AgentSession),
    LocationOpened {
        location: CodeLocation,
        focus: bool,
    },
    PulseUpdated(PulseCursor),
    FileDiffUpdated {
        path: String,
        diffs: Vec<LineDiff>,
    },
    BranchUpdated(BranchGraph),
    BurstUpdated(BurstWidget),
    BurstRemoved {
        widget_id: String,
    },
    StreamStarted(StreamRun),
    StreamChunk(StreamChunk),
    StreamFinished {
        run_id: String,
        status: StreamStatus,
        exit_code: Option<i32>,
        finished_at: DateTime<Utc>,
    },
    ConfigUpdated(PineburstConfig),
}
