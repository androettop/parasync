//! `.rlrr` chart files (JSON, sometimes UTF-16 encoded).

use anyhow::{Context, Result};
use serde::{de, Deserialize, Deserializer};
use std::path::Path;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Metadata {
    pub title: String,
    pub description: String,
    pub cover_image_path: String,
    pub artist: String,
    pub creator: String,
    /// Song length in seconds.
    #[serde(deserialize_with = "flexible_f64")]
    pub length: f64,
    #[serde(deserialize_with = "flexible_f64")]
    pub complexity: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AudioFiles {
    pub song_tracks: Vec<String>,
    pub drum_tracks: Vec<String>,
    /// Where the chart starts in the audio: the audio at `time + offset`
    /// plays with the chart at `time`. See [`AudioFiles::offset_seconds`].
    #[serde(deserialize_with = "flexible_f64")]
    pub calibration_offset: f64,
}

impl AudioFiles {
    /// The calibration offset in seconds. Charts store seconds, but some
    /// older tools wrote milliseconds; no real offset is ten seconds long.
    pub fn offset_seconds(&self) -> f64 {
        let offset = self.calibration_offset;
        if offset.abs() >= 10.0 {
            offset / 1000.0
        } else {
            offset
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Event {
    /// Instance name, e.g. `BP_Snare_C_1`.
    pub name: String,
    #[serde(default = "default_velocity", deserialize_with = "flexible_f64")]
    pub vel: f64,
    /// Time in seconds (stored as a string in most files).
    #[serde(deserialize_with = "flexible_f64")]
    pub time: f64,
}

fn default_velocity() -> f64 {
    100.0
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BpmEvent {
    #[serde(deserialize_with = "flexible_f64")]
    pub bpm: f64,
    #[serde(deserialize_with = "flexible_f64")]
    pub time: f64,
    #[serde(default)]
    pub time_signature: Option<(u32, u32)>,
}

/// A piece of the drum kit; events refer to it by `name`.
#[derive(Debug, Clone, Deserialize)]
pub struct KitPiece {
    /// Instance name, e.g. `BP_Snare_C_1`.
    pub name: String,
    /// Instrument class, e.g. `BP_Snare_C`.
    pub class: String,
}

/// Full chart.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Rlrr {
    pub recording_metadata: Metadata,
    pub audio_file_data: AudioFiles,
    pub instruments: Vec<KitPiece>,
    pub events: Vec<Event>,
    pub bpm_events: Vec<BpmEvent>,
}

/// Only what the library needs; events are skipped without allocating.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RlrrHeader {
    pub recording_metadata: Metadata,
}

impl Rlrr {
    pub fn load(path: &Path) -> Result<Self> {
        parse(path)
    }
}

impl RlrrHeader {
    pub fn load(path: &Path) -> Result<Self> {
        parse(path)
    }
}

fn parse<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let text = decode_text(&bytes);
    serde_json::from_str(text.trim()).with_context(|| format!("parsing {}", path.display()))
}

/// Decodes UTF-8 (with or without BOM) and UTF-16 (LE/BE, with or without BOM).
pub fn decode_text(bytes: &[u8]) -> String {
    let utf16 = |data: &[u8], le: bool| {
        let units = data.chunks_exact(2).map(|c| {
            if le {
                u16::from_le_bytes([c[0], c[1]])
            } else {
                u16::from_be_bytes([c[0], c[1]])
            }
        });
        char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect::<String>()
    };
    match bytes {
        [0xFF, 0xFE, rest @ ..] => utf16(rest, true),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, false),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        [a, 0, b, 0, ..] if *a != 0 && *b != 0 => utf16(bytes, true),
        [0, a, 0, b, ..] if *a != 0 && *b != 0 => utf16(bytes, false),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// Accepts numbers, numeric strings and null (as 0).
fn flexible_f64<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Flexible {
        Number(f64),
        Text(String),
        Null(()),
    }
    match Flexible::deserialize(deserializer)? {
        Flexible::Number(n) => Ok(n),
        Flexible::Text(s) => s.trim().parse().map_err(de::Error::custom),
        Flexible::Null(()) => Ok(0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
        "version": 0.6,
        "recordingMetadata": {"title": "Song", "artist": "Band", "creator": "Me",
            "coverImagePath": "cover.png", "length": 12.5, "complexity": 2, "description": ""},
        "audioFileData": {"songTracks": ["song.ogg"], "drumTracks": ["drums.ogg"], "calibrationOffset": 0.0},
        "instruments": [],
        "events": [{"name": "BP_Snare_C_1", "vel": 100, "loc": 0, "time": "1.25"},
                   {"name": "BP_Kick_C_1", "vel": 90, "loc": 0, "time": 2}],
        "bpmEvents": [{"bpm": 120.0, "time": 0.0}]
    }"#;

    #[test]
    fn parses_utf8_and_utf16() {
        let utf16: Vec<u8> =
            [0xFF, 0xFE].into_iter().chain(SAMPLE.encode_utf16().flat_map(|u| u.to_le_bytes())).collect();
        for bytes in [SAMPLE.as_bytes().to_vec(), utf16] {
            let song: Rlrr = serde_json::from_str(&decode_text(&bytes)).unwrap();
            assert_eq!(song.recording_metadata.title, "Song");
            assert_eq!(song.events.len(), 2);
            assert_eq!(song.events[0].time, 1.25);
            assert_eq!(song.events[1].time, 2.0);
            assert_eq!(song.bpm_events[0].bpm, 120.0);
        }
    }

    #[test]
    fn calibration_offset_in_seconds() {
        let offset = |calibration_offset| AudioFiles { calibration_offset, ..Default::default() }.offset_seconds();
        assert_eq!(offset(0.25), 0.25);
        assert_eq!(offset(-1.5), -1.5);
        // Older tools wrote milliseconds.
        assert_eq!(offset(120.0), 0.12);
    }
}
