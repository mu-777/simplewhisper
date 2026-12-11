//! whisper.cpp engine (via whisper-rs). Loaded models are cached and shared between calls.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Once};

use anyhow::{Context, Result, anyhow};
use serde::{Deserialize, Serialize};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

use super::{Segment, TranscribeOptions, Transcriber, Transcript};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ModelKey {
    path: PathBuf,
    use_gpu: bool,
}

#[derive(Default)]
pub struct WhisperEngine {
    contexts: Mutex<HashMap<ModelKey, Arc<WhisperContext>>>,
}

static LOGGING: Once = Once::new();

impl WhisperEngine {
    pub fn new() -> Self {
        // Route whisper.cpp/ggml logs away from stdout.
        LOGGING.call_once(whisper_rs::install_logging_hooks);
        Self::default()
    }

    /// Loads (or reuses) a model. Loading takes seconds, so callers preload when recording starts.
    pub fn load(&self, model_path: &Path, use_gpu: bool) -> Result<Arc<WhisperContext>> {
        let key = ModelKey {
            path: model_path.to_path_buf(),
            use_gpu,
        };
        if let Some(ctx) = self.contexts.lock().unwrap().get(&key) {
            return Ok(ctx.clone());
        }
        if !model_path.exists() {
            return Err(anyhow!(
                "モデルファイルがありません: {}。設定画面からダウンロードしてください",
                model_path.display()
            ));
        }
        let mut params = WhisperContextParameters::default();
        params.use_gpu(use_gpu && gpu_compiled());
        let path_str = model_path
            .to_str()
            .context("model path is not valid UTF-8")?;
        let ctx = Arc::new(
            WhisperContext::new_with_params(path_str, params)
                .map_err(|e| anyhow!("モデルを読み込めません ({}): {e}", model_path.display()))?,
        );
        self.contexts.lock().unwrap().insert(key, ctx.clone());
        Ok(ctx)
    }

    /// Drops cached models that are not in `keep`.
    pub fn retain(&self, keep: &[(&Path, bool)]) {
        self.contexts
            .lock()
            .unwrap()
            .retain(|k, _| keep.iter().any(|(p, g)| k.path == *p && k.use_gpu == *g));
    }

    /// Drops every cached model, giving its (GPU) memory back. A transcription still running
    /// keeps its own reference until it ends.
    pub fn release_all(&self) {
        self.contexts.lock().unwrap().clear();
    }

    pub fn bind(&self, model_path: PathBuf, use_gpu: bool) -> BoundWhisper<'_> {
        BoundWhisper {
            engine: self,
            model_path,
            use_gpu,
        }
    }
}

/// A [`Transcriber`] for one specific model file.
pub struct BoundWhisper<'a> {
    engine: &'a WhisperEngine,
    model_path: PathBuf,
    use_gpu: bool,
}

impl Transcriber for BoundWhisper<'_> {
    fn transcribe(
        &self,
        audio_16k: &[f32],
        options: &TranscribeOptions,
        cancel: Arc<AtomicBool>,
    ) -> Result<Transcript> {
        let ctx = self.engine.load(&self.model_path, self.use_gpu)?;
        let mut state = ctx.create_state().map_err(|e| anyhow!("{e}"))?;

        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 5 });
        let language = options.language.clone().unwrap_or_else(|| "auto".into());
        params.set_language(Some(&language));
        params.set_n_threads(options.n_threads);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        params.set_suppress_blank(true);
        params.set_suppress_nst(true);
        // Each call is independent; carrying context between windows invites repetition loops.
        params.set_no_context(true);
        if let Some(prompt) = &options.initial_prompt {
            params.set_initial_prompt(&prompt.replace('\0', ""));
        }
        let abort = cancel.clone();
        // Must be passed as `Box<dyn FnMut>`: whisper-rs 0.16 stores the closure double-boxed but
        // its trampoline reads it as `F`, so a plain closure is read as garbage (aborts at random,
        // whisper_full returns -6). With F = Box<dyn FnMut> the two layouts match.
        let abort_fn: Box<dyn FnMut() -> bool> = Box::new(move || abort.load(Ordering::Relaxed));
        params.set_abort_callback_safe(abort_fn);

        // whisper.cpp rejects inputs shorter than 100 ms; pad very short clips with silence.
        let min_len = 16_000 + 1600;
        let padded;
        let audio = if audio_16k.len() < min_len {
            padded = [audio_16k, &vec![0.0; min_len - audio_16k.len()]].concat();
            &padded[..]
        } else {
            audio_16k
        };

        let result = state.full(params, audio);
        if cancel.load(Ordering::Relaxed) {
            return Err(anyhow!("cancelled"));
        }
        result.map_err(|e| anyhow!("文字起こしに失敗しました: {e}"))?;

        let segments = state
            .as_iter()
            .map(|seg| Segment {
                // whisper timestamps are in centiseconds
                start_ms: (seg.start_timestamp().max(0) as u64) * 10,
                end_ms: (seg.end_timestamp().max(0) as u64) * 10,
                text: seg
                    .to_str_lossy()
                    .map(|s| s.trim().to_string())
                    .unwrap_or_default(),
                speaker: None,
            })
            .filter(|s| !s.text.is_empty())
            .collect();
        let detected =
            whisper_rs::get_lang_str(state.full_lang_id_from_state()).map(str::to_string);
        Ok(Transcript {
            segments,
            language: detected.or(options.language.clone()),
        })
    }
}

pub fn gpu_compiled() -> bool {
    cfg!(any(
        feature = "cuda",
        feature = "vulkan",
        target_os = "macos"
    ))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackendInfo {
    /// GPU backends compiled into this build ("CUDA", "Vulkan", "Metal").
    pub gpu_backends: Vec<String>,
    /// GPU devices visible to the Vulkan backend (empty for other builds).
    pub gpu_devices: Vec<String>,
    pub whisper_version: String,
    /// App version (package.json via tauri.conf.json) plus the CI build id, if any.
    pub app_version: String,
    /// Commit/tag the binary was built from (set by CI through `SIMPLEWHISPER_BUILD`).
    pub build_id: Option<String>,
    /// whisper.cpp's own system info line (CPU features and backends).
    pub system_info: String,
}

/// GPU backends compiled into this build. Does not touch the GPU.
pub fn compiled_gpu_backends() -> Vec<String> {
    let mut gpu_backends = Vec::new();
    if cfg!(feature = "cuda") {
        gpu_backends.push("CUDA".to_string());
    }
    if cfg!(feature = "vulkan") {
        gpu_backends.push("Vulkan".to_string());
    }
    if cfg!(target_os = "macos") {
        gpu_backends.push("Metal".to_string());
    }
    gpu_backends
}

/// Full backend information. Initializes the GPU backend (lists devices), so the app calls it
/// only in a worker process ([`super::worker::backend_info`]).
pub fn backend_info(app_version: &str) -> BackendInfo {
    let gpu_backends = compiled_gpu_backends();
    #[cfg(feature = "vulkan")]
    let gpu_devices = whisper_rs::vulkan::list_devices()
        .into_iter()
        .map(|d| d.name)
        .collect();
    #[cfg(not(feature = "vulkan"))]
    let gpu_devices = Vec::new();
    BackendInfo {
        gpu_backends,
        gpu_devices,
        whisper_version: whisper_rs::get_whisper_version().to_string(),
        app_version: app_version.to_string(),
        build_id: option_env!("SIMPLEWHISPER_BUILD").map(str::to_string),
        system_info: whisper_rs::print_system_info().trim().to_string(),
    }
}
