//! User settings, persisted as JSON in the app config directory.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordMode {
    /// Press once to start, press again to stop.
    Toggle,
    /// Record only while the hotkey is held down.
    Hold,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Global hotkey in tauri-plugin-global-shortcut syntax, e.g. "CommandOrControl+Shift+Space".
    pub hotkey: String,
    pub record_mode: RecordMode,
    /// cpal device id (`DeviceId` Display form). `None` = system default input.
    pub input_device: Option<String>,
    /// Record through the OS speech pipeline (beamforming, noise suppression, AGC) where the
    /// platform has one. See src/audio/capture.rs.
    pub voice_processing: bool,
    /// Whisper language code ("ja", "en", ...) or "auto".
    pub language: String,
    /// Model id from the model catalog used for the final transcription.
    pub model: String,
    pub use_gpu: bool,
    /// Show tentative text while recording. Off by default to keep CPU/GPU load low.
    pub live_enabled: bool,
    /// Model id used for live (tentative) transcription.
    pub live_model: String,
    /// One term per line. Passed to Whisper as the initial prompt.
    pub vocabulary: String,
    pub sounds_enabled: bool,
    /// Copy the final text to the clipboard as soon as transcription finishes.
    pub auto_copy: bool,
    /// Put each transcript segment on its own line instead of joining them into one paragraph.
    pub segment_newlines: bool,
    /// Warn after this many seconds without voice while recording.
    pub silence_warning_secs: f32,
    /// Level (dBFS) below which input counts as silence.
    pub silence_threshold_db: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            hotkey: "CommandOrControl+Shift+Space".into(),
            record_mode: RecordMode::Toggle,
            input_device: None,
            voice_processing: true,
            language: "ja".into(),
            model: "small".into(),
            use_gpu: true,
            live_enabled: false,
            live_model: "base".into(),
            vocabulary: String::new(),
            sounds_enabled: true,
            auto_copy: true,
            segment_newlines: false,
            silence_warning_secs: 3.0,
            silence_threshold_db: -50.0,
        }
    }
}

impl Settings {
    pub fn file_path(config_dir: &Path) -> PathBuf {
        config_dir.join("settings.json")
    }

    /// Loads settings; a missing or unreadable file yields defaults (unknown/missing keys too).
    pub fn load(config_dir: &Path) -> Self {
        std::fs::read_to_string(Self::file_path(config_dir))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, config_dir: &Path) -> anyhow::Result<()> {
        std::fs::create_dir_all(config_dir)?;
        let json = serde_json::to_string_pretty(self)?;
        std::fs::write(Self::file_path(config_dir), json)?;
        Ok(())
    }

    /// Vocabulary lines joined into a Whisper initial prompt, or `None` when empty.
    pub fn initial_prompt(&self) -> Option<String> {
        let terms: Vec<&str> = self
            .vocabulary
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        if terms.is_empty() {
            None
        } else {
            Some(terms.join("、"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_defaults() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Settings::load(dir.path()), Settings::default());

        let s = Settings {
            live_enabled: true,
            record_mode: RecordMode::Hold,
            ..Settings::default()
        };
        s.save(dir.path()).unwrap();
        assert_eq!(Settings::load(dir.path()), s);
    }

    #[test]
    fn missing_keys_fall_back_to_defaults() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(Settings::file_path(dir.path()), r#"{"language":"en"}"#).unwrap();
        let s = Settings::load(dir.path());
        assert_eq!(s.language, "en");
        assert_eq!(s.model, Settings::default().model);
    }

    #[test]
    fn initial_prompt_from_vocabulary() {
        let mut s = Settings::default();
        assert_eq!(s.initial_prompt(), None);
        s.vocabulary = " Tauri \n\nwhisper.cpp\n".into();
        assert_eq!(s.initial_prompt().as_deref(), Some("Tauri、whisper.cpp"));
    }
}
