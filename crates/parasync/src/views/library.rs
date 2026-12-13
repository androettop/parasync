//! Installed songs.

use crate::assets::Icon;
use crate::state::AppState;
use crate::theme::{self, c};
use crate::ui::text_input::{InputEvent, TextInput};
use crate::ui::{self, button, cover};
use gpui::{
    div, prelude::*, px, uniform_list, Context, Entity, EventEmitter, Pixels, SharedString, Subscription, Window,
};
use parasync_core::library::LocalSong;
use std::sync::Arc;

pub enum LibraryEvent {
    Open(Arc<LocalSong>),
    Discover,
}

pub struct LibraryView {
    state: Entity<AppState>,
    search: Entity<TextInput>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<LibraryEvent> for LibraryView {}

const GAP: f32 = 14.;
const MIN_CARD: f32 = 150.;

impl LibraryView {
    pub fn new(state: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new("Search your songs", cx));
        let subscriptions = vec![
            cx.observe(&state, |_, _, cx| cx.notify()),
            cx.subscribe(&search, |_, _, _: &InputEvent, cx| cx.notify()),
        ];
        Self { state, search, _subscriptions: subscriptions }
    }

    fn render_card(&self, song: Arc<LocalSong>, width: Pixels, cx: &mut Context<Self>) -> impl IntoElement {
        let key: SharedString = song.key.clone().into();
        div()
            .id(gpui::ElementId::Name(key))
            .w(width)
            .flex_none()
            .flex()
            .flex_col()
            .gap_2()
            .p(px(8.))
            .rounded(theme::RADIUS)
            .cursor_pointer()
            .hover(|s| s.bg(c(theme::SURFACE)))
            .active(|s| s.bg(c(theme::SURFACE_HIGH)))
            .on_click(cx.listener({
                let song = song.clone();
                move |_, _, _, cx| cx.emit(LibraryEvent::Open(song.clone()))
            }))
            .child(cover(song.thumbnail.clone().or(song.cover.clone()), width - px(16.), &song.key))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(c(theme::TEXT))
                            .truncate()
                            .child(song.title.clone()),
                    )
                    .child(
                        div().text_size(px(12.)).text_color(c(theme::TEXT_MUTED)).truncate().child(
                            if song.artist.is_empty() { "Unknown artist".to_string() } else { song.artist.clone() },
                        ),
                    )
                    .child(
                        div().flex().gap_1().pt(px(2.)).children(
                            song.difficulties
                                .iter()
                                .map(|d| div().size(px(7.)).rounded_full().bg(c(theme::difficulty_color(&d.name)))),
                        ),
                    ),
            )
    }
}

impl Render for LibraryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        let query = self.search.read(cx).text().to_string();
        let songs: Vec<Arc<LocalSong>> = state.songs.iter().filter(|s| s.matches(&query)).cloned().collect();
        let total = state.songs.len();
        let scanning = state.scanning;

        let viewport = window.viewport_size();
        let wide = viewport.width >= theme::WIDE;
        let insets = window.insets().safe_area;
        let content_width =
            f32::from(viewport.width) - if wide { 88. } else { 0. } - 32. - f32::from(insets.left + insets.right);
        let columns = (((content_width + GAP) / (MIN_CARD + GAP)).floor() as usize).max(2);
        let card_width = px((content_width - GAP * (columns - 1) as f32) / columns as f32);

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(div().text_size(px(26.)).font_weight(gpui::FontWeight::BOLD).child("Library"))
                    .child(div().text_size(px(13.)).text_color(c(theme::TEXT_MUTED)).child(if scanning {
                        "Scanning\u{2026}".to_string()
                    } else {
                        format!("{total} song{}", if total == 1 { "" } else { "s" })
                    })),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(button("library-refresh").icon(Icon::Refresh).on_click(cx.listener(|this, _, _, cx| {
                        this.state.update(cx, |s, cx| s.rescan(cx));
                    })))
                    .child(button("library-import").icon(Icon::Import).label("Import").primary().on_click(
                        cx.listener(|this, _, _, cx| {
                            this.state.update(cx, |s, cx| s.import_songs(cx));
                        }),
                    )),
            );

        let body =
            if total == 0 && !scanning {
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(ui::empty_state(
                        Icon::Music,
                        "Your library is empty",
                        "Download songs from your song server or import .zip files with charts.",
                    ))
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .child(
                                button("empty-discover")
                                    .icon(Icon::Discover)
                                    .label("Discover songs")
                                    .primary()
                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(LibraryEvent::Discover))),
                            )
                            .child(button("empty-import").icon(Icon::Import).label("Import .zip").on_click(
                                cx.listener(|this, _, _, cx| this.state.update(cx, |s, cx| s.import_songs(cx))),
                            )),
                    )
                    .into_any_element()
            } else if songs.is_empty() && !scanning {
                ui::empty_state(Icon::Search, "No matches", "Try another title or artist.").into_any_element()
            } else {
                let rows = songs.len().div_ceil(columns);
                let view = cx.entity();
                uniform_list("library-grid", rows, move |range, _, cx| {
                    range
                        .map(|row| {
                            let start = row * columns;
                            let cards: Vec<_> = songs[start..(start + columns).min(songs.len())].to_vec();
                            view.update(cx, |this, cx| {
                                div()
                                    .flex()
                                    .gap(px(GAP))
                                    .pb(px(GAP))
                                    .children(cards.into_iter().map(|song| this.render_card(song, card_width, cx)))
                            })
                        })
                        .collect()
                })
                .flex_1()
                .into_any_element()
            };

        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_4()
            .pt(insets.top + px(20.))
            .px(px(16.) + insets.left.max(insets.right))
            .child(header)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(ui::icon(Icon::Search, px(18.), c(theme::TEXT_MUTED)))
                    .child(div().flex_1().child(self.search.clone())),
            )
            .child(body)
    }
}
