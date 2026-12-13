//! Search and download songs from the configured song server.

use crate::assets::Icon;
use crate::i18n::{t, t_with};
use crate::state::AppState;
use crate::theme::{self, c};
use crate::ui::text_input::{InputEvent, TextInput};
use crate::ui::{self, button, cover};
use gpui::{
    div, prelude::*, px, Context, Entity, EventEmitter, ScrollHandle, SharedString, Subscription, Task, Window,
};
use parasync_core::remote::{RemoteSong, RepoConfig, SearchParams, SortBy};
use std::time::Duration;

pub enum DiscoverEvent {
    OpenSettings,
}

const PAGE_SIZE: u32 = 20;

pub struct DiscoverView {
    state: Entity<AppState>,
    search: Entity<TextInput>,
    sort_by: SortBy,
    results: Vec<RemoteSong>,
    page: u32,
    loading: bool,
    exhausted: bool,
    error: Option<String>,
    /// Server config the current results came from.
    config_yaml: Option<String>,
    search_task: Option<Task<()>>,
    /// Kept here so the position survives while a full screen view covers this one.
    scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<DiscoverEvent> for DiscoverView {}

impl DiscoverView {
    pub fn new(state: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new(|| t("discover.search"), cx));
        let subscriptions = vec![
            cx.observe(&state, |this, state, cx| {
                // Refresh when the server configuration changes.
                if state.read(cx).settings.repo_yaml() != this.config_yaml {
                    this.refresh(Duration::ZERO, cx);
                }
                cx.notify();
            }),
            cx.subscribe(&search, |this, _, event: &InputEvent, cx| match event {
                InputEvent::Changed => this.refresh(Duration::from_millis(350), cx),
                InputEvent::Submit => this.refresh(Duration::ZERO, cx),
            }),
        ];
        let mut view = Self {
            state,
            search,
            sort_by: SortBy::UploadedAt,
            scroll: ScrollHandle::new(),
            results: Vec::new(),
            page: 1,
            loading: false,
            exhausted: false,
            error: None,
            config_yaml: None,
            search_task: None,
            _subscriptions: subscriptions,
        };
        view.refresh(Duration::ZERO, cx);
        view
    }

    fn config(&self, cx: &Context<Self>) -> Result<Option<RepoConfig>, String> {
        self.state.read(cx).settings.repo_config().map_err(|e| format!("{e:#}"))
    }

    /// Starts a new search from the first page.
    fn refresh(&mut self, debounce: Duration, cx: &mut Context<Self>) {
        self.results.clear();
        self.page = 1;
        self.exhausted = false;
        self.load(debounce, cx);
    }

    fn load(&mut self, debounce: Duration, cx: &mut Context<Self>) {
        self.config_yaml = self.state.read(cx).settings.repo_yaml();
        self.error = None;
        let config = match self.config(cx) {
            Ok(Some(config)) => config,
            Ok(None) => {
                self.loading = false;
                self.search_task = None;
                cx.notify();
                return;
            }
            Err(err) => {
                self.loading = false;
                self.error = Some(err);
                self.search_task = None;
                cx.notify();
                return;
            }
        };
        let params = SearchParams {
            query: self.search.read(cx).text().trim().to_string(),
            page: self.page,
            page_size: PAGE_SIZE,
            sort_by: self.sort_by,
        };
        self.loading = true;
        cx.notify();
        self.search_task = Some(cx.spawn(async move |this, cx| {
            if !debounce.is_zero() {
                cx.background_executor().timer(debounce).await;
            }
            let result = cx.background_executor().spawn(async move { config.search(&params) }).await;
            this.update(cx, |this, cx| {
                this.loading = false;
                match result {
                    Ok(songs) => {
                        this.exhausted = (songs.len() as u32) < PAGE_SIZE;
                        let known: std::collections::HashSet<String> =
                            this.results.iter().map(|s| s.id.clone()).collect();
                        this.results.extend(songs.into_iter().filter(|s| !known.contains(&s.id)));
                    }
                    Err(err) => this.error = Some(format!("{err:#}")),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn load_more(&mut self, cx: &mut Context<Self>) {
        if self.loading || self.exhausted {
            return;
        }
        self.page += 1;
        self.load(Duration::ZERO, cx);
    }

    fn render_row(&self, index: usize, song: &RemoteSong, installed: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let download = self.state.read(cx).downloads.get(&song.id).map(|d| d.progress.clone());
        let cover_path = song.cover_url.as_ref().and_then(|url| self.state.update(cx, |s, cx| s.remote_cover(url, cx)));
        let id = song.id.clone();

        let action = if installed {
            div()
                .flex()
                .items_center()
                .gap_1()
                .px_3()
                .h(px(36.))
                .rounded(theme::RADIUS_SM)
                .bg(theme::alpha(theme::SUCCESS, 0.14))
                .text_color(c(theme::SUCCESS))
                .text_size(px(13.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(ui::icon(Icon::Check, px(16.), c(theme::SUCCESS)))
                .child(t("discover.installed"))
                .into_any_element()
        } else if download.is_some() {
            button(SharedString::from(format!("cancel-{index}")))
                .icon(Icon::Close)
                .compact()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state.update(cx, |s, _| s.cancel_download(&id));
                }))
                .into_any_element()
        } else {
            let song = song.clone();
            button(SharedString::from(format!("download-{index}")))
                .icon(Icon::Download)
                .compact()
                .primary()
                .on_click(cx.listener(move |this, _, _, cx| {
                    let song = song.clone();
                    this.state.update(cx, |s, cx| s.start_download(song, cx));
                }))
                .into_any_element()
        };

        let subtitle = match (song.artist.is_empty(), song.uploaded_by.is_empty()) {
            (false, false) => {
                t_with("discover.artist_by", &[("artist", &song.artist), ("name", &song.uploaded_by)]).to_string()
            }
            (false, true) => song.artist.clone(),
            (true, false) => t_with("discover.by", &[("name", &song.uploaded_by)]).to_string(),
            (true, true) => String::new(),
        };

        div()
            .flex()
            .flex_col()
            .gap_2()
            .p(px(10.))
            .rounded(theme::RADIUS)
            .bg(c(theme::SURFACE))
            .border_1()
            .border_color(c(theme::BORDER))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(cover(cover_path, px(64.), &song.id))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .truncate()
                                    .child(song.title.clone()),
                            )
                            .child(div().text_size(px(12.)).text_color(c(theme::TEXT_MUTED)).truncate().child(subtitle))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap_1()
                                    .children(
                                        song.difficulties
                                            .iter()
                                            .map(|d| ui::chip(d.clone(), theme::difficulty_color(d))),
                                    )
                                    .when(song.downloads > 0, |d| {
                                        d.child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(3.))
                                                .text_size(px(11.))
                                                .text_color(c(theme::TEXT_FAINT))
                                                .child(ui::icon(Icon::Download, px(12.), c(theme::TEXT_FAINT)))
                                                .child(song.downloads.to_string()),
                                        )
                                    }),
                            ),
                    )
                    .child(action),
            )
            .when_some(download, |d, progress| {
                let label = if progress.is_installing() {
                    t("discover.installing").to_string()
                } else {
                    match progress.fraction() {
                        Some(f) => {
                            t_with("discover.downloading_percent", &[("percent", &(f * 100.).round())]).to_string()
                        }
                        None => t_with(
                            "discover.downloading_mb",
                            &[("mb", &format!("{:.1}", progress.downloaded() as f64 / 1_048_576.))],
                        )
                        .to_string(),
                    }
                };
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(ui::progress_bar(if progress.is_installing() { Some(1.) } else { progress.fraction() }))
                        .child(div().text_size(px(11.)).text_color(c(theme::TEXT_MUTED)).child(label)),
                )
            })
    }
}

impl Render for DiscoverView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let insets = window.insets().safe_area;
        let config = self.config(cx);
        let server_name = match &config {
            Ok(Some(config)) => Some(config.display_name.clone()),
            _ => None,
        };

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(div().text_size(px(26.)).font_weight(gpui::FontWeight::BOLD).child(t("tab.discover")))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_size(px(13.))
                            .text_color(c(theme::TEXT_MUTED))
                            .child(ui::icon(Icon::Server, px(13.), c(theme::TEXT_MUTED)))
                            .child(server_name.clone().map_or_else(|| t("discover.no_server"), SharedString::from)),
                    ),
            )
            .child(
                button("discover-refresh")
                    .icon(Icon::Refresh)
                    .disabled(server_name.is_none())
                    .on_click(cx.listener(|this, _, _, cx| this.refresh(Duration::ZERO, cx))),
            );

        let content = if config.as_ref().is_ok_and(|c| c.is_none()) {
            div()
                .flex()
                .flex_col()
                .items_center()
                .child(ui::empty_state(Icon::Server, t("discover.connect_title"), t("discover.connect_body")))
                .child(
                    button("discover-setup")
                        .icon(Icon::Settings)
                        .label(t("discover.set_up"))
                        .primary()
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(DiscoverEvent::OpenSettings))),
                )
                .into_any_element()
        } else {
            let installed = self.state.read(cx).installed_remote_ids();
            let results = self.results.clone();
            let rows: Vec<_> = results
                .iter()
                .enumerate()
                .map(|(i, song)| self.render_row(i, song, installed.contains(&song.id), cx).into_any_element())
                .collect();

            let footer = if let Some(error) = &self.error {
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_3()
                    .py_6()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_color(c(theme::DANGER))
                            .child(ui::icon(Icon::Alert, px(18.), c(theme::DANGER)))
                            .child(div().text_size(px(14.)).child(t("discover.unreachable"))),
                    )
                    .child(div().text_size(px(12.)).text_color(c(theme::TEXT_MUTED)).text_center().child(error.clone()))
                    .child(button("discover-retry").label(t("common.try_again")).compact().on_click(cx.listener(
                        |this, _, _, cx| {
                            if this.results.is_empty() {
                                this.refresh(Duration::ZERO, cx)
                            } else {
                                this.load(Duration::ZERO, cx)
                            }
                        },
                    )))
                    .into_any_element()
            } else if self.loading {
                div()
                    .py_6()
                    .flex()
                    .justify_center()
                    .text_color(c(theme::TEXT_MUTED))
                    .text_size(px(14.))
                    .child(t("common.loading"))
                    .into_any_element()
            } else if self.results.is_empty() {
                ui::empty_state(Icon::Search, t("discover.nothing_found"), t("discover.nothing_found_hint"))
                    .into_any_element()
            } else if !self.exhausted {
                div()
                    .py_4()
                    .flex()
                    .justify_center()
                    .child(
                        button("discover-more")
                            .label(t("discover.load_more"))
                            .on_click(cx.listener(|this, _, _, cx| this.load_more(cx))),
                    )
                    .into_any_element()
            } else {
                div().h(px(24.)).into_any_element()
            };

            div()
                .id("discover-results")
                .flex_1()
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .child(div().flex().flex_col().gap_2().pb(px(24.)).children(rows).child(footer))
                .into_any_element()
        };

        let sort_chips =
            div().id("discover-sort").flex().gap_2().overflow_x_scroll().children(SortBy::ALL.iter().map(|&sort| {
                let selected = sort == self.sort_by;
                div()
                    .id(SharedString::from(format!("sort-{}", sort.key())))
                    .flex_none()
                    .px_3()
                    .py(px(6.))
                    .rounded_full()
                    .cursor_pointer()
                    .text_size(px(13.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .when(selected, |d| d.bg(theme::accent_gradient()).text_color(c(0xffffff)))
                    .when(!selected, |d| {
                        d.bg(c(theme::SURFACE_HIGH))
                            .text_color(c(theme::TEXT_MUTED))
                            .hover(|s| s.bg(c(theme::SURFACE_HOVER)))
                    })
                    .child(sort_label(sort))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.sort_by != sort {
                            this.sort_by = sort;
                            this.refresh(Duration::ZERO, cx);
                        }
                    }))
            }));

        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_4()
            .pt(insets.top + px(20.))
            .px(px(16.) + insets.left.max(insets.right))
            .child(header)
            .when(server_name.is_some(), |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(ui::icon(Icon::Search, px(18.), c(theme::TEXT_MUTED)))
                        .child(div().flex_1().child(self.search.clone())),
                )
                .child(sort_chips)
            })
            .child(content)
    }
}

fn sort_label(sort: SortBy) -> SharedString {
    match sort {
        SortBy::UploadedAt => t("discover.sort_newest"),
        SortBy::Downloads => t("discover.sort_popular"),
        SortBy::Title => t("discover.sort_title"),
        SortBy::Artist => t("discover.sort_artist"),
        SortBy::UploadedBy => t("discover.sort_charter"),
    }
}
