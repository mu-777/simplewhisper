//! Speech-to-text engine abstraction.
//!
//! Results are always kept as time-stamped segments with an optional speaker, never flattened
//! to plain text, so speaker diarization can be added later as a [`Diarizer`] pass.

pub mod whisper;
pub mod worker;

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Segment {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    /// Speaker label from a diarization pass. `None` until diarization exists.
    #[serde(default)]
    pub speaker: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Transcript {
    pub segments: Vec<Segment>,
    /// Language detected or forced for this transcript (e.g. "ja").
    pub language: Option<String>,
}

impl Transcript {
    /// Plain text of the transcript. With `newlines`, each segment goes on its own line.
    /// Keep in step with `transcriptText` in src/api.ts, which rebuilds it when the user toggles.
    pub fn text(&self, newlines: bool) -> String {
        let parts = self.segments.iter().map(|s| s.text.as_str());
        if newlines {
            parts
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            join_segments(parts)
        }
    }
}

/// Joins segment texts, inserting a space only between two Latin-script words
/// (Japanese/Chinese text is concatenated directly).
pub fn join_segments<'a>(parts: impl IntoIterator<Item = &'a str>) -> String {
    let mut out = String::new();
    for part in parts {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let needs_space = matches!(
            (out.chars().last(), part.chars().next()),
            (Some(a), Some(b)) if (a.is_ascii_alphanumeric() || ".,!?;:".contains(a)) && b.is_ascii_alphanumeric()
        );
        if needs_space {
            out.push(' ');
        }
        out.push_str(part);
    }
    out
}

#[derive(Debug, Clone)]
pub struct TranscribeOptions {
    /// Language code, or `None` for automatic detection.
    pub language: Option<String>,
    /// Hint text (registered vocabulary).
    pub initial_prompt: Option<String>,
    pub n_threads: i32,
}

pub trait Transcriber: Send + Sync {
    /// Transcribes 16 kHz mono audio. Setting `cancel` aborts as soon as the engine allows.
    fn transcribe(
        &self,
        audio_16k: &[f32],
        options: &TranscribeOptions,
        cancel: Arc<AtomicBool>,
    ) -> Result<Transcript>;
}

/// Extension point for speaker diarization: fills `Segment::speaker` (and may split segments).
/// No implementation yet; recorded audio is kept so diarization can run on history later.
pub trait Diarizer: Send + Sync {
    fn assign_speakers(&self, audio_16k: &[f32], transcript: &mut Transcript) -> Result<()>;
}

/// Threads to use for inference, leaving headroom for the UI and audio threads.
pub fn default_threads(light: bool) -> i32 {
    let n = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    let n = if light { (n / 2).max(1) } else { n.min(8) };
    n as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_japanese_without_spaces() {
        assert_eq!(
            join_segments(["今日は", " いい天気です。"]),
            "今日はいい天気です。"
        );
    }

    #[test]
    fn joins_english_with_spaces() {
        assert_eq!(
            join_segments([" And so my fellow Americans,", " ask not"]),
            "And so my fellow Americans, ask not"
        );
    }

    #[test]
    fn skips_empty_segments() {
        assert_eq!(join_segments(["", " a ", "  "]), "a");
    }

    #[test]
    fn text_puts_each_segment_on_its_own_line() {
        let seg = |text: &str| Segment {
            start_ms: 0,
            end_ms: 0,
            text: text.into(),
            speaker: None,
        };
        let t = Transcript {
            segments: vec![seg(" 今日は"), seg("  "), seg(" いい天気です。")],
            language: None,
        };
        assert_eq!(t.text(false), "今日はいい天気です。");
        assert_eq!(t.text(true), "今日は\nいい天気です。");
    }

    #[test]
    fn transcript_json_without_speaker_field_loads() {
        let t: Transcript = serde_json::from_str(
            r#"{"segments":[{"start_ms":0,"end_ms":10,"text":"x"}],"language":"ja"}"#,
        )
        .unwrap();
        assert_eq!(t.segments[0].speaker, None);
    }
}
