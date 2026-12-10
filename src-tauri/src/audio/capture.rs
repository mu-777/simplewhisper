//! Microphone capture on a dedicated thread (cpal streams are not `Send` on every platform).
//!
//! Samples are downmixed to mono and kept at the device's native rate; conversion to 16 kHz
//! happens when the audio is handed to Whisper.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Instant;

use anyhow::{Context, Result, anyhow};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct InputDevice {
    /// Stable id (`cpal::DeviceId` Display form) to store in settings.
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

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

/// State shared between the audio callback and the rest of the app.
#[derive(Debug)]
pub struct CaptureShared {
    /// Mono samples at `sample_rate`.
    pub samples: Mutex<Vec<f32>>,
    /// Milliseconds since `started` at which the last callback delivered data.
    pub last_data_ms: AtomicU64,
    pub error: Mutex<Option<String>>,
    pub started: Instant,
}

pub struct Capture {
    pub shared: Arc<CaptureShared>,
    pub sample_rate: u32,
    pub device_name: String,
    stop_tx: mpsc::Sender<()>,
    thread: Option<JoinHandle<()>>,
}

impl Capture {
    /// Opens the device and starts recording. Returns once the stream is running (or failed).
    pub fn start(device_id: Option<&str>) -> Result<Self> {
        let shared = Arc::new(CaptureShared {
            samples: Mutex::new(Vec::new()),
            last_data_ms: AtomicU64::new(0),
            error: Mutex::new(None),
            started: Instant::now(),
        });
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(u32, String)>>();
        let device_id = device_id.map(str::to_string);
        let thread_shared = shared.clone();

        let thread = std::thread::Builder::new()
            .name("audio-capture".into())
            .spawn(move || {
                let opened = (|| -> Result<(cpal::Stream, u32, String)> {
                    let device = find_device(device_id.as_deref())?;
                    let name = device_name(&device);
                    let config = device
                        .default_input_config()
                        .context("マイクの設定を取得できません")?;
                    let rate = config.sample_rate();
                    let stream = build_stream(&device, &config, thread_shared.clone())?;
                    stream.play().context("録音を開始できません")?;
                    Ok((stream, rate, name))
                })();
                match opened {
                    Ok((stream, rate, name)) => {
                        let _ = ready_tx.send(Ok((rate, name)));
                        // Keep the stream alive until stop is requested (or the owner is dropped).
                        let _ = stop_rx.recv();
                        drop(stream);
                    }
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                    }
                }
            })?;

        let (sample_rate, device_name) = ready_rx
            .recv()
            .map_err(|_| anyhow!("録音スレッドが異常終了しました"))??;
        Ok(Self {
            shared,
            sample_rate,
            device_name,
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
    device.build_input_stream(
        *config,
        move |data: &[T], _: &cpal::InputCallbackInfo| {
            let channels = channels.max(1);
            let mut buf = shared.samples.lock().unwrap();
            buf.extend(data.chunks(channels).map(|frame| {
                frame.iter().map(|s| s.to_sample::<f32>()).sum::<f32>() / frame.len() as f32
            }));
            drop(buf);
            shared.last_data_ms.store(
                shared.started.elapsed().as_millis() as u64,
                Ordering::Relaxed,
            );
        },
        move |err: cpal::Error| {
            log::error!("audio stream error: {err}");
            *err_shared.error.lock().unwrap() = Some(err.to_string());
        },
        None,
    )
}
