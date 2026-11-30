pub mod lsp;
pub mod semantic;
pub mod treesitter;

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path};
use std::sync::Arc;

use crate::models::{BranchEdge, BranchGraph, BranchNode};
use crate::state::HubState;

fn normalize_rel_components(raw: &str) -> String {
    let replaced = raw.replace('\\', "/");
    let mut stack: Vec<String> = Vec::new();
    for comp in Path::new(&replaced).components() {
        match comp {
            Component::Normal(s) => {
                if let Some(t) = s.to_str() {
                    stack.push(t.to_string());
                }
            }
            Component::ParentDir => {
                stack.pop();
            }
            Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
        }
    }
    stack.join("/")
}

fn resolve_doc_link(doc_rel_path: &str, link: &str) -> String {
    let parent = Path::new(doc_rel_path).parent().unwrap_or_else(|| Path::new(""));
    let joined = parent.join(link);
    normalize_rel_components(&joined.to_string_lossy())
}

/// Build a symbol reference & call graph centered on `(path, symbol_name)` with `depth` clamped to `1..=2`.
/// Queries local LSP first (respecting `.pineburst.json` `config.lsp` overrides) and falls back to
/// Tree-sitter AST traversal when LSP is unavailable, times out, or yields no edges.
pub async fn build_branch_graph(
    state: Arc<HubState>,
    path: String,
    symbol_name: String,
    depth: u32,
) -> Result<BranchGraph, String> {
    build_branch_graph_with_docs(state, path, symbol_name, depth, false).await
}

/// Build a `BranchGraph` with `node_type` & `arch_status` annotations on code nodes, and when
/// `include_docs` is true, append matching `doc` and `research` nodes connected via
/// `"documents"` and `"researches"` edges.
pub async fn build_branch_graph_with_docs(
    state: Arc<HubState>,
    path: String,
    symbol_name: String,
    depth: u32,
    include_docs: bool,
) -> Result<BranchGraph, String> {
    let clamped_depth = depth.clamp(1, 2);
    let norm_path = state.normalize_path(&path);
    let workspace_root = state.workspace_root();
    let cfg = state.config.read().expect("config lock poisoned").clone();

    let mut graph = if let Some(lsp_graph) = lsp::try_lsp_branch(
        &workspace_root,
        &norm_path,
        &symbol_name,
        clamped_depth,
        &cfg.lsp,
    )
    .await
    {
        lsp_graph
    } else {
        let ts_root = workspace_root.clone();
        let ts_path = norm_path.clone();
        let ts_symbol = symbol_name.clone();
        tokio::task::spawn_blocking(move || {
            treesitter::build_treesitter_branch(&ts_root, &ts_path, &ts_symbol, clamped_depth)
        })
        .await
        .map_err(|err| format!("Tree-sitter task failed: {err}"))?
    };

    // Annotate code nodes with node_type="code" and arch_status from architecture_guard
    let mut path_to_node_id: HashMap<String, String> = HashMap::new();
    for node in &mut graph.nodes {
        let node_norm = normalize_rel_components(&state.normalize_path(&node.path));
        node.node_type = Some("code".to_string());
        node.arch_status = crate::librarian::classify_arch_status(&node_norm, &cfg.architecture_guard);

        if node.is_root {
            path_to_node_id.insert(node_norm, node.id.clone());
        } else {
            path_to_node_id.entry(node_norm).or_insert_with(|| node.id.clone());
        }
    }

    if include_docs && !path_to_node_id.is_empty() {
        let catalog = {
            let existing = state.catalog.read().expect("catalog lock poisoned").clone();
            match existing {
                Some(snap) => snap,
                None => crate::librarian::build_catalog(&state),
            }
        };

        let mut added_nodes: HashSet<String> = graph.nodes.iter().map(|n| n.id.clone()).collect();
        let mut added_edges: HashSet<String> = graph.edges.iter().map(|e| e.id.clone()).collect();

        // Append matching doc nodes from catalog
        for entry in &catalog.entries {
            if entry.kind != "doc" {
                continue;
            }
            let mut matched_targets: Vec<String> = Vec::new();
            for link in &entry.links {
                let resolved_rel = resolve_doc_link(&entry.path, link);
                let direct_rel = normalize_rel_components(link);
                if let Some(target_id) = path_to_node_id
                    .get(&resolved_rel)
                    .or_else(|| path_to_node_id.get(&direct_rel))
                {
                    if !matched_targets.contains(target_id) {
                        matched_targets.push(target_id.clone());
                    }
                }
            }
            if matched_targets.is_empty() {
                continue;
            }

            let doc_id = format!("doc:{}", entry.path);
            if added_nodes.insert(doc_id.clone()) {
                let label = entry
                    .headers
                    .first()
                    .map(|h| h.trim_start_matches('#').trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| {
                        Path::new(&entry.path)
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or(&entry.path)
                            .to_string()
                    });
                graph.nodes.push(BranchNode {
                    id: doc_id.clone(),
                    label,
                    kind: "doc".to_string(),
                    path: entry.path.clone(),
                    start_line: 1,
                    end_line: entry.line_count.max(1),
                    is_root: false,
                    node_type: Some("doc".to_string()),
                    arch_status: entry.arch_status.clone(),
                });
            }

            for target_id in matched_targets {
                let edge_id = format!("documents:{doc_id}:{target_id}");
                if added_edges.insert(edge_id.clone()) {
                    graph.edges.push(BranchEdge {
                        id: edge_id,
                        source: doc_id.clone(),
                        target: target_id,
                        relation: "documents".to_string(),
                    });
                }
            }
        }

        // Append matching active research nodes
        let research_docs = crate::librarian::list_research_docs(&state, false);
        for doc in research_docs {
            let mut matched_targets: Vec<String> = Vec::new();
            for rp in &doc.related_paths {
                let rp_norm = normalize_rel_components(rp);
                for (code_path, target_id) in &path_to_node_id {
                    if *code_path == rp_norm || crate::librarian::glob_match(&rp_norm, code_path) {
                        if !matched_targets.contains(target_id) {
                            matched_targets.push(target_id.clone());
                        }
                    }
                }
            }
            if matched_targets.is_empty() {
                continue;
            }

            let res_id = format!("research:{}", doc.path);
            if added_nodes.insert(res_id.clone()) {
                let label = if doc.is_stale {
                    format!("[STALE] {}", doc.topic)
                } else {
                    doc.topic.clone()
                };
                graph.nodes.push(BranchNode {
                    id: res_id.clone(),
                    label,
                    kind: "research".to_string(),
                    path: doc.path.clone(),
                    start_line: 1,
                    end_line: doc.content.lines().count().max(1) as u32,
                    is_root: false,
                    node_type: Some("research".to_string()),
                    arch_status: crate::librarian::classify_arch_status(
                        &doc.path,
                        &cfg.architecture_guard,
                    ),
                });
            }

            for target_id in matched_targets {
                let edge_id = format!("researches:{res_id}:{target_id}");
                if added_edges.insert(edge_id.clone()) {
                    graph.edges.push(BranchEdge {
                        id: edge_id,
                        source: res_id.clone(),
                        target: target_id,
                        relation: "researches".to_string(),
                    });
                }
            }
        }
    }

    state.set_branch(graph.clone());
    Ok(graph)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::fs;
    use std::path::PathBuf;
    use uuid::Uuid;

    use crate::models::{HubEvent, LspServerConfig, PineburstConfig};

    struct TempWorkspace {
        root: PathBuf,
    }

    impl TempWorkspace {
        fn new(label: &str) -> Self {
            let root = std::env::temp_dir().join(format!("pineburst_{label}_{}", Uuid::new_v4()));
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

    fn make_state(root: &PathBuf, lsp: HashMap<String, LspServerConfig>) -> Arc<HubState> {
        let config = PineburstConfig {
            lsp,
            ..Default::default()
        };
        Arc::new(HubState::new(root.clone(), 0, config))
    }

    fn missing_rust_lsp() -> HashMap<String, LspServerConfig> {
        let mut map = HashMap::new();
        map.insert(
            "rs".to_string(),
            LspServerConfig {
                command: "pineburst-nonexistent-lsp-cmd".to_string(),
                args: Vec::new(),
            },
        );
        map
    }

    #[tokio::test]
    async fn rust_ast_depth_clamping_incoming_outgoing_and_references() {
        let ws = TempWorkspace::new("rust_branch");
        ws.write(
            "src/lib.rs",
            r#"
mod helper;
use helper::{callee_fn, ConfigStruct};

pub fn caller_fn(cfg: &ConfigStruct) -> i32 {
    target_fn(cfg)
}

pub fn target_fn(cfg: &ConfigStruct) -> i32 {
    callee_fn(cfg.limit)
}
"#,
        );
        ws.write(
            "src/helper.rs",
            r#"
pub struct ConfigStruct {
    pub limit: i32,
}

pub fn callee_fn(x: i32) -> i32 {
    leaf_fn(x) + 1
}

pub fn leaf_fn(x: i32) -> i32 {
    x * 2
}
"#,
        );

        let state = make_state(&ws.root, missing_rust_lsp());
        let mut rx = state.subscribe();

        // Depth 0 must clamp to 1
        let g1 = build_branch_graph(
            state.clone(),
            "src/lib.rs".to_string(),
            "target_fn".to_string(),
            0,
        )
        .await
        .expect("depth 1 graph");

        assert_eq!(g1.depth, 1);
        assert_eq!(g1.source, "tree-sitter");
        assert_eq!(g1.root_symbol, "target_fn");
        assert!(g1.nodes.iter().any(|n| n.is_root && n.label == "target_fn"));
        assert!(g1.nodes.iter().any(|n| !n.is_root && n.label == "caller_fn"));
        assert!(g1.nodes.iter().any(|n| !n.is_root && n.label == "callee_fn"));
        assert!(g1.nodes.iter().any(|n| !n.is_root && n.label == "ConfigStruct"));
        assert!(
            !g1.nodes.iter().any(|n| n.label == "leaf_fn"),
            "leaf_fn is 2 hops away and must not appear at depth 1"
        );

        let root_id = g1.nodes.iter().find(|n| n.is_root).unwrap().id.clone();
        let caller_id = g1.nodes.iter().find(|n| n.label == "caller_fn").unwrap().id.clone();
        let callee_id = g1.nodes.iter().find(|n| n.label == "callee_fn").unwrap().id.clone();
        let cfg_id = g1.nodes.iter().find(|n| n.label == "ConfigStruct").unwrap().id.clone();

        assert!(g1.edges.iter().any(|e| {
            e.source == caller_id && e.target == root_id && e.relation == "called_by"
        }));
        assert!(g1.edges.iter().any(|e| {
            e.source == root_id && e.target == callee_id && e.relation == "calls"
        }));
        assert!(g1.edges.iter().any(|e| {
            e.source == root_id && e.target == cfg_id && e.relation == "references"
        }));

        // Verify HubState stored active_branch and broadcast BranchUpdated
        assert!(state.active_branch.read().unwrap().is_some());
        let evt = rx.recv().await.expect("BranchUpdated event");
        assert!(matches!(evt, HubEvent::BranchUpdated(g) if g.root_symbol == "target_fn"));

        // Depth 5 must clamp to 2 and reach leaf_fn
        let g2 = build_branch_graph(
            state,
            "src/lib.rs".to_string(),
            "target_fn".to_string(),
            5,
        )
        .await
        .expect("depth 2 graph");

        assert_eq!(g2.depth, 2);
        assert!(
            g2.nodes.iter().any(|n| n.label == "leaf_fn"),
            "leaf_fn must be reachable at depth 2"
        );
    }

    #[tokio::test]
    async fn typescript_ast_extraction_methods_arrows_and_types() {
        let ws = TempWorkspace::new("ts_branch");
        ws.write(
            "src/service.ts",
            r#"
export interface UserPayload {
    id: string;
}

export const validateInput = (payload: UserPayload): boolean => {
    return payload.id.length > 0;
};

export class AuthService {
    handle(payload: UserPayload): boolean {
        return validateInput(payload);
    }
}
"#,
        );
        ws.write(
            "src/controller.ts",
            r#"
import { AuthService, UserPayload } from "./service";

export function loginHandler(svc: AuthService, payload: UserPayload) {
    return svc.handle(payload);
}
"#,
        );

        let mut lsp = HashMap::new();
        lsp.insert(
            "ts".to_string(),
            LspServerConfig {
                command: "pineburst-nonexistent-ts-lsp".to_string(),
                args: Vec::new(),
            },
        );
        let state = make_state(&ws.root, lsp);

        let graph = build_branch_graph(
            state,
            "src/service.ts".to_string(),
            "handle".to_string(),
            1,
        )
        .await
        .expect("ts branch graph");

        assert_eq!(graph.source, "tree-sitter");
        assert!(graph.nodes.iter().any(|n| n.is_root && n.label == "handle" && n.kind == "method"));
        assert!(graph.nodes.iter().any(|n| n.label == "validateInput" && n.kind == "function"));
        assert!(graph.nodes.iter().any(|n| n.label == "loginHandler" && n.kind == "function"));
        assert!(graph.nodes.iter().any(|n| n.label == "UserPayload" && n.kind == "interface"));

        let root_id = graph.nodes.iter().find(|n| n.is_root).unwrap().id.clone();
        let validate_id = graph.nodes.iter().find(|n| n.label == "validateInput").unwrap().id.clone();
        let login_id = graph.nodes.iter().find(|n| n.label == "loginHandler").unwrap().id.clone();

        assert!(graph.edges.iter().any(|e| {
            e.source == root_id && e.target == validate_id && e.relation == "calls"
        }));
        assert!(graph.edges.iter().any(|e| {
            e.source == login_id && e.target == root_id && e.relation == "called_by"
        }));
    }

    #[tokio::test]
    async fn python_ast_extraction_classes_methods_and_calls() {
        let ws = TempWorkspace::new("py_branch");
        ws.write(
            "app/worker.py",
            r#"
DEFAULT_RETRIES = 3

def compute_score(val):
    return val * DEFAULT_RETRIES

class Worker:
    def process(self, item):
        return compute_score(item)

def dispatch(worker, item):
    return worker.process(item)
"#,
        );

        let mut lsp = HashMap::new();
        lsp.insert(
            "py".to_string(),
            LspServerConfig {
                command: "pineburst-nonexistent-py-lsp".to_string(),
                args: Vec::new(),
            },
        );
        let state = make_state(&ws.root, lsp);

        let graph = build_branch_graph(
            state,
            "app/worker.py".to_string(),
            "process".to_string(),
            2,
        )
        .await
        .expect("py branch graph");

        assert_eq!(graph.source, "tree-sitter");
        assert!(graph.nodes.iter().any(|n| n.is_root && n.label == "process" && n.kind == "method"));
        assert!(graph.nodes.iter().any(|n| n.label == "compute_score" && n.kind == "function"));
        assert!(graph.nodes.iter().any(|n| n.label == "dispatch" && n.kind == "function"));
        assert!(graph.nodes.iter().any(|n| n.label == "DEFAULT_RETRIES" && n.kind == "constant"));
    }

    #[tokio::test]
    async fn synthetic_root_fallback_when_symbol_missing() {
        let ws = TempWorkspace::new("synthetic_root");
        ws.write(
            "src/main.rs",
            r#"
fn bootstrap() {
    missing_symbol();
}
"#,
        );

        let state = make_state(&ws.root, missing_rust_lsp());
        let graph = build_branch_graph(
            state,
            "src/main.rs".to_string(),
            "missing_symbol".to_string(),
            1,
        )
        .await
        .expect("synthetic root graph");

        assert!(graph.nodes.iter().any(|n| n.is_root && n.label == "missing_symbol"));
        assert!(graph.nodes.iter().any(|n| n.label == "bootstrap"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn lsp_timeout_falls_back_to_treesitter_without_hanging() {
        let ws = TempWorkspace::new("lsp_timeout");
        ws.write(
            "src/lib.rs",
            r#"
pub fn alpha() {
    beta();
}
pub fn beta() {}
"#,
        );
        ws.write(
            ".pineburst.json",
            r#"{
  "lsp": {
    "rs": { "command": "sh", "args": ["-c", "sleep 15"] }
  }
}"#,
        );

        // State starts with empty config; lsp.rs must still check `.pineburst.json` on disk
        let state = make_state(&ws.root, HashMap::new());
        let start = std::time::Instant::now();
        let graph = build_branch_graph(
            state,
            "src/lib.rs".to_string(),
            "alpha".to_string(),
            1,
        )
        .await
        .expect("fallback after timeout");

        assert!(
            start.elapsed() < std::time::Duration::from_secs(6),
            "LSP timeout took too long: {:?}",
            start.elapsed()
        );
        assert_eq!(graph.source, "tree-sitter");
        assert!(graph.nodes.iter().any(|n| n.label == "beta"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn lsp_mock_jsonrpc_protocol_produces_lsp_graph() {
        // Skip only if python3 is unavailable on this host
        if std::process::Command::new("python3")
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }

        let ws = TempWorkspace::new("lsp_mock");
        ws.write(
            "src/lib.rs",
            "pub fn caller() { root_fn(); }\npub fn root_fn() { callee(); }\npub fn callee() {}\npub fn ref_user() { let _ = root_fn; }\n",
        );

        let lib_uri = format!(
            "file://{}",
            ws.root
                .join("src/lib.rs")
                .canonicalize()
                .unwrap_or_else(|_| ws.root.join("src/lib.rs"))
                .to_string_lossy()
        );

        let mock_script = format!(
            r#"import json, sys

LIB_URI = {lib_uri:?}

def read_msg():
    headers = {{}}
    while True:
        line = sys.stdin.buffer.readline()
        if not line:
            return None
        s = line.decode("utf-8", errors="replace").strip()
        if s == "":
            break
        if ":" in s:
            k, v = s.split(":", 1)
            headers[k.strip().lower()] = v.strip()
    length = int(headers.get("content-length", "0"))
    if length <= 0:
        return None
    body = sys.stdin.buffer.read(length)
    return json.loads(body.decode("utf-8"))

def send_msg(obj):
    data = json.dumps(obj).encode("utf-8")
    sys.stdout.buffer.write(f"Content-Length: {{len(data)}}\r\n\r\n".encode("ascii") + data)
    sys.stdout.buffer.flush()

root_item = {{
    "name": "root_fn",
    "kind": 12,
    "uri": LIB_URI,
    "range": {{"start": {{"line": 1, "character": 0}}, "end": {{"line": 1, "character": 32}}}},
    "selectionRange": {{"start": {{"line": 1, "character": 7}}, "end": {{"line": 1, "character": 14}}}}
}}
caller_item = {{
    "name": "caller",
    "kind": 12,
    "uri": LIB_URI,
    "range": {{"start": {{"line": 0, "character": 0}}, "end": {{"line": 0, "character": 30}}}},
    "selectionRange": {{"start": {{"line": 0, "character": 7}}, "end": {{"line": 0, "character": 13}}}}
}}
callee_item = {{
    "name": "callee",
    "kind": 12,
    "uri": LIB_URI,
    "range": {{"start": {{"line": 2, "character": 0}}, "end": {{"line": 2, "character": 18}}}},
    "selectionRange": {{"start": {{"line": 2, "character": 7}}, "end": {{"line": 2, "character": 13}}}}
}}

while True:
    msg = read_msg()
    if msg is None:
        break
    method = msg.get("method")
    req_id = msg.get("id")
    if method == "initialize":
        send_msg({{"jsonrpc": "2.0", "id": req_id, "result": {{"capabilities": {{"callHierarchyProvider": True, "referencesProvider": True}}}}}})
    elif method == "textDocument/prepareCallHierarchy":
        send_msg({{"jsonrpc": "2.0", "id": req_id, "result": [root_item]}})
    elif method == "callHierarchy/incomingCalls":
        send_msg({{"jsonrpc": "2.0", "id": req_id, "result": [{{"from": caller_item, "fromRanges": []}}]}})
    elif method == "callHierarchy/outgoingCalls":
        send_msg({{"jsonrpc": "2.0", "id": req_id, "result": [{{"to": callee_item, "fromRanges": []}}]}})
    elif method == "textDocument/references":
        send_msg({{"jsonrpc": "2.0", "id": req_id, "result": [{{"uri": LIB_URI, "range": {{"start": {{"line": 3, "character": 25}}, "end": {{"line": 3, "character": 32}}}}}}]}})
    elif method == "shutdown":
        send_msg({{"jsonrpc": "2.0", "id": req_id, "result": None}})
    elif method == "exit":
        break
    elif req_id is not None:
        send_msg({{"jsonrpc": "2.0", "id": req_id, "result": None}})
"#
        );
        ws.write("mock_lsp.py", &mock_script);

        let mut lsp = HashMap::new();
        lsp.insert(
            "rs".to_string(),
            LspServerConfig {
                command: "python3".to_string(),
                args: vec![ws.root.join("mock_lsp.py").to_string_lossy().to_string()],
            },
        );
        let state = make_state(&ws.root, lsp);

        let graph = build_branch_graph(
            state,
            "src/lib.rs".to_string(),
            "root_fn".to_string(),
            1,
        )
        .await
        .expect("lsp branch graph");

        assert_eq!(graph.source, "lsp");
        assert!(graph.nodes.iter().any(|n| n.is_root && n.label == "root_fn"));
        assert!(graph.nodes.iter().any(|n| n.label == "caller"));
        assert!(graph.nodes.iter().any(|n| n.label == "callee"));
        assert!(graph.nodes.iter().any(|n| n.label == "ref_user"));
        assert!(graph.edges.iter().any(|e| e.relation == "called_by"));
        assert!(graph.edges.iter().any(|e| e.relation == "calls"));
        assert!(graph.edges.iter().any(|e| e.relation == "references"));
    }

    #[tokio::test]
    async fn branch_graph_with_docs_annotates_arch_status_and_links_docs_research() {
        let ws = TempWorkspace::new("branch_with_docs");
        ws.write(
            "src/hub.rs",
            "pub fn route_req() { helper(); }\npub fn helper() {}\n",
        );
        ws.write(
            "docs/HUB.md",
            "# Hub Design\nSee [hub implementation](../src/hub.rs) for details.\n",
        );

        let mut cfg = PineburstConfig {
            lsp: missing_rust_lsp(),
            ..Default::default()
        };
        cfg.architecture_guard.enabled = true;
        cfg.architecture_guard
            .canonical
            .push(crate::models::CanonicalRule {
                topic: "hub".to_string(),
                path: "src/hub.rs".to_string(),
                note: None,
            });
        let state = Arc::new(HubState::new(ws.root.clone(), 0, cfg));

        crate::librarian::save_research_doc(
            &state,
            crate::librarian::SaveResearchRequest {
                topic: "Hub Concurrency".to_string(),
                related_paths: vec!["src/hub.rs".to_string()],
                decision: Some("Use DashMap".to_string()),
                ..Default::default()
            },
        )
        .unwrap();

        let without_docs = build_branch_graph_with_docs(
            state.clone(),
            "src/hub.rs".to_string(),
            "route_req".to_string(),
            1,
            false,
        )
        .await
        .expect("graph without docs");
        assert!(without_docs
            .nodes
            .iter()
            .all(|n| n.node_type.as_deref() == Some("code")));
        assert!(without_docs
            .nodes
            .iter()
            .any(|n| n.is_root && n.arch_status.as_deref() == Some("canonical")));

        let with_docs = build_branch_graph_with_docs(
            state,
            "src/hub.rs".to_string(),
            "route_req".to_string(),
            1,
            true,
        )
        .await
        .expect("graph with docs");

        assert!(with_docs
            .nodes
            .iter()
            .any(|n| n.node_type.as_deref() == Some("doc") && n.path == "docs/HUB.md"));
        assert!(with_docs
            .nodes
            .iter()
            .any(|n| n.node_type.as_deref() == Some("research") && n.label == "Hub Concurrency"));
        assert!(with_docs
            .edges
            .iter()
            .any(|e| e.relation == "documents" && e.source == "doc:docs/HUB.md"));
        assert!(with_docs
            .edges
            .iter()
            .any(|e| e.relation == "researches" && e.source.starts_with("research:")));
    }
}
