//! Debug overlay: frame rate, where the frame time goes and what the highway
//! draws, to find out why a device runs slowly.

use crate::assets::MONO_FONT_FAMILY;
use crate::theme::{self, c};
use gpui::{canvas, div, prelude::*, px, Div, Window};
use std::cell::Cell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// What the highway painted in one frame.
#[derive(Clone, Copy, Default)]
pub struct HighwayStats {
    pub paint: Duration,
    pub notes: u32,
    /// Sprites and quads.
    pub shapes: u32,
}

/// Timings of the frames drawn in the last second.
#[derive(Default)]
pub struct FrameStats {
    frames: VecDeque<Frame>,
    /// Start of the frame being built.
    start: Option<Instant>,
    /// Set when the frame being built has finished painting.
    painted: Rc<Cell<Option<Instant>>>,
    pub highway: Rc<Cell<HighwayStats>>,
}

#[derive(Clone, Copy)]
struct Frame {
    start: Instant,
    /// Building the frame on the CPU: render, layout and paint.
    cpu: Duration,
    highway: HighwayStats,
}

/// Averages over the last second.
struct Summary {
    fps: f32,
    interval: Duration,
    worst_interval: Duration,
    cpu: Duration,
    highway: HighwayStats,
}

impl FrameStats {
    /// Starts measuring a frame. Call it first thing in `render`.
    pub fn begin_frame(&mut self, now: Instant) {
        if let (Some(start), Some(end)) = (self.start, self.painted.take()) {
            self.frames.push_back(Frame { start, cpu: end - start, highway: self.highway.get() });
        }
        self.start = Some(now);
        while self.frames.front().is_some_and(|f| now - f.start > Duration::from_secs(1)) {
            self.frames.pop_front();
        }
    }

    /// Element to put last in the frame: it records when painting ends.
    pub fn end_marker(&self) -> impl IntoElement {
        let painted = self.painted.clone();
        canvas(|_, _, _| (), move |_, _, _, _| painted.set(Some(Instant::now()))).absolute().size_0()
    }

    fn summary(&self) -> Option<Summary> {
        let (first, last) = (self.frames.front()?, self.frames.back()?);
        let n = self.frames.len() as u32;
        let span = last.start - first.start;
        let intervals = self.frames.iter().zip(self.frames.iter().skip(1)).map(|(a, b)| b.start - a.start);
        let total = |f: fn(&Frame) -> Duration| self.frames.iter().map(f).sum::<Duration>() / n;
        let count = |f: fn(&HighwayStats) -> u32| self.frames.iter().map(|fr| f(&fr.highway)).sum::<u32>() / n;
        Some(Summary {
            fps: if n > 1 { (n - 1) as f32 / span.as_secs_f32().max(1e-3) } else { 0. },
            interval: if n > 1 { span / (n - 1) } else { Duration::ZERO },
            worst_interval: intervals.max().unwrap_or_default(),
            cpu: total(|f| f.cpu),
            highway: HighwayStats {
                paint: total(|f| f.highway.paint),
                notes: count(|h| h.notes),
                shapes: count(|h| h.shapes),
            },
        })
    }

    /// The overlay, with extra lines from the player.
    pub fn overlay(&self, window: &Window, extra: Vec<String>) -> Div {
        let ms = |d: Duration| d.as_secs_f32() * 1000.;
        let mut lines = match self.summary() {
            Some(s) => vec![
                format!("{:.0} fps  frame {:.1} ms (worst {:.1})", s.fps, ms(s.interval), ms(s.worst_interval)),
                format!("cpu {:.1} ms  highway {:.2} ms", ms(s.cpu), ms(s.highway.paint)),
                format!("notes {}  shapes {}", s.highway.notes, s.highway.shapes),
            ],
            None => vec!["play to measure".into()],
        };
        let viewport = window.viewport_size();
        let scale = window.scale_factor();
        lines.push(format!(
            "{:.0}x{:.0} px  scale {scale:.2}",
            f32::from(viewport.width) * scale,
            f32::from(viewport.height) * scale
        ));
        if let Some(gpu) = window.gpu_specs() {
            lines.push(format!("{} ({})", gpu.device_name, gpu.driver_name));
        }
        lines.extend(extra);
        div()
            .flex()
            .flex_col()
            .px_2()
            .py_1()
            .rounded(px(6.))
            .bg(theme::alpha(0x000000, 0.65))
            .font_family(MONO_FONT_FAMILY)
            .text_size(px(11.))
            .text_color(c(0xd4ffd4))
            .children(lines.into_iter().map(|line| div().child(line)))
    }
}
