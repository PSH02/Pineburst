//! Semantic Tree Graph — a compound L1–L3 natural-language layer over the Branch symbol graph (L0).
//!
//! Structure first, LLM second: node boundaries and call relations come from Tree-sitter static
//! analysis ([`static_tree`]); a read-only summarizer worker ([`summarizer`]) only writes labels and
//! summaries. Every node keeps its L0 evidence. Leaf (L1) Merkle hashes come from normalized symbol
//! bodies; parents hash their children's summaries, so a `meaning_changed: false` re-summary stops
//! propagation upward. Results persist in `.pineburst/semantic-graph-cache.json` ([`cache`]).

pub mod cache;
pub mod heuristic;
pub mod static_tree;
pub mod summarizer;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use dashmap::DashMap;
use futures::stream::{self, StreamExt};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::branch::treesitter::{self, SourceLang, SymbolTableOptions};
use crate::models::{
    BranchEdge, BranchGraph, BranchNode, HubEvent, SemanticBriefEntry, SemanticGraph,
    SemanticGraphConfig, SemanticGraphProgress, SemanticLevel, SemanticNode, WorkerRunnerConfig,
    WorkerView,
};
use crate::state::HubState;

use self::cache::CachedScope;
use self::static_tree::{L1Digest, StaticParams};
use self::summarizer::{EdgeItem, SummaryItem};

const MAX_SCOPE_FILES: usize = 2000;
const L1_BATCH: usize = 10;
const UPPER_BATCH: usize = 6;
const MAX_SUMMARY_CHARS: usize = 400;
const AUTO_REFRESH_DEBOUNCE_MS: u64 = 2500;

pub(crate) fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut out = String::with_capacity(64);
    for b in digest.iter() {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

pub const DISABLED_HINT: &str = "Semantic Tree Graph is disabled (opt-in). Set semantic_graph.enabled = true in .pineburst.json or Settings.";

pub fn ensure_enabled(cfg: &SemanticGraphConfig) -> Result<(), String> {
    if cfg.enabled {
        Ok(())
    } else {
        Err(DISABLED_HINT.to_string())
    }
}

// ----------------------------------------------------------------------------
// Scopes
// ----------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct ScopeSpec {
    pub key: String,
    pub root: PathBuf,
    pub sub_dir: Option<String>,
}

pub fn resolve_scope(state: &HubState, raw: Option<&str>) -> Result<ScopeSpec, String> {
    let ws = state.workspace_root();
    let raw = raw.map(str::trim).unwrap_or("");
    if raw.is_empty() || raw == "workspace" {
        return Ok(ScopeSpec { key: "workspace".into(), root: ws, sub_dir: None });
    }
    if let Some(id) = raw.strip_prefix("worktree:") {
        let id = id.trim();
        let candidate = Path::new(id);
        let root = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            ws.join(".pineburst-worktrees")
                .join(crate::worker_pool::sanitize_worktree_segment(id))
        };
        if !root.is_dir() {
            return Err(format!("Worktree not found for scope '{raw}': {}", root.display()));
        }
        return Ok(ScopeSpec { key: format!("worktree:{id}"), root, sub_dir: None });
    }
    let dir = raw.strip_prefix("dir:").unwrap_or(raw);
    let norm = state
        .normalize_path(dir)
        .trim_start_matches("./")
        .trim_matches('/')
        .to_string();
    if norm.is_empty() || norm.split('/').any(|seg| seg == "..") {
        return Err(format!("Invalid directory scope '{raw}'"));
    }
    if !ws.join(&norm).is_dir() {
        return Err(format!("Directory scope not found: {norm}"));
    }
    Ok(ScopeSpec { key: format!("dir:{norm}"), root: ws, sub_dir: Some(norm) })
}

// ----------------------------------------------------------------------------
// Requests / responses
// ----------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SemanticBuildRequest {
    #[serde(default)]
    pub scope: Option<String>,
    /// Restrict (re-)summarization to these node ids (partial refresh); others keep cached labels.
    #[serde(default)]
    pub node_ids: Option<Vec<String>>,
    /// false = static skeleton + heuristic labels only (no worker).
    #[serde(default)]
    pub summarize: Option<bool>,
    /// Ignore the cache and rebuild every label.
    #[serde(default)]
    pub force: Option<bool>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SemanticViewQuery {
    #[serde(default)]
    pub scope: Option<String>,
    /// Deepest level to include: "l1" (everything), "l2" (L3+L2), "l3".
    #[serde(default)]
    pub level: Option<SemanticLevel>,
    #[serde(default)]
    pub focus: Option<String>,
    #[serde(default)]
    pub include_stale: Option<bool>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SemanticExpandRequest {
    #[serde(default)]
    pub scope: Option<String>,
    pub node_id: String,
}

#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
pub struct ExternalNodeLabel {
    pub node_id: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
pub struct ExternalEdgeLabel {
    pub edge_id: String,
    pub label: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SaveLabelsRequest {
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub labels: Vec<ExternalNodeLabel>,
    #[serde(default)]
    pub edge_labels: Vec<ExternalEdgeLabel>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RejectedLabel {
    pub id: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SaveLabelsResult {
    pub scope: String,
    pub applied: u32,
    pub rejected: Vec<RejectedLabel>,
    pub graph: SemanticGraph,
}

// ----------------------------------------------------------------------------
// Read paths
// ----------------------------------------------------------------------------

pub fn load_graph(state: &HubState, scope: &ScopeSpec) -> Option<SemanticGraph> {
    cache::load_scope(&state.workspace_root(), &scope.key).map(|c| c.graph)
}

fn level_rank(l: SemanticLevel) -> u8 {
    match l {
        SemanticLevel::L1 => 1,
        SemanticLevel::L2 => 2,
        SemanticLevel::L3 => 3,
    }
}

/// Filter a graph for display / agent consumption.
/// `max_level` is the deepest level kept (L3 nodes are always kept). With `focus`, the focused
/// node, its ancestors and its direct children are added regardless of `max_level`.
/// `compact` trims evidence on non-focus nodes to keep MCP payloads small.
pub fn view(
    graph: &SemanticGraph,
    max_level: Option<SemanticLevel>,
    focus: Option<&str>,
    include_stale: bool,
    compact: bool,
) -> SemanticGraph {
    let min_rank = level_rank(max_level.unwrap_or(SemanticLevel::L1));
    let by_id: HashMap<&str, &SemanticNode> = graph.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let mut keep: HashSet<String> = graph
        .nodes
        .iter()
        .filter(|n| level_rank(n.level) >= min_rank)
        .map(|n| n.id.clone())
        .collect();
    if let Some(fid) = focus.and_then(|f| by_id.get(f)) {
        keep.insert(fid.id.clone());
        keep.extend(fid.children_ids.iter().cloned());
        let mut cur = fid.parent_id.clone();
        while let Some(pid) = cur {
            keep.insert(pid.clone());
            cur = by_id.get(pid.as_str()).and_then(|p| p.parent_id.clone());
        }
    }
    let nodes: Vec<SemanticNode> = graph
        .nodes
        .iter()
        .filter(|n| keep.contains(&n.id) && (include_stale || !n.is_stale))
        .map(|n| {
            let mut n = n.clone();
            if compact && Some(n.id.as_str()) != focus {
                n.evidence.truncate(2);
                n.collapsed_utils.truncate(4);
            }
            n
        })
        .collect();
    let kept: HashSet<&str> = nodes.iter().map(|n| n.id.as_str()).collect();
    let edges = graph
        .edges
        .iter()
        .filter(|e| kept.contains(e.source.as_str()) && kept.contains(e.target.as_str()))
        .map(|e| {
            let mut e = e.clone();
            if compact {
                e.underlying_edges.truncate(3);
            }
            e
        })
        .collect();
    SemanticGraph {
        nodes,
        edges,
        utilities: if compact { graph.utilities.iter().take(10).cloned().collect() } else { graph.utilities.clone() },
        ..graph.clone()
    }
}

/// Shared read path for HTTP / Tauri / MCP: `Ok(None)` when the scope has not been built yet.
pub fn get_view(state: &HubState, query: &SemanticViewQuery, compact: bool) -> Result<Option<SemanticGraph>, String> {
    let cfg = state.config.read().expect("config lock poisoned").semantic_graph.clone();
    ensure_enabled(&cfg)?;
    let scope = resolve_scope(state, query.scope.as_deref())?;
    Ok(load_graph(state, &scope).map(|g| {
        view(
            &g,
            query.level,
            query.focus.as_deref(),
            query.include_stale.unwrap_or(true),
            compact,
        )
    }))
}

// ----------------------------------------------------------------------------
// Build
// ----------------------------------------------------------------------------

fn build_locks() -> &'static DashMap<String, Arc<tokio::sync::Mutex<()>>> {
    static LOCKS: OnceLock<DashMap<String, Arc<tokio::sync::Mutex<()>>>> = OnceLock::new();
    LOCKS.get_or_init(DashMap::new)
}

fn emit_progress(state: &HubState, scope: &str, phase: &str, done: u32, total: u32, message: Option<String>, graph: Option<SemanticGraph>) {
    state.emit(HubEvent::SemanticGraphUpdated(SemanticGraphProgress {
        scope: scope.to_string(),
        phase: phase.to_string(),
        done,
        total,
        message,
        graph,
    }));
}

fn static_params(cfg: &SemanticGraphConfig) -> StaticParams {
    StaticParams {
        max_l1_lines: cfg.max_l1_lines.max(20),
        utility_fan_in_threshold: cfg.utility_fan_in_threshold.max(2),
        language: cfg.language.clone(),
    }
}

fn l1_context(node: &SemanticNode, digest: Option<&L1Digest>) -> String {
    let mut out = String::new();
    if let Some(ev) = node.evidence.first() {
        out.push_str(&format!("location: @{}:{}-{}\n", ev.path, ev.start_line, ev.end_line));
    }
    if let Some(d) = digest {
        out.push_str("signatures:\n");
        for s in &d.signatures {
            out.push_str(&format!("- {s}\n"));
        }
        if let Some(doc) = &d.doc {
            out.push_str(&format!("doc: {doc}\n"));
        }
        if !d.calls_out.is_empty() {
            out.push_str(&format!("calls: {}\n", d.calls_out.join(", ")));
        }
        if !d.effects.is_empty() {
            out.push_str(&format!("side_effects: {}\n", d.effects.join(", ")));
        }
        if !node.collapsed_utils.is_empty() {
            out.push_str(&format!("uses_shared_utils: {}\n", node.collapsed_utils.join(", ")));
        }
        out.push_str("snippet:\n```\n");
        out.push_str(&d.snippet);
        out.push_str("```\n");
    }
    out
}

fn upper_context(node: &SemanticNode, by_id: &HashMap<String, SemanticNode>) -> String {
    let mut out = String::from("children:\n");
    for cid in &node.children_ids {
        if let Some(c) = by_id.get(cid) {
            out.push_str(&format!("- {}: {}\n", c.label, c.summary));
        }
    }
    let mut files: Vec<&str> = node.evidence.iter().map(|e| e.path.as_str()).collect();
    files.sort();
    files.dedup();
    if !files.is_empty() {
        out.push_str(&format!("files: {}\n", files.join(", ")));
    }
    out
}

struct LevelOutcome {
    used_workers: HashSet<String>,
    errors: Vec<String>,
}

/// Reconcile one level against the previous cache and summarize the changed nodes.
#[allow(clippy::too_many_arguments)]
async fn reconcile_level(
    state: &HubState,
    scope_key: &str,
    level: SemanticLevel,
    graph: &mut SemanticGraph,
    prev: Option<&SemanticGraph>,
    worker: Option<&WorkerView>,
    targets: Option<&HashSet<String>>,
    digests: &HashMap<String, L1Digest>,
    lang: &str,
) -> LevelOutcome {
    let mut outcome = LevelOutcome { used_workers: HashSet::new(), errors: Vec::new() };
    let prev_nodes: HashMap<&str, &SemanticNode> = prev
        .map(|g| g.nodes.iter().map(|n| (n.id.as_str(), n)).collect())
        .unwrap_or_default();
    let prev_edges: HashMap<&str, Option<String>> = prev
        .map(|g| g.edges.iter().map(|e| (e.id.as_str(), e.label.clone())).collect())
        .unwrap_or_default();

    let mut candidates: Vec<usize> = Vec::new();
    for (i, node) in graph.nodes.iter_mut().enumerate() {
        if node.level != level {
            continue;
        }
        match prev_nodes.get(node.id.as_str()) {
            Some(p) if p.content_hash == node.content_hash => {
                node.label = p.label.clone();
                node.summary = p.summary.clone();
                node.label_source = p.label_source.clone();
                node.is_stale = false;
            }
            Some(p) if targets.is_some_and(|t| !t.contains(&node.id)) || worker.is_none() => {
                // Changed but not refreshed now: keep the curated label and flag it stale.
                if p.label_source != "heuristic" {
                    node.label = p.label.clone();
                    node.summary = p.summary.clone();
                    node.label_source = p.label_source.clone();
                    node.is_stale = true;
                }
            }
            _ if targets.is_some_and(|t| !t.contains(&node.id)) || worker.is_none() => {}
            _ => candidates.push(i),
        }
    }

    // Edge labels at this level: keep previous labels when neither endpoint changed.
    let candidate_ids: HashSet<String> = candidates.iter().map(|&i| graph.nodes[i].id.clone()).collect();
    let mut edge_requests: Vec<usize> = Vec::new();
    for (ei, e) in graph.edges.iter_mut().enumerate() {
        if e.level != level || level == SemanticLevel::L1 {
            continue;
        }
        let touched = candidate_ids.contains(&e.source) || candidate_ids.contains(&e.target);
        match prev_edges.get(e.id.as_str()) {
            Some(Some(label)) if !touched => e.label = Some(label.clone()),
            _ if touched => edge_requests.push(ei),
            _ => {}
        }
    }

    let Some(worker) = worker else {
        return outcome;
    };
    if candidates.is_empty() {
        return outcome;
    }

    let by_id: HashMap<String, SemanticNode> = graph.nodes.iter().map(|n| (n.id.clone(), n.clone())).collect();
    let batch_size = if level == SemanticLevel::L1 { L1_BATCH } else { UPPER_BATCH };
    let batches: Vec<Vec<usize>> = candidates.chunks(batch_size).map(|c| c.to_vec()).collect();
    let total = candidates.len() as u32;

    let mut prompts: Vec<(Vec<usize>, String)> = Vec::new();
    let mut assigned_edges: HashSet<usize> = HashSet::new();
    for batch in &batches {
        let ids: HashSet<&str> = batch.iter().map(|&i| graph.nodes[i].id.as_str()).collect();
        let items: Vec<SummaryItem> = batch
            .iter()
            .map(|&i| {
                let node = &graph.nodes[i];
                let previous = prev_nodes
                    .get(node.id.as_str())
                    .filter(|p| p.label_source != "heuristic")
                    .map(|p| (p.label.clone(), p.summary.clone()));
                let context = if level == SemanticLevel::L1 {
                    l1_context(node, digests.get(&node.id))
                } else {
                    upper_context(node, &by_id)
                };
                SummaryItem {
                    id: node.id.clone(),
                    level,
                    heuristic_label: node.label.clone(),
                    previous,
                    context,
                }
            })
            .collect();
        let picked: Vec<usize> = edge_requests
            .iter()
            .copied()
            .filter(|ei| !assigned_edges.contains(ei))
            .filter(|&ei| {
                let e = &graph.edges[ei];
                ids.contains(e.source.as_str()) || ids.contains(e.target.as_str())
            })
            .take(12)
            .collect();
        assigned_edges.extend(picked.iter().copied());
        let edges: Vec<EdgeItem> = picked
            .into_iter()
            .map(|ei| {
                let e = &graph.edges[ei];
                EdgeItem {
                    id: e.id.clone(),
                    source_label: by_id.get(&e.source).map(|n| n.label.clone()).unwrap_or_default(),
                    target_label: by_id.get(&e.target).map(|n| n.label.clone()).unwrap_or_default(),
                    calls: e
                        .underlying_edges
                        .iter()
                        .take(4)
                        .map(|u| u.rsplit("->").next().unwrap_or(u).to_string())
                        .collect(),
                }
            })
            .collect();
        prompts.push((batch.clone(), summarizer::build_prompt(level, lang, &items, &edges)));
    }

    let concurrency = if matches!(worker.runner, WorkerRunnerConfig::OpenaiCompatible { .. }) { 4 } else { 2 };
    let mut done = 0u32;
    let mut results = stream::iter(prompts.into_iter().map(|(batch, prompt)| async move {
        (batch, summarizer::run_batch(state, worker, &prompt).await)
    }))
    .buffer_unordered(concurrency);

    let mut node_outputs: HashMap<String, (summarizer::NodeOutput, String)> = HashMap::new();
    let mut edge_outputs: HashMap<String, String> = HashMap::new();
    while let Some((batch, result)) = results.next().await {
        done += batch.len() as u32;
        match result {
            Ok((out, used)) => {
                outcome.used_workers.insert(used.clone());
                for n in out.nodes {
                    node_outputs.insert(n.id.clone(), (n, used.clone()));
                }
                for e in out.edges {
                    if let Some(l) = e.label.as_deref().and_then(heuristic::validate_label) {
                        edge_outputs.insert(e.id, l);
                    }
                }
            }
            Err(err) => outcome.errors.push(err),
        }
        emit_progress(
            state,
            scope_key,
            "summarizing",
            done,
            total,
            Some(format!("{level:?} {done}/{total}")),
            None,
        );
    }

    for &i in &candidates {
        let node = &mut graph.nodes[i];
        let prev_node = prev_nodes.get(node.id.as_str()).filter(|p| p.label_source != "heuristic");
        match node_outputs.remove(&node.id) {
            Some((out, used)) => {
                if !out.meaning_changed {
                    if let Some(p) = prev_node {
                        node.label = p.label.clone();
                        node.summary = p.summary.clone();
                        node.label_source = p.label_source.clone();
                        node.is_stale = false;
                        continue;
                    }
                }
                if let Some(label) = out.label.as_deref().and_then(heuristic::validate_label) {
                    node.label = label;
                }
                if let Some(summary) = out.summary.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    node.summary = summary.chars().take(MAX_SUMMARY_CHARS).collect();
                }
                node.label_source = format!("worker:{used}");
                node.is_stale = false;
            }
            None => {
                if let Some(p) = prev_node {
                    node.label = p.label.clone();
                    node.summary = p.summary.clone();
                    node.label_source = p.label_source.clone();
                    node.is_stale = true;
                }
            }
        }
    }
    for e in graph.edges.iter_mut() {
        if let Some(l) = edge_outputs.remove(&e.id) {
            e.label = Some(l);
        }
    }
    outcome
}

/// Include every ancestor of the requested nodes so a focused refresh also updates the
/// labels on the path from L1 up to L3.
pub(crate) fn expand_targets_with_ancestors(
    graph: &SemanticGraph,
    ids: &[String],
) -> HashSet<String> {
    let by_id: HashMap<&str, &SemanticNode> =
        graph.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let mut targets = HashSet::new();
    for id in ids {
        let mut current = by_id.get(id.as_str()).copied();
        while let Some(node) = current {
            if !targets.insert(node.id.clone()) {
                break;
            }
            current = node
                .parent_id
                .as_deref()
                .and_then(|parent| by_id.get(parent).copied());
        }
    }
    targets
}

/// Build (or incrementally refresh) the Semantic Tree Graph for a scope.
pub async fn build_semantic_graph(
    state: Arc<HubState>,
    req: SemanticBuildRequest,
) -> Result<SemanticGraph, String> {
    let cfg = state.config.read().expect("config lock poisoned").semantic_graph.clone();
    ensure_enabled(&cfg)?;
    let scope = resolve_scope(&state, req.scope.as_deref())?;
    let ws = state.workspace_root();

    let lock_key = format!("{}#{}", ws.display(), scope.key);
    let lock = build_locks()
        .entry(lock_key)
        .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
        .clone();
    let _guard = lock.lock().await;

    emit_progress(&state, &scope.key, "static", 0, 0, Some("Extracting L0 symbols".into()), None);
    let root = scope.root.clone();
    let opts = SymbolTableOptions {
        sub_dir: scope.sub_dir.clone(),
        only_files: None,
        max_files: MAX_SCOPE_FILES,
        include_tests: false,
    };
    let params = static_params(&cfg);
    let scope_key = scope.key.clone();
    let tree = tokio::task::spawn_blocking(move || {
        let table = treesitter::build_workspace_symbol_table(&root, &opts);
        static_tree::build_static_tree(&table, &scope_key, &params)
    })
    .await
    .map_err(|e| format!("Semantic static build failed: {e}"))?;

    let previous = if req.force.unwrap_or(false) {
        None
    } else {
        cache::load_scope(&ws, &scope.key)
    };
    let prev_graph = previous.as_ref().map(|c| &c.graph);

    // Labels are static (doc comments + symbol names) unless the caller explicitly asks
    // for a summarizer run. This keeps the default build free of LLM token cost.
    let resolution = if req.summarize.unwrap_or(false) {
        let mut r = summarizer::resolve(&state, &cfg);
        r.l1 = r.l1.filter(|w| summarizer::worker_runnable(w, &ws));
        r.upper = r.upper.filter(|w| summarizer::worker_runnable(w, &ws));
        r
    } else {
        summarizer::Resolution { l1: None, upper: None }
    };

    let mut graph = tree.graph;
    let targets: Option<HashSet<String>> = req
        .node_ids
        .as_ref()
        .map(|ids| expand_targets_with_ancestors(&graph, ids));
    let mut used: HashSet<String> = HashSet::new();
    let mut errors: Vec<String> = Vec::new();
    let lang = cfg.language.clone();

    for (level, worker) in [
        (SemanticLevel::L1, resolution.l1.as_ref()),
        (SemanticLevel::L2, resolution.upper.as_ref()),
        (SemanticLevel::L3, resolution.upper.as_ref()),
    ] {
        let out = reconcile_level(
            &state,
            &scope.key,
            level,
            &mut graph,
            prev_graph,
            worker,
            targets.as_ref(),
            &tree.digests,
            &lang,
        )
        .await;
        used.extend(out.used_workers);
        errors.extend(out.errors);
        // Parents hash their children's final summaries (Merkle early stop).
        static_tree::recompute_parent_hashes(&mut graph);
    }

    graph.summarizer = summarizer_label(&graph, &used, &resolution);
    graph.generated_at = chrono::Utc::now().to_rfc3339();

    let l1_members: BTreeMap<String, Vec<String>> = tree
        .digests
        .iter()
        .map(|(id, d)| (id.clone(), d.member_keys.clone()))
        .collect();
    cache::store_scope(
        &ws,
        &scope.key,
        CachedScope {
            graph: graph.clone(),
            symbol_hashes: tree.symbol_hashes,
            l1_members,
        },
    )?;

    let message = if errors.is_empty() {
        None
    } else {
        Some(format!("{} summarizer batch(es) failed; heuristic labels kept: {}", errors.len(), errors[0]))
    };
    emit_progress(&state, &scope.key, "done", 1, 1, message, Some(graph.clone()));
    Ok(graph)
}

fn summarizer_label(graph: &SemanticGraph, used: &HashSet<String>, resolution: &summarizer::Resolution) -> String {
    if let (Some(l1), Some(upper)) = (&resolution.l1, &resolution.upper) {
        if l1.id != upper.id && used.contains(&l1.id) && used.contains(&upper.id) {
            return format!("tiered:{}/{}", l1.id, upper.id);
        }
    }
    let mut used_sorted: Vec<&String> = used.iter().collect();
    used_sorted.sort();
    if let Some(first) = used_sorted.first() {
        return format!("worker:{first}");
    }
    // Nothing summarized in this run: describe where the kept labels came from.
    let mut sources: Vec<&str> = graph.nodes.iter().map(|n| n.label_source.as_str()).collect();
    sources.sort();
    if let Some(worker) = sources.iter().find(|s| s.starts_with("worker:")) {
        worker.to_string()
    } else if sources.contains(&"external") {
        "external".to_string()
    } else {
        "heuristic".to_string()
    }
}

// ----------------------------------------------------------------------------
// Expand (L1 → L0 BranchGraph)
// ----------------------------------------------------------------------------

pub async fn expand_semantic_node(
    state: Arc<HubState>,
    req: SemanticExpandRequest,
) -> Result<BranchGraph, String> {
    let scope = resolve_scope(&state, req.scope.as_deref())?;
    let graph = load_graph(&state, &scope)
        .ok_or_else(|| format!("No semantic graph cached for scope '{}'. Build it first.", scope.key))?;
    let by_id: HashMap<&str, &SemanticNode> = graph.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let node = by_id
        .get(req.node_id.as_str())
        .ok_or_else(|| format!("Semantic node not found: {}", req.node_id))?;

    // Collect L1 evidence beneath the node.
    let mut evidence = Vec::new();
    let mut stack = vec![*node];
    while let Some(n) = stack.pop() {
        if n.level == SemanticLevel::L1 {
            evidence.extend(n.evidence.iter().cloned());
        } else {
            for c in &n.children_ids {
                if let Some(child) = by_id.get(c.as_str()) {
                    stack.push(child);
                }
            }
        }
    }
    if evidence.is_empty() {
        return Err(format!("Semantic node has no evidence: {}", req.node_id));
    }
    let mut files: Vec<String> = evidence.iter().map(|e| e.path.clone()).collect();
    files.sort();
    files.dedup();

    let root = scope.root.clone();
    let opts = SymbolTableOptions {
        sub_dir: None,
        only_files: Some(files),
        max_files: MAX_SCOPE_FILES,
        include_tests: true,
    };
    let table = tokio::task::spawn_blocking(move || treesitter::build_workspace_symbol_table(&root, &opts))
        .await
        .map_err(|e| format!("Expand failed: {e}"))?;

    // Map evidence to current symbols: exact id first, then (path, name).
    let mut index: Vec<Option<usize>> = Vec::new();
    for ev in &evidence {
        let name = ev.symbol_name.rsplit('.').next().unwrap_or(&ev.symbol_name);
        let found = table
            .symbols
            .iter()
            .position(|s| s.id == ev.symbol_id)
            .or_else(|| table.symbols.iter().position(|s| s.path == ev.path && s.name == name));
        index.push(found);
    }
    let members: HashSet<usize> = index.iter().flatten().copied().collect();
    let root_idx = index.iter().flatten().next().copied();

    let mut nodes = Vec::new();
    let mut seen = HashSet::new();
    for (ev, idx) in evidence.iter().zip(&index) {
        let (id, label, kind, path, start, end) = match idx {
            Some(i) => {
                let s = &table.symbols[*i];
                (s.id.clone(), s.name.clone(), s.kind.clone(), s.path.clone(), s.start_line, s.end_line)
            }
            None => (
                ev.symbol_id.clone(),
                ev.symbol_name.clone(),
                "symbol".to_string(),
                ev.path.clone(),
                ev.start_line,
                ev.end_line,
            ),
        };
        if !seen.insert(id.clone()) {
            continue;
        }
        let is_root = match root_idx {
            Some(r) => *idx == Some(r),
            None => nodes.is_empty(),
        };
        nodes.push(BranchNode {
            is_root,
            id,
            label,
            kind,
            path,
            start_line: start,
            end_line: end,
            node_type: Some("code".to_string()),
            arch_status: None,
        });
    }
    let mut edges = Vec::new();
    let mut edge_seen = HashSet::new();
    for r in &table.relations {
        if members.contains(&r.source) && members.contains(&r.target) {
            let id = r.branch_edge_id(&table.symbols);
            if edge_seen.insert(id.clone()) {
                edges.push(BranchEdge {
                    id,
                    source: table.symbols[r.source].id.clone(),
                    target: table.symbols[r.target].id.clone(),
                    relation: r.relation.to_string(),
                });
            }
        }
    }
    let root_node = nodes.iter().find(|n| n.is_root).or(nodes.first());
    Ok(BranchGraph {
        root_symbol: root_node.map(|n| n.label.clone()).unwrap_or_default(),
        path: root_node.map(|n| n.path.clone()).unwrap_or_default(),
        depth: 1,
        source: "semantic".to_string(),
        nodes,
        edges,
    })
}

// ----------------------------------------------------------------------------
// Delegate mode: external (MCP client) labels
// ----------------------------------------------------------------------------

pub fn save_external_labels(state: &HubState, req: SaveLabelsRequest) -> Result<SaveLabelsResult, String> {
    let scope = resolve_scope(state, req.scope.as_deref())?;
    let ws = state.workspace_root();
    let mut result: Option<SaveLabelsResult> = None;
    let scope_key = scope.key.clone();
    cache::update_scopes(&ws, |key, entry| {
        if key != scope_key {
            return false;
        }
        let graph = &mut entry.graph;
        let symbol_hashes = &entry.symbol_hashes;
        let l1_members = &entry.l1_members;
        let mut applied = 0u32;
        let mut rejected = Vec::new();
        let mut labeled_parents: Vec<String> = Vec::new();
        for input in &req.labels {
            let Some(node) = graph.nodes.iter_mut().find(|n| n.id == input.node_id) else {
                rejected.push(RejectedLabel { id: input.node_id.clone(), reason: "unknown node_id".into() });
                continue;
            };
            let label = match input.label.as_deref() {
                Some(raw) => match heuristic::validate_label(raw) {
                    Some(l) => Some(l),
                    None => {
                        rejected.push(RejectedLabel {
                            id: input.node_id.clone(),
                            reason: format!(
                                "label must be a specific verb+object phrase of at most {} characters and must not be vague (e.g. 기타 처리, 핵심 로직)",
                                heuristic::LABEL_MAX_CHARS
                            ),
                        });
                        continue;
                    }
                },
                None => None,
            };
            let summary = input.summary.as_deref().map(str::trim).filter(|s| !s.is_empty());
            if label.is_none() && summary.is_none() {
                rejected.push(RejectedLabel { id: input.node_id.clone(), reason: "empty label and summary".into() });
                continue;
            }
            if let Some(l) = label {
                node.label = l;
            }
            if let Some(s) = summary {
                node.summary = s.chars().take(MAX_SUMMARY_CHARS).collect();
            }
            node.label_source = "external".to_string();
            node.is_stale = false;
            if node.level == SemanticLevel::L1 {
                // The label describes the code as it is now: adopt the current leaf hash
                // (kept fresh by the watcher) so the next build does not flag it stale again.
                if let Some(members) = l1_members.get(&node.id) {
                    node.content_hash = static_tree::l1_hash(members.iter().map(|k| {
                        (k.as_str(), symbol_hashes.get(k).map(String::as_str).unwrap_or("deleted"))
                    }));
                }
            } else {
                labeled_parents.push(node.id.clone());
            }
            applied += 1;
        }
        for input in &req.edge_labels {
            match (
                graph.edges.iter_mut().find(|e| e.id == input.edge_id),
                heuristic::validate_label(&input.label),
            ) {
                (Some(e), Some(l)) => {
                    e.label = Some(l);
                    applied += 1;
                }
                (None, _) => rejected.push(RejectedLabel { id: input.edge_id.clone(), reason: "unknown edge_id".into() }),
                (_, None) => rejected.push(RejectedLabel { id: input.edge_id.clone(), reason: "invalid edge label".into() }),
            }
        }
        // Parents labeled now reflect their current children: refresh their Merkle hashes so the
        // next build does not re-summarize them. Unlabeled parents keep old hashes (stay pending).
        for level in [SemanticLevel::L2, SemanticLevel::L3] {
            let updates: Vec<(usize, String)> = graph
                .nodes
                .iter()
                .enumerate()
                .filter(|(_, n)| n.level == level && labeled_parents.contains(&n.id))
                .map(|(i, n)| (i, static_tree::parent_hash(n, graph)))
                .collect();
            for (i, h) in updates {
                graph.nodes[i].content_hash = h;
            }
        }
        if applied > 0 && graph.summarizer == "heuristic" {
            graph.summarizer = "external".to_string();
        }
        result = Some(SaveLabelsResult {
            scope: key.to_string(),
            applied,
            rejected,
            graph: graph.clone(),
        });
        applied > 0
    })?;
    let out = result.ok_or_else(|| format!("No semantic graph cached for scope '{}'. Build it first.", scope.key))?;
    if out.applied > 0 {
        emit_progress(state, &scope.key, "done", 1, 1, Some("external labels saved".into()), Some(out.graph.clone()));
    }
    Ok(out)
}

// ----------------------------------------------------------------------------
// pine_brief integration
// ----------------------------------------------------------------------------

fn tokenize(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric() && c != '_')
        .flat_map(|w| {
            let mut parts = heuristic::words(w);
            parts.push(w.to_lowercase());
            parts
        })
        .filter(|w| w.chars().count() >= 3)
        .collect()
}

/// Select relevant L2/L1 summaries for a briefing from the cached workspace graph (no build).
pub fn brief_entries(
    state: &HubState,
    task: &str,
    focus_paths: &[String],
    pointer_paths: &[String],
) -> Vec<SemanticBriefEntry> {
    let Some(graph) = cache::load_scope(&state.workspace_root(), "workspace").map(|c| c.graph) else {
        return Vec::new();
    };
    let keywords: HashSet<String> = tokenize(task).into_iter().collect();
    let mut scored: Vec<(u32, &SemanticNode)> = graph
        .nodes
        .iter()
        .filter(|n| n.level == SemanticLevel::L1)
        .filter_map(|n| {
            let mut score = 0u32;
            if n.evidence.iter().any(|e| focus_paths.contains(&e.path)) {
                score += 3;
            }
            if n.evidence.iter().any(|e| pointer_paths.contains(&e.path)) {
                score += 2;
            }
            let hay = format!(
                "{} {} {}",
                n.label,
                n.summary,
                n.evidence.iter().map(|e| e.symbol_name.as_str()).collect::<Vec<_>>().join(" ")
            )
            .to_lowercase();
            let hay_tokens: HashSet<String> = tokenize(&hay).into_iter().collect();
            score += keywords.iter().filter(|k| hay_tokens.contains(*k)).count() as u32;
            (score > 0).then_some((score, n))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));
    let top_l1: Vec<&SemanticNode> = scored.into_iter().take(4).map(|(_, n)| n).collect();
    let by_id: HashMap<&str, &SemanticNode> = graph.nodes.iter().map(|n| (n.id.as_str(), n)).collect();

    let to_entry = |n: &SemanticNode| SemanticBriefEntry {
        node_id: n.id.clone(),
        level: n.level,
        label: n.label.clone(),
        summary: n.summary.clone(),
        evidence: n
            .evidence
            .iter()
            .take(3)
            .map(|e| format!("@{}:{}-{}", e.path, e.start_line, e.end_line))
            .collect(),
        is_stale: n.is_stale,
    };
    let mut entries = Vec::new();
    let mut seen = HashSet::new();
    for n in &top_l1 {
        if let Some(parent) = n.parent_id.as_deref().and_then(|p| by_id.get(p)) {
            if seen.insert(parent.id.clone()) {
                entries.push(to_entry(parent));
            }
        }
    }
    for n in top_l1 {
        if seen.insert(n.id.clone()) {
            entries.push(to_entry(n));
        }
    }
    entries.truncate(6);
    entries
}

/// Render brief entries as a compact text block for worker prompts.
pub fn format_brief_entries(entries: &[SemanticBriefEntry]) -> Option<String> {
    if entries.is_empty() {
        return None;
    }
    let lines: Vec<String> = entries
        .iter()
        .map(|e| {
            let stale = if e.is_stale { " [STALE]" } else { "" };
            let ev = e.evidence.first().map(|s| format!(" {s}")).unwrap_or_default();
            format!("- [{:?}] {}{stale}: {}{ev}", e.level, e.label, e.summary)
        })
        .collect();
    Some(format!("Semantic Map:\n{}", lines.join("\n")))
}

// ----------------------------------------------------------------------------
// Watcher integration (stale marking + optional auto refresh)
// ----------------------------------------------------------------------------

fn refresh_generations() -> &'static DashMap<String, Arc<AtomicU64>> {
    static GEN: OnceLock<DashMap<String, Arc<AtomicU64>>> = OnceLock::new();
    GEN.get_or_init(DashMap::new)
}

/// Called on file save: recompute leaf hashes for symbols in `norm_path` and flag changed L1 nodes
/// as stale. Parents are never touched here (Merkle early stop happens at re-summary time).
pub fn on_file_saved(state: Arc<HubState>, norm_path: &str) {
    let cfg = state.config.read().expect("config lock poisoned").semantic_graph.clone();
    if !cfg.enabled || SourceLang::from_path(norm_path).is_none() {
        return;
    }
    let ws = state.workspace_root();
    if !cache::cache_path(&ws).exists() {
        return;
    }
    let table = treesitter::build_workspace_symbol_table(
        &ws,
        &SymbolTableOptions {
            sub_dir: None,
            only_files: Some(vec![norm_path.to_string()]),
            max_files: 1,
            include_tests: false,
        },
    );
    let prefix = format!("{norm_path}::");
    let fresh: BTreeMap<String, String> = table
        .symbols
        .iter()
        .map(|s| (s.key.clone(), sha256_hex(s.normalized_body.as_bytes())))
        .collect();

    let mut updated: Vec<(String, SemanticGraph)> = Vec::new();
    let changed = cache::update_scopes(&ws, |scope, entry| {
        if scope.starts_with("worktree:") {
            return false;
        }
        if let Some(dir) = scope.strip_prefix("dir:") {
            if !norm_path.starts_with(&format!("{dir}/")) {
                return false;
            }
        }
        let had_file = entry.symbol_hashes.keys().any(|k| k.starts_with(&prefix));
        if !had_file && fresh.is_empty() {
            return false;
        }
        entry.symbol_hashes.retain(|k, _| !k.starts_with(&prefix));
        entry.symbol_hashes.extend(fresh.iter().map(|(k, v)| (k.clone(), v.clone())));
        let mut dirty = had_file || !fresh.is_empty();
        for node in entry.graph.nodes.iter_mut().filter(|n| n.level == SemanticLevel::L1) {
            let Some(members) = entry.l1_members.get(&node.id) else {
                continue;
            };
            if !members.iter().any(|k| k.starts_with(&prefix)) {
                continue;
            }
            let hash = static_tree::l1_hash(members.iter().map(|k| {
                (k.as_str(), entry.symbol_hashes.get(k).map(String::as_str).unwrap_or("deleted"))
            }));
            let stale = hash != node.content_hash;
            if stale != node.is_stale {
                node.is_stale = stale;
                dirty = true;
            }
        }
        if dirty {
            updated.push((scope.to_string(), entry.graph.clone()));
        }
        dirty
    });
    if changed.is_err() {
        return;
    }
    for (scope, graph) in updated {
        let stale_count = graph.nodes.iter().filter(|n| n.is_stale).count() as u32;
        emit_progress(&state, &scope, "stale", stale_count, graph.nodes.len() as u32, Some(format!("{norm_path} changed")), Some(graph));
        if cfg.auto_refresh_on_save && stale_count > 0 {
            schedule_refresh(state.clone(), scope);
        }
    }
}

fn schedule_refresh(state: Arc<HubState>, scope: String) {
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return;
    };
    let key = format!("{}#{scope}", state.workspace_root().display());
    let gen = refresh_generations()
        .entry(key)
        .or_insert_with(|| Arc::new(AtomicU64::new(0)))
        .clone();
    let my_gen = gen.fetch_add(1, Ordering::SeqCst) + 1;
    handle.spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(AUTO_REFRESH_DEBOUNCE_MS)).await;
        if gen.load(Ordering::SeqCst) != my_gen {
            return;
        }
        let _ = build_semantic_graph(
            state,
            SemanticBuildRequest { scope: Some(scope), ..Default::default() },
        )
        .await;
    });
}

#[cfg(test)]
mod tests;
