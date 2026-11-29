use std::path::Path;

use crate::models::{BranchEdge, BranchNode, LspServerConfig};

pub async fn query_lsp_branch(
    _workspace_root: &Path,
    _path: &str,
    _symbol_name: &str,
    _depth: u32,
    _server: Option<&LspServerConfig>,
) -> Result<(Vec<BranchNode>, Vec<BranchEdge>), String> {
    Ok((Vec::new(), Vec::new()))
}
