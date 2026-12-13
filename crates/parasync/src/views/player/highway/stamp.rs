//! Shapes drawn as GPU sprites instead of paths.
//!
//! A stamp is an SVG alpha mask, rasterized once per detail level and kept
//! in GPUI's sprite atlas. Each use draws it as one sprite, tinted with a
//! colour and stretched by an affine transform, which is how notes get their
//! perspective. Sprites are drawn in the main render pass; paths would each
//! need a multisampled pass of their own over the whole window, which is
//! what made the highway slow on mobile GPUs.

use super::geometry::Linear;
use gpui::{point, px, size, App, Bounds, Hsla, SharedString, TransformationMatrix, Window};

/// Detail levels, as a fraction of the size at the hit line. Far notes use the
/// smaller rasters so they are never scaled down too much (sprites have no mipmaps).
const LEVELS: [f32; 3] = [1., 0.5, 0.25];

pub struct Stamp {
    /// Size of the view box, in pixels at the hit line.
    width: f32,
    height: f32,
    rasters: Vec<Raster>,
}

struct Raster {
    /// Atlas key.
    key: SharedString,
    svg: Vec<u8>,
    /// Drawn size, in device pixels.
    width: u32,
    height: u32,
}

impl Stamp {
    /// A stamp from SVG elements drawn in a `width` x `height` view box
    /// centred on the origin, rasterized for windows at `scale`.
    pub fn new(name: &str, width: f32, height: f32, body: &str, scale: f32) -> Self {
        let rasters = LEVELS
            .iter()
            .map(|level| {
                let w = (width * scale * level).ceil().max(1.) as u32;
                let h = (height * scale * level).ceil().max(1.) as u32;
                // GPUI rasterizes masks at twice the drawn size and scales them down.
                let svg = format!(
                    r#"<svg xmlns="http://www.w3.org/2000/svg" width="{}" height="{}" viewBox="{} {} {width} {height}" preserveAspectRatio="none">{body}</svg>"#,
                    w * 2,
                    h * 2,
                    -width / 2.,
                    -height / 2.,
                );
                Raster { key: format!("highway/{name}/{width}x{height}/{w}x{h}").into(), svg: svg.into_bytes(), width: w, height: h }
            })
            .collect();
        Self { width, height, rasters }
    }

    /// Paints the stamp centred at `center`, mapped by `map` (screen pixels
    /// per view box unit). Returns false when nothing was drawn.
    pub fn paint(&self, window: &mut Window, cx: &App, center: (f32, f32), map: Linear, color: Hsla) -> bool {
        let reach = map[0][0].abs().max(map[1][1].abs());
        let level = LEVELS.iter().rposition(|level| reach <= level * 1.5).unwrap_or(0);
        let raster = &self.rasters[level];

        // Put the raster on whole device pixels so GPUI draws it exactly where it is placed.
        let scale = window.scale_factor();
        let target = (center.0 * scale, center.1 * scale);
        let origin = ((target.0 - raster.width as f32 / 2.).round(), (target.1 - raster.height as f32 / 2.).round());
        let bounds = Bounds::new(
            point(px(origin.0 / scale), px(origin.1 / scale)),
            size(px(raster.width as f32 / scale), px(raster.height as f32 / scale)),
        );
        let raster_center = (origin.0 + raster.width as f32 / 2., origin.1 + raster.height as f32 / 2.);

        // Device pixels of the raster per view box unit, undone before applying `map`.
        let (kx, ky) = (raster.width as f32 / self.width, raster.height as f32 / self.height);
        let m = [[map[0][0] * scale / kx, map[0][1] * scale / ky], [map[1][0] * scale / kx, map[1][1] * scale / ky]];
        let transform = TransformationMatrix {
            rotation_scale: m,
            translation: [
                target.0 - m[0][0] * raster_center.0 - m[0][1] * raster_center.1,
                target.1 - m[1][0] * raster_center.0 - m[1][1] * raster_center.1,
            ],
        };
        window.paint_svg(bounds, raster.key.clone(), Some(&raster.svg), transform, color, cx).is_ok()
    }
}

/// Uniform scale as a linear map.
pub fn scaled(map: Linear, k: f32) -> Linear {
    [[map[0][0] * k, map[0][1] * k], [map[1][0] * k, map[1][1] * k]]
}

/// SVG for a white rounded rectangle centred on the origin. `fill` is a paint
/// (`white` or a gradient reference), `stroke` an outline width.
pub fn rounded_rect(w: f32, h: f32, r: f32, fill: &str, stroke: Option<f32>) -> String {
    let paint = match stroke {
        Some(width) => format!(r#"fill="none" stroke="white" stroke-width="{width}""#),
        None => format!(r#"fill="{fill}""#),
    };
    format!(r#"<rect x="{}" y="{}" width="{w}" height="{h}" rx="{r}" ry="{r}" {paint}/>"#, -w / 2., -h / 2.)
}

/// A gradient of opacity named `g`, running from the top left corner of the
/// shape's box towards `(x2, y2)` (0..1 of the box). `stops` are
/// `(offset, opacity)` pairs.
pub fn fade(x2: f32, y2: f32, stops: &[(f32, f32)]) -> String {
    let stops: String = stops
        .iter()
        .map(|(at, opacity)| format!(r#"<stop offset="{at}" stop-color="white" stop-opacity="{opacity}"/>"#))
        .collect();
    format!(r#"<defs><linearGradient id="g" x1="0" y1="0" x2="{x2}" y2="{y2}">{stops}</linearGradient></defs>"#)
}
