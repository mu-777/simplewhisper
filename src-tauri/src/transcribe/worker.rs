//! Whisper runs in a child process: the app's own executable started with [`WORKER_ARG`].
//!
//! ggml keeps its GPU device context for the life of the process, even after every model is
//! dropped (about 70 MB of the dev machine's Vulkan GPU; CUDA keeps more). Running inference in a
//! worker that exits afterwards gives all of it back to the OS, so the app holds no GPU resources
//! outside a transcription. The app process itself never initializes a GPU backend.
//! See docs/decisions/20261211-gpu-release.md.
//!
//! Protocol over stdin/stdout: one JSON request line, followed for `transcribe` by the audio as
//! little-endian f32; one response line starting with [`RESPONSE_PREFIX`]. Other stdout lines
//! (a library printing) are skipped. A worker serves requests until stdin closes; cancelling a
//! transcription kills it.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};

use super::whisper::{BackendInfo, WhisperEngine};
use super::{TranscribeOptions, Transcriber, Transcript};

/// Command-line argument that makes the executable serve as a worker (see main.rs).
pub const WORKER_ARG: &str = "--transcribe-worker";
const RESPONSE_PREFIX: &str = "@@simplewhisper-worker ";

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Request {
    Transcribe {
        model_path: PathBuf,
        use_gpu: bool,
        language: Option<String>,
        initial_prompt: Option<String>,
        n_threads: i32,
        /// Number of f32 samples that follow the line.
        samples: usize,
    },
    BackendInfo,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Response {
    Transcript(Transcript),
    BackendInfo(BackendInfo),
    Error(String),
}

/// Worker process entry point: serves requests from stdin until it closes. Returns the exit code.
pub fn serve() -> i32 {
    let engine = WhisperEngine::new();
    let mut input = std::io::stdin().lock();
    let mut output = std::io::stdout().lock();
    loop {
        let mut line = String::new();
        match input.read_line(&mut line) {
            Ok(0) => return 0,
            Ok(_) => {}
            Err(_) => return 1,
        }
        let Ok(request) = serde_json::from_str::<Request>(&line) else {
            return 2;
        };
        let response = match request {
            Request::Transcribe {
                model_path,
                use_gpu,
                language,
                initial_prompt,
                n_threads,
                samples,
            } => {
                let mut bytes = vec![0u8; samples * 4];
                if input.read_exact(&mut bytes).is_err() {
                    return 1;
                }
                let audio: Vec<f32> = bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|b| f32::from_le_bytes(*b))
                    .collect();
                let options = TranscribeOptions {
                    language,
                    initial_prompt,
                    n_threads,
                };
                // Cancelling kills this process, so the in-process abort flag stays unset.
                match engine.bind(model_path, use_gpu).transcribe(
                    &audio,
                    &options,
                    Arc::new(AtomicBool::new(false)),
                ) {
                    Ok(t) => Response::Transcript(t),
                    Err(e) => Response::Error(format!("{e:#}")),
                }
            }
            Request::BackendInfo => Response::BackendInfo(super::whisper::backend_info("")),
        };
        let Ok(json) = serde_json::to_string(&response) else {
            return 1;
        };
        if writeln!(output, "{RESPONSE_PREFIX}{json}")
            .and_then(|_| output.flush())
            .is_err()
        {
            return 1;
        }
    }
}

/// A running worker process.
struct Worker {
    child: Arc<Mutex<Child>>,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Worker {
    fn spawn(exe: &Path) -> Result<Self> {
        let mut command = Command::new(exe);
        command
            .arg(WORKER_ARG)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command
            .spawn()
            .with_context(|| format!("文字起こしのプロセスを起動できません ({})", exe.display()))?;
        let stdin = child.stdin.take().context("worker stdin")?;
        let stdout = BufReader::new(child.stdout.take().context("worker stdout")?);
        Ok(Self {
            child: Arc::new(Mutex::new(child)),
            stdin,
            stdout,
        })
    }

    /// Sends one request and waits for its response. Setting `cancel` kills the worker.
    fn call(&mut self, request: &Request, audio: &[f32], cancel: &AtomicBool) -> Result<Response> {
        let mut message = serde_json::to_vec(request)?;
        message.push(b'\n');
        message.extend(audio.iter().flat_map(|s| s.to_le_bytes()));
        let done = AtomicBool::new(false);
        let child = self.child.clone();
        std::thread::scope(|scope| {
            // Killing the process unblocks the read below with EOF.
            scope.spawn(|| {
                while !done.load(Ordering::Relaxed) {
                    if cancel.load(Ordering::Relaxed) {
                        let _ = child.lock().unwrap().kill();
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            });
            let result = self.exchange(&message);
            done.store(true, Ordering::Relaxed);
            result
        })
        .map_err(|e| {
            if cancel.load(Ordering::Relaxed) {
                anyhow!("cancelled")
            } else {
                e
            }
        })
    }

    fn exchange(&mut self, message: &[u8]) -> Result<Response> {
        let sent = self
            .stdin
            .write_all(message)
            .and_then(|_| self.stdin.flush());
        if sent.is_err() {
            return Err(self.died());
        }
        loop {
            let mut line = String::new();
            if self.stdout.read_line(&mut line)? == 0 {
                return Err(self.died());
            }
            if let Some(json) = line.trim_end().strip_prefix(RESPONSE_PREFIX) {
                return serde_json::from_str(json)
                    .context("文字起こしのプロセスの応答を読めません");
            }
        }
    }

    fn died(&self) -> anyhow::Error {
        let status = self.child.lock().unwrap().wait();
        anyhow!(
            "文字起こしのプロセスが異常終了しました({})",
            status.map_or_else(|e| e.to_string(), |s| s.to_string())
        )
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // Nothing in a worker needs saving; ending it at once frees its GPU memory immediately.
        let mut child = self.child.lock().unwrap();
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// A [`Transcriber`] for one model that runs in a worker process. The worker starts on the first
/// call and is reused by later calls (live transcription); it ends when this is dropped or a
/// call is cancelled.
pub struct WorkerTranscriber {
    exe: PathBuf,
    model_path: PathBuf,
    use_gpu: bool,
    worker: Mutex<Option<Worker>>,
}

impl WorkerTranscriber {
    /// `exe` is the app's executable (`std::env::current_exe()`).
    pub fn new(exe: PathBuf, model_path: PathBuf, use_gpu: bool) -> Self {
        Self {
            exe,
            model_path,
            use_gpu,
            worker: Mutex::new(None),
        }
    }
}

impl Transcriber for WorkerTranscriber {
    fn transcribe(
        &self,
        audio_16k: &[f32],
        options: &TranscribeOptions,
        cancel: Arc<AtomicBool>,
    ) -> Result<Transcript> {
        if !self.model_path.exists() {
            bail!(
                "モデルファイルがありません: {}。設定画面からダウンロードしてください",
                self.model_path.display()
            );
        }
        let mut slot = self.worker.lock().unwrap();
        if slot.is_none() {
            *slot = Some(Worker::spawn(&self.exe)?);
        }
        let request = Request::Transcribe {
            model_path: self.model_path.clone(),
            use_gpu: self.use_gpu,
            language: options.language.clone(),
            initial_prompt: options.initial_prompt.clone(),
            n_threads: options.n_threads,
            samples: audio_16k.len(),
        };
        let result = slot.as_mut().unwrap().call(&request, audio_16k, &cancel);
        match result {
            Ok(Response::Transcript(t)) => Ok(t),
            Ok(Response::Error(e)) => Err(anyhow!(e)),
            Ok(_) => Err(anyhow!("文字起こしのプロセスが想定外の応答を返しました")),
            Err(e) => {
                // A cancelled or crashed worker is gone; the next call starts a new one.
                *slot = None;
                Err(e)
            }
        }
    }
}

/// Backend and GPU information, gathered in a short-lived worker so the app process does not
/// initialize the GPU backend just to list devices.
pub fn backend_info(exe: &Path) -> Result<BackendInfo> {
    let mut worker = Worker::spawn(exe)?;
    match worker.call(&Request::BackendInfo, &[], &AtomicBool::new(false))? {
        Response::BackendInfo(info) => Ok(info),
        Response::Error(e) => Err(anyhow!(e)),
        Response::Transcript(_) => Err(anyhow!("文字起こしのプロセスが想定外の応答を返しました")),
    }
}
