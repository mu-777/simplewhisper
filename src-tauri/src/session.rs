//! Recording session: start → (level meter, optional live text) → stop → final transcription.
//!
//! Recording never stops on its own; only the user's stop/cancel ends it. Level/silence
//! reporting runs for every recording regardless of the live setting.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::Result;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_clipboard_manager::ClipboardExt;

use crate::audio::beep::{self, Tone};
use crate::audio::capture::{Capture, CaptureShared, Processing};
use crate::audio::{levels, resample};
use crate::history::{History, HistoryEntry};
use crate::models;
use crate::settings::Settings;
use crate::transcribe::whisper::{self, BackendInfo};
use crate::transcribe::worker::{self, WorkerTranscriber};
use crate::transcribe::{self, TranscribeOptions, Transcriber};

pub const EVENT_STATUS: &str = "status";
pub const EVENT_LEVEL: &str = "audio-level";
pub const EVENT_LIVE: &str = "live-text";

/// Recordings shorter than this are treated as accidental and discarded.
const MIN_RECORDING_MS: u64 = 300;
/// Less voice than this in the whole recording means "the mic picked up nothing".
const MIN_VOICED_MS: u64 = 300;
/// No callback for this long means the device stopped delivering audio.
const NO_DATA_MS: u64 = 1000;
const METER_INTERVAL: Duration = Duration::from_millis(50);
const LIVE_INTERVAL: Duration = Duration::from_millis(2000);
/// Live window length after which leading segments are committed.
const LIVE_COMMIT_SECS: f32 = 20.0;

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Status {
    Idle,
    Starting,
    Recording {
        device_name: String,
        sample_rate: u32,
        processing: Processing,
        live: bool,
        /// Recording is paused: audio is not kept until it resumes.
        paused: bool,
    },
    Transcribing {
        duration_ms: u64,
        model: String,
    },
    Done {
        entry: HistoryEntry,
    },
    Cancelled {
        reason: Option<String>,
    },
    Error {
        message: String,
        /// History entry that still holds the audio, if it was saved.
        entry_id: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct LevelEvent {
    pub elapsed_ms: u64,
    pub rms_db: f32,
    pub peak_db: f32,
    pub clipping: bool,
    /// Continuous time below the silence threshold.
    pub silent_ms: u64,
    pub voiced_ms: u64,
    /// The device has not delivered audio for a while.
    pub no_data: bool,
    pub device_error: Option<String>,
    /// Peak amplitude (0..1) of the audio received since the previous event.
    pub wave: f32,
}

#[derive(Debug, Clone, Serialize)]
pub struct LiveEvent {
    pub committed: String,
    pub tentative: String,
}

struct Recording {
    capture: Capture,
    settings: Settings,
    stop: Arc<AtomicBool>,
    workers: Vec<JoinHandle<()>>,
}

enum Phase {
    Idle,
    Starting {
        stop_requested: bool,
        cancel_requested: bool,
    },
    Recording(Box<Recording>),
    Transcribing {
        cancel: Arc<AtomicBool>,
    },
}

pub struct AppState {
    pub settings: Mutex<Settings>,
    pub config_dir: PathBuf,
    pub models_dir: PathBuf,
    pub history: History,
    /// This executable, started with `--transcribe-worker` to run Whisper (transcribe/worker.rs).
    pub worker_exe: PathBuf,
    /// Backend information, gathered once (it needs a worker process).
    backend: Mutex<Option<BackendInfo>>,
    phase: Mutex<Phase>,
    last_status: Mutex<Status>,
    /// Cancel flags of running model downloads, by model id.
    pub downloads: Mutex<std::collections::HashMap<String, Arc<AtomicBool>>>,
}

impl AppState {
    pub fn new(config_dir: PathBuf, data_dir: PathBuf) -> Self {
        Self {
            settings: Mutex::new(Settings::load(&config_dir)),
            config_dir,
            models_dir: data_dir.join("models"),
            history: History::new(data_dir.join("history")),
            worker_exe: std::env::current_exe().unwrap_or_default(),
            backend: Mutex::new(None),
            phase: Mutex::new(Phase::Idle),
            last_status: Mutex::new(Status::Idle),
            downloads: Mutex::new(Default::default()),
        }
    }

    pub fn status(&self) -> Status {
        self.last_status.lock().unwrap().clone()
    }

    pub fn is_recording(&self) -> bool {
        matches!(
            *self.phase.lock().unwrap(),
            Phase::Recording(_) | Phase::Starting { .. }
        )
    }

    pub fn is_idle(&self) -> bool {
        matches!(*self.phase.lock().unwrap(), Phase::Idle)
    }
}

fn state(app: &AppHandle) -> &AppState {
    app.state::<AppState>().inner()
}

fn set_status(app: &AppHandle, status: Status) {
    *state(app).last_status.lock().unwrap() = status.clone();
    let _ = app.emit(EVENT_STATUS, status);
}

fn play_tone(enabled: bool, tone: Tone) {
    if enabled && let Err(e) = beep::play(tone) {
        log::warn!("beep failed: {e}");
    }
}

/// Starts recording unless a session is already running. Returns immediately.
pub fn start(app: &AppHandle) {
    {
        let mut phase = state(app).phase.lock().unwrap();
        if !matches!(*phase, Phase::Idle) {
            return;
        }
        *phase = Phase::Starting {
            stop_requested: false,
            cancel_requested: false,
        };
    }
    set_status(app, Status::Starting);
    let app = app.clone();
    std::thread::spawn(move || {
        let settings = state(&app).settings.lock().unwrap().clone();
        // Beep before opening the mic so the tone is not recorded.
        play_tone(settings.sounds_enabled, Tone::Start);
        let capture =
            match Capture::start(settings.input_device.as_deref(), settings.voice_processing) {
                Ok(c) => c,
                Err(e) => {
                    *state(&app).phase.lock().unwrap() = Phase::Idle;
                    set_status(
                        &app,
                        Status::Error {
                            message: format!("{e:#}"),
                            entry_id: None,
                        },
                    );
                    return;
                }
            };

        let stop_flag = Arc::new(AtomicBool::new(false));
        let mut workers = vec![spawn_meter(
            &app,
            capture.shared.clone(),
            capture.sample_rate,
            &settings,
            stop_flag.clone(),
        )];
        if settings.live_enabled {
            workers.push(spawn_live(
                &app,
                capture.shared.clone(),
                capture.sample_rate,
                &settings,
                stop_flag.clone(),
            ));
        }
        let status = Status::Recording {
            device_name: capture.device_name.clone(),
            sample_rate: capture.sample_rate,
            processing: capture.processing.clone(),
            live: settings.live_enabled,
            paused: false,
        };
        let recording = Box::new(Recording {
            capture,
            settings,
            stop: stop_flag,
            workers,
        });

        let pending = {
            let mut phase = state(&app).phase.lock().unwrap();
            let pending = match &*phase {
                Phase::Starting {
                    stop_requested,
                    cancel_requested,
                } => (*stop_requested, *cancel_requested),
                _ => (false, false),
            };
            *phase = Phase::Recording(recording);
            pending
        };
        set_status(&app, status);
        match pending {
            (_, true) => cancel(&app),
            (true, _) => stop(&app),
            _ => {}
        }
    });
}

/// Pauses or resumes the running recording. Ignored when not recording.
pub fn set_paused(app: &AppHandle, paused: bool) {
    let st = state(app);
    {
        let phase = st.phase.lock().unwrap();
        let Phase::Recording(rec) = &*phase else {
            return;
        };
        rec.capture.shared.paused.store(paused, Ordering::Relaxed);
    }
    let mut status = st.status();
    if let Status::Recording { paused: p, .. } = &mut status {
        *p = paused;
        set_status(app, status);
    }
}

/// Pauses a running recording, or resumes a paused one.
pub fn toggle_pause(app: &AppHandle) {
    let paused = matches!(state(app).status(), Status::Recording { paused: true, .. });
    set_paused(app, !paused);
}

fn spawn_meter(
    app: &AppHandle,
    shared: Arc<CaptureShared>,
    rate: u32,
    settings: &Settings,
    stop: Arc<AtomicBool>,
) -> JoinHandle<()> {
    let app = app.clone();
    let threshold = settings.silence_threshold_db;
    std::thread::spawn(move || {
        let mut tracker = levels::SilenceTracker::new(threshold);
        let mut read = 0usize;
        while !stop.load(Ordering::Relaxed) {
            std::thread::sleep(METER_INTERVAL);
            let fresh: Vec<f32> = {
                let buf = shared.samples.lock().unwrap();
                let fresh = buf[read.min(buf.len())..].to_vec();
                read = buf.len();
                fresh
            };
            // Paused: nothing is recorded, so the time, the silence warning and the waveform
            // stand still until it resumes.
            if shared.paused.load(Ordering::Relaxed) {
                continue;
            }
            // Recorded length, not wall-clock time, so paused spans are not counted.
            let elapsed_ms = read as u64 * 1000 / rate.max(1) as u64;
            let wall_ms = shared.started.elapsed().as_millis() as u64;
            let rms_db = levels::to_db(levels::rms(&fresh));
            let peak = levels::peak(&fresh);
            let block_ms = if fresh.is_empty() {
                METER_INTERVAL.as_millis() as u64
            } else {
                fresh.len() as u64 * 1000 / rate as u64
            };
            tracker.update(rms_db, block_ms);
            let last = shared.last_data_ms.load(Ordering::Relaxed);
            let event = LevelEvent {
                elapsed_ms,
                rms_db,
                peak_db: levels::to_db(peak),
                clipping: peak >= levels::CLIP_LEVEL,
                silent_ms: tracker.silent_ms(),
                voiced_ms: tracker.voiced_ms(),
                no_data: wall_ms.saturating_sub(last) > NO_DATA_MS,
                device_error: shared.error.lock().unwrap().clone(),
                wave: peak.min(1.0),
            };
            let _ = app.emit(EVENT_LEVEL, event);
        }
    })
}

fn spawn_live(
    app: &AppHandle,
    shared: Arc<CaptureShared>,
    rate: u32,
    settings: &Settings,
    stop: Arc<AtomicBool>,
) -> JoinHandle<()> {
    let app = app.clone();
    let settings = settings.clone();
    std::thread::spawn(move || {
        let st = state(&app);
        let Ok(model_path) = models::path_for_id(&st.models_dir, &settings.live_model) else {
            return;
        };
        // One worker for the whole recording; it ends with this thread.
        let transcriber =
            WorkerTranscriber::new(st.worker_exe.clone(), model_path, settings.use_gpu);
        let options = TranscribeOptions {
            language: language_option(&settings.language),
            initial_prompt: settings.initial_prompt(),
            n_threads: transcribe::default_threads(true),
        };
        let mut committed_samples = 0usize;
        let mut committed_text = String::new();
        let mut next = Instant::now() + LIVE_INTERVAL;
        while !stop.load(Ordering::Relaxed) {
            if Instant::now() < next {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            let window: Vec<f32> = {
                let buf = shared.samples.lock().unwrap();
                buf[committed_samples.min(buf.len())..].to_vec()
            };
            if window.len() < rate as usize {
                next = Instant::now() + LIVE_INTERVAL;
                continue;
            }
            let Ok(audio) = resample::to_whisper_rate(&window, rate) else {
                break;
            };
            let transcript = match transcriber.transcribe(&audio, &options, stop.clone()) {
                Ok(t) => t,
                Err(e) => {
                    if !stop.load(Ordering::Relaxed) {
                        let _ = app.emit(
                            EVENT_LIVE,
                            LiveEvent {
                                committed: committed_text.clone(),
                                tentative: format!("(ライブ表示エラー: {e:#})"),
                            },
                        );
                    }
                    break;
                }
            };
            let segs = &transcript.segments;
            let window_secs = window.len() as f32 / rate as f32;
            let mut tentative_from = 0;
            if window_secs > LIVE_COMMIT_SECS && segs.len() >= 2 {
                // Commit everything except the last segment, which may still change.
                let keep = segs.len() - 1;
                committed_text = transcribe::join_segments(
                    std::iter::once(committed_text.as_str())
                        .chain(segs[..keep].iter().map(|s| s.text.as_str())),
                );
                committed_samples += (segs[keep - 1].end_ms as usize * rate as usize) / 1000;
                tentative_from = keep;
            }
            let tentative =
                transcribe::join_segments(segs[tentative_from..].iter().map(|s| s.text.as_str()));
            let _ = app.emit(
                EVENT_LIVE,
                LiveEvent {
                    committed: committed_text.clone(),
                    tentative,
                },
            );
            next = Instant::now() + LIVE_INTERVAL;
        }
    })
}

/// Backend and GPU information for the settings screen, gathered once in a worker process.
pub fn backend_info(app: &AppHandle) -> BackendInfo {
    let st = state(app);
    if let Some(info) = st.backend.lock().unwrap().clone() {
        return info;
    }
    let version = app.package_info().version.to_string();
    match worker::backend_info(&st.worker_exe) {
        Ok(mut info) => {
            info.app_version = version;
            *st.backend.lock().unwrap() = Some(info.clone());
            info
        }
        Err(e) => BackendInfo {
            gpu_backends: whisper::compiled_gpu_backends(),
            gpu_devices: Vec::new(),
            whisper_version: String::new(),
            app_version: version,
            build_id: option_env!("SIMPLEWHISPER_BUILD").map(str::to_string),
            system_info: format!("取得できませんでした: {e:#}"),
        },
    }
}

fn language_option(lang: &str) -> Option<String> {
    (lang != "auto" && !lang.is_empty()).then(|| lang.to_string())
}

/// Takes the running recording out of the session. The session moves straight to
/// `Transcribing` (stop) or `Idle` (cancel) so a new hotkey press cannot slip in between.
/// Returns `None` (and records the request) while the recording is still starting.
fn take_recording(app: &AppHandle, cancel: bool) -> Option<(Box<Recording>, Arc<AtomicBool>)> {
    let st = state(app);
    let mut phase = st.phase.lock().unwrap();
    match &mut *phase {
        Phase::Starting {
            stop_requested,
            cancel_requested,
        } => {
            if cancel {
                *cancel_requested = true;
            } else {
                *stop_requested = true;
            }
            None
        }
        Phase::Recording(_) => {
            let flag = Arc::new(AtomicBool::new(false));
            let next = if cancel {
                Phase::Idle
            } else {
                Phase::Transcribing {
                    cancel: flag.clone(),
                }
            };
            let Phase::Recording(rec) = std::mem::replace(&mut *phase, next) else {
                unreachable!()
            };
            Some((rec, flag))
        }
        _ => None,
    }
}

fn finish_workers(rec: &mut Recording) {
    rec.stop.store(true, Ordering::Relaxed);
    for w in rec.workers.drain(..) {
        let _ = w.join();
    }
}

/// Discards the current recording, or aborts a running transcription.
pub fn cancel(app: &AppHandle) {
    {
        let st = state(app);
        let phase = st.phase.lock().unwrap();
        if let Phase::Transcribing { cancel } = &*phase {
            cancel.store(true, Ordering::Relaxed);
            return;
        }
    }
    if let Some((mut rec, _)) = take_recording(app, true) {
        finish_workers(&mut rec);
        let sounds = rec.settings.sounds_enabled;
        drop(rec.capture.stop());
        set_status(app, Status::Cancelled { reason: None });
        play_tone(sounds, Tone::Stop);
    }
}

/// Stops recording and transcribes in the background.
pub fn stop(app: &AppHandle) {
    let Some((mut rec, cancel_flag)) = take_recording(app, false) else {
        return;
    };
    finish_workers(&mut rec);
    let Recording {
        capture, settings, ..
    } = *rec;
    let rate = capture.sample_rate;
    let device_name = capture.device_name.clone();
    let processing = capture.processing.clone();
    let samples = capture.stop();
    let duration_ms = samples.len() as u64 * 1000 / rate.max(1) as u64;

    let sounds = settings.sounds_enabled;
    std::thread::spawn(move || play_tone(sounds, Tone::Stop));

    if duration_ms < MIN_RECORDING_MS {
        *state(app).phase.lock().unwrap() = Phase::Idle;
        set_status(
            app,
            Status::Cancelled {
                reason: Some("録音が短すぎるため破棄しました".into()),
            },
        );
        return;
    }

    set_status(
        app,
        Status::Transcribing {
            duration_ms,
            model: settings.model.clone(),
        },
    );

    let app = app.clone();
    std::thread::spawn(move || {
        let result = transcribe_new(
            &app,
            &settings,
            &samples,
            rate,
            &device_name,
            processing,
            cancel_flag.clone(),
        );
        *state(&app).phase.lock().unwrap() = Phase::Idle;
        match result {
            Ok(entry) => {
                if settings.auto_copy && !entry.text.is_empty() {
                    let _ = app.clipboard().write_text(entry.text.clone());
                }
                set_status(&app, Status::Done { entry });
            }
            Err((e, entry_id)) => {
                if cancel_flag.load(Ordering::Relaxed) {
                    if let Some(id) = entry_id {
                        let _ = state(&app).history.delete(&id);
                    }
                    set_status(&app, Status::Cancelled { reason: None });
                } else {
                    set_status(
                        &app,
                        Status::Error {
                            message: format!("{e:#}"),
                            entry_id,
                        },
                    );
                }
            }
        }
    });
}

type TranscribeError = (anyhow::Error, Option<String>);

fn transcribe_new(
    app: &AppHandle,
    settings: &Settings,
    samples: &[f32],
    rate: u32,
    device_name: &str,
    processing: Processing,
    cancel: Arc<AtomicBool>,
) -> std::result::Result<HistoryEntry, TranscribeError> {
    let st = state(app);
    let duration_ms = samples.len() as u64 * 1000 / rate.max(1) as u64;
    let audio = resample::to_whisper_rate(samples, rate).map_err(|e| (e, None))?;
    let id = History::new_id();
    st.history.save_audio(&id, &audio).map_err(|e| (e, None))?;

    let mut entry = HistoryEntry {
        id: id.clone(),
        created_at: chrono::Local::now().to_rfc3339(),
        duration_ms,
        device_name: device_name.to_string(),
        audio_processing: processing,
        model: String::new(),
        transcript: Default::default(),
        text: String::new(),
        processing_ms: 0,
        warning: None,
    };

    let voiced = levels::voiced_ms(
        &audio,
        resample::WHISPER_RATE,
        settings.silence_threshold_db,
    );
    if voiced < MIN_VOICED_MS {
        // Whisper tends to hallucinate stock phrases on silence, so do not transcribe it.
        entry.warning = Some(format!(
            "音声がほとんど入っていませんでした(マイク: {device_name})。マイクの選択や OS の入力音量を確認してください"
        ));
        st.history.save(&entry).map_err(|e| (e, Some(id.clone())))?;
        return Ok(entry);
    }

    run_transcription(app, settings, &settings.model, &audio, &mut entry, cancel)
        .map_err(|e| (e, Some(id.clone())))?;
    Ok(entry)
}

fn run_transcription(
    app: &AppHandle,
    settings: &Settings,
    model_id: &str,
    audio_16k: &[f32],
    entry: &mut HistoryEntry,
    cancel: Arc<AtomicBool>,
) -> Result<()> {
    let st = state(app);
    let model_path = models::path_for_id(&st.models_dir, model_id)?;
    // A worker just for this transcription: it exits afterwards, giving back all GPU memory.
    let transcriber = WorkerTranscriber::new(st.worker_exe.clone(), model_path, settings.use_gpu);
    let options = TranscribeOptions {
        language: language_option(&settings.language),
        initial_prompt: settings.initial_prompt(),
        n_threads: transcribe::default_threads(false),
    };
    let started = Instant::now();
    let transcript = transcriber.transcribe(audio_16k, &options, cancel)?;
    entry.processing_ms = started.elapsed().as_millis() as u64;
    entry.model = model_id.to_string();
    entry.text = transcript.text(settings.segment_newlines);
    entry.transcript = transcript;
    entry.warning = None;
    st.history.save(entry)?;
    Ok(())
}

/// Transcribes a saved recording again (e.g. with a larger model).
pub fn retranscribe(app: &AppHandle, id: &str, model_id: &str) -> Result<()> {
    let st = state(app);
    let mut entry = st.history.get(id)?;
    let audio_path = st.history.audio_path(id)?;
    let cancel_flag = Arc::new(AtomicBool::new(false));
    {
        let mut phase = st.phase.lock().unwrap();
        if !matches!(*phase, Phase::Idle) {
            anyhow::bail!("録音中または処理中です");
        }
        *phase = Phase::Transcribing {
            cancel: cancel_flag.clone(),
        };
    }
    let settings = st.settings.lock().unwrap().clone();
    set_status(
        app,
        Status::Transcribing {
            duration_ms: entry.duration_ms,
            model: model_id.to_string(),
        },
    );
    let app = app.clone();
    let model_id = model_id.to_string();
    std::thread::spawn(move || {
        let result = (|| -> Result<()> {
            let (samples, rate) = crate::audio::wav::read_mono(&audio_path)?;
            let audio = resample::to_whisper_rate(&samples, rate)?;
            run_transcription(
                &app,
                &settings,
                &model_id,
                &audio,
                &mut entry,
                cancel_flag.clone(),
            )
        })();
        *state(&app).phase.lock().unwrap() = Phase::Idle;
        match result {
            Ok(()) => set_status(&app, Status::Done { entry }),
            Err(_) if cancel_flag.load(Ordering::Relaxed) => {
                set_status(&app, Status::Cancelled { reason: None })
            }
            Err(e) => set_status(
                &app,
                Status::Error {
                    message: format!("{e:#}"),
                    entry_id: Some(entry.id.clone()),
                },
            ),
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_option_maps_auto_to_none() {
        assert_eq!(language_option("auto"), None);
        assert_eq!(language_option(""), None);
        assert_eq!(language_option("ja").as_deref(), Some("ja"));
    }
}
