use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use uuid::Uuid;

use super::static_tree::{build_static_tree, StaticParams};
use super::*;
use crate::branch::treesitter::build_workspace_symbol_table;
use crate::models::{
    ModelPreset, PineburstConfig, SemanticGraphConfig, WorkerConfig, WorkerPoolConfig,
    WorkerRunnerConfig, WorkerTier,
};

struct TempWorkspace {
    root: PathBuf,
}

impl TempWorkspace {
    fn new(label: &str) -> Self {
        let root = std::env::temp_dir().join(format!("pineburst_sem_{label}_{}", Uuid::new_v4()));
        fs::create_dir_all(&root).expect("create temp workspace");
        Self { root }
    }

    fn write(&self, rel: &str, content: &str) {
        let path = self.root.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent dirs");
        }
        fs::write(path, content).expect("write test file");
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn static_tree_for(ws: &TempWorkspace, params: StaticParams) -> super::static_tree::StaticTree {
    let table = build_workspace_symbol_table(&ws.root, &SymbolTableOptions::default());
    build_static_tree(&table, "workspace", &params)
}

fn l1_containing<'a>(graph: &'a SemanticGraph, symbol: &str) -> Option<&'a SemanticNode> {
    graph.nodes.iter().find(|n| {
        n.level == SemanticLevel::L1
            && n.evidence
                .iter()
                .any(|e| e.symbol_name == symbol || e.symbol_name.ends_with(&format!(".{symbol}")))
    })
}

fn enabled_state(ws: &TempWorkspace, workers: Vec<WorkerConfig>) -> Arc<HubState> {
    let config = PineburstConfig {
        semantic_graph: SemanticGraphConfig {
            enabled: true,
            ..Default::default()
        },
        worker_pool: WorkerPoolConfig {
            enabled: true,
            models: Vec::new(),
            ephemeral: Default::default(),
            default_verify_cmd: None,
            workers,
        },
        ..Default::default()
    };
    let state = Arc::new(HubState::new_with_registry_opts(
        ws.root.clone(),
        0,
        config,
        false,
    ));
    crate::worker_pool::sync_workers_from_config(&state);
    state
}

#[test]
fn dominator_absorption_keeps_shared_helpers_separate() {
    let ws = TempWorkspace::new("dominator");
    ws.write(
        "src/lib.rs",
        r#"
pub fn entry() {
    helper_a();
    helper_b();
    shared();
}

fn helper_a() {
    leaf();
}

fn leaf() {}

fn helper_b() {}

pub fn other() {
    shared();
}

pub fn shared() {}
"#,
    );
    let tree = static_tree_for(&ws, StaticParams::default());
    let g = &tree.graph;
    let entry = l1_containing(g, "entry").expect("entry L1");
    let names: HashSet<&str> = entry.evidence.iter().map(|e| e.symbol_name.as_str()).collect();
    assert!(names.contains("helper_a") && names.contains("helper_b") && names.contains("leaf"), "{names:?}");
    assert!(!names.contains("shared"), "multi-caller helper must not be absorbed");
    assert_ne!(l1_containing(g, "shared").unwrap().id, entry.id);
    assert_ne!(l1_containing(g, "other").unwrap().id, entry.id);
    // Every L1 has a parent L2 and every L2 a parent L3.
    for n in &g.nodes {
        if n.level != SemanticLevel::L3 {
            assert!(n.parent_id.is_some(), "{} lacks parent", n.id);
        }
        assert!(!n.content_hash.is_empty());
    }
}

#[test]
fn chain_merge_and_utility_collapse() {
    let ws = TempWorkspace::new("chain_util");
    ws.write(
        "src/chain.rs",
        r#"
pub fn step_one() {
    step_two();
}
pub fn step_two() {
    step_three();
}
pub fn step_three() {}
"#,
    );
    let mut callers = String::new();
    for i in 0..6 {
        callers.push_str(&format!("pub fn caller_{i}(s: &str) -> String {{ trim_label(s) }}\n"));
    }
    callers.push_str("pub fn trim_label(s: &str) -> String { s.trim().to_string() }\n");
    ws.write("src/util.rs", &callers);

    let tree = static_tree_for(&ws, StaticParams::default());
    let g = &tree.graph;
    let one = l1_containing(g, "step_one").unwrap();
    assert!(one.evidence.iter().any(|e| e.symbol_name == "step_three"), "1:1 short chain must merge");

    assert!(g.utilities.iter().any(|u| u.evidence.symbol_name == "trim_label" && u.fan_in == 6));
    assert!(l1_containing(g, "trim_label").is_none(), "collapsed util must not be an L1 member");
    let caller = l1_containing(g, "caller_0").unwrap();
    assert!(caller.collapsed_utils.contains(&"trim_label".to_string()));
}

#[test]
fn oversized_l1_with_mixed_side_effects_is_split() {
    let ws = TempWorkspace::new("split");
    ws.write(
        "src/sync.rs",
        r#"
pub fn sync_all() {
    write_snapshot();
    push_remote();
}

fn write_snapshot() {
    let _ = std::fs::write("a", "b");
    let _ = std::fs::write("c", "d");
    let _ = std::fs::write("e", "f");
}

fn push_remote() {
    let client = reqwest::Client::new();
    let _ = client;
    let _ = 1;
    let _ = 2;
}
"#,
    );
    let tree = static_tree_for(
        &ws,
        StaticParams {
            max_l1_lines: 8,
            ..Default::default()
        },
    );
    let g = &tree.graph;
    let a = l1_containing(g, "write_snapshot").unwrap();
    let b = l1_containing(g, "push_remote").unwrap();
    assert_ne!(a.id, b.id, "fs and network helpers must split into separate L1 nodes");
    assert!(a.id.contains('#') || b.id.contains('#'));
}

#[test]
fn clustering_respects_group_sizes_and_rolls_up_edges() {
    let ws = TempWorkspace::new("cluster");
    // 4 modules × 5 public functions; each module is an internal ring; one cross-module call.
    for m in 0..4 {
        let mut src = String::new();
        for f in 0..5 {
            let next = (f + 1) % 5;
            let other = (f + 2) % 5;
            src.push_str(&format!(
                "pub fn m{m}_f{f}() {{\n    m{m}_f{next}();\n    m{m}_f{other}();\n}}\n"
            ));
        }
        if m == 0 {
            // Anchored in module 0 (called by and calling m0) with one call into module 1.
            src.push_str("pub fn m0_entry() {\n    m0_bridge();\n    m0_f0();\n}\n");
            src.push_str(
                "pub fn m0_bridge() {\n    m0_f1();\n    m0_f2();\n    m0_f3();\n    m1_f0();\n}\n",
            );
        }
        ws.write(&format!("src/mod{m}/core.rs"), &src);
    }
    let tree = static_tree_for(&ws, StaticParams::default());
    let g = &tree.graph;
    let l1 = g.nodes.iter().filter(|n| n.level == SemanticLevel::L1).count();
    assert!(l1 >= 20, "expected ≥20 L1 nodes, got {l1}");
    let l2: Vec<&SemanticNode> = g.nodes.iter().filter(|n| n.level == SemanticLevel::L2).collect();
    assert!(l2.len() >= 3);
    for n in &l2 {
        assert!(n.children_ids.len() <= 7, "L2 {} too large: {}", n.id, n.children_ids.len());
    }
    let l3 = g.nodes.iter().filter(|n| n.level == SemanticLevel::L3).count();
    assert!((1..=8).contains(&l3));
    // Roll-up: the bridge call crosses L2 boundaries and is aggregated with a weight.
    let up = g
        .edges
        .iter()
        .filter(|e| e.level == SemanticLevel::L2)
        .find(|e| e.underlying_edges.iter().any(|u| u.contains("m0_bridge")))
        .expect("rolled-up L2 edge from the bridge");
    assert!(up.weight >= 1);
    assert_ne!(
        g.nodes.iter().find(|n| n.id == up.source).unwrap().id,
        g.nodes.iter().find(|n| n.id == up.target).unwrap().id
    );
    assert!(up.label.is_some());
    // Evidence grounding: every L1 evidence id is a BranchNode-style id.
    for n in g.nodes.iter().filter(|n| n.level == SemanticLevel::L1) {
        assert!(!n.evidence.is_empty());
        for e in &n.evidence {
            assert!(e.symbol_id.starts_with(&format!("{}::", e.path)));
        }
    }
}

#[test]
fn l1_hash_ignores_comments_and_whitespace() {
    let ws = TempWorkspace::new("hash_norm");
    ws.write("src/a.rs", "pub fn alpha() {\n    let x = 1;\n}\n");
    let h1 = l1_containing(&static_tree_for(&ws, StaticParams::default()).graph, "alpha")
        .unwrap()
        .content_hash
        .clone();
    ws.write("src/a.rs", "pub fn alpha() {\n    // note\n    let   x = 1; /* c */\n}\n");
    let h2 = l1_containing(&static_tree_for(&ws, StaticParams::default()).graph, "alpha")
        .unwrap()
        .content_hash
        .clone();
    assert_eq!(h1, h2);
    ws.write("src/a.rs", "pub fn alpha() {\n    let x = 2;\n}\n");
    let h3 = l1_containing(&static_tree_for(&ws, StaticParams::default()).graph, "alpha")
        .unwrap()
        .content_hash
        .clone();
    assert_ne!(h1, h3);
}

#[tokio::test]
async fn disabled_by_default() {
    let ws = TempWorkspace::new("disabled");
    let state = Arc::new(HubState::new(ws.root.clone(), 0, PineburstConfig::default()));
    let err = build_semantic_graph(state, SemanticBuildRequest::default()).await.unwrap_err();
    assert!(err.contains("semantic_graph.enabled"));
}

#[tokio::test]
async fn heuristic_build_cache_stale_and_external_labels() {
    let ws = TempWorkspace::new("cache");
    ws.write(
        "src/config.rs",
        "pub fn load_config() -> u32 {\n    parse_value()\n}\nfn parse_value() -> u32 {\n    1\n}\npub fn save_config() {}\n",
    );
    let state = enabled_state(&ws, Vec::new());

    let g1 = build_semantic_graph(state.clone(), SemanticBuildRequest::default()).await.unwrap();
    assert_eq!(g1.summarizer, "heuristic");
    assert!(cache::cache_path(&ws.root).exists());
    let load = l1_containing(&g1, "load_config").unwrap().clone();
    assert!(!load.is_stale);

    // Delegate mode: external labels (banned one rejected).
    let saved = save_external_labels(
        &state,
        SaveLabelsRequest {
            scope: None,
            labels: vec![
                ExternalNodeLabel {
                    node_id: load.id.clone(),
                    label: Some("설정값 파싱 후 반환".into()),
                    summary: Some("설정 파일 값을 파싱해 u32로 반환한다.".into()),
                },
                ExternalNodeLabel {
                    node_id: load.id.clone(),
                    label: Some("기타 처리".into()),
                    summary: None,
                },
            ],
            edge_labels: Vec::new(),
        },
    )
    .unwrap();
    assert_eq!(saved.applied, 1);
    assert_eq!(saved.rejected.len(), 1);
    assert_eq!(saved.graph.summarizer, "external");

    // Unchanged rebuild keeps the external label.
    let g2 = build_semantic_graph(state.clone(), SemanticBuildRequest::default()).await.unwrap();
    let load2 = l1_containing(&g2, "load_config").unwrap();
    assert_eq!(load2.label, "설정값 파싱 후 반환");
    assert_eq!(load2.label_source, "external");

    // Code change → watcher marks only the affected L1 stale.
    ws.write(
        "src/config.rs",
        "pub fn load_config() -> u32 {\n    parse_value() + 1\n}\nfn parse_value() -> u32 {\n    1\n}\npub fn save_config() {}\n",
    );
    on_file_saved(state.clone(), "src/config.rs");
    let cached = load_graph(&state, &resolve_scope(&state, None).unwrap()).unwrap();
    assert!(l1_containing(&cached, "load_config").unwrap().is_stale);
    assert!(!l1_containing(&cached, "save_config").unwrap().is_stale);

    // Rebuild without a worker keeps the curated label but leaves it stale for a refresh.
    let g3 = build_semantic_graph(state.clone(), SemanticBuildRequest::default()).await.unwrap();
    let load3 = l1_containing(&g3, "load_config").unwrap();
    assert!(load3.is_stale);
    assert_eq!(load3.label, "설정값 파싱 후 반환");

    // Delegate mode after a code change: an external relabel adopts the current hash, so the
    // next build keeps it fresh instead of flagging it stale again.
    save_external_labels(
        &state,
        SaveLabelsRequest {
            scope: None,
            labels: vec![ExternalNodeLabel {
                node_id: load3.id.clone(),
                label: Some("설정값 +1 반환".into()),
                summary: Some("파싱한 설정값에 1을 더해 반환한다.".into()),
            }],
            edge_labels: Vec::new(),
        },
    )
    .unwrap();
    let g4 = build_semantic_graph(state.clone(), SemanticBuildRequest::default()).await.unwrap();
    let load4 = l1_containing(&g4, "load_config").unwrap();
    assert!(!load4.is_stale);
    assert_eq!(load4.label, "설정값 +1 반환");

    // View filtering: L2 view excludes L1 nodes; focus pulls in children.
    let v = view(&g3, Some(SemanticLevel::L2), None, true, true);
    assert!(v.nodes.iter().all(|n| n.level != SemanticLevel::L1));
    let l2_id = load3.parent_id.clone().unwrap();
    let focused = view(&g3, Some(SemanticLevel::L2), Some(&l2_id), true, true);
    assert!(focused.nodes.iter().any(|n| n.id == load3.id));

    // Expand returns the L0 symbol graph for the L1 node.
    let branch = expand_semantic_node(
        state.clone(),
        SemanticExpandRequest { scope: None, node_id: load3.id.clone() },
    )
    .await
    .unwrap();
    assert!(branch.nodes.iter().any(|n| n.label == "load_config" && n.is_root));
    assert!(branch.nodes.iter().any(|n| n.label == "parse_value"));
    assert!(branch.edges.iter().any(|e| e.relation == "calls"));

    // Brief integration finds the node by keyword.
    let entries = brief_entries(&state, "fix load config parsing", &[], &[]);
    assert!(entries.iter().any(|e| e.node_id == load3.id));
    assert!(entries.iter().any(|e| e.level == SemanticLevel::L2));
    assert!(format_brief_entries(&entries).unwrap().starts_with("Semantic Map:"));
}

// ---------------------------------------------------------------------------
// Mock OpenAI-compatible summarizer: verifies worker labels and Merkle early stop.
// ---------------------------------------------------------------------------

#[derive(Default)]
struct MockCounters {
    requests: AtomicU32,
    l2_items: AtomicU32,
}

async fn spawn_mock_llm(counters: Arc<MockCounters>) -> String {
    use axum::{routing::post, Json, Router};
    let app = Router::new().route(
        "/v1/chat/completions",
        post(move |Json(body): Json<serde_json::Value>| {
            let counters = counters.clone();
            async move {
                counters.requests.fetch_add(1, Ordering::SeqCst);
                let prompt = body["messages"][1]["content"].as_str().unwrap_or("").to_string();
                let is_upper = prompt.contains("L2 feature blocks") || prompt.contains("L3 areas");
                let mut nodes = Vec::new();
                let mut current: Option<String> = None;
                let mut has_prev = false;
                let flush = |id: &Option<String>, has_prev: bool, nodes: &mut Vec<serde_json::Value>| {
                    if let Some(id) = id {
                        let n = nodes.len();
                        nodes.push(serde_json::json!({
                            "id": id,
                            "label": format!("작업{n} 결과 반환"),
                            "summary": "입력을 받아 결과를 반환한다.",
                            "meaning_changed": !has_prev,
                        }));
                    }
                };
                for line in prompt.lines() {
                    if let Some(id) = line.strip_prefix("### id: ") {
                        flush(&current, has_prev, &mut nodes);
                        current = Some(id.trim().to_string());
                        has_prev = false;
                    } else if line.starts_with("previous:") {
                        has_prev = true;
                    }
                }
                flush(&current, has_prev, &mut nodes);
                if is_upper {
                    counters.l2_items.fetch_add(nodes.len() as u32, Ordering::SeqCst);
                }
                let content = serde_json::json!({"nodes": nodes, "edges": []}).to_string();
                Json(serde_json::json!({"choices": [{"message": {"content": content}}]}))
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    format!("http://{addr}/v1")
}

fn fast_http_worker(base_url: String) -> WorkerConfig {
    WorkerConfig {
        id: "local-fast".into(),
        display_name: "Local Fast".into(),
        role: "Summarizer".into(),
        fruit_icon: None,
        enabled: true,
        auto_worktree: false,
        fallback_worker_id: None,
        tier: Some(WorkerTier::Fast),
        model_family: None,
        verify_cmd: None,
        max_verify_retries: 0,
        max_diff_lines: None,
        model_id: None,
        runner: Some(WorkerRunnerConfig::OpenaiCompatible {
            base_url,
            model: "mock".into(),
            api_key_env: None,
            system_prompt: None,
        }),
    }
}

#[tokio::test]
async fn worker_summaries_and_merkle_early_stop() {
    let counters = Arc::new(MockCounters::default());
    let base_url = spawn_mock_llm(counters.clone()).await;
    let ws = TempWorkspace::new("worker");
    ws.write(
        "src/pool.rs",
        "pub fn pick_worker() -> u32 {\n    7\n}\npub fn run_job() {\n    let _ = pick_worker();\n}\npub fn stop_job() {}\n",
    );
    let worker = fast_http_worker(base_url);
    let state = enabled_state(&ws, vec![worker]);
    let summarize = || SemanticBuildRequest {
        summarize: Some(true),
        ..Default::default()
    };

    let g1 = build_semantic_graph(state.clone(), summarize()).await.unwrap();
    assert_eq!(g1.summarizer, "worker:local-fast");
    let pick = l1_containing(&g1, "pick_worker").unwrap().clone();
    assert_eq!(pick.label_source, "worker:local-fast");
    assert!(pick.label.ends_with("결과 반환"));
    assert!(counters.l2_items.load(Ordering::SeqCst) > 0);

    // Unchanged rebuild: everything reused from cache, no requests.
    let before = counters.requests.load(Ordering::SeqCst);
    build_semantic_graph(state.clone(), summarize()).await.unwrap();
    assert_eq!(counters.requests.load(Ordering::SeqCst), before);

    // Refactor-only change: L1 is re-summarized, mock answers meaning_changed=false →
    // label kept, parent hashes unchanged → no L2/L3 re-summary (early stop).
    ws.write(
        "src/pool.rs",
        "pub fn pick_worker() -> u32 {\n    3 + 4\n}\npub fn run_job() {\n    let _ = pick_worker();\n}\npub fn stop_job() {}\n",
    );
    let l2_before = counters.l2_items.load(Ordering::SeqCst);
    let g3 = build_semantic_graph(state.clone(), summarize()).await.unwrap();
    assert!(counters.requests.load(Ordering::SeqCst) > before, "changed L1 must be re-summarized");
    let pick3 = l1_containing(&g3, "pick_worker").unwrap();
    assert_eq!(pick3.label, pick.label);
    assert!(!pick3.is_stale);
    assert_eq!(counters.l2_items.load(Ordering::SeqCst), l2_before, "parents must not be re-summarized");
}

#[tokio::test]
async fn semantic_resolver_uses_model_preset() {
    let ws = TempWorkspace::new("model-resolve");
    let mut cfg = PineburstConfig {
        semantic_graph: SemanticGraphConfig {
            enabled: true,
            model_id: Some("semantic-model".to_string()),
            ..Default::default()
        },
        ..Default::default()
    };
    cfg.worker_pool.models = vec![ModelPreset {
        id: "semantic-model".to_string(),
        display_name: "Semantic Model".to_string(),
        runner: WorkerRunnerConfig::Cli {
            command: "echo".to_string(),
            args: Vec::new(),
            cwd: None,
        },
        default_tier: WorkerTier::Fast,
        model_family: Some("local".to_string()),
        verify_cmd: None,
        max_verify_retries: 0,
        enabled: true,
    }];
    let state = Arc::new(HubState::new_with_registry_opts(
        ws.root.clone(),
        0,
        cfg,
        false,
    ));
    let semantic_cfg = state
        .config
        .read()
        .expect("config")
        .semantic_graph
        .clone();
    let resolution = super::summarizer::resolve(&state, &semantic_cfg);
    let view = resolution.l1.expect("model preset view");
    assert_eq!(view.id, "model:semantic-model");
    assert_eq!(view.model_id.as_deref(), Some("semantic-model"));
    assert!(view.enabled);
}

#[tokio::test]
async fn default_build_is_static_even_with_worker() {
    let counters = Arc::new(MockCounters::default());
    let base_url = spawn_mock_llm(counters.clone()).await;
    let ws = TempWorkspace::new("static-default");
    ws.write("src/lib.rs", "pub fn load() -> u32 {\n    1\n}\n");
    let state = enabled_state(&ws, vec![fast_http_worker(base_url)]);

    let graph = build_semantic_graph(state, SemanticBuildRequest::default())
        .await
        .unwrap();
    assert_eq!(graph.summarizer, "heuristic");
    assert_eq!(
        counters.requests.load(Ordering::SeqCst),
        0,
        "default build must not call the summarizer"
    );
}

#[tokio::test]
async fn focused_targets_include_ancestors() {
    let ws = TempWorkspace::new("targets");
    ws.write(
        "src/lib.rs",
        "pub fn alpha() {}\npub fn beta() {}\npub fn gamma() {}\n",
    );
    let state = enabled_state(&ws, Vec::new());
    let graph = build_semantic_graph(state, SemanticBuildRequest::default())
        .await
        .unwrap();

    let l1 = l1_containing(&graph, "alpha").unwrap();
    let targets = expand_targets_with_ancestors(&graph, &[l1.id.clone()]);
    assert!(targets.contains(&l1.id));

    let parent_id = l1.parent_id.clone().expect("L1 has an L2 parent");
    assert!(targets.contains(&parent_id));
    let parent = graph.nodes.iter().find(|n| n.id == parent_id).unwrap();
    if let Some(grandparent) = &parent.parent_id {
        assert!(targets.contains(grandparent));
    }
}

/// Diagnostic: `cargo test --lib semantic_tree_on_this_repo -- --ignored --nocapture`
#[test]
#[ignore]
fn semantic_tree_on_this_repo() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let start = std::time::Instant::now();
    let table = build_workspace_symbol_table(&root, &SymbolTableOptions::default());
    let tree = build_static_tree(&table, "workspace", &StaticParams::default());
    let g = &tree.graph;
    let count = |l| g.nodes.iter().filter(|n| n.level == l).count();
    println!(
        "files={} symbols={} L1={} L2={} L3={} edges={} utils={} in {:?}",
        g.files_scanned,
        table.symbols.len(),
        count(SemanticLevel::L1),
        count(SemanticLevel::L2),
        count(SemanticLevel::L3),
        g.edges.len(),
        g.utilities.len(),
        start.elapsed()
    );
    for n in g.nodes.iter().filter(|n| n.level == SemanticLevel::L3) {
        println!("L3 {} — {} ({} L2)", n.label, n.summary, n.children_ids.len());
    }
    for n in g.nodes.iter().filter(|n| n.level == SemanticLevel::L2).take(12) {
        println!("  L2 {} — {} children", n.label, n.children_ids.len());
    }
    let max_l2 = g.nodes.iter().filter(|n| n.level == SemanticLevel::L2).map(|n| n.children_ids.len()).max();
    let max_l3 = g.nodes.iter().filter(|n| n.level == SemanticLevel::L3).map(|n| n.children_ids.len()).max();
    println!("max L2 children={max_l2:?} max L3 children={max_l3:?}");
}
