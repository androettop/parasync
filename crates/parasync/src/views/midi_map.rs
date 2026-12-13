//! Maps the pads of a MIDI kit to instruments.
//!
//! Used in Settings (every instrument) and inside the player (only the
//! instruments of the song). "Learn" assigns the next pad that is hit.

use crate::assets::Icon;
use crate::i18n::{instrument, t, t_with};
use crate::midi::{MidiHit, MidiHub};
use crate::state::AppState;
use crate::theme::{self, c};
use crate::ui::{self, button};
use gpui::{div, prelude::*, px, Context, Entity, SharedString, Subscription, Window};
use parasync_core::instruments::{self, CATALOGUE, KICK};
use parasync_core::midi::note_name;
use std::time::Duration;

/// Rows shown before "Show all instruments".
const COLLAPSED_ROWS: usize = 12;

pub struct MidiMapEditor {
    state: Entity<AppState>,
    hub: Entity<MidiHub>,
    /// Instruments to list; `None` lists every known instrument.
    classes: Option<Vec<String>>,
    /// Instrument waiting for a pad.
    learning: Option<String>,
    show_all: bool,
    _subscriptions: Vec<Subscription>,
}

impl MidiMapEditor {
    pub fn new(state: Entity<AppState>, classes: Option<Vec<String>>, cx: &mut Context<Self>) -> Self {
        let hub = MidiHub::global(cx);
        let subscriptions = vec![
            cx.subscribe(&hub, |this, _, hit: &MidiHit, cx| this.on_hit(*hit, cx)),
            cx.observe(&hub, |_, _, cx| cx.notify()),
            cx.observe(&state, |_, _, cx| cx.notify()),
        ];
        Self { state, hub, classes, learning: None, show_all: false, _subscriptions: subscriptions }
    }

    pub fn set_classes(&mut self, classes: Option<Vec<String>>, cx: &mut Context<Self>) {
        self.classes = classes;
        cx.notify();
    }

    fn on_hit(&mut self, hit: MidiHit, cx: &mut Context<Self>) {
        let Some(class) = self.learning.take() else {
            return;
        };
        self.state.update(cx, |s, cx| s.update_settings(cx, |s| s.midi_map.assign(hit.note, &class)));
        cx.notify();
    }

    fn rows(&self) -> Vec<String> {
        match &self.classes {
            Some(classes) => classes.clone(),
            None => {
                let kick = std::iter::once(KICK);
                let others = CATALOGUE.iter().map(|i| i.class).filter(|c| *c != KICK);
                kick.chain(others).map(str::to_string).collect()
            }
        }
    }

    fn render_status(&self, cx: &Context<Self>) -> impl IntoElement {
        let hub = self.hub.read(cx);
        let devices = hub.devices();
        let (dot, text) = if devices.is_empty() {
            (theme::TEXT_FAINT, t("midi.no_kit"))
        } else {
            (theme::SUCCESS, devices.join(", ").into())
        };
        // Last pad hit, to find out which note a pad sends.
        let last = hub.last_hit().filter(|h| h.at.elapsed() < Duration::from_secs(4)).map(|hit| {
            let map = &self.state.read(cx).settings.midi_map;
            let target = map.class_for(hit.note).map_or(t("midi.not_mapped"), instrument);
            t_with("midi.last_hit", &[("note", &hit.note), ("name", &note_name(hit.note)), ("target", &target)])
        });
        div()
            .flex()
            .flex_col()
            .gap_1()
            .px_4()
            .py_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().size(px(8.)).flex_none().rounded_full().bg(c(dot)))
                    .child(div().flex_1().min_w_0().text_size(px(13.)).text_color(c(theme::TEXT_MUTED)).child(text)),
            )
            .children(last.map(|t| div().text_size(px(12.)).text_color(c(theme::CYAN)).child(t)))
    }

    fn render_row(&self, index: usize, class: &str, cx: &mut Context<Self>) -> impl IntoElement {
        let style = instruments::lookup(class);
        let notes = self.state.read(cx).settings.midi_map.notes_for(class);
        let learning = self.learning.as_deref() == Some(class);
        let class_owned = class.to_string();

        let chips = notes.into_iter().map(|note| {
            div()
                .id(SharedString::from(format!("note-{class}-{note}")))
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .py(px(3.))
                .rounded_full()
                .bg(c(theme::SURFACE_HIGH))
                .text_size(px(12.))
                .cursor_pointer()
                .hover(|s| s.bg(theme::alpha(theme::DANGER, 0.25)))
                .child(note.to_string())
                .child(ui::icon(Icon::Close, px(10.), c(theme::TEXT_FAINT)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state.update(cx, |s, cx| s.update_settings(cx, |s| s.midi_map.unassign(note)));
                }))
        });

        div()
            .flex()
            .items_center()
            .gap_3()
            .px_4()
            .py(px(8.))
            .when(index > 0, |d| d.border_t_1().border_color(c(theme::BORDER)))
            .child(div().size(px(12.)).flex_none().rounded_full().bg(c(style.color)))
            .child(div().w(px(110.)).flex_none().text_size(px(14.)).truncate().child(instrument(class)))
            .child(div().flex_1().min_w_0().flex().flex_wrap().gap_1().children(chips))
            .child(
                button(SharedString::from(format!("learn-{class}")))
                    .label(if learning { t("midi.hit_a_pad") } else { t("midi.learn") })
                    .compact()
                    .when(learning, |b| b.primary())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.learning = if this.learning.as_deref() == Some(&class_owned) {
                            None
                        } else {
                            Some(class_owned.clone())
                        };
                        cx.notify();
                    })),
            )
    }
}

impl Render for MidiMapEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.rows();
        let collapsible = self.classes.is_none() && rows.len() > COLLAPSED_ROWS;
        let visible = if collapsible && !self.show_all { COLLAPSED_ROWS } else { rows.len() };
        let row_elements: Vec<_> = rows
            .iter()
            .take(visible)
            .enumerate()
            .map(|(i, class)| self.render_row(i, class, cx).into_any_element())
            .collect();

        div()
            .flex()
            .flex_col()
            .child(self.render_status(cx))
            .child(div().border_t_1().border_color(c(theme::BORDER)).children(row_elements))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .px_2()
                    .py_2()
                    .border_t_1()
                    .border_color(c(theme::BORDER))
                    .child(div().when(collapsible, |d| {
                        d.child(
                            button("midi-more")
                                .ghost()
                                .compact()
                                .label(if self.show_all {
                                    t("common.show_fewer")
                                } else {
                                    t("common.show_all_instruments")
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.show_all = !this.show_all;
                                    cx.notify();
                                })),
                        )
                    }))
                    .child(
                        button("midi-reset")
                            .ghost()
                            .compact()
                            .icon(Icon::Restart)
                            .label(t("midi.default_map"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.learning = None;
                                this.state
                                    .update(cx, |s, cx| s.update_settings(cx, |s| s.midi_map = Default::default()));
                            })),
                    ),
            )
    }
}
