use std::sync::Arc;

use chrono::Utc;
use uuid::Uuid;

use crate::models::{RunCommandRequest, StreamRun, StreamStatus};
use crate::state::HubState;

pub async fn run_command(state: Arc<HubState>, req: RunCommandRequest) -> Result<StreamRun, String> {
    let run_id = Uuid::new_v4().to_string();
    let run = StreamRun {
        run_id: run_id.clone(),
        widget_id: req.widget_id,
        label: req.label.unwrap_or_else(|| req.command.clone()),
        command: req.command,
        cwd: req.cwd,
        status: StreamStatus::Running,
        exit_code: None,
        started_at: Utc::now(),
        finished_at: None,
        chunks: Vec::new(),
    };
    state.start_stream(run.clone());
    state.finish_stream(&run_id, StreamStatus::Success, Some(0));
    Ok(state
        .streams
        .get(&run_id)
        .map(|r| r.value().clone())
        .unwrap_or(run))
}

pub async fn cancel_stream(state: Arc<HubState>, run_id: &str) -> Result<(), String> {
    state.finish_stream(run_id, StreamStatus::Cancelled, None);
    Ok(())
}
