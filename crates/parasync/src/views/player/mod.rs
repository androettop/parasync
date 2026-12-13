//! Full screen player.

mod highway;

use crate::assets::Icon;
use crate::state::AppState;
use crate::theme::{self, c};
use crate::ui::{self, button, chip, icon, Variant};
use gpui::{
    actions, canvas, div, img, prelude::*, px, App, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable,
    KeyBinding, MouseButton, MouseDownEvent, ObjectFit, Pixels, Task, Window,
};
use highway::{highway, HighwayFrame};
use parasync_core::audio::AudioPlayer;
use parasync_core::chart::Chart;
use parasync_core::instruments;
use parasync_core::library::LocalSong;
use parasync_core::song::Rlrr;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

actions!(player, [TogglePlay, Restart, ToggleDrums, Close]);

const CONTEXT: &str = "Player";

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("space", TogglePlay, Some(CONTEXT)),
        KeyBinding::new("r", Restart, Some(CONTEXT)),
        KeyBinding::new("d", ToggleDrums, Some(CONTEXT)),
        KeyBinding::new("escape", Close, Some(CONTEXT)),
    ]);
}

pub enum PlayerEvent {
    Closed,
}

enum Status {
    Loading,
    Ready,
    Failed(String),
}

pub struct PlayerView {
    state: Entity<AppState>,
    song: Arc<LocalSong>,
    difficulty: usize,
    status: Status,
    rlrr: Option<Arc<Rlrr>>,
    chart: Option<Arc<Chart>>,
    audio: Option<AudioPlayer>,
    drums_muted: bool,
    finished: bool,
    show_lanes: bool,
    focus: FocusHandle,
    progress_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    _load: Option<Task<()>>,
}

impl EventEmitter<PlayerEvent> for PlayerView {}

impl Focusable for PlayerView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl PlayerView {
    pub fn new(state: Entity<AppState>, song: Arc<LocalSong>, difficulty: usize, cx: &mut Context<Self>) -> Self {
        let drums_muted = state.read(cx).settings.mute_drums;
        let mut view = Self {
            state,
            song,
            difficulty,
            status: Status::Loading,
            rlrr: None,
            chart: None,
            audio: None,
            drums_muted,
            finished: false,
            show_lanes: false,
            focus: cx.focus_handle(),
            progress_bounds: Rc::new(Cell::new(None)),
            _load: None,
        };
        view.load(cx);
        view
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let Some(difficulty) = self.song.difficulties.get(self.difficulty) else {
            self.status = Status::Failed("This song has no charts".into());
            return;
        };
        let path = difficulty.chart.clone();
        let lane_order = self.state.read(cx).settings.lane_order.clone();
        self._load = Some(cx.spawn(async move |this, cx| {
            let parsed = cx
                .background_executor()
                .spawn(async move {
                    let rlrr = Rlrr::load(&path)?;
                    let chart = Chart::build(&rlrr, &lane_order);
                    anyhow::Ok((Arc::new(rlrr), Arc::new(chart)))
                })
                .await;
            this.update(cx, |this, cx| {
                match parsed.and_then(|(rlrr, chart)| this.start_audio(&rlrr).map(|audio| (rlrr, chart, audio))) {
                    Ok((rlrr, chart, audio)) => {
                        audio.seek(-this.lead_in(cx));
                        audio.play();
                        this.rlrr = Some(rlrr);
                        this.chart = Some(chart);
                        this.audio = Some(audio);
                        this.status = Status::Ready;
                    }
                    Err(err) => this.status = Status::Failed(format!("{err:#}")),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn start_audio(&self, rlrr: &Rlrr) -> anyhow::Result<AudioPlayer> {
        let dir = &self.song.dir;
        let files = &rlrr.audio_file_data;
        let resolve = |names: &[String]| names.iter().map(|n| dir.join(n)).filter(|p| p.is_file()).collect::<Vec<_>>();
        let audio = AudioPlayer::open(&resolve(&files.song_tracks), &resolve(&files.drum_tracks))?;
        audio.set_drum_volume(if self.drums_muted { 0. } else { 1. });
        Ok(audio)
    }

    fn lead_in(&self, cx: &App) -> f64 {
        self.state.read(cx).settings.lead_in_seconds.clamp(0., 10.) as f64
    }

    /// Chart time, including the user's audio offset.
    fn chart_time(&self, cx: &App) -> f64 {
        let offset = self.state.read(cx).settings.audio_offset_ms as f64 / 1000.;
        self.audio.as_ref().map_or(0., |a| a.position()) - offset
    }

    fn toggle_play(&mut self, _: &TogglePlay, _: &mut Window, cx: &mut Context<Self>) {
        let lead_in = self.lead_in(cx);
        let Some(audio) = &self.audio else { return };
        if audio.is_playing() {
            audio.pause();
        } else {
            if self.finished {
                self.finished = false;
                audio.seek(-lead_in);
            }
            self.show_lanes = false;
            audio.play();
        }
        cx.notify();
    }

    fn restart(&mut self, _: &Restart, _: &mut Window, cx: &mut Context<Self>) {
        let lead_in = self.lead_in(cx);
        if let Some(audio) = &self.audio {
            self.finished = false;
            audio.seek(-lead_in);
            audio.play();
        }
        cx.notify();
    }

    fn toggle_drums(&mut self, _: &ToggleDrums, _: &mut Window, cx: &mut Context<Self>) {
        self.drums_muted = !self.drums_muted;
        if let Some(audio) = &self.audio {
            audio.set_drum_volume(if self.drums_muted { 0. } else { 1. });
        }
        cx.notify();
    }

    fn close(&mut self, _: &Close, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(audio) = &self.audio {
            audio.pause();
        }
        cx.emit(PlayerEvent::Closed);
    }

    fn seek_to_mouse(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let (Some(bounds), Some(chart), Some(audio)) = (self.progress_bounds.get(), &self.chart, &self.audio) else {
            return;
        };
        let fraction = f32::from(event.position.x - bounds.origin.x) / f32::from(bounds.size.width).max(1.);
        audio.seek(fraction.clamp(0., 1.) as f64 * chart.duration);
        self.finished = false;
        cx.notify();
    }

    fn move_lane(&mut self, lane: usize, right: bool, cx: &mut Context<Self>) {
        let (Some(chart), Some(rlrr)) = (&self.chart, &self.rlrr) else { return };
        let other = if right { lane + 1 } else { lane.wrapping_sub(1) };
        let (Some(a), Some(b)) = (chart.lanes.get(lane), chart.lanes.get(other)) else { return };
        let (a, b) = (a.class.clone(), b.class.clone());
        let rlrr = rlrr.clone();
        self.state.update(cx, |state, cx| {
            state.update_settings(cx, |s| s.lane_order = instruments::swap_lanes(&s.lane_order, &a, &b));
        });
        self.rebuild_chart(&rlrr, cx);
    }

    fn reset_lanes(&mut self, cx: &mut Context<Self>) {
        let Some(rlrr) = self.rlrr.clone() else { return };
        self.state.update(cx, |state, cx| state.update_settings(cx, |s| s.lane_order.clear()));
        self.rebuild_chart(&rlrr, cx);
    }

    fn rebuild_chart(&mut self, rlrr: &Rlrr, cx: &mut Context<Self>) {
        let order = self.state.read(cx).settings.lane_order.clone();
        self.chart = Some(Arc::new(Chart::build(rlrr, &order)));
        cx.notify();
    }

    fn render_lanes_sheet(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let lanes = self.chart.as_ref().map(|c| c.lanes.clone()).unwrap_or_default();
        let count = lanes.len();
        div()
            .id("lanes-sheet")
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w_full()
            .max_w(px(720.))
            .p_4()
            .gap_3()
            .flex()
            .flex_col()
            .rounded(theme::RADIUS)
            .bg(theme::alpha(theme::SURFACE, 0.97))
            .border_1()
            .border_color(c(theme::BORDER))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().text_size(px(16.)).font_weight(gpui::FontWeight::BOLD).child("Lane order"))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(c(theme::TEXT_MUTED))
                                    .child("Move instruments left or right. Saved for every song."),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .gap_2()
                            .child(button("lanes-reset").label("Reset").compact().ghost().on_click(cx.listener(
                                |this, _, _, cx| this.reset_lanes(cx),
                            )))
                            .child(button("lanes-done").label("Done").compact().primary().on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.show_lanes = false;
                                    cx.notify();
                                },
                            ))),
                    ),
            )
            .child(
                div().id("lanes-scroll").overflow_x_scroll().child(
                    div().flex().gap_2().children(lanes.iter().enumerate().map(|(i, lane)| {
                        let color = lane.style.color;
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_1()
                            .p_2()
                            .w(px(92.))
                            .flex_none()
                            .rounded(theme::RADIUS_SM)
                            .bg(theme::alpha(color, 0.12))
                            .border_1()
                            .border_color(theme::alpha(color, 0.5))
                            .child(div().size(px(14.)).rounded_full().bg(c(color)))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(c(theme::TEXT))
                                    .truncate()
                                    .child(instruments::display_name(&lane.class)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap_1()
                                    .child(
                                        button(("lane-left", i))
                                            .icon(Icon::ChevronLeft)
                                            .compact()
                                            .disabled(i == 0)
                                            .on_click(cx.listener(move |this, _, _, cx| this.move_lane(i, false, cx))),
                                    )
                                    .child(
                                        button(("lane-right", i))
                                            .icon(Icon::ChevronRight)
                                            .compact()
                                            .disabled(i + 1 >= count)
                                            .on_click(cx.listener(move |this, _, _, cx| this.move_lane(i, true, cx))),
                                    ),
                            )
                    })),
                ),
            )
    }
}

impl Render for PlayerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let landscape = viewport.width > viewport.height * 1.15;
        let insets = window.insets().safe_area;
        let settings = self.state.read(cx).settings.clone();

        let playing = self.audio.as_ref().is_some_and(|a| a.is_playing());
        let time = self.chart_time(cx);
        let duration = self.chart.as_ref().map_or(0., |c| c.duration);
        if playing {
            if self.audio.as_ref().is_some_and(|a| a.is_finished()) || time > duration + 1.5 {
                if let Some(audio) = &self.audio {
                    audio.pause();
                }
                self.finished = true;
            }
            window.request_animation_frame();
        }
        let has_drums = self.audio.as_ref().is_some_and(|a| a.has_drums());
        let difficulty = self.song.difficulties.get(self.difficulty).map(|d| d.name.clone()).unwrap_or_default();

        // Background: cover art under a dark veil.
        let background = div()
            .absolute()
            .inset_0()
            .bg(c(theme::BG))
            .when_some(self.song.cover.clone(), |d, cover| {
                d.child(img(cover).absolute().size_full().object_fit(ObjectFit::Cover).opacity(0.35))
            })
            .child(
                div().absolute().size_full().bg(gpui::linear_gradient(
                    180.,
                    gpui::linear_color_stop(theme::alpha(theme::BG, 0.82), 0.),
                    gpui::linear_color_stop(theme::alpha(theme::BG, 0.96), 0.7),
                )),
            );

        let stage = match &self.status {
            Status::Loading => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(c(theme::TEXT_MUTED))
                .child("Loading song\u{2026}")
                .into_any_element(),
            Status::Failed(err) => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(ui::empty_state(Icon::Alert, "Could not play this song", err.clone()))
                .into_any_element(),
            Status::Ready => {
                let chart = self.chart.clone().expect("ready");
                highway(HighwayFrame {
                    chart,
                    time,
                    speed: settings.note_speed,
                    perspective: settings.perspective,
                    beat_lines: settings.beat_lines,
                    effects: settings.hit_effects,
                    max_width: if landscape { f32::from(viewport.height) * 0.95 } else { f32::INFINITY },
                })
                .into_any_element()
            }
        };

        // Header: close, title, lanes.
        let header = div()
            .flex()
            .items_center()
            .gap_3()
            .px_3()
            .pt(insets.top + px(8.))
            .pb_2()
            .child(button("player-close").icon(Icon::Close).ghost().on_click(cx.listener(|this, _, w, cx| this.close(&Close, w, cx))))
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
                            .text_color(c(theme::TEXT))
                            .truncate()
                            .child(self.song.title.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(chip(difficulty.clone(), theme::difficulty_color(&difficulty)))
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
                button("player-lanes")
                    .icon(Icon::Lanes)
                    .ghost()
                    .disabled(self.chart.is_none())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_lanes = !this.show_lanes;
                        if let Some(audio) = &this.audio {
                            audio.pause();
                        }
                        cx.notify();
                    })),
            );

        let fraction = if duration > 0. { (time / duration).clamp(0., 1.) as f32 } else { 0. };
        let bounds_cell = self.progress_bounds.clone();
        let progress = div()
            .flex()
            .items_center()
            .gap_3()
            .w_full()
            .child(div().w(px(40.)).text_size(px(12.)).text_color(c(theme::TEXT_MUTED)).child(ui::format_time(time)))
            .child(
                div()
                    .id("progress")
                    .flex_1()
                    .h(px(24.))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, _, cx| this.seek_to_mouse(e, cx)))
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .h(px(6.))
                            .rounded_full()
                            .bg(theme::alpha(0xffffff, 0.12))
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui::relative(fraction))
                                    .rounded_full()
                                    .bg(theme::accent_gradient()),
                            )
                            .child(canvas(move |b, _, _| bounds_cell.set(Some(b)), |_, _, _, _| {}).absolute().size_full()),
                    ),
            )
            .child(
                div()
                    .w(px(40.))
                    .text_size(px(12.))
                    .text_color(c(theme::TEXT_MUTED))
                    .text_right()
                    .child(ui::format_time(duration)),
            );

        let ready = matches!(self.status, Status::Ready);
        let controls = div()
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
                    .child(icon(if playing { Icon::Pause } else { Icon::Play }, px(28.), c(0xffffff))),
            )
            .child(
                button("player-drums")
                    .icon(if self.drums_muted { Icon::DrumOff } else { Icon::Drum })
                    .variant(if self.drums_muted { Variant::Danger } else { Variant::Secondary })
                    .disabled(!ready || !has_drums)
                    .on_click(cx.listener(|this, _, w, cx| this.toggle_drums(&ToggleDrums, w, cx))),
            );

        let finished_overlay = self.finished.then(|| {
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(theme::alpha(theme::BG, 0.7))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_4()
                        .p_6()
                        .rounded(theme::RADIUS)
                        .bg(c(theme::SURFACE))
                        .border_1()
                        .border_color(c(theme::BORDER))
                        .child(div().text_size(px(22.)).font_weight(gpui::FontWeight::BOLD).child("Song complete"))
                        .child(
                            div()
                                .text_size(px(14.))
                                .text_color(c(theme::TEXT_MUTED))
                                .child(format!("{} notes played", self.chart.as_ref().map_or(0, |c| c.notes.len()))),
                        )
                        .child(
                            div()
                                .flex()
                                .gap_3()
                                .child(button("finish-back").label("Back").on_click(cx.listener(|this, _, w, cx| this.close(&Close, w, cx))))
                                .child(
                                    button("finish-again")
                                        .label("Play again")
                                        .icon(Icon::Restart)
                                        .primary()
                                        .on_click(cx.listener(|this, _, w, cx| this.restart(&Restart, w, cx))),
                                ),
                        ),
                )
        });

        let lanes_overlay = self.show_lanes.then(|| {
            div()
                .id("lanes-overlay")
                .absolute()
                .inset_0()
                .flex()
                .items_end()
                .justify_center()
                .p_3()
                .pb(insets.bottom + px(12.))
                .bg(theme::alpha(theme::BG, 0.4))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.show_lanes = false;
                        cx.notify();
                    }),
                )
                .child(self.render_lanes_sheet(cx))
        });

        let root = div()
            .id("player")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::toggle_play))
            .on_action(cx.listener(Self::restart))
            .on_action(cx.listener(Self::toggle_drums))
            .on_action(cx.listener(Self::close))
            .absolute()
            .inset_0()
            .overflow_hidden()
            .text_color(c(theme::TEXT))
            .child(background);

        let root = if landscape {
            root.child(div().absolute().inset_0().px(insets.left.max(insets.right)).child(stage))
                .child(div().absolute().top_0().left_0().w(px(360.)).max_w_1_2().child(header))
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
                    .child(div().flex_1().min_h_0().child(stage))
                    .child(div().pt_2().pb(insets.bottom + px(16.)).child(controls)),
            )
        };
        root.children(finished_overlay).children(lanes_overlay)
    }
}
