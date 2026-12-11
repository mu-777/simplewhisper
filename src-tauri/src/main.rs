// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use simplewhisper_lib::transcribe::worker;

fn main() {
    // Whisper runs in a child process started from this same executable (transcribe/worker.rs).
    // Checked before Tauri starts, so the single-instance plugin never sees the worker.
    if std::env::args().nth(1).as_deref() == Some(worker::WORKER_ARG) {
        std::process::exit(worker::serve());
    }
    simplewhisper_lib::run()
}
