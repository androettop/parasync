//! MIDI drum kits: message parsing and the note -> instrument map.

use crate::instruments::KICK;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A pad or pedal was hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoteOn {
    pub note: u8,
    pub velocity: u8,
}

/// Parses a channel message. Only note-on with a velocity counts as a hit
/// (a note-on with velocity 0 is a note-off).
pub fn parse(message: &[u8]) -> Option<NoteOn> {
    match *message {
        [status, note, velocity, ..] if status & 0xf0 == 0x90 && velocity > 0 => {
            Some(NoteOn { note: note & 0x7f, velocity: velocity & 0x7f })
        }
        _ => None,
    }
}

/// Note name such as `C1` (General MIDI drums sit around C1-C4).
pub fn note_name(note: u8) -> String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    format!("{}{}", NAMES[note as usize % 12], note as i32 / 12 - 1)
}

/// Which instrument class each MIDI note plays.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MidiMap(BTreeMap<u8, String>);

impl Default for MidiMap {
    /// General MIDI percussion map, which most electronic kits follow.
    fn default() -> Self {
        let pairs: &[(&[u8], &str)] = &[
            (&[35, 36], KICK),
            (&[37, 38, 39, 40], "BP_Snare_C"),
            (&[22, 26, 42, 44, 46], "BP_HiHat_C"),
            (&[48, 50], "BP_Tom1_C"),
            (&[45, 47], "BP_Tom2_C"),
            (&[43, 58], "BP_FloorTom_C"),
            (&[41], "BP_FloorTom2_C"),
            (&[49, 55], "BP_Crash15_C"),
            (&[57], "BP_Crash17_C"),
            (&[52], "BP_China15_C"),
            (&[51, 53, 59], "BP_Ride17_C"),
            (&[56], "BP_Cowbell_C"),
            (&[54], "BP_Tambourine1_C"),
            (&[81], "BP_Triangle_C"),
            (&[60], "BP_BongoH_C"),
            (&[61], "BP_BongoL_C"),
        ];
        Self(pairs.iter().flat_map(|(notes, class)| notes.iter().map(|n| (*n, class.to_string()))).collect())
    }
}

impl MidiMap {
    pub fn class_for(&self, note: u8) -> Option<&str> {
        self.0.get(&note).map(String::as_str)
    }

    /// Notes that play `class`, ascending.
    pub fn notes_for(&self, class: &str) -> Vec<u8> {
        self.0.iter().filter(|(_, c)| *c == class).map(|(n, _)| *n).collect()
    }

    /// Makes `note` play `class` (a note plays a single instrument).
    pub fn assign(&mut self, note: u8, class: &str) {
        self.0.insert(note, class.to_string());
    }

    pub fn unassign(&mut self, note: u8) {
        self.0.remove(&note);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_note_on_only() {
        assert_eq!(parse(&[0x99, 38, 100]), Some(NoteOn { note: 38, velocity: 100 }));
        assert_eq!(parse(&[0x99, 38, 0]), None);
        assert_eq!(parse(&[0x89, 38, 64]), None);
        assert_eq!(parse(&[0xb9, 4, 127]), None);
        assert_eq!(note_name(36), "C2");
    }

    #[test]
    fn map_assigns_and_serializes() {
        let mut map = MidiMap::default();
        assert_eq!(map.class_for(36), Some(KICK));
        map.assign(36, "BP_Snare_C");
        assert!(map.notes_for("BP_Snare_C").contains(&36));
        map.unassign(36);
        assert_eq!(map.class_for(36), None);
        let json = serde_json::to_string(&map).unwrap();
        assert_eq!(serde_json::from_str::<MidiMap>(&json).unwrap(), map);
    }
}
