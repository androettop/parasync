//! Playable representation of a chart: lanes, time-sorted notes and beat lines.

use crate::instruments::{self, Instrument, KICK};
use crate::song::Rlrr;
use std::collections::HashMap;

/// Lane index used for kick notes (drawn across the whole highway).
pub const KICK_LANE: u16 = u16::MAX;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Note {
    pub time: f64,
    pub lane: u16,
    /// Normalised velocity, 0..=1.
    pub velocity: f32,
}

#[derive(Debug, Clone)]
pub struct Lane {
    pub class: String,
    pub style: &'static Instrument,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BeatLine {
    pub time: f64,
    /// First beat of a measure.
    pub downbeat: bool,
    /// Half-beat subdivision.
    pub half: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Chart {
    pub lanes: Vec<Lane>,
    pub has_kick: bool,
    /// Sorted by time.
    pub notes: Vec<Note>,
    /// Sorted by time.
    pub beats: Vec<BeatLine>,
    pub duration: f64,
}

impl Chart {
    /// Builds a chart. `lane_order` is the user's preferred class order.
    pub fn build<'a>(song: &'a Rlrr, lane_order: &[String]) -> Self {
        // Events name a kit piece; the kit says its class. Charts without a
        // kit use the class in the name (`BP_Snare_C_1` -> `BP_Snare_C`).
        let kit: HashMap<&str, &str> = song.instruments.iter().map(|i| (i.name.as_str(), i.class.as_str())).collect();
        let class_of =
            |name: &'a str| -> &'a str { kit.get(name).copied().unwrap_or_else(|| instruments::class_of(name)) };

        let mut classes: Vec<String> = Vec::new();
        let mut has_kick = false;
        for event in &song.events {
            let class = class_of(&event.name);
            if instruments::lookup(class).class == KICK {
                has_kick = true;
            } else if !classes.iter().any(|c| c == class) {
                classes.push(class.to_string());
            }
        }
        instruments::sort_lanes(&mut classes, lane_order);

        let mut notes: Vec<Note> = song
            .events
            .iter()
            .filter(|e| e.time.is_finite())
            .map(|e| {
                let class = class_of(&e.name);
                let lane = if instruments::lookup(class).class == KICK {
                    KICK_LANE
                } else {
                    classes.iter().position(|c| c == class).unwrap_or(0) as u16
                };
                Note { time: e.time, lane, velocity: (e.vel / 127.0).clamp(0.05, 1.0) as f32 }
            })
            .collect();
        notes.sort_by(|a, b| a.time.total_cmp(&b.time));

        let last_note = notes.last().map_or(0.0, |n| n.time);
        let duration = song.recording_metadata.length.max(last_note + 1.0);

        Self {
            lanes: classes.into_iter().map(|class| Lane { style: instruments::lookup(&class), class }).collect(),
            has_kick,
            notes,
            beats: beat_lines(song, duration),
            duration,
        }
    }

    /// Indices of the notes with `from <= time < to`.
    pub fn note_range(&self, from: f64, to: f64) -> std::ops::Range<usize> {
        range(&self.notes, from, to, |n| n.time)
    }

    /// Notes with `from <= time < to`.
    pub fn notes_between(&self, from: f64, to: f64) -> &[Note] {
        &self.notes[self.note_range(from, to)]
    }

    pub fn beats_between(&self, from: f64, to: f64) -> &[BeatLine] {
        &self.beats[range(&self.beats, from, to, |b| b.time)]
    }

    /// Lane a pad of `class` lights up: the lane of that class or, for a
    /// cymbal missing from the chart, one of the same family (as the judge
    /// counts it). `None` when the chart has no such lane.
    pub fn lane_of(&self, class: &str) -> Option<u16> {
        if instruments::lookup(class).class == KICK {
            return self.has_kick.then_some(KICK_LANE);
        }
        let exact = self.lanes.iter().position(|l| l.class == class);
        let similar = || {
            let cymbal = instruments::lookup(class).shape == instruments::Shape::Cymbal;
            let family = instruments::family(class);
            self.lanes.iter().position(|l| cymbal && instruments::family(&l.class) == family)
        };
        exact.or_else(similar).map(|lane| lane as u16)
    }

    /// Notes per lane, useful for summaries.
    pub fn lane_counts(&self) -> Vec<usize> {
        let mut counts = vec![0; self.lanes.len()];
        for note in &self.notes {
            if let Some(c) = counts.get_mut(note.lane as usize) {
                *c += 1;
            }
        }
        counts
    }
}

fn range<T>(items: &[T], from: f64, to: f64, time: impl Fn(&T) -> f64) -> std::ops::Range<usize> {
    let start = items.partition_point(|i| time(i) < from);
    let end = items.partition_point(|i| time(i) < to);
    start..end.max(start)
}

fn beat_lines(song: &Rlrr, duration: f64) -> Vec<BeatLine> {
    let mut sections: Vec<_> = song.bpm_events.iter().filter(|b| b.bpm > 0.0 && b.time.is_finite()).collect();
    sections.sort_by(|a, b| a.time.total_cmp(&b.time));

    let mut beats = Vec::new();
    let mut beats_per_measure = 4u32;
    for (i, section) in sections.iter().enumerate() {
        if let Some((num, _)) = section.time_signature {
            beats_per_measure = num.max(1);
        }
        let start = section.time.max(0.0);
        let end = sections.get(i + 1).map_or(duration, |n| n.time.min(duration));
        let period = 60.0 / section.bpm;
        if end <= start || period < 0.05 {
            continue;
        }
        let count = ((end - start) / period).ceil() as u32;
        for beat in 0..count {
            let time = start + beat as f64 * period;
            beats.push(BeatLine { time, downbeat: beat % beats_per_measure == 0, half: false });
            beats.push(BeatLine { time: time + period / 2.0, downbeat: false, half: true });
        }
    }
    beats.sort_by(|a, b| a.time.total_cmp(&b.time));
    beats
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::{BpmEvent, Event, KitPiece};

    fn event(name: &str, time: f64) -> Event {
        Event { name: name.into(), vel: 127.0, time }
    }

    #[test]
    fn builds_lanes_and_sorted_notes() {
        let song = Rlrr {
            events: vec![
                event("BP_Snare_C_1", 2.0),
                event("BP_HiHat_C_1", 1.0),
                event("BP_Kick_C_1", 1.0),
                event("BP_Tom2_C_2", 3.0),
            ],
            bpm_events: vec![BpmEvent { bpm: 60.0, time: 0.0, time_signature: None }],
            ..Default::default()
        };
        let chart = Chart::build(&song, &[]);
        let classes: Vec<_> = chart.lanes.iter().map(|l| l.class.as_str()).collect();
        assert_eq!(classes, ["BP_HiHat_C", "BP_Snare_C", "BP_Tom2_C"]);
        assert!(chart.has_kick);
        assert_eq!(chart.notes[0].time, 1.0);
        assert_eq!(chart.notes_between(1.5, 3.0).len(), 1);
        assert_eq!(chart.lane_counts(), vec![1, 1, 1]);
        // 4s at 60bpm => beats at 0,1,2,3 plus half beats
        assert_eq!(chart.beats.iter().filter(|b| !b.half).count(), 4);
        assert!(chart.beats[0].downbeat);
    }

    #[test]
    fn finds_the_lane_of_a_pad() {
        let song = Rlrr {
            events: vec![event("BP_Snare_C_1", 1.0), event("BP_Crash15_C_1", 2.0), event("BP_Kick_C_1", 3.0)],
            ..Default::default()
        };
        let chart = Chart::build(&song, &[]);
        let lane = |class| chart.lane_of(class).map(|l| chart.lanes.get(l as usize).map_or("kick", |l| &l.class));
        assert_eq!(lane("BP_Snare_C"), Some("BP_Snare_C"));
        assert_eq!(lane("BP_Crash17_C"), Some("BP_Crash15_C"));
        assert_eq!(lane("BP_Kick_C"), Some("kick"));
        assert_eq!(lane("BP_Tom1_C"), None);
    }

    #[test]
    fn uses_the_kit_to_find_classes() {
        let song = Rlrr {
            instruments: vec![
                KitPiece { name: "Snare Left".into(), class: "BP_Snare_C".into() },
                KitPiece { name: "BP_Snare_C_2".into(), class: "BP_Snare_C".into() },
            ],
            events: vec![event("Snare Left", 1.0), event("BP_Snare_C_2", 2.0), event("BP_Ride17_C_1", 3.0)],
            ..Default::default()
        };
        let chart = Chart::build(&song, &[]);
        let classes: Vec<_> = chart.lanes.iter().map(|l| l.class.as_str()).collect();
        assert_eq!(classes, ["BP_Snare_C", "BP_Ride17_C"]);
        assert_eq!(chart.lane_counts(), vec![2, 1]);
    }
}
