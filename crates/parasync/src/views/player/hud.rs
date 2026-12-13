//! Score display, hit feedback and the results card.

use super::{Close, PlayerView, Restart};
use crate::assets::Icon;
use crate::i18n::{t, t_count, t_with};
use crate::theme::{self, c};
use crate::ui::{self, button, chip};
use gpui::{div, prelude::*, px, Context, Div, FontWeight};
use parasync_core::scoring::{rank, Grade, Stats};

/// How long a judgement stays on screen, in seconds.
const JUDGEMENT_SECONDS: f32 = 0.6;

fn grade_label(grade: Grade) -> gpui::SharedString {
    match grade {
        Grade::Perfect => t("grade.perfect"),
        Grade::Great => t("grade.great"),
        Grade::Good => t("grade.good"),
        Grade::Miss => t("grade.miss"),
    }
}

fn grade_color(grade: Grade) -> u32 {
    match grade {
        Grade::Perfect => theme::CYAN,
        Grade::Great => theme::SUCCESS,
        Grade::Good => theme::WARNING,
        Grade::Miss => theme::DANGER,
    }
}

fn percent(accuracy: f64) -> String {
    format!("{:.1}%", accuracy * 100.)
}

impl PlayerView {
    /// Score, combo and practice badges, top right of the highway.
    pub(super) fn render_hud(&self) -> Div {
        let Some(session) = &self.session else {
            return div();
        };
        let speed = session.audio.speed();
        let practice = session.judge().is_some() && !session.is_ranked();
        let badges = div()
            .flex()
            .justify_end()
            .gap_1()
            .when(speed != 1.0, |d| {
                d.child(chip(
                    t_with("player.speed_badge", &[("percent", &format!("{:.0}", speed * 100.))]),
                    theme::WARNING,
                ))
            })
            .when(practice, |d| d.child(chip(t("player.practice"), theme::TEXT_MUTED)));

        let score = session.judge().map(|judge| {
            let stats = judge.stats();
            div()
                .flex()
                .flex_col()
                .items_end()
                .child(div().text_size(px(26.)).font_weight(FontWeight::BOLD).child(ui::format_score(stats.score)))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .text_size(px(12.))
                        .text_color(c(theme::TEXT_MUTED))
                        .child(percent(stats.accuracy()))
                        .when(stats.combo > 0, |d| d.child(t_with("player.combo", &[("count", &stats.combo)])))
                        .when(stats.multiplier() > 1, |d| {
                            d.child(
                                div()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(c(theme::ACCENT_2))
                                    .child(format!("\u{d7}{}", stats.multiplier())),
                            )
                        }),
                )
        });
        div().flex().flex_col().items_end().gap_1().children(score).child(badges)
    }

    /// The grade of the last pad hit, fading out.
    pub(super) fn render_judgement(&self) -> Option<Div> {
        let (grade, at) = self.last_grade?;
        let age = at.elapsed().as_secs_f32();
        if age > JUDGEMENT_SECONDS {
            return None;
        }
        let t = age / JUDGEMENT_SECONDS;
        Some(
            div().absolute().top(gpui::relative(0.3)).left_0().right_0().flex().justify_center().child(
                div()
                    .text_size(px(30. + 6. * (1. - t)))
                    .font_weight(FontWeight::EXTRA_BOLD)
                    .text_color(c(grade_color(grade)))
                    .opacity(1. - t * t)
                    .child(grade_label(grade)),
            ),
        )
    }

    /// Card shown when the song ends.
    pub(super) fn render_results(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let finish = self.finish.as_ref()?;
        let session = self.session.as_ref()?;
        let best = self.state.read(cx).records.best(&self.song.key, session.difficulty_name()).copied();

        let body = match &finish.stats {
            Some(stats) => score_summary(stats).into_any_element(),
            None => div()
                .text_size(px(14.))
                .text_color(c(theme::TEXT_MUTED))
                .child(t_count("results.notes_played", session.chart.notes.len()))
                .into_any_element(),
        };
        let note = match (finish.stats.is_some(), finish.saved, finish.new_best) {
            (_, true, true) => Some(chip(t("results.new_best"), theme::SUCCESS)),
            (true, false, _) => Some(chip(t("results.not_saved"), theme::TEXT_MUTED)),
            _ => None,
        };
        let best = best.filter(|_| !finish.new_best).map(|best| {
            div().text_size(px(12.)).text_color(c(theme::TEXT_FAINT)).child(t_with(
                "results.best",
                &[("score", &ui::format_score(best.score)), ("accuracy", &percent(best.accuracy))],
            ))
        });

        Some(
            div().absolute().inset_0().flex().items_center().justify_center().bg(theme::alpha(theme::BG, 0.75)).child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_4()
                    .p_6()
                    .min_w(px(300.))
                    .rounded(theme::RADIUS)
                    .bg(c(theme::SURFACE))
                    .border_1()
                    .border_color(c(theme::BORDER))
                    .child(div().text_size(px(22.)).font_weight(FontWeight::BOLD).child(t("results.title")))
                    .child(body)
                    .children(note)
                    .children(best)
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .child(
                                button("finish-back")
                                    .label(t("common.back"))
                                    .on_click(cx.listener(|this, _, w, cx| this.close(&Close, w, cx))),
                            )
                            .child(
                                button("finish-again")
                                    .label(t("results.play_again"))
                                    .icon(Icon::Restart)
                                    .primary()
                                    .on_click(cx.listener(|this, _, w, cx| this.restart(&Restart, w, cx))),
                            ),
                    ),
            ),
        )
    }
}

/// Rank, score and the count of each grade.
fn score_summary(stats: &Stats) -> Div {
    let accuracy = stats.accuracy();
    let counts = [
        (Grade::Perfect, stats.perfect),
        (Grade::Great, stats.great),
        (Grade::Good, stats.good),
        (Grade::Miss, stats.miss),
    ];
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap_3()
        .child(
            div()
                .flex()
                .items_center()
                .gap_4()
                .child(
                    div()
                        .text_size(px(56.))
                        .font_weight(FontWeight::EXTRA_BOLD)
                        .text_color(c(theme::ACCENT))
                        .child(rank(accuracy)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div().text_size(px(28.)).font_weight(FontWeight::BOLD).child(ui::format_score(stats.score)),
                        )
                        .child(div().text_size(px(13.)).text_color(c(theme::TEXT_MUTED)).child(t_with(
                            "results.summary",
                            &[("accuracy", &percent(accuracy)), ("combo", &stats.max_combo)],
                        ))),
                ),
        )
        .child(div().flex().gap_4().children(counts.into_iter().map(|(grade, count)| {
            div()
                .flex()
                .flex_col()
                .items_center()
                .child(
                    div()
                        .text_size(px(18.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(c(grade_color(grade)))
                        .child(count.to_string()),
                )
                .child(div().text_size(px(11.)).text_color(c(theme::TEXT_MUTED)).child(grade_label(grade)))
        })))
}
