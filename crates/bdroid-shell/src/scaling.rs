// SPDX-License-Identifier: GPL-3.0-or-later
//! Mapping between the fixed Android output and the resizable host window.
//!
//! Guest input arrives in host-window pixels and is mapped back into guest logical
//! pixels; render elements are mapped the other way. `stretch` fills the window,
//! `fit` keeps the aspect ratio and letterboxes, `native` uses one host pixel per
//! guest pixel and centers the result.

use smithay::utils::{Logical, Physical, Point, Rectangle, Size};

use crate::config::ScaleArg;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScaleMode {
    Stretch,
    Fit,
    Native,
}

impl From<ScaleArg> for ScaleMode {
    fn from(value: ScaleArg) -> Self {
        match value {
            ScaleArg::Stretch => Self::Stretch,
            ScaleArg::Fit => Self::Fit,
            ScaleArg::Native => Self::Native,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Viewport {
    /// Horizontal and vertical guest-to-host scale.
    pub scale: Point<f64, Physical>,
    /// Host-window offset of the guest content, in physical pixels.
    pub offset: Point<f64, Physical>,
}

impl Viewport {
    pub fn new(mode: ScaleMode, host: Size<i32, Physical>, guest: Size<i32, Logical>) -> Self {
        let host_w = f64::from(host.w.max(1));
        let host_h = f64::from(host.h.max(1));
        let guest_w = f64::from(guest.w.max(1));
        let guest_h = f64::from(guest.h.max(1));

        let (sx, sy) = match mode {
            ScaleMode::Stretch => (host_w / guest_w, host_h / guest_h),
            ScaleMode::Fit => {
                let scale = (host_w / guest_w).min(host_h / guest_h);
                (scale, scale)
            }
            ScaleMode::Native => (1.0, 1.0),
        };

        let content_w = guest_w * sx;
        let content_h = guest_h * sy;
        let offset = Point::from(((host_w - content_w) / 2.0, (host_h - content_h) / 2.0));

        Self {
            scale: Point::from((sx, sy)),
            offset,
        }
    }

    /// Map the guest into a sub-rectangle of the host window, such as the area left
    /// beside the sidebar. The offset is relative to the area origin.
    pub fn in_area(
        mode: ScaleMode,
        area: Rectangle<i32, Physical>,
        guest: Size<i32, Logical>,
    ) -> Self {
        let mut viewport = Self::new(mode, area.size, guest);
        viewport.offset += area.loc.to_f64();
        viewport
    }

    /// Map a host-window position to guest logical coordinates. `None` means the
    /// pointer is in a letterbox/pillarbox bar, not over the guest.
    pub fn host_to_guest(
        &self,
        host: Point<f64, Physical>,
        guest: Size<i32, Logical>,
    ) -> Option<Point<f64, Logical>> {
        let x = (host.x - self.offset.x) / self.scale.x;
        let y = (host.y - self.offset.y) / self.scale.y;
        if x < 0.0 || y < 0.0 || x >= f64::from(guest.w.max(1)) || y >= f64::from(guest.h.max(1)) {
            return None;
        }
        Some(Point::from((x, y)))
    }

    /// Map an element geometry from guest physical pixels into the host window.
    ///
    /// Both edges are mapped and rounded independently, then the size is derived
    /// from them. Rounding the location and the size separately would let
    /// adjacent elements drift apart by a pixel (a visible seam) or overlap.
    pub fn map_geometry(&self, rect: Rectangle<i32, Physical>) -> Rectangle<i32, Physical> {
        let left = (self.offset.x + f64::from(rect.loc.x) * self.scale.x).round() as i32;
        let top = (self.offset.y + f64::from(rect.loc.y) * self.scale.y).round() as i32;
        let right = (self.offset.x
            + (f64::from(rect.loc.x) + f64::from(rect.size.w)) * self.scale.x)
            .round() as i32;
        let bottom = (self.offset.y
            + (f64::from(rect.loc.y) + f64::from(rect.size.h)) * self.scale.y)
            .round() as i32;

        Rectangle::new(
            Point::from((left, top)),
            Size::from(((right - left).max(1), (bottom - top).max(1))),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(w: i32, h: i32) -> Size<i32, Physical> {
        Size::from((w, h))
    }

    fn guest(w: i32, h: i32) -> Size<i32, Logical> {
        Size::from((w, h))
    }

    fn point(x: f64, y: f64) -> Point<f64, Physical> {
        Point::from((x, y))
    }

    #[test]
    fn stretch_maps_the_whole_window() {
        let vp = Viewport::new(ScaleMode::Stretch, host(1600, 900), guest(1280, 720));
        assert_eq!(vp.scale, Point::from((1.25, 1.25)));
        assert_eq!(vp.offset, Point::from((0.0, 0.0)));
        let mapped = vp.host_to_guest(point(800.0, 450.0), guest(1280, 720));
        assert_eq!(mapped, Some(Point::from((640.0, 360.0))));
        let rect = vp.map_geometry(Rectangle::new((10, 20).into(), (100, 50).into()));
        assert_eq!(rect, Rectangle::new((13, 25).into(), (125, 63).into()));
    }

    #[test]
    fn fit_offsets_the_mapped_content() {
        let vp = Viewport::new(ScaleMode::Fit, host(1600, 1000), guest(1280, 720));
        let rect = vp.map_geometry(Rectangle::new((0, 0).into(), (1280, 720).into()));
        assert_eq!(rect, Rectangle::new((0, 50).into(), (1600, 900).into()));
    }

    #[test]
    fn adjacent_elements_keep_a_shared_edge() {
        let vp = Viewport::new(ScaleMode::Stretch, host(1600, 900), guest(1280, 720));
        let left = vp.map_geometry(Rectangle::new((10, 20).into(), (10, 10).into()));
        let right = vp.map_geometry(Rectangle::new((20, 20).into(), (10, 10).into()));
        assert_eq!(left.loc.x + left.size.w, right.loc.x);
        assert_eq!(left.loc.y, right.loc.y);
        assert_eq!(left.size.h, right.size.h);
    }

    #[test]
    fn fit_letterboxes_and_rejects_the_bars() {
        let vp = Viewport::new(ScaleMode::Fit, host(1600, 1000), guest(1280, 720));
        assert_eq!(vp.scale, Point::from((1.25, 1.25)));
        assert_eq!(vp.offset, Point::from((0.0, 50.0)));
        assert_eq!(
            vp.host_to_guest(point(800.0, 500.0), guest(1280, 720)),
            Some(Point::from((640.0, 360.0)))
        );
        assert_eq!(vp.host_to_guest(point(800.0, 10.0), guest(1280, 720)), None);
    }

    #[test]
    fn native_centers_without_resampling() {
        let vp = Viewport::new(ScaleMode::Native, host(1600, 1000), guest(1280, 720));
        assert_eq!(vp.scale, Point::from((1.0, 1.0)));
        assert_eq!(vp.offset, Point::from((160.0, 140.0)));
        assert_eq!(
            vp.host_to_guest(point(800.0, 500.0), guest(1280, 720)),
            Some(Point::from((640.0, 360.0)))
        );
        assert_eq!(vp.host_to_guest(point(10.0, 10.0), guest(1280, 720)), None);
    }

    #[test]
    fn a_sidebar_area_shifts_the_guest_and_keeps_its_edges_clickable() {
        let area = Rectangle::new((56, 0).into(), Size::from((1224, 720)));
        let vp = Viewport::in_area(ScaleMode::Fit, area, guest(1280, 720));
        let rect = vp.map_geometry(Rectangle::new((0, 0).into(), (1280, 720).into()));
        assert_eq!(rect.loc.x, 56);
        assert_eq!(rect.loc.x + rect.size.w, 56 + 1224);
        assert_eq!(
            vp.host_to_guest(point(56.0, 360.0), guest(1280, 720)),
            Some(Point::from((0.0, 360.0)))
        );
        assert_eq!(vp.host_to_guest(point(55.9, 360.0), guest(1280, 720)), None);
    }

    #[test]
    fn fit_shrinks_below_one() {
        let vp = Viewport::new(ScaleMode::Fit, host(640, 360), guest(1280, 720));
        assert_eq!(vp.scale, Point::from((0.5, 0.5)));
        assert_eq!(vp.offset, Point::from((0.0, 0.0)));
        assert_eq!(
            vp.host_to_guest(point(320.0, 180.0), guest(1280, 720)),
            Some(Point::from((640.0, 360.0)))
        );
    }
}
