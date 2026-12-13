//! Note highway, painted directly with GPU primitives every frame.
//!
//! Every shape on the highway is a path, painted before anything else so the
//! renderer can draw them all in one pass: each run of paths costs a full
//! screen multisampled pass, which is what slows down mobile GPUs. Text and
//! hit effects come afterwards, and nothing uses blurred shadows.

use crate::assets::FONT_FAMILY;
use crate::theme;
use gpui::{
    canvas, fill, font, point, px, quad, size, App, Background, BorderStyle, Bounds, ContentMask, Corners, Hsla,
    IntoElement, PathBuilder, Pixels, Point, Styled, TextAlign, TextRun, Window,
};
use parasync_core::chart::{Chart, Note, KICK_LANE};
use parasync_core::instruments::Shape;
use parasync_core::scoring::{Judge, NoteState};
use super::debug::HighwayStats;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

/// Seconds a note takes from the top of the highway to the hit line at speed 1.
const BASE_LOOKAHEAD: f64 = 1.6;
/// How long hit effects last.
const EFFECT_SECONDS: f64 = 0.4;
/// Perspective strength (far end width = 1 / (1 + K)).
const PERSPECTIVE: f32 = 1.75;
/// Kick notes are bars across the highway.
const KICK_COLOR: u32 = 0xa855f7;
/// Points per corner of the rounded note shapes.
const CORNER_STEPS: usize = 8;

#[derive(Clone)]
pub struct HighwayFrame {
    pub chart: Arc<Chart>,
    /// Chart time in seconds.
    pub time: f64,
    pub speed: f32,
    pub perspective: bool,
    pub beat_lines: bool,
    pub effects: bool,
    /// Upper bound for the highway width at the hit line.
    pub max_width: f32,
    /// Hits from a MIDI kit. Without it every note plays itself.
    pub judge: Option<Arc<Judge>>,
    /// Filled in after painting, for the debug overlay.
    pub stats: Rc<Cell<HighwayStats>>,
}

pub fn highway(frame: HighwayFrame) -> impl IntoElement {
    canvas(|_, _, _| (), move |bounds, _, window, cx| {
        let start = std::time::Instant::now();
        paint(&frame, bounds, window, cx);
        frame.stats.set(HighwayStats { paint: start.elapsed(), ..Default::default() });
    })
    .size_full()
}

/// Maps chart space (lane position, depth) to screen space.
struct Geometry {
    center: f32,
    top: f32,
    hit: f32,
    bottom: f32,
    half_width: f32,
    lanes: usize,
    perspective: bool,
    lookahead: f64,
    min_z: f32,
}

impl Geometry {
    fn new(frame: &HighwayFrame, bounds: Bounds<Pixels>) -> Self {
        let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let lanes = frame.chart.lanes.len().max(1);
        let receptor_zone = (h * 0.15).clamp(80., 140.);
        let half_width = (w * 0.47).min(lanes.max(4) as f32 * 50. + 40.).min(440.).min(frame.max_width / 2.);
        let mut geo = Self {
            center: f32::from(bounds.origin.x) + w / 2.,
            top: f32::from(bounds.origin.y),
            hit: f32::from(bounds.origin.y) + h - receptor_zone,
            bottom: f32::from(bounds.origin.y) + h,
            half_width,
            lanes,
            perspective: frame.perspective,
            lookahead: BASE_LOOKAHEAD / frame.speed.clamp(0.25, 4.) as f64,
            min_z: 0.,
        };
        // Depth at the bottom edge of the screen.
        geo.min_z = (-1..=40).map(|i| -(i as f32) * 0.01).find(|z| geo.y(*z) >= geo.bottom).unwrap_or(-0.4);
        geo
    }

    fn scale(&self, z: f32) -> f32 {
        if self.perspective {
            1. / (1. + PERSPECTIVE * z)
        } else {
            1.
        }
    }

    fn y(&self, z: f32) -> f32 {
        let travel = self.hit - self.top;
        if self.perspective {
            let far = self.scale(1.);
            self.hit - travel * (1. - self.scale(z)) / (1. - far)
        } else {
            self.hit - travel * z
        }
    }

    /// `u` goes from -1 (left edge) to 1 (right edge).
    fn x(&self, u: f32, z: f32) -> f32 {
        self.center + u * self.half_width * self.scale(z)
    }

    fn lane_u(&self, lane: usize) -> f32 {
        -1. + (2 * lane + 1) as f32 / self.lanes as f32
    }

    fn lane_width(&self, z: f32) -> f32 {
        2. * self.half_width * self.scale(z) / self.lanes as f32
    }

    fn depth(&self, note_time: f64, now: f64) -> f32 {
        ((note_time - now) / self.lookahead) as f32
    }

    fn point(&self, u: f32, z: f32) -> Point<Pixels> {
        point(px(self.x(u, z)), px(self.y(z)))
    }

    /// Depth covered by one pixel at the hit line.
    fn depth_per_pixel(&self) -> f32 {
        let step = 0.01;
        step / (self.y(0.) - self.y(step))
    }

    /// Rounded rectangle lying on the highway, centred at `(u, z)` with half extents `hu, hz` and
    /// corner radii `ru, rz`. Equal extents and radii give an ellipse.
    fn rounded(&self, u: f32, z: f32, hu: f32, hz: f32, ru: f32, rz: f32) -> [Point<Pixels>; 4 * CORNER_STEPS] {
        let (ru, rz) = (ru.min(hu), rz.min(hz));
        let corners = [(hu - ru, -(hz - rz)), (hu - ru, hz - rz), (-(hu - ru), hz - rz), (-(hu - ru), -(hz - rz))];
        std::array::from_fn(|i| {
            let (corner, step) = (i / CORNER_STEPS, i % CORNER_STEPS);
            let angle = (corner as f32 + step as f32 / (CORNER_STEPS - 1) as f32) * std::f32::consts::FRAC_PI_2
                - std::f32::consts::FRAC_PI_2;
            let (cu, cz) = corners[corner];
            self.point(u + cu + ru * angle.cos(), z + cz + rz * angle.sin())
        })
    }

    /// Outline of a drum or cymbal pad lying at depth `z`, as big as its receptor times `k`.
    fn pad(&self, shape: Shape, u: f32, z: f32, k: f32) -> [Point<Pixels>; 4 * CORNER_STEPS] {
        let lane_w = self.lane_width(0.);
        let (u_px, z_px) = (1. / self.half_width, self.depth_per_pixel());
        let (half_w, half_h, radius) = match shape {
            Shape::Drum | Shape::Kick => {
                let w = lane_w * 0.84;
                let h = (w * 0.34).clamp(10., 26.);
                (w / 2., h / 2., h * 0.35)
            }
            Shape::Cymbal | Shape::Percussion => {
                let r = (lane_w * 0.32).min(29.);
                (r, r, r)
            }
        };
        let (w, h, r) = (half_w * k, half_h * k, radius * k);
        self.rounded(u, z, w * u_px, h * z_px, r * u_px, r * z_px)
    }

    /// Quadrilateral between `u0..u1` and depths `z0..z1`.
    fn strip(&self, u0: f32, u1: f32, z0: f32, z1: f32) -> [Point<Pixels>; 4] {
        [self.point(u0, z0), self.point(u1, z0), self.point(u1, z1), self.point(u0, z1)]
    }
}

fn polygon(window: &mut Window, points: &[Point<Pixels>], color: impl Into<Background>) {
    paint_shape(window, PathBuilder::fill(), points, color);
}

fn outline(window: &mut Window, points: &[Point<Pixels>], width: f32, color: Hsla) {
    paint_shape(window, PathBuilder::stroke(px(width)), points, color);
}

fn paint_shape(window: &mut Window, mut builder: PathBuilder, points: &[Point<Pixels>], color: impl Into<Background>) {
    builder.add_polygon(points, true);
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

fn color(hex: u32, a: f32) -> Hsla {
    theme::hex_hsla(hex, a)
}

fn lighten(c: Hsla, amount: f32) -> Hsla {
    Hsla { l: (c.l + amount).min(0.95), ..c }
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> [Point<Pixels>; 4] {
    [point(px(x), px(y)), point(px(x + w), px(y)), point(px(x + w), px(y + h)), point(px(x), px(y + h))]
}

fn centered(cx: f32, cy: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(cx - w / 2.), px(cy - h / 2.)), size(px(w), px(h)))
}

/// Deterministic pseudo random number in 0..1 for particle directions.
fn noise(seed: f64, i: u32) -> f32 {
    let x =
        ((seed * 1000.).to_bits() ^ (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    ((x >> 40) as f32) / (1u64 << 24) as f32
}

fn paint(frame: &HighwayFrame, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let geo = Geometry::new(frame, bounds);
    let chart = &frame.chart;
    let now = frame.time;
    let lanes = geo.lanes;

    // Highway body.
    let body = geo.strip(-1., 1., geo.min_z, 1.);
    polygon(
        window,
        &body,
        gpui::linear_gradient(
            0.,
            gpui::linear_color_stop(color(0x0d0d18, 0.92), 0.),
            gpui::linear_color_stop(color(0x15152a, 0.55), 1.),
        ),
    );

    // Lane tints, alternating, plus a flash when a lane is hit.
    let hits = &recent_hits(frame, now);
    for lane in 0..lanes {
        let u0 = -1. + 2. * lane as f32 / lanes as f32;
        let u1 = u0 + 2. / lanes as f32;
        if lane % 2 == 1 {
            polygon(window, &geo.strip(u0, u1, geo.min_z, 1.), color(0xffffff, 0.018));
        }
        if frame.effects {
            let last_hit = hits.iter().rev().find(|n| n.lane as usize == lane);
            if let Some(note) = last_hit {
                let p = ((now - note.time) / EFFECT_SECONDS) as f32;
                let c = color(chart.lanes[lane].style.color, 0.32 * (1. - p).powi(2));
                let fade = Hsla { a: 0., ..c };
                polygon(
                    window,
                    &geo.strip(u0, u1, 0., 0.55),
                    gpui::linear_gradient(0., gpui::linear_color_stop(c, 0.), gpui::linear_color_stop(fade, 1.)),
                );
            }
        }
    }

    // Lane separators.
    for lane in 1..lanes {
        let u = -1. + 2. * lane as f32 / lanes as f32;
        let (a, b) = (geo.point(u, geo.min_z), geo.point(u, 1.));
        let w = px(0.6);
        polygon(
            window,
            &[point(a.x - w, a.y), point(a.x + w, a.y), point(b.x + w * 0.5, b.y), point(b.x - w * 0.5, b.y)],
            color(0xffffff, 0.07),
        );
    }

    // Glowing side rails.
    for side in [-1f32, 1.] {
        let (a, b) = (geo.point(side, geo.min_z), geo.point(side, 1.));
        let w = px(1.6);
        polygon(
            window,
            &[point(a.x - w, a.y), point(a.x + w, a.y), point(b.x + w * 0.4, b.y), point(b.x - w * 0.4, b.y)],
            gpui::linear_gradient(
                0.,
                gpui::linear_color_stop(color(theme::ACCENT, 0.9), 0.),
                gpui::linear_color_stop(color(theme::CYAN, 0.15), 1.),
            ),
        );
    }

    // Beat lines.
    if frame.beat_lines {
        for beat in chart.beats_between(now, now + geo.lookahead) {
            let z = geo.depth(beat.time, now);
            let (alpha, thickness) = match (beat.downbeat, beat.half) {
                (true, _) => (0.30, 2.0),
                (_, false) => (0.13, 1.2),
                _ => (0.05, 1.0),
            };
            let fade = (1. - z).clamp(0., 1.).min(z * 6.).clamp(0., 1.);
            let y = geo.y(z);
            let half = geo.half_width * geo.scale(z);
            let t = thickness * geo.scale(z).max(0.6);
            polygon(window, &rect(geo.center - half, y - t / 2., half * 2., t), color(0xffffff, alpha * fade));
        }
    }

    paint_hit_line(frame, &geo, hits, now, window);
    let pads = paint_receptors(frame, &geo, hits, now, window);

    // Notes, far to near so closer ones overlap. Notes entering at the far
    // end are clipped to the highway instead of poking out above it.
    let far = geo.y(1.);
    let clip = Bounds::from_corners(point(bounds.origin.x, px(far)), bounds.bottom_right());
    window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
        // Kick bars first, so they lie under the other notes.
        let visible = chart.note_range(now - 0.12, now + geo.lookahead * 1.02);
        for kicks in [true, false] {
            for index in visible.clone().rev() {
                let note = &chart.notes[index];
                if (note.lane == KICK_LANE) != kicks {
                    continue;
                }
                // Without a kit every note plays itself at the hit line.
                let state = match &frame.judge {
                    Some(judge) => judge.state(index),
                    None if note.time <= now => continue,
                    None => NoteState::Pending,
                };
                let alpha = match state {
                    NoteState::Pending => 1.,
                    NoteState::Missed | NoteState::Skipped => 0.3,
                    NoteState::Hit { .. } => continue,
                };
                paint_note(frame, &geo, note, now, alpha, window);
            }
        }
    });

    // Text and effects go in a layer of their own, above every path; painted
    // in between, they would split the paths into several passes.
    window.paint_layer(bounds, |window| {
        paint_labels(frame, &geo, &pads, window, cx);
        if frame.effects {
            for (i, note) in hits.iter().enumerate() {
                paint_hit_effect(chart, &geo, note, now, i as u32, window);
            }
        }

        // Fade notes in at the far end.
        let fade_h = (geo.hit - far) * 0.16;
        window.paint_quad(fill(
            Bounds::new(point(bounds.origin.x, px(far - 1.)), size(bounds.size.width, px(fade_h))),
            gpui::linear_gradient(
                180.,
                gpui::linear_color_stop(color(theme::BG, 1.), 0.),
                gpui::linear_color_stop(color(theme::BG, 0.), 1.),
            ),
        ));
    });
}

/// Notes played in the last [`EFFECT_SECONDS`], with `time` set to the moment
/// they were played: the note time, or the real hit time with a MIDI kit.
fn recent_hits(frame: &HighwayFrame, now: f64) -> Vec<Note> {
    let chart = &frame.chart;
    let Some(judge) = &frame.judge else {
        return chart.notes_between(now - EFFECT_SECONDS, now + 0.0001).to_vec();
    };
    // Hits can be early or late by up to the widest window.
    let slack = 0.5;
    chart
        .note_range(now - EFFECT_SECONDS - slack, now + slack)
        .filter_map(|i| match judge.state(i) {
            NoteState::Hit { offset, .. } => Some(Note { time: chart.notes[i].time + offset as f64, ..chart.notes[i] }),
            _ => None,
        })
        .filter(|n| n.time > now - EFFECT_SECONDS && n.time <= now)
        .collect()
}

fn paint_hit_line(frame: &HighwayFrame, geo: &Geometry, hits: &[Note], now: f64, window: &mut Window) {
    let kick_flash = hits
        .iter()
        .rev()
        .find(|n| n.lane == KICK_LANE)
        .map(|n| 1. - ((now - n.time) / 0.25).min(1.) as f32)
        .filter(|_| frame.effects)
        .unwrap_or(0.);
    let left = geo.x(-1., 0.);
    let width = geo.x(1., 0.) - left;
    let line_h = 3. + kick_flash * 3.;
    let top = geo.hit - line_h / 2.;

    // Glow: fades away from the line on both sides.
    let glow = color(if kick_flash > 0. { KICK_COLOR } else { theme::ACCENT }, 0.35 + kick_flash * 0.4);
    let reach = 12. + kick_flash * 16.;
    let clear = Hsla { a: 0., ..glow };
    for (y, angle) in [(top - reach, 0.), (top + line_h, 180.)] {
        polygon(
            window,
            &rect(left, y, width, reach),
            gpui::linear_gradient(angle, gpui::linear_color_stop(glow, 0.), gpui::linear_color_stop(clear, 1.)),
        );
    }
    polygon(
        window,
        &rect(left, top, width, line_h),
        gpui::linear_gradient(
            90.,
            gpui::linear_color_stop(color(theme::ACCENT, 1.), 0.),
            gpui::linear_color_stop(color(theme::ACCENT_2, 1.), 1.),
        ),
    );
}

/// Paints the receptor pads and returns their outlines, for the labels.
fn paint_receptors(
    frame: &HighwayFrame,
    geo: &Geometry,
    hits: &[Note],
    now: f64,
    window: &mut Window,
) -> Vec<[Point<Pixels>; 4 * CORNER_STEPS]> {
    let mut pads = Vec::with_capacity(frame.chart.lanes.len());
    for (lane, info) in frame.chart.lanes.iter().enumerate() {
        let base = color(info.style.color, 1.);
        let flash = hits
            .iter()
            .rev()
            .find(|n| n.lane as usize == lane)
            .map(|n| 1. - ((now - n.time) / 0.2).min(1.) as f32)
            .filter(|_| frame.effects)
            .unwrap_or(0.);
        let u = geo.lane_u(lane);
        if flash > 0. {
            polygon(window, &geo.pad(info.style.shape, u, 0., 1.3 + flash * 0.2), Hsla { a: 0.35 * flash, ..base });
        }
        let pad = geo.pad(info.style.shape, u, 0., 1. + flash * 0.12);
        polygon(window, &pad, Hsla { a: 0.14 + 0.7 * flash, ..base });
        outline(window, &pad, 2., Hsla { a: 0.75, ..lighten(base, 0.1) });
        pads.push(pad);
    }
    pads
}

/// Instrument names under the receptors.
fn paint_labels(
    frame: &HighwayFrame,
    geo: &Geometry,
    pads: &[[Point<Pixels>; 4 * CORNER_STEPS]],
    window: &mut Window,
    cx: &mut App,
) {
    let lane_w = geo.lane_width(0.);
    let font_size = px((lane_w * 0.22).clamp(9., 13.));
    let mut label_font = font(FONT_FAMILY);
    label_font.weight = gpui::FontWeight::BOLD;
    for (lane, (info, pad)) in frame.chart.lanes.iter().zip(pads).enumerate() {
        let near_edge = pad.iter().map(|p| f32::from(p.y)).fold(geo.hit, f32::max);
        let label_y = near_edge + 8.;
        if label_y + f32::from(font_size) >= geo.bottom {
            continue;
        }
        let text: gpui::SharedString = info.style.short.into();
        let run = TextRun {
            len: text.len(),
            font: label_font.clone(),
            color: Hsla { a: 0.85, ..lighten(color(info.style.color, 1.), 0.12) },
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let shaped = window.text_system().shape_line(text, font_size, &[run], None);
        let origin = point(px(geo.x(geo.lane_u(lane), 0.)) - shaped.width / 2., px(label_y));
        let _ = shaped.paint(origin, font_size * 1.3, TextAlign::Left, None, window, cx);
    }
}

fn paint_note(frame: &HighwayFrame, geo: &Geometry, note: &Note, now: f64, opacity: f32, window: &mut Window) {
    let z = geo.depth(note.time, now);
    if z > 1.02 || z < geo.min_z {
        return;
    }
    let s = geo.scale(z);
    // Fade in at the far end and out right after the hit line.
    let mut alpha = ((1.02 - z) / 0.12).clamp(0., 1.) * opacity;
    if z < 0. {
        alpha *= (1. + z / 0.06).clamp(0., 1.);
    }
    if alpha <= 0.01 {
        return;
    }
    let ghost = note.velocity < 0.45;
    let size_k = if ghost { 0.72 } else { 1. };
    if ghost {
        alpha *= 0.8;
    }

    // Notes lie flat on the highway: their size is set at the hit line, where they match the
    // receptors, and the geometry shrinks and foreshortens them with distance.
    let (u_px, z_px) = (1. / geo.half_width, geo.depth_per_pixel());

    if note.lane == KICK_LANE {
        let kick = color(KICK_COLOR, alpha);
        let (hu, hz) = (0.98, 4.5 * z_px);
        let points = geo.rounded(0., z, hu, hz, hz / z_px * u_px, hz);
        polygon(
            window,
            &points,
            gpui::linear_gradient(
                90.,
                gpui::linear_color_stop(Hsla { a: alpha * 0.55, ..kick }, 0.),
                gpui::linear_color_stop(kick, 0.5),
            ),
        );
        return;
    }

    let lane = note.lane as usize;
    let Some(info) = frame.chart.lanes.get(lane) else {
        return;
    };
    let base = color(info.style.color, alpha);
    let u = geo.lane_u(lane);
    let lane_w = geo.lane_width(0.);

    // A soft halo once the note gets close.
    let glow_near = |window: &mut Window, points: &[Point<Pixels>]| {
        if z < 0.55 {
            polygon(window, points, Hsla { a: 0.22 * alpha, ..base });
        }
    };
    let edge = Hsla { a: 0.6 * alpha, ..lighten(base, 0.3) };

    match info.style.shape {
        shape @ (Shape::Drum | Shape::Kick) => {
            let pad = geo.pad(shape, u, z, size_k);
            glow_near(window, &pad);
            polygon(
                window,
                &pad,
                gpui::linear_gradient(
                    180.,
                    gpui::linear_color_stop(lighten(base, 0.18), 0.),
                    gpui::linear_color_stop(base, 0.6),
                ),
            );
            outline(window, &pad, 1.5 * s.min(1.2), edge);
        }
        Shape::Cymbal => {
            let pad = geo.pad(Shape::Cymbal, u, z, size_k);
            glow_near(window, &pad);
            polygon(
                window,
                &pad,
                gpui::linear_gradient(
                    180.,
                    gpui::linear_color_stop(lighten(base, 0.15), 0.),
                    gpui::linear_color_stop(base, 1.),
                ),
            );
            outline(window, &pad, 1.5 * s.min(1.2), edge);
            polygon(
                window,
                &geo.pad(Shape::Cymbal, u, z, size_k * 0.38),
                Hsla { l: base.l * 0.45, a: alpha * 0.9, ..base },
            );
        }
        Shape::Percussion => {
            let r = (lane_w * 0.3).min(27.) * size_k;
            let diamond = |k: f32| {
                let (du, dz) = (r * k * u_px, r * k * z_px);
                [geo.point(u, z + dz), geo.point(u + du, z), geo.point(u, z - dz), geo.point(u - du, z)]
            };
            let outer = diamond(1.);
            glow_near(window, &diamond(0.7));
            polygon(window, &outer, base);
            polygon(window, &diamond(0.45), lighten(base, 0.22));
        }
    }
}

fn paint_hit_effect(chart: &Chart, geo: &Geometry, note: &Note, now: f64, index: u32, window: &mut Window) {
    let age = now - note.time;
    if !(0. ..EFFECT_SECONDS).contains(&age) {
        return;
    }
    let p = (age / EFFECT_SECONDS) as f32;
    let ease = 1. - (1. - p).powi(3);
    let strength = note.velocity.max(0.5);

    if note.lane == KICK_LANE {
        // Shockwave along the hit line.
        let half = geo.half_width * (1. + ease * 0.08);
        let h = 2. + ease * 26.;
        window.paint_quad(fill(
            Bounds::new(point(px(geo.center - half), px(geo.hit - h / 2.)), size(px(half * 2.), px(h))),
            color(KICK_COLOR, 0.22 * (1. - p) * strength),
        ));
        return;
    }

    let lane = note.lane as usize;
    let Some(info) = chart.lanes.get(lane) else {
        return;
    };
    let base = color(info.style.color, 1.);
    let x = geo.x(geo.lane_u(lane), 0.);
    let y = geo.hit;
    let lane_w = geo.lane_width(0.);

    // Expanding ring.
    let d = lane_w * (0.5 + ease * 0.9);
    window.paint_quad(quad(
        centered(x, y, d, d),
        Corners::all(px(d / 2.)),
        color(0, 0.),
        px(3. * (1. - p) + 0.5),
        Hsla { a: (1. - p) * 0.9 * strength, ..lighten(base, 0.2) },
        BorderStyle::Solid,
    ));

    // Sparks.
    for i in 0..7 {
        let angle = std::f32::consts::PI * (1.05 + 0.9 * noise(note.time, i));
        let distance = lane_w * (0.25 + ease * (0.6 + noise(note.time, i + 11) * 0.7));
        let px_ = x + angle.cos() * distance;
        let py = y + angle.sin() * distance * 1.2;
        let sz = (5. * (1. - p) * strength).max(0.5);
        window.paint_quad(quad(
            centered(px_, py, sz, sz),
            Corners::all(px(sz / 2.)),
            Hsla { a: (1. - p) * strength, ..lighten(base, 0.25 + (index % 3) as f32 * 0.05) },
            px(0.),
            base,
            BorderStyle::Solid,
        ));
    }
}
