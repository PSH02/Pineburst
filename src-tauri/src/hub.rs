use std::net::SocketAddr;
use std::sync::Arc;

use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::sse::{Event, KeepAlive, Sse},
    routing::{get, post},
    Json, Router,
};
use futures::stream::Stream;
use serde::Deserialize;
use tokio_stream::{wrappers::BroadcastStream, StreamExt};
use tower_http::cors::CorsLayer;

use crate::models::{FilePayload, HubStateSnapshot, PulseCursor, PulseRequest};
use crate::state::HubState;

pub const DEFAULT_HUB_PORT: u16 = 47831;

#[derive(Deserialize)]
pub struct FileQuery {
    pub path: String,
}

pub async fn start_hub_server(state: Arc<HubState>, port: u16) -> Result<(), String> {
    let app = Router::new()
        .route("/api/health", get(|| async { "ok" }))
        .route("/api/snapshot", get(handle_snapshot))
        .route("/api/file", get(handle_file))
        .route("/api/events", get(handle_events))
        .route("/pulse", post(handle_pulse))
        .route("/api/pulse", post(handle_pulse))
        .layer(CorsLayer::permissive())
        .with_state(state.clone());

    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .map_err(|e| format!("failed to bind hub on {addr}: {e}"))?;
    if let Ok(local_addr) = listener.local_addr() {
        state.set_hub_port(local_addr.port());
    }
    axum::serve(listener, app)
        .await
        .map_err(|e| format!("hub server error: {e}"))
}

async fn handle_snapshot(State(state): State<Arc<HubState>>) -> Json<HubStateSnapshot> {
    Json(state.snapshot())
}

async fn handle_file(
    State(state): State<Arc<HubState>>,
    Query(query): Query<FileQuery>,
) -> Result<Json<FilePayload>, (StatusCode, String)> {
    read_file_payload_for_state(&state, &query.path)
        .map(Json)
        .map_err(|e| (StatusCode::NOT_FOUND, e))
}

pub fn read_file_payload_for_state(state: &HubState, raw_path: &str) -> Result<FilePayload, String> {
    let norm = state.normalize_path(raw_path);
    let abs = state.resolve_path(raw_path);
    let content = std::fs::read_to_string(&abs)
        .map_err(|e| format!("failed to read {}: {e}", abs.display()))?;
    let language = abs
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("text")
        .to_string();
    let diffs = state
        .diffs
        .get(&norm)
        .map(|d| d.value().clone())
        .unwrap_or_default();
    let notes = state
        .notes
        .get(&norm)
        .map(|n| n.value().clone())
        .unwrap_or_default();
    let pulses = state
        .pulses
        .iter()
        .filter(|p| p.value().path == norm)
        .map(|p| p.value().clone())
        .collect();
    Ok(FilePayload {
        path: norm,
        content,
        language,
        diffs,
        notes,
        pulses,
    })
}

async fn handle_pulse(
    State(state): State<Arc<HubState>>,
    Json(req): Json<PulseRequest>,
) -> Json<PulseCursor> {
    Json(state.update_pulse(req))
}

async fn handle_events(
    State(state): State<Arc<HubState>>,
) -> Sse<impl Stream<Item = Result<Event, std::convert::Infallible>>> {
    let rx = state.subscribe();
    let stream = BroadcastStream::new(rx).filter_map(|msg| match msg {
        Ok(event) => serde_json::to_string(&event)
            .ok()
            .map(|data| Ok(Event::default().data(data))),
        Err(_) => None,
    });
    Sse::new(stream).keep_alive(KeepAlive::default())
}
