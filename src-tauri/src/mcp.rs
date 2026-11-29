use std::sync::Arc;

use crate::state::HubState;

#[derive(Clone)]
pub struct PineburstMcp {
    pub state: Arc<HubState>,
    pub default_agent_id: Option<String>,
}

impl PineburstMcp {
    pub fn new(state: Arc<HubState>, default_agent_id: Option<String>) -> Self {
        Self {
            state,
            default_agent_id,
        }
    }
}
