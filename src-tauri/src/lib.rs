pub mod branch;
pub mod config;
pub mod hub;
pub mod mcp;
pub mod models;
pub mod state;
pub mod stdio_proxy;
pub mod stream;
pub mod watcher;

use std::path::PathBuf;
use std::sync::Arc;

use tauri::{Emitter, Manager};
use uuid::Uuid;

use crate::models::{
    BranchGraph, BurstPreset, BurstWidget, CodeLocation, FilePayload, HubStateSnapshot,
    PineburstConfig, RunCommandRequest, StreamRun,
};
use crate::state::HubState;

#[tauri::command]
fn get_snapshot(state: tauri::State<'_, Arc<HubState>>) -> HubStateSnapshot {
    state.snapshot()
}

#[tauri::command]
fn read_file_payload(
    state: tauri::State<'_, Arc<HubState>>,
    path: String,
) -> Result<FilePayload, String> {
    hub::read_file_payload_for_state(&state, &path)
}

#[tauri::command]
fn open_location(
    state: tauri::State<'_, Arc<HubState>>,
    path: String,
    start_line: u32,
    end_line: u32,
    title: Option<String>,
    note: Option<String>,
    focus: Option<bool>,
    agent_id: Option<String>,
) -> CodeLocation {
    let aid = agent_id.unwrap_or_else(|| "local".to_string());
    state.record_open(
        &aid,
        path,
        start_line,
        end_line,
        title,
        note,
        focus.unwrap_or(true),
    )
}

#[tauri::command]
async fn query_branch(
    state: tauri::State<'_, Arc<HubState>>,
    path: String,
    symbol_name: String,
    depth: Option<u32>,
) -> Result<BranchGraph, String> {
    branch::build_branch_graph(state.inner().clone(), path, symbol_name, depth.unwrap_or(1)).await
}

#[tauri::command]
async fn run_burst_command(
    state: tauri::State<'_, Arc<HubState>>,
    req: RunCommandRequest,
) -> Result<StreamRun, String> {
    stream::run_command(state.inner().clone(), req).await
}

#[tauri::command]
async fn cancel_stream(
    state: tauri::State<'_, Arc<HubState>>,
    run_id: String,
) -> Result<(), String> {
    stream::cancel_stream(state.inner().clone(), &run_id).await
}

#[tauri::command]
fn clear_burst_widget(state: tauri::State<'_, Arc<HubState>>, widget_id: String) -> bool {
    state.clear_burst(&widget_id)
}

#[tauri::command]
fn save_burst_preset(
    state: tauri::State<'_, Arc<HubState>>,
    widget: BurstWidget,
    name: Option<String>,
) -> Result<PineburstConfig, String> {
    let mut cfg = state.config.read().expect("config lock poisoned").clone();
    let preset = BurstPreset {
        id: Uuid::new_v4().to_string(),
        name: name.unwrap_or_else(|| widget.title.clone()),
        description: None,
        scope: widget.scope,
        title: widget.title,
        components: widget.components,
        ui_uri: widget.ui_uri,
        ui_html: widget.ui_html,
    };
    cfg.presets.push(preset);
    config::save_config(&state.workspace_root(), &cfg)?;
    state.set_config(cfg.clone());
    Ok(cfg)
}

#[tauri::command]
fn apply_burst_preset(
    state: tauri::State<'_, Arc<HubState>>,
    preset_id: String,
) -> Result<BurstWidget, String> {
    let cfg = state.config.read().expect("config lock poisoned").clone();
    let preset = cfg
        .presets
        .into_iter()
        .find(|p| p.id == preset_id)
        .ok_or_else(|| format!("preset not found: {preset_id}"))?;
    let widget = BurstWidget {
        widget_id: format!("preset:{}", preset.id),
        scope: preset.scope,
        agent_id: None,
        agent_name: None,
        title: preset.title,
        components: preset.components,
        ui_uri: preset.ui_uri,
        ui_html: preset.ui_html,
        updated_at: chrono::Utc::now(),
    };
    state.upsert_burst(widget.clone());
    Ok(widget)
}

#[tauri::command]
fn delete_burst_preset(
    state: tauri::State<'_, Arc<HubState>>,
    preset_id: String,
) -> Result<PineburstConfig, String> {
    let mut cfg = state.config.read().expect("config lock poisoned").clone();
    cfg.presets.retain(|p| p.id != preset_id);
    config::save_config(&state.workspace_root(), &cfg)?;
    state.set_config(cfg.clone());
    Ok(cfg)
}

#[tauri::command]
fn update_config(
    state: tauri::State<'_, Arc<HubState>>,
    config: PineburstConfig,
) -> Result<PineburstConfig, String> {
    config::save_config(&state.workspace_root(), &config)?;
    state.set_config(config.clone());
    Ok(config)
}

pub fn run_gui(workspace_root: PathBuf, port: u16) {
    let cfg = config::load_config(&workspace_root);
    let hub_state = Arc::new(HubState::new(workspace_root, port, cfg));

    tauri::Builder::default()
        .manage(hub_state.clone())
        .setup(move |app| {
            let state_for_server = hub_state.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(err) = hub::start_hub_server(state_for_server, port).await {
                    tracing::error!("hub server exited: {err}");
                }
            });

            watcher::spawn_watcher(hub_state.clone());

            let app_handle = app.handle().clone();
            let mut rx = hub_state.subscribe();
            tauri::async_runtime::spawn(async move {
                while let Ok(event) = rx.recv().await {
                    let _ = app_handle.emit("pineburst:event", event);
                }
            });

            if let Some(window) = app.get_webview_window("main") {
                let _ = window.set_title("Pineburst");
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_snapshot,
            read_file_payload,
            open_location,
            query_branch,
            run_burst_command,
            cancel_stream,
            clear_burst_widget,
            save_burst_preset,
            apply_burst_preset,
            delete_burst_preset,
            update_config,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Pineburst Tauri application");
}
