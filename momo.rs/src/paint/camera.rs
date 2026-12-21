use gpui::{Bounds, Pixels, Point, point, px, size};

use crate::document::{HEIGHT, WIDTH};

const MARGIN: Pixels = px(24.);

pub(super) struct Camera {
    viewport: Bounds<Pixels>,
    offset: Point<Pixels>,
    zoom: f32,
}

impl Camera {
    pub(super) fn new(viewport: Bounds<Pixels>) -> Self {
        Self {
            viewport,
            offset: Point::default(),
            zoom: 1.,
        }
    }

    /// Logical screen pixels per stamp pixel, including fit and pinch zoom.
    pub(super) fn scale(&self) -> Pixels {
        let (width, height) = (f32::from(WIDTH), f32::from(HEIGHT));
        ((self.viewport.size.width - px(20.)) / width)
            .min((self.viewport.size.height - px(72.)) / height)
            .clamp(px(64.) / width, px(800.) / width)
            * self.zoom
    }

    fn canvas(&self) -> Bounds<Pixels> {
        let scale = self.scale();
        Bounds::centered_at(
            self.viewport.center() + self.offset,
            size(scale * f32::from(WIDTH), scale * f32::from(HEIGHT)),
        )
    }

    pub(super) fn resize(&mut self, viewport: Bounds<Pixels>) {
        if self.viewport != viewport {
            let old_scale = self.scale();
            self.viewport = viewport;
            self.offset *= self.scale() / old_scale;
            self.constrain();
        }
    }

    pub(super) fn pan(&mut self, delta: Point<Pixels>) {
        self.offset += delta;
        self.constrain();
    }

    fn constrain(&mut self) {
        // Leave enough paper visible to grab even at the extremes of a pan.
        let limit =
            self.viewport.size.center() + self.canvas().size.center() - point(MARGIN, MARGIN);
        let limit = point(limit.x.max(px(0.)), limit.y.max(px(0.)));
        self.offset = self.offset.clamp(&(limit * -1.), &limit);
    }

    pub(super) fn wheel(&mut self, anchor: Point<Pixels>, delta: Pixels, control: bool) {
        // Browsers encode a pinch as Ctrl-wheel. Ordinary wheel steps are much larger.
        let distance = if control { px(100.) } else { px(500.) };
        self.pinch(anchor, (delta / distance).exp_m1());
    }

    pub(super) fn pinch(&mut self, anchor: Point<Pixels>, delta: f32) {
        let zoom = self.zoom.mul_add(delta, self.zoom).clamp(0.125, 16.);
        // Move the center so the document point under the pointer stays fixed.
        self.offset += (anchor - self.canvas().center()) * (1. - zoom / self.zoom);
        self.zoom = zoom;
        self.constrain();
    }

    /// Keep off-stamp samples so a held stroke follows the pointer back onto the paper.
    pub(super) fn position(&self, pointer: Point<Pixels>) -> [f32; 2] {
        let local = pointer - self.canvas().origin;
        let scale = self.scale();
        [local.x / scale, local.y / scale]
    }

    pub(super) fn quad_rect(&self, surface: Bounds<Pixels>) -> [f32; 4] {
        let canvas = self.canvas();
        let origin = canvas.origin - surface.origin;
        let size = surface.size;
        [
            origin.x / size.width,
            origin.y / size.height,
            canvas.size.width / size.width,
            canvas.size.height / size.height,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paper_fits_above_the_tray_but_can_pan_behind_it() {
        let origin = point(px(0.), px(56.));
        let surface = Bounds::new(origin, size(px(644.), px(700.)));
        let mut camera = Camera::new(Bounds::new(origin, size(px(644.), px(576.))));
        assert_eq!(camera.position(point(px(322.), px(344.))), [624., 504.]);
        camera.pan(point(px(0.), px(100.)));
        let [_, top, _, height] = camera.quad_rect(surface);
        assert_eq!(top, 136. / 700.);
        assert_eq!(height, 504. / 700.);
        assert_eq!(camera.position(point(px(70.), px(650.))), [120., 916.]);
    }

    #[test]
    fn wheel_zoom_keeps_the_point_under_the_mouse_and_reverses() {
        let mut camera = Camera::new(Bounds::new(
            point(px(0.), px(56.)),
            size(px(644.), px(576.)),
        ));
        let anchor = point(px(166.), px(218.));
        camera.wheel(anchor, px(100.), false);
        assert!(camera.scale() > px(0.5));
        let [x, y] = camera.position(anchor);
        assert!((x - 312.).abs() < 0.001 && (y - 252.).abs() < 0.001);
        camera.wheel(anchor, px(-100.), false);
        let [x, y] = camera.position(point(px(322.), px(344.)));
        assert!((x - 624.).abs() < 0.001 && (y - 504.).abs() < 0.001);
    }

    #[test]
    fn pointer_tracks_panned_paper_and_anchors_pinch() {
        let origin = point(px(0.), px(56.));
        let mut camera = Camera::new(Bounds::new(origin, size(px(644.), px(576.))));
        let pointer = point(px(166.), px(218.));
        assert_eq!(camera.scale() * 18., px(9.));
        assert_eq!(camera.position(pointer), [312., 252.]);
        assert_eq!(camera.position(point(px(634.), px(205.))), [1248., 226.]);
        assert_eq!(camera.position(point(px(4.), px(616.))), [-12., 1048.]);
        let center = point(px(322.), px(344.));
        camera.pinch(center, 0.5);
        camera.pinch(center, -1. / 3.);
        assert_eq!(camera.position(pointer), [312., 252.]);

        camera.pan(point(px(100.), px(-25.)));
        let anchor = point(px(266.), px(193.));
        camera.pinch(anchor, 1.);
        assert_eq!(camera.scale() * 18., px(18.));
        assert_eq!(camera.position(anchor), [312., 252.]);
        assert_eq!(camera.position(point(px(578.), px(445.))), [624., 504.]);
        camera.pinch(anchor, -0.5);
        assert_eq!(camera.position(point(px(110.), px(67.))), [0., 0.]);
    }
}
