use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{mpsc, oneshot, Mutex};
use tokio::time::timeout;

use crate::branch::treesitter;
use crate::models::{BranchEdge, BranchGraph, BranchNode, LspServerConfig, PineburstConfig};

const REQUEST_TIMEOUT: Duration = Duration::from_millis(2500);
const TOTAL_LSP_TIMEOUT: Duration = Duration::from_millis(4000);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_millis(300);
const MAX_GRAPH_NODES: usize = 40;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LspPosition {
    line: u32,
    character: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LspRange {
    start: LspPosition,
    end: LspPosition,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LspLocation {
    uri: String,
    range: LspRange,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CallHierarchyItem {
    name: String,
    kind: u32,
    #[serde(default)]
    detail: Option<String>,
    uri: String,
    range: LspRange,
    selection_range: LspRange,
    #[serde(default)]
    data: Option<Value>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CallHierarchyIncomingCall {
    from: CallHierarchyItem,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CallHierarchyOutgoingCall {
    to: CallHierarchyItem,
}

/// Try querying a local LSP server (via `.pineburst.json` / `config.lsp` override or extension auto-detect).
/// Returns `None` gracefully on missing binary, timeout, protocol error, or empty edge set.
pub async fn try_lsp_branch(
    workspace_root: &Path,
    norm_path: &str,
    symbol_name: &str,
    depth: u32,
    config_overrides: &HashMap<String, LspServerConfig>,
) -> Option<BranchGraph> {
    let clamped_depth = depth.clamp(1, 2);
    let server = resolve_lsp_server(workspace_root, norm_path, config_overrides)?;
    let lang_id = language_id_for_path(norm_path)?;

    let abs_path = resolve_abs_path(workspace_root, norm_path);
    let content = tokio::fs::read_to_string(&abs_path).await.ok()?;

    let mut session = LspClient::spawn(&server, workspace_root).await?;
    let outcome = timeout(
        TOTAL_LSP_TIMEOUT,
        run_lsp_queries(
            &session,
            workspace_root,
            norm_path,
            &abs_path,
            &content,
            lang_id,
            symbol_name,
            clamped_depth,
        ),
    )
    .await;

    session.shutdown().await;

    match outcome {
        Ok(Some(graph)) if !graph.edges.is_empty() => Some(graph),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_lsp_queries(
    client: &LspClient,
    workspace_root: &Path,
    norm_path: &str,
    abs_path: &Path,
    content: &str,
    lang_id: &str,
    symbol_name: &str,
    depth: u32,
) -> Option<BranchGraph> {
    let root_uri = path_to_file_uri(workspace_root);
    let init_params = json!({
        "processId": std::process::id(),
        "rootUri": root_uri,
        "workspaceFolders": [{
            "uri": root_uri,
            "name": workspace_root
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("workspace")
        }],
        "capabilities": {
            "textDocument": {
                "callHierarchy": { "dynamicRegistration": false },
                "references": { "dynamicRegistration": false },
                "documentSymbol": { "hierarchicalDocumentSymbolSupport": true }
            },
            "workspace": {
                "symbol": { "dynamicRegistration": false }
            }
        }
    });

    client.request("initialize", init_params).await.ok()?;
    client.notify("initialized", json!({})).ok()?;

    let doc_uri = path_to_file_uri(abs_path);
    client
        .notify(
            "textDocument/didOpen",
            json!({
                "textDocument": {
                    "uri": doc_uri,
                    "languageId": lang_id,
                    "version": 1,
                    "text": content,
                }
            }),
        )
        .ok()?;

    // Locate symbol position in target file; fall back to workspace/symbol if absent in target file.
    let (target_uri, target_norm_path, line_0, char_0) =
        if let Some((l, c)) = treesitter::find_symbol_position(norm_path, content, symbol_name) {
            (doc_uri.clone(), norm_path.to_string(), l, c)
        } else {
            let ws_syms = client
                .request("workspace/symbol", json!({ "query": symbol_name }))
                .await
                .ok()?;
            let (sym_uri, sym_pos) = pick_workspace_symbol(&ws_syms, symbol_name)?;
            let sym_norm = file_uri_to_rel_path(&sym_uri, workspace_root);
            let sym_abs = resolve_abs_path(workspace_root, &sym_norm);
            if let (Some(sym_lang), Ok(sym_text)) = (
                language_id_for_path(&sym_norm),
                tokio::fs::read_to_string(&sym_abs).await,
            ) {
                let _ = client.notify(
                    "textDocument/didOpen",
                    json!({
                        "textDocument": {
                            "uri": sym_uri,
                            "languageId": sym_lang,
                            "version": 1,
                            "text": sym_text,
                        }
                    }),
                );
            }
            (sym_uri, sym_norm, sym_pos.line, sym_pos.character)
        };

    let pos_params = json!({
        "textDocument": { "uri": target_uri },
        "position": { "line": line_0, "character": char_0 }
    });

    let prep_val = client
        .request("textDocument/prepareCallHierarchy", pos_params.clone())
        .await
        .ok()
        .unwrap_or(Value::Null);

    let items: Vec<CallHierarchyItem> = serde_json::from_value(prep_val).unwrap_or_default();

    let mut nodes: Vec<BranchNode> = Vec::new();
    let mut edges: Vec<BranchEdge> = Vec::new();
    let mut node_ids: HashMap<String, usize> = HashMap::new();
    let mut edge_keys: HashSet<(String, String, String)> = HashSet::new();

    let root_id: String;
    let root_start_line: u32;
    let root_end_line: u32;
    let root_path: String;

    if let Some(root_item) = pick_root_call_item(&items, symbol_name) {
        let root_node = call_item_to_node(root_item, workspace_root, true);
        root_id = root_node.id.clone();
        root_start_line = root_node.start_line;
        root_end_line = root_node.end_line;
        root_path = root_node.path.clone();
        node_ids.insert(root_id.clone(), nodes.len());
        nodes.push(root_node);

        // BFS call hierarchy up to clamped depth
        let mut queue: VecDeque<(CallHierarchyItem, String, u32)> = VecDeque::new();
        queue.push_back((root_item.clone(), root_id.clone(), 0));

        while let Some((curr_item, curr_id, hop)) = queue.pop_front() {
            if hop >= depth || nodes.len() >= MAX_GRAPH_NODES {
                continue;
            }

            let item_json = serde_json::to_value(&curr_item).unwrap_or(Value::Null);
            let (in_res, out_res) = tokio::join!(
                client.request("callHierarchy/incomingCalls", json!({ "item": item_json.clone() })),
                client.request("callHierarchy/outgoingCalls", json!({ "item": item_json })),
            );

            if let Ok(val) = out_res {
                let calls: Vec<CallHierarchyOutgoingCall> =
                    serde_json::from_value(val).unwrap_or_default();
                for call in calls {
                    let nbr_node = call_item_to_node(&call.to, workspace_root, false);
                    let nbr_id = nbr_node.id.clone();
                    if !node_ids.contains_key(&nbr_id) {
                        if nodes.len() >= MAX_GRAPH_NODES {
                            continue;
                        }
                        node_ids.insert(nbr_id.clone(), nodes.len());
                        nodes.push(nbr_node);
                        if hop + 1 < depth {
                            queue.push_back((call.to, nbr_id.clone(), hop + 1));
                        }
                    }
                    push_edge(&mut edges, &mut edge_keys, curr_id.clone(), nbr_id, "calls");
                }
            }

            if let Ok(val) = in_res {
                let calls: Vec<CallHierarchyIncomingCall> =
                    serde_json::from_value(val).unwrap_or_default();
                for call in calls {
                    let nbr_node = call_item_to_node(&call.from, workspace_root, false);
                    let nbr_id = nbr_node.id.clone();
                    if !node_ids.contains_key(&nbr_id) {
                        if nodes.len() >= MAX_GRAPH_NODES {
                            continue;
                        }
                        node_ids.insert(nbr_id.clone(), nodes.len());
                        nodes.push(nbr_node);
                        if hop + 1 < depth {
                            queue.push_back((call.from, nbr_id.clone(), hop + 1));
                        }
                    }
                    push_edge(&mut edges, &mut edge_keys, nbr_id, curr_id.clone(), "called_by");
                }
            }
        }
    } else {
        root_id = format!("{target_norm_path}::{symbol_name}:{}", line_0 + 1);
        root_start_line = line_0 + 1;
        root_end_line = line_0 + 1;
        root_path = target_norm_path.clone();
        node_ids.insert(root_id.clone(), nodes.len());
        nodes.push(BranchNode {
            id: root_id.clone(),
            label: symbol_name.to_string(),
            kind: "symbol".to_string(),
            path: root_path.clone(),
            start_line: root_start_line,
            end_line: root_end_line,
            is_root: true,
            node_type: None,
            arch_status: None,
        });
    }

    // Query textDocument/references to capture non-call references (types, constants, traits, etc.)
    let refs_val = client
        .request(
            "textDocument/references",
            json!({
                "textDocument": { "uri": target_uri },
                "position": { "line": line_0, "character": char_0 },
                "context": { "includeDeclaration": false }
            }),
        )
        .await
        .ok()
        .unwrap_or(Value::Null);

    let refs: Vec<LspLocation> = serde_json::from_value(refs_val).unwrap_or_default();
    let mut file_cache: HashMap<String, String> = HashMap::new();
    for loc in refs {
        let ref_rel = file_uri_to_rel_path(&loc.uri, workspace_root);
        let ref_line = loc.range.start.line + 1;

        if ref_rel == root_path && ref_line >= root_start_line && ref_line <= root_end_line {
            continue;
        }

        // Check if this reference line falls inside an already-added caller/callee node
        if let Some(existing) = nodes
            .iter()
            .find(|n| n.path == ref_rel && n.start_line <= ref_line && ref_line <= n.end_line)
        {
            let existing_id = existing.id.clone();
            let already_linked = edge_keys.contains(&(existing_id.clone(), root_id.clone(), "called_by".to_string()))
                || edge_keys.contains(&(root_id.clone(), existing_id.clone(), "calls".to_string()));
            if !already_linked {
                push_edge(
                    &mut edges,
                    &mut edge_keys,
                    existing_id,
                    root_id.clone(),
                    "references",
                );
            }
            continue;
        }

        if nodes.len() >= MAX_GRAPH_NODES {
            continue;
        }

        // Try resolving enclosing symbol name via Tree-sitter for clean labels
        let enclosing = resolve_enclosing_for_ref(workspace_root, &ref_rel, ref_line, &mut file_cache);
        let (label, kind, start_line, end_line) = enclosing.unwrap_or_else(|| {
            let file_name = Path::new(&ref_rel)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&ref_rel);
            (
                format!("{file_name}:{ref_line}"),
                "reference".to_string(),
                ref_line,
                loc.range.end.line + 1,
            )
        });

        let ref_id = format!("{ref_rel}::{label}:{start_line}");
        if !node_ids.contains_key(&ref_id) {
            node_ids.insert(ref_id.clone(), nodes.len());
            nodes.push(BranchNode {
                id: ref_id.clone(),
                label,
                kind,
                path: ref_rel,
                start_line,
                end_line,
                is_root: false,
                node_type: None,
                arch_status: None,
            });
        }
        push_edge(&mut edges, &mut edge_keys, ref_id, root_id.clone(), "references");
    }

    if edges.is_empty() {
        return None;
    }

    Some(BranchGraph {
        root_symbol: symbol_name.to_string(),
        path: root_path,
        depth,
        source: "lsp".to_string(),
        nodes,
        edges,
    })
}

fn resolve_enclosing_for_ref(
    workspace_root: &Path,
    rel_path: &str,
    line_1: u32,
    cache: &mut HashMap<String, String>,
) -> Option<(String, String, u32, u32)> {
    if !cache.contains_key(rel_path) {
        let abs = resolve_abs_path(workspace_root, rel_path);
        if let Ok(txt) = fs::read_to_string(abs) {
            cache.insert(rel_path.to_string(), txt);
        }
    }
    let content = cache.get(rel_path)?;
    treesitter::find_enclosing_symbol(rel_path, content, line_1)
}

fn pick_workspace_symbol(val: &Value, symbol_name: &str) -> Option<(String, LspPosition)> {
    let arr = val.as_array()?;
    let tail = symbol_name
        .rsplit_once("::")
        .or_else(|| symbol_name.rsplit_once('.'))
        .map(|(_, t)| t)
        .unwrap_or(symbol_name);

    let best = arr
        .iter()
        .find(|v| v.get("name").and_then(Value::as_str) == Some(symbol_name))
        .or_else(|| {
            arr.iter()
                .find(|v| v.get("name").and_then(Value::as_str) == Some(tail))
        })
        .or_else(|| arr.first())?;

    let loc = best.get("location")?;
    let uri = loc.get("uri")?.as_str()?.to_string();
    let range = loc.get("range")?;
    let start = range.get("start")?;
    let line = start.get("line")?.as_u64()? as u32;
    let character = start.get("character")?.as_u64()? as u32;
    Some((uri, LspPosition { line, character }))
}

fn pick_root_call_item<'a>(
    items: &'a [CallHierarchyItem],
    symbol_name: &str,
) -> Option<&'a CallHierarchyItem> {
    let tail = symbol_name
        .rsplit_once("::")
        .or_else(|| symbol_name.rsplit_once('.'))
        .map(|(_, t)| t)
        .unwrap_or(symbol_name);
    items
        .iter()
        .find(|i| i.name == symbol_name || i.name == tail)
        .or_else(|| items.first())
}

fn call_item_to_node(item: &CallHierarchyItem, workspace_root: &Path, is_root: bool) -> BranchNode {
    let rel_path = file_uri_to_rel_path(&item.uri, workspace_root);
    let start_line = item.range.start.line + 1;
    let end_line = (item.range.end.line + 1).max(start_line);
    let id = format!("{rel_path}::{}:{start_line}", item.name);
    BranchNode {
        id,
        label: item.name.clone(),
        kind: lsp_symbol_kind(item.kind).to_string(),
        path: rel_path,
        start_line,
        end_line,
        is_root,
        node_type: None,
        arch_status: None,
    }
}

fn lsp_symbol_kind(kind: u32) -> &'static str {
    match kind {
        2 | 3 | 4 => "module",
        5 => "class",
        6 | 9 => "method",
        10 => "enum",
        11 => "interface",
        12 => "function",
        13 => "variable",
        14 => "constant",
        22 => "enum_member",
        23 => "struct",
        26 => "type",
        _ => "symbol",
    }
}

fn push_edge(
    edges: &mut Vec<BranchEdge>,
    seen: &mut HashSet<(String, String, String)>,
    source: String,
    target: String,
    relation: &str,
) {
    if source == target {
        return;
    }
    let key = (source.clone(), target.clone(), relation.to_string());
    if seen.insert(key) {
        edges.push(BranchEdge {
            id: format!("{source}-[{relation}]->{target}"),
            source,
            target,
            relation: relation.to_string(),
        });
    }
}

/// Resolve the LSP server command for `norm_path` by checking `config.lsp` overrides
/// (including `.pineburst.json` on disk) first, then falling back to extension defaults.
pub fn resolve_lsp_server(
    workspace_root: &Path,
    norm_path: &str,
    config_overrides: &HashMap<String, LspServerConfig>,
) -> Option<LspServerConfig> {
    let ext = Path::new(norm_path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())?;

    let keys = candidate_override_keys(&ext);

    for k in &keys {
        if let Some(cfg) = config_overrides.get(*k) {
            return Some(cfg.clone());
        }
    }

    // Also inspect `.pineburst.json` on disk in case overrides were written after HubState startup
    let pineburst_json = workspace_root.join(".pineburst.json");
    if let Ok(raw) = fs::read_to_string(pineburst_json) {
        if let Ok(parsed) = serde_json::from_str::<PineburstConfig>(&raw) {
            for k in &keys {
                if let Some(cfg) = parsed.lsp.get(*k) {
                    return Some(cfg.clone());
                }
            }
        }
    }

    default_lsp_for_ext(&ext)
}

fn candidate_override_keys(ext: &str) -> Vec<&'static str> {
    match ext {
        "rs" => vec!["rs", ".rs", "rust"],
        "ts" | "mts" | "cts" => vec!["ts", ".ts", "typescript"],
        "tsx" => vec!["tsx", ".tsx", "typescriptreact", "typescript", "ts"],
        "js" | "mjs" | "cjs" => vec!["js", ".js", "javascript", "typescript"],
        "jsx" => vec!["jsx", ".jsx", "javascriptreact", "javascript", "typescript"],
        "py" => vec!["py", ".py", "python"],
        "c" | "h" => vec!["c", ".c"],
        "cpp" | "cc" | "cxx" | "hpp" => vec!["cpp", ".cpp", "c++"],
        "go" => vec!["go", ".go"],
        _ => Vec::new(),
    }
}

fn default_lsp_for_ext(ext: &str) -> Option<LspServerConfig> {
    match ext {
        "rs" => Some(LspServerConfig {
            command: "rust-analyzer".to_string(),
            args: Vec::new(),
        }),
        "ts" | "tsx" | "js" | "jsx" | "mts" | "cts" | "mjs" | "cjs" => Some(LspServerConfig {
            command: "typescript-language-server".to_string(),
            args: vec!["--stdio".to_string()],
        }),
        "py" => Some(LspServerConfig {
            command: "pyright-langserver".to_string(),
            args: vec!["--stdio".to_string()],
        }),
        "c" | "h" | "cpp" | "cc" | "cxx" | "hpp" => Some(LspServerConfig {
            command: "clangd".to_string(),
            args: Vec::new(),
        }),
        "go" => Some(LspServerConfig {
            command: "gopls".to_string(),
            args: Vec::new(),
        }),
        _ => None,
    }
}

fn language_id_for_path(path: &str) -> Option<&'static str> {
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())?;
    match ext.as_str() {
        "rs" => Some("rust"),
        "ts" | "mts" | "cts" => Some("typescript"),
        "tsx" => Some("typescriptreact"),
        "js" | "mjs" | "cjs" => Some("javascript"),
        "jsx" => Some("javascriptreact"),
        "py" => Some("python"),
        "c" | "h" => Some("c"),
        "cpp" | "cc" | "cxx" | "hpp" => Some("cpp"),
        "go" => Some("go"),
        _ => None,
    }
}

fn resolve_abs_path(workspace_root: &Path, norm_path: &str) -> PathBuf {
    let p = Path::new(norm_path);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        workspace_root.join(p)
    }
}

fn path_to_file_uri(path: &Path) -> String {
    let clean = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let mut raw = clean.to_string_lossy().replace('\\', "/");
    // Strip Windows extended-length UNC prefix if present
    if let Some(stripped) = raw.strip_prefix("//?/") {
        raw = stripped.to_string();
    }
    if !raw.starts_with('/') {
        raw.insert(0, '/');
    }
    let encoded = percent_encode_path(&raw);
    format!("file://{encoded}")
}

fn file_uri_to_rel_path(uri: &str, workspace_root: &Path) -> String {
    let stripped = uri.strip_prefix("file://").unwrap_or(uri);
    let decoded = percent_decode(stripped);
    // On Windows `/C:/foo` -> `C:/foo`
    let normalized_abs = if decoded.len() >= 3
        && decoded.starts_with('/')
        && decoded.as_bytes()[1].is_ascii_alphabetic()
        && decoded.as_bytes()[2] == b':'
    {
        decoded[1..].to_string()
    } else {
        decoded
    };

    let p = PathBuf::from(&normalized_abs);
    let clean = p.canonicalize().unwrap_or(p);
    let clean_root = workspace_root
        .canonicalize()
        .unwrap_or_else(|_| workspace_root.to_path_buf());
    if let Ok(rel) = clean.strip_prefix(&clean_root) {
        rel.to_string_lossy().replace('\\', "/")
    } else {
        normalized_abs.replace('\\', "/")
    }
}

fn percent_encode_path(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'/'
            | b'-'
            | b'_'
            | b'.'
            | b'~'
            | b':' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

struct LspClient {
    next_id: AtomicI64,
    pending: Arc<Mutex<HashMap<i64, oneshot::Sender<Result<Value, Value>>>>>,
    write_tx: Option<mpsc::UnboundedSender<Value>>,
    child: Child,
    reader_task: tokio::task::JoinHandle<()>,
    writer_task: tokio::task::JoinHandle<()>,
}

impl LspClient {
    async fn spawn(server: &LspServerConfig, workspace_root: &Path) -> Option<Self> {
        let mut child = Command::new(&server.command)
            .args(&server.args)
            .current_dir(workspace_root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .ok()?;

        let mut stdin = child.stdin.take()?;
        let stdout = child.stdout.take()?;

        let (write_tx, mut write_rx) = mpsc::unbounded_channel::<Value>();
        let pending: Arc<Mutex<HashMap<i64, oneshot::Sender<Result<Value, Value>>>>> =
            Arc::new(Mutex::new(HashMap::new()));

        let writer_task = tokio::spawn(async move {
            while let Some(msg) = write_rx.recv().await {
                let Ok(body) = serde_json::to_vec(&msg) else {
                    continue;
                };
                let header = format!("Content-Length: {}\r\n\r\n", body.len());
                if stdin.write_all(header.as_bytes()).await.is_err() {
                    break;
                }
                if stdin.write_all(&body).await.is_err() {
                    break;
                }
                if stdin.flush().await.is_err() {
                    break;
                }
            }
        });

        let pending_reader = pending.clone();
        let reply_tx = write_tx.clone();
        let reader_task = tokio::spawn(async move {
            let mut reader = BufReader::new(stdout);
            while let Some(msg) = read_lsp_message(&mut reader).await {
                let raw_id = msg.get("id").filter(|v| !v.is_null()).cloned();
                let has_method = msg.get("method").and_then(Value::as_str);

                match (raw_id, has_method) {
                    (Some(id_val), None) => {
                        if let Some(id) = id_val.as_i64() {
                            let sender = pending_reader.lock().await.remove(&id);
                            if let Some(tx) = sender {
                                if let Some(err) = msg.get("error") {
                                    let _ = tx.send(Err(err.clone()));
                                } else {
                                    let result = msg.get("result").cloned().unwrap_or(Value::Null);
                                    let _ = tx.send(Ok(result));
                                }
                            }
                        }
                    }
                    (Some(id_val), Some(method)) => {
                        // Answer server-to-client requests promptly so the server doesn't stall
                        let result = if method == "workspace/configuration" {
                            let count = msg
                                .get("params")
                                .and_then(|p| p.get("items"))
                                .and_then(Value::as_array)
                                .map(|a| a.len())
                                .unwrap_or(0);
                            Value::Array(vec![Value::Null; count])
                        } else {
                            Value::Null
                        };
                        let _ = reply_tx.send(json!({
                            "jsonrpc": "2.0",
                            "id": id_val,
                            "result": result,
                        }));
                    }
                    (None, _) => {
                        // Server notification (diagnostics, progress, logMessage) - ignore
                    }
                }
            }
        });

        Some(Self {
            next_id: AtomicI64::new(1),
            pending,
            write_tx: Some(write_tx),
            child,
            reader_task,
            writer_task,
        })
    }

    async fn request(&self, method: &str, params: Value) -> Result<Value, String> {
        let tx_out = self
            .write_tx
            .as_ref()
            .ok_or_else(|| "LSP writer closed".to_string())?;

        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().await.insert(id, tx);

        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        if tx_out.send(payload).is_err() {
            self.pending.lock().await.remove(&id);
            return Err("LSP write failed".to_string());
        }

        match timeout(REQUEST_TIMEOUT, rx).await {
            Ok(Ok(Ok(val))) => Ok(val),
            Ok(Ok(Err(err))) => Err(format!("LSP error for {method}: {err}")),
            Ok(Err(_)) => Err(format!("LSP channel closed for {method}")),
            Err(_) => {
                self.pending.lock().await.remove(&id);
                Err(format!("LSP request {method} timed out"))
            }
        }
    }

    fn notify(&self, method: &str, params: Value) -> Result<(), String> {
        let tx_out = self
            .write_tx
            .as_ref()
            .ok_or_else(|| "LSP writer closed".to_string())?;
        tx_out
            .send(json!({
                "jsonrpc": "2.0",
                "method": method,
                "params": params,
            }))
            .map_err(|_| "LSP notify failed".to_string())
    }

    async fn shutdown(&mut self) {
        if self.write_tx.is_some() {
            let _ = timeout(SHUTDOWN_TIMEOUT, self.request("shutdown", Value::Null)).await;
            let _ = self.notify("exit", Value::Null);
            self.write_tx.take();
        }
        let _ = self.child.kill().await;
        let _ = self.child.wait().await;
        self.reader_task.abort();
        self.writer_task.abort();
    }
}

async fn read_lsp_message(reader: &mut BufReader<tokio::process::ChildStdout>) -> Option<Value> {
    let mut content_length: Option<usize> = None;
    let mut line = String::new();

    loop {
        line.clear();
        let n = reader.read_line(&mut line).await.ok()?;
        if n == 0 {
            return None;
        }
        let trimmed = line.trim_end_matches(&['\r', '\n'][..]);
        if trimmed.is_empty() {
            break;
        }
        if let Some((name, value)) = trimmed.split_once(':') {
            if name.trim().eq_ignore_ascii_case("Content-Length") {
                content_length = value.trim().parse::<usize>().ok();
            }
        }
    }

    let len = content_length?;
    if len == 0 || len > 16 * 1024 * 1024 {
        return None;
    }
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf).await.ok()?;
    serde_json::from_slice(&buf).ok()
}
