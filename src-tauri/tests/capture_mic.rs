//! Records two seconds from the default microphone, with and without the OS voice processing.
//! Needs a real input device, so it is ignored by default:
//!
//! ```bash
//! cd src-tauri && cargo test --test capture_mic -- --ignored --nocapture
//! ```
//!
//! It checks that audio arrives at the reported rate and prints what processing was applied and
//! the level, to compare the two paths. Whether it sounds better is for a person to judge.

use std::time::Duration;

use simplewhisper_lib::audio::capture::Capture;

fn record(voice_processing: bool) {
    let capture = Capture::start(None, voice_processing).expect("open the default microphone");
    let rate = capture.sample_rate;
    let device = capture.device_name.clone();
    let processing = capture.processing.clone();
    std::thread::sleep(Duration::from_secs(2));
    let error = capture.shared.error.lock().unwrap().clone();
    let samples = capture.stop();

    let rms = (samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32).sqrt();
    let peak = samples.iter().fold(0f32, |m, s| m.max(s.abs()));
    println!(
        "voice_processing={voice_processing}: {device} {rate} Hz, {} samples, rms {:.1} dBFS, peak {:.1} dBFS, {processing:?}",
        samples.len(),
        20.0 * rms.max(1e-9).log10(),
        20.0 * peak.max(1e-9).log10(),
    );
    assert_eq!(error, None);
    if voice_processing {
        assert!(
            processing.voice,
            "voice processing fell back: {processing:?}"
        );
    }
    // Two seconds, give or take start-up and the last buffer.
    let expected = rate as usize * 2;
    assert!(
        samples.len() > expected * 8 / 10 && samples.len() < expected * 12 / 10,
        "{} samples at {rate} Hz",
        samples.len()
    );
}

#[test]
#[ignore = "needs a real microphone"]
fn records_with_voice_processing() {
    record(true);
}

#[test]
#[ignore = "needs a real microphone"]
fn records_without_voice_processing() {
    record(false);
}

#[test]
#[ignore = "needs a real microphone"]
fn pause_drops_audio_until_resumed() {
    use std::sync::atomic::Ordering;

    let capture = Capture::start(None, true).expect("open the default microphone");
    let rate = capture.sample_rate as usize;
    std::thread::sleep(Duration::from_secs(1));
    capture.shared.paused.store(true, Ordering::Relaxed);
    std::thread::sleep(Duration::from_secs(1));
    capture.shared.paused.store(false, Ordering::Relaxed);
    std::thread::sleep(Duration::from_secs(1));
    let samples = capture.stop();
    // Three seconds of wall time, one of them paused: about two seconds kept.
    let expected = rate * 2;
    println!("paused 1 of 3 s: {} samples at {rate} Hz", samples.len());
    assert!(
        samples.len() > expected * 8 / 10 && samples.len() < expected * 12 / 10,
        "{} samples at {rate} Hz",
        samples.len()
    );
}
