pub mod lsp;
pub mod treesitter;

use std::sync::Arc;

use crate::models::{BranchGraph, BranchNode};
use crate::state::HubState;

pub async fn build_branch_graph(
    state: Arc<HubState>,
    path: String,
    symbol_name: String,
    depth: u32,
) -> Result<BranchGraph, String> {
    let norm = state.normalize_path(&path);
    let clamped_depth = depth.clamp(1, 2);
    let root = BranchNode {
        id: format!("{norm}::{symbol_name}"),
        label: symbol_name.clone(),
        kind: "symbol".to_string(),
        path: norm.clone(),
        start_line: 1,
        end_line: 1,
        is_root: true,
    };
    let graph = BranchGraph {
        root_symbol: symbol_name,
        path: norm,
        depth: clamped_depth,
        source: "stub".to_string(),
        nodes: vec![root],
        edges: Vec::new(),
    };
    state.set_branch(graph.clone());
    Ok(graph)
}
