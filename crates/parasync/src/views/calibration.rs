//! Latency calibration, played along with a metronome.
//!
//! - Hits: the player hits a pad (or taps) on every click; the median delay
//!   becomes the hit offset used for scoring.
//! - Video: a flash pulses on every click; the player moves the video offset
//!   until the flash and the click happen together.
//!
//! Before the first song it is offered once, with a way to skip it; closing
//! it then starts the song.

use crate::assets::Icon;
use crate::i18n::{error, t, t_with};
use crate::midi::{MidiHit, MidiHub};
use crate::state::AppState;
use crate::theme::{self, c};
use crate::ui::{button, card, setting_row, stepper};
use gpui::{
    actions, div, prelude::*, px, App, Context, Entity, EventEmitter, FocusHandle, Focusable, KeyBinding, MouseButton,
    SharedString, Subscription, Task, Window,
};
use parasync_core::audio::AudioPlayer;
use parasync_core::calibration::{self, HitOffsets, BEAT_SECONDS, FIRST_BEAT, MIN_HITS, TRACK_SECONDS};
use parasync_core::settings::OFFSET_STEP;
use std::time::Instant;

actions!(calibration, [Tap, Close]);

const CONTEXT: &str = "Calibration";

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("space", Tap, Some(CONTEXT)), KeyBinding::new("escape", Close, Some(CONTEXT))]);
}

pub enum CalibrationEvent {
    Closed,
}

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Hits,
    Video,
}

pub struct CalibrationView {
    state: Entity<AppState>,
    /// Opened before the first song: closing it starts the song.
    before_song: bool,
    audio: Option<AudioPlayer>,
    error: Option<SharedString>,
    step: Step,
    hits: HitOffsets,
    /// Offset of the last hit, in seconds.
    last_offset: Option<f64>,
    focus: FocusHandle,
    _load: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<CalibrationEvent> for CalibrationView {}

impl Focusable for CalibrationView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl CalibrationView {
    pub fn new(state: Entity<AppState>, before_song: bool, cx: &mut Context<Self>) -> Self {
        let path = state.read(cx).paths.cache.join("click.wav");
        let load = cx.spawn(async move |this, cx| {
            let audio = cx
                .background_executor()
                .spawn(async move {
                    if !path.is_file() {
                        calibration::write_click_track(&path)?;
                    }
                    AudioPlayer::open(&[path], &[])
                })
                .await;
            this.update(cx, |this, cx| {
                match audio {
                    Ok(audio) => {
                        audio.play();
                        this.audio = Some(audio);
                    }
                    Err(err) => this.error = Some(error("calibration.audio_failed", &err)),
                }
                cx.notify();
            })
            .ok();
        });
        let hub = MidiHub::global(cx);
        Self {
            state,
            before_song,
            audio: None,
            error: None,
            step: Step::Hits,
            hits: HitOffsets::default(),
            last_offset: None,
            focus: cx.focus_handle(),
            _load: load,
            _subscriptions: vec![
                cx.subscribe(&hub, |this, _, hit: &MidiHit, cx| this.hit(hit.at, cx)),
                cx.observe(&hub, |_, _, cx| cx.notify()),
            ],
        }
    }

    fn hit(&mut self, at: Instant, cx: &mut Context<Self>) {
        let Some(audio) = &self.audio else { return };
        if self.step != Step::Hits {
            return;
        }
        if let Some(offset) = self.hits.add(audio.position_at(at)) {
            self.last_offset = Some(offset);
            cx.notify();
        }
    }

    fn tap(&mut self, _: &Tap, _: &mut Window, cx: &mut Context<Self>) {
        self.hit(Instant::now(), cx);
    }

    fn close(&mut self, _: &Close, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(audio) = &self.audio {
            audio.pause();
        }
        cx.emit(CalibrationEvent::Closed);
    }

    fn reset_hits(&mut self, cx: &mut Context<Self>) {
        self.hits = HitOffsets::default();
        self.last_offset = None;
        cx.notify();
    }

    fn save_hits(&mut self, cx: &mut Context<Self>) {
        let Some(ms) = self.hits.result_ms() else { return };
        self.state.update(cx, |s, cx| {
            s.update_settings(cx, |s| s.input_offset_ms = ms);
            s.show_message(t_with("calibration.saved", &[("ms", &format!("{ms:+}"))]), cx);
        });
        self.reset_hits(cx);
    }

    /// How bright the flash is: 1 on a click, fading out right after.
    fn flash(&self, cx: &App) -> f32 {
        let Some(audio) = &self.audio else { return 0. };
        let video_offset = self.state.read(cx).settings.video_offset_ms as f64 / 1000.;
        let since_beat = (audio.position() - video_offset - FIRST_BEAT).rem_euclid(BEAT_SECONDS);
        (1. - since_beat / 0.18).max(0.) as f32
    }

    fn render_pad(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let flash = self.flash(cx);
        let size = px(180. + 24. * flash);
        div().h(px(220.)).flex().items_center().justify_center().child(
            div()
                .id("calibration-pad")
                .size(size)
                .rounded_full()
                .cursor_pointer()
                .border_2()
                .border_color(theme::alpha(theme::ACCENT, 0.4 + 0.6 * flash))
                .bg(theme::alpha(theme::ACCENT, 0.08 + 0.6 * flash))
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| this.hit(Instant::now(), cx))),
        )
    }

    fn render_hits(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = &self.state.read(cx).settings;
        let current = settings.input_offset_ms;
        let kit = !MidiHub::global(cx).read(cx).devices().is_empty();
        let result = self.hits.result_ms();
        let status = match result {
            Some(ms) => t_with("calibration.measured", &[("ms", &format!("{ms:+}"))]),
            None => t_with("calibration.progress", &[("count", &self.hits.len()), ("total", &MIN_HITS)]),
        };
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap_3()
            .child(hint(if kit { t("calibration.hits_kit") } else { t("calibration.hits_tap") }))
            .child(self.render_pad(cx))
            .child(div().text_size(px(18.)).font_weight(gpui::FontWeight::BOLD).child(status))
            .child(div().text_size(px(13.)).text_color(c(theme::TEXT_MUTED)).child(match self.last_offset {
                Some(offset) => t_with(
                    "calibration.last_and_current",
                    &[("last", &format!("{:+.0}", offset * 1000.)), ("current", &format!("{current:+}"))],
                ),
                None => t_with("calibration.current", &[("current", &format!("{current:+}"))]),
            }))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        button("calibration-reset")
                            .label(t("common.reset"))
                            .icon(Icon::Restart)
                            .compact()
                            .disabled(self.hits.is_empty())
                            .on_click(cx.listener(|this, _, _, cx| this.reset_hits(cx))),
                    )
                    .child(
                        button("calibration-save")
                            .label(t("calibration.save"))
                            .icon(Icon::Check)
                            .primary()
                            .compact()
                            .disabled(result.is_none())
                            .on_click(cx.listener(|this, _, _, cx| this.save_hits(cx))),
                    ),
            )
    }

    fn render_video(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let offset = self.state.read(cx).settings.video_offset_ms;
        let pad = self.render_pad(cx);
        let nudge = |delta: i32| {
            cx.listener(move |this: &mut Self, _, _, cx: &mut Context<Self>| {
                this.state.update(cx, |s, cx| s.update_settings(cx, |s| s.nudge_video_offset(delta)));
            })
        };
        let (decrease, increase) = (nudge(-OFFSET_STEP), nudge(OFFSET_STEP));
        div().flex().flex_col().items_center().gap_3().child(hint(t("calibration.video_hint"))).child(pad).child(
            card().child(setting_row(t("settings.video_offset")).child(stepper(
                "calibration-video",
                format!("{offset:+} ms"),
                decrease,
                increase,
            ))),
        )
    }

    fn render_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = |id: &'static str, label: SharedString, step: Step, cx: &mut Context<Self>| {
            let selected = self.step == step;
            div()
                .id(id)
                .flex_1()
                .flex()
                .justify_center()
                .py(px(8.))
                .rounded(px(8.))
                .cursor_pointer()
                .text_size(px(13.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .when(selected, |d| d.bg(c(theme::SURFACE_HOVER)).text_color(c(theme::TEXT)))
                .when(!selected, |d| d.text_color(c(theme::TEXT_MUTED)))
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.step = step;
                    cx.notify();
                }))
        };
        div()
            .flex()
            .w_full()
            .p(px(4.))
            .gap_1()
            .rounded(theme::RADIUS_SM)
            .bg(c(theme::SURFACE))
            .child(tab("calibration-hits", t("calibration.step_hits"), Step::Hits, cx))
            .child(tab("calibration-video", t("calibration.step_video"), Step::Video, cx))
    }
}

fn hint(text: SharedString) -> impl IntoElement {
    div().max_w(px(420.)).text_center().text_size(px(14.)).text_color(c(theme::TEXT_MUTED)).child(text)
}

impl Render for CalibrationView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let insets = window.insets().safe_area;
        if let Some(audio) = &self.audio {
            // Loop the click track.
            if audio.is_finished() || audio.position() > TRACK_SECONDS - 0.5 {
                audio.seek(0.);
                audio.play();
                self.hits.restart_clicks();
            }
            window.request_animation_frame();
        }

        let body = match (&self.error, self.audio.is_some(), self.step) {
            (Some(err), ..) => div().text_color(c(theme::DANGER)).child(err.clone()).into_any_element(),
            (None, false, _) => div().text_color(c(theme::TEXT_MUTED)).child(t("common.loading")).into_any_element(),
            (None, true, Step::Hits) => self.render_hits(cx).into_any_element(),
            (None, true, Step::Video) => self.render_video(cx).into_any_element(),
        };

        div()
            .id("calibration")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::tap))
            .on_action(cx.listener(Self::close))
            .absolute()
            .inset_0()
            .bg(c(theme::BG))
            .text_color(c(theme::TEXT))
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_3()
                    .pt(insets.top + px(8.))
                    .child(
                        button("calibration-close")
                            .icon(Icon::Close)
                            .ghost()
                            .on_click(cx.listener(|this, _, w, cx| this.close(&Close, w, cx))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(18.))
                            .font_weight(gpui::FontWeight::BOLD)
                            .child(t("calibration.title")),
                    )
                    .when(self.before_song, |d| {
                        d.child(
                            button("calibration-skip")
                                .label(t("calibration.skip"))
                                .ghost()
                                .compact()
                                .on_click(cx.listener(|this, _, w, cx| this.close(&Close, w, cx))),
                        )
                    }),
            )
            .child(
                div().flex().justify_center().px_4().pt_4().pb(insets.bottom + px(24.)).child(
                    div()
                        .w_full()
                        .max_w(px(520.))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_4()
                        .when(self.before_song, |d| d.child(hint(t("calibration.first_song"))))
                        .child(self.render_tabs(cx))
                        .child(body)
                        .when(self.before_song, |d| {
                            d.child(
                                button("calibration-start")
                                    .label(t("calibration.start_song"))
                                    .icon(Icon::Play)
                                    .primary()
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        // Keep a measurement that was not saved yet.
                                        this.save_hits(cx);
                                        this.close(&Close, w, cx);
                                    })),
                            )
                        }),
                ),
            )
    }
}
