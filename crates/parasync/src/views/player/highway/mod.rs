//! Note highway, painted every frame.
//!
//! Nothing here is a path. The parts that do not move are one image
//! ([`backdrop`]), notes and receptors are sprites of masks rasterized once
//! ([`stamp`]) and laid on the highway by [`geometry`], and lines are quads.
//! That keeps the frame in a single GPU render pass: every run of paths
//! costs a multisampled pass over the whole window, which mobile GPUs can't
//! afford sixty times a second.

mod backdrop;
mod geometry;
mod stamp;

use super::debug::HighwayStats;
use super::session::PadHit;
use crate::assets::FONT_FAMILY;
use crate::theme;
use backdrop::Backdrop;
use geometry::{Geometry, Linear};
use gpui::{
    canvas, fill, font, point, px, quad, size, App, BorderStyle, Bounds, ContentMask, Corners, Hsla, IntoElement,
    PaintQuad, Pixels, Styled, TextAlign, TextRun, Window,
};
use parasync_core::chart::{Chart, Note, KICK_LANE};
use parasync_core::instruments::Shape;
use parasync_core::scoring::{Judge, NoteState};
use stamp::{fade, rounded_rect, scaled, Stamp};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

/// How long hit effects last.
const EFFECT_SECONDS: f64 = 0.4;
/// Kick notes are bars across the highway.
const KICK_COLOR: u32 = 0xa855f7;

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
    /// Recent pads hit on the kit, which light up their lanes.
    pub pad_hits: Vec<PadHit>,
    /// Filled in after painting, for the debug overlay.
    pub stats: Rc<Cell<HighwayStats>>,
}

pub fn highway(frame: HighwayFrame) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            let start = Instant::now();
            let stats = paint(&frame, bounds, window, cx);
            frame.stats.set(HighwayStats { paint: start.elapsed(), ..stats });
        },
    )
    .size_full()
}

/// Everything that only changes with the size and the lanes of the highway.
struct Layout {
    key: LayoutKey,
    backdrop: Option<Backdrop>,
    stamps: Stamps,
}

#[derive(PartialEq)]
struct LayoutKey {
    size: (f32, f32),
    scale: f32,
    lanes: usize,
    half_width: f32,
    perspective: bool,
}

thread_local! {
    /// Layout of the highway on screen; there is only ever one.
    static LAYOUT: RefCell<Option<Layout>> = const { RefCell::new(None) };
}

/// Masks of the notes and receptors.
struct Stamps {
    drum: Pad,
    cymbal: Pad,
    percussion: Stamp,
    kick: Stamp,
    /// Light rising from a lane that was just hit.
    lane_flash: Stamp,
}

/// A note shape with its layers, sized as its receptor.
struct Pad {
    fill: Stamp,
    /// Lighter top of the notes, fading into the fill.
    shine: Stamp,
    /// Outline of the notes.
    edge: Stamp,
    /// Thicker outline of the receptors.
    rim: Stamp,
    half_height: f32,
}

/// Extra room around a mask for its outline and antialiasing.
const MARGIN: f32 = 4.;

impl Pad {
    fn new(name: &str, w: f32, h: f32, radius: f32, shine_end: f32, scale: f32) -> Self {
        let (vw, vh) = (w + MARGIN, h + MARGIN);
        let layer = |suffix: &str, body: String| Stamp::new(&format!("{name}-{suffix}"), vw, vh, &body, scale);
        let shine = fade(0., 1., &[(0., 1.), (shine_end, 0.)]) + &rounded_rect(w, h, radius, "url(#g)", None);
        Self {
            fill: layer("fill", rounded_rect(w, h, radius, "white", None)),
            shine: layer("shine", shine),
            edge: layer("edge", rounded_rect(w, h, radius, "", Some(1.5))),
            rim: layer("rim", rounded_rect(w, h, radius, "", Some(2.))),
            half_height: h / 2.,
        }
    }
}

impl Stamps {
    fn new(geo: &Geometry, scale: f32) -> Self {
        let lane_w = geo.lane_width(0.);
        let drum_w = lane_w * 0.84;
        let drum_h = (drum_w * 0.34).clamp(10., 26.);
        let cymbal_r = (lane_w * 0.32).min(29.);
        let percussion_r = (lane_w * 0.3).min(27.);
        let diamond = format!(r#"<polygon points="0,{r} {r},0 0,-{r} -{r},0" fill="white"/>"#, r = percussion_r);
        let (kick_w, kick_h) = (geo.half_width * 1.96, 9.);
        let kick = fade(1., 0., &[(0., 0.55), (0.5, 1.)]) + &rounded_rect(kick_w, kick_h, kick_h / 2., "url(#g)", None);

        // The flash covers a lane from the hit line to a little past the middle.
        let flash_end = 0.55;
        let (bottom_w, top_w) = (geo.lane_width(0.), geo.lane_width(flash_end));
        let flash_h = geo.y(0.) - geo.y(flash_end);
        let flash = fade(0., 1., &[(0., 0.), (1., 1.)])
            + &format!(
                r#"<polygon points="{},{h} {},{h} {},-{h} {},-{h}" fill="url(#g)"/>"#,
                -bottom_w / 2.,
                bottom_w / 2.,
                top_w / 2.,
                -top_w / 2.,
                h = flash_h / 2.
            );
        Self {
            drum: Pad::new("drum", drum_w, drum_h, drum_h * 0.35, 0.6, scale),
            cymbal: Pad::new("cymbal", cymbal_r * 2., cymbal_r * 2., cymbal_r, 1., scale),
            percussion: Stamp::new(
                "percussion",
                percussion_r * 2. + MARGIN,
                percussion_r * 2. + MARGIN,
                &diamond,
                scale,
            ),
            kick: Stamp::new("kick", kick_w + MARGIN, kick_h + MARGIN, &kick, scale),
            lane_flash: Stamp::new("lane-flash", bottom_w, flash_h, &flash, scale),
        }
    }

    /// The pad of a lane: cymbals and percussion use a round one.
    fn pad(&self, shape: Shape) -> &Pad {
        match shape {
            Shape::Drum | Shape::Kick => &self.drum,
            Shape::Cymbal | Shape::Percussion => &self.cymbal,
        }
    }
}

/// Paints on the window and counts what it draws, for the debug overlay.
struct Painter<'a> {
    window: &'a mut Window,
    cx: &'a mut App,
    shapes: u32,
}

impl Painter<'_> {
    fn stamp(&mut self, stamp: &Stamp, center: (f32, f32), map: Linear, color: Hsla) {
        if color.a > 0.004 && stamp.paint(self.window, self.cx, center, map, color) {
            self.shapes += 1;
        }
    }

    fn quad(&mut self, quad: PaintQuad) {
        self.window.paint_quad(quad);
        self.shapes += 1;
    }

    /// Runs `f` clipped to `bounds`. Shapes that overlap are drawn in the
    /// order they are painted.
    fn clip(&mut self, bounds: Bounds<Pixels>, f: impl FnOnce(&mut Painter)) {
        let cx = &mut *self.cx;
        let shapes = self.window.with_content_mask(Some(ContentMask { bounds }), |window| {
            let mut inner = Painter { window, cx, shapes: 0 };
            f(&mut inner);
            inner.shapes
        });
        self.shapes += shapes;
    }
}

fn color(hex: u32, a: f32) -> Hsla {
    theme::hex_hsla(hex, a)
}

fn lighten(c: Hsla, amount: f32) -> Hsla {
    Hsla { l: (c.l + amount).min(0.95), ..c }
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
}

fn centered(cx: f32, cy: f32, w: f32, h: f32) -> Bounds<Pixels> {
    rect(cx - w / 2., cy - h / 2., w, h)
}

/// Deterministic pseudo random number in 0..1 for particle directions.
fn noise(seed: f64, i: u32) -> f32 {
    let x =
        ((seed * 1000.).to_bits() ^ (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    ((x >> 40) as f32) / (1u64 << 24) as f32
}

fn paint(frame: &HighwayFrame, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) -> HighwayStats {
    let geo = Geometry::new(frame, bounds);
    let scale = window.scale_factor();
    let origin = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
    let key = LayoutKey {
        size: (f32::from(bounds.size.width), f32::from(bounds.size.height)),
        scale,
        lanes: geo.lanes,
        half_width: geo.half_width,
        perspective: geo.perspective,
    };
    LAYOUT.with_borrow_mut(|layout| {
        if layout.as_ref().is_none_or(|layout| layout.key != key) {
            if let Some(backdrop) = layout.take().and_then(|old| old.backdrop) {
                backdrop.release(window);
            }
            *layout = Some(Layout {
                backdrop: Backdrop::new(&geo, origin, scale, cx),
                stamps: Stamps::new(&geo, scale),
                key,
            });
        }
        let layout = layout.as_ref().expect("layout was just built");
        let mut painter = Painter { window, cx, shapes: 0 };
        if let Some(backdrop) = &layout.backdrop {
            backdrop.paint(origin, painter.window);
        }
        let notes = paint_highway(frame, &geo, &layout.stamps, bounds, &mut painter);
        HighwayStats { paint: Default::default(), notes, shapes: painter.shapes }
    })
}

/// Paints everything but the backdrop and returns how many notes are on screen.
fn paint_highway(
    frame: &HighwayFrame,
    geo: &Geometry,
    stamps: &Stamps,
    bounds: Bounds<Pixels>,
    p: &mut Painter,
) -> u32 {
    let chart = &frame.chart;
    let now = frame.time;
    let hits = &recent_hits(frame, now);
    let lit = &lit_lanes(frame, hits);

    if frame.effects {
        paint_lane_flashes(frame, geo, stamps, lit, now, p);
    }
    if frame.beat_lines {
        for beat in chart.beats_between(now, now + geo.lookahead) {
            let z = geo.depth(beat.time, now);
            let (alpha, thickness) = match (beat.downbeat, beat.half) {
                (true, _) => (0.30, 2.0),
                (_, false) => (0.13, 1.2),
                _ => (0.05, 1.0),
            };
            let fade = (1. - z).clamp(0., 1.).min(z * 6.).clamp(0., 1.);
            let half = geo.half_width * geo.scale(z);
            let t = thickness * geo.scale(z).max(0.6);
            p.quad(fill(rect(geo.center - half, geo.y(z) - t / 2., half * 2., t), color(0xffffff, alpha * fade)));
        }
    }
    paint_hit_line(frame, geo, lit, now, p);
    paint_receptors(frame, geo, stamps, lit, now, p);

    // Notes, far to near so closer ones overlap, clipped to the highway so
    // notes entering at the far end don't poke out above it.
    let far = geo.y(1.);
    let clip = Bounds::from_corners(point(bounds.origin.x, px(far)), bounds.bottom_right());
    let mut notes = 0;
    p.clip(clip, |p| {
        let visible = chart.note_range(now - 0.12, now + geo.lookahead * 1.02);
        // Kick bars first, so they lie under the other notes.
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
                notes += paint_note(frame, geo, stamps, note, now, alpha, p) as u32;
            }
        }
    });

    // Labels and effects go on top of everything.
    paint_labels(frame, geo, stamps, p);
    if frame.effects {
        for (i, note) in hits.iter().enumerate() {
            paint_hit_effect(chart, geo, note, now, i as u32, p);
        }
    }
    // Fade notes in at the far end.
    let fade_h = (geo.hit - far) * 0.16;
    p.quad(fill(
        Bounds::new(point(bounds.origin.x, px(far - 1.)), size(bounds.size.width, px(fade_h))),
        gpui::linear_gradient(
            180.,
            gpui::linear_color_stop(color(theme::BG, 1.), 0.),
            gpui::linear_color_stop(color(theme::BG, 0.), 1.),
        ),
    ));
    notes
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

/// Lanes to light up: every pad hit on a kit, played note or not, or
/// without a kit the notes playing themselves.
fn lit_lanes(frame: &HighwayFrame, hits: &[Note]) -> Vec<PadHit> {
    if frame.judge.is_some() || !frame.pad_hits.is_empty() {
        return frame.pad_hits.clone();
    }
    hits.iter().map(|note| PadHit { lane: note.lane, time: note.time }).collect()
}

/// How much of the flash of the last hit on `lane` is left, from 1 to 0.
fn flash(frame: &HighwayFrame, lit: &[PadHit], lane: u16, now: f64, seconds: f64) -> f32 {
    lit.iter()
        .rev()
        .find(|hit| hit.lane == lane && hit.time <= now)
        .map(|hit| 1. - ((now - hit.time) / seconds).min(1.) as f32)
        .filter(|_| frame.effects)
        .unwrap_or(0.)
}

fn paint_lane_flashes(
    frame: &HighwayFrame,
    geo: &Geometry,
    stamps: &Stamps,
    lit: &[PadHit],
    now: f64,
    p: &mut Painter,
) {
    // The flash is the same shape on every lane, leaning with it.
    let end = 0.55;
    let (bottom, top) = (geo.y(0.), geo.y(end));
    for (lane, info) in frame.chart.lanes.iter().enumerate() {
        let left = flash(frame, lit, lane as u16, now, EFFECT_SECONDS);
        if left <= 0. {
            continue;
        }
        let u = geo.lane_u(lane);
        let lean = (geo.x(u, 0.) - geo.x(u, end)) / (bottom - top);
        let center = ((geo.x(u, 0.) + geo.x(u, end)) / 2., (bottom + top) / 2.);
        p.stamp(&stamps.lane_flash, center, [[1., lean], [0., 1.]], color(info.style.color, 0.32 * left.powi(2)));
    }
}

fn paint_hit_line(frame: &HighwayFrame, geo: &Geometry, lit: &[PadHit], now: f64, p: &mut Painter) {
    let kick_flash = flash(frame, lit, KICK_LANE, now, 0.25);
    let left = geo.x(-1., 0.);
    let width = geo.x(1., 0.) - left;
    let line_h = 3. + kick_flash * 3.;
    let top = geo.hit - line_h / 2.;

    // Glow: fades away from the line on both sides.
    let glow = color(if kick_flash > 0. { KICK_COLOR } else { theme::ACCENT }, 0.35 + kick_flash * 0.4);
    let reach = 12. + kick_flash * 16.;
    let clear = Hsla { a: 0., ..glow };
    for (y, angle) in [(top - reach, 0.), (top + line_h, 180.)] {
        p.quad(fill(
            rect(left, y, width, reach),
            gpui::linear_gradient(angle, gpui::linear_color_stop(glow, 0.), gpui::linear_color_stop(clear, 1.)),
        ));
    }
    p.quad(fill(
        rect(left, top, width, line_h),
        gpui::linear_gradient(
            90.,
            gpui::linear_color_stop(color(theme::ACCENT, 1.), 0.),
            gpui::linear_color_stop(color(theme::ACCENT_2, 1.), 1.),
        ),
    ));
}

fn paint_receptors(frame: &HighwayFrame, geo: &Geometry, stamps: &Stamps, lit: &[PadHit], now: f64, p: &mut Painter) {
    for (lane, info) in frame.chart.lanes.iter().enumerate() {
        let base = color(info.style.color, 1.);
        let flash = flash(frame, lit, lane as u16, now, 0.2);
        let pad = stamps.pad(info.style.shape);
        let u = geo.lane_u(lane);
        let (center, map) = (geo.point(u, 0.), geo.local(u, 0.));
        if flash > 0. {
            p.stamp(&pad.fill, center, scaled(map, 1.3 + flash * 0.2), Hsla { a: 0.35 * flash, ..base });
        }
        let map = scaled(map, 1. + flash * 0.12);
        p.stamp(&pad.fill, center, map, Hsla { a: 0.14 + 0.7 * flash, ..base });
        p.stamp(&pad.rim, center, map, Hsla { a: 0.75, ..lighten(base, 0.1) });
    }
}

/// Instrument names under the receptors.
fn paint_labels(frame: &HighwayFrame, geo: &Geometry, stamps: &Stamps, p: &mut Painter) {
    let lane_w = geo.lane_width(0.);
    let font_size = px((lane_w * 0.22).clamp(9., 13.));
    let mut label_font = font(FONT_FAMILY);
    label_font.weight = gpui::FontWeight::BOLD;
    for (lane, info) in frame.chart.lanes.iter().enumerate() {
        let label_y = geo.hit + stamps.pad(info.style.shape).half_height + 8.;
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
        let shaped = p.window.text_system().shape_line(text, font_size, &[run], None);
        let origin = point(px(geo.x(geo.lane_u(lane), 0.)) - shaped.width / 2., px(label_y));
        let _ = shaped.paint(origin, font_size * 1.3, TextAlign::Left, None, p.window, p.cx);
    }
}

/// Paints a note and returns whether it is on screen.
fn paint_note(
    frame: &HighwayFrame,
    geo: &Geometry,
    stamps: &Stamps,
    note: &Note,
    now: f64,
    opacity: f32,
    p: &mut Painter,
) -> bool {
    let z = geo.depth(note.time, now);
    if z > 1.02 || z < geo.min_z {
        return false;
    }
    // Fade in at the far end and out right after the hit line.
    let mut alpha = ((1.02 - z) / 0.12).clamp(0., 1.) * opacity;
    if z < 0. {
        alpha *= (1. + z / 0.06).clamp(0., 1.);
    }
    if alpha <= 0.01 {
        return false;
    }

    // Notes lie flat on the highway: they are the size of their receptor at
    // the hit line, and shrink and flatten with distance.
    if note.lane == KICK_LANE {
        p.stamp(&stamps.kick, geo.point(0., z), geo.local(0., z), color(KICK_COLOR, alpha));
        return true;
    }
    let lane = note.lane as usize;
    let Some(info) = frame.chart.lanes.get(lane) else {
        return false;
    };
    let ghost = note.velocity < 0.45;
    if ghost {
        alpha *= 0.8;
    }
    let base = color(info.style.color, alpha);
    let u = geo.lane_u(lane);
    let center = geo.point(u, z);
    let map = scaled(geo.local(u, z), if ghost { 0.72 } else { 1. });
    let edge = Hsla { a: 0.6 * alpha, ..lighten(base, 0.3) };

    match info.style.shape {
        Shape::Drum | Shape::Kick => {
            let pad = &stamps.drum;
            p.stamp(&pad.fill, center, map, base);
            p.stamp(&pad.shine, center, map, lighten(base, 0.18));
            p.stamp(&pad.edge, center, map, edge);
        }
        Shape::Cymbal => {
            let pad = &stamps.cymbal;
            p.stamp(&pad.fill, center, map, base);
            p.stamp(&pad.shine, center, map, lighten(base, 0.15));
            p.stamp(&pad.edge, center, map, edge);
            p.stamp(&pad.fill, center, scaled(map, 0.38), Hsla { l: base.l * 0.45, a: alpha * 0.9, ..base });
        }
        Shape::Percussion => {
            p.stamp(&stamps.percussion, center, map, base);
            p.stamp(&stamps.percussion, center, scaled(map, 0.45), lighten(base, 0.22));
        }
    }
    true
}

fn paint_hit_effect(chart: &Chart, geo: &Geometry, note: &Note, now: f64, index: u32, p: &mut Painter) {
    let age = now - note.time;
    if !(0. ..EFFECT_SECONDS).contains(&age) {
        return;
    }
    let progress = (age / EFFECT_SECONDS) as f32;
    let ease = 1. - (1. - progress).powi(3);
    let strength = note.velocity.max(0.5);

    if note.lane == KICK_LANE {
        // Shockwave along the hit line.
        let half = geo.half_width * (1. + ease * 0.08);
        let h = 2. + ease * 26.;
        p.quad(fill(
            Bounds::new(point(px(geo.center - half), px(geo.hit - h / 2.)), size(px(half * 2.), px(h))),
            color(KICK_COLOR, 0.22 * (1. - progress) * strength),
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
    p.quad(quad(
        centered(x, y, d, d),
        Corners::all(px(d / 2.)),
        color(0, 0.),
        px(3. * (1. - progress) + 0.5),
        Hsla { a: (1. - progress) * 0.9 * strength, ..lighten(base, 0.2) },
        BorderStyle::Solid,
    ));

    // Sparks.
    for i in 0..7 {
        let angle = std::f32::consts::PI * (1.05 + 0.9 * noise(note.time, i));
        let distance = lane_w * (0.25 + ease * (0.6 + noise(note.time, i + 11) * 0.7));
        let px_ = x + angle.cos() * distance;
        let py = y + angle.sin() * distance * 1.2;
        let sz = (5. * (1. - progress) * strength).max(0.5);
        p.quad(quad(
            centered(px_, py, sz, sz),
            Corners::all(px(sz / 2.)),
            Hsla { a: (1. - progress) * strength, ..lighten(base, 0.25 + (index % 3) as f32 * 0.05) },
            px(0.),
            base,
            BorderStyle::Solid,
        ));
    }
}
