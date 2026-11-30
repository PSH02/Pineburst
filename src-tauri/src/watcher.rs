use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use chrono::{DateTime, Utc};
use dashmap::DashMap;
use notify::{Config, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use similar::{DiffOp, TextDiff};
use tokio::sync::{mpsc, watch};

use crate::models::{
    AgentStatus, HubEvent, LineDiff, LineDiffKind, PulseAction, TrajectoryKind, WorkerJobStatus,
    WorkerStatus,
};
use crate::state::HubState;

const IGNORED_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    ".pineburst",
    ".pineburst-tmp",
    ".pineburst-worktrees",
];
const AGENT_IDLE_TIMEOUT_SECS: i64 = 12;
const PULSE_STALE_TIMEOUT_SECS: i64 = 30;
const DECAY_INTERVAL_SECS: u64 = 2;

static WATCHER_STOPS: OnceLock<DashMap<usize, watch::Sender<bool>>> = OnceLock::new();

fn watcher_stops() -> &'static DashMap<usize, watch::Sender<bool>> {
    WATCHER_STOPS.get_or_init(DashMap::new)
}

fn state_key(state: &Arc<HubState>) -> usize {
    Arc::as_ptr(state) as usize
}

pub fn is_ignored_path(path: &Path) -> bool {
    path.components().any(|comp| match comp {
        Component::Normal(s) => s
            .to_str()
            .map(|name| IGNORED_DIRS.contains(&name))
            .unwrap_or(false),
        _ => false,
    })
}

fn read_git_head_file(root: &Path, norm: &str) -> Option<String> {
    if Path::new(norm).is_relative() && !norm.starts_with("..") {
        let spec = if norm.starts_with("./") {
            format!("HEAD:{norm}")
        } else {
            format!("HEAD:./{norm}")
        };
        if let Ok(output) = std::process::Command::new("git")
            .args(["show", &spec])
            .current_dir(root)
            .output()
        {
            if output.status.success() {
                if let Ok(head_content) = String::from_utf8(output.stdout) {
                    return Some(head_content);
                }
            }
        }
    }
    None
}

pub fn capture_baseline_if_missing(state: &HubState, path: &str) -> Option<String> {
    let norm = state.normalize_path(path);
    if let Some(existing) = state.file_baselines.get(&norm) {
        return Some(existing.value().clone());
    }

    let root = state.workspace_root();
    if let Some(head_content) = read_git_head_file(&root, &norm) {
        let entry = state.file_baselines.entry(norm).or_insert(head_content);
        return Some(entry.value().clone());
    }

    let abs = state.resolve_path(path);
    let content = std::fs::read_to_string(&abs).ok()?;
    let entry = state.file_baselines.entry(norm).or_insert(content);
    Some(entry.value().clone())
}

pub fn capture_worktree_baseline_if_missing(
    state: &HubState,
    worktree_root: &Path,
    path: &str,
) -> Option<String> {
    let wt_canon = worktree_root
        .canonicalize()
        .unwrap_or_else(|_| worktree_root.to_path_buf());
    let wt_key = wt_canon.to_string_lossy().to_string();
    let norm = state.normalize_path_for_root(&wt_canon, path);

    if let Some(existing) = state
        .worktree_baselines
        .get(&(wt_key.clone(), norm.clone()))
    {
        return Some(existing.value().clone());
    }

    if let Some(head_content) = read_git_head_file(&wt_canon, &norm) {
        let entry = state
            .worktree_baselines
            .entry((wt_key, norm))
            .or_insert(head_content);
        return Some(entry.value().clone());
    }

    let candidate = Path::new(path);
    let abs = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        wt_canon.join(&norm)
    };
    let content = std::fs::read_to_string(&abs).ok()?;
    let entry = state
        .worktree_baselines
        .entry((wt_key, norm))
        .or_insert(content);
    Some(entry.value().clone())
}

pub fn ensure_watching_worktree(state: &HubState, worktree_root: &Path) {
    let canon = worktree_root
        .canonicalize()
        .unwrap_or_else(|_| worktree_root.to_path_buf());
    if !canon.exists() || !canon.is_dir() {
        return;
    }
    let mut watcher = state.file_watcher.lock().unwrap();
    if canon.is_dir() && !state.watched_worktrees.contains_key(&canon) {
        state.watched_worktrees.insert(canon.clone(), ());
        if let Some(watcher) = watcher.as_mut() {
            if let Err(err) = watcher.watch(&canon, RecursiveMode::Recursive) {
                tracing::warn!(worktree = %canon.display(), error = %err, "Failed to watch worktree");
            }
        }
    }
}

pub(crate) fn with_worktree_unwatched<T>(
    state: &HubState,
    path: &Path,
    remove: impl FnOnce() -> Result<T, crate::worktree::LandingError>,
) -> Result<T, crate::worktree::LandingError> {
    let mut watcher = state.file_watcher.lock().unwrap();
    let watched = state.watched_worktrees.remove(path).is_some();
    if watched {
        if let Some(watcher) = watcher.as_mut() {
            let _ = watcher.unwatch(path);
        }
    }
    let result = remove();
    if result.is_err() && watched && path.is_dir() {
        state.watched_worktrees.insert(path.to_path_buf(), ());
        if let Some(watcher) = watcher.as_mut() {
            let _ = watcher.watch(path, RecursiveMode::Recursive);
        }
    } else if result.is_ok() {
        let key = path.to_string_lossy();
        state.worktree_diffs.remove(key.as_ref());
        state
            .worktree_baselines
            .retain(|(root, _), _| root != key.as_ref());
    }
    result
}

pub fn compute_line_diffs(baseline: &str, current: &str) -> Vec<LineDiff> {
    if baseline == current {
        return Vec::new();
    }

    let diff = TextDiff::from_lines(baseline, current);
    let old_lines = diff.old_slices();
    let new_line_count = diff.new_slices().len().max(1);
    let mut result = Vec::new();

    for op in diff.ops() {
        match *op {
            DiffOp::Equal { .. } => {}
            DiffOp::Insert {
                new_index, new_len, ..
            } => {
                for i in 0..new_len {
                    result.push(LineDiff {
                        line: (new_index + i + 1) as u32,
                        kind: LineDiffKind::Added,
                        old_text: None,
                    });
                }
            }
            DiffOp::Delete {
                old_index,
                old_len,
                new_index,
            } => {
                let deleted_text = old_lines[old_index..old_index + old_len]
                    .iter()
                    .map(|s| s.trim_end_matches(&['\r', '\n'][..]))
                    .collect::<Vec<_>>()
                    .join("\n");
                let anchor_line = (new_index + 1).min(new_line_count) as u32;
                result.push(LineDiff {
                    line: anchor_line,
                    kind: LineDiffKind::Deleted,
                    old_text: Some(deleted_text),
                });
            }
            DiffOp::Replace {
                old_index,
                old_len,
                new_index,
                new_len,
            } => {
                let shared = old_len.min(new_len);
                for i in 0..shared {
                    let old_line = old_lines[old_index + i]
                        .trim_end_matches(&['\r', '\n'][..])
                        .to_string();
                    result.push(LineDiff {
                        line: (new_index + i + 1) as u32,
                        kind: LineDiffKind::Modified,
                        old_text: Some(old_line),
                    });
                }
                if new_len > old_len {
                    for i in shared..new_len {
                        result.push(LineDiff {
                            line: (new_index + i + 1) as u32,
                            kind: LineDiffKind::Added,
                            old_text: None,
                        });
                    }
                } else if old_len > new_len {
                    let deleted_text = old_lines[old_index + shared..old_index + old_len]
                        .iter()
                        .map(|s| s.trim_end_matches(&['\r', '\n'][..]))
                        .collect::<Vec<_>>()
                        .join("\n");
                    let anchor_line = (new_index + shared + 1).min(new_line_count) as u32;
                    result.push(LineDiff {
                        line: anchor_line,
                        kind: LineDiffKind::Deleted,
                        old_text: Some(deleted_text),
                    });
                }
            }
        }
    }

    result
}

fn diffs_equal(a: &[LineDiff], b: &[LineDiff]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b.iter())
            .all(|(x, y)| x.line == y.line && x.kind == y.kind && x.old_text == y.old_text)
}

fn worktree_diffs_unchanged(
    state: &HubState,
    wt_key: &str,
    norm: &str,
    diffs: &[LineDiff],
) -> bool {
    match state
        .worktree_diffs
        .get(wt_key)
        .and_then(|m| m.get(norm).map(|v| v.value().clone()))
    {
        Some(existing) => diffs_equal(&existing, diffs),
        None => diffs.is_empty(),
    }
}

pub fn maybe_reload_config(state: &HubState, path: &Path) {
    if path.file_name().and_then(|s| s.to_str()) != Some(crate::config::CONFIG_FILE_NAME) {
        return;
    }
    let expected = crate::config::config_path(&state.workspace_root());
    let expected_canon = expected.canonicalize().unwrap_or(expected);
    let path_canon = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    if path_canon != expected_canon {
        return;
    }

    let new_cfg = crate::config::load_config(&state.workspace_root());
    let (cfg_changed, pool_changed) = {
        let old_cfg = state.config.read().expect("config lock poisoned");
        let old_val = serde_json::to_value(&*old_cfg).ok();
        let new_val = serde_json::to_value(&new_cfg).ok();
        (
            old_val != new_val,
            old_cfg.worker_pool != new_cfg.worker_pool,
        )
    };

    if cfg_changed {
        state.set_config(new_cfg.clone());
        crate::config::sync_lever_widgets_from_config(state, &new_cfg);
        if pool_changed {
            crate::worker_pool::sync_workers_from_config(state);
        } else {
            state.emit(HubEvent::WorkerPoolUpdated(state.worker_pool_snapshot()));
        }
        crate::librarian::build_catalog(state);
    }
}

fn attribute_file_change_agent(
    state: &HubState,
    norm_path: &str,
    worktree_key: Option<&str>,
) -> Option<String> {
    let now = Utc::now();

    // Priority 1: Worktree match (running WorkerJob or AgentSession in that worktree)
    if let Some(wt) = worktree_key {
        let ws = state.workspace_root();
        let ws_canon = ws.canonicalize().unwrap_or(ws);
        let is_non_primary_wt = wt != ws_canon.to_string_lossy().as_ref();
        if is_non_primary_wt {
            if let Some(job) = state.worker_jobs.iter().find(|e| {
                matches!(
                    e.value().status,
                    WorkerJobStatus::Running | WorkerJobStatus::Verifying
                ) && e.value().worktree_path.as_deref() == Some(wt)
            }) {
                return Some(job.value().worker_id.clone());
            }
            if let Some(agent) = state
                .agents
                .iter()
                .find(|e| e.value().worktree_path.as_deref() == Some(wt))
            {
                return Some(agent.value().id.clone());
            }
        }
    }

    // Priority 2: Running worker on primary workspace
    if let Some(running_worker) = state
        .workers
        .iter()
        .find(|w| w.value().status == WorkerStatus::Running)
    {
        if let Some(ref jid) = running_worker.value().active_job_id {
            if let Some(job) = state.worker_jobs.get(jid) {
                if let Some(ref req_by) = job.requested_by {
                    if !req_by.trim().is_empty() && req_by != "user" {
                        return Some(req_by.clone());
                    }
                }
            }
        }
        return Some(running_worker.value().id.clone());
    }

    // Priority 3: Recent Pulse Edit within 3 seconds on this file, else most recently seen agent within 30m
    if let Some(pulse) = state.pulses.iter().find(|p| {
        p.value().action == PulseAction::Edit
            && p.value().path == norm_path
            && (now - p.value().updated_at).num_seconds().abs() <= 3
    }) {
        return Some(pulse.value().agent_id.clone());
    }

    state
        .agents
        .iter()
        .map(|e| e.value().clone())
        .filter(|a| (now - a.last_seen).num_minutes() <= 30)
        .max_by_key(|a| a.last_seen)
        .map(|a| a.id)
}

fn emit_live_file_activity(
    state: &HubState,
    norm_path: &str,
    diffs: &[LineDiff],
    worktree_override: Option<&str>,
) {
    if Path::new(norm_path).file_name().and_then(|s| s.to_str())
        == Some(crate::config::CONFIG_FILE_NAME)
    {
        return;
    }
    let Some(agent_id) = attribute_file_change_agent(state, norm_path, worktree_override) else {
        return;
    };
    let start_line = diffs.first().map(|d| d.line).unwrap_or(1);
    let end_line = diffs.last().map(|d| d.line).unwrap_or(start_line);
    state.record_agent_activity(
        &agent_id,
        AgentStatus::Editing,
        TrajectoryKind::Edit,
        norm_path,
        start_line,
        end_line,
        None,
        worktree_override,
    );
}

pub fn handle_file_change(state: &HubState, path: &Path) {
    handle_file_change_with_activity(state, path, false);
}

pub fn handle_file_change_with_activity(state: &HubState, path: &Path, emit_activity: bool) {
    if is_ignored_path(path) || !path.is_file() {
        return;
    }
    maybe_reload_config(state, path);
    let norm = state.normalize_path(&path.to_string_lossy());
    let Some(baseline) = capture_baseline_if_missing(state, &norm) else {
        return;
    };
    let Ok(current) = std::fs::read_to_string(path) else {
        return;
    };
    let diffs = compute_line_diffs(&baseline, &current);
    let unchanged = match state.diffs.get(&norm) {
        Some(existing) => diffs_equal(existing.value(), &diffs),
        None => diffs.is_empty(),
    };
    if !unchanged {
        state.set_file_diffs(norm.clone(), diffs.clone());
    }

    let ws = state.workspace_root();
    let ws_canon = ws.canonicalize().unwrap_or(ws);
    let wt_key = ws_canon.to_string_lossy().to_string();
    let _ = capture_worktree_baseline_if_missing(state, &ws_canon, &norm);
    if !worktree_diffs_unchanged(state, &wt_key, &norm, &diffs) {
        state.set_worktree_file_diffs(wt_key.clone(), norm.clone(), diffs.clone());
    }

    if emit_activity && (!unchanged || !diffs.is_empty()) {
        emit_live_file_activity(state, &norm, &diffs, Some(&wt_key));
    }
}

pub fn handle_worktree_file_change(state: &HubState, worktree_root: &Path, abs_path: &Path) {
    handle_worktree_file_change_with_activity(state, worktree_root, abs_path, false);
}

pub fn handle_worktree_file_change_with_activity(
    state: &HubState,
    worktree_root: &Path,
    abs_path: &Path,
    emit_activity: bool,
) {
    let wt_canon = worktree_root
        .canonicalize()
        .unwrap_or_else(|_| worktree_root.to_path_buf());
    let abs_canon = abs_path
        .canonicalize()
        .unwrap_or_else(|_| abs_path.to_path_buf());
    let check_path = abs_canon.strip_prefix(&wt_canon).unwrap_or(abs_path);
    if is_ignored_path(check_path) || !abs_path.is_file() {
        return;
    }
    let wt_key = wt_canon.to_string_lossy().to_string();
    let norm = state.normalize_path_for_root(&wt_canon, &abs_path.to_string_lossy());

    let Some(baseline) = capture_worktree_baseline_if_missing(state, &wt_canon, &norm) else {
        return;
    };
    let Ok(current) = std::fs::read_to_string(abs_path) else {
        return;
    };
    let diffs = compute_line_diffs(&baseline, &current);

    let ws = state.workspace_root();
    let ws_canon = ws.canonicalize().unwrap_or(ws);
    if wt_canon == ws_canon {
        let _ = capture_baseline_if_missing(state, &norm);
        let primary_unchanged = match state.diffs.get(&norm) {
            Some(existing) => diffs_equal(existing.value(), &diffs),
            None => diffs.is_empty(),
        };
        if !primary_unchanged {
            state.set_file_diffs(norm.clone(), diffs.clone());
        }
    }

    let wt_unchanged = worktree_diffs_unchanged(state, &wt_key, &norm, &diffs);
    if !wt_unchanged {
        state.set_worktree_file_diffs(wt_key.clone(), norm.clone(), diffs.clone());
    }

    if emit_activity && (!wt_unchanged || !diffs.is_empty()) {
        emit_live_file_activity(state, &norm, &diffs, Some(&wt_key));
    }
}

fn find_matching_watched_root(state: &HubState, path: &Path) -> Option<(PathBuf, bool)> {
    let clean_path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let ws = state.workspace_root();
    let ws_canon = ws.canonicalize().unwrap_or(ws);

    let mut best: Option<(usize, PathBuf, bool)> = None;
    if clean_path.starts_with(&ws_canon) {
        let len = ws_canon.components().count();
        best = Some((len, ws_canon.clone(), true));
    }
    for entry in state.watched_worktrees.iter() {
        let wt = entry.key();
        if clean_path.starts_with(wt) {
            let len = wt.components().count();
            let is_primary = *wt == ws_canon;
            let replace = match &best {
                Some((best_len, _, _)) => len > *best_len || (len == *best_len && !is_primary),
                None => true,
            };
            if replace {
                best = Some((len, wt.clone(), is_primary));
            }
        }
    }
    best.map(|(_, root, is_primary)| (root, is_primary))
}

pub fn agent_has_active_worker_job(state: &HubState, agent_id: &str) -> bool {
    state.worker_jobs.iter().any(|entry| {
        let job = entry.value();
        matches!(
            job.status,
            WorkerJobStatus::Running | WorkerJobStatus::Verifying
        ) && (job.worker_id.eq_ignore_ascii_case(agent_id)
            || job
                .requested_by
                .as_deref()
                .is_some_and(|req| req.eq_ignore_ascii_case(agent_id)))
    })
}

pub fn decay_stale_agents_and_pulses(state: &HubState, now: DateTime<Utc>) {
    let mut decayed = Vec::new();
    for mut entry in state.agents.iter_mut() {
        if entry.status != AgentStatus::Idle
            && now.signed_duration_since(entry.last_seen)
                > chrono::Duration::seconds(AGENT_IDLE_TIMEOUT_SECS)
            && !agent_has_active_worker_job(state, &entry.id)
        {
            entry.status = AgentStatus::Idle;
            decayed.push(entry.clone());
        }
    }
    for session in decayed {
        state.emit(HubEvent::AgentUpdated(session));
    }

    state.pulses.retain(|_, pulse| {
        now.signed_duration_since(pulse.updated_at)
            <= chrono::Duration::seconds(PULSE_STALE_TIMEOUT_SECS)
    });
}

fn spawn_bg<F>(fut: F)
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(fut);
    } else {
        tauri::async_runtime::spawn(fut);
    }
}

pub fn restart_watcher(state: &Arc<HubState>) {
    if let Some((_, old_stop)) = watcher_stops().remove(&state_key(state)) {
        let _ = old_stop.send(true);
    }
    state.watched_worktrees.clear();
    spawn_watcher(state.clone());
}

pub fn scan_initial_git_diffs(state: &HubState) {
    let root = state.workspace_root();
    let Ok(output) = std::process::Command::new("git")
        .args(["status", "--porcelain=v1", "-z", "--no-renames"])
        .current_dir(&root)
        .output()
    else {
        return;
    };
    if !output.status.success() {
        return;
    }

    for entry in output.stdout.split(|b| *b == 0) {
        if entry.len() < 4 || entry[2] != b' ' {
            continue;
        }
        let x = entry[0] as char;
        let y = entry[1] as char;
        if x == 'D' || y == 'D' || (x == '?' && y == '?') {
            continue;
        }
        let Ok(rel) = std::str::from_utf8(&entry[3..]) else {
            continue;
        };
        let abs = root.join(rel);
        if abs.is_file() && !is_ignored_path(Path::new(rel)) {
            handle_file_change(state, &abs);
        }
    }
}

pub fn spawn_watcher(state: Arc<HubState>) {
    if let Some((_, old_stop)) = watcher_stops().remove(&state_key(&state)) {
        let _ = old_stop.send(true);
    }
    let (stop_tx, stop_rx) = watch::channel(false);
    watcher_stops().insert(state_key(&state), stop_tx);

    let root = state.workspace_root();
    if crate::config::is_unsafe_workspace_root(&root) {
        tracing::warn!(workspace = %root.display(), "Skipping recursive file watch on root/home directory");
        return;
    }
    let init_state = state.clone();
    std::thread::spawn(move || {
        scan_initial_git_diffs(&init_state);
    });
    let (tx, mut rx) = mpsc::unbounded_channel::<Event>();
    let mut registered_watcher = state.file_watcher.lock().unwrap();
    *registered_watcher = None;

    let watcher_res = RecommendedWatcher::new(
        move |res: notify::Result<Event>| {
            if let Ok(event) = res {
                let _ = tx.send(event);
            }
        },
        Config::default(),
    );

    match watcher_res {
        Ok(mut watcher) => {
            if let Err(err) = watcher.watch(&root, RecursiveMode::Recursive) {
                tracing::warn!(workspace = %root.display(), error = %err, "Failed to watch workspace");
            } else {
                tracing::info!(workspace = %root.display(), "File watcher started");
            }

            for entry in state.watched_worktrees.iter() {
                let wt = entry.key();
                if *wt != root.canonicalize().unwrap_or_else(|_| root.clone()) {
                    if let Err(err) = watcher.watch(wt, RecursiveMode::Recursive) {
                        tracing::warn!(worktree = %wt.display(), error = %err, "Failed to watch worktree");
                    }
                }
            }

            *registered_watcher = Some(watcher);
            let watcher_state = state.clone();
            let mut loop_stop = stop_rx.clone();
            spawn_bg(async move {
                loop {
                    tokio::select! {
                        biased;
                        _ = loop_stop.changed() => {
                            if *loop_stop.borrow() {
                                break;
                            }
                        }
                        Some(event) = rx.recv() => {
                            match event.kind {
                                EventKind::Create(_) | EventKind::Modify(_) => {
                                    if matches!(
                                        event.kind,
                                        EventKind::Modify(notify::event::ModifyKind::Metadata(_))
                                    ) {
                                        continue;
                                    }
                                    for path in event.paths {
                                        let st = watcher_state.clone();
                                        let _ = tokio::task::spawn_blocking(move || {
                                            match find_matching_watched_root(&st, &path) {
                                                Some((matched_root, false)) => {
                                                    handle_worktree_file_change_with_activity(&st, &matched_root, &path, true);
                                                }
                                                _ => {
                                                    if !is_ignored_path(&path) {
                                                        handle_file_change_with_activity(&st, &path, true);
                                                        if path.file_name().and_then(|s| s.to_str())
                                                            != Some(crate::config::CONFIG_FILE_NAME)
                                                        {
                                                            let norm = st.normalize_path(&path.to_string_lossy());
                                                            crate::branch::semantic::on_file_saved(st.clone(), &norm);
                                                            let _ = crate::librarian::refresh_catalog_entry(
                                                                &st,
                                                                &path.to_string_lossy(),
                                                            );
                                                        }
                                                    }
                                                }
                                            }
                                        })
                                        .await;
                                    }
                                }
                                EventKind::Remove(_) => {
                                    for path in event.paths {
                                        match find_matching_watched_root(&watcher_state, &path) {
                                            Some((matched_root, false)) => {
                                                let rel = path.strip_prefix(&matched_root).unwrap_or(&path);
                                                if is_ignored_path(rel) {
                                                    continue;
                                                }
                                                let wt_key = matched_root.to_string_lossy().to_string();
                                                let norm = watcher_state.normalize_path_for_root(&matched_root, &path.to_string_lossy());
                                                let has_wt_diff = watcher_state
                                                    .worktree_diffs
                                                    .get(&wt_key)
                                                    .is_some_and(|m| m.contains_key(&norm));
                                                if has_wt_diff {
                                                    watcher_state.set_worktree_file_diffs(wt_key, norm, Vec::new());
                                                }
                                            }
                                            _ => {
                                                if is_ignored_path(&path) {
                                                    continue;
                                                }
                                                let norm = watcher_state.normalize_path(&path.to_string_lossy());
                                                if watcher_state.diffs.contains_key(&norm) {
                                                    watcher_state.set_file_diffs(norm.clone(), Vec::new());
                                                }
                                                let ws = watcher_state.workspace_root();
                                                let ws_canon = ws.canonicalize().unwrap_or(ws);
                                                let wt_key = ws_canon.to_string_lossy().to_string();
                                                let has_wt_diff = watcher_state
                                                    .worktree_diffs
                                                    .get(&wt_key)
                                                    .is_some_and(|m| m.contains_key(&norm));
                                                if has_wt_diff {
                                                    watcher_state.set_worktree_file_diffs(wt_key, norm, Vec::new());
                                                }
                                                let st = watcher_state.clone();
                                                let raw = path.to_string_lossy().to_string();
                                                let _ = tokio::task::spawn_blocking(move || {
                                                    let _ = crate::librarian::refresh_catalog_entry(&st, &raw);
                                                })
                                                .await;
                                            }
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                        else => break,
                    }
                }
            });
        }
        Err(err) => {
            tracing::warn!(workspace = %root.display(), error = %err, "Failed to initialize file watcher");
        }
    }

    drop(registered_watcher);
    let decay_state = state;
    let mut decay_stop = stop_rx;
    spawn_bg(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(DECAY_INTERVAL_SECS));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        interval.tick().await;
        loop {
            tokio::select! {
                biased;
                _ = decay_stop.changed() => {
                    if *decay_stop.borrow() {
                        break;
                    }
                }
                _ = interval.tick() => {
                    decay_stale_agents_and_pulses(&decay_state, Utc::now());
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{PineburstConfig, PulseAction, PulseRequest};

    #[test]
    fn test_compute_line_diffs_added_modified_deleted() {
        let baseline = "alpha\nbeta\ngamma\ndelta\nepsilon\n";
        let current = "alpha\nbeta_updated\ngamma\nepsilon\nadded_one\n";
        let diffs = compute_line_diffs(baseline, current);

        assert!(
            diffs.iter().any(|d| d.line == 2
                && d.kind == LineDiffKind::Modified
                && d.old_text.as_deref() == Some("beta")),
            "expected line 2 modified, got: {diffs:?}"
        );
        assert!(
            diffs.iter().any(|d| d.line == 4
                && d.kind == LineDiffKind::Deleted
                && d.old_text.as_deref() == Some("delta")),
            "expected delta deleted at line 4, got: {diffs:?}"
        );
        assert!(
            diffs
                .iter()
                .any(|d| d.line == 5 && d.kind == LineDiffKind::Added && d.old_text.is_none()),
            "expected line 5 added, got: {diffs:?}"
        );
    }

    #[test]
    fn test_compute_line_diffs_pure_insert_and_delete() {
        let baseline = "one\ntwo\nthree\n";
        let added = "one\ninserted\ntwo\nthree\n";
        let add_diffs = compute_line_diffs(baseline, added);
        assert_eq!(add_diffs.len(), 1);
        assert_eq!(add_diffs[0].line, 2);
        assert_eq!(add_diffs[0].kind, LineDiffKind::Added);
        assert_eq!(add_diffs[0].old_text, None);

        let deleted = "one\nthree\n";
        let del_diffs = compute_line_diffs(baseline, deleted);
        assert_eq!(del_diffs.len(), 1);
        assert_eq!(del_diffs[0].line, 2);
        assert_eq!(del_diffs[0].kind, LineDiffKind::Deleted);
        assert_eq!(del_diffs[0].old_text.as_deref(), Some("two"));
    }

    #[test]
    fn test_compute_line_diffs_identical_is_empty() {
        let text = "hello\nworld\n";
        assert!(compute_line_diffs(text, text).is_empty());
    }

    #[test]
    fn test_is_ignored_path() {
        assert!(is_ignored_path(Path::new("/repo/.git/HEAD")));
        assert!(is_ignored_path(Path::new("node_modules/react/index.js")));
        assert!(is_ignored_path(Path::new("src-tauri/target/debug/pine")));
        assert!(is_ignored_path(Path::new("/repo/dist/assets/app.js")));
        assert!(is_ignored_path(Path::new(".pineburst-tmp/run.log")));
        assert!(is_ignored_path(Path::new(
            "/repo/.pineburst-worktrees/w1/src/lib.rs"
        )));

        assert!(!is_ignored_path(Path::new("src-tauri/src/watcher.rs")));
        assert!(!is_ignored_path(Path::new("src/components/CodeViewer.tsx")));
        assert!(!is_ignored_path(Path::new("dist_notes.md")));
    }

    #[test]
    fn test_decay_stale_agents_and_pulses() {
        let state = HubState::new(PathBuf::from("/tmp"), 0, PineburstConfig::default());
        state.update_pulse(PulseRequest {
            agent_id: "claude".to_string(),
            agent_name: Some("Claude".to_string()),
            cwd: None,
            action: PulseAction::Edit,
            path: "src/main.rs".to_string(),
            start_line: 10,
            end_line: Some(15),
        });

        let base_time = Utc::now();
        // After 15 seconds: agent becomes Idle, pulse (<= 30s) still kept
        decay_stale_agents_and_pulses(&state, base_time + chrono::Duration::seconds(15));
        {
            let agent = state.agents.get("claude").unwrap();
            assert_eq!(agent.status, AgentStatus::Idle);
        }
        assert!(state.pulses.contains_key("claude"));

        // After 35 seconds: pulse is cleaned up
        decay_stale_agents_and_pulses(&state, base_time + chrono::Duration::seconds(35));
        assert!(!state.pulses.contains_key("claude"));
    }

    #[test]
    fn test_capture_baseline_and_handle_file_change() {
        let dir =
            std::env::temp_dir().join(format!("pineburst-watcher-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file_path = dir.join("sample.rs");
        std::fs::write(&file_path, "fn main() {\n    println!(\"v1\");\n}\n").unwrap();

        let state = HubState::new(dir.clone(), 0, PineburstConfig::default());
        let mut rx = state.subscribe();

        // First notice captures baseline, diffs should be empty
        handle_file_change(&state, &file_path);
        assert!(state.file_baselines.contains_key("sample.rs"));
        assert!(!state.diffs.contains_key("sample.rs"));

        // Modify file on disk -> computes diffs and emits FileDiffUpdated
        std::fs::write(
            &file_path,
            "fn main() {\n    println!(\"v2\");\n    let x = 1;\n}\n",
        )
        .unwrap();
        handle_file_change(&state, &file_path);

        let diffs = state.diffs.get("sample.rs").unwrap();
        assert!(diffs
            .iter()
            .any(|d| d.line == 2 && d.kind == LineDiffKind::Modified));
        assert!(diffs
            .iter()
            .any(|d| d.line == 3 && d.kind == LineDiffKind::Added));

        let ev = rx.try_recv().expect("expected HubEvent::FileDiffUpdated");
        match ev {
            HubEvent::FileDiffUpdated { path, diffs } => {
                assert_eq!(path, "sample.rs");
                assert_eq!(diffs.len(), 2);
            }
            other => panic!("unexpected event: {other:?}"),
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn live_file_change_attributes_to_recent_agent_and_skips_initial_scan() {
        let dir =
            std::env::temp_dir().join(format!("pineburst-live-attr-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file_path = dir.join("live.rs");
        std::fs::write(&file_path, "fn v() -> i32 { 1 }\n").unwrap();

        let state =
            HubState::new_with_registry_opts(dir.clone(), 0, PineburstConfig::default(), false);
        state.upsert_agent(
            "opencode".to_string(),
            Some("OpenCode".to_string()),
            None,
            None,
            AgentStatus::Idle,
            None,
            None,
        );

        // Initial scan / non-live handle_file_change must NOT emit trajectory
        handle_file_change(&state, &file_path);
        std::fs::write(&file_path, "fn v() -> i32 { 2 }\n").unwrap();
        handle_file_change(&state, &file_path);
        assert!(state.get_trajectory(None).is_empty());

        // Live edit emits Editing status + Edit trajectory attributed to recent agent
        std::fs::write(&file_path, "fn v() -> i32 { 3 }\n").unwrap();
        handle_file_change_with_activity(&state, &file_path, true);

        let agent = state.agents.get("opencode").unwrap();
        assert_eq!(agent.status, AgentStatus::Editing);
        assert_eq!(agent.active_file.as_deref(), Some("live.rs"));
        drop(agent);

        let traj = state.get_trajectory(Some("opencode"));
        assert_eq!(traj.len(), 1);
        assert_eq!(traj[0].kind, TrajectoryKind::Edit);
        assert_eq!(traj[0].path, "live.rs");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn decay_skips_agent_with_running_worker_job() {
        let state = HubState::new(PathBuf::from("/tmp"), 0, PineburstConfig::default());
        state.upsert_agent(
            "antigravity".to_string(),
            Some("Antigravity".to_string()),
            None,
            None,
            AgentStatus::Editing,
            Some("src/lib.rs".to_string()),
            Some(10),
        );
        state.worker_jobs.insert(
            "job-running".to_string(),
            crate::models::WorkerJob {
                board_message_id: None,
                land_status: None,
                job_id: "job-running".to_string(),
                worker_id: "w1".to_string(),
                model_id: None,
                worker_display_name: None,
                requested_by: Some("antigravity".to_string()),
                delegated_from: None,
                task: "build".to_string(),
                related_path: None,
                status: WorkerJobStatus::Running,
                stream_run_id: None,
                worktree_path: None,
                branch_name: None,
                summary: None,
                error: None,
                changed_files: Vec::new(),
                verified: false,
                verify_cmd: None,
                acceptance_criteria: None,
                verify_attempts: 0,
                verify_output: None,
                verify_stream_id: None,
                diff_stat: None,
                battle_tested: false,
                adversarial_result: None,
                decision_summary: None,
                estimated_cost_usd: None,
                routed_tier: None,
                race_id: None,
                started_at: Utc::now(),
                finished_at: None,
            },
        );

        let later = Utc::now() + chrono::Duration::seconds(30);
        decay_stale_agents_and_pulses(&state, later);
        assert_eq!(
            state.agents.get("antigravity").unwrap().status,
            AgentStatus::Editing
        );

        // Once the job completes, decay transitions the agent back to Idle
        state.worker_jobs.get_mut("job-running").unwrap().status = WorkerJobStatus::Done;
        decay_stale_agents_and_pulses(&state, later);
        assert_eq!(
            state.agents.get("antigravity").unwrap().status,
            AgentStatus::Idle
        );
    }
}
