//! Hit judgement and score keeping.
//!
//! A [`Judge`] follows one run of a chart. Hits (from a MIDI kit) are matched
//! to the closest pending note of the instrument that was played; notes that
//! leave the hit window without being played become misses.
//!
//! Notes are tracked by their index in [`Chart::notes`], which does not depend
//! on the lane order, so lanes can be rearranged during a run.

use crate::chart::{Chart, KICK_LANE};
use crate::instruments::{self, Shape, KICK};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Grade {
    Perfect,
    Great,
    Good,
    Miss,
}

impl Grade {
    pub const HITS: [Grade; 3] = [Grade::Perfect, Grade::Great, Grade::Good];

    pub fn label(self) -> &'static str {
        match self {
            Grade::Perfect => "Perfect",
            Grade::Great => "Great",
            Grade::Good => "Good",
            Grade::Miss => "Miss",
        }
    }

    fn points(self) -> u64 {
        match self {
            Grade::Perfect => 100,
            Grade::Great => 70,
            Grade::Good => 40,
            Grade::Miss => 0,
        }
    }

    /// Contribution to accuracy, 0..=1.
    fn weight(self) -> f64 {
        match self {
            Grade::Perfect => 1.0,
            Grade::Great => 0.7,
            Grade::Good => 0.4,
            Grade::Miss => 0.0,
        }
    }
}

/// Half widths of the hit windows, in seconds of real time.
const WINDOWS: [(Grade, f64); 3] = [(Grade::Perfect, 0.035), (Grade::Great, 0.070), (Grade::Good, 0.120)];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NoteState {
    Pending,
    Hit {
        grade: Grade,
        offset: f32,
    },
    Missed,
    /// Before the point where the run started (after a seek).
    Skipped,
}

/// Result of a hit that matched a note.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Judgement {
    pub note: usize,
    pub grade: Grade,
    /// Hit time minus note time, in seconds of chart time.
    pub offset: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Stats {
    pub score: u64,
    pub combo: u32,
    pub max_combo: u32,
    pub perfect: u32,
    pub great: u32,
    pub good: u32,
    pub miss: u32,
    /// Notes that are part of this run.
    pub notes: u32,
}

impl Stats {
    pub fn judged(&self) -> u32 {
        self.perfect + self.great + self.good + self.miss
    }

    /// Accuracy over the notes judged so far, 0..=1.
    pub fn accuracy(&self) -> f64 {
        let judged = self.judged();
        if judged == 0 {
            return 1.0;
        }
        let weighted = self.perfect as f64 * Grade::Perfect.weight()
            + self.great as f64 * Grade::Great.weight()
            + self.good as f64 * Grade::Good.weight();
        weighted / judged as f64
    }

    /// Score multiplier for the current combo: x1, x2, x3 or x4.
    pub fn multiplier(&self) -> u32 {
        1 + (self.combo / 10).min(3)
    }

    fn count(&mut self, grade: Grade) {
        match grade {
            Grade::Perfect => self.perfect += 1,
            Grade::Great => self.great += 1,
            Grade::Good => self.good += 1,
            Grade::Miss => self.miss += 1,
        }
        if grade == Grade::Miss {
            self.combo = 0;
        } else {
            self.score += grade.points() * self.multiplier() as u64;
            self.combo += 1;
            self.max_combo = self.max_combo.max(self.combo);
        }
    }
}

/// Letter grade for an accuracy.
pub fn rank(accuracy: f64) -> &'static str {
    match accuracy {
        a if a >= 0.95 => "S",
        a if a >= 0.90 => "A",
        a if a >= 0.80 => "B",
        a if a >= 0.70 => "C",
        _ => "D",
    }
}

#[derive(Clone)]
pub struct Judge {
    /// Instrument class of every chart note.
    classes: Vec<String>,
    note_times: Vec<f64>,
    /// Note indices of each class, in time order.
    by_class: Vec<Vec<u32>>,
    /// Per class, position in `by_class` of the first note not yet judged.
    next: Vec<usize>,
    states: Vec<NoteState>,
    /// Playback speed: windows are real time, the chart runs slower or faster.
    speed: f64,
    stats: Stats,
}

impl Judge {
    /// Starts a run at `start` (chart seconds). Earlier notes are skipped.
    pub fn new(chart: &Chart, start: f64, speed: f64) -> Self {
        let mut classes: Vec<String> = Vec::new();
        let mut note_class = Vec::with_capacity(chart.notes.len());
        for note in &chart.notes {
            let class = if note.lane == KICK_LANE { KICK } else { chart.lanes[note.lane as usize].class.as_str() };
            let id = classes.iter().position(|c| c == class).unwrap_or_else(|| {
                classes.push(class.to_string());
                classes.len() - 1
            });
            note_class.push(id as u16);
        }
        let mut by_class = vec![Vec::new(); classes.len()];
        for (i, &class) in note_class.iter().enumerate() {
            by_class[class as usize].push(i as u32);
        }
        let states: Vec<NoteState> =
            chart.notes.iter().map(|n| if n.time < start { NoteState::Skipped } else { NoteState::Pending }).collect();
        let next = by_class
            .iter()
            .map(|notes| notes.iter().take_while(|&&i| states[i as usize] == NoteState::Skipped).count())
            .collect();
        let notes = states.iter().filter(|s| **s == NoteState::Pending).count() as u32;
        Self {
            classes,
            note_times: chart.notes.iter().map(|n| n.time).collect(),
            by_class,
            next,
            states,
            speed: speed.max(0.1),
            stats: Stats { notes, ..Stats::default() },
        }
    }

    /// Playback speed changed: the windows follow real time.
    pub fn set_speed(&mut self, speed: f64) {
        self.speed = speed.max(0.1);
    }

    pub fn stats(&self) -> &Stats {
        &self.stats
    }

    pub fn state(&self, note: usize) -> NoteState {
        self.states.get(note).copied().unwrap_or(NoteState::Pending)
    }

    /// True once every note of the run has been judged.
    pub fn is_complete(&self) -> bool {
        self.stats.judged() >= self.stats.notes
    }

    fn window(&self) -> f64 {
        WINDOWS[WINDOWS.len() - 1].1 * self.speed
    }

    fn grade(&self, offset: f64) -> Option<Grade> {
        let real = offset.abs() / self.speed;
        WINDOWS.iter().find(|(_, w)| real <= *w).map(|(g, _)| *g)
    }

    /// Marks notes that can no longer be hit as missed. Returns how many.
    pub fn advance(&mut self, now: f64) -> u32 {
        let limit = now - self.window();
        let mut missed = 0;
        for class in 0..self.by_class.len() {
            while let Some(&note) = self.by_class[class].get(self.next[class]) {
                let note = note as usize;
                if self.states[note] == NoteState::Pending {
                    if self.note_times[note] >= limit {
                        break;
                    }
                    self.states[note] = NoteState::Missed;
                    self.stats.count(Grade::Miss);
                    missed += 1;
                }
                self.next[class] += 1;
            }
        }
        missed
    }

    /// Judges a hit of `class` at chart time `time`.
    ///
    /// The hit goes to the closest pending note of that instrument. When the
    /// chart has no such note nearby, cymbals also match the other sizes of
    /// the same cymbal (a kit with one crash can play two crash lanes).
    pub fn hit(&mut self, class: &str, time: f64) -> Option<Judgement> {
        self.advance(time);
        let exact = self.classes.iter().position(|c| c == class);
        let found = exact.and_then(|c| self.closest(&[c], time)).or_else(|| {
            let style = instruments::lookup(class);
            if style.shape != Shape::Cymbal {
                return None;
            }
            let family = instruments::family(class);
            let similar: Vec<usize> = (0..self.classes.len())
                .filter(|&c| Some(c) != exact && instruments::family(&self.classes[c]) == family)
                .collect();
            self.closest(&similar, time)
        })?;
        let offset = time - self.note_times[found];
        let grade = self.grade(offset)?;
        self.states[found] = NoteState::Hit { grade, offset: offset as f32 };
        self.stats.count(grade);
        Some(Judgement { note: found, grade, offset })
    }

    /// Closest pending note of the given classes within the hit window.
    fn closest(&self, classes: &[usize], time: f64) -> Option<usize> {
        let window = self.window();
        let mut best: Option<(usize, f64)> = None;
        for &class in classes {
            for &note in &self.by_class[class][self.next[class]..] {
                let note = note as usize;
                let distance = (self.note_times[note] - time).abs();
                if self.note_times[note] > time + window {
                    break;
                }
                if self.states[note] == NoteState::Pending
                    && distance <= window
                    && best.is_none_or(|(_, d)| distance < d)
                {
                    best = Some((note, distance));
                }
            }
        }
        best.map(|(note, _)| note)
    }
}

/// Best result of a song difficulty, stored locally.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub score: u64,
    pub accuracy: f64,
    pub max_combo: u32,
    pub perfect: u32,
    pub great: u32,
    pub good: u32,
    pub miss: u32,
    /// Unix time, seconds.
    pub played_at: u64,
}

impl Record {
    pub fn from_stats(stats: &Stats) -> Self {
        Self {
            score: stats.score,
            accuracy: stats.accuracy(),
            max_combo: stats.max_combo,
            perfect: stats.perfect,
            great: stats.great,
            good: stats.good,
            miss: stats.miss,
            played_at: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()),
        }
    }
}

/// Best records of every song difficulty, saved as JSON.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RecordBook(BTreeMap<String, Record>);

impl RecordBook {
    pub fn load(path: &Path) -> Self {
        std::fs::read(path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        crate::settings::write_atomic(path, &serde_json::to_vec_pretty(self)?)
    }

    fn key(song: &str, difficulty: &str) -> String {
        format!("{song}/{difficulty}")
    }

    pub fn best(&self, song: &str, difficulty: &str) -> Option<&Record> {
        self.0.get(&Self::key(song, difficulty))
    }

    /// Keeps `record` if it beats the stored one. Returns true when it does.
    pub fn submit(&mut self, song: &str, difficulty: &str, record: Record) -> bool {
        let key = Self::key(song, difficulty);
        let better = self.0.get(&key).is_none_or(|old| record.score > old.score);
        if better {
            self.0.insert(key, record);
        }
        better
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart::{Lane, Note};

    fn chart(notes: &[(f64, u16)], classes: &[&str]) -> Chart {
        Chart {
            lanes: classes.iter().map(|c| Lane { class: c.to_string(), style: instruments::lookup(c) }).collect(),
            has_kick: notes.iter().any(|n| n.1 == KICK_LANE),
            notes: notes.iter().map(|&(time, lane)| Note { time, lane, velocity: 1.0 }).collect(),
            beats: Vec::new(),
            duration: 10.0,
        }
    }

    #[test]
    fn grades_hits_and_misses() {
        let c = chart(&[(1.0, 0), (1.0, KICK_LANE), (2.0, 0), (3.0, 0)], &["BP_Snare_C"]);
        let mut judge = Judge::new(&c, 0.0, 1.0);
        assert_eq!(judge.hit("BP_Snare_C", 1.01).unwrap().grade, Grade::Perfect);
        assert_eq!(judge.hit(KICK, 1.06).unwrap().grade, Grade::Great);
        // Wrong instrument or too far away: no note.
        assert!(judge.hit("BP_HiHat_C", 2.0).is_none());
        assert!(judge.hit("BP_Snare_C", 2.5).is_none());
        judge.advance(10.0);
        let stats = judge.stats();
        assert_eq!((stats.perfect, stats.great, stats.miss), (1, 1, 2));
        assert_eq!(stats.max_combo, 2);
        assert_eq!(stats.combo, 0);
        assert!(judge.is_complete());
    }

    #[test]
    fn cymbals_fall_back_to_the_same_family() {
        let c = chart(&[(1.0, 0), (2.0, 1)], &["BP_Crash15_C", "BP_Tom1_C"]);
        let mut judge = Judge::new(&c, 0.0, 1.0);
        assert!(judge.hit("BP_Crash17_C", 1.0).is_some());
        assert!(judge.hit("BP_Tom2_C", 2.0).is_none());
    }

    #[test]
    fn windows_scale_with_speed_and_seek_skips() {
        let c = chart(&[(1.0, 0), (5.0, 0)], &["BP_Snare_C"]);
        let mut judge = Judge::new(&c, 2.0, 0.5);
        assert_eq!(judge.state(0), NoteState::Skipped);
        assert_eq!(judge.stats().notes, 1);
        // 30 ms of chart time at half speed is 60 ms of real time.
        assert_eq!(judge.hit("BP_Snare_C", 5.03).unwrap().grade, Grade::Great);
    }

    #[test]
    fn record_book_keeps_the_best() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("records.json");
        let mut book = RecordBook::load(&path);
        let mut stats = Stats { score: 500, ..Stats::default() };
        assert!(book.submit("song", "Hard", Record::from_stats(&stats)));
        stats.score = 300;
        assert!(!book.submit("song", "Hard", Record::from_stats(&stats)));
        book.save(&path).unwrap();
        assert_eq!(RecordBook::load(&path).best("song", "Hard").unwrap().score, 500);
    }
}
