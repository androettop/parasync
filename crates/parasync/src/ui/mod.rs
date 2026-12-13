//! Small reusable widgets.

pub mod text_input;

use crate::assets::Icon;
use crate::theme::{self, c};
use gpui::{
    div, img, prelude::*, px, svg, AnyElement, App, ClickEvent, Div, ElementId, Hsla, ObjectFit, Pixels, Rgba,
    SharedString, Stateful, Window,
};
use std::path::PathBuf;

pub fn icon(icon: Icon, size: Pixels, color: impl Into<Hsla>) -> impl IntoElement {
    svg().path(icon.path()).size(size).flex_none().text_color(color.into())
}

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Variant {
    /// Gradient call to action.
    Primary,
    /// Neutral filled button.
    Secondary,
    /// Text only.
    Ghost,
    /// Destructive action.
    Danger,
}

#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: Option<SharedString>,
    icon: Option<Icon>,
    variant: Variant,
    disabled: bool,
    compact: bool,
    on_click: Option<ClickHandler>,
}

pub fn button(id: impl Into<ElementId>) -> Button {
    Button {
        id: id.into(),
        label: None,
        icon: None,
        variant: Variant::Secondary,
        disabled: false,
        compact: false,
        on_click: None,
    }
}

impl Button {
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    pub fn variant(mut self, variant: Variant) -> Self {
        self.variant = variant;
        self
    }
    pub fn primary(self) -> Self {
        self.variant(Variant::Primary)
    }
    pub fn ghost(self) -> Self {
        self.variant(Variant::Ghost)
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }
}

impl RenderOnce for Button {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (fg, bg, hover): (Rgba, Option<Rgba>, Rgba) = match self.variant {
            Variant::Primary => (c(0xffffff), None, c(0xffffff)),
            Variant::Secondary => (c(theme::TEXT), Some(c(theme::SURFACE_HIGH)), c(theme::SURFACE_HOVER)),
            Variant::Ghost => (c(theme::TEXT_MUTED), None, theme::alpha(0xffffff, 0.06)),
            Variant::Danger => (c(0xffffff), Some(c(theme::DANGER)), c(0xdc2626)),
        };
        let icon_only = self.label.is_none();
        let height = if self.compact { px(36.) } else { px(44.) };
        let mut el = div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap_2()
            .h(height)
            .rounded(theme::RADIUS_SM)
            .text_color(fg)
            .text_size(if self.compact { px(13.) } else { px(15.) })
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .when(icon_only, |d| d.w(height))
            .when(!icon_only, |d| d.px(if self.compact { px(12.) } else { px(18.) }))
            .when_some(bg, |d, bg| d.bg(bg))
            .when(self.variant == Variant::Primary, |d| d.bg(theme::accent_gradient()))
            .when_some(self.icon, |d, i| d.child(icon(i, if self.compact { px(16.) } else { px(18.) }, fg)))
            .when_some(self.label, |d, l| d.child(l));
        if self.disabled {
            el = el.opacity(0.4);
        } else {
            el = el.cursor_pointer();
            el = match self.variant {
                Variant::Primary => el.hover(|s| s.opacity(0.9)).active(|s| s.opacity(0.75)),
                _ => el.hover(move |s| s.bg(hover)).active(|s| s.opacity(0.8)),
            };
            if let Some(handler) = self.on_click {
                el = el.on_click(handler);
            }
        }
        el
    }
}

/// Small rounded label.
pub fn chip(label: impl Into<SharedString>, color: u32) -> Div {
    div()
        .flex_none()
        .px(px(8.))
        .py(px(2.))
        .rounded(px(6.))
        .bg(theme::alpha(color, 0.16))
        .text_color(c(color))
        .text_size(px(11.))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .child(label.into())
}

/// Square cover art with a gradient placeholder.
pub fn cover(path: Option<PathBuf>, size: Pixels, seed: &str) -> AnyElement {
    let hue = (crate::state::hash(seed) % 360) as f32 / 360.;
    let placeholder = move || {
        div()
            .size(size)
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme::RADIUS_SM)
            .bg(gpui::linear_gradient(
                135.,
                gpui::linear_color_stop(gpui::hsla(hue, 0.6, 0.35, 1.), 0.),
                gpui::linear_color_stop(gpui::hsla((hue + 0.15) % 1., 0.7, 0.18, 1.), 1.),
            ))
            .child(icon(Icon::Music, size * 0.35, theme::white(0.5)))
    };
    match path {
        Some(path) => div()
            .size(size)
            .flex_none()
            .rounded(theme::RADIUS_SM)
            .overflow_hidden()
            .child(
                img(path)
                    .size(size)
                    .rounded(theme::RADIUS_SM)
                    .object_fit(ObjectFit::Cover)
                    .with_fallback(move || placeholder().into_any_element()),
            )
            .into_any_element(),
        None => placeholder().into_any_element(),
    }
}

/// iOS-like switch.
pub fn toggle(id: impl Into<ElementId>, on: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .w(px(46.))
        .h(px(28.))
        .p(px(3.))
        .rounded_full()
        .cursor_pointer()
        .flex()
        .when(on, |d| d.justify_end().bg(theme::accent_gradient()))
        .when(!on, |d| d.bg(c(theme::SURFACE_HOVER)))
        .child(div().size(px(22.)).rounded_full().bg(c(0xffffff)))
}

/// Card container used by settings sections.
pub fn card() -> Div {
    div()
        .flex()
        .flex_col()
        .w_full()
        .rounded(theme::RADIUS)
        .bg(c(theme::SURFACE))
        .border_1()
        .border_color(c(theme::BORDER))
}

pub fn section_title(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .font_weight(gpui::FontWeight::BOLD)
        .text_color(c(theme::TEXT_MUTED))
        .child(text.into().to_uppercase())
}

/// Icon + message + optional action, for empty screens.
pub fn empty_state(icon_name: Icon, title: impl Into<SharedString>, body: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_3()
        .py(px(48.))
        .px_6()
        .text_center()
        .child(
            div()
                .size(px(72.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(theme::alpha(theme::ACCENT, 0.15))
                .child(icon(icon_name, px(32.), c(theme::ACCENT))),
        )
        .child(
            div().text_size(px(18.)).font_weight(gpui::FontWeight::BOLD).text_color(c(theme::TEXT)).child(title.into()),
        )
        .child(div().max_w(px(360.)).text_size(px(14.)).text_color(c(theme::TEXT_MUTED)).child(body.into()))
}

/// Labelled row of a settings card.
pub fn setting_row(label: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .px_4()
        .py_2()
        .min_h(px(56.))
        // Long labels wrap; the control on the right keeps its size.
        .child(div().flex_1().min_w_0().text_size(px(15.)).child(label.into()))
}

/// Line between the rows of a card.
pub fn divider() -> Div {
    div().h(px(1.)).mx_4().bg(c(theme::BORDER))
}

/// `[-] value [+]` control.
pub fn stepper(
    id: &str,
    value: impl Into<SharedString>,
    decrease: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    increase: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .child(button(SharedString::from(format!("{id}-dec"))).icon(Icon::Minus).compact().on_click(decrease))
        .child(
            div()
                .w(px(68.))
                .flex()
                .justify_center()
                .text_size(px(14.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(value.into()),
        )
        .child(button(SharedString::from(format!("{id}-inc"))).icon(Icon::Plus).compact().on_click(increase))
}

/// Thin progress bar.
pub fn progress_bar(fraction: Option<f32>) -> Div {
    let fraction = fraction.unwrap_or(0.15).clamp(0., 1.);
    div()
        .w_full()
        .h(px(4.))
        .rounded_full()
        .bg(c(theme::SURFACE_HOVER))
        .child(div().h_full().w(gpui::relative(fraction)).rounded_full().bg(theme::accent_gradient()))
}

pub fn format_time(seconds: f64) -> String {
    let s = seconds.max(0.).round() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// `1234567` as `1,234,567`.
pub fn format_score(score: u64) -> String {
    let digits = score.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn scores_have_thousands_separators() {
        assert_eq!(super::format_score(0), "0");
        assert_eq!(super::format_score(999), "999");
        assert_eq!(super::format_score(1000), "1,000");
        assert_eq!(super::format_score(1234567), "1,234,567");
    }
}
