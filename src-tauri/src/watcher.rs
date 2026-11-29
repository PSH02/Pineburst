use std::sync::Arc;

use crate::state::HubState;

pub fn spawn_watcher(state: Arc<HubState>) {
    let root = state.workspace_root();
    tracing::debug!(workspace = %root.display(), "File watcher stub started");
}
