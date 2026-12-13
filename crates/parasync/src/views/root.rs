//! Window root: navigation, song sheet, player overlay and toasts.

use super::calibration::{CalibrationEvent, CalibrationView};
use super::discover::{DiscoverEvent, DiscoverView};
use super::library::{LibraryEvent, LibraryView};
use super::player::{PlayerEvent, PlayerView};
use super::settings::{SettingsEvent, SettingsView};
use crate::assets::{Icon, FONT_FAMILY};
use crate::i18n::{t, t_with};
use crate::state::AppState;
use crate::theme::{self, c};
use crate::ui::{self, button, cover, Variant};
use gpui::{
    div, prelude::*, px, AnyElement, Context, Entity, Focusable, MouseButton, SharedString, Subscription, Window,
};
use parasync_core::library::LocalSong;
use parasync_core::scoring;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Library,
    Discover,
    Settings,
}

impl Tab {
    const ALL: [Tab; 3] = [Tab::Library, Tab::Discover, Tab::Settings];

    fn label(self) -> SharedString {
        match self {
            Tab::Library => t("tab.library"),
            Tab::Discover => t("tab.discover"),
            Tab::Settings => t("tab.settings"),
        }
    }

    fn icon(self) -> Icon {
        match self {
            Tab::Library => Icon::Library,
            Tab::Discover => Icon::Discover,
            Tab::Settings => Icon::Settings,
        }
    }
}

struct SongSheet {
    song: Arc<LocalSong>,
    confirm_delete: bool,
}

pub struct Root {
    state: Entity<AppState>,
    tab: Tab,
    library: Entity<LibraryView>,
    discover: Option<Entity<DiscoverView>>,
    settings: Option<Entity<SettingsView>>,
    sheet: Option<SongSheet>,
    player: Option<Entity<PlayerView>>,
    calibration: Option<Entity<CalibrationView>>,
    /// Song to play once the first-time calibration closes.
    pending_song: Option<(Arc<LocalSong>, usize)>,
    _subscriptions: Vec<Subscription>,
}

impl Root {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = AppState::new(cx);
        let library = cx.new(|cx| LibraryView::new(state.clone(), cx));
        let subscriptions = vec![
            cx.observe(&state, |_, _, cx| cx.notify()),
            cx.subscribe_in(&library, window, |this, _, event: &LibraryEvent, window, cx| match event {
                LibraryEvent::Open(song) => {
                    this.sheet = Some(SongSheet { song: song.clone(), confirm_delete: false });
                    cx.notify();
                }
                LibraryEvent::Discover => this.select(Tab::Discover, window, cx),
            }),
        ];
        Self {
            state,
            tab: Tab::Library,
            library,
            discover: None,
            settings: None,
            sheet: None,
            player: None,
            calibration: None,
            pending_song: None,
            _subscriptions: subscriptions,
        }
    }

    fn select(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        self.tab = tab;
        // Screens are created on first visit.
        match tab {
            Tab::Discover if self.discover.is_none() => {
                let view = cx.new(|cx| DiscoverView::new(self.state.clone(), cx));
                self._subscriptions.push(cx.subscribe_in(
                    &view,
                    window,
                    |this, _, event: &DiscoverEvent, window, cx| match event {
                        DiscoverEvent::OpenSettings => this.select(Tab::Settings, window, cx),
                    },
                ));
                self.discover = Some(view);
            }
            Tab::Settings if self.settings.is_none() => {
                let view = cx.new(|cx| SettingsView::new(self.state.clone(), cx));
                self._subscriptions.push(cx.subscribe_in(
                    &view,
                    window,
                    |this, _, event: &SettingsEvent, window, cx| match event {
                        SettingsEvent::Calibrate => this.calibrate(false, window, cx),
                    },
                ));
                self.settings = Some(view);
            }
            _ => {}
        }
        cx.notify();
    }

    fn calibrate(&mut self, before_song: bool, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.new(|cx| CalibrationView::new(self.state.clone(), before_song, cx));
        self._subscriptions.push(cx.subscribe_in(&view, window, |this, _, event: &CalibrationEvent, window, cx| {
            match event {
                CalibrationEvent::Closed => {
                    this.calibration = None;
                    this.state.update(cx, |s, cx| s.update_settings(cx, |s| s.calibration_offered = true));
                    match this.pending_song.take() {
                        Some((song, difficulty)) => this.play(song, difficulty, window, cx),
                        None => cx.notify(),
                    }
                }
            }
        }));
        window.focus(&view.focus_handle(cx), cx);
        self.calibration = Some(view);
        cx.notify();
    }

    fn play(&mut self, song: Arc<LocalSong>, difficulty: usize, window: &mut Window, cx: &mut Context<Self>) {
        // Before the first song, offer to calibrate.
        if !self.state.read(cx).settings.calibration_offered {
            self.sheet = None;
            self.pending_song = Some((song, difficulty));
            return self.calibrate(true, window, cx);
        }
        let player = cx.new(|cx| PlayerView::new(self.state.clone(), song, difficulty, cx));
        self._subscriptions.push(cx.subscribe(&player, |this, _, event: &PlayerEvent, cx| match event {
            PlayerEvent::Closed => {
                this.player = None;
                cx.notify();
            }
        }));
        window.focus(&player.focus_handle(cx), cx);
        self.sheet = None;
        self.player = Some(player);
        cx.notify();
    }

    fn render_nav(&self, wide: bool, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let insets = window.insets().safe_area;
        let items = Tab::ALL.into_iter().map(|tab| {
            let selected = tab == self.tab;
            let color = if selected { c(theme::TEXT) } else { c(theme::TEXT_FAINT) };
            let mut item = div()
                .id(("tab", tab as usize))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_1()
                .cursor_pointer()
                .text_size(px(11.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(color)
                .on_click(cx.listener(move |this, _, window, cx| this.select(tab, window, cx)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(px(56.))
                        .h(px(32.))
                        .rounded_full()
                        .when(selected, |d| d.bg(theme::alpha(theme::ACCENT, 0.22)))
                        .child(ui::icon(tab.icon(), px(22.), if selected { c(theme::ACCENT) } else { color })),
                )
                .child(tab.label());
            item = if wide { item.w_full().py_2() } else { item.flex_1().py(px(8.)) };
            item
        });

        let downloads = self.state.read(cx).downloads.len();
        let badge = (downloads > 0).then(|| {
            div()
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .py_1()
                .rounded_full()
                .bg(theme::alpha(theme::ACCENT, 0.2))
                .text_size(px(11.))
                .text_color(c(theme::TEXT))
                .child(ui::icon(Icon::Download, px(12.), c(theme::ACCENT)))
                .child(downloads.to_string())
        });

        if wide {
            div()
                .w(px(88.))
                .h_full()
                .flex_none()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .pt(insets.top + px(20.))
                .pl(insets.left)
                .bg(c(theme::SURFACE))
                .border_r_1()
                .border_color(c(theme::BORDER))
                .child(
                    div()
                        .size(px(44.))
                        .mb_4()
                        .rounded(px(12.))
                        .bg(theme::accent_gradient())
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(ui::icon(Icon::Drum, px(24.), c(0xffffff))),
                )
                .children(items)
                .child(div().flex_1())
                .children(badge.map(|b| b.mb_4()))
                .into_any_element()
        } else {
            div()
                .w_full()
                .flex_none()
                .flex()
                .pb(insets.bottom)
                .px(insets.left.max(insets.right))
                .bg(c(theme::SURFACE))
                .border_t_1()
                .border_color(c(theme::BORDER))
                .children(items)
                .into_any_element()
        }
    }

    fn render_sheet(&self, sheet: &SongSheet, wide: bool, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let song = sheet.song.clone();
        let insets = window.insets().safe_area;
        let viewport = window.viewport_size();
        let cover_size = if wide { px(180.) } else { (viewport.width - px(120.)).min(px(220.)) };

        let mut meta = Vec::new();
        if song.length > 0. {
            meta.push(ui::format_time(song.length));
        }
        if !song.creator.is_empty() {
            meta.push(t_with("sheet.charted_by", &[("name", &song.creator)]).to_string());
        }

        let records = &self.state.read(cx).records;
        let bests: Vec<_> = song
            .difficulties
            .iter()
            .map(|d| records.best(&song.key, &d.name).map(|r| (scoring::rank(r.accuracy), ui::format_score(r.score))))
            .collect();
        let difficulties = song.difficulties.iter().zip(bests).enumerate().map(|(i, (d, best))| {
            let song = song.clone();
            let color = theme::difficulty_color(&d.name);
            div()
                .id(("difficulty", i))
                .flex()
                .items_center()
                .gap_3()
                .px_4()
                .h(px(52.))
                .rounded(theme::RADIUS_SM)
                .bg(c(theme::SURFACE_HIGH))
                .border_1()
                .border_color(theme::alpha(color, 0.35))
                .cursor_pointer()
                .hover(|s| s.bg(c(theme::SURFACE_HOVER)))
                .active(|s| s.opacity(0.8))
                .child(div().size(px(10.)).rounded_full().bg(c(color)))
                .child(div().flex_1().text_size(px(15.)).font_weight(gpui::FontWeight::SEMIBOLD).child(d.name.clone()))
                .children(best.map(|(rank, score)| {
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(px(13.))
                        .text_color(c(theme::TEXT_MUTED))
                        .child(score)
                        .child(div().font_weight(gpui::FontWeight::BOLD).text_color(c(theme::ACCENT)).child(rank))
                }))
                .child(ui::icon(Icon::Play, px(18.), c(color)))
                .on_click(cx.listener(move |this, _, window, cx| this.play(song.clone(), i, window, cx)))
        });

        let delete_row = if sheet.confirm_delete {
            let song = song.clone();
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .text_size(px(13.))
                        .text_color(c(theme::TEXT_MUTED))
                        .child(t("sheet.delete_question")),
                )
                .child(button("sheet-cancel-delete").label(t("common.cancel")).compact().on_click(cx.listener(
                    |this, _, _, cx| {
                        if let Some(sheet) = &mut this.sheet {
                            sheet.confirm_delete = false;
                        }
                        cx.notify();
                    },
                )))
                .child(
                    button("sheet-confirm-delete")
                        .label(t("common.delete"))
                        .variant(Variant::Danger)
                        .compact()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.state.update(cx, |s, cx| s.delete_song(&song, cx));
                            this.sheet = None;
                            cx.notify();
                        })),
                )
                .into_any_element()
        } else {
            div()
                .flex()
                .justify_center()
                .child(button("sheet-delete").icon(Icon::Trash).label(t("common.delete")).ghost().compact().on_click(
                    cx.listener(|this, _, _, cx| {
                        if let Some(sheet) = &mut this.sheet {
                            sheet.confirm_delete = true;
                        }
                        cx.notify();
                    }),
                ))
                .into_any_element()
        };

        let info = div()
            .flex()
            .flex_col()
            .gap_1()
            .when(!wide, |d| d.items_center().text_center())
            .child(div().text_size(px(22.)).font_weight(gpui::FontWeight::BOLD).child(song.title.clone()))
            .child(div().text_size(px(15.)).text_color(c(theme::TEXT_MUTED)).child(song.artist.clone()))
            .when(!meta.is_empty(), |d| {
                d.child(div().text_size(px(12.)).text_color(c(theme::TEXT_FAINT)).child(meta.join(" \u{b7} ")))
            });

        // Landscape phones: cover and details on the left, difficulties on the right.
        let side_by_side = wide && viewport.height < px(600.);
        let close = div().flex().justify_end().child(
            button("sheet-close").icon(Icon::Close).ghost().compact().on_click(cx.listener(|this, _, _, cx| {
                this.sheet = None;
                cx.notify();
            })),
        );
        let cover_el = cover(
            song.cover.clone().or(song.thumbnail.clone()),
            if side_by_side { px(140.) } else { cover_size },
            &song.key,
        );
        let picker = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(ui::section_title(t("sheet.choose_difficulty")))
            .child(div().flex().flex_col().gap_2().children(difficulties))
            .child(delete_row);

        let panel = div()
            .id("song-sheet")
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .flex()
            .flex_col()
            .gap_4()
            .p_5()
            .bg(c(theme::SURFACE))
            .border_1()
            .border_color(c(theme::BORDER))
            .overflow_y_scroll()
            .when(wide, |d| {
                d.w(if side_by_side { px(760.) } else { px(560.) })
                    .max_w(viewport.width - px(32.))
                    .max_h(viewport.height - px(32.).max(insets.top + insets.bottom + px(16.)))
                    .rounded(px(20.))
            })
            .when(!wide, |d| {
                d.w_full().max_h(viewport.height - insets.top - px(24.)).rounded_t(px(24.)).pb(insets.bottom + px(20.))
            });
        let panel = if side_by_side {
            panel.child(
                div()
                    .flex()
                    .gap_5()
                    .child(div().w(px(200.)).flex_none().flex().flex_col().gap_3().child(cover_el).child(info))
                    .child(div().flex_1().min_w_0().flex().flex_col().gap_2().child(close).child(picker)),
            )
        } else {
            panel
                .child(close)
                .child(
                    div()
                        .flex()
                        .gap_5()
                        .when(wide, |d| d.items_end())
                        .when(!wide, |d| d.flex_col().items_center())
                        .child(cover_el)
                        .child(info),
                )
                .child(picker)
        };

        div()
            .id("sheet-backdrop")
            .absolute()
            .inset_0()
            .flex()
            .when(wide, |d| d.items_center().justify_center())
            .when(!wide, |d| d.items_end())
            .bg(gpui::rgba(0x000000aa))
            .on_click(cx.listener(|this, _, _, cx| {
                this.sheet = None;
                cx.notify();
            }))
            .child(panel)
            .into_any_element()
    }

    fn render_toast(&self, wide: bool, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let toast = self.state.read(cx).toast.clone()?;
        let insets = window.insets().safe_area;
        let color = if toast.error { theme::DANGER } else { theme::SUCCESS };
        let bottom = if wide || self.player.is_some() { px(24.) } else { px(88.) } + insets.bottom;
        Some(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(bottom)
                .flex()
                .justify_center()
                .px_4()
                .child(
                    div()
                        .id("toast")
                        .max_w(px(480.))
                        .flex()
                        .items_center()
                        .gap_3()
                        .px_4()
                        .py_3()
                        .rounded(theme::RADIUS)
                        .bg(c(theme::SURFACE_HIGH))
                        .border_1()
                        .border_color(theme::alpha(color, 0.5))
                        .shadow_lg()
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| this.state.update(cx, |s, cx| s.dismiss_toast(cx))))
                        .child(ui::icon(if toast.error { Icon::Alert } else { Icon::Check }, px(18.), c(color)))
                        .child(div().text_size(px(14.)).child(toast.message)),
                )
                .into_any_element(),
        )
    }
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let wide = window.viewport_size().width >= theme::WIDE;
        let root = div().size_full().relative().font_family(FONT_FAMILY).bg(c(theme::BG)).text_color(c(theme::TEXT));
        let toast = self.render_toast(wide, window, cx);

        // A full screen view hides everything below it, so nothing below is
        // drawn: the player would otherwise lay out the library on every frame.
        let full_screen = (self.calibration.clone().map(|view| view.into_any_element()))
            .or_else(|| self.player.clone().map(|view| view.into_any_element()));
        if let Some(view) = full_screen {
            return root.child(view).children(toast);
        }

        let screen: AnyElement = match self.tab {
            Tab::Library => self.library.clone().into_any_element(),
            Tab::Discover => {
                self.discover.clone().map(|v| v.into_any_element()).unwrap_or_else(|| div().into_any_element())
            }
            Tab::Settings => {
                self.settings.clone().map(|v| v.into_any_element()).unwrap_or_else(|| div().into_any_element())
            }
        };

        let shell = div()
            .size_full()
            .flex()
            .when(!wide, |d| d.flex_col())
            .when(wide, |d| d.child(self.render_nav(true, window, cx)))
            .child(div().flex_1().min_h_0().min_w_0().overflow_hidden().child(screen))
            .when(!wide, |d| d.child(self.render_nav(false, window, cx)));

        let sheet = self.sheet.as_ref().map(|sheet| self.render_sheet(sheet, wide, window, cx));
        root.child(shell).children(sheet).children(toast)
    }
}
