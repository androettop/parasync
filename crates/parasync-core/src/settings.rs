//! User settings, stored as JSON.

use crate::midi::MidiMap;
use crate::remote::{compatible_server_config, is_valid_domain, RepoConfig};
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SourceMode {
    /// Server implementing the common song-server API (name + domain).
    #[default]
    Compatible,
    /// Hand written YAML config.
    Custom,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Library folder. `None` uses the platform default.
    pub songs_dir: Option<PathBuf>,
    pub source_mode: SourceMode,
    pub server_name: String,
    pub server_domain: String,
    pub custom_yaml: String,
    /// Delay of the screen: positive values draw the notes later.
    #[serde(alias = "audio_offset_ms")]
    pub video_offset_ms: i32,
    /// Delay of the hits (MIDI kit and audio output): positive values judge
    /// hits as if they were played earlier.
    pub input_offset_ms: i32,
    /// The latency calibration was offered (done or skipped).
    pub calibration_offered: bool,
    /// Highway speed multiplier.
    pub note_speed: f32,
    /// Preferred lane order (instrument classes, left to right).
    pub lane_order: Vec<String>,
    pub perspective: bool,
    pub beat_lines: bool,
    pub hit_effects: bool,
    pub mute_drums: bool,
    pub lead_in_seconds: f32,
    /// Which instrument each pad of a MIDI kit plays.
    pub midi_map: MidiMap,
    /// Interface language code; `None` follows the system.
    pub language: Option<String>,
    /// Frame rate and timings on top of the player.
    pub debug_overlay: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            songs_dir: None,
            source_mode: SourceMode::Compatible,
            server_name: String::new(),
            server_domain: String::new(),
            custom_yaml: String::new(),
            video_offset_ms: 0,
            input_offset_ms: 0,
            calibration_offered: false,
            note_speed: 1.0,
            lane_order: Vec::new(),
            perspective: true,
            beat_lines: true,
            hit_effects: true,
            mute_drums: false,
            lead_in_seconds: 2.0,
            midi_map: MidiMap::default(),
            language: None,
            debug_overlay: false,
        }
    }
}

/// Step of the offset controls, in milliseconds.
pub const OFFSET_STEP: i32 = 5;
/// Largest offset, in milliseconds.
pub const MAX_OFFSET_MS: i32 = 500;

impl Settings {
    pub fn nudge_video_offset(&mut self, delta: i32) {
        self.video_offset_ms = (self.video_offset_ms + delta).clamp(-MAX_OFFSET_MS, MAX_OFFSET_MS);
    }

    pub fn nudge_input_offset(&mut self, delta: i32) {
        self.input_offset_ms = (self.input_offset_ms + delta).clamp(-MAX_OFFSET_MS, MAX_OFFSET_MS);
    }

    pub fn load(path: &Path) -> Self {
        std::fs::read(path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        write_atomic(path, &serde_json::to_vec_pretty(self)?)
    }

    /// The YAML that describes the configured song server, if any.
    pub fn repo_yaml(&self) -> Option<String> {
        match self.source_mode {
            SourceMode::Compatible if !self.server_domain.trim().is_empty() => {
                let name = if self.server_name.trim().is_empty() {
                    self.server_domain.trim()
                } else {
                    self.server_name.trim()
                };
                Some(compatible_server_config(name, &self.server_domain))
            }
            SourceMode::Custom if !self.custom_yaml.trim().is_empty() => Some(self.custom_yaml.clone()),
            _ => None,
        }
    }

    /// Parsed server config. `Ok(None)` when no server is configured.
    pub fn repo_config(&self) -> Result<Option<RepoConfig>> {
        if self.source_mode == SourceMode::Compatible
            && !self.server_domain.trim().is_empty()
            && !is_valid_domain(&self.server_domain)
        {
            bail!("enter a domain like sampleapi.com, without http:// or paths");
        }
        self.repo_yaml().map(|yaml| RepoConfig::from_yaml(&yaml)).transpose()
    }
}

/// Writes a file through a temporary copy, so a crash never leaves it half written.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_load_and_repo() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut settings = Settings::load(&path);
        assert_eq!(settings, Settings::default());
        assert!(settings.repo_config().unwrap().is_none());
        settings.server_domain = "sampleapi.com".into();
        settings.save(&path).unwrap();
        let loaded = Settings::load(&path);
        assert_eq!(loaded.repo_config().unwrap().unwrap().display_name, "sampleapi.com");
        settings.server_domain = "http://bad".into();
        assert!(settings.repo_config().is_err());
    }
}
