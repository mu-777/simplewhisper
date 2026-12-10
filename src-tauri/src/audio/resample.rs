//! Conversion of captured audio to the 16 kHz mono f32 that Whisper expects.

use anyhow::{Context, Result};
use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Resampler};

pub const WHISPER_RATE: u32 = 16_000;

/// Resamples mono audio from `from_rate` to `to_rate` with an anti-aliased FFT resampler.
pub fn resample_mono(input: &[f32], from_rate: u32, to_rate: u32) -> Result<Vec<f32>> {
    if from_rate == to_rate || input.is_empty() {
        return Ok(input.to_vec());
    }
    let mut resampler = Fft::<f32>::new(
        from_rate as usize,
        to_rate as usize,
        1024,
        1,
        FixedSync::Input,
    )
    .context("failed to create resampler")?;

    let out_len = resampler.process_all_needed_output_len(input.len());
    let mut output = vec![0.0f32; out_len];
    let input_adapter = InterleavedSlice::new(input, 1, input.len())?;
    let mut output_adapter = InterleavedSlice::new_mut(&mut output, 1, out_len)?;
    let (_, written) = resampler
        .process_all_into_buffer(&input_adapter, &mut output_adapter, input.len(), None)
        .context("resampling failed")?;
    output.truncate(written);
    Ok(output)
}

pub fn to_whisper_rate(input: &[f32], from_rate: u32) -> Result<Vec<f32>> {
    resample_mono(input, from_rate, WHISPER_RATE)
}

/// Averages interleaved frames down to one channel.
pub fn downmix(interleaved: &[f32], channels: usize) -> impl Iterator<Item = f32> + '_ {
    let channels = channels.max(1);
    interleaved
        .chunks(channels)
        .map(move |frame| frame.iter().sum::<f32>() / frame.len() as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_when_rates_match() {
        let x = vec![0.1, 0.2, 0.3];
        assert_eq!(resample_mono(&x, 16_000, 16_000).unwrap(), x);
    }

    #[test]
    fn length_follows_ratio_and_tone_survives() {
        let rate = 48_000u32;
        let input: Vec<f32> = (0..rate)
            .map(|i| (2.0 * std::f32::consts::PI * 440.0 * i as f32 / rate as f32).sin() * 0.5)
            .collect();
        let out = to_whisper_rate(&input, rate).unwrap();
        let expected = WHISPER_RATE as usize;
        assert!(
            (out.len() as i64 - expected as i64).abs() <= 2,
            "len {} vs {}",
            out.len(),
            expected
        );
        // A 440 Hz tone is well below the new Nyquist, so its level must be kept.
        let mid = &out[2000..14000];
        let rms = (mid.iter().map(|s| s * s).sum::<f32>() / mid.len() as f32).sqrt();
        assert!((rms - 0.5 / 2f32.sqrt()).abs() < 0.02, "rms {rms}");
    }

    #[test]
    fn downmix_averages_channels() {
        let v: Vec<f32> = downmix(&[1.0, 0.0, 0.5, 0.5], 2).collect();
        assert_eq!(v, vec![0.5, 0.5]);
    }
}
