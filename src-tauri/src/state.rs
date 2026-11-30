use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::RwLock;

use chrono::{Duration as ChronoDuration, Utc};
use dashmap::DashMap;
use tokio::sync::broadcast;
use uuid::Uuid;

use crate::models::{
    AgentSession, AgentStatus, BoardMessage, BranchGraph, BurstWidget, BurstWidgetKind,
    CatalogSnapshot, CodeLocation, CostSavingsReport, HubEvent, HubStateSnapshot, InlineNote,
    LineDiff, PineburstConfig, ProactiveRuntimeState, ProactiveStatus, ProjectAgentBadge,
    ProjectEntry, ProjectRegistry, ProjectRegistrySnapshot, ProjectView, PulseAction, PulseCursor,
    PulseRequest, QaEntry, RaceSession, ResourceLease, SpeculativeItem, StreamChunk, StreamRun,
    StreamStatus, TasteRule, TidyPlan, TrajectoryEvent, TrajectoryKind, WorkerJob, WorkerJobStatus,
    WorkerPoolSnapshot, WorkerStatus, WorkerView,
};

const AGENT_PALETTE: &[&str] = &[
    "#FFB36B", // orange
    "#FF9EBB", // peach
    "#FFE066", // lemon
    "#FF7A8A", // cherry
    "#FF8A80", // apple
    "#C49BFF", // grape
    "#FF8FA3", // strawberry
    "#7EC8FF", // blueberry
];

const AGENT_AVATARS: &[&str] = &[
    "orange",
    "peach",
    "lemon",
    "cherry",
    "apple",
    "grape",
    "strawberry",
    "blueberry",
];

const MAX_HISTORY_LEN: usize = 200;
const MAX_STREAM_CHUNKS: usize = 5000;
const MAX_TRAJECTORY_LEN: usize = 1000;
const BOARD_FILE: &str = ".pineburst/board.json";
const WORKER_JOBS_FILE: &str = ".pineburst/worker-jobs.json";
const MAX_BOARD_MESSAGES: usize = 500;
const MAX_WORKER_JOBS: usize = 200;

fn load_board_messages(root: &Path) -> Vec<BoardMessage> {
    let path = root.join(BOARD_FILE);
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let mut messages: Vec<BoardMessage> = serde_json::from_str(&raw).unwrap_or_default();
    if messages.len() > MAX_BOARD_MESSAGES {
        let drop_count = messages.len() - MAX_BOARD_MESSAGES;
        messages.drain(0..drop_count);
    }
    messages
}

fn save_board_messages_to_root(root: &Path, messages: &[BoardMessage]) {
    let start = messages.len().saturating_sub(MAX_BOARD_MESSAGES);
    if let Ok(json) = serde_json::to_string_pretty(&messages[start..]) {
        let _ = crate::setup::write_atomic(&root.join(BOARD_FILE), &json);
    }
}

fn load_worker_jobs(root: &Path) -> Vec<WorkerJob> {
    let path = root.join(WORKER_JOBS_FILE);
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let mut jobs: Vec<WorkerJob> = serde_json::from_str(&raw).unwrap_or_default();
    jobs.sort_by(|a, b| b.started_at.cmp(&a.started_at));
    jobs.truncate(MAX_WORKER_JOBS);
    jobs
}

fn save_worker_jobs_to_root(root: &Path, jobs: &[WorkerJob]) {
    let mut sorted = jobs.to_vec();
    sorted.sort_by(|a, b| b.started_at.cmp(&a.started_at));
    sorted.truncate(MAX_WORKER_JOBS);
    if let Ok(json) = serde_json::to_string_pretty(&sorted) {
        let _ = crate::setup::write_atomic(&root.join(WORKER_JOBS_FILE), &json);
    }
}

fn load_and_reconcile_persisted(root: &Path) -> (Vec<BoardMessage>, u64, Vec<WorkerJob>) {
    let mut board = load_board_messages(root);
    let mut jobs = load_worker_jobs(root);
    let now = Utc::now();

    let mut jobs_dirty = false;
    for job in &mut jobs {
        if matches!(job.status, WorkerJobStatus::Running | WorkerJobStatus::Verifying) {
            job.status = WorkerJobStatus::Failed;
            job.error = Some("Interrupted by Hub restart".to_string());
            if job.finished_at.is_none() {
                job.finished_at = Some(now);
            }
            jobs_dirty = true;
        }
    }

    let mut board_dirty = false;
    for msg in &mut board {
        let Some(meta) = msg.metadata.as_mut().and_then(|v| v.as_object_mut()) else {
            continue;
        };
        if meta.get("kind").and_then(|v| v.as_str()) != Some("worker_evidence") {
            continue;
        }
        let status = meta.get("status").and_then(|v| v.as_str());
        if matches!(status, Some("running" | "verifying")) {
            meta.insert("status".to_string(), serde_json::json!("failed"));
            if meta.get("error").is_none_or(|v| v.is_null()) {
                meta.insert(
                    "error".to_string(),
                    serde_json::json!("Interrupted by Hub restart"),
                );
            }
            board_dirty = true;
        }
    }

    if jobs_dirty {
        save_worker_jobs_to_root(root, &jobs);
    }
    if board_dirty {
        save_board_messages_to_root(root, &board);
    }

    let max_board_id = board.iter().map(|m| m.id).max().unwrap_or(0);
    (board, max_board_id, jobs)
}

pub struct HubState {
    pub workspace_root: RwLock<PathBuf>,
    pub hub_port: RwLock<u16>,
    pub agents: DashMap<String, AgentSession>,
    pub pulses: DashMap<String, PulseCursor>,
    pub notes: DashMap<String, Vec<InlineNote>>,
    pub diffs: DashMap<String, Vec<LineDiff>>,
    pub file_baselines: DashMap<String, String>,
    pub worktree_diffs: DashMap<String, DashMap<String, Vec<LineDiff>>>,
    pub worktree_baselines: DashMap<(String, String), String>,
    pub watched_worktrees: DashMap<PathBuf, ()>,
    pub(crate) file_watcher: std::sync::Mutex<Option<notify::RecommendedWatcher>>,
    pub(crate) worktree_land_status: DashMap<PathBuf, crate::models::WorktreeLandStatus>,
    pub(crate) worktree_operations: std::sync::Mutex<()>,
    pub widgets: DashMap<String, BurstWidget>,
    pub streams: DashMap<String, StreamRun>,
    pub history: RwLock<Vec<CodeLocation>>,
    pub active_location: RwLock<Option<CodeLocation>>,
    pub active_branch: RwLock<Option<BranchGraph>>,
    pub board: RwLock<Vec<BoardMessage>>,
    pub board_seq: AtomicU64,
    pub board_read_cursors: DashMap<String, u64>,
    pub(crate) board_auto_dedupe: DashMap<String, chrono::DateTime<Utc>>,
    pub(crate) reviews: RwLock<Result<Vec<crate::models::ReviewItem>, String>>,
    pub trajectory: RwLock<Vec<TrajectoryEvent>>,
    pub trajectory_seq: AtomicU64,
    pub workers: DashMap<String, WorkerView>,
    pub worker_jobs: DashMap<String, WorkerJob>,
    pub worker_pool_enabled: RwLock<bool>,
    pub qa_history: RwLock<Vec<QaEntry>>,
    pub catalog: RwLock<Option<CatalogSnapshot>>,
    pub tidy_plans: DashMap<String, TidyPlan>,
    pub leases: DashMap<String, ResourceLease>,
    pub(crate) lease_claims: std::sync::Mutex<()>,
    pub proactive_runtime: RwLock<ProactiveRuntimeState>,
    pub active_playbook: RwLock<Option<String>>,
    pub project_registry: RwLock<ProjectRegistry>,
    pub races: DashMap<String, RaceSession>,
    pub orchestration_runs: DashMap<String, crate::models::OrchestrationRun>,
    pub orchestration_cancelled: DashMap<String, ()>,
    pub taste_rules: RwLock<Vec<TasteRule>>,
    pub speculative_inbox: DashMap<String, SpeculativeItem>,
    pub cost_savings: RwLock<CostSavingsReport>,
    pub config: RwLock<PineburstConfig>,
    pub events_tx: broadcast::Sender<HubEvent>,
}

fn contains_mention(content: &str, target: &str) -> bool {
    if target.is_empty() {
        return false;
    }
    let content_lower = content.to_ascii_lowercase();
    let needle = format!("@{}", target.to_ascii_lowercase());
    let mut start = 0;
    while let Some(rel_idx) = content_lower[start..].find(&needle) {
        let idx = start + rel_idx;
        let end = idx + needle.len();
        let prev_ok = if idx == 0 {
            true
        } else {
            content_lower[..idx]
                .chars()
                .next_back()
                .is_none_or(|c| !c.is_alphanumeric() && c != '_' && c != '-')
        };
        let next_ok = if end >= content_lower.len() {
            true
        } else {
            content_lower[end..]
                .chars()
                .next()
                .is_none_or(|c| !c.is_alphanumeric() && c != '_' && c != '-' && c != '.')
        };
        if prev_ok && next_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

impl HubState {
    pub fn new(workspace_root: PathBuf, hub_port: u16, config: PineburstConfig) -> Self {
        Self::new_with_registry_opts(workspace_root, hub_port, config, true)
    }

    pub(crate) fn new_with_registry_opts(
        workspace_root: PathBuf,
        hub_port: u16,
        config: PineburstConfig,
        load_global_registry: bool,
    ) -> Self {
        let (events_tx, _) = broadcast::channel(1024);
        let pool_enabled = config.worker_pool.enabled;
        let workers = DashMap::new();
        for w in &config.worker_pool.workers {
            let view = crate::worker_pool::build_worker_view(w, pool_enabled, None);
            workers.insert(w.id.clone(), view);
        }
        let widgets = DashMap::new();
        for preset in &config.presets {
            if preset.kind == BurstWidgetKind::Lever {
                let widget = crate::config::lever_widget_from_preset(preset);
                widgets.insert(widget.widget_id.clone(), widget);
            }
        }
        let qa_history = crate::ask::load_qa_history(&workspace_root);
        let reviews = crate::reviews::load(&workspace_root);
        let (persisted_board, persisted_board_seq, persisted_jobs) =
            load_and_reconcile_persisted(&workspace_root);
        let worker_jobs = DashMap::new();
        for job in persisted_jobs {
            worker_jobs.insert(job.job_id.clone(), job);
        }
        let mut project_registry = if load_global_registry {
            crate::config::load_project_registry()
        } else {
            ProjectRegistry::default()
        };
        if load_global_registry {
            if let Some(norm_root) = crate::worktree::normalize_project_root(&workspace_root) {
                let norm_str = norm_root.to_string_lossy().to_string();
                let now = Utc::now();
                if let Some(existing) = project_registry
                    .projects
                    .iter_mut()
                    .find(|p| p.root_path == norm_str)
                {
                    if !existing.hidden {
                        existing.last_active_at = now;
                        project_registry.active_project_id = Some(existing.id.clone());
                    }
                } else {
                    let name = norm_root
                        .file_name()
                        .and_then(|s| s.to_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or("project")
                        .to_string();
                    let entry = ProjectEntry {
                        id: Uuid::new_v4().to_string(),
                        name,
                        root_path: norm_str,
                        pinned: false,
                        hidden: false,
                        last_active_at: now,
                    };
                    project_registry.active_project_id = Some(entry.id.clone());
                    project_registry.projects.push(entry);
                }
                let _ = crate::config::save_project_registry(&project_registry);
            }
        }
        let taste_rules = crate::taste_compiler::load_all_rules(&workspace_root, &config);
        let mut cost_savings = CostSavingsReport::default();
        cost_savings.daily_speculative_budget_usd = config.speculative.daily_budget_usd.max(0.0);
        cost_savings.remaining_speculative_budget_usd = cost_savings.daily_speculative_budget_usd;
        Self {
            workspace_root: RwLock::new(workspace_root),
            hub_port: RwLock::new(hub_port),
            agents: DashMap::new(),
            pulses: DashMap::new(),
            notes: DashMap::new(),
            diffs: DashMap::new(),
            file_baselines: DashMap::new(),
            worktree_diffs: DashMap::new(),
            worktree_baselines: DashMap::new(),
            watched_worktrees: DashMap::new(),
            file_watcher: std::sync::Mutex::new(None),
            worktree_land_status: DashMap::new(),
            worktree_operations: std::sync::Mutex::new(()),
            widgets,
            streams: DashMap::new(),
            history: RwLock::new(Vec::new()),
            active_location: RwLock::new(None),
            active_branch: RwLock::new(None),
            board: RwLock::new(persisted_board),
            board_seq: AtomicU64::new(persisted_board_seq),
            board_read_cursors: DashMap::new(),
            board_auto_dedupe: DashMap::new(),
            trajectory: RwLock::new(Vec::new()),
            trajectory_seq: AtomicU64::new(0),
            workers,
            worker_jobs,
            worker_pool_enabled: RwLock::new(pool_enabled),
            qa_history: RwLock::new(qa_history),
            reviews: RwLock::new(reviews),
            catalog: RwLock::new(None),
            tidy_plans: DashMap::new(),
            leases: DashMap::new(),
            lease_claims: std::sync::Mutex::new(()),
            proactive_runtime: RwLock::new(ProactiveRuntimeState::default()),
            active_playbook: RwLock::new(None),
            project_registry: RwLock::new(project_registry),
            races: DashMap::new(),
            orchestration_runs: DashMap::new(),
            orchestration_cancelled: DashMap::new(),
            taste_rules: RwLock::new(taste_rules),
            speculative_inbox: DashMap::new(),
            cost_savings: RwLock::new(cost_savings),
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

    pub fn palette_index(agent_id: &str) -> usize {
        let mut hash: u64 = 5381;
        for byte in agent_id.as_bytes() {
            hash = hash.wrapping_mul(33).wrapping_add(u64::from(*byte));
        }
        (hash as usize) % AGENT_PALETTE.len()
    }

    pub fn color_for_agent(agent_id: &str) -> String {
        AGENT_PALETTE[Self::palette_index(agent_id)].to_string()
    }

    pub fn avatar_for_agent(agent_id: &str) -> String {
        AGENT_AVATARS[Self::palette_index(agent_id)].to_string()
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

    pub fn normalize_path_for_root(&self, root: &Path, raw_path: &str) -> String {
        let candidate = Path::new(raw_path);
        let resolved = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            root.join(candidate)
        };
        let clean = resolved
            .canonicalize()
            .unwrap_or_else(|_| resolved.clone());
        let clean_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        if let Ok(rel) = clean.strip_prefix(&clean_root) {
            rel.to_string_lossy().replace('\\', "/")
        } else {
            raw_path.replace('\\', "/")
        }
    }

    pub fn normalize_path(&self, raw_path: &str) -> String {
        let root = self.workspace_root();
        self.normalize_path_for_root(&root, raw_path)
    }

    pub fn resolve_path_for_agent(
        &self,
        agent_id: Option<&str>,
        worktree_override: Option<&str>,
        raw_path: &str,
    ) -> (PathBuf, String, Option<String>, Option<String>) {
        if let Some(wt) = worktree_override.map(str::trim).filter(|s| !s.is_empty()) {
            let wt_path = PathBuf::from(wt);
            let canonical_wt = wt_path.canonicalize().unwrap_or(wt_path);
            let info = crate::worktree::detect_worktree(&canonical_wt);
            let final_wt = info
                .worktree_path
                .unwrap_or_else(|| canonical_wt.to_string_lossy().to_string());
            let root = PathBuf::from(&final_wt);
            let norm = self.normalize_path_for_root(&root, raw_path);
            return (root, norm, Some(final_wt), info.branch_name);
        }

        if let Some(aid) = agent_id.map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(agent) = self.agents.get(aid) {
                if let Some(ref wt) = agent.worktree_path {
                    let root = PathBuf::from(wt);
                    let norm = self.normalize_path_for_root(&root, raw_path);
                    return (
                        root,
                        norm,
                        Some(wt.clone()),
                        agent.branch_name.clone(),
                    );
                }
                if let Some(ref cwd) = agent.cwd {
                    let info = crate::worktree::detect_worktree(Path::new(cwd));
                    if let Some(ref wt) = info.worktree_path {
                        let root = PathBuf::from(wt);
                        let norm = self.normalize_path_for_root(&root, raw_path);
                        return (root, norm, Some(wt.clone()), info.branch_name);
                    }
                }
            }
        }

        let root = self.workspace_root();
        let norm = self.normalize_path_for_root(&root, raw_path);
        (root, norm, None, None)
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
        let wt_from_cwd = cwd
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|c| crate::worktree::detect_worktree(Path::new(c)));

        if let Some(ref info) = wt_from_cwd {
            if let Some(ref wt) = info.worktree_path {
                crate::watcher::ensure_watching_worktree(self, Path::new(wt));
            }
        }

        let norm_root: PathBuf = if let Some(Some(wt)) =
            wt_from_cwd.as_ref().map(|i| i.worktree_path.as_ref())
        {
            PathBuf::from(wt)
        } else if let Some(existing) = self.agents.get(&id) {
            existing
                .worktree_path
                .as_deref()
                .map(PathBuf::from)
                .unwrap_or_else(|| self.workspace_root())
        } else {
            self.workspace_root()
        };

        let normalized_file = active_file.map(|f| self.normalize_path_for_root(&norm_root, &f));
        let session = {
            let mut entry = self.agents.entry(id.clone()).or_insert_with(|| AgentSession {
                id: id.clone(),
                name: name.clone().unwrap_or_else(|| id.clone()),
                color: Self::color_for_agent(&id),
                avatar: Self::avatar_for_agent(&id),
                cwd: cwd.clone(),
                client_name: client_name.clone(),
                status,
                last_seen: now,
                active_file: normalized_file.clone(),
                active_line,
                branch_name: wt_from_cwd.as_ref().and_then(|i| i.branch_name.clone()),
                worktree_path: wt_from_cwd.as_ref().and_then(|i| i.worktree_path.clone()),
                is_worktree: wt_from_cwd.as_ref().is_some_and(|i| i.is_worktree),
            });
            if entry.avatar.is_empty() {
                entry.avatar = Self::avatar_for_agent(&id);
            }
            if let Some(n) = name {
                if !n.trim().is_empty() {
                    entry.name = n;
                }
            }
            if cwd.is_some() {
                entry.cwd = cwd;
            }
            if let Some(info) = wt_from_cwd {
                entry.branch_name = info.branch_name;
                entry.worktree_path = info.worktree_path;
                entry.is_worktree = info.is_worktree;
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

    fn find_overlapping_symbol(&self, norm_path: &str, start_line: u32, end_line: u32) -> Option<String> {
        let guard = self.active_branch.read().expect("active_branch lock poisoned");
        let graph = guard.as_ref()?;
        graph
            .nodes
            .iter()
            .filter(|node| {
                let node_norm = node.path.replace('\\', "/");
                (node_norm == norm_path || self.normalize_path(&node_norm) == norm_path)
                    && node.start_line <= end_line
                    && node.end_line >= start_line
            })
            .min_by_key(|node| {
                (
                    node.end_line.saturating_sub(node.start_line),
                    u8::from(!node.is_root),
                )
            })
            .map(|node| node.label.clone())
    }

    #[allow(clippy::too_many_arguments)]
    fn record_trajectory(
        &self,
        agent: &AgentSession,
        kind: TrajectoryKind,
        path: &str,
        start_line: u32,
        end_line: u32,
        title: Option<String>,
        worktree_path: Option<String>,
        branch_name: Option<String>,
    ) -> TrajectoryEvent {
        let id = self.trajectory_seq.fetch_add(1, Ordering::Relaxed) + 1;
        let symbol_name = self.find_overlapping_symbol(path, start_line, end_line);
        let event = TrajectoryEvent {
            id,
            timestamp: Utc::now(),
            agent_id: agent.id.clone(),
            agent_name: agent.name.clone(),
            agent_color: agent.color.clone(),
            agent_avatar: agent.avatar.clone(),
            kind,
            path: path.to_string(),
            start_line,
            end_line,
            title,
            symbol_name,
            worktree_path,
            branch_name,
        };
        {
            let mut traj = self.trajectory.write().expect("trajectory lock poisoned");
            traj.push(event.clone());
            if traj.len() > MAX_TRAJECTORY_LEN {
                let excess = traj.len() - MAX_TRAJECTORY_LEN;
                traj.drain(0..excess);
            }
        }
        self.emit(HubEvent::TrajectoryRecorded(event.clone()));
        event
    }

    pub fn get_trajectory(&self, agent_id: Option<&str>) -> Vec<TrajectoryEvent> {
        let filter_agent = agent_id.map(str::trim).filter(|s| !s.is_empty());
        let traj = self.trajectory.read().expect("trajectory lock poisoned");
        match filter_agent {
            Some(aid) => traj.iter().filter(|e| e.agent_id == aid).cloned().collect(),
            None => traj.clone(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_agent_activity(
        &self,
        agent_id: &str,
        status: AgentStatus,
        kind: TrajectoryKind,
        raw_path: &str,
        start_line: u32,
        end_line: u32,
        title: Option<String>,
        worktree_override: Option<&str>,
    ) -> Option<TrajectoryEvent> {
        let trimmed_agent = agent_id.trim();
        let trimmed_path = raw_path.trim();
        if trimmed_agent.is_empty() || trimmed_path.is_empty() {
            return None;
        }
        let (_, norm_path, wt_path, branch_name) =
            self.resolve_path_for_agent(Some(trimmed_agent), worktree_override, trimmed_path);
        let start = start_line.max(1);
        let end = end_line.max(start);

        let agent = self.upsert_agent(
            trimmed_agent.to_string(),
            None,
            None,
            None,
            status,
            Some(norm_path.clone()),
            Some(start),
        );

        let now = Utc::now();
        let is_duplicate = {
            let traj = self.trajectory.read().expect("trajectory lock poisoned");
            traj.iter().rev().take(20).any(|ev| {
                ev.agent_id == agent.id
                    && ev.kind == kind
                    && ev.path == norm_path
                    && (now - ev.timestamp).num_seconds().abs() < 3
            })
        };
        if is_duplicate {
            return None;
        }

        Some(self.record_trajectory(
            &agent,
            kind,
            &norm_path,
            start,
            end,
            title,
            wt_path.or(agent.worktree_path.clone()),
            branch_name.or(agent.branch_name.clone()),
        ))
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
        let (root, norm_path, worktree_path, branch_name) =
            self.resolve_path_for_agent(Some(agent_id), None, &path);
        let agent = self.upsert_agent(
            agent_id.to_string(),
            None,
            None,
            None,
            AgentStatus::Reading,
            Some(norm_path.clone()),
            Some(start_line),
        );

        if let Some(ref wt) = worktree_path {
            crate::watcher::capture_worktree_baseline_if_missing(self, Path::new(wt), &norm_path);
            crate::watcher::handle_worktree_file_change(
                self,
                Path::new(wt),
                &root.join(&norm_path),
            );
        } else {
            crate::watcher::capture_baseline_if_missing(self, &norm_path);
        }

        let now = Utc::now();
        let clamped_end = end_line.max(start_line);
        let loc = CodeLocation {
            path: norm_path.clone(),
            start_line,
            end_line: clamped_end,
            title: title.clone(),
            note: note.clone(),
            agent_id: agent.id.clone(),
            agent_name: agent.name.clone(),
            agent_color: agent.color.clone(),
            agent_avatar: Some(agent.avatar.clone()),
            opened_at: now,
            worktree_path: worktree_path.clone(),
            branch_name: branch_name.clone(),
        };

        if let Some(note_text) = note {
            if !note_text.trim().is_empty() {
                let inline = InlineNote {
                    id: Uuid::new_v4().to_string(),
                    path: norm_path.clone(),
                    start_line,
                    end_line: clamped_end,
                    title: title.clone(),
                    note: note_text,
                    agent_id: agent.id.clone(),
                    agent_name: agent.name.clone(),
                    agent_color: agent.color.clone(),
                    agent_avatar: Some(agent.avatar.clone()),
                    created_at: now,
                    worktree_path: worktree_path.clone(),
                    branch_name: branch_name.clone(),
                };
                self.notes.entry(norm_path.clone()).or_default().push(inline);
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
        self.record_trajectory(
            &agent,
            TrajectoryKind::Open,
            &norm_path,
            start_line,
            clamped_end,
            title,
            worktree_path,
            branch_name,
        );
        loc
    }

    pub fn update_pulse(&self, req: PulseRequest) -> PulseCursor {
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
            Some(req.path.clone()),
            Some(req.start_line),
        );
        let (root, norm_path, worktree_path, branch_name) =
            self.resolve_path_for_agent(Some(&agent.id), None, &req.path);

        if let Some(ref wt) = worktree_path {
            crate::watcher::capture_worktree_baseline_if_missing(self, Path::new(wt), &norm_path);
            if req.action == PulseAction::Edit {
                crate::watcher::handle_worktree_file_change(
                    self,
                    Path::new(wt),
                    &root.join(&norm_path),
                );
            }
        } else {
            crate::watcher::capture_baseline_if_missing(self, &norm_path);
            if req.action == PulseAction::Edit {
                crate::watcher::handle_file_change(self, &root.join(&norm_path));
            }
        }

        let end_line = req.end_line.unwrap_or(req.start_line).max(req.start_line);
        let cursor = PulseCursor {
            agent_id: agent.id.clone(),
            agent_name: agent.name.clone(),
            agent_color: agent.color.clone(),
            agent_avatar: Some(agent.avatar.clone()),
            action: req.action,
            path: norm_path.clone(),
            start_line: req.start_line,
            end_line,
            updated_at: Utc::now(),
            worktree_path: worktree_path.clone(),
            branch_name: branch_name.clone(),
        };
        self.pulses.insert(agent.id.clone(), cursor.clone());
        self.emit(HubEvent::PulseUpdated(cursor.clone()));

        let traj_kind = match req.action {
            PulseAction::Read => TrajectoryKind::Read,
            PulseAction::Edit => TrajectoryKind::Edit,
        };
        self.record_trajectory(
            &agent,
            traj_kind,
            &norm_path,
            req.start_line,
            end_line,
            None,
            worktree_path,
            branch_name,
        );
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

    pub fn set_worktree_file_diffs(
        &self,
        worktree_path: String,
        path: String,
        diffs: Vec<LineDiff>,
    ) {
        let norm_path = self.normalize_path_for_root(Path::new(&worktree_path), &path);
        if diffs.is_empty() {
            if let Some(map) = self.worktree_diffs.get(&worktree_path) {
                map.remove(&norm_path);
            }
        } else {
            let map = self
                .worktree_diffs
                .entry(worktree_path.clone())
                .or_default();
            map.insert(norm_path.clone(), diffs.clone());
        }
        self.emit(HubEvent::WorktreeDiffUpdated {
            worktree_path,
            path: norm_path,
            diffs,
        });
    }

    pub fn post_board_message(
        &self,
        from_agent: &str,
        to_agent: Option<String>,
        content: String,
        related_path: Option<String>,
    ) -> BoardMessage {
        self.post_board_message_with_meta(from_agent, to_agent, content, related_path, None)
    }

    pub fn post_board_message_with_meta(
        &self,
        from_agent: &str,
        to_agent: Option<String>,
        content: String,
        related_path: Option<String>,
        metadata: Option<serde_json::Value>,
    ) -> BoardMessage {
        let sender_id = if from_agent.trim().is_empty() {
            "user"
        } else {
            from_agent.trim()
        };

        let (resolved_id, resolved_name, resolved_color, resolved_avatar) =
            if sender_id == "system" {
                (
                    "system".to_string(),
                    Some("System".to_string()),
                    Some("#FBBF24".to_string()),
                    None,
                )
            } else if sender_id.eq_ignore_ascii_case("user") {
                (
                    "user".to_string(),
                    Some("User".to_string()),
                    Some("#94A3B8".to_string()),
                    None,
                )
            } else if let Some(worker) = self
                .workers
                .get(sender_id)
                .filter(|_| !self.agents.contains_key(sender_id))
            {
                (
                    worker.id.clone(),
                    Some(worker.display_name.clone()),
                    Some(worker.color.clone()),
                    Some(worker.avatar.clone()),
                )
            } else {
                let existing_status = self
                    .agents
                    .get(sender_id)
                    .map(|a| a.status)
                    .unwrap_or(AgentStatus::Idle);
                let agent = self.upsert_agent(
                    sender_id.to_string(),
                    None,
                    None,
                    None,
                    existing_status,
                    None,
                    None,
                );
                (
                    agent.id,
                    Some(agent.name),
                    Some(agent.color),
                    Some(agent.avatar),
                )
            };

        let clean_to = to_agent
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let norm_related = related_path
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .map(|raw| {
                let (_, norm, _, _) =
                    self.resolve_path_for_agent(Some(&resolved_id), None, &raw);
                norm
            });

        let id = self.board_seq.fetch_add(1, Ordering::Relaxed) + 1;
        let msg = BoardMessage {
            id,
            timestamp: Utc::now(),
            from_agent: resolved_id,
            from_agent_name: resolved_name,
            from_agent_color: resolved_color,
            from_agent_avatar: resolved_avatar,
            to_agent: clean_to,
            content,
            related_path: norm_related,
            metadata,
        };
        {
            let mut board = self.board.write().expect("board lock poisoned");
            board.push(msg.clone());
            if board.len() > MAX_BOARD_MESSAGES {
                let drop_count = board.len() - MAX_BOARD_MESSAGES;
                board.drain(0..drop_count);
            }
        }
        self.save_board();
        self.emit(HubEvent::BoardPosted(msg.clone()));
        msg
    }

    pub fn update_board_message_by_id(
        &self,
        id: u64,
        content: String,
        metadata: serde_json::Value,
    ) -> bool {
        let updated = {
            let mut board = self.board.write().expect("board lock poisoned");
            let Some(message) = board.iter_mut().find(|message| message.id == id) else {
                return false;
            };
            message.content = content;
            message.metadata = Some(metadata);
            message.clone()
        };
        self.save_board();
        self.emit(HubEvent::BoardMessageUpdated(updated));
        true
    }

    pub fn save_board(&self) {
        let root = self.workspace_root();
        let board = self.board.read().expect("board lock poisoned");
        save_board_messages_to_root(&root, &board);
    }

    pub fn save_worker_jobs(&self) {
        let root = self.workspace_root();
        let jobs: Vec<WorkerJob> = self
            .worker_jobs
            .iter()
            .map(|e| e.value().clone())
            .collect();
        save_worker_jobs_to_root(&root, &jobs);
    }

    pub fn read_board_messages(
        &self,
        reader_agent_id: Option<&str>,
        since_id: Option<u64>,
        mention_only: bool,
    ) -> Vec<BoardMessage> {
        let min_id = since_id.unwrap_or(0);
        let reader = reader_agent_id.map(str::trim).filter(|s| !s.is_empty());
        let board = self.board.read().expect("board lock poisoned");
        board
            .iter()
            .filter(|msg| msg.id > min_id)
            .filter(|msg| {
                if !mention_only {
                    return true;
                }
                let Some(reader_id) = reader else {
                    return true;
                };
                let to_matches = msg.to_agent.as_deref().is_some_and(|t| {
                    t.eq_ignore_ascii_case(reader_id) || t.eq_ignore_ascii_case("all")
                });
                let content_matches = contains_mention(&msg.content, reader_id)
                    || contains_mention(&msg.content, "all");
                to_matches || content_matches
            })
            .cloned()
            .collect()
    }

    pub fn latest_board_id(&self) -> u64 {
        self.board
            .read()
            .expect("board lock poisoned")
            .last()
            .map(|m| m.id)
            .unwrap_or(0)
    }

    pub fn mark_board_read(&self, agent_id: &str, last_id: u64) {
        let key = agent_id.trim();
        if key.is_empty() {
            return;
        }
        self.board_read_cursors
            .entry(key.to_string())
            .and_modify(|cur| {
                if last_id > *cur {
                    *cur = last_id;
                }
            })
            .or_insert(last_id);
    }

    pub fn unread_board_mentions(&self, agent_id: &str, limit: usize) -> Vec<BoardMessage> {
        let key = agent_id.trim();
        if key.is_empty() || limit == 0 {
            return Vec::new();
        }
        let last_seen = self.board_read_cursors.get(key).map(|v| *v).unwrap_or(0);
        let board = self.board.read().expect("board lock poisoned");
        let mut matches: Vec<BoardMessage> = board
            .iter()
            .filter(|msg| msg.id > last_seen)
            .filter(|msg| !msg.from_agent.eq_ignore_ascii_case(key))
            .filter(|msg| msg.from_agent != "system")
            .filter(|msg| {
                let to_matches = msg.to_agent.as_deref().is_some_and(|t| {
                    t.eq_ignore_ascii_case(key) || t.eq_ignore_ascii_case("all")
                });
                let content_matches =
                    contains_mention(&msg.content, key) || contains_mention(&msg.content, "all");
                to_matches || content_matches
            })
            .cloned()
            .collect();
        if matches.len() > limit {
            let drop_count = matches.len() - limit;
            matches.drain(0..drop_count);
        }
        matches
    }

    pub fn should_auto_post_board(&self, dedupe_key: Option<&str>, cooldown_secs: i64) -> bool {
        let enabled = self
            .config
            .read()
            .expect("config lock poisoned")
            .board
            .auto_post_events;
        if !enabled {
            return false;
        }
        if let Some(key) = dedupe_key {
            if cooldown_secs > 0 {
                let now = Utc::now();
                let mut blocked = false;
                self.board_auto_dedupe
                    .entry(key.to_string())
                    .and_modify(|prev| {
                        if (now - *prev).num_seconds() < cooldown_secs {
                            blocked = true;
                        } else {
                            *prev = now;
                        }
                    })
                    .or_insert(now);
                if blocked {
                    return false;
                }
            }
        }
        true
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
            if run.status == StreamStatus::Cancelled && status != StreamStatus::Cancelled {
                return;
            }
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

    pub fn worker_pool_snapshot(&self) -> WorkerPoolSnapshot {
        let enabled = *self
            .worker_pool_enabled
            .read()
            .expect("worker_pool_enabled lock poisoned");
        let (order, default_verify_cmd) = {
            let cfg = self.config.read().expect("config lock poisoned");
            let order: HashMap<String, usize> = cfg
                .worker_pool
                .workers
                .iter()
                .enumerate()
                .map(|(i, w)| (w.id.clone(), i))
                .collect();
            (order, cfg.worker_pool.default_verify_cmd.clone())
        };
        let mut workers: Vec<WorkerView> = self
            .workers
            .iter()
            .map(|e| {
                let mut v = e.value().clone();
                if !enabled {
                    if v.status == WorkerStatus::Standby {
                        v.status = WorkerStatus::Disabled;
                    }
                }
                v
            })
            .collect();
        workers.sort_by(|a, b| {
            let ia = order.get(&a.id).copied().unwrap_or(usize::MAX);
            let ib = order.get(&b.id).copied().unwrap_or(usize::MAX);
            ia.cmp(&ib).then_with(|| a.id.cmp(&b.id))
        });

        let mut jobs: Vec<WorkerJob> = self.worker_jobs.iter().map(|e| e.value().clone()).collect();
        jobs.sort_by(|a, b| b.started_at.cmp(&a.started_at));

        WorkerPoolSnapshot {
            enabled,
            default_verify_cmd,
            workers,
            jobs,
        }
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
        let worktree_diffs: HashMap<String, HashMap<String, Vec<LineDiff>>> = self
            .worktree_diffs
            .iter()
            .map(|wt_entry| {
                let inner: HashMap<String, Vec<LineDiff>> = wt_entry
                    .value()
                    .iter()
                    .map(|f| (f.key().clone(), f.value().clone()))
                    .collect();
                (wt_entry.key().clone(), inner)
            })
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

        let board = self.board.read().expect("board lock poisoned").clone();
        let trajectory = self
            .trajectory
            .read()
            .expect("trajectory lock poisoned")
            .clone();

        let config = self.config.read().expect("config lock poisoned").clone();
        let worker_pool = self.worker_pool_snapshot();
        let qa_history = self
            .qa_history
            .read()
            .expect("qa_history lock poisoned")
            .clone();
        let now = Utc::now();
        let mut leases: Vec<ResourceLease> = self
            .leases
            .iter()
            .map(|e| e.value().clone())
            .filter(|l| l.expires_at > now)
            .collect();
        leases.sort_by(|a, b| b.acquired_at.cmp(&a.acquired_at));
        let proactive_status = Some(self.proactive_status());
        let active_playbook = self
            .active_playbook
            .read()
            .expect("active_playbook lock poisoned")
            .clone();
        let project_registry = self.project_registry_snapshot();
        let races = self.list_races();
        let orchestration_runs = crate::orchestration::list_runs(self);
        let taste_rules = self.list_taste_rules();
        let speculative_inbox = self.list_speculative_inbox();
        let cost_savings = self.cost_savings_report();

        HubStateSnapshot {
            workspace_root: self.workspace_root().to_string_lossy().to_string(),
            hub_port: self.hub_port(),
            agents,
            history,
            active_location,
            pulses,
            notes,
            diffs,
            worktree_diffs,
            active_branch,
            widgets,
            streams,
            board,
            reviews: self
                .reviews
                .read()
                .unwrap()
                .as_ref()
                .cloned()
                .unwrap_or_default(),
            trajectory,
            worker_pool,
            qa_history,
            leases,
            proactive_status,
            active_playbook,
            project_registry,
            races,
            orchestration_runs,
            taste_rules,
            speculative_inbox,
            cost_savings,
            config,
        }
    }

    pub fn upsert_race(&self, race: RaceSession) {
        self.races.insert(race.race_id.clone(), race.clone());
        self.emit(HubEvent::RaceUpdated(race));
    }

    pub fn list_races(&self) -> Vec<RaceSession> {
        let mut races: Vec<RaceSession> = self.races.iter().map(|e| e.value().clone()).collect();
        races.sort_by(|a, b| b.started_at.cmp(&a.started_at));
        races.truncate(50);
        races
    }

    pub fn get_race(&self, race_id: &str) -> Option<RaceSession> {
        self.races.get(race_id).map(|e| e.value().clone())
    }

    pub fn list_taste_rules(&self) -> Vec<TasteRule> {
        self.taste_rules
            .read()
            .expect("taste_rules lock poisoned")
            .clone()
    }

    pub fn set_taste_rules(&self, rules: Vec<TasteRule>) {
        *self.taste_rules.write().expect("taste_rules lock poisoned") = rules.clone();
        self.emit(HubEvent::TasteRulesUpdated(rules));
    }

    pub fn upsert_speculative_item(&self, item: SpeculativeItem) {
        self.speculative_inbox.insert(item.id.clone(), item);
        self.emit(HubEvent::SpeculativeInboxUpdated(
            self.list_speculative_inbox(),
        ));
    }

    pub fn remove_speculative_item(&self, id: &str) -> Option<SpeculativeItem> {
        let removed = self.speculative_inbox.remove(id).map(|(_, v)| v);
        if removed.is_some() {
            self.emit(HubEvent::SpeculativeInboxUpdated(
                self.list_speculative_inbox(),
            ));
        }
        removed
    }

    pub fn list_speculative_inbox(&self) -> Vec<SpeculativeItem> {
        let mut items: Vec<SpeculativeItem> = self
            .speculative_inbox
            .iter()
            .map(|e| e.value().clone())
            .collect();
        items.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        items.truncate(50);
        items
    }

    pub fn cost_savings_report(&self) -> CostSavingsReport {
        let cap = self
            .config
            .read()
            .expect("config lock poisoned")
            .speculative
            .daily_budget_usd
            .max(0.0);
        let mut report = self
            .cost_savings
            .read()
            .expect("cost_savings lock poisoned")
            .clone();
        report.daily_speculative_budget_usd = cap;
        report.remaining_speculative_budget_usd =
            (cap - report.daily_speculative_spent_usd).max(0.0);
        report
    }

    pub fn record_cost_routing_saving(
        &self,
        downgraded_retry: bool,
        saved_usd: f64,
        saved_hours: f64,
    ) -> CostSavingsReport {
        let cap = self
            .config
            .read()
            .expect("config lock poisoned")
            .speculative
            .daily_budget_usd
            .max(0.0);
        let report = {
            let mut cs = self
                .cost_savings
                .write()
                .expect("cost_savings lock poisoned");
            cs.total_routed_tasks = cs.total_routed_tasks.saturating_add(1);
            if downgraded_retry {
                cs.fast_downgraded_retries = cs.fast_downgraded_retries.saturating_add(1);
            }
            cs.estimated_saved_usd += saved_usd.max(0.0);
            cs.estimated_saved_hours += saved_hours.max(0.0);
            cs.daily_speculative_budget_usd = cap;
            cs.remaining_speculative_budget_usd =
                (cap - cs.daily_speculative_spent_usd).max(0.0);
            cs.updated_at = Utc::now();
            cs.clone()
        };
        self.emit(HubEvent::CostSavingsUpdated(report.clone()));
        report
    }

    pub fn record_speculative_spend(&self, spent_usd: f64) -> CostSavingsReport {
        let cap = self
            .config
            .read()
            .expect("config lock poisoned")
            .speculative
            .daily_budget_usd
            .max(0.0);
        let report = {
            let mut cs = self
                .cost_savings
                .write()
                .expect("cost_savings lock poisoned");
            cs.daily_speculative_spent_usd += spent_usd.max(0.0);
            cs.daily_speculative_budget_usd = cap;
            cs.remaining_speculative_budget_usd =
                (cap - cs.daily_speculative_spent_usd).max(0.0);
            cs.updated_at = Utc::now();
            cs.clone()
        };
        self.emit(HubEvent::CostSavingsUpdated(report.clone()));
        report
    }

    pub fn proactive_status(&self) -> ProactiveStatus {
        let cfg = self.config.read().expect("config lock poisoned").proactive.clone();
        let runtime = self
            .proactive_runtime
            .read()
            .expect("proactive_runtime lock poisoned");
        let cutoff = Utc::now() - ChronoDuration::hours(1);
        let hourly_count = runtime
            .prompt_timestamps
            .iter()
            .filter(|ts| **ts >= cutoff)
            .count() as u32;
        ProactiveStatus {
            enabled: cfg.enabled,
            snoozed_until: runtime.snoozed_until,
            muted_triggers: runtime.muted_triggers.clone(),
            hourly_count,
            max_per_hour: cfg.max_per_hour,
            recent_prompts: runtime.recent_prompts.clone(),
        }
    }

    pub fn switch_workspace(&self, new_root: PathBuf, new_config: PineburstConfig) {
        let _operations = self.worktree_operations.lock().unwrap();
        let canon_new = new_root.canonicalize().unwrap_or_else(|_| new_root.clone());
        *self
            .workspace_root
            .write()
            .expect("workspace_root lock poisoned") = canon_new.clone();

        self.diffs.clear();
        self.file_baselines.clear();
        self.worktree_diffs.clear();
        self.worktree_baselines.clear();
        self.pulses.clear();
        self.notes.clear();
        self.history.write().expect("history lock poisoned").clear();
        self.trajectory
            .write()
            .expect("trajectory lock poisoned")
            .clear();
        self.trajectory_seq.store(0, Ordering::Relaxed);
        *self
            .active_location
            .write()
            .expect("active_location lock poisoned") = None;
        *self
            .active_branch
            .write()
            .expect("active_branch lock poisoned") = None;
        *self.catalog.write().expect("catalog lock poisoned") = None;
        self.tidy_plans.clear();
        self.leases.clear();
        self.races.clear();
        self.speculative_inbox.clear();
        *self
            .active_playbook
            .write()
            .expect("active_playbook lock poisoned") = None;

        *self.reviews.write().unwrap() = crate::reviews::load(&canon_new);
        *self
            .taste_rules
            .write()
            .expect("taste_rules lock poisoned") =
            crate::taste_compiler::load_all_rules(&canon_new, &new_config);
        let reloaded_qa = crate::ask::load_qa_history(&canon_new);
        *self.qa_history.write().expect("qa_history lock poisoned") = reloaded_qa;
        self.worktree_land_status.clear();
        self.worker_jobs.clear();
        self.board_read_cursors.clear();
        self.board_auto_dedupe.clear();
        let (reloaded_board, reloaded_board_seq, reloaded_jobs) =
            load_and_reconcile_persisted(&canon_new);
        *self.board.write().expect("board lock poisoned") = reloaded_board;
        self.board_seq.store(reloaded_board_seq, Ordering::Relaxed);
        for job in reloaded_jobs {
            self.worker_jobs.insert(job.job_id.clone(), job);
        }

        self.set_config(new_config.clone());
        crate::config::sync_lever_widgets_from_config(self, &new_config);
        crate::worker_pool::sync_workers_from_config(self);

        let norm_new_str = crate::worktree::normalize_project_root(&canon_new)
            .unwrap_or_else(|| canon_new.clone())
            .to_string_lossy()
            .to_string();
        let mut reg_updated = false;
        {
            let mut reg = self
                .project_registry
                .write()
                .expect("project_registry lock poisoned");
            if let Some(proj) = reg
                .projects
                .iter_mut()
                .find(|p| !p.hidden && p.root_path == norm_new_str)
            {
                proj.last_active_at = Utc::now();
                reg.active_project_id = Some(proj.id.clone());
                let _ = crate::config::save_project_registry(&reg);
                reg_updated = true;
            }
        }
        if reg_updated {
            self.emit(HubEvent::ProjectRegistryUpdated(
                self.project_registry_snapshot(),
            ));
        }

        self.emit(HubEvent::WorkspaceChanged {
            workspace_root: canon_new.to_string_lossy().to_string(),
        });
    }

    pub fn register_project_from_path(&self, raw_path: &Path) -> Option<(ProjectEntry, bool)> {
        let allow_tmp = std::env::var("PINEBURST_ALLOW_TMP_PROJECTS")
            .ok()
            .is_some_and(|v| v.trim() == "1");
        self.register_project_from_path_with_opts(raw_path, allow_tmp, true)
    }

    pub fn register_project_from_path_with_opts(
        &self,
        raw_path: &Path,
        allow_tmp: bool,
        persist: bool,
    ) -> Option<(ProjectEntry, bool)> {
        let norm_root = crate::worktree::normalize_project_root_with_opts(raw_path, allow_tmp)?;
        if crate::config::is_unsafe_workspace_root(&norm_root) {
            return None;
        }
        let norm_str = norm_root.to_string_lossy().to_string();

        let current_root = self.workspace_root();
        let current_canon = current_root.canonicalize().unwrap_or(current_root);
        let root_differs = current_canon != norm_root;
        let zero_non_idle_agents = !self.agents.iter().any(|a| a.status != AgentStatus::Idle);
        let has_active_jobs = self.worker_jobs.iter().any(|job| {
            matches!(
                job.status,
                crate::models::WorkerJobStatus::Running | crate::models::WorkerJobStatus::Verifying
            )
        });
        let should_auto_focus = root_differs && zero_non_idle_agents && !has_active_jobs;

        let now = Utc::now();
        let entry = {
            let mut reg = self
                .project_registry
                .write()
                .expect("project_registry lock poisoned");
            if let Some(existing) = reg.projects.iter_mut().find(|p| p.root_path == norm_str) {
                if existing.hidden {
                    return None;
                }
                existing.last_active_at = now;
                if existing.name.trim().is_empty() {
                    existing.name = norm_root
                        .file_name()
                        .and_then(|s| s.to_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or("project")
                        .to_string();
                }
                let cloned = existing.clone();
                if !root_differs {
                    reg.active_project_id = Some(cloned.id.clone());
                }
                cloned
            } else {
                let name = norm_root
                    .file_name()
                    .and_then(|s| s.to_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or("project")
                    .to_string();
                let created = ProjectEntry {
                    id: Uuid::new_v4().to_string(),
                    name,
                    root_path: norm_str,
                    pinned: false,
                    hidden: false,
                    last_active_at: now,
                };
                if !root_differs {
                    reg.active_project_id = Some(created.id.clone());
                }
                reg.projects.push(created.clone());
                created
            }
        };

        if persist {
            let reg = self
                .project_registry
                .read()
                .expect("project_registry lock poisoned");
            let _ = crate::config::save_project_registry(&reg);
        }
        self.emit(HubEvent::ProjectRegistryUpdated(
            self.project_registry_snapshot(),
        ));
        Some((entry, should_auto_focus))
    }

    pub fn project_registry_snapshot(&self) -> ProjectRegistrySnapshot {
        let reg = self
            .project_registry
            .read()
            .expect("project_registry lock poisoned")
            .clone();
        let current_root = self.workspace_root();
        let current_canon = current_root.canonicalize().unwrap_or(current_root);
        let current_str = current_canon.to_string_lossy().to_string();

        let visible: Vec<&ProjectEntry> = reg.projects.iter().filter(|p| !p.hidden).collect();

        // Map each agent to its matching project ID (longest matching root path wins).
        let mut agents_by_project: HashMap<String, Vec<ProjectAgentBadge>> = HashMap::new();
        for entry in self.agents.iter() {
            let agent = entry.value();
            let cand_path = agent
                .worktree_path
                .as_deref()
                .or(agent.cwd.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty());

            let matched_project_id = if let Some(raw_p) = cand_path {
                let raw_path = Path::new(raw_p);
                let canon_p = raw_path.canonicalize().unwrap_or_else(|_| raw_path.to_path_buf());
                let prefix_match = visible
                    .iter()
                    .filter(|proj| canon_p.starts_with(Path::new(&proj.root_path)))
                    .max_by_key(|proj| proj.root_path.len())
                    .map(|proj| proj.id.clone());

                prefix_match.or_else(|| {
                    crate::worktree::normalize_project_root(raw_path).and_then(|norm| {
                        let norm_s = norm.to_string_lossy().to_string();
                        visible
                            .iter()
                            .find(|proj| proj.root_path == norm_s)
                            .map(|proj| proj.id.clone())
                    })
                })
            } else {
                visible
                    .iter()
                    .find(|proj| {
                        reg.active_project_id.as_deref() == Some(proj.id.as_str())
                            || proj.root_path == current_str
                    })
                    .map(|proj| proj.id.clone())
            };

            if let Some(pid) = matched_project_id {
                agents_by_project
                    .entry(pid)
                    .or_default()
                    .push(ProjectAgentBadge {
                        id: agent.id.clone(),
                        name: agent.name.clone(),
                        avatar: agent.avatar.clone(),
                        color: agent.color.clone(),
                        status: agent.status,
                    });
            }
        }

        let mut views: Vec<ProjectView> = visible
            .into_iter()
            .map(|p| {
                let is_active = reg.active_project_id.as_deref() == Some(p.id.as_str())
                    || p.root_path == current_str;
                let mut active_agents = agents_by_project.remove(&p.id).unwrap_or_default();
                active_agents.sort_by(|a, b| {
                    let a_active = a.status != AgentStatus::Idle;
                    let b_active = b.status != AgentStatus::Idle;
                    b_active.cmp(&a_active).then_with(|| a.name.cmp(&b.name))
                });
                ProjectView {
                    id: p.id.clone(),
                    name: p.name.clone(),
                    root_path: p.root_path.clone(),
                    pinned: p.pinned,
                    hidden: p.hidden,
                    last_active_at: p.last_active_at,
                    is_active,
                    active_agents,
                }
            })
            .collect();

        views.sort_by(|a, b| {
            let a_busy = a
                .active_agents
                .iter()
                .filter(|ag| ag.status != AgentStatus::Idle)
                .count();
            let b_busy = b
                .active_agents
                .iter()
                .filter(|ag| ag.status != AgentStatus::Idle)
                .count();
            b_busy
                .cmp(&a_busy)
                .then_with(|| b.active_agents.len().cmp(&a.active_agents.len()))
                .then_with(|| b.pinned.cmp(&a.pinned))
                .then_with(|| b.last_active_at.cmp(&a.last_active_at))
        });

        ProjectRegistrySnapshot {
            active_project_id: reg.active_project_id,
            projects: views,
        }
    }

    pub fn pin_project(&self, id: &str, pinned: bool) -> Result<ProjectRegistrySnapshot, String> {
        self.pin_project_with_persist(id, pinned, true)
    }

    pub fn pin_project_with_persist(
        &self,
        id: &str,
        pinned: bool,
        persist: bool,
    ) -> Result<ProjectRegistrySnapshot, String> {
        {
            let mut reg = self
                .project_registry
                .write()
                .expect("project_registry lock poisoned");
            let target = reg
                .projects
                .iter_mut()
                .find(|p| p.id == id)
                .ok_or_else(|| format!("project not found: {id}"))?;
            target.pinned = pinned;
            if persist {
                crate::config::save_project_registry(&reg)?;
            }
        }
        let snap = self.project_registry_snapshot();
        self.emit(HubEvent::ProjectRegistryUpdated(snap.clone()));
        Ok(snap)
    }

    pub fn hide_project(&self, id: &str, hidden: bool) -> Result<ProjectRegistrySnapshot, String> {
        self.hide_project_with_persist(id, hidden, true)
    }

    pub fn hide_project_with_persist(
        &self,
        id: &str,
        hidden: bool,
        persist: bool,
    ) -> Result<ProjectRegistrySnapshot, String> {
        {
            let mut reg = self
                .project_registry
                .write()
                .expect("project_registry lock poisoned");
            let target = reg
                .projects
                .iter_mut()
                .find(|p| p.id == id)
                .ok_or_else(|| format!("project not found: {id}"))?;
            target.hidden = hidden;
            if hidden && reg.active_project_id.as_deref() == Some(id) {
                reg.active_project_id = None;
            }
            if persist {
                crate::config::save_project_registry(&reg)?;
            }
        }
        let snap = self.project_registry_snapshot();
        self.emit(HubEvent::ProjectRegistryUpdated(snap.clone()));
        Ok(snap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{BranchEdge, BranchNode};

    #[test]
    fn pastel_fruit_palette_and_avatar_consistency() {
        let idx = HubState::palette_index("claude-code");
        assert!(idx < AGENT_PALETTE.len());
        assert_eq!(HubState::color_for_agent("claude-code"), AGENT_PALETTE[idx]);
        assert_eq!(HubState::avatar_for_agent("claude-code"), AGENT_AVATARS[idx]);

        let state = HubState::new(PathBuf::from("/tmp"), 0, PineburstConfig::default());
        let loc = state.record_open(
            "claude-code",
            "src/lib.rs".to_string(),
            1,
            3,
            Some("Test".to_string()),
            Some("Note".to_string()),
            true,
        );
        assert_eq!(loc.agent_color, AGENT_PALETTE[idx]);
        assert_eq!(loc.agent_avatar.as_deref(), Some(AGENT_AVATARS[idx]));

        let agent = state.agents.get("claude-code").unwrap();
        assert_eq!(agent.color, AGENT_PALETTE[idx]);
        assert_eq!(agent.avatar, AGENT_AVATARS[idx]);

        let notes = state.notes.get("src/lib.rs").unwrap();
        assert_eq!(notes[0].agent_avatar.as_deref(), Some(AGENT_AVATARS[idx]));
    }

    #[test]
    fn board_posting_and_mention_filtering() {
        let base = std::env::temp_dir().join(format!("pineburst-board-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&base).unwrap();
        let state = HubState::new_with_registry_opts(
            base.clone(),
            0,
            PineburstConfig::default(),
            false,
        );
        state.upsert_agent(
            "claude".to_string(),
            Some("Claude".to_string()),
            Some("/tmp".to_string()),
            None,
            AgentStatus::Editing,
            None,
            None,
        );

        let m1 = state.post_board_message(
            "claude",
            None,
            "ping @claude-code please check".to_string(),
            Some("src/a.rs".to_string()),
        );
        assert_eq!(m1.id, 1);
        assert_eq!(m1.from_agent, "claude");
        // Posting preserved claude's existing Editing status and cwd
        assert_eq!(state.agents.get("claude").unwrap().status, AgentStatus::Editing);
        assert_eq!(state.agents.get("claude").unwrap().cwd.as_deref(), Some("/tmp"));

        let m2 = state.post_board_message(
            "codex",
            Some("claude".to_string()),
            "direct reply".to_string(),
            None,
        );
        assert_eq!(m2.id, 2);
        assert!(state.agents.contains_key("codex"));

        let m3 = state.post_board_message(
            "gemini",
            None,
            "Hey @ALL, sync up!".to_string(),
            None,
        );
        assert_eq!(m3.id, 3);

        // @claude-code must NOT match @claude boundary
        let for_claude = state.read_board_messages(Some("claude"), None, true);
        let ids: Vec<u64> = for_claude.iter().map(|m| m.id).collect();
        assert_eq!(ids, vec![2, 3]);

        let for_claude_code_since_1 = state.read_board_messages(Some("claude-code"), Some(1), true);
        assert_eq!(
            for_claude_code_since_1.iter().map(|m| m.id).collect::<Vec<_>>(),
            vec![3]
        );

        let for_claude_code_all = state.read_board_messages(Some("claude-code"), None, true);
        assert_eq!(
            for_claude_code_all.iter().map(|m| m.id).collect::<Vec<_>>(),
            vec![1, 3]
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn trajectory_records_open_read_edit_and_symbol_enrichment() {
        let state = HubState::new(PathBuf::from("/tmp"), 0, PineburstConfig::default());
        state.set_branch(BranchGraph {
            root_symbol: "handle_pulse".to_string(),
            path: "src/hub.rs".to_string(),
            depth: 1,
            source: "tree_sitter".to_string(),
            nodes: vec![BranchNode {
                id: "n1".to_string(),
                label: "handle_pulse".to_string(),
                kind: "function".to_string(),
                path: "src/hub.rs".to_string(),
                start_line: 100,
                end_line: 120,
                is_root: true,
                node_type: None,
                arch_status: None,
            }],
            edges: Vec::<BranchEdge>::new(),
        });

        state.record_open(
            "claude-code",
            "src/hub.rs".to_string(),
            105,
            110,
            Some("Pulse handler".to_string()),
            None,
            true,
        );
        state.update_pulse(PulseRequest {
            agent_id: "codex".to_string(),
            agent_name: Some("Codex".to_string()),
            cwd: None,
            action: PulseAction::Edit,
            path: "src/hub.rs".to_string(),
            start_line: 112,
            end_line: Some(115),
        });

        let all = state.get_trajectory(None);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].kind, TrajectoryKind::Open);
        assert_eq!(all[0].symbol_name.as_deref(), Some("handle_pulse"));
        assert_eq!(all[1].kind, TrajectoryKind::Edit);
        assert_eq!(all[1].symbol_name.as_deref(), Some("handle_pulse"));

        let codex_only = state.get_trajectory(Some("codex"));
        assert_eq!(codex_only.len(), 1);
        assert_eq!(codex_only[0].agent_id, "codex");
    }

    #[test]
    fn switch_workspace_reloads_qa_config_workers_and_clears_transient_state() {
        let base = std::env::temp_dir().join(format!("pineburst-switch-ws-{}", Uuid::new_v4()));
        let ws1 = base.join("ws1");
        let ws2 = base.join("ws2");
        std::fs::create_dir_all(&ws1).unwrap();
        std::fs::create_dir_all(&ws2).unwrap();

        crate::ask::save_qa_history(
            &ws2,
            &[QaEntry {
                id: "qa-ws2".to_string(),
                created_at: Utc::now(),
                project_path: ws2.to_string_lossy().to_string(),
                question: "WS2 question?".to_string(),
                answer: "WS2 answer.".to_string(),
                responder: "w2".to_string(),
                responder_name: None,
                responder_avatar: None,
                responder_color: None,
                context: None,
                pinned: true,
                status: crate::models::QaStatus::Done,
                error: None,
            }],
        )
        .unwrap();

        let state = HubState::new(ws1.clone(), 0, PineburstConfig::default());
        state.set_file_diffs(
            "src/old.rs".to_string(),
            vec![LineDiff {
                line: 1,
                kind: crate::models::LineDiffKind::Added,
                old_text: None,
            }],
        );
        state.record_open("claude", "src/old.rs".to_string(), 1, 2, None, None, true);

        let mut cfg2 = PineburstConfig::default();
        cfg2.worker_pool.workers.push(crate::models::WorkerConfig {
            id: "w2".to_string(),
            display_name: "Worker 2".to_string(),
            role: "Reviewer".to_string(),
            fruit_icon: None,
            enabled: true,
            auto_worktree: false,
            fallback_worker_id: None,
            tier: crate::models::WorkerTier::Fast,
            model_family: None,
            verify_cmd: None,
            max_verify_retries: 0,
            max_diff_lines: None,
            runner: crate::models::WorkerRunnerConfig::Cli {
                command: "echo".to_string(),
                args: vec!["ok".to_string()],
                cwd: None,
            },
        });

        let mut rx = state.subscribe();
        state.switch_workspace(ws2.clone(), cfg2);

        assert_eq!(state.workspace_root(), ws2.canonicalize().unwrap());
        assert!(state.diffs.is_empty());
        assert!(state.history.read().unwrap().is_empty());
        assert!(state.active_location.read().unwrap().is_none());
        assert_eq!(state.qa_history.read().unwrap().len(), 1);
        assert_eq!(state.qa_history.read().unwrap()[0].id, "qa-ws2");
        assert!(state.workers.contains_key("w2"));

        let mut saw_ws_changed = false;
        let mut saw_cfg = false;
        let mut saw_pool = false;
        while let Ok(ev) = rx.try_recv() {
            match ev {
                HubEvent::WorkspaceChanged { .. } => saw_ws_changed = true,
                HubEvent::ConfigUpdated(_) => saw_cfg = true,
                HubEvent::WorkerPoolUpdated(_) => saw_pool = true,
                _ => {}
            }
        }
        assert!(saw_ws_changed && saw_cfg && saw_pool);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn project_registry_auto_register_pin_hide_and_sorting() {
        let base = std::env::temp_dir().join(format!("pineburst-projreg-state-{}", Uuid::new_v4()));
        let p_a = base.join("proj_a");
        let p_b = base.join("proj_b");
        let p_c = base.join("proj_c");
        std::fs::create_dir_all(&p_a).unwrap();
        std::fs::create_dir_all(&p_b).unwrap();
        std::fs::create_dir_all(&p_c).unwrap();

        let state = HubState::new_with_registry_opts(
            p_a.clone(),
            0,
            PineburstConfig::default(),
            false,
        );
        // With 0 non-idle agents, registering p_b should suggest auto-focus
        let (entry_a, focus_a) = state
            .register_project_from_path_with_opts(&p_a, true, false)
            .unwrap();
        assert!(!focus_a);
        let (entry_b, focus_b) = state
            .register_project_from_path_with_opts(&p_b, true, false)
            .unwrap();
        assert!(focus_b);

        // Add an active Editing agent in p_c -> registering p_c should NOT auto-focus while active agent exists
        state.upsert_agent(
            "claude".to_string(),
            Some("Claude".to_string()),
            Some(p_c.to_string_lossy().to_string()),
            None,
            AgentStatus::Editing,
            None,
            None,
        );
        let (entry_c, focus_c) = state
            .register_project_from_path_with_opts(&p_c, true, false)
            .unwrap();
        assert!(!focus_c);

        // Pin proj_a, hide proj_b
        state.pin_project_with_persist(&entry_a.id, true, false).unwrap();
        state.hide_project_with_persist(&entry_b.id, true, false).unwrap();

        // Hidden project cannot be re-registered
        assert!(state
            .register_project_from_path_with_opts(&p_b, true, false)
            .is_none());

        // Snapshot excludes hidden (p_b) and sorts Active agent (p_c) > Pinned (p_a)
        let snap = state.project_registry_snapshot();
        let ids: Vec<&str> = snap.projects.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, vec![entry_c.id.as_str(), entry_a.id.as_str()]);
        assert_eq!(snap.projects[0].active_agents.len(), 1);
        assert!(snap.projects[1].pinned);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn board_and_worker_jobs_persist_and_reconcile_on_restart() {
        let base = std::env::temp_dir().join(format!("pineburst-persist-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&base).unwrap();

        {
            let state = HubState::new_with_registry_opts(
                base.clone(),
                0,
                PineburstConfig::default(),
                false,
            );
            state.post_board_message_with_meta(
                "worker-1",
                None,
                "Running job".to_string(),
                None,
                Some(serde_json::json!({
                    "kind": "worker_evidence",
                    "job_id": "job-1",
                    "status": "running"
                })),
            );
            state.worker_jobs.insert(
                "job-1".to_string(),
                WorkerJob {
                    job_id: "job-1".to_string(),
                    worker_id: "worker-1".to_string(),
                    requested_by: None,
                    delegated_from: None,
                    task: "Do work".to_string(),
                    related_path: None,
                    status: WorkerJobStatus::Running,
                    started_at: Utc::now(),
                    finished_at: None,
                    stream_run_id: None,
                    verify_stream_id: None,
                    board_message_id: Some(1),
                    worktree_path: None,
                    branch_name: None,
                    land_status: None,
                    verify_cmd: None,
                    acceptance_criteria: None,
                    verify_attempts: 0,
                    verified: false,
                    verify_output: None,
                    diff_stat: None,
                    battle_tested: false,
                    adversarial_result: None,
                    decision_summary: None,
                    estimated_cost_usd: None,
                    routed_tier: None,
                    race_id: None,
                    summary: None,
                    error: None,
                    changed_files: Vec::new(),
                },
            );
            state.save_worker_jobs();
        }

        let reloaded = HubState::new_with_registry_opts(
            base.clone(),
            0,
            PineburstConfig::default(),
            false,
        );
        let board = reloaded.board.read().unwrap();
        assert_eq!(board.len(), 1);
        assert_eq!(board[0].id, 1);
        assert_eq!(
            board[0].metadata.as_ref().unwrap()["status"],
            serde_json::json!("failed")
        );
        drop(board);

        let next_msg = reloaded.post_board_message("user", None, "hello".to_string(), None);
        assert_eq!(next_msg.id, 2);

        let job = reloaded.worker_jobs.get("job-1").expect("job restored");
        assert_eq!(job.status, WorkerJobStatus::Failed);
        assert_eq!(job.error.as_deref(), Some("Interrupted by Hub restart"));
        assert!(job.finished_at.is_some());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn switch_workspace_isolates_board_and_worker_jobs() {
        let base = std::env::temp_dir().join(format!("pineburst-ws-iso-{}", Uuid::new_v4()));
        let ws_a = base.join("ws_a");
        let ws_b = base.join("ws_b");
        std::fs::create_dir_all(&ws_a).unwrap();
        std::fs::create_dir_all(&ws_b).unwrap();

        let state = HubState::new_with_registry_opts(
            ws_a.clone(),
            0,
            PineburstConfig::default(),
            false,
        );
        state.post_board_message("user", None, "msg in A".to_string(), None);
        state.worker_jobs.insert(
            "job-a".to_string(),
            WorkerJob {
                job_id: "job-a".to_string(),
                worker_id: "w".to_string(),
                requested_by: None,
                delegated_from: None,
                task: "Task A".to_string(),
                related_path: None,
                status: WorkerJobStatus::Done,
                started_at: Utc::now(),
                finished_at: Some(Utc::now()),
                stream_run_id: None,
                verify_stream_id: None,
                board_message_id: Some(1),
                worktree_path: None,
                branch_name: None,
                land_status: None,
                verify_cmd: None,
                acceptance_criteria: None,
                verify_attempts: 0,
                verified: false,
                verify_output: None,
                diff_stat: None,
                battle_tested: false,
                adversarial_result: None,
                decision_summary: None,
                estimated_cost_usd: None,
                routed_tier: None,
                race_id: None,
                summary: None,
                error: None,
                changed_files: Vec::new(),
            },
        );
        state.save_worker_jobs();

        state.switch_workspace(ws_b.clone(), PineburstConfig::default());
        assert!(state.board.read().unwrap().is_empty());
        assert!(state.worker_jobs.is_empty());
        let msg_b = state.post_board_message("user", None, "msg in B".to_string(), None);
        assert_eq!(msg_b.id, 1);

        state.switch_workspace(ws_a.clone(), PineburstConfig::default());
        let board_a = state.board.read().unwrap();
        assert_eq!(board_a.len(), 1);
        assert_eq!(board_a[0].content, "msg in A");
        assert!(state.worker_jobs.contains_key("job-a"));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn record_agent_activity_updates_active_file_and_deduplicates() {
        let base = std::env::temp_dir().join(format!("pineburst-activity-{}", Uuid::new_v4()));
        std::fs::create_dir_all(base.join("src")).unwrap();
        let state = HubState::new_with_registry_opts(
            base.clone(),
            0,
            PineburstConfig::default(),
            false,
        );

        let ev1 = state.record_agent_activity(
            "antigravity",
            AgentStatus::Editing,
            TrajectoryKind::Edit,
            "src/app.rs",
            12,
            24,
            Some("Edit app".to_string()),
            None,
        );
        assert!(ev1.is_some());

        let agent = state.agents.get("antigravity").expect("agent exists");
        assert_eq!(agent.status, AgentStatus::Editing);
        assert_eq!(agent.active_file.as_deref(), Some("src/app.rs"));
        assert_eq!(agent.active_line, Some(12));
        drop(agent);

        // Immediate duplicate within 3s is deduplicated
        let ev2 = state.record_agent_activity(
            "antigravity",
            AgentStatus::Editing,
            TrajectoryKind::Edit,
            "src/app.rs",
            12,
            24,
            None,
            None,
        );
        assert!(ev2.is_none());
        assert_eq!(state.get_trajectory(Some("antigravity")).len(), 1);

        // Different path still records
        let ev3 = state.record_agent_activity(
            "antigravity",
            AgentStatus::Reading,
            TrajectoryKind::Read,
            "src/lib.rs",
            1,
            10,
            None,
            None,
        );
        assert!(ev3.is_some());
        assert_eq!(state.get_trajectory(Some("antigravity")).len(), 2);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn switch_workspace_clears_trajectory() {
        let base = std::env::temp_dir().join(format!("pineburst-traj-clear-{}", Uuid::new_v4()));
        let ws_a = base.join("a");
        let ws_b = base.join("b");
        std::fs::create_dir_all(&ws_a).unwrap();
        std::fs::create_dir_all(&ws_b).unwrap();

        let state = HubState::new_with_registry_opts(
            ws_a.clone(),
            0,
            PineburstConfig::default(),
            false,
        );
        state.record_agent_activity(
            "opencode",
            AgentStatus::Editing,
            TrajectoryKind::Edit,
            "src/main.rs",
            1,
            5,
            None,
            None,
        );
        assert_eq!(state.get_trajectory(None).len(), 1);

        state.switch_workspace(ws_b, PineburstConfig::default());
        assert!(state.get_trajectory(None).is_empty());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn user_board_post_does_not_register_user_as_agent() {
        let base = std::env::temp_dir().join(format!("pineburst-user-board-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&base).unwrap();
        let state = HubState::new_with_registry_opts(
            base.clone(),
            0,
            PineburstConfig::default(),
            false,
        );

        let msg = state.post_board_message("user", None, "Hello team".to_string(), None);
        assert_eq!(msg.from_agent, "user");
        assert_eq!(msg.from_agent_name.as_deref(), Some("User"));
        assert!(!state.agents.contains_key("user"));

        let empty_from_msg = state.post_board_message("", None, "Another".to_string(), None);
        assert_eq!(empty_from_msg.from_agent, "user");
        assert!(!state.agents.contains_key("user"));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn unread_board_mentions_respects_cursor_and_excludes_self_and_system() {
        let base = std::env::temp_dir().join(format!("pineburst-unread-mentions-{}", Uuid::new_v4()));
        let ws_a = base.join("a");
        let ws_b = base.join("b");
        std::fs::create_dir_all(&ws_a).unwrap();
        std::fs::create_dir_all(&ws_b).unwrap();

        let state = HubState::new_with_registry_opts(
            ws_a.clone(),
            0,
            PineburstConfig::default(),
            false,
        );

        let m1 = state.post_board_message(
            "user",
            None,
            "Hey @claude-code please check auth".to_string(),
            None,
        );
        let _self_msg = state.post_board_message(
            "claude-code",
            Some("claude-code".to_string()),
            "@claude-code self reminder".to_string(),
            None,
        );
        let _sys_msg = state.post_board_message(
            "system",
            Some("claude-code".to_string()),
            "@claude-code system notice".to_string(),
            None,
        );
        let m_all = state.post_board_message(
            "codex",
            None,
            "Heads up @all check build".to_string(),
            None,
        );
        let _other = state.post_board_message(
            "user",
            None,
            "Hey @codex only".to_string(),
            None,
        );

        let unread = state.unread_board_mentions("claude-code", 5);
        assert_eq!(unread.len(), 2);
        assert_eq!(unread[0].id, m1.id);
        assert_eq!(unread[1].id, m_all.id);

        state.mark_board_read("claude-code", m1.id);
        let after_partial = state.unread_board_mentions("claude-code", 5);
        assert_eq!(after_partial.len(), 1);
        assert_eq!(after_partial[0].id, m_all.id);

        state.mark_board_read("claude-code", m_all.id);
        assert!(state.unread_board_mentions("claude-code", 5).is_empty());

        let m_new = state.post_board_message(
            "user",
            Some("claude-code".to_string()),
            "Follow-up question".to_string(),
            None,
        );
        let unread_after_new = state.unread_board_mentions("claude-code", 5);
        assert_eq!(unread_after_new.len(), 1);
        assert_eq!(unread_after_new[0].id, m_new.id);

        state.switch_workspace(ws_b, PineburstConfig::default());
        assert!(state.board_read_cursors.is_empty());

        let _ = std::fs::remove_dir_all(&base);
    }
}
