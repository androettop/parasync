//! The parts of the highway that do not move (body, lane tints, separators
//! and rails), rasterized into one image while the layout stays the same.

use super::geometry::Geometry;
use crate::theme;
use gpui::{point, px, size, App, Bounds, Corners, DevicePixels, RenderImage, SvgSize, Window};
use std::sync::Arc;

pub struct Backdrop {
    image: Arc<RenderImage>,
    /// Where the image goes, relative to the highway's origin.
    offset: (f32, f32),
    size: (f32, f32),
}

impl Backdrop {
    pub fn new(geo: &Geometry, origin: (f32, f32), scale: f32, cx: &App) -> Option<Self> {
        // The image covers the highway from its far end to the bottom of the screen.
        // On whole device pixels, so the image maps one to one onto the screen.
        let left = ((geo.x(-1., geo.min_z) - 4.) * scale).floor() / scale;
        let top = ((geo.y(1.) - 1.) * scale).floor() / scale;
        let (width, height) = (geo.x(1., geo.min_z) + 4. - left, geo.bottom - top);
        let (w, h) = ((width * scale).ceil() as i32, (height * scale).ceil() as i32);
        // SVG coordinates are device pixels inside the image.
        let at = |u: f32, z: f32| {
            let (x, y) = geo.point(u, z);
            ((x - left) * scale, (y - top) * scale)
        };
        let polygon = |points: &[(f32, f32)], fill: &str| {
            let points: String = points.iter().map(|(x, y)| format!("{x:.2},{y:.2} ")).collect();
            format!(r#"<polygon points="{points}" {fill}/>"#)
        };
        // Vertical gradient from the bottom of the highway to its far end.
        let (bottom, far) = (at(0., geo.min_z).1, at(0., 1.).1);
        let gradient = |id: &str, from: (u32, f32), to: (u32, f32)| {
            format!(
                r##"<linearGradient id="{id}" gradientUnits="userSpaceOnUse" x1="0" y1="{bottom}" x2="0" y2="{far}"><stop offset="0" stop-color="#{:06x}" stop-opacity="{}"/><stop offset="1" stop-color="#{:06x}" stop-opacity="{}"/></linearGradient>"##,
                from.0, from.1, to.0, to.1
            )
        };

        let mut svg =
            format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">"#);
        svg += "<defs>";
        svg += &gradient("body", (0x0d0d18, 0.92), (0x15152a, 0.55));
        svg += &gradient("rail", (theme::ACCENT, 0.9), (theme::CYAN, 0.15));
        svg += "</defs>";
        let strip = |u0, u1| [at(u0, geo.min_z), at(u1, geo.min_z), at(u1, 1.), at(u0, 1.)];
        svg += &polygon(&strip(-1., 1.), r#"fill="url(#body)""#);
        for lane in (1..geo.lanes).step_by(2) {
            svg +=
                &polygon(&strip(geo.lane_edge(lane), geo.lane_edge(lane + 1)), r#"fill="white" fill-opacity="0.018""#);
        }
        // A line that tapers towards the far end, `width` pixels wide at the bottom.
        let line = |u: f32, width: f32, taper: f32| {
            let ((x0, y0), (x1, y1)) = (at(u, geo.min_z), at(u, 1.));
            let (w0, w1) = (width * scale / 2., width * scale * taper / 2.);
            [(x0 - w0, y0), (x0 + w0, y0), (x1 + w1, y1), (x1 - w1, y1)]
        };
        for lane in 1..geo.lanes {
            svg += &polygon(&line(geo.lane_edge(lane), 1.2, 0.5), r#"fill="white" fill-opacity="0.07""#);
        }
        for side in [-1., 1.] {
            svg += &polygon(&line(side, 3.2, 0.4), r#"fill="url(#rail)""#);
        }
        svg += "</svg>";

        let renderer = cx.svg_renderer();
        let parsed =
            renderer.parse_svg(svg.as_bytes()).inspect_err(|err| log::error!("highway backdrop: {err}")).ok()?;
        let image = renderer.render_parsed(&parsed, SvgSize::ExactSize(size(DevicePixels(w), DevicePixels(h)))).ok()?;
        Some(Self { image, offset: (left - origin.0, top - origin.1), size: (w as f32 / scale, h as f32 / scale) })
    }

    pub fn paint(&self, origin: (f32, f32), window: &mut Window) {
        let bounds = Bounds::new(
            point(px(origin.0 + self.offset.0), px(origin.1 + self.offset.1)),
            size(px(self.size.0), px(self.size.1)),
        );
        let _ = window.paint_image(bounds, bounds, Corners::default(), self.image.clone(), 0, false);
    }

    /// Frees the image from the GPU atlas.
    pub fn release(self, window: &mut Window) {
        let _ = window.drop_image(self.image);
    }
}
