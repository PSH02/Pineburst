use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use chrono::Utc;
use dashmap::DashMap;
use tokio::sync::broadcast;
use uuid::Uuid;

use crate::models::{
    AgentSession, AgentStatus, BranchGraph, BurstWidget, CodeLocation, HubEvent,
    HubStateSnapshot, InlineNote, LineDiff, PineburstConfig, PulseAction, PulseCursor,
    PulseRequest, StreamChunk, StreamRun, StreamStatus,
};

const AGENT_PALETTE: &[&str] = &[
    "#10b981", // emerald-500
    "#3b82f6", // blue-500
    "#f59e0b", // amber-500
    "#ec4899", // pink-500
    "#8b5cf6", // violet-500
    "#06b6d4", // cyan-500
    "#f97316", // orange-500
    "#84cc16", // lime-500
];

const MAX_HISTORY_LEN: usize = 200;
const MAX_STREAM_CHUNKS: usize = 5000;

pub struct HubState {
    pub workspace_root: RwLock<PathBuf>,
    pub hub_port: RwLock<u16>,
    pub agents: DashMap<String, AgentSession>,
    pub pulses: DashMap<String, PulseCursor>,
    pub notes: DashMap<String, Vec<InlineNote>>,
    pub diffs: DashMap<String, Vec<LineDiff>>,
    pub file_baselines: DashMap<String, String>,
    pub widgets: DashMap<String, BurstWidget>,
    pub streams: DashMap<String, StreamRun>,
    pub history: RwLock<Vec<CodeLocation>>,
    pub active_location: RwLock<Option<CodeLocation>>,
    pub active_branch: RwLock<Option<BranchGraph>>,
    pub config: RwLock<PineburstConfig>,
    pub events_tx: broadcast::Sender<HubEvent>,
}

impl HubState {
    pub fn new(workspace_root: PathBuf, hub_port: u16, config: PineburstConfig) -> Self {
        let (events_tx, _) = broadcast::channel(1024);
        Self {
            workspace_root: RwLock::new(workspace_root),
            hub_port: RwLock::new(hub_port),
            agents: DashMap::new(),
            pulses: DashMap::new(),
            notes: DashMap::new(),
            diffs: DashMap::new(),
            file_baselines: DashMap::new(),
            widgets: DashMap::new(),
            streams: DashMap::new(),
            history: RwLock::new(Vec::new()),
            active_location: RwLock::new(None),
            active_branch: RwLock::new(None),
            config: RwLock::new(config),
            events_tx,
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<HubEvent> {
        self.events_tx.subscribe()
    }

    pub fn emit(&self, event: HubEvent) {
        let _ = self.events_tx.send(event);
    }

    pub fn color_for_agent(agent_id: &str) -> String {
        let mut hash: u64 = 5381;
        for byte in agent_id.as_bytes() {
            hash = hash.wrapping_mul(33).wrapping_add(u64::from(*byte));
        }
        let idx = (hash as usize) % AGENT_PALETTE.len();
        AGENT_PALETTE[idx].to_string()
    }

    pub fn workspace_root(&self) -> PathBuf {
        self.workspace_root
            .read()
            .expect("workspace_root lock poisoned")
            .clone()
    }

    pub fn hub_port(&self) -> u16 {
        *self.hub_port.read().expect("hub_port lock poisoned")
    }

    pub fn set_hub_port(&self, port: u16) {
        *self.hub_port.write().expect("hub_port lock poisoned") = port;
    }

    pub fn resolve_path(&self, raw_path: &str) -> PathBuf {
        let candidate = Path::new(raw_path);
        if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            self.workspace_root().join(candidate)
        }
    }

    pub fn normalize_path(&self, raw_path: &str) -> String {
        let root = self.workspace_root();
        let resolved = self.resolve_path(raw_path);
        let clean = resolved
            .canonicalize()
            .unwrap_or_else(|_| resolved.clone());
        let clean_root = root.canonicalize().unwrap_or(root);
        if let Ok(rel) = clean.strip_prefix(&clean_root) {
            rel.to_string_lossy().replace('\\', "/")
        } else {
            raw_path.replace('\\', "/")
        }
    }

    pub fn upsert_agent(
        &self,
        id: String,
        name: Option<String>,
        cwd: Option<String>,
        client_name: Option<String>,
        status: AgentStatus,
        active_file: Option<String>,
        active_line: Option<u32>,
    ) -> AgentSession {
        let now = Utc::now();
        let normalized_file = active_file.map(|f| self.normalize_path(&f));
        let session = {
            let mut entry = self.agents.entry(id.clone()).or_insert_with(|| AgentSession {
                id: id.clone(),
                name: name.clone().unwrap_or_else(|| id.clone()),
                color: Self::color_for_agent(&id),
                cwd: cwd.clone(),
                client_name: client_name.clone(),
                status,
                last_seen: now,
                active_file: normalized_file.clone(),
                active_line,
            });
            if let Some(n) = name {
                if !n.trim().is_empty() {
                    entry.name = n;
                }
            }
            if cwd.is_some() {
                entry.cwd = cwd;
            }
            if client_name.is_some() {
                entry.client_name = client_name;
            }
            entry.status = status;
            entry.last_seen = now;
            if normalized_file.is_some() {
                entry.active_file = normalized_file;
            }
            if active_line.is_some() {
                entry.active_line = active_line;
            }
            entry.clone()
        };
        self.emit(HubEvent::AgentUpdated(session.clone()));
        session
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_open(
        &self,
        agent_id: &str,
        path: String,
        start_line: u32,
        end_line: u32,
        title: Option<String>,
        note: Option<String>,
        focus: bool,
    ) -> CodeLocation {
        let norm_path = self.normalize_path(&path);
        let agent = self.upsert_agent(
            agent_id.to_string(),
            None,
            None,
            None,
            AgentStatus::Reading,
            Some(norm_path.clone()),
            Some(start_line),
        );
        let now = Utc::now();
        let loc = CodeLocation {
            path: norm_path.clone(),
            start_line,
            end_line: end_line.max(start_line),
            title: title.clone(),
            note: note.clone(),
            agent_id: agent.id.clone(),
            agent_name: agent.name.clone(),
            agent_color: agent.color.clone(),
            opened_at: now,
        };

        if let Some(note_text) = note {
            if !note_text.trim().is_empty() {
                let inline = InlineNote {
                    id: Uuid::new_v4().to_string(),
                    path: norm_path.clone(),
                    start_line,
                    end_line: end_line.max(start_line),
                    title,
                    note: note_text,
                    agent_id: agent.id,
                    agent_name: agent.name,
                    agent_color: agent.color,
                    created_at: now,
                };
                self.notes.entry(norm_path).or_default().push(inline);
            }
        }

        {
            let mut history = self.history.write().expect("history lock poisoned");
            history.insert(0, loc.clone());
            if history.len() > MAX_HISTORY_LEN {
                history.truncate(MAX_HISTORY_LEN);
            }
        }
        *self
            .active_location
            .write()
            .expect("active_location lock poisoned") = Some(loc.clone());

        self.emit(HubEvent::LocationOpened {
            location: loc.clone(),
            focus,
        });
        loc
    }

    pub fn update_pulse(&self, req: PulseRequest) -> PulseCursor {
        let norm_path = self.normalize_path(&req.path);
        let status = match req.action {
            PulseAction::Read => AgentStatus::Reading,
            PulseAction::Edit => AgentStatus::Editing,
        };
        let agent = self.upsert_agent(
            req.agent_id,
            req.agent_name,
            req.cwd,
            None,
            status,
            Some(norm_path.clone()),
            Some(req.start_line),
        );
        let cursor = PulseCursor {
            agent_id: agent.id.clone(),
            agent_name: agent.name,
            agent_color: agent.color,
            action: req.action,
            path: norm_path,
            start_line: req.start_line,
            end_line: req.end_line.unwrap_or(req.start_line).max(req.start_line),
            updated_at: Utc::now(),
        };
        self.pulses.insert(agent.id, cursor.clone());
        self.emit(HubEvent::PulseUpdated(cursor.clone()));
        cursor
    }

    pub fn set_file_diffs(&self, path: String, diffs: Vec<LineDiff>) {
        let norm_path = self.normalize_path(&path);
        if diffs.is_empty() {
            self.diffs.remove(&norm_path);
        } else {
            self.diffs.insert(norm_path.clone(), diffs.clone());
        }
        self.emit(HubEvent::FileDiffUpdated {
            path: norm_path,
            diffs,
        });
    }

    pub fn set_branch(&self, graph: BranchGraph) {
        *self
            .active_branch
            .write()
            .expect("active_branch lock poisoned") = Some(graph.clone());
        self.emit(HubEvent::BranchUpdated(graph));
    }

    pub fn upsert_burst(&self, widget: BurstWidget) {
        self.widgets
            .insert(widget.widget_id.clone(), widget.clone());
        self.emit(HubEvent::BurstUpdated(widget));
    }

    pub fn clear_burst(&self, widget_id: &str) -> bool {
        let removed = self.widgets.remove(widget_id).is_some();
        if removed {
            self.emit(HubEvent::BurstRemoved {
                widget_id: widget_id.to_string(),
            });
        }
        removed
    }

    pub fn start_stream(&self, run: StreamRun) {
        self.streams.insert(run.run_id.clone(), run.clone());
        self.emit(HubEvent::StreamStarted(run));
    }

    pub fn append_stream_chunk(&self, chunk: StreamChunk) {
        if let Some(mut run) = self.streams.get_mut(&chunk.run_id) {
            if run.chunks.len() >= MAX_STREAM_CHUNKS {
                run.chunks.remove(0);
            }
            run.chunks.push(chunk.clone());
        }
        self.emit(HubEvent::StreamChunk(chunk));
    }

    pub fn finish_stream(&self, run_id: &str, status: StreamStatus, exit_code: Option<i32>) {
        let finished_at = Utc::now();
        if let Some(mut run) = self.streams.get_mut(run_id) {
            run.status = status;
            run.exit_code = exit_code;
            run.finished_at = Some(finished_at);
        }
        self.emit(HubEvent::StreamFinished {
            run_id: run_id.to_string(),
            status,
            exit_code,
            finished_at,
        });
    }

    pub fn set_config(&self, config: PineburstConfig) {
        *self.config.write().expect("config lock poisoned") = config.clone();
        self.emit(HubEvent::ConfigUpdated(config));
    }

    pub fn snapshot(&self) -> HubStateSnapshot {
        let mut agents: Vec<AgentSession> =
            self.agents.iter().map(|e| e.value().clone()).collect();
        agents.sort_by(|a, b| b.last_seen.cmp(&a.last_seen));

        let history = self
            .history
            .read()
            .expect("history lock poisoned")
            .clone();
        let active_location = self
            .active_location
            .read()
            .expect("active_location lock poisoned")
            .clone();
        let pulses: Vec<PulseCursor> = self.pulses.iter().map(|e| e.value().clone()).collect();
        let notes: HashMap<String, Vec<InlineNote>> = self
            .notes
            .iter()
            .map(|e| (e.key().clone(), e.value().clone()))
            .collect();
        let diffs: HashMap<String, Vec<LineDiff>> = self
            .diffs
            .iter()
            .map(|e| (e.key().clone(), e.value().clone()))
            .collect();
        let active_branch = self
            .active_branch
            .read()
            .expect("active_branch lock poisoned")
            .clone();

        let mut widgets: Vec<BurstWidget> =
            self.widgets.iter().map(|e| e.value().clone()).collect();
        widgets.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));

        let mut streams: Vec<StreamRun> =
            self.streams.iter().map(|e| e.value().clone()).collect();
        streams.sort_by(|a, b| b.started_at.cmp(&a.started_at));

        let config = self.config.read().expect("config lock poisoned").clone();

        HubStateSnapshot {
            workspace_root: self.workspace_root().to_string_lossy().to_string(),
            hub_port: self.hub_port(),
            agents,
            history,
            active_location,
            pulses,
            notes,
            diffs,
            active_branch,
            widgets,
            streams,
            config,
        }
    }
}
