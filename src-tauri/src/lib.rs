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

/// The tray menu's record item, kept so its hotkey label can follow the settings.
struct TrayRecordItem(MenuItem<tauri::Wry>);

/// Replaces the registered global hotkey.
pub fn register_hotkey(app: &AppHandle, hotkey: &str) -> anyhow::Result<()> {
    let shortcut: Shortcut = hotkey
        .parse()
        .map_err(|e| anyhow::anyhow!("書式が正しくありません: {e}"))?;
    let gs = app.global_shortcut();
    gs.unregister_all()?;
    gs.register(shortcut)?;
    if let Some(item) = app.try_state::<TrayRecordItem>() {
        show_hotkey_in_menu(&item.0, hotkey);
    }
    Ok(())
}

/// Shows the hotkey beside the menu item (right-aligned on Windows, as key symbols on macOS).
/// The accelerator only labels the item: the global shortcut is what records.
fn show_hotkey_in_menu(item: &MenuItem<tauri::Wry>, hotkey: &str) {
    if let Err(e) = item.set_accelerator(Some(hotkey)) {
        log::warn!("cannot show hotkey {hotkey} in the tray menu: {e}");
        let _ = item.set_accelerator(None::<&str>);
    }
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
    let hotkey = app
        .state::<AppState>()
        .settings
        .lock()
        .unwrap()
        .hotkey
        .clone();
    show_hotkey_in_menu(&record, &hotkey);
    app.manage(TrayRecordItem(record.clone()));
    let pause = MenuItem::with_id(app, "pause", "一時停止 / 再開", true, None::<&str>)?;
    let history = MenuItem::with_id(app, "history", "履歴", true, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", "設定", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "終了", true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(
        app,
        &[&record, &pause, &history, &settings, &separator, &quit],
    )?;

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
            "pause" => session::toggle_pause(app),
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

/// Set to a folder to keep settings, models and history there instead of the OS app folders.
/// Verification runs use it (.claude/skills/verify-app) so they never touch the user's
/// data and can run beside an installed copy.
const ISOLATED_DIR_ENV: &str = "SIMPLEWHISPER_DIR";

fn isolated_dir() -> Option<std::path::PathBuf> {
    std::env::var_os(ISOLATED_DIR_ENV)
        .filter(|v| !v.is_empty())
        .map(Into::into)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let isolated = isolated_dir();
    let mut builder = tauri::Builder::default();
    if isolated.is_none() {
        // Must be first: a second launch just brings up the running instance.
        // An isolated instance skips it so it can run beside the user's.
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window(app, Some(View::Recorder));
        }));
    }
    builder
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
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let (config_dir, data_dir) = match isolated {
                Some(dir) => (dir.join("config"), dir.join("data")),
                None => (app.path().app_config_dir()?, app.path().app_data_dir()?),
            };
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
            commands::pause_recording,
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
