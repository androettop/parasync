//! Latency calibration: a metronome track and the measurement of how far
//! the player's hits land from its clicks.

use anyhow::Result;
use std::path::Path;

/// Time between clicks: 100 BPM.
pub const BEAT_SECONDS: f64 = 0.6;
/// Time of the first click.
pub const FIRST_BEAT: f64 = 1.0;
/// Length of the click track; the calibration screen loops it.
pub const TRACK_SECONDS: f64 = 61.0;
/// Hits needed before a result is offered.
pub const MIN_HITS: usize = 8;
/// Hits kept for the result: the most recent ones.
const MAX_HITS: usize = 24;

/// Index of the beat closest to `time`, and how far `time` is from it.
pub fn nearest_beat(time: f64) -> (i64, f64) {
    let beat = ((time - FIRST_BEAT) / BEAT_SECONDS).round() as i64;
    (beat, time - (FIRST_BEAT + beat as f64 * BEAT_SECONDS))
}

/// Writes a 16-bit mono WAV with a click on every beat; the first beat of
/// every bar is higher.
pub fn write_click_track(path: &Path) -> Result<()> {
    const RATE: u32 = 44_100;
    let total = (TRACK_SECONDS * RATE as f64) as usize;
    let mut samples = vec![0i16; total];
    let click_len = (0.04 * RATE as f64) as usize;
    let mut beat = 0;
    loop {
        let start = ((FIRST_BEAT + beat as f64 * BEAT_SECONDS) * RATE as f64) as usize;
        if start >= total {
            break;
        }
        let pitch = if beat % 4 == 0 { 1760.0 } else { 1320.0 };
        for (i, sample) in samples[start..(start + click_len).min(total)].iter_mut().enumerate() {
            let t = i as f64 / RATE as f64;
            let envelope = (-t * 90.0).exp();
            *sample = ((t * pitch * std::f64::consts::TAU).sin() * envelope * 0.8 * i16::MAX as f64) as i16;
        }
        beat += 1;
    }

    let data_len = (samples.len() * 2) as u32;
    let mut bytes = Vec::with_capacity(44 + data_len as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes()); // fmt chunk size
    bytes.extend_from_slice(&1u16.to_le_bytes()); // PCM
    bytes.extend_from_slice(&1u16.to_le_bytes()); // mono
    bytes.extend_from_slice(&RATE.to_le_bytes());
    bytes.extend_from_slice(&(RATE * 2).to_le_bytes()); // bytes per second
    bytes.extend_from_slice(&2u16.to_le_bytes()); // block align
    bytes.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    crate::settings::write_atomic(path, &bytes)
}

/// Offsets of the hits played along with the click track.
#[derive(Debug, Default, Clone)]
pub struct HitOffsets {
    offsets: Vec<f64>,
    last_beat: Option<i64>,
}

impl HitOffsets {
    /// Adds a hit at song time `time`. Returns its offset in seconds, or
    /// `None` when it is a second hit on the same click.
    pub fn add(&mut self, time: f64) -> Option<f64> {
        let (beat, offset) = nearest_beat(time);
        if beat < 0 || self.last_beat == Some(beat) {
            return None;
        }
        self.last_beat = Some(beat);
        self.offsets.push(offset);
        if self.offsets.len() > MAX_HITS {
            self.offsets.remove(0);
        }
        Some(offset)
    }

    /// The click track started over: beats are counted from zero again.
    pub fn restart_clicks(&mut self) {
        self.last_beat = None;
    }

    pub fn len(&self) -> usize {
        self.offsets.len()
    }

    pub fn is_empty(&self) -> bool {
        self.offsets.is_empty()
    }

    /// Median offset in milliseconds, once there are enough hits. The median
    /// ignores the odd early or late hit.
    pub fn result_ms(&self) -> Option<i32> {
        if self.offsets.len() < MIN_HITS {
            return None;
        }
        let mut sorted = self.offsets.clone();
        sorted.sort_by(f64::total_cmp);
        let mid = sorted.len() / 2;
        let median = if sorted.len() % 2 == 0 { (sorted[mid - 1] + sorted[mid]) / 2.0 } else { sorted[mid] };
        Some((median * 1000.0).round() as i32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_the_median_offset() {
        let mut hits = HitOffsets::default();
        for beat in 0..10 {
            let late = if beat == 3 { 0.2 } else { 0.03 + beat as f64 * 0.001 };
            assert!(hits.add(FIRST_BEAT + beat as f64 * BEAT_SECONDS + late).is_some());
        }
        // A second hit on the same click is ignored.
        assert_eq!(hits.add(FIRST_BEAT + 9.0 * BEAT_SECONDS + 0.05), None);
        assert_eq!(hits.len(), 10);
        assert_eq!(hits.result_ms(), Some(35));
    }

    #[test]
    fn needs_enough_hits() {
        let mut hits = HitOffsets::default();
        for beat in 0..MIN_HITS - 1 {
            hits.add(FIRST_BEAT + beat as f64 * BEAT_SECONDS);
        }
        assert_eq!(hits.result_ms(), None);
    }

    #[test]
    fn writes_a_playable_click_track() {
        let dir = std::env::temp_dir().join(format!("parasync-click-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("click.wav");
        write_click_track(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(bytes.len(), 44 + (TRACK_SECONDS * 44_100.0) as usize * 2);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
