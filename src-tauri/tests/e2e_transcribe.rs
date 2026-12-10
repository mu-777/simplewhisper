//! End-to-end transcription with real models and audio. Needs files in `test-assets/`
//! (not committed), so these tests are ignored by default:
//!
//!   test-assets/ggml-tiny.bin, ggml-base.bin  (from huggingface.co/ggerganov/whisper.cpp)
//!   test-assets/jfk.wav                        (whisper.cpp samples/jfk.wav, 16 kHz mono)
//!   test-assets/ja-48k-stereo.wav              (any Japanese speech, 48 kHz stereo)
//!
//! Run: cargo test --test e2e_transcribe -- --ignored --nocapture

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use simplewhisper_lib::audio::{levels, resample, wav};
use simplewhisper_lib::transcribe::whisper::WhisperEngine;
use simplewhisper_lib::transcribe::{TranscribeOptions, Transcriber, default_threads};

fn asset(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../test-assets")
        .join(name)
}

fn transcribe(model: &str, wav_name: &str, language: &str, prompt: Option<&str>) -> String {
    transcribe_on(model, wav_name, language, prompt, false)
}

fn transcribe_on(
    model: &str,
    wav_name: &str,
    language: &str,
    prompt: Option<&str>,
    use_gpu: bool,
) -> String {
    let (samples, rate) = wav::read_mono(&asset(wav_name)).expect("read wav");
    let audio = resample::to_whisper_rate(&samples, rate).expect("resample");
    assert!(levels::voiced_ms(&audio, resample::WHISPER_RATE, -50.0) > 1000);
    let engine = WhisperEngine::new();
    let t = engine.bind(asset(model), use_gpu);
    let started = std::time::Instant::now();
    let transcript = t
        .transcribe(
            &audio,
            &TranscribeOptions {
                language: Some(language.into()),
                initial_prompt: prompt.map(str::to_string),
                n_threads: default_threads(false),
            },
            Arc::new(AtomicBool::new(false)),
        )
        .expect("transcribe");
    let text = transcript.text(false);
    println!(
        "[{model} / {wav_name} / {}] {:.1}s audio in {:.1}s: {text}",
        if use_gpu { "GPU" } else { "CPU" },
        audio.len() as f32 / 16_000.0,
        started.elapsed().as_secs_f32()
    );
    assert!(!transcript.segments.is_empty());
    for s in &transcript.segments {
        assert!(s.end_ms >= s.start_ms);
    }
    text
}

#[test]
#[ignore]
fn english_sample() {
    let text = transcribe("ggml-tiny.bin", "jfk.wav", "en", None).to_lowercase();
    assert!(
        text.contains("ask not what your country can do for you"),
        "{text}"
    );
}

#[test]
#[ignore]
fn japanese_48k_stereo() {
    let text = transcribe("ggml-base.bin", "ja-48k-stereo.wav", "ja", Some("会議"));
    assert!(text.contains("会議"), "{text}");
}

#[test]
#[ignore]
fn cancel_aborts() {
    let (samples, rate) = wav::read_mono(&asset("jfk.wav")).unwrap();
    let audio = resample::to_whisper_rate(&samples, rate).unwrap();
    let engine = WhisperEngine::new();
    let result = engine.bind(asset("ggml-tiny.bin"), false).transcribe(
        &audio,
        &TranscribeOptions {
            language: Some("en".into()),
            initial_prompt: None,
            n_threads: 2,
        },
        Arc::new(AtomicBool::new(true)),
    );
    assert!(result.is_err());
}

/// GPU builds only (`--features vulkan` / `cuda`, or macOS): the same Japanese clip on the GPU.
#[cfg(any(feature = "vulkan", feature = "cuda", target_os = "macos"))]
#[test]
#[ignore]
fn japanese_on_gpu() {
    let info = simplewhisper_lib::transcribe::whisper::backend_info("test");
    println!(
        "backends {:?}, devices {:?}",
        info.gpu_backends, info.gpu_devices
    );
    #[cfg(feature = "vulkan")]
    assert!(!info.gpu_devices.is_empty(), "Vulkan backend sees no GPU");
    let text = transcribe_on(
        "ggml-base.bin",
        "ja-48k-stereo.wav",
        "ja",
        Some("会議"),
        true,
    );
    assert!(text.contains("会議"), "{text}");
}
