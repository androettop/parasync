//! Projection of the highway plane onto the screen.
//!
//! The plane has a lane coordinate `u`, from -1 (left edge) to 1 (right
//! edge), and a depth `z`: 0 at the hit line, 1 at the far end, negative
//! below the hit line. Shapes on it are measured in pixels as they look at
//! the hit line; [`Geometry::local`] maps them anywhere else.

use super::HighwayFrame;
use gpui::{Bounds, Pixels};

/// Perspective strength: the far end is `1 / (1 + PERSPECTIVE)` as wide as the hit line.
const PERSPECTIVE: f32 = 1.75;
/// Seconds a note takes from the far end to the hit line at speed 1.
const BASE_LOOKAHEAD: f64 = 1.6;

/// 2x2 linear map, row major: `[[xx, xy], [yx, yy]]`.
pub type Linear = [[f32; 2]; 2];

pub struct Geometry {
    pub center: f32,
    pub top: f32,
    pub hit: f32,
    pub bottom: f32,
    pub half_width: f32,
    pub lanes: usize,
    pub perspective: bool,
    /// Seconds from the far end to the hit line.
    pub lookahead: f64,
    /// Depth at the bottom edge of the screen.
    pub min_z: f32,
}

impl Geometry {
    pub fn new(frame: &HighwayFrame, bounds: Bounds<Pixels>) -> Self {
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
        geo.min_z = (-1..=40).map(|i| -(i as f32) * 0.01).find(|z| geo.y(*z) >= geo.bottom).unwrap_or(-0.4);
        geo
    }

    /// Width at depth `z` relative to the hit line.
    pub fn scale(&self, z: f32) -> f32 {
        if self.perspective {
            1. / (1. + PERSPECTIVE * z)
        } else {
            1.
        }
    }

    fn far_scale(&self) -> f32 {
        self.scale(1.)
    }

    pub fn y(&self, z: f32) -> f32 {
        let travel = self.hit - self.top;
        if self.perspective {
            self.hit - travel * (1. - self.scale(z)) / (1. - self.far_scale())
        } else {
            self.hit - travel * z
        }
    }

    /// Derivatives of [`scale`](Self::scale) and [`y`](Self::y) with respect to depth.
    fn slopes(&self, z: f32) -> (f32, f32) {
        let travel = self.hit - self.top;
        if self.perspective {
            let ds = -PERSPECTIVE * self.scale(z).powi(2);
            (ds, travel * ds / (1. - self.far_scale()))
        } else {
            (0., -travel)
        }
    }

    pub fn x(&self, u: f32, z: f32) -> f32 {
        self.center + u * self.half_width * self.scale(z)
    }

    pub fn point(&self, u: f32, z: f32) -> (f32, f32) {
        (self.x(u, z), self.y(z))
    }

    /// Lane coordinate of the centre of a lane.
    pub fn lane_u(&self, lane: usize) -> f32 {
        -1. + (2 * lane + 1) as f32 / self.lanes as f32
    }

    /// Lane coordinate of the left edge of a lane (or the right edge of the last one).
    pub fn lane_edge(&self, lane: usize) -> f32 {
        -1. + 2. * lane as f32 / self.lanes as f32
    }

    pub fn lane_width(&self, z: f32) -> f32 {
        2. * self.half_width * self.scale(z) / self.lanes as f32
    }

    pub fn depth(&self, time: f64, now: f64) -> f32 {
        ((time - now) / self.lookahead) as f32
    }

    /// How a shape lying on the highway at `(u, z)` looks: maps offsets in
    /// pixels at the hit line (y down) to screen offsets. Far shapes shrink
    /// and flatten, and shapes off the centre lean with their lane.
    pub fn local(&self, u: f32, z: f32) -> Linear {
        let (ds, dy) = self.slopes(z);
        // Depth covered by one pixel at the hit line; moving down the screen goes towards the player.
        let depth_per_pixel = -1. / self.slopes(0.).1;
        [[self.scale(z), -u * self.half_width * ds * depth_per_pixel], [0., -dy * depth_per_pixel]]
    }
}
