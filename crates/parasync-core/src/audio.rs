//! Streaming multi-track player.
//!
//! A decoder thread mixes the song stems and the drum stems into a lock-free
//! ring buffer (4 channels: song L/R, drums L/R). The output callback applies
//! the per-group gains, so muting the drums is instant, and keeps the playback
//! clock that drives the highway.
//!
//! Playback speed is changed with a time stretcher (a port of Signalsmith
//! Stretch), so slower or faster practice keeps the original pitch. At normal
//! speed the stretcher is bypassed.
//!
//! Seeking (and changing speed) uses a small handshake so stale audio is never
//! played: the controller bumps `seek_epoch`, the decoder repositions and
//! publishes `decoder_epoch`, the callback discards everything buffered and
//! publishes `flushed_epoch`, and only then the decoder pushes new audio.

use anyhow::{anyhow, Context, Result};
use audio_stretch::AudioStretch;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use std::collections::VecDeque;
use std::fs::File;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering::*};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{Decoder, DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

const CHANNELS: usize = 4;
const CHUNK_FRAMES: usize = 1024;
const BUFFER_SECONDS: f64 = 0.35;
/// Supported playback speeds.
pub const MIN_SPEED: f64 = 0.5;
pub const MAX_SPEED: f64 = 1.5;

/// An `f64` that can be shared between threads.
struct AtomicF64(AtomicU64);

impl AtomicF64 {
    fn new(value: f64) -> Self {
        Self(AtomicU64::new(value.to_bits()))
    }
    fn load(&self) -> f64 {
        f64::from_bits(self.0.load(Acquire))
    }
    fn store(&self, value: f64) {
        self.0.store(value.to_bits(), Release);
    }
}

struct Shared {
    sample_rate: u32,
    playing: AtomicBool,
    /// Song frame (output rate) at the start of the last callback buffer.
    clock: AtomicF64,
    /// Frames written by the last callback.
    last_written: AtomicU32,
    /// Nanoseconds since `epoch` when the last callback ran.
    callback_nanos: AtomicU64,
    /// Output latency reported by the device, in nanoseconds.
    latency_nanos: AtomicU64,
    epoch: Instant,
    /// Speed of the audio in the ring buffer: song frames per output frame.
    speed: AtomicF64,
    seek_epoch: AtomicU64,
    seek_target: AtomicI64,
    decoder_epoch: AtomicU64,
    flushed_epoch: AtomicU64,
    song_gain: AtomicU32,
    drum_gain: AtomicU32,
    finished: AtomicBool,
}

enum Command {
    Seek { frame: i64, speed: f64, epoch: u64 },
    Quit,
}

/// Plays the song and drum tracks of a chart.
pub struct AudioPlayer {
    shared: Arc<Shared>,
    commands: mpsc::Sender<Command>,
    has_drums: bool,
    /// Keeps the output thread, and with it the stream, alive until dropped.
    _output: mpsc::Sender<()>,
}

impl AudioPlayer {
    pub fn open(song_tracks: &[PathBuf], drum_tracks: &[PathBuf]) -> Result<Self> {
        let host = cpal::default_host();
        let device = host.default_output_device().ok_or_else(|| anyhow!("no audio output device"))?;
        let supported = device.default_output_config().context("no usable audio output format")?;
        let sample_format = supported.sample_format();
        let config: cpal::StreamConfig = supported.into();
        let sample_rate = config.sample_rate.0;

        let mut tracks = Vec::new();
        for (paths, drums) in [(song_tracks, false), (drum_tracks, true)] {
            for path in paths {
                match Track::open(path.clone(), drums, sample_rate) {
                    Ok(track) => tracks.push(track),
                    Err(err) => log::warn!("skipping track {}: {err:#}", path.display()),
                }
            }
        }
        if tracks.is_empty() {
            return Err(anyhow!("none of the audio tracks could be opened"));
        }
        let has_drums = tracks.iter().any(|t| t.drums);

        let shared = Arc::new(Shared {
            sample_rate,
            playing: AtomicBool::new(false),
            clock: AtomicF64::new(0.0),
            last_written: AtomicU32::new(0),
            callback_nanos: AtomicU64::new(0),
            latency_nanos: AtomicU64::new(0),
            epoch: Instant::now(),
            speed: AtomicF64::new(1.0),
            seek_epoch: AtomicU64::new(0),
            seek_target: AtomicI64::new(0),
            decoder_epoch: AtomicU64::new(0),
            flushed_epoch: AtomicU64::new(0),
            song_gain: AtomicU32::new(1f32.to_bits()),
            drum_gain: AtomicU32::new(1f32.to_bits()),
            finished: AtomicBool::new(false),
        });

        let capacity = (sample_rate as f64 * BUFFER_SECONDS) as usize * CHANNELS;
        let max_chunk = Mixer::max_output_frames() * CHANNELS;
        let (producer, consumer) = rtrb::RingBuffer::<f32>::new(capacity.max(max_chunk * 2));
        let (commands, receiver) = mpsc::channel();

        let decoder_shared = shared.clone();
        std::thread::Builder::new()
            .name("audio-decoder".into())
            .spawn(move || Mixer::new(tracks, producer, decoder_shared, receiver).run())?;

        let output = spawn_output(device, config, sample_format, shared.clone(), consumer)?;
        Ok(Self { shared, commands, has_drums, _output: output })
    }

    pub fn has_drums(&self) -> bool {
        self.has_drums
    }

    pub fn play(&self) {
        self.shared.playing.store(true, SeqCst);
    }

    /// Stops at what is being heard. The audio still in the output buffer is
    /// dropped, so the position does not jump ahead by the output latency, and
    /// playing again resumes right there.
    pub fn pause(&self) {
        if self.is_playing() {
            let heard = self.position();
            self.shared.playing.store(false, SeqCst);
            self.seek(heard);
        }
    }

    pub fn is_playing(&self) -> bool {
        self.shared.playing.load(Relaxed)
    }

    /// True once every track has been fully played.
    pub fn is_finished(&self) -> bool {
        self.shared.finished.load(Relaxed)
    }

    /// Current playback speed (1.0 is normal).
    pub fn speed(&self) -> f64 {
        self.shared.speed.load()
    }

    /// Moves the playhead; negative values add silence before the song.
    pub fn seek(&self, seconds: f64) {
        self.reposition(seconds, self.speed());
    }

    /// Changes the playback speed, keeping the pitch.
    pub fn set_speed(&self, speed: f64) {
        let speed = speed.clamp(MIN_SPEED, MAX_SPEED);
        if (speed - self.speed()).abs() > 1e-6 {
            self.reposition(self.position(), speed);
        }
    }

    fn reposition(&self, seconds: f64, speed: f64) {
        let s = &*self.shared;
        let frame = (seconds * s.sample_rate as f64).round() as i64;
        s.seek_target.store(frame, SeqCst);
        s.clock.store(frame as f64);
        s.speed.store(speed);
        s.last_written.store(0, SeqCst);
        s.finished.store(false, SeqCst);
        let epoch = s.seek_epoch.fetch_add(1, SeqCst) + 1;
        let _ = self.commands.send(Command::Seek { frame, speed, epoch });
    }

    pub fn set_drum_volume(&self, gain: f32) {
        self.shared.drum_gain.store(gain.clamp(0.0, 2.0).to_bits(), Relaxed);
    }

    pub fn set_song_volume(&self, gain: f32) {
        self.shared.song_gain.store(gain.clamp(0.0, 2.0).to_bits(), Relaxed);
    }

    /// Song position (seconds) of the audio currently leaving the speakers,
    /// interpolated between callbacks for smooth animation.
    pub fn position(&self) -> f64 {
        self.position_at(Instant::now())
    }

    /// Delay between writing audio and hearing it, as reported by the device.
    pub fn output_latency(&self) -> Duration {
        Duration::from_nanos(self.shared.latency_nanos.load(Relaxed))
    }

    /// Song position that was playing at `instant`, for timestamped input.
    pub fn position_at(&self, instant: Instant) -> f64 {
        let s = &*self.shared;
        let rate = s.sample_rate as f64;
        let base = s.clock.load() / rate;
        if !s.playing.load(Relaxed) || s.seek_epoch.load(Relaxed) != s.flushed_epoch.load(Relaxed) {
            return base;
        }
        let at = instant.saturating_duration_since(s.epoch).as_nanos() as u64;
        let since = at.saturating_sub(s.callback_nanos.load(Relaxed)) as f64 / 1e9;
        let written = s.last_written.load(Relaxed) as f64 / rate;
        let latency = s.latency_nanos.load(Relaxed) as f64 / 1e9;
        base + (since.min(written + 0.005) - latency.min(0.25)) * s.speed.load()
    }
}

// The UI opens players on background threads.
const _: () = {
    const fn assert_send<T: Send>() {}
    assert_send::<AudioPlayer>();
};

impl Drop for AudioPlayer {
    fn drop(&mut self) {
        self.shared.playing.store(false, SeqCst);
        let _ = self.commands.send(Command::Quit);
    }
}

/// Opens the output stream on its own thread: on some platforms a stream can not
/// move between threads, while the player has to. The stream closes when the
/// returned sender is dropped.
fn spawn_output(
    device: cpal::Device,
    config: cpal::StreamConfig,
    sample_format: cpal::SampleFormat,
    shared: Arc<Shared>,
    consumer: rtrb::Consumer<f32>,
) -> Result<mpsc::Sender<()>> {
    let (started_tx, started_rx) = mpsc::sync_channel(1);
    let (stop_tx, stop_rx) = mpsc::channel::<()>();
    std::thread::Builder::new().name("audio-output".into()).spawn(move || {
        let stream = match sample_format {
            cpal::SampleFormat::I16 => build_stream::<i16>(&device, &config, shared, consumer),
            cpal::SampleFormat::U16 => build_stream::<u16>(&device, &config, shared, consumer),
            cpal::SampleFormat::I32 => build_stream::<i32>(&device, &config, shared, consumer),
            _ => build_stream::<f32>(&device, &config, shared, consumer),
        }
        .and_then(|stream| stream.play().context("starting audio output").map(|_| stream));
        match stream {
            Ok(stream) => {
                let _ = started_tx.send(Ok(()));
                // Returns once the player is dropped.
                let _ = stop_rx.recv();
                drop(stream);
            }
            Err(err) => {
                let _ = started_tx.send(Err(err));
            }
        }
    })?;
    started_rx.recv().context("audio output thread stopped")??;
    Ok(stop_tx)
}

fn build_stream<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    shared: Arc<Shared>,
    mut consumer: rtrb::Consumer<f32>,
) -> Result<cpal::Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let out_channels = config.channels as usize;
    let mut local_epoch = 0u64;
    let mut song_gain = 1.0f32;
    let mut drum_gain = 1.0f32;
    let stream = device.build_output_stream(
        config,
        move |data: &mut [T], info: &cpal::OutputCallbackInfo| {
            let s = &*shared;
            let ts = info.timestamp();
            if let Some(latency) = ts.playback.duration_since(&ts.callback) {
                s.latency_nanos.store(latency.as_nanos() as u64, Relaxed);
            }
            s.callback_nanos.store(s.epoch.elapsed().as_nanos() as u64, Relaxed);
            let silence = T::from_sample(0.0f32);

            // Seek handshake: drop stale audio until the decoder caught up.
            let wanted = s.seek_epoch.load(Acquire);
            if wanted != local_epoch {
                let stale = consumer.slots();
                if let Ok(chunk) = consumer.read_chunk(stale) {
                    chunk.commit_all();
                }
                if s.decoder_epoch.load(Acquire) == wanted {
                    local_epoch = wanted;
                    s.clock.store(s.seek_target.load(Acquire) as f64);
                    s.flushed_epoch.store(wanted, Release);
                }
                data.fill(silence);
                s.last_written.store(0, Relaxed);
                return;
            }

            if !s.playing.load(Relaxed) {
                data.fill(silence);
                s.last_written.store(0, Relaxed);
                return;
            }

            let target_song = f32::from_bits(s.song_gain.load(Relaxed));
            let target_drums = f32::from_bits(s.drum_gain.load(Relaxed));
            let frames = data.len() / out_channels;
            let available = (consumer.slots() / CHANNELS).min(frames);
            let mut written = 0;
            if let Ok(chunk) = consumer.read_chunk(available * CHANNELS) {
                let (a, b) = chunk.as_slices();
                let mut samples = a.iter().chain(b.iter()).copied();
                for frame in data.chunks_mut(out_channels).take(available) {
                    let (sl, sr, dl, dr) = (
                        samples.next().unwrap_or(0.0),
                        samples.next().unwrap_or(0.0),
                        samples.next().unwrap_or(0.0),
                        samples.next().unwrap_or(0.0),
                    );
                    song_gain += (target_song - song_gain) * 0.004;
                    drum_gain += (target_drums - drum_gain) * 0.004;
                    let l = (sl * song_gain + dl * drum_gain).clamp(-1.0, 1.0);
                    let r = (sr * song_gain + dr * drum_gain).clamp(-1.0, 1.0);
                    match frame.len() {
                        1 => frame[0] = T::from_sample((l + r) * 0.5),
                        _ => {
                            frame[0] = T::from_sample(l);
                            frame[1] = T::from_sample(r);
                            for extra in &mut frame[2..] {
                                *extra = silence;
                            }
                        }
                    }
                    written += 1;
                }
                chunk.commit_all();
            }
            // Underrun: output silence without advancing the clock, so
            // audio and visuals stay in sync.
            for sample in &mut data[written * out_channels..] {
                *sample = silence;
            }
            let previous = s.last_written.swap(written as u32, Relaxed) as f64;
            s.clock.store(s.clock.load() + previous * s.speed.load());
        },
        |err| log::error!("audio output error: {err}"),
        None,
    )?;
    Ok(stream)
}

// ── Decoder thread ───────────────────────────────────────────────────────────

struct Mixer {
    tracks: Vec<Track>,
    producer: rtrb::Producer<f32>,
    shared: Arc<Shared>,
    commands: mpsc::Receiver<Command>,
    /// Song frame of the next frame to read from the tracks.
    position: i64,
    epoch: u64,
    /// Interleaved song frames read from the tracks.
    source: Vec<f32>,
    /// `None` at normal speed.
    stretch: Option<Stretch>,
}

impl Mixer {
    fn new(
        tracks: Vec<Track>,
        producer: rtrb::Producer<f32>,
        shared: Arc<Shared>,
        commands: mpsc::Receiver<Command>,
    ) -> Self {
        Self {
            tracks,
            producer,
            shared,
            commands,
            position: 0,
            epoch: 0,
            source: vec![0.0; CHUNK_FRAMES * CHANNELS],
            stretch: None,
        }
    }

    /// Largest number of frames pushed at once (at the slowest speed).
    fn max_output_frames() -> usize {
        (CHUNK_FRAMES as f64 / MIN_SPEED).ceil() as usize + 1
    }

    fn run(mut self) {
        loop {
            match self.commands.try_recv() {
                Ok(Command::Quit) | Err(mpsc::TryRecvError::Disconnected) => return,
                Ok(Command::Seek { frame, speed, epoch }) => {
                    self.seek(frame, speed);
                    self.epoch = epoch;
                    self.shared.decoder_epoch.store(epoch, Release);
                    continue;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
            let flushed = self.shared.flushed_epoch.load(Acquire) == self.epoch;
            if !flushed || self.producer.slots() < Self::max_output_frames() * CHANNELS {
                std::thread::sleep(Duration::from_millis(4));
                continue;
            }
            self.read_source(CHUNK_FRAMES);
            let output = match &mut self.stretch {
                Some(stretch) => stretch.process(&self.source),
                None => &self.source,
            };
            if let Ok(mut chunk) = self.producer.write_chunk_uninit(output.len()) {
                let (a, b) = chunk.as_mut_slices();
                let split = a.len();
                for (dst, src) in a.iter_mut().zip(&output[..split]) {
                    dst.write(*src);
                }
                for (dst, src) in b.iter_mut().zip(&output[split..]) {
                    dst.write(*src);
                }
                // SAFETY: every slot of both slices was initialised above.
                unsafe { chunk.commit_all() };
            }
        }
    }

    fn seek(&mut self, frame: i64, speed: f64) {
        self.position = frame;
        let seconds = frame.max(0) as f64 / self.shared.sample_rate as f64;
        for track in &mut self.tracks {
            track.seek(seconds);
        }
        self.stretch = if (speed - 1.0).abs() < 1e-6 {
            None
        } else {
            let mut stretch = self.stretch.take().unwrap_or_else(|| Stretch::new(self.shared.sample_rate));
            // Prime the stretcher so its first output is the seek position.
            let preroll = stretch.preroll_frames(speed);
            self.read_source(preroll);
            stretch.start(&self.source, speed);
            Some(stretch)
        };
    }

    /// Reads `frames` song frames into `self.source`, interleaved.
    fn read_source(&mut self, frames: usize) {
        self.source.clear();
        self.source.resize(frames * CHANNELS, 0.0);
        let silent = (-self.position).clamp(0, frames as i64) as usize;
        let mut any_active = silent > 0;
        for track in &mut self.tracks {
            let offset = if track.drums { 2 } else { 0 };
            for frame in silent..frames {
                let Some((l, r)) = track.next_frame() else { break };
                any_active = true;
                let i = frame * CHANNELS + offset;
                self.source[i] += l;
                self.source[i + 1] += r;
            }
        }
        self.position += frames as i64;
        self.shared.finished.store(!any_active, Relaxed);
    }
}

/// Pitch preserving time stretch of the 4 mixer channels.
struct Stretch {
    inner: AudioStretch<f32>,
    speed: f64,
    /// Fractional output frames carried between chunks.
    carry: f64,
    input: Vec<Vec<f32>>,
    output: Vec<Vec<f32>>,
    interleaved: Vec<f32>,
}

impl Stretch {
    fn new(sample_rate: u32) -> Self {
        let mut inner = AudioStretch::new();
        // Phones get the lighter preset; it still sounds natural for music.
        if cfg!(any(target_os = "android", target_os = "ios")) {
            inner.preset_cheaper(CHANNELS, sample_rate as f32, false);
        } else {
            inner.preset_default(CHANNELS, sample_rate as f32, false);
        }
        Self {
            inner,
            speed: 1.0,
            carry: 0.0,
            input: vec![Vec::new(); CHANNELS],
            output: vec![Vec::new(); CHANNELS],
            interleaved: Vec::new(),
        }
    }

    fn preroll_frames(&self, speed: f64) -> usize {
        self.inner.output_seek_length(speed as f32)
    }

    /// Restarts at the first frame of `preroll` (from [`Self::preroll_frames`]).
    fn start(&mut self, preroll: &[f32], speed: f64) {
        self.speed = speed;
        self.carry = 0.0;
        let frames = self.deinterleave(preroll);
        self.inner.output_seek(&self.input, frames);
    }

    /// Stretches interleaved song frames; returns interleaved output frames.
    fn process(&mut self, source: &[f32]) -> &[f32] {
        let in_frames = self.deinterleave(source);
        let exact = in_frames as f64 / self.speed + self.carry;
        let out_frames = exact.floor() as usize;
        self.carry = exact - out_frames as f64;
        for channel in &mut self.output {
            channel.resize(out_frames, 0.0);
        }
        self.inner.process(&self.input, in_frames, &mut self.output, out_frames);
        self.interleaved.resize(out_frames * CHANNELS, 0.0);
        for (i, frame) in self.interleaved.chunks_exact_mut(CHANNELS).enumerate() {
            for (c, sample) in frame.iter_mut().enumerate() {
                *sample = self.output[c][i];
            }
        }
        &self.interleaved
    }

    fn deinterleave(&mut self, source: &[f32]) -> usize {
        let frames = source.len() / CHANNELS;
        for (c, channel) in self.input.iter_mut().enumerate() {
            channel.clear();
            channel.extend(source.iter().skip(c).step_by(CHANNELS));
        }
        frames
    }
}

// ── Track: decode + linear resampling to the output rate ─────────────────────

struct Track {
    path: PathBuf,
    drums: bool,
    reader: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track_id: u32,
    /// Input frames per output frame.
    ratio: f64,
    phase: f64,
    queue: VecDeque<(f32, f32)>,
    skip: u64,
    ended: bool,
    samples: Option<SampleBuffer<f32>>,
}

impl Track {
    fn open(path: PathBuf, drums: bool, out_rate: u32) -> Result<Self> {
        let (reader, decoder, track_id, rate) = Self::open_parts(&path)?;
        Ok(Self {
            path,
            drums,
            reader,
            decoder,
            track_id,
            ratio: rate as f64 / out_rate as f64,
            phase: 0.0,
            queue: VecDeque::with_capacity(8192),
            skip: 0,
            ended: false,
            samples: None,
        })
    }

    fn open_parts(path: &PathBuf) -> Result<(Box<dyn FormatReader>, Box<dyn Decoder>, u32, u32)> {
        let file = File::open(path)?;
        let stream = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        let probed = symphonia::default::get_probe()
            .format(
                &hint,
                stream,
                &FormatOptions { enable_gapless: true, ..Default::default() },
                &MetadataOptions::default(),
            )
            .context("unsupported audio format")?;
        let reader = probed.format;
        let (params, id) = reader
            .tracks()
            .iter()
            .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
            .map(|t| (t.codec_params.clone(), t.id))
            .ok_or_else(|| anyhow!("no audio stream"))?;
        let rate = params.sample_rate.unwrap_or(44_100);
        let decoder = symphonia::default::get_codecs().make(&params, &DecoderOptions::default())?;
        Ok((reader, decoder, id, rate))
    }

    fn seek(&mut self, seconds: f64) {
        self.queue.clear();
        self.phase = 0.0;
        self.skip = 0;
        self.ended = false;
        let to = SeekTo::Time { time: Time::from(seconds), track_id: Some(self.track_id) };
        match self.reader.seek(SeekMode::Accurate, to) {
            Ok(seeked) => {
                self.decoder.reset();
                self.skip = seeked.required_ts.saturating_sub(seeked.actual_ts);
            }
            Err(_) if seconds <= 0.0 => {
                // Some streams can not seek to 0: reopen them instead.
                if let Ok((reader, decoder, id, _)) = Self::open_parts(&self.path) {
                    (self.reader, self.decoder, self.track_id) = (reader, decoder, id);
                }
            }
            Err(_) => self.ended = true,
        }
    }

    /// Next output-rate frame, `None` when the track has ended.
    fn next_frame(&mut self) -> Option<(f32, f32)> {
        while self.queue.len() < 2 && !self.ended {
            self.decode_packet();
        }
        let a = *self.queue.front()?;
        let b = self.queue.get(1).copied().unwrap_or((0.0, 0.0));
        let t = self.phase as f32;
        let frame = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
        self.phase += self.ratio;
        while self.phase >= 1.0 {
            self.phase -= 1.0;
            if self.queue.pop_front().is_none() {
                break;
            }
            while self.queue.len() < 2 && !self.ended {
                self.decode_packet();
            }
        }
        Some(frame)
    }

    fn decode_packet(&mut self) {
        let packet = loop {
            match self.reader.next_packet() {
                Ok(p) if p.track_id() == self.track_id => break p,
                Ok(_) => continue,
                Err(_) => {
                    self.ended = true;
                    return;
                }
            }
        };
        let decoded = match self.decoder.decode(&packet) {
            Ok(d) => d,
            Err(symphonia::core::errors::Error::DecodeError(_)) => return,
            Err(_) => {
                self.ended = true;
                return;
            }
        };
        let spec = *decoded.spec();
        let channels = spec.channels.count().max(1);
        let needed = decoded.capacity() as u64;
        if self.samples.as_ref().is_none_or(|b| b.capacity() < decoded.capacity() * channels) {
            self.samples = Some(SampleBuffer::new(needed, spec));
        }
        let buffer = self.samples.as_mut().expect("buffer");
        buffer.copy_interleaved_ref(decoded);
        for frame in buffer.samples().chunks_exact(channels) {
            if self.skip > 0 {
                self.skip -= 1;
                continue;
            }
            let l = frame[0];
            let r = if channels > 1 { frame[1] } else { l };
            self.queue.push_back((l, r));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_wav(path: &std::path::Path, rate: u32, seconds: f32) {
        let frames = (rate as f32 * seconds) as u32;
        let mut data = Vec::new();
        for i in 0..frames {
            let v = ((i as f32 / rate as f32 * 440.0 * std::f32::consts::TAU).sin() * 8000.0) as i16;
            data.extend_from_slice(&v.to_le_bytes());
        }
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&rate.to_le_bytes());
        wav.extend_from_slice(&(rate * 2).to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&(data.len() as u32).to_le_bytes());
        wav.extend_from_slice(&data);
        std::fs::write(path, wav).unwrap();
    }

    #[test]
    fn stretch_keeps_pitch_and_scales_length() {
        let rate = 44_100;
        let sine = |i: usize| (i as f32 / rate as f32 * 440.0 * std::f32::consts::TAU).sin() * 0.5;
        let frames = rate * 2;
        let source: Vec<f32> = (0..frames).flat_map(|i| [sine(i); CHANNELS]).collect();

        let mut stretch = Stretch::new(rate as u32);
        let preroll = stretch.preroll_frames(0.5);
        stretch.start(&source[..preroll * CHANNELS], 0.5);
        let mut output = Vec::new();
        for chunk in source[preroll * CHANNELS..].chunks(CHUNK_FRAMES * CHANNELS) {
            output.extend_from_slice(stretch.process(chunk));
        }
        let out_frames = output.len() / CHANNELS;
        let expected = (frames - preroll) * 2;
        assert!(out_frames.abs_diff(expected) <= 1, "{out_frames} vs {expected}");

        // Same pitch: about 440 rising zero crossings per second of output.
        let left: Vec<f32> = output.iter().step_by(CHANNELS).copied().collect();
        let steady = &left[rate / 2..rate * 3 / 2];
        let crossings = steady.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        assert!((430..=450).contains(&crossings), "{crossings}");
    }

    #[test]
    fn track_resamples_and_seeks() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.wav");
        write_wav(&path, 22_050, 1.0);
        let mut track = Track::open(path, false, 44_100).unwrap();
        let mut count = 0;
        while track.next_frame().is_some() {
            count += 1;
        }
        assert!((count as i64 - 44_100).abs() < 10, "{count}");

        track.seek(0.5);
        let mut rest = 0;
        while track.next_frame().is_some() {
            rest += 1;
        }
        assert!((rest as i64 - 22_050).abs() < 300, "{rest}");
    }
}
