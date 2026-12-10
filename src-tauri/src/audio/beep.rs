//! Short start/stop tones on the default output device.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};

#[derive(Debug, Clone, Copy)]
pub enum Tone {
    Start,
    Stop,
}

impl Tone {
    fn frequencies(self) -> &'static [f32] {
        match self {
            Tone::Start => &[660.0, 880.0],
            Tone::Stop => &[880.0, 660.0],
        }
    }
}

const NOTE_MS: u64 = 70;
const VOLUME: f32 = 0.18;

/// Plays the tone and blocks until it has finished.
pub fn play(tone: Tone) -> Result<()> {
    let device = cpal::default_host()
        .default_output_device()
        .context("no output device")?;
    let config = device.default_output_config()?;
    let rate = config.sample_rate() as f32;
    let channels = config.channels() as usize;
    let stream_config: cpal::StreamConfig = config.into();

    let notes = tone.frequencies();
    let note_len = (rate * NOTE_MS as f32 / 1000.0) as usize;
    let total = note_len * notes.len();
    let samples: Arc<Vec<f32>> = Arc::new(
        (0..total)
            .map(|i| {
                let n = i / note_len;
                let t = (i % note_len) as f32;
                // Short fade in/out avoids clicks.
                let env = (t / (note_len as f32 * 0.15))
                    .min((note_len as f32 - t) / (note_len as f32 * 0.15))
                    .min(1.0);
                (2.0 * std::f32::consts::PI * notes[n] * i as f32 / rate).sin() * VOLUME * env
            })
            .collect(),
    );

    let stream = match config.sample_format() {
        SampleFormat::F32 => out_stream::<f32>(&device, &stream_config, channels, samples),
        SampleFormat::I16 => out_stream::<i16>(&device, &stream_config, channels, samples),
        SampleFormat::I32 => out_stream::<i32>(&device, &stream_config, channels, samples),
        SampleFormat::U16 => out_stream::<u16>(&device, &stream_config, channels, samples),
        other => return Err(anyhow!("unsupported output format {other}")),
    }?;
    stream.play()?;
    std::thread::sleep(Duration::from_millis(NOTE_MS * notes.len() as u64 + 60));
    Ok(())
}

fn out_stream<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    channels: usize,
    samples: Arc<Vec<f32>>,
) -> Result<cpal::Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let pos = AtomicUsize::new(0);
    let stream = device.build_output_stream(
        *config,
        move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
            for frame in data.chunks_mut(channels.max(1)) {
                let i = pos.fetch_add(1, Ordering::Relaxed);
                let v = samples.get(i).copied().unwrap_or(0.0);
                for s in frame {
                    *s = T::from_sample(v);
                }
            }
        },
        |err| log::warn!("beep stream error: {err}"),
        None,
    )?;
    Ok(stream)
}
