pub mod audio;
mod commands;
pub mod history;
pub mod models;
mod session;
pub mod settings;
pub mod transcribe;

use serde::Serialize;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WindowEvent};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

use session::AppState;
use settings::RecordMode;

const MAIN_WINDOW: &str = "main";

/// Which screen the UI should show when the window is brought up.
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum View {
    Recorder,
    History,
    Settings,
}

pub fn show_main_window(app: &AppHandle, view: Option<View>) {
    if let Some(w) = app.get_webview_window(MAIN_WINDOW) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
    if let Some(view) = view {
        let _ = app.emit("navigate", view);
    }
}

pub fn hide_main_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(MAIN_WINDOW) {
        let _ = w.hide();
    }
}

/// Replaces the registered global hotkey.
pub fn register_hotkey(app: &AppHandle, hotkey: &str) -> anyhow::Result<()> {
    let shortcut: Shortcut = hotkey
        .parse()
        .map_err(|e| anyhow::anyhow!("書式が正しくありません: {e}"))?;
    let gs = app.global_shortcut();
    gs.unregister_all()?;
    gs.register(shortcut)?;
    Ok(())
}

fn on_hotkey(app: &AppHandle, pressed: bool) {
    let state = app.state::<AppState>();
    let mode = state.settings.lock().unwrap().record_mode;
    match (mode, pressed) {
        (RecordMode::Toggle, true) => {
            if state.is_recording() {
                session::stop(app);
            } else {
                show_main_window(app, Some(View::Recorder));
                if state.is_idle() {
                    session::start(app);
                }
            }
        }
        // Key repeat sends more presses while held; only an idle session starts.
        (RecordMode::Hold, true) => {
            if state.is_idle() {
                show_main_window(app, Some(View::Recorder));
                session::start(app);
            }
        }
        (RecordMode::Hold, false) => {
            if state.is_recording() {
                session::stop(app);
            }
        }
        (RecordMode::Toggle, false) => {}
    }
}

fn build_tray(app: &tauri::App) -> tauri::Result<()> {
    let record = MenuItem::with_id(app, "record", "録音 / 停止", true, None::<&str>)?;
    let history = MenuItem::with_id(app, "history", "履歴", true, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", "設定", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "終了", true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&record, &history, &settings, &separator, &quit])?;

    let mut builder = TrayIconBuilder::with_id("main")
        .tooltip("simplewhisper")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "record" => {
                let state = app.state::<AppState>();
                if state.is_recording() {
                    session::stop(app);
                } else {
                    show_main_window(app, Some(View::Recorder));
                    session::start(app);
                }
            }
            "history" => show_main_window(app, Some(View::History)),
            "settings" => show_main_window(app, Some(View::Settings)),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle(), None);
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // Must be first: a second launch just brings up the running instance.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window(app, Some(View::Recorder));
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    on_hotkey(app, event.state() == ShortcutState::Pressed);
                })
                .build(),
        )
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let config_dir = app.path().app_config_dir()?;
            let data_dir = app.path().app_data_dir()?;
            app.manage(AppState::new(config_dir, data_dir));

            let hotkey = app
                .state::<AppState>()
                .settings
                .lock()
                .unwrap()
                .hotkey
                .clone();
            if let Err(e) = register_hotkey(app.handle(), &hotkey) {
                log::error!("failed to register hotkey {hotkey}: {e:#}");
            }
            build_tray(app)?;
            show_main_window(app.handle(), None);
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the window keeps the app resident in the tray.
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_settings,
            commands::set_settings,
            commands::get_status,
            commands::start_recording,
            commands::stop_recording,
            commands::cancel_recording,
            commands::list_input_devices,
            commands::list_models,
            commands::download_model,
            commands::cancel_download,
            commands::delete_model,
            commands::backend_info,
            commands::list_history,
            commands::get_history,
            commands::update_history_text,
            commands::delete_history,
            commands::retranscribe,
            commands::get_audio,
            commands::copy_text,
            commands::save_text,
            commands::export_audio,
            commands::hide_window,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
