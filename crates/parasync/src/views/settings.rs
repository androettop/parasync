//! Song server, gameplay, MIDI kit, lane order and library settings.

use crate::assets::Icon;
use crate::i18n::{error, t, LANGUAGES};
use crate::state::AppState;
use crate::theme::{self, c};
use crate::ui::text_input::{InputEvent, TextInput};
use crate::ui::{self, button, card, divider, section_title, setting_row, stepper, toggle};
use crate::views::midi_map::MidiMapEditor;
use gpui::{div, prelude::*, px, AnyElement, Context, Entity, ScrollHandle, SharedString, Subscription, Window};
use parasync_core::instruments;
use parasync_core::settings::{Settings, SourceMode, OFFSET_STEP};

const GUIDE_URL: &str = "https://gist.github.com/androettop/14209d11f2c3f0d16d19774c0c16f90e";

pub struct SettingsView {
    state: Entity<AppState>,
    server_name: Entity<TextInput>,
    server_domain: Entity<TextInput>,
    custom_yaml: Entity<TextInput>,
    source_mode: SourceMode,
    show_all_lanes: bool,
    midi_map: Entity<MidiMapEditor>,
    /// Kept here so the position survives while a full screen view covers this one.
    scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

pub enum SettingsEvent {
    /// Open the latency calibration.
    Calibrate,
}

impl gpui::EventEmitter<SettingsEvent> for SettingsView {}

impl SettingsView {
    pub fn new(state: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        let settings = state.read(cx).settings.clone();
        let server_name = cx.new(|cx| {
            let mut input = TextInput::new(|| t("settings.server_name_placeholder"), cx);
            input.set_text(settings.server_name.clone(), cx);
            input
        });
        let server_domain = cx.new(|cx| {
            let mut input = TextInput::new(|| "sampleapi.com".into(), cx);
            input.set_text(settings.server_domain.clone(), cx);
            input
        });
        let custom_yaml = cx.new(|cx| {
            let mut input = TextInput::new(
                || "display_name: My server\nname: my-server\nsearch_url: ~'https://\u{2026}'".into(),
                cx,
            )
            .multiline()
            .monospace();
            input.set_text(settings.custom_yaml.clone(), cx);
            input
        });
        let midi_map = cx.new(|cx| MidiMapEditor::new(state.clone(), None, cx));
        let mut subscriptions = vec![cx.observe(&state, |_, _, cx| cx.notify())];
        for input in [&server_name, &server_domain, &custom_yaml] {
            subscriptions.push(cx.subscribe(input, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Submit) {
                    this.save_server(cx);
                }
                cx.notify();
            }));
        }
        Self {
            scroll: ScrollHandle::new(),
            state,
            server_name,
            server_domain,
            custom_yaml,
            source_mode: settings.source_mode,
            show_all_lanes: false,
            midi_map,
            _subscriptions: subscriptions,
        }
    }

    /// The server settings as typed, before saving.
    fn draft(&self, cx: &Context<Self>) -> Settings {
        let mut settings = self.state.read(cx).settings.clone();
        settings.source_mode = self.source_mode;
        settings.server_name = self.server_name.read(cx).text().trim().to_string();
        settings.server_domain = self
            .server_domain
            .read(cx)
            .text()
            .trim()
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_end_matches('/')
            .to_string();
        settings.custom_yaml = self.custom_yaml.read(cx).text().to_string();
        settings
    }

    fn save_server(&mut self, cx: &mut Context<Self>) {
        let draft = self.draft(cx);
        if let Err(err) = draft.repo_config() {
            self.state.update(cx, |s, cx| s.show_error(error("toast.check_server", &err), cx));
            return;
        }
        self.state.update(cx, |s, cx| {
            s.update_settings(cx, |settings| {
                settings.source_mode = draft.source_mode;
                settings.server_name = draft.server_name.clone();
                settings.server_domain = draft.server_domain.clone();
                settings.custom_yaml = draft.custom_yaml.clone();
            });
            let message = if draft.repo_yaml().is_some() { t("toast.server_saved") } else { t("toast.server_removed") };
            s.show_message(message, cx);
        });
    }

    fn update(&self, cx: &mut Context<Self>, f: impl FnOnce(&mut Settings)) {
        self.state.update(cx, |s, cx| s.update_settings(cx, f));
    }

    fn server_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let draft = self.draft(cx);
        let saved = self.state.read(cx).settings.clone();
        let dirty = draft.source_mode != saved.source_mode
            || draft.server_name != saved.server_name
            || draft.server_domain != saved.server_domain
            || draft.custom_yaml != saved.custom_yaml;
        let validation = draft.repo_config().err().map(|e| format!("{e:#}"));

        let tab = |id: &'static str, label: SharedString, mode: SourceMode, cx: &mut Context<Self>| {
            let selected = self.source_mode == mode;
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
                    this.source_mode = mode;
                    cx.notify();
                }))
        };

        let fields = match self.source_mode {
            SourceMode::Compatible => div()
                .flex()
                .flex_col()
                .gap_3()
                .child(field(t("settings.server_name"), self.server_name.clone().into_any_element()))
                .child(field(t("settings.server_domain"), self.server_domain.clone().into_any_element()))
                .child(hint(t("settings.server_domain_hint"))),
            SourceMode::Custom => div()
                .flex()
                .flex_col()
                .gap_3()
                .child(field(t("settings.yaml"), self.custom_yaml.clone().into_any_element()))
                .child(
                    div()
                        .id("yaml-guide")
                        .flex()
                        .items_center()
                        .gap_1()
                        .cursor_pointer()
                        .text_size(px(13.))
                        .text_color(c(theme::ACCENT))
                        .child(t("settings.yaml_guide"))
                        .child(ui::icon(Icon::ChevronRight, px(14.), c(theme::ACCENT)))
                        .on_click(|_, _, cx| crate::platform::open_url(cx, GUIDE_URL)),
                ),
        };

        card()
            .p_4()
            .gap_4()
            .child(
                div()
                    .flex()
                    .p(px(4.))
                    .gap_1()
                    .rounded(theme::RADIUS_SM)
                    .bg(c(theme::BG))
                    .child(tab("mode-compatible", t("settings.mode_standard"), SourceMode::Compatible, cx))
                    .child(tab("mode-custom", t("settings.mode_custom"), SourceMode::Custom, cx)),
            )
            .child(fields)
            .when_some(validation.filter(|_| dirty), |d, err| {
                d.child(
                    div()
                        .flex()
                        .gap_2()
                        .items_start()
                        .text_size(px(12.))
                        .text_color(c(theme::WARNING))
                        .child(ui::icon(Icon::Alert, px(14.), c(theme::WARNING)))
                        .child(div().flex_1().child(err)),
                )
            })
            .child(
                div().flex().justify_end().child(
                    button("server-save")
                        .icon(Icon::Check)
                        .label(t("settings.save_server"))
                        .primary()
                        .compact()
                        .disabled(!dirty)
                        .on_click(cx.listener(|this, _, _, cx| this.save_server(cx))),
                ),
            )
    }

    fn gameplay_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let s = self.state.read(cx).settings.clone();
        card()
            .child(self.stepper(
                "speed",
                t("settings.note_speed"),
                format!("{:.2}\u{d7}", s.note_speed),
                |s| s.note_speed = (s.note_speed - 0.1).max(0.5),
                |s| s.note_speed = (s.note_speed + 0.1).min(3.0),
                cx,
            ))
            .child(divider())
            .child(self.stepper(
                "video-offset",
                t("settings.video_offset"),
                format!("{:+} ms", s.video_offset_ms),
                |s| s.nudge_video_offset(-OFFSET_STEP),
                |s| s.nudge_video_offset(OFFSET_STEP),
                cx,
            ))
            .child(divider())
            .child(self.stepper(
                "input-offset",
                t("settings.input_offset"),
                format!("{:+} ms", s.input_offset_ms),
                |s| s.nudge_input_offset(-OFFSET_STEP),
                |s| s.nudge_input_offset(OFFSET_STEP),
                cx,
            ))
            .child(divider())
            .child(setting_row(t("settings.calibrate_hint")).child(
                button("calibrate").label(t("settings.calibrate")).compact().on_click(cx.listener(|_, _, _, cx| {
                    cx.emit(SettingsEvent::Calibrate);
                })),
            ))
            .child(divider())
            .child(self.stepper(
                "lead-in",
                t("settings.count_in"),
                format!("{:.0} s", s.lead_in_seconds),
                |s| s.lead_in_seconds = (s.lead_in_seconds - 1.).max(0.),
                |s| s.lead_in_seconds = (s.lead_in_seconds + 1.).min(8.),
                cx,
            ))
            .child(divider())
            .child(self.switch(
                "perspective",
                t("settings.perspective"),
                s.perspective,
                |s| s.perspective = !s.perspective,
                cx,
            ))
            .child(divider())
            .child(self.switch(
                "beat-lines",
                t("settings.beat_lines"),
                s.beat_lines,
                |s| s.beat_lines = !s.beat_lines,
                cx,
            ))
            .child(divider())
            .child(self.switch(
                "effects",
                t("settings.hit_effects"),
                s.hit_effects,
                |s| s.hit_effects = !s.hit_effects,
                cx,
            ))
            .child(divider())
            .child(self.switch("mute", t("settings.mute_drums"), s.mute_drums, |s| s.mute_drums = !s.mute_drums, cx))
    }

    fn language_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self.state.read(cx).settings.language.clone();
        let system = (None, t("settings.language_system"));
        let languages =
            LANGUAGES.iter().map(|(code, _, name)| (Some(code.to_string()), SharedString::new_static(name)));
        let options = std::iter::once(system).chain(languages).enumerate().map(|(i, (code, name))| {
            button(("language", i)).label(name).compact().when(current == code, |b| b.primary()).on_click(cx.listener(
                move |this, _, _, cx| {
                    let code = code.clone();
                    this.update(cx, move |s| s.language = code);
                },
            ))
        });
        card().child(div().flex().flex_wrap().gap_2().p_3().children(options))
    }

    fn lanes_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let preferred = self.state.read(cx).settings.lane_order.clone();
        let order = instruments::complete_order(&preferred);
        let total = order.len();
        let visible = if self.show_all_lanes { total } else { total.min(12) };
        let rows = order.iter().take(visible).enumerate().map(|(i, class)| {
            let inst = instruments::lookup(class);
            let up = (i > 0).then(|| order[i - 1].clone());
            let down = order.get(i + 1).cloned();
            let class = class.clone();
            div()
                .flex()
                .items_center()
                .gap_3()
                .px_4()
                .py(px(6.))
                .when(i > 0, |d| d.border_t_1().border_color(c(theme::BORDER)))
                .child(div().w(px(20.)).text_size(px(12.)).text_color(c(theme::TEXT_FAINT)).child(format!("{}", i + 1)))
                .child(div().size(px(12.)).rounded_full().bg(c(inst.color)))
                .child(div().flex_1().text_size(px(14.)).child(crate::i18n::instrument(&class)))
                .child(lane_move(SharedString::from(format!("up-{class}")), Icon::ChevronUp, up.clone(), &class, cx))
                .child(lane_move(SharedString::from(format!("down-{class}")), Icon::ChevronDown, down, &class, cx))
        });
        card().child(div().px_4().pt_3().pb_2().child(hint(t("settings.lanes_hint")))).children(rows).child(
            div()
                .flex()
                .justify_between()
                .px_2()
                .py_2()
                .border_t_1()
                .border_color(c(theme::BORDER))
                .child(
                    button("lanes-more")
                        .ghost()
                        .compact()
                        .label(if self.show_all_lanes {
                            t("common.show_fewer")
                        } else {
                            t("common.show_all_instruments")
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.show_all_lanes = !this.show_all_lanes;
                            cx.notify();
                        })),
                )
                .child(
                    button("lanes-reset")
                        .ghost()
                        .compact()
                        .icon(Icon::Restart)
                        .label(t("common.reset"))
                        .disabled(preferred.is_empty())
                        .on_click(cx.listener(|this, _, _, cx| this.update(cx, |s| s.lane_order.clear()))),
                ),
        )
    }

    fn library_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let dir = self.state.read(cx).songs_dir();
        card()
            .child(
                setting_row(t("settings.library_folder")).child(
                    div()
                        .max_w(px(260.))
                        .text_size(px(12.))
                        .text_color(c(theme::TEXT_MUTED))
                        .truncate()
                        .child(dir.display().to_string()),
                ),
            )
            .child(divider())
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .p_3()
                    .child(
                        button("settings-import")
                            .icon(Icon::Import)
                            .label(t("library.import_zip"))
                            .compact()
                            .on_click(cx.listener(|this, _, _, cx| this.state.update(cx, |s, cx| s.import_songs(cx)))),
                    )
                    .when(cfg!(not(target_os = "android")), |d| {
                        d.child(
                            button("settings-folder")
                                .icon(Icon::Folder)
                                .label(t("settings.change_folder"))
                                .compact()
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.state.update(cx, |s, cx| s.choose_songs_dir(cx))),
                                ),
                        )
                    })
                    .child(
                        button("settings-rescan")
                            .icon(Icon::Refresh)
                            .label(t("settings.rescan"))
                            .compact()
                            .on_click(cx.listener(|this, _, _, cx| this.state.update(cx, |s, cx| s.rescan(cx)))),
                    ),
            )
    }

    fn stepper(
        &self,
        id: &'static str,
        label: SharedString,
        value: String,
        dec: fn(&mut Settings),
        inc: fn(&mut Settings),
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        setting_row(label).child(stepper(
            id,
            value,
            cx.listener(move |this, _, _, cx| this.update(cx, dec)),
            cx.listener(move |this, _, _, cx| this.update(cx, inc)),
        ))
    }

    fn switch(
        &self,
        id: &'static str,
        label: SharedString,
        on: bool,
        flip: fn(&mut Settings),
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        setting_row(label).child(toggle(id, on).on_click(cx.listener(move |this, _, _, cx| this.update(cx, flip))))
    }
}

fn lane_move(
    id: SharedString,
    icon: Icon,
    other: Option<String>,
    class: &str,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let class = class.to_string();
    button(id)
        .icon(icon)
        .ghost()
        .compact()
        .disabled(other.is_none())
        .on_click(cx.listener(move |this, _, _, cx| {
            if let Some(other) = &other {
                let (class, other) = (class.clone(), other.clone());
                this.update(cx, move |s| s.lane_order = instruments::swap_lanes(&s.lane_order, &class, &other));
            }
        }))
        .into_any_element()
}

fn field(label: SharedString, input: AnyElement) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(div().text_size(px(13.)).text_color(c(theme::TEXT_MUTED)).child(label))
        .child(input)
}

fn hint(text: SharedString) -> gpui::Div {
    div().text_size(px(12.)).text_color(c(theme::TEXT_FAINT)).child(text)
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let insets = window.insets().safe_area;
        div().size_full().pt(insets.top).child(
            div().id("settings-scroll").size_full().overflow_y_scroll().track_scroll(&self.scroll).child(
                div()
                    .w_full()
                    .flex()
                    .justify_center()
                    .px(px(16.) + insets.left.max(insets.right))
                    .pt(px(20.))
                    .pb(px(40.))
                    .child(
                        div()
                            .w_full()
                            .max_w(px(640.))
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(
                                div()
                                    .text_size(px(26.))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .pb_2()
                                    .child(t("tab.settings")),
                            )
                            .child(section_title(t("settings.song_server")))
                            .child(self.server_section(cx))
                            .child(div().h(px(8.)))
                            .child(section_title(t("settings.language")))
                            .child(self.language_section(cx))
                            .child(div().h(px(8.)))
                            .child(section_title(t("settings.gameplay")))
                            .child(self.gameplay_section(cx))
                            .child(div().h(px(8.)))
                            .child(section_title(t("common.midi_kit")))
                            .child(card().child(self.midi_map.clone()))
                            .child(div().h(px(8.)))
                            .child(section_title(t("common.lane_order")))
                            .child(self.lanes_section(cx))
                            .child(div().h(px(8.)))
                            .child(section_title(t("tab.library")))
                            .child(self.library_section(cx))
                            .child(div().h(px(8.)))
                            .child(section_title(t("settings.debug")))
                            .child(card().child(self.switch(
                                "debug-overlay",
                                t("settings.debug_overlay"),
                                self.state.read(cx).settings.debug_overlay,
                                |s| s.debug_overlay = !s.debug_overlay,
                                cx,
                            )))
                            .child(
                                div()
                                    .pt_6()
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .gap_1()
                                    .text_size(px(12.))
                                    .text_color(c(theme::TEXT_FAINT))
                                    .child(format!("ParaSync {}", env!("CARGO_PKG_VERSION")))
                                    .child(t("settings.footer")),
                            ),
                    ),
            ),
        )
    }
}
