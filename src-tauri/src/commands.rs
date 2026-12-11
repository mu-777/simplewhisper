//! Tauri commands exposed to the UI. Errors are returned as display strings.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_clipboard_manager::ClipboardExt;

use crate::audio::capture::{self, InputDevice};
use crate::history::HistoryEntry;
use crate::models::{self, ModelStatus};
use crate::session::{self, AppState, Status};
use crate::settings::Settings;
use crate::transcribe::whisper::BackendInfo;

type CmdResult<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn anyhow_err(e: anyhow::Error) -> String {
    format!("{e:#}")
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Settings {
    state.settings.lock().unwrap().clone()
}

#[tauri::command]
pub fn set_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    settings: Settings,
) -> CmdResult<Settings> {
    let old = state.settings.lock().unwrap().clone();
    if old.hotkey != settings.hotkey
        && let Err(e) = crate::register_hotkey(&app, &settings.hotkey)
    {
        // Keep the previous hotkey working.
        let _ = crate::register_hotkey(&app, &old.hotkey);
        return Err(format!(
            "ホットキーを登録できません ({}): {e:#}",
            settings.hotkey
        ));
    }
    settings.save(&state.config_dir).map_err(anyhow_err)?;
    *state.settings.lock().unwrap() = settings.clone();
    Ok(settings)
}

#[tauri::command]
pub fn get_status(state: State<'_, AppState>) -> Status {
    state.status()
}

#[tauri::command]
pub fn start_recording(app: AppHandle) {
    session::start(&app);
}

#[tauri::command]
pub fn stop_recording(app: AppHandle) {
    session::stop(&app);
}

#[tauri::command]
pub fn pause_recording(app: AppHandle, paused: bool) {
    session::set_paused(&app, paused);
}

#[tauri::command]
pub fn cancel_recording(app: AppHandle) {
    session::cancel(&app);
}

#[tauri::command]
pub fn list_input_devices() -> CmdResult<Vec<InputDevice>> {
    capture::list_input_devices().map_err(anyhow_err)
}

#[tauri::command]
pub fn list_models(state: State<'_, AppState>) -> Vec<ModelStatus> {
    models::statuses(&state.models_dir)
}

#[derive(Clone, Serialize)]
struct DownloadEvent {
    id: String,
    downloaded: u64,
    total: Option<u64>,
    done: bool,
    error: Option<String>,
}

#[tauri::command]
pub async fn download_model(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> CmdResult<()> {
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut downloads = state.downloads.lock().unwrap();
        if downloads.contains_key(&id) {
            return Err("ダウンロード中です".into());
        }
        downloads.insert(id.clone(), cancel.clone());
    }
    let models_dir = state.models_dir.clone();
    let mut last_emit = std::time::Instant::now();
    let result = models::download(&models_dir, &id, |downloaded, total| {
        if last_emit.elapsed().as_millis() >= 200 {
            last_emit = std::time::Instant::now();
            let _ = app.emit(
                "model-download",
                DownloadEvent {
                    id: id.clone(),
                    downloaded,
                    total,
                    done: false,
                    error: None,
                },
            );
        }
        !cancel.load(Ordering::Relaxed)
    })
    .await;
    state.downloads.lock().unwrap().remove(&id);
    let error = result.as_ref().err().map(|e| format!("{e:#}"));
    let _ = app.emit(
        "model-download",
        DownloadEvent {
            id: id.clone(),
            downloaded: 0,
            total: None,
            done: true,
            error: error.clone(),
        },
    );
    result.map(|_| ()).map_err(anyhow_err)
}

#[tauri::command]
pub fn cancel_download(state: State<'_, AppState>, id: String) {
    if let Some(flag) = state.downloads.lock().unwrap().get(&id) {
        flag.store(true, Ordering::Relaxed);
    }
}

#[tauri::command]
pub fn delete_model(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    models::delete(&state.models_dir, &id).map_err(anyhow_err)
}

/// Runs a worker process (a second or so), so it is async: a sync command would block the UI.
#[tauri::command]
pub async fn backend_info(app: AppHandle) -> CmdResult<BackendInfo> {
    tauri::async_runtime::spawn_blocking(move || session::backend_info(&app))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_history(state: State<'_, AppState>) -> CmdResult<Vec<HistoryEntry>> {
    state.history.list().map_err(anyhow_err)
}

#[tauri::command]
pub fn get_history(state: State<'_, AppState>, id: String) -> CmdResult<HistoryEntry> {
    state.history.get(&id).map_err(anyhow_err)
}

#[tauri::command]
pub fn update_history_text(
    state: State<'_, AppState>,
    id: String,
    text: String,
) -> CmdResult<HistoryEntry> {
    state.history.update_text(&id, &text).map_err(anyhow_err)
}

#[tauri::command]
pub fn delete_history(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    state.history.delete(&id).map_err(anyhow_err)
}

#[tauri::command]
pub fn retranscribe(app: AppHandle, id: String, model: String) -> CmdResult<()> {
    session::retranscribe(&app, &id, &model).map_err(anyhow_err)
}

/// WAV bytes of a recording, for in-app playback.
#[tauri::command]
pub fn get_audio(state: State<'_, AppState>, id: String) -> CmdResult<Response> {
    let path = state.history.audio_path(&id).map_err(anyhow_err)?;
    let bytes = std::fs::read(path).map_err(err)?;
    Ok(Response::new(bytes))
}

#[tauri::command]
pub fn copy_text(app: AppHandle, text: String) -> CmdResult<()> {
    app.clipboard().write_text(text).map_err(err)
}

#[tauri::command]
pub fn save_text(path: String, text: String) -> CmdResult<()> {
    std::fs::write(path, text).map_err(err)
}

#[tauri::command]
pub fn export_audio(state: State<'_, AppState>, id: String, path: String) -> CmdResult<()> {
    let src = state.history.audio_path(&id).map_err(anyhow_err)?;
    std::fs::copy(src, path).map(|_| ()).map_err(err)
}

#[tauri::command]
pub fn hide_window(app: AppHandle) {
    crate::hide_main_window(&app);
}
