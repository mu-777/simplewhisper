//! Pure signal measurements used for the "is the mic actually picking anything up" display.

/// dBFS floor reported for digital silence.
pub const MIN_DB: f32 = -100.0;

pub fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f32 = samples.iter().map(|s| s * s).sum();
    (sum / samples.len() as f32).sqrt()
}

pub fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0f32, |m, s| m.max(s.abs()))
}

pub fn to_db(amplitude: f32) -> f32 {
    if amplitude <= 0.0 {
        MIN_DB
    } else {
        (20.0 * amplitude.log10()).max(MIN_DB)
    }
}

/// A sample at or above this absolute value counts as clipping.
pub const CLIP_LEVEL: f32 = 0.99;

/// Tracks how long the input has stayed below the silence threshold, and how much voice was heard.
#[derive(Debug, Clone)]
pub struct SilenceTracker {
    threshold_db: f32,
    silent_ms: u64,
    voiced_ms: u64,
}

impl SilenceTracker {
    pub fn new(threshold_db: f32) -> Self {
        Self {
            threshold_db,
            silent_ms: 0,
            voiced_ms: 0,
        }
    }

    /// Feeds one block's RMS level (dBFS) covering `duration_ms`.
    pub fn update(&mut self, rms_db: f32, duration_ms: u64) {
        if rms_db < self.threshold_db {
            self.silent_ms += duration_ms;
        } else {
            self.silent_ms = 0;
            self.voiced_ms += duration_ms;
        }
    }

    /// Milliseconds of continuous silence up to now.
    pub fn silent_ms(&self) -> u64 {
        self.silent_ms
    }

    /// Total milliseconds above the threshold since the start.
    pub fn voiced_ms(&self) -> u64 {
        self.voiced_ms
    }
}

/// Total milliseconds of `samples` whose blocks (of `block` samples) are above `threshold_db`.
pub fn voiced_ms(samples: &[f32], sample_rate: u32, threshold_db: f32) -> u64 {
    let block = (sample_rate as usize / 20).max(1); // 50 ms
    let mut tracker = SilenceTracker::new(threshold_db);
    for chunk in samples.chunks(block) {
        let ms = chunk.len() as u64 * 1000 / sample_rate as u64;
        tracker.update(to_db(rms(chunk)), ms);
    }
    tracker.voiced_ms()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        assert_eq!(rms(&[]), 0.0);
        assert_eq!(to_db(0.0), MIN_DB);
        assert!((to_db(1.0) - 0.0).abs() < 1e-6);
        assert!((to_db(0.1) + 20.0).abs() < 1e-4);
        assert_eq!(peak(&[0.1, -0.5, 0.2]), 0.5);
        assert!((rms(&[0.5, -0.5]) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn silence_tracker_resets_on_voice() {
        let mut t = SilenceTracker::new(-50.0);
        t.update(-80.0, 50);
        t.update(-80.0, 50);
        assert_eq!(t.silent_ms(), 100);
        t.update(-20.0, 50);
        assert_eq!(t.silent_ms(), 0);
        assert_eq!(t.voiced_ms(), 50);
    }

    #[test]
    fn voiced_ms_counts_loud_blocks() {
        let rate = 16_000;
        let mut s = vec![0.0f32; rate as usize]; // 1 s silence
        s.extend(std::iter::repeat_n(0.3f32, rate as usize / 2)); // 0.5 s loud
        assert_eq!(voiced_ms(&s, rate, -50.0), 500);
    }
}
