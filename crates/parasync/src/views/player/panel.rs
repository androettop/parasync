//! Practice panel: difficulty, playback speed, timing, lane order and the MIDI
//! map, all changed without leaving the song. Opened with `S` or the
//! settings button; the song pauses while it is open.

use super::{PlayerView, SPEED_STEP};
use crate::assets::Icon;
use crate::theme::{self, c};
use crate::ui::{button, card, divider, section_title, setting_row, stepper};
use gpui::{div, prelude::*, px, AnyElement, Context, MouseButton, SharedString, Window};
use parasync_core::instruments::{self, KICK};
use parasync_core::settings::Settings;

impl PlayerView {
    /// Keeps the panel's MIDI map on the instruments of the current chart.
    pub(super) fn sync_panel(&self, cx: &mut Context<Self>) {
        let (Some(editor), Some(session)) = (&self.midi_map, &self.session) else {
            return;
        };
        let chart = &session.chart;
        let kick = chart.has_kick.then(|| KICK.to_owned());
        let classes = kick.into_iter().chain(chart.lanes.iter().map(|lane| lane.class.clone())).collect();
        editor.update(cx, |editor, cx| editor.set_classes(Some(classes), cx));
    }

    fn update_settings(&self, cx: &mut Context<Self>, f: impl FnOnce(&mut Settings)) {
        self.state.update(cx, |state, cx| state.update_settings(cx, f));
        cx.notify();
    }

    fn select_difficulty(&mut self, difficulty: usize, cx: &mut Context<Self>) {
        if self.session.as_ref().is_some_and(|s| s.difficulty != difficulty) {
            self.load(difficulty, cx);
        }
    }

    fn move_lane(&mut self, lane: usize, right: bool, cx: &mut Context<Self>) {
        let Some(session) = &self.session else { return };
        let other = if right { lane + 1 } else { lane.wrapping_sub(1) };
        let (Some(a), Some(b)) = (session.chart.lanes.get(lane), session.chart.lanes.get(other)) else {
            return;
        };
        let (a, b) = (a.class.clone(), b.class.clone());
        self.update_settings(cx, |s| s.lane_order = instruments::swap_lanes(&s.lane_order, &a, &b));
        self.apply_lane_order(cx);
    }

    fn reset_lanes(&mut self, cx: &mut Context<Self>) {
        self.update_settings(cx, |s| s.lane_order.clear());
        self.apply_lane_order(cx);
    }

    fn apply_lane_order(&mut self, cx: &mut Context<Self>) {
        let order = self.settings(cx).lane_order.clone();
        if let Some(session) = &mut self.session {
            session.reorder_lanes(&order);
        }
        self.sync_panel(cx);
    }

    pub(super) fn render_panel(&self, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if !self.panel_open {
            return None;
        }
        let viewport = window.viewport_size();
        let landscape = viewport.width > viewport.height * 1.15;
        let insets = window.insets().safe_area;

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(div().text_size(px(18.)).font_weight(gpui::FontWeight::BOLD).child("Practice"))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(c(theme::TEXT_FAINT))
                            .child("S opens this panel \u{b7} [ and ] change the speed"),
                    ),
            )
            .child(
                button("panel-done")
                    .label("Done")
                    .compact()
                    .primary()
                    .on_click(cx.listener(|this, _, _, cx| this.set_panel_open(false, cx))),
            );

        let sheet = div()
            .id("panel-scroll")
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w_full()
            .max_w(px(560.))
            .max_h(gpui::relative(if landscape { 1. } else { 0.85 }))
            .overflow_y_scroll()
            .p_4()
            .pb(px(16.) + insets.bottom)
            .flex()
            .flex_col()
            .gap_3()
            .rounded(theme::RADIUS)
            .bg(theme::alpha(theme::SURFACE, 0.98))
            .border_1()
            .border_color(c(theme::BORDER))
            .child(header)
            .child(section_title("Difficulty"))
            .child(self.render_difficulties(cx))
            .child(section_title("Timing"))
            .child(self.render_timing(cx))
            .child(section_title("Lane order"))
            .child(self.render_lanes(cx))
            .child(section_title("MIDI kit"))
            .children(self.midi_map.clone().map(|editor| card().child(editor)));

        Some(
            div()
                .id("panel-backdrop")
                .absolute()
                .inset_0()
                .flex()
                .when(landscape, |d| {
                    d.justify_end().items_stretch().p_3().pt(insets.top + px(12.)).pr(insets.right + px(12.))
                })
                .when(!landscape, |d| d.items_end().justify_center().px_2())
                .bg(theme::alpha(theme::BG, 0.5))
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| this.set_panel_open(false, cx)))
                .child(sheet),
        )
    }

    fn render_difficulties(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self.session.as_ref().map(|s| s.difficulty);
        div().flex().flex_wrap().gap_2().children(self.song.difficulties.iter().enumerate().map(|(i, difficulty)| {
            button(("panel-difficulty", i))
                .label(difficulty.name.clone())
                .compact()
                .when(current == Some(i), |b| b.primary())
                .on_click(cx.listener(move |this, _, _, cx| this.select_difficulty(i, cx)))
        }))
    }

    fn render_timing(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let speed = self.session.as_ref().map_or(1., |s| s.audio.speed());
        let settings = self.settings(cx);
        let (note_speed, offset) = (settings.note_speed, settings.audio_offset_ms);
        card()
            .child(setting_row("Playback speed").child(stepper(
                "panel-speed",
                format!("{:.0}%", speed * 100.),
                cx.listener(|this, _, _, cx| this.change_speed(-SPEED_STEP, cx)),
                cx.listener(|this, _, _, cx| this.change_speed(SPEED_STEP, cx)),
            )))
            .child(divider())
            .child(setting_row("Note speed").child(stepper(
                "panel-note-speed",
                format!("{note_speed:.2}\u{d7}"),
                cx.listener(|this, _, _, cx| {
                    this.update_settings(cx, |s| s.note_speed = (s.note_speed - 0.1).max(0.5))
                }),
                cx.listener(|this, _, _, cx| {
                    this.update_settings(cx, |s| s.note_speed = (s.note_speed + 0.1).min(3.0))
                }),
            )))
            .child(divider())
            .child(setting_row("Audio offset").child(stepper(
                "panel-offset",
                format!("{offset:+} ms"),
                cx.listener(|this, _, _, cx| {
                    this.update_settings(cx, |s| s.audio_offset_ms = (s.audio_offset_ms - 10).max(-500))
                }),
                cx.listener(|this, _, _, cx| {
                    this.update_settings(cx, |s| s.audio_offset_ms = (s.audio_offset_ms + 10).min(500))
                }),
            )))
    }

    fn render_lanes(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let lanes = self.session.as_ref().map(|s| s.chart.lanes.clone()).unwrap_or_default();
        let count = lanes.len();
        let cards: Vec<AnyElement> = lanes
            .iter()
            .enumerate()
            .map(|(i, lane)| {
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
                    .into_any_element()
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .id(SharedString::from("panel-lanes"))
                    .overflow_x_scroll()
                    .child(div().flex().gap_2().children(cards)),
            )
            .child(
                div().flex().justify_end().child(
                    button("panel-lanes-reset")
                        .label("Default order")
                        .icon(Icon::Restart)
                        .ghost()
                        .compact()
                        .on_click(cx.listener(|this, _, _, cx| this.reset_lanes(cx))),
                ),
            )
    }
}
