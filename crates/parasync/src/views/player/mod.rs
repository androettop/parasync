//! Full screen player.
//!
//! - `session`: the chart, its audio and the score of the current run.
//! - `highway`: the note highway.
//! - `hud`: score, judgements and the results card.
//! - `panel`: practice settings that change without leaving the song.
//! - `debug`: frame rate and timings, when enabled in the settings.

mod debug;
mod highway;
mod hud;
mod panel;
mod session;

use crate::assets::Icon;
use crate::i18n::{error, t};
use crate::midi::{MidiHit, MidiHub};
use crate::state::AppState;
use crate::theme::{self, c};
use crate::ui::{self, button, chip, icon, Variant};
use crate::views::midi_map::MidiMapEditor;
use debug::FrameStats;
use gpui::{
    actions, canvas, div, img, prelude::*, px, AnyElement, App, Bounds, Context, Entity, EventEmitter, FocusHandle,
    Focusable, KeyBinding, MouseButton, MouseDownEvent, ObjectFit, Pixels, Subscription, Task, Window,
};
use highway::{highway, HighwayFrame};
use parasync_core::audio::{MAX_SPEED, MIN_SPEED};
use parasync_core::library::LocalSong;
use parasync_core::scoring::{Grade, Stats};
use parasync_core::settings::Settings;
use session::{Loaded, Session};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

actions!(player, [TogglePlay, Restart, ToggleDrums, TogglePanel, SlowDown, SpeedUp, Close]);

const CONTEXT: &str = "Player";
/// Step of the playback speed controls.
const SPEED_STEP: f64 = 0.05;

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("space", TogglePlay, Some(CONTEXT)),
        KeyBinding::new("r", Restart, Some(CONTEXT)),
        KeyBinding::new("d", ToggleDrums, Some(CONTEXT)),
        KeyBinding::new("s", TogglePanel, Some(CONTEXT)),
        KeyBinding::new("[", SlowDown, Some(CONTEXT)),
        KeyBinding::new("]", SpeedUp, Some(CONTEXT)),
        KeyBinding::new("escape", Close, Some(CONTEXT)),
    ]);
}

pub enum PlayerEvent {
    Closed,
}

/// Outcome of a run that reached the end of the song.
struct Finish {
    /// Score of the run, when a MIDI kit was played.
    stats: Option<Stats>,
    /// The run was saved to the records.
    saved: bool,
    new_best: bool,
}

pub struct PlayerView {
    state: Entity<AppState>,
    song: Arc<LocalSong>,
    session: Option<Session>,
    error: Option<String>,
    drums_muted: bool,
    finish: Option<Finish>,
    /// Last judged pad hit, shown for a moment.
    last_grade: Option<(Grade, Instant)>,
    panel_open: bool,
    /// MIDI map of the practice panel, created on first use.
    midi_map: Option<Entity<MidiMapEditor>>,
    focus: FocusHandle,
    progress_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    stats: FrameStats,
    _load: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PlayerEvent> for PlayerView {}

impl Focusable for PlayerView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl PlayerView {
    pub fn new(state: Entity<AppState>, song: Arc<LocalSong>, difficulty: usize, cx: &mut Context<Self>) -> Self {
        let hub = MidiHub::global(cx);
        let mut view = Self {
            drums_muted: state.read(cx).settings.mute_drums,
            state,
            song,
            session: None,
            error: None,
            finish: None,
            last_grade: None,
            panel_open: false,
            midi_map: None,
            focus: cx.focus_handle(),
            progress_bounds: Rc::new(Cell::new(None)),
            stats: FrameStats::default(),
            _load: None,
            _subscriptions: vec![cx.subscribe(&hub, |this, _, hit: &MidiHit, cx| this.on_midi_hit(*hit, cx))],
        };
        view.load(difficulty, cx);
        crate::platform::keep_screen_on(true);
        view
    }

    fn settings<'a>(&self, cx: &'a App) -> &'a Settings {
        &self.state.read(cx).settings
    }

    /// Loads a difficulty. The first one starts the song; later ones replace
    /// the chart at the current position.
    fn load(&mut self, difficulty: usize, cx: &mut Context<Self>) {
        let song = self.song.clone();
        let lane_order = self.settings(cx).lane_order.clone();
        self._load = Some(cx.spawn(async move |this, cx| {
            let loaded =
                cx.background_executor().spawn(async move { Loaded::load(&song, difficulty, &lane_order) }).await;
            this.update(cx, |this, cx| {
                let first = this.session.is_none();
                let result = loaded.and_then(|loaded| match &mut this.session {
                    Some(session) => session.switch(loaded),
                    None => {
                        this.session = Some(Session::new(this.song.clone(), loaded)?);
                        Ok(())
                    }
                });
                match result {
                    Ok(()) if first => this.start(cx),
                    Ok(()) => {}
                    Err(err) if first => this.error = Some(format!("{err:#}")),
                    Err(err) => this.state.update(cx, |s, cx| s.show_error(error("player.chart_failed", &err), cx)),
                }
                this.apply_drum_volume();
                this.sync_panel(cx);
                cx.notify();
            })
            .ok();
        }));
    }

    /// Plays the song from the start.
    fn start(&mut self, cx: &mut Context<Self>) {
        let lead_in = self.settings(cx).lead_in_seconds.clamp(0., 10.) as f64;
        let kit_connected = !MidiHub::global(cx).read(cx).devices().is_empty();
        let Some(session) = &mut self.session else {
            return;
        };
        session.start(lead_in, kit_connected);
        self.finish = None;
        self.last_grade = None;
        self.panel_open = false;
        cx.notify();
    }

    /// Chart time to draw at `instant`: the audio clock minus the delay of
    /// the screen.
    fn video_time_at(&self, instant: Instant, cx: &App) -> f64 {
        self.time_at(instant) - self.settings(cx).video_offset_ms as f64 / 1000.
    }

    /// Chart time a hit received at `instant` was played at: the audio clock
    /// minus the delay of the kit and the speakers.
    fn hit_time_at(&self, instant: Instant, cx: &App) -> f64 {
        self.time_at(instant) - self.settings(cx).input_offset_ms as f64 / 1000.
    }

    fn time_at(&self, instant: Instant) -> f64 {
        self.session.as_ref().map_or(0., |s| s.time_at(instant))
    }

    fn is_playing(&self) -> bool {
        self.session.as_ref().is_some_and(|s| s.audio.is_playing())
    }

    fn pause(&self) {
        if let Some(session) = &self.session {
            session.audio.pause();
        }
    }

    fn apply_drum_volume(&self) {
        if let Some(session) = &self.session {
            session.audio.set_drum_volume(if self.drums_muted { 0. } else { 1. });
        }
    }

    fn on_midi_hit(&mut self, hit: MidiHit, cx: &mut Context<Self>) {
        // While paused, pads are free for "Learn" in the practice panel.
        if !self.is_playing() {
            return;
        }
        let Some(class) = self.settings(cx).midi_map.class_for(hit.note).map(str::to_owned) else {
            return;
        };
        let (time, shown) = (self.hit_time_at(hit.at, cx), self.video_time_at(hit.at, cx));
        let Some(session) = &mut self.session else {
            return;
        };
        session.light_pad(&class, shown);
        if let Some(judgement) = session.hit(&class, time) {
            self.last_grade = Some((judgement.grade, Instant::now()));
        }
    }

    /// Called on every frame while playing.
    fn advance(&mut self, time: f64, cx: &mut Context<Self>) {
        let Some(session) = &mut self.session else {
            return;
        };
        session.advance(time);
        if !session.audio.is_finished() && time < session.chart.duration + 1.5 {
            return;
        }
        session.audio.pause();
        let record = session.record();
        let new_best = record.is_some_and(|record| {
            let (song, difficulty) = (session.song.key.clone(), session.difficulty_name().to_owned());
            self.state.update(cx, |s, cx| s.submit_record(&song, &difficulty, record, cx))
        });
        let stats = session.judge().map(|judge| judge.stats().clone());
        self.finish = Some(Finish { stats, saved: record.is_some(), new_best });
    }

    fn toggle_play(&mut self, _: &TogglePlay, _: &mut Window, cx: &mut Context<Self>) {
        if self.finish.is_some() {
            return self.start(cx);
        }
        let Some(session) = &self.session else { return };
        if session.audio.is_playing() {
            session.audio.pause();
        } else {
            self.panel_open = false;
            session.audio.play();
        }
        cx.notify();
    }

    fn restart(&mut self, _: &Restart, _: &mut Window, cx: &mut Context<Self>) {
        self.start(cx);
    }

    fn toggle_drums(&mut self, _: &ToggleDrums, _: &mut Window, cx: &mut Context<Self>) {
        self.drums_muted = !self.drums_muted;
        self.apply_drum_volume();
        cx.notify();
    }

    fn toggle_panel(&mut self, _: &TogglePanel, _: &mut Window, cx: &mut Context<Self>) {
        self.set_panel_open(!self.panel_open, cx);
    }

    fn set_panel_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.panel_open = open && self.session.is_some();
        if self.panel_open {
            self.pause();
            self.last_grade = None;
            if self.midi_map.is_none() {
                let state = self.state.clone();
                self.midi_map = Some(cx.new(|cx| MidiMapEditor::new(state, Some(Vec::new()), cx)));
                self.sync_panel(cx);
            }
        }
        cx.notify();
    }

    fn change_speed(&mut self, delta: f64, cx: &mut Context<Self>) {
        let Some(session) = &mut self.session else {
            return;
        };
        let speed = ((session.audio.speed() + delta) / SPEED_STEP).round() * SPEED_STEP;
        session.set_speed(speed.clamp(MIN_SPEED, MAX_SPEED));
        cx.notify();
    }

    fn slow_down(&mut self, _: &SlowDown, _: &mut Window, cx: &mut Context<Self>) {
        self.change_speed(-SPEED_STEP, cx);
    }

    fn speed_up(&mut self, _: &SpeedUp, _: &mut Window, cx: &mut Context<Self>) {
        self.change_speed(SPEED_STEP, cx);
    }

    fn close(&mut self, _: &Close, _: &mut Window, cx: &mut Context<Self>) {
        if self.panel_open {
            return self.set_panel_open(false, cx);
        }
        self.pause();
        cx.emit(PlayerEvent::Closed);
    }

    fn seek_to_mouse(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let (Some(bounds), Some(session)) = (self.progress_bounds.get(), &mut self.session) else {
            return;
        };
        let fraction = f32::from(event.position.x - bounds.origin.x) / f32::from(bounds.size.width).max(1.);
        session.seek(fraction.clamp(0., 1.) as f64 * session.chart.duration);
        self.finish = None;
        cx.notify();
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let difficulty = self.session.as_ref().map(|s| s.difficulty_name().to_owned());
        div()
            .flex()
            .items_center()
            .gap_3()
            .child(
                button("player-close")
                    .icon(Icon::Close)
                    .ghost()
                    .on_click(cx.listener(|this, _, w, cx| this.close(&Close, w, cx))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(gpui::FontWeight::BOLD)
                            .truncate()
                            .child(self.song.title.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .children(difficulty.map(|d| chip(d.clone(), theme::difficulty_color(&d))))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(c(theme::TEXT_MUTED))
                                    .truncate()
                                    .child(self.song.artist.clone()),
                            ),
                    ),
            )
            .child(
                button("player-panel")
                    .icon(Icon::Settings)
                    .ghost()
                    .disabled(self.session.is_none())
                    .on_click(cx.listener(|this, _, w, cx| this.toggle_panel(&TogglePanel, w, cx))),
            )
    }

    fn render_progress(&self, time: f64, cx: &mut Context<Self>) -> impl IntoElement {
        let duration = self.session.as_ref().map_or(0., |s| s.chart.duration);
        let fraction = if duration > 0. { (time / duration).clamp(0., 1.) as f32 } else { 0. };
        let bounds_cell = self.progress_bounds.clone();
        let label = |text: String| div().w(px(40.)).text_size(px(12.)).text_color(c(theme::TEXT_MUTED)).child(text);
        div()
            .flex()
            .items_center()
            .gap_3()
            .w_full()
            .child(label(ui::format_time(time.min(duration))))
            .child(
                div()
                    .id("progress")
                    .flex_1()
                    .h(px(24.))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, e: &MouseDownEvent, _, cx| this.seek_to_mouse(e, cx)),
                    )
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .h(px(6.))
                            .rounded_full()
                            .bg(theme::alpha(0xffffff, 0.12))
                            .child(
                                div().h_full().w(gpui::relative(fraction)).rounded_full().bg(theme::accent_gradient()),
                            )
                            .child(
                                canvas(move |b, _, _| bounds_cell.set(Some(b)), |_, _, _, _| {}).absolute().size_full(),
                            ),
                    ),
            )
            .child(label(ui::format_time(duration)).text_right())
    }

    fn render_controls(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let ready = self.session.is_some();
        let has_drums = self.session.as_ref().is_some_and(|s| s.audio.has_drums());
        div()
            .flex()
            .items_center()
            .justify_center()
            .gap_4()
            .child(
                button("player-restart")
                    .icon(Icon::Restart)
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, w, cx| this.restart(&Restart, w, cx))),
            )
            .child(
                div()
                    .id("player-play")
                    .size(px(64.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(theme::accent_gradient())
                    .when(ready, |d| d.cursor_pointer().hover(|s| s.opacity(0.9)).active(|s| s.opacity(0.75)))
                    .when(!ready, |d| d.opacity(0.4))
                    .shadow(vec![gpui::BoxShadow {
                        color: theme::hex_hsla(theme::ACCENT, 0.45),
                        offset: gpui::point(px(0.), px(4.)),
                        blur_radius: px(20.),
                        spread_radius: px(0.),
                        inset: false,
                    }])
                    .on_click(cx.listener(|this, _, w, cx| this.toggle_play(&TogglePlay, w, cx)))
                    .child(icon(if self.is_playing() { Icon::Pause } else { Icon::Play }, px(28.), c(0xffffff))),
            )
            .child(
                button("player-drums")
                    .icon(if self.drums_muted { Icon::DrumOff } else { Icon::Drum })
                    .variant(if self.drums_muted { Variant::Danger } else { Variant::Secondary })
                    .disabled(!ready || !has_drums)
                    .on_click(cx.listener(|this, _, w, cx| this.toggle_drums(&ToggleDrums, w, cx))),
            )
    }

    fn render_stage(&self, time: f64, max_width: f32, cx: &App) -> AnyElement {
        let centered = || div().size_full().flex().items_center().justify_center();
        if let Some(err) = &self.error {
            return centered()
                .child(ui::empty_state(Icon::Alert, t("player.play_failed"), err.clone()))
                .into_any_element();
        }
        let Some(session) = &self.session else {
            return centered().text_color(c(theme::TEXT_MUTED)).child(t("player.loading")).into_any_element();
        };
        let settings = self.settings(cx);
        div()
            .relative()
            .size_full()
            .child(highway(HighwayFrame {
                chart: session.chart.clone(),
                time,
                speed: settings.note_speed,
                perspective: settings.perspective,
                beat_lines: settings.beat_lines,
                effects: settings.hit_effects,
                max_width,
                judge: session.judge().cloned(),
                pad_hits: session.pad_hits().to_vec(),
                stats: self.stats.highway.clone(),
            }))
            .children(self.render_judgement())
            .into_any_element()
    }
}

impl PlayerView {
    fn render_debug(&self, time: f64, window: &Window) -> impl IntoElement {
        let extra = self.session.as_ref().map(|session| {
            vec![
                format!("chart {time:.3} s  audio offset {:+.3} s", session.audio_offset),
                format!(
                    "output latency {:.0} ms  speed {:.2}x",
                    session.audio.output_latency().as_secs_f64() * 1000.,
                    session.audio.speed()
                ),
            ]
        });
        self.stats.overlay(window, extra.unwrap_or_default())
    }
}

impl Drop for PlayerView {
    fn drop(&mut self) {
        crate::platform::keep_screen_on(false);
    }
}

impl Render for PlayerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let landscape = viewport.width > viewport.height * 1.15;
        let insets = window.insets().safe_area;

        let now = Instant::now();
        self.stats.begin_frame(now);
        let time = self.video_time_at(now, cx);
        if self.is_playing() {
            self.advance(self.hit_time_at(now, cx), cx);
            window.request_animation_frame();
        }

        // Background: cover art under a dark veil.
        let background = div()
            .absolute()
            .inset_0()
            .bg(c(theme::BG))
            .when_some(self.song.cover.clone(), |d, cover| {
                d.child(img(cover).absolute().size_full().object_fit(ObjectFit::Cover).opacity(0.7))
            })
            // Darker at the bottom, where the controls and the score are.
            .child(div().absolute().size_full().bg(gpui::linear_gradient(
                180.,
                gpui::linear_color_stop(theme::alpha(theme::BG, 0.45), 0.),
                gpui::linear_color_stop(theme::alpha(theme::BG, 0.8), 1.),
            )));

        let max_width = if landscape { f32::from(viewport.height) * 0.95 } else { f32::INFINITY };
        let stage = self.render_stage(time, max_width, cx);
        let header = div().px_3().pt(insets.top + px(8.)).pb_2().child(self.render_header(cx));
        let progress = self.render_progress(time, cx);
        let controls = self.render_controls(cx);
        let hud = self.render_hud();

        let root = div()
            .id("player")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::toggle_play))
            .on_action(cx.listener(Self::restart))
            .on_action(cx.listener(Self::toggle_drums))
            .on_action(cx.listener(Self::toggle_panel))
            .on_action(cx.listener(Self::slow_down))
            .on_action(cx.listener(Self::speed_up))
            .on_action(cx.listener(Self::close))
            .absolute()
            .inset_0()
            .overflow_hidden()
            .text_color(c(theme::TEXT))
            .child(background);

        let root = if landscape {
            root.child(div().absolute().inset_0().px(insets.left.max(insets.right)).child(stage))
                .child(div().absolute().top_0().left_0().w(px(360.)).max_w_1_2().child(header))
                .child(div().absolute().top(insets.top + px(12.)).right(insets.right + px(16.)).child(hud))
                .child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .flex()
                        .items_end()
                        .justify_between()
                        .gap_4()
                        .px_4()
                        .pb(insets.bottom + px(12.))
                        .child(div().w(px(280.)).child(progress))
                        .child(controls),
                )
        } else {
            root.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .child(header)
                    .child(div().px_4().child(progress))
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .child(stage)
                            .child(div().absolute().top_2().right_4().child(hud)),
                    )
                    .child(div().pt_2().pb(insets.bottom + px(16.)).child(controls)),
            )
        };
        let debug = self.settings(cx).debug_overlay.then(|| {
            let top = insets.top + px(if landscape { 64. } else { 100. });
            div().absolute().top(top).left(insets.left + px(12.)).child(self.render_debug(time, window))
        });
        root.children(debug)
            .children(self.render_results(cx))
            .children(self.render_panel(window, cx))
            .child(self.stats.end_marker())
    }
}
