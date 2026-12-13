//! One play session: the chart, its audio and the score of the current run.

use parasync_core::audio::AudioPlayer;
use parasync_core::chart::Chart;
use parasync_core::library::LocalSong;
use parasync_core::scoring::{Judge, Judgement, Record};
use parasync_core::song::Rlrr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

/// A parsed difficulty, ready to play.
pub struct Loaded {
    pub difficulty: usize,
    pub rlrr: Arc<Rlrr>,
    pub chart: Arc<Chart>,
}

impl Loaded {
    /// Parses a difficulty. Runs off the UI thread.
    pub fn load(song: &LocalSong, difficulty: usize, lane_order: &[String]) -> anyhow::Result<Self> {
        let path = &song
            .difficulties
            .get(difficulty)
            .ok_or_else(|| anyhow::anyhow!(crate::i18n::t("player.no_charts")))?
            .chart;
        let rlrr = Rlrr::load(path)?;
        let chart = Chart::build(&rlrr, lane_order);
        Ok(Self { difficulty, rlrr: Arc::new(rlrr), chart: Arc::new(chart) })
    }
}

/// A pad of the kit played at `time`, on the clock of the screen.
#[derive(Clone, Copy)]
pub struct PadHit {
    pub lane: u16,
    pub time: f64,
}

/// How long pad hits are kept for their effects.
const PAD_HIT_MEMORY: f64 = 1.;

pub struct Session {
    pub song: Arc<LocalSong>,
    pub difficulty: usize,
    pub chart: Arc<Chart>,
    rlrr: Arc<Rlrr>,
    pub audio: AudioPlayer,
    /// Seconds of audio before the chart starts (the chart's calibration
    /// offset). Everything outside this file works in chart time.
    pub audio_offset: f64,
    /// Score of the run; exists once a MIDI kit is in use.
    judge: Option<Arc<Judge>>,
    /// Recent pad hits, played notes or not.
    pad_hits: Vec<PadHit>,
    /// The run counts for records: started at the beginning, at normal
    /// speed, without seeking or changing difficulty.
    ranked: bool,
}

impl Session {
    pub fn new(song: Arc<LocalSong>, loaded: Loaded) -> anyhow::Result<Self> {
        let audio = open_audio(&song, &loaded.rlrr)?;
        Ok(Self {
            song,
            difficulty: loaded.difficulty,
            chart: loaded.chart,
            audio_offset: loaded.rlrr.audio_file_data.offset_seconds(),
            rlrr: loaded.rlrr,
            audio,
            judge: None,
            pad_hits: Vec::new(),
            ranked: false,
        })
    }

    pub fn difficulty_name(&self) -> &str {
        self.song.difficulties.get(self.difficulty).map_or("", |d| d.name.as_str())
    }

    pub fn judge(&self) -> Option<&Arc<Judge>> {
        self.judge.as_ref()
    }

    pub fn pad_hits(&self) -> &[PadHit] {
        &self.pad_hits
    }

    /// Remembers a pad hit so its lane lights up, whether it played a note or not.
    pub fn light_pad(&mut self, class: &str, time: f64) {
        if let Some(lane) = self.chart.lane_of(class) {
            self.pad_hits.retain(|hit| (time - hit.time).abs() < PAD_HIT_MEMORY);
            self.pad_hits.push(PadHit { lane, time });
        }
    }

    pub fn is_ranked(&self) -> bool {
        self.ranked
    }

    /// Plays from the start, after `lead_in` seconds of count-in.
    pub fn start(&mut self, lead_in: f64, scoring: bool) {
        self.audio.seek(self.audio_offset - lead_in);
        self.audio.play();
        self.ranked = self.audio.speed() == 1.0;
        self.judge = scoring.then(|| Arc::new(Judge::new(&self.chart, 0.0, self.audio.speed())));
        self.pad_hits.clear();
    }

    /// Jumps to `time` (chart seconds). The run no longer counts for records.
    pub fn seek(&mut self, time: f64) {
        self.audio.seek(time + self.audio_offset);
        self.restart_judge(time);
    }

    pub fn set_speed(&mut self, speed: f64) {
        self.audio.set_speed(speed);
        if let Some(judge) = &mut self.judge {
            Arc::make_mut(judge).set_speed(self.audio.speed());
        }
        self.ranked = false;
    }

    /// Switches to another difficulty at the same song position.
    pub fn switch(&mut self, loaded: Loaded) -> anyhow::Result<()> {
        let now = self.audio.position() - self.audio_offset;
        if loaded.rlrr.audio_file_data != self.rlrr.audio_file_data {
            let audio = open_audio(&self.song, &loaded.rlrr)?;
            self.audio_offset = loaded.rlrr.audio_file_data.offset_seconds();
            audio.set_speed(self.audio.speed());
            audio.seek(now + self.audio_offset);
            if self.audio.is_playing() {
                audio.play();
            }
            self.audio = audio;
        }
        self.difficulty = loaded.difficulty;
        self.rlrr = loaded.rlrr;
        self.chart = loaded.chart;
        self.restart_judge(now);
        Ok(())
    }

    /// Rebuilds the lanes after the lane order changed. The score is kept:
    /// it follows notes, not lanes.
    pub fn reorder_lanes(&mut self, lane_order: &[String]) {
        self.chart = Arc::new(Chart::build(&self.rlrr, lane_order));
    }

    fn restart_judge(&mut self, from: f64) {
        self.ranked = false;
        self.pad_hits.clear();
        if self.judge.is_some() {
            self.judge = Some(Arc::new(Judge::new(&self.chart, from, self.audio.speed())));
        }
    }

    /// Chart time that was playing at `instant`.
    pub fn time_at(&self, instant: Instant) -> f64 {
        self.audio.position_at(instant) - self.audio_offset
    }

    /// Marks the notes that went by unplayed.
    pub fn advance(&mut self, time: f64) {
        if let Some(judge) = &mut self.judge {
            if judge.stats().judged() < judge.stats().notes {
                Arc::make_mut(judge).advance(time);
            }
        }
    }

    /// Judges a pad hit. The first hit turns scoring on; the run still counts
    /// if no note was missed before it.
    pub fn hit(&mut self, class: &str, time: f64) -> Option<Judgement> {
        let judge = self.judge.get_or_insert_with(|| {
            let first_note = self.chart.notes.first().map_or(f64::INFINITY, |n| n.time);
            if time > first_note - 0.2 {
                self.ranked = false;
            }
            Arc::new(Judge::new(&self.chart, time.min(first_note), self.audio.speed()))
        });
        Arc::make_mut(judge).hit(class, time)
    }

    /// Record of a finished run, if it counts.
    pub fn record(&self) -> Option<Record> {
        let stats = self.judge.as_ref()?.stats();
        let played = stats.perfect + stats.great + stats.good > 0;
        (self.ranked && played).then(|| Record::from_stats(stats))
    }
}

fn open_audio(song: &LocalSong, rlrr: &Rlrr) -> anyhow::Result<AudioPlayer> {
    let files = &rlrr.audio_file_data;
    let resolve =
        |names: &[String]| -> Vec<PathBuf> { names.iter().map(|n| song.dir.join(n)).filter(|p| p.is_file()).collect() };
    AudioPlayer::open(&resolve(&files.song_tracks), &resolve(&files.drum_tracks))
}
