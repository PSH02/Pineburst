use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::UpdaterExt;
use tokio::sync::Mutex;

pub const UPDATE_EVENT_NAME: &str = "pineburst:update";
pub const DEFAULT_UPDATE_ENDPOINT: &str =
    "https://github.com/PSH02/Pineburst/releases/latest/download/latest.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdatePhase {
    Idle,
    Checking,
    Available,
    UpToDate,
    Downloading,
    Ready,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateStatusPayload {
    pub current_version: String,
    pub default_endpoint: String,
    pub status: UpdatePhase,
    pub available_version: Option<String>,
    pub body: Option<String>,
    pub date: Option<String>,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub error: Option<String>,
}

impl UpdateStatusPayload {
    pub fn idle(current_version: String) -> Self {
        Self {
            current_version,
            default_endpoint: DEFAULT_UPDATE_ENDPOINT.to_string(),
            status: UpdatePhase::Idle,
            available_version: None,
            body: None,
            date: None,
            downloaded_bytes: 0,
            total_bytes: None,
            error: None,
        }
    }
}

pub struct UpdaterState {
    pub status: Mutex<UpdateStatusPayload>,
}

impl UpdaterState {
    pub fn new(current_version: String) -> Self {
        Self {
            status: Mutex::new(UpdateStatusPayload::idle(current_version)),
        }
    }
}

async fn set_and_emit(app: &AppHandle, payload: UpdateStatusPayload) -> UpdateStatusPayload {
    if let Some(state) = app.try_state::<Arc<UpdaterState>>() {
        let mut guard = state.status.lock().await;
        *guard = payload.clone();
    }
    let _ = app.emit(UPDATE_EVENT_NAME, &payload);
    payload
}

fn build_updater(
    app: &AppHandle,
    endpoint: Option<&str>,
) -> Result<tauri_plugin_updater::Updater, String> {
    let mut builder = app.updater_builder();
    if let Some(raw) = endpoint.map(str::trim).filter(|s| !s.is_empty()) {
        let parsed = raw
            .parse::<tauri::Url>()
            .map_err(|e| format!("Invalid update endpoint URL '{raw}': {e}"))?;
        builder = builder
            .endpoints(vec![parsed])
            .map_err(|e| format!("Failed to configure update endpoint: {e}"))?;
    }
    builder
        .build()
        .map_err(|e| format!("Failed to initialize updater: {e}"))
}

pub async fn perform_check(
    app: &AppHandle,
    endpoint: Option<&str>,
    silent_on_error: bool,
) -> Result<UpdateStatusPayload, String> {
    let current_version = app.package_info().version.to_string();
    set_and_emit(
        app,
        UpdateStatusPayload {
            current_version: current_version.clone(),
            default_endpoint: DEFAULT_UPDATE_ENDPOINT.to_string(),
            status: UpdatePhase::Checking,
            available_version: None,
            body: None,
            date: None,
            downloaded_bytes: 0,
            total_bytes: None,
            error: None,
        },
    )
    .await;

    let updater = match build_updater(app, endpoint) {
        Ok(u) => u,
        Err(err) => {
            let next_status = if silent_on_error {
                UpdatePhase::Idle
            } else {
                UpdatePhase::Error
            };
            let payload = set_and_emit(
                app,
                UpdateStatusPayload {
                    current_version,
                    default_endpoint: DEFAULT_UPDATE_ENDPOINT.to_string(),
                    status: next_status,
                    available_version: None,
                    body: None,
                    date: None,
                    downloaded_bytes: 0,
                    total_bytes: None,
                    error: if silent_on_error { None } else { Some(err.clone()) },
                },
            )
            .await;
            return if silent_on_error {
                Ok(payload)
            } else {
                Err(err)
            };
        }
    };

    match updater.check().await {
        Ok(Some(update)) => {
            let payload = set_and_emit(
                app,
                UpdateStatusPayload {
                    current_version,
                    default_endpoint: DEFAULT_UPDATE_ENDPOINT.to_string(),
                    status: UpdatePhase::Available,
                    available_version: Some(update.version.clone()),
                    body: update.body.clone(),
                    date: update.date.as_ref().map(|d| d.to_string()),
                    downloaded_bytes: 0,
                    total_bytes: None,
                    error: None,
                },
            )
            .await;
            Ok(payload)
        }
        Ok(None) => {
            let payload = set_and_emit(
                app,
                UpdateStatusPayload {
                    current_version,
                    default_endpoint: DEFAULT_UPDATE_ENDPOINT.to_string(),
                    status: UpdatePhase::UpToDate,
                    available_version: None,
                    body: None,
                    date: None,
                    downloaded_bytes: 0,
                    total_bytes: None,
                    error: None,
                },
            )
            .await;
            Ok(payload)
        }
        Err(err) => {
            let msg = format!("Update check failed: {err}");
            if silent_on_error {
                tracing::debug!("{msg}");
                let payload = set_and_emit(
                    app,
                    UpdateStatusPayload::idle(current_version),
                )
                .await;
                return Ok(payload);
            }
            let _ = set_and_emit(
                app,
                UpdateStatusPayload {
                    current_version,
                    default_endpoint: DEFAULT_UPDATE_ENDPOINT.to_string(),
                    status: UpdatePhase::Error,
                    available_version: None,
                    body: None,
                    date: None,
                    downloaded_bytes: 0,
                    total_bytes: None,
                    error: Some(msg.clone()),
                },
            )
            .await;
            Err(msg)
        }
    }
}

pub async fn perform_install(app: &AppHandle, endpoint: Option<&str>) -> Result<(), String> {
    let current_version = app.package_info().version.to_string();
    let updater = build_updater(app, endpoint)?;

    let Some(update) = updater
        .check()
        .await
        .map_err(|e| format!("Update check failed: {e}"))?
    else {
        set_and_emit(
            app,
            UpdateStatusPayload {
                current_version,
                default_endpoint: DEFAULT_UPDATE_ENDPOINT.to_string(),
                status: UpdatePhase::UpToDate,
                available_version: None,
                body: None,
                date: None,
                downloaded_bytes: 0,
                total_bytes: None,
                error: None,
            },
        )
        .await;
        return Ok(());
    };

    let available_version = update.version.clone();
    let body = update.body.clone();
    let date = update.date.as_ref().map(|d| d.to_string());

    let downloaded = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let downloaded_for_cb = downloaded.clone();
    let app_for_progress = app.clone();
    let cur_for_progress = current_version.clone();
    let ver_for_progress = available_version.clone();
    let body_for_progress = body.clone();
    let date_for_progress = date.clone();

    let app_for_finish = app.clone();
    let cur_for_finish = current_version.clone();
    let ver_for_finish = available_version.clone();
    let body_for_finish = body.clone();
    let date_for_finish = date.clone();

    update
        .download_and_install(
            move |chunk_length, content_length| {
                let total_downloaded = downloaded_for_cb
                    .fetch_add(chunk_length as u64, std::sync::atomic::Ordering::Relaxed)
                    + chunk_length as u64;
                let _ = app_for_progress.emit(
                    UPDATE_EVENT_NAME,
                    UpdateStatusPayload {
                        current_version: cur_for_progress.clone(),
                        default_endpoint: DEFAULT_UPDATE_ENDPOINT.to_string(),
                        status: UpdatePhase::Downloading,
                        available_version: Some(ver_for_progress.clone()),
                        body: body_for_progress.clone(),
                        date: date_for_progress.clone(),
                        downloaded_bytes: total_downloaded,
                        total_bytes: content_length,
                        error: None,
                    },
                );
            },
            move || {
                let _ = app_for_finish.emit(
                    UPDATE_EVENT_NAME,
                    UpdateStatusPayload {
                        current_version: cur_for_finish.clone(),
                        default_endpoint: DEFAULT_UPDATE_ENDPOINT.to_string(),
                        status: UpdatePhase::Ready,
                        available_version: Some(ver_for_finish.clone()),
                        body: body_for_finish.clone(),
                        date: date_for_finish.clone(),
                        downloaded_bytes: 0,
                        total_bytes: None,
                        error: None,
                    },
                );
            },
        )
        .await
        .map_err(|e| {
            let msg = format!("Update install failed: {e}");
            let _ = app.emit(
                UPDATE_EVENT_NAME,
                UpdateStatusPayload {
                    current_version: current_version.clone(),
                    default_endpoint: DEFAULT_UPDATE_ENDPOINT.to_string(),
                    status: UpdatePhase::Error,
                    available_version: Some(available_version.clone()),
                    body: body.clone(),
                    date: date.clone(),
                    downloaded_bytes: 0,
                    total_bytes: None,
                    error: Some(msg.clone()),
                },
            );
            msg
        })?;

    app.restart();
}

pub fn spawn_background_updater(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(5)).await;
        let _ = perform_check(&app, None, true).await;

        let mut interval = tokio::time::interval(Duration::from_secs(6 * 60 * 60));
        interval.tick().await;
        loop {
            interval.tick().await;
            let _ = perform_check(&app, None, true).await;
        }
    });
}
