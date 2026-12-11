//! How much GPU memory the app holds at each stage of a transcription, and whether it is given
//! back afterwards (Windows only: reads the "GPU Process Memory" performance counters).
//! Needs a GPU build and `test-assets/` (see e2e_transcribe.rs):
//!
//! ```bash
//! # Vulkan: Ninja + short target dir, see README
//! cargo test --features vulkan --test gpu_footprint -- --ignored --nocapture
//! ```

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use simplewhisper_lib::audio::{resample, wav};
use simplewhisper_lib::transcribe::whisper::{WhisperEngine, backend_info};
use simplewhisper_lib::transcribe::{TranscribeOptions, Transcriber, default_threads};

fn asset(name: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../test-assets")
        .join(name)
}

/// (dedicated, shared) GPU memory of this process in MB.
fn gpu_memory_mb() -> (f64, f64) {
    let pid = std::process::id();
    let script = format!(
        "$d=(Get-Counter '\\GPU Process Memory(pid_{pid}_*)\\Dedicated Usage' -ErrorAction SilentlyContinue).CounterSamples | Measure-Object CookedValue -Sum; \
         $s=(Get-Counter '\\GPU Process Memory(pid_{pid}_*)\\Shared Usage' -ErrorAction SilentlyContinue).CounterSamples | Measure-Object CookedValue -Sum; \
         \"$([long]$d.Sum) $([long]$s.Sum)\""
    );
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .output()
        .expect("run powershell");
    let text = String::from_utf8_lossy(&out.stdout);
    let mut it = text
        .split_whitespace()
        .map(|v| v.parse::<f64>().unwrap_or(0.0) / 1e6);
    (it.next().unwrap_or(0.0), it.next().unwrap_or(0.0))
}

fn report(stage: &str) -> f64 {
    let (dedicated, shared) = gpu_memory_mb();
    println!("{stage:<28} dedicated {dedicated:>7.1} MB  shared {shared:>7.1} MB");
    dedicated + shared
}

#[test]
#[ignore = "needs a GPU build, test-assets and Windows performance counters"]
fn gpu_memory_is_released_after_transcription() {
    let baseline = report("start");
    let info = backend_info("test");
    println!(
        "backends {:?}, devices {:?}",
        info.gpu_backends, info.gpu_devices
    );
    report("after backend_info");

    let (samples, rate) = wav::read_mono(&asset("ja-48k-stereo.wav")).expect("read wav");
    let audio = resample::to_whisper_rate(&samples, rate).expect("resample");
    let model = asset("ggml-base.bin");
    let engine = WhisperEngine::new();

    let started = Instant::now();
    engine.load(&model, true).expect("load model");
    println!("load: {:.2}s", started.elapsed().as_secs_f32());
    report("after load");

    let options = TranscribeOptions {
        language: Some("ja".into()),
        initial_prompt: None,
        n_threads: default_threads(false),
    };
    let started = Instant::now();
    engine
        .bind(model.clone(), true)
        .transcribe(&audio, &options, Arc::new(AtomicBool::new(false)))
        .expect("transcribe");
    println!("transcribe: {:.2}s", started.elapsed().as_secs_f32());
    report("after transcribe");

    engine.release_all();
    let released = report("after release_all");
    println!(
        "held after release: {:.1} MB over the start",
        released - baseline
    );
}

/// What the app does: Whisper runs in a worker process, so the app itself never holds GPU memory
/// and the worker's is freed when it exits.
#[test]
#[ignore = "needs a GPU build, test-assets and Windows performance counters"]
fn app_process_holds_no_gpu_memory_with_worker() {
    use simplewhisper_lib::transcribe::worker::{WorkerTranscriber, backend_info as worker_info};

    let exe = std::path::PathBuf::from(env!("CARGO_BIN_EXE_simplewhisper"));
    let started = Instant::now();
    let info = worker_info(&exe).expect("backend info");
    println!(
        "worker backend_info: {:.2}s, devices {:?}",
        started.elapsed().as_secs_f32(),
        info.gpu_devices
    );

    let (samples, rate) = wav::read_mono(&asset("ja-48k-stereo.wav")).expect("read wav");
    let audio = resample::to_whisper_rate(&samples, rate).expect("resample");
    let options = TranscribeOptions {
        language: Some("ja".into()),
        initial_prompt: None,
        n_threads: default_threads(false),
    };
    // Each transcription starts a new worker, so this is the latency the app pays every time.
    for round in 1..=3 {
        let started = Instant::now();
        let t = WorkerTranscriber::new(exe.clone(), asset("ggml-base.bin"), true);
        t.transcribe(&audio, &options, Arc::new(AtomicBool::new(false)))
            .expect("transcribe in worker");
        println!(
            "worker {round}: start + load + transcribe {:.2}s",
            started.elapsed().as_secs_f32()
        );
    }
    let held = report("app after worker ended");
    assert!(
        held < 1.0,
        "the app process holds {held:.1} MB of GPU memory"
    );
}
