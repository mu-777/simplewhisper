//! Microphone capture on a dedicated thread (audio API objects are not `Send` on every platform).
//!
//! With voice processing on, the OS's speech pipeline records: on Windows a WASAPI stream in the
//! Speech category ([`super::voice_windows`]), on macOS AVAudioEngine's voice processing
//! ([`super::voice_macos`]). The driver/OS then applies beamforming, noise suppression and gain
//! control, as for the OS's own dictation. Otherwise, or if that cannot be opened, cpal records the
//! device as it is. Samples are mono at the stream's rate; conversion to 16 kHz happens when the
//! audio is handed to Whisper.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Instant;

use anyhow::{Context, Result, anyhow};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize)]
pub struct InputDevice {
    /// Stable id (`cpal::DeviceId` Display form, e.g. `wasapi:{...}` / `coreaudio:<UID>`) to
    /// store in settings. The voice-processing backends open devices by the same id.
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

/// How the recorded audio was processed before it reached the app.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Processing {
    /// The OS speech pipeline recorded (Windows Speech category / macOS voice processing).
    pub voice: bool,
    /// Effects reported as active, as labels for the user (e.g. "ノイズ抑制"). Empty when the OS
    /// cannot report them.
    pub effects: Vec<String>,
    /// Why voice processing is not in use although it was turned on.
    pub note: Option<String>,
}

/// What an opened input delivers.
pub struct InputInfo {
    pub sample_rate: u32,
    pub device_name: String,
    pub processing: Processing,
}

/// An open, running input. `run` keeps it going on the capture thread until `stop` fires
/// (or its sender is dropped), then closes it.
pub trait InputStream {
    fn run(self: Box<Self>, stop: &mpsc::Receiver<()>);
}

pub type OpenedInput = (InputInfo, Box<dyn InputStream>);

fn device_name(device: &cpal::Device) -> String {
    device
        .description()
        .map(|d| d.name().to_string())
        .or_else(|_| device.id().map(|id| id.to_string()))
        .unwrap_or_else(|_| "(不明なデバイス)".into())
}

pub fn list_input_devices() -> Result<Vec<InputDevice>> {
    let host = cpal::default_host();
    let default_id = host
        .default_input_device()
        .and_then(|d| d.id().ok())
        .map(|id| id.to_string());
    let mut out = Vec::new();
    for device in host.input_devices()? {
        let Ok(id) = device.id() else { continue };
        let id = id.to_string();
        out.push(InputDevice {
            is_default: default_id.as_deref() == Some(id.as_str()),
            name: device_name(&device),
            id,
        });
    }
    Ok(out)
}

fn find_device(device_id: Option<&str>) -> Result<cpal::Device> {
    let host = cpal::default_host();
    if let Some(id) = device_id {
        let parsed: cpal::DeviceId = id
            .parse()
            .map_err(|e| anyhow!("マイクの ID を読めません: {e:?}"))?;
        if let Some(device) = host.device_by_id(&parsed) {
            return Ok(device);
        }
        log::warn!("input device {id} not found, falling back to default");
    }
    host.default_input_device()
        .context("マイクが見つかりません。OS のサウンド設定で入力デバイスを確認してください")
}

/// Display name of the device `device_id` refers to (the default input when `None` or missing).
pub fn device_display_name(device_id: Option<&str>) -> String {
    find_device(device_id)
        .map(|d| device_name(&d))
        .unwrap_or_else(|_| "(不明なデバイス)".into())
}

/// State shared between the audio callback and the rest of the app.
#[derive(Debug)]
pub struct CaptureShared {
    /// Mono samples at the stream's sample rate.
    pub samples: Mutex<Vec<f32>>,
    /// Milliseconds since `started` at which the last callback delivered data.
    pub last_data_ms: AtomicU64,
    pub error: Mutex<Option<String>>,
    pub started: Instant,
    /// While set, incoming audio is dropped. The stream stays open so resuming is instant.
    pub paused: AtomicBool,
}

impl CaptureShared {
    /// Appends mono samples from an audio callback (dropped while paused).
    pub fn push(&self, samples: impl IntoIterator<Item = f32>) {
        if !self.paused.load(Ordering::Relaxed) {
            self.samples.lock().unwrap().extend(samples);
        }
        self.last_data_ms
            .store(self.started.elapsed().as_millis() as u64, Ordering::Relaxed);
    }

    pub fn fail(&self, message: String) {
        log::error!("audio stream error: {message}");
        *self.error.lock().unwrap() = Some(message);
    }
}

pub struct Capture {
    pub shared: Arc<CaptureShared>,
    pub sample_rate: u32,
    pub device_name: String,
    pub processing: Processing,
    stop_tx: mpsc::Sender<()>,
    thread: Option<JoinHandle<()>>,
}

impl Capture {
    /// Opens the device and starts recording. Returns once the stream is running (or failed).
    pub fn start(device_id: Option<&str>, voice_processing: bool) -> Result<Self> {
        let shared = Arc::new(CaptureShared {
            samples: Mutex::new(Vec::new()),
            last_data_ms: AtomicU64::new(0),
            error: Mutex::new(None),
            started: Instant::now(),
            paused: AtomicBool::new(false),
        });
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<InputInfo>>();
        let device_id = device_id.map(str::to_string);
        let thread_shared = shared.clone();

        let thread = std::thread::Builder::new()
            .name("audio-capture".into())
            .spawn(move || {
                match open_input(device_id.as_deref(), voice_processing, thread_shared) {
                    Ok((info, stream)) => {
                        let _ = ready_tx.send(Ok(info));
                        stream.run(&stop_rx);
                    }
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                    }
                }
            })?;

        let info = ready_rx
            .recv()
            .map_err(|_| anyhow!("録音スレッドが異常終了しました"))??;
        Ok(Self {
            shared,
            sample_rate: info.sample_rate,
            device_name: info.device_name,
            processing: info.processing,
            stop_tx,
            thread: Some(thread),
        })
    }

    /// Stops the stream and returns all captured mono samples.
    pub fn stop(mut self) -> Vec<f32> {
        self.shutdown();
        std::mem::take(&mut *self.shared.samples.lock().unwrap())
    }

    fn shutdown(&mut self) {
        let _ = self.stop_tx.send(());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Runs on the capture thread. Falls back to a plain cpal stream when voice processing fails,
/// so a recording is never lost to it; the reason is shown to the user.
fn open_input(
    device_id: Option<&str>,
    voice_processing: bool,
    shared: Arc<CaptureShared>,
) -> Result<OpenedInput> {
    if !voice_processing {
        return open_cpal(device_id, shared);
    }
    match open_voice(device_id, shared.clone()) {
        Ok(opened) => Ok(opened),
        Err(e) => {
            log::warn!("voice processing unavailable, recording without it: {e:#}");
            let (mut info, stream) = open_cpal(device_id, shared)?;
            info.processing.note = Some(format!(
                "OS の音声処理を使えなかったため、処理なしで録音しています({e:#})"
            ));
            Ok((info, stream))
        }
    }
}

#[cfg(target_os = "windows")]
fn open_voice(device_id: Option<&str>, shared: Arc<CaptureShared>) -> Result<OpenedInput> {
    super::voice_windows::open(device_id, shared)
}

#[cfg(target_os = "macos")]
fn open_voice(device_id: Option<&str>, shared: Arc<CaptureShared>) -> Result<OpenedInput> {
    super::voice_macos::open(device_id, shared)
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn open_voice(_device_id: Option<&str>, _shared: Arc<CaptureShared>) -> Result<OpenedInput> {
    anyhow::bail!("この OS には対応していません")
}

/// Holds the cpal stream open; dropping it stops recording.
struct CpalInput(#[allow(dead_code)] cpal::Stream);

impl InputStream for CpalInput {
    fn run(self: Box<Self>, stop: &mpsc::Receiver<()>) {
        let _ = stop.recv();
        drop(self);
    }
}

fn open_cpal(device_id: Option<&str>, shared: Arc<CaptureShared>) -> Result<OpenedInput> {
    let device = find_device(device_id)?;
    let name = device_name(&device);
    let config = device
        .default_input_config()
        .context("マイクの設定を取得できません")?;
    let rate = config.sample_rate();
    let stream = build_stream(&device, &config, shared)?;
    stream.play().context("録音を開始できません")?;
    let info = InputInfo {
        sample_rate: rate,
        device_name: name,
        processing: Processing::default(),
    };
    Ok((info, Box::new(CpalInput(stream))))
}

fn build_stream(
    device: &cpal::Device,
    config: &cpal::SupportedStreamConfig,
    shared: Arc<CaptureShared>,
) -> Result<cpal::Stream> {
    let channels = config.channels() as usize;
    let stream_config: cpal::StreamConfig = (*config).into();
    let stream = match config.sample_format() {
        SampleFormat::F32 => typed_stream::<f32>(device, &stream_config, channels, shared),
        SampleFormat::I16 => typed_stream::<i16>(device, &stream_config, channels, shared),
        SampleFormat::I32 => typed_stream::<i32>(device, &stream_config, channels, shared),
        SampleFormat::U16 => typed_stream::<u16>(device, &stream_config, channels, shared),
        SampleFormat::I8 => typed_stream::<i8>(device, &stream_config, channels, shared),
        SampleFormat::U8 => typed_stream::<u8>(device, &stream_config, channels, shared),
        other => return Err(anyhow!("未対応の音声形式です: {other}")),
    };
    stream
        .context("マイクを開けません。他のアプリが使用中か、OS で許可されていない可能性があります")
}

fn typed_stream<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    channels: usize,
    shared: Arc<CaptureShared>,
) -> std::result::Result<cpal::Stream, cpal::Error>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let err_shared = shared.clone();
    let channels = channels.max(1);
    device.build_input_stream(
        *config,
        move |data: &[T], _: &cpal::InputCallbackInfo| {
            shared.push(data.chunks(channels).map(|frame| {
                frame.iter().map(|s| s.to_sample::<f32>()).sum::<f32>() / frame.len() as f32
            }));
        },
        move |err: cpal::Error| err_shared.fail(err.to_string()),
        None,
    )
}
