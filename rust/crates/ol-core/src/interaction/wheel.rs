//! Mouse wheel and trackpad zoom (port of `ol/interaction/MouseWheelZoom.js`).
//!
//! JS timeouts become deadlines that fire from `tick` (also called before
//! each dispatched event with the event's time).

use super::*;

const DELTA_LINE_MULTIPLIER: f64 = 40.0;
const DELTA_PAGE_MULTIPLIER: f64 = 300.0;
const TRACKPAD_PINCH_MULTIPLIER: f64 = 3.0;
/// Number of delta units per zoom level.
const DELTA_PER_ZOOM: f64 = 300.0;
/// Trackpad events further apart than this start a new gesture (ms).
const TRACKPAD_EVENT_GAP: f64 = 400.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WheelZoomMode {
    Trackpad,
    Wheel,
}

/// Delta in pixel units, as `MouseWheelZoom` normalises it.
pub fn normalize_delta(delta: f64, mode: WheelMode) -> f64 {
    match mode {
        WheelMode::Pixel => delta,
        WheelMode::Line => delta * DELTA_LINE_MULTIPLIER,
        WheelMode::Page => delta * DELTA_PAGE_MULTIPLIER,
    }
}

/// Small deltas look like a trackpad, large ones like a wheel.
pub fn detect_mode(delta: f64) -> WheelZoomMode {
    if delta.abs() < 4.0 {
        WheelZoomMode::Trackpad
    } else {
        WheelZoomMode::Wheel
    }
}

pub struct MouseWheelZoom {
    active: bool,
    /// Maximum zoom levels per wheel burst.
    pub max_delta: f64,
    /// Duration of the zoom animation (ms).
    pub duration: f64,
    /// Wait after the last wheel event before zooming (ms).
    pub timeout: f64,
    pub use_anchor: bool,
    pub constrain_resolution: bool,
    pub condition: Condition,
    total_delta: f64,
    last_delta: f64,
    last_anchor: Option<Coordinate>,
    start_time: Option<f64>,
    mode: Option<WheelZoomMode>,
    wheel_deadline: Option<f64>,
    trackpad_deadline: Option<f64>,
}

impl MouseWheelZoom {
    pub fn new() -> Self {
        Self {
            active: true,
            max_delta: 1.0,
            duration: 250.0,
            timeout: 80.0,
            use_anchor: true,
            constrain_resolution: false,
            condition: always,
            total_delta: 0.0,
            last_delta: 0.0,
            last_anchor: None,
            start_time: None,
            mode: None,
            wheel_deadline: None,
            trackpad_deadline: None,
        }
    }

    pub fn mode(&self) -> Option<WheelZoomMode> {
        self.mode
    }

    pub fn set_mouse_anchor(&mut self, use_anchor: bool) {
        self.use_anchor = use_anchor;
        if !use_anchor {
            self.last_anchor = None;
        }
    }

    fn anchor_coordinate(&self, view: &View, size: Size) -> Option<Coordinate> {
        self.last_anchor
            .map(|p| view.pixel_to_coordinate(p[0], p[1], size[0], size[1]))
    }

    fn end_trackpad(&mut self, view: &mut View, size: Size) {
        self.trackpad_deadline = None;
        let direction = if self.last_delta > 0.0 {
            1
        } else if self.last_delta < 0.0 {
            -1
        } else {
            0
        };
        let snap = self.constrain_resolution || view.constrain_resolution();
        let anchor = self.anchor_coordinate(view, size);
        end_interaction(
            view,
            size,
            if snap { 100.0 } else { 200.0 },
            direction,
            anchor,
        );
    }

    fn wheel_zoom(&mut self, view: &mut View, size: Size) {
        self.wheel_deadline = None;
        view.cancel_animations();
        let limit = self.max_delta * DELTA_PER_ZOOM;
        let mut delta = -self.total_delta.clamp(-limit, limit) / DELTA_PER_ZOOM;
        if view.constrain_resolution() || self.constrain_resolution {
            // The view snaps to zoom levels: zoom by exactly one.
            delta = if delta > 0.0 {
                1.0
            } else if delta < 0.0 {
                -1.0
            } else {
                0.0
            };
        }
        let anchor = self.anchor_coordinate(view, size);
        zoom_by_delta(view, delta, anchor, self.duration);
        self.mode = None;
        self.total_delta = 0.0;
        self.last_anchor = None;
        self.start_time = None;
    }
}

impl Default for MouseWheelZoom {
    fn default() -> Self {
        Self::new()
    }
}

impl Interaction for MouseWheelZoom {
    interaction_base!();

    fn handle_event(&mut self, ie: &InputEvent, ctx: &mut Ctx) -> Flow {
        let InputEvent::Wheel(w) = ie else {
            return Flow::Continue;
        };
        if !(self.condition)(ie) {
            return Flow::Continue;
        }
        // Browsers report trackpad pinch as a wheel event with ctrlKey.
        let is_pinch = w.mods.ctrl;
        if self.use_anchor {
            self.last_anchor = Some(w.pos);
        }
        let mut delta = normalize_delta(w.delta_y, w.mode);
        if delta == 0.0 {
            return Flow::Stop;
        }
        self.last_delta = delta;
        let now = w.time;
        let start = *self.start_time.get_or_insert(now);
        if self.mode.is_none() || now - start > TRACKPAD_EVENT_GAP {
            self.mode = Some(detect_mode(delta));
        }
        if self.mode == Some(WheelZoomMode::Trackpad) {
            if self.trackpad_deadline.is_none() {
                ctx.view.cancel_animations();
            }
            self.trackpad_deadline = Some(now + self.timeout);
            if is_pinch {
                delta *= TRACKPAD_PINCH_MULTIPLIER;
            }
            let anchor = self.anchor_coordinate(ctx.view, ctx.size);
            let ratio = 2f64.powf(delta / DELTA_PER_ZOOM);
            adjust_resolution(ctx.view, ctx.size, ratio, anchor);
            self.start_time = Some(now);
            return Flow::Stop;
        }
        self.total_delta += delta;
        let left = (self.timeout - (now - start)).max(0.0);
        self.wheel_deadline = Some(now + left);
        Flow::Stop
    }

    fn tick(&mut self, now: f64, view: &mut View, size: Size) {
        if self.wheel_deadline.is_some_and(|d| d <= now) {
            self.wheel_zoom(view, size);
        }
        if self.trackpad_deadline.is_some_and(|d| d <= now) {
            self.end_trackpad(view, size);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testutil::*;
    use super::*;

    fn wheel(dy: f64, mode: WheelMode, x: f64, y: f64, t: f64) -> InputEvent {
        InputEvent::Wheel(WheelEvent {
            pos: [x, y],
            time: t,
            delta_x: 0.0,
            delta_y: dy,
            mode,
            mods: Modifiers::NONE,
        })
    }

    fn set() -> Interactions {
        let mut s = Interactions::new();
        s.push(Box::new(MouseWheelZoom::new()));
        s
    }

    #[test]
    fn normalizes_delta_modes() {
        assert_eq!(normalize_delta(2.0, WheelMode::Pixel), 2.0);
        assert_eq!(normalize_delta(2.0, WheelMode::Line), 80.0);
        assert_eq!(normalize_delta(2.0, WheelMode::Page), 600.0);
        assert_eq!(detect_mode(3.9), WheelZoomMode::Trackpad);
        assert_eq!(detect_mode(-4.0), WheelZoomMode::Wheel);
    }

    #[test]
    fn wheel_zooms_after_timeout_about_pointer() {
        let mut s = set();
        let mut v = view();
        let anchor = v.pixel_to_coordinate(150.0, 20.0, SIZE[0], SIZE[1]);
        assert!(s.handle_event(
            &wheel(-100.0, WheelMode::Pixel, 150.0, 20.0, 0.0),
            &mut v,
            SIZE
        ));
        assert!(!v.is_animating());
        s.tick(79.0, &mut v, SIZE);
        assert!(!v.is_animating());
        s.tick(80.0, &mut v, SIZE);
        assert!(v.is_animating());
        finish(&mut v);
        // total -100 -> +1/3 zoom level
        assert!(close(v.zoom() - 0.0, v.zoom()));
        assert!(close(v.resolution(), 1.0 / 2f64.powf(1.0 / 3.0)));
        let p = v.coordinate_to_pixel(anchor, SIZE[0], SIZE[1]);
        assert!(close(p[0], 150.0) && close(p[1], 20.0));
    }

    #[test]
    fn wheel_deltas_accumulate_and_clamp() {
        let mut s = set();
        let mut v = view();
        for t in 0..5 {
            s.handle_event(
                &wheel(-100.0, WheelMode::Pixel, 100.0, 50.0, t as f64 * 10.0),
                &mut v,
                SIZE,
            );
        }
        s.tick(200.0, &mut v, SIZE);
        finish(&mut v);
        // total -500 clamps to one level
        assert!(close(v.resolution(), 0.5));
    }

    #[test]
    fn line_mode_zooms_out() {
        let mut s = set();
        let mut v = view();
        s.handle_event(&wheel(3.0, WheelMode::Line, 100.0, 50.0, 0.0), &mut v, SIZE);
        s.tick(100.0, &mut v, SIZE);
        finish(&mut v);
        // 3 lines = 120 -> -0.4 levels
        assert!(close(v.resolution(), 2f64.powf(0.4)));
    }

    #[test]
    fn constrained_view_zooms_one_level() {
        let mut s = set();
        let mut v = view();
        v.set_constrain_resolution(true);
        v.set_zoom(5.0);
        s.handle_event(
            &wheel(-100.0, WheelMode::Pixel, 100.0, 50.0, 0.0),
            &mut v,
            SIZE,
        );
        s.tick(100.0, &mut v, SIZE);
        finish(&mut v);
        assert!(close(v.zoom(), 6.0));
    }

    #[test]
    fn constrain_option_zooms_one_level() {
        let mut s = set();
        s.get_mut::<MouseWheelZoom>().unwrap().constrain_resolution = true;
        let mut v = view();
        v.set_zoom(5.0);
        s.handle_event(
            &wheel(50.0, WheelMode::Pixel, 100.0, 50.0, 0.0),
            &mut v,
            SIZE,
        );
        s.tick(100.0, &mut v, SIZE);
        finish(&mut v);
        assert!(close(v.zoom(), 4.0));
    }

    #[test]
    fn no_anchor_zooms_about_center() {
        let mut s = set();
        s.get_mut::<MouseWheelZoom>()
            .unwrap()
            .set_mouse_anchor(false);
        let mut v = view();
        s.handle_event(
            &wheel(-300.0, WheelMode::Pixel, 10.0, 10.0, 0.0),
            &mut v,
            SIZE,
        );
        s.tick(100.0, &mut v, SIZE);
        finish(&mut v);
        assert!(close(v.resolution(), 0.5));
        assert!(close(v.center()[0], 0.0) && close(v.center()[1], 0.0));
    }

    #[test]
    fn trackpad_zooms_immediately_and_snaps_at_end() {
        let mut s = set();
        let mut v = view();
        v.set_constrain_resolution(true);
        v.set_zoom(3.0);
        s.handle_event(
            &wheel(-1.0, WheelMode::Pixel, 100.0, 50.0, 0.0),
            &mut v,
            SIZE,
        );
        assert_eq!(
            s.get::<MouseWheelZoom>().unwrap().mode(),
            Some(WheelZoomMode::Trackpad)
        );
        // zoomed a little without snapping
        assert!(v.zoom() > 3.0 && v.zoom() < 3.01);
        for t in 1..20 {
            s.handle_event(
                &wheel(-3.0, WheelMode::Pixel, 100.0, 50.0, t as f64 * 10.0),
                &mut v,
                SIZE,
            );
        }
        let z = v.zoom();
        assert!(z > 3.1 && z < 4.0);
        s.tick(190.0 + 80.0, &mut v, SIZE);
        finish(&mut v);
        assert!(close(v.zoom(), 4.0));
    }

    #[test]
    fn trackpad_pinch_gesture_is_amplified() {
        let mut a = set();
        let mut b = set();
        let (mut va, mut vb) = (view(), view());
        a.handle_event(
            &wheel(-2.0, WheelMode::Pixel, 100.0, 50.0, 0.0),
            &mut va,
            SIZE,
        );
        let mut e = wheel(-2.0, WheelMode::Pixel, 100.0, 50.0, 0.0);
        if let InputEvent::Wheel(w) = &mut e {
            w.mods.ctrl = true;
        }
        b.handle_event(&e, &mut vb, SIZE);
        let za = -va.resolution().log2();
        let zb = -vb.resolution().log2();
        assert!(close(zb / za, 3.0));
    }

    #[test]
    fn trackpad_gap_redetects_mode() {
        let mut s = set();
        let mut v = view();
        s.handle_event(&wheel(-1.0, WheelMode::Pixel, 0.0, 0.0, 0.0), &mut v, SIZE);
        assert_eq!(
            s.get::<MouseWheelZoom>().unwrap().mode(),
            Some(WheelZoomMode::Trackpad)
        );
        // 500 ms later (past the gap, and the trackpad deadline fired): a big delta is a wheel
        s.handle_event(
            &wheel(-100.0, WheelMode::Pixel, 0.0, 0.0, 500.0),
            &mut v,
            SIZE,
        );
        assert_eq!(
            s.get::<MouseWheelZoom>().unwrap().mode(),
            Some(WheelZoomMode::Wheel)
        );
    }

    #[test]
    fn zero_delta_and_other_events() {
        let mut s = set();
        let mut v = view();
        assert!(s.handle_event(&wheel(0.0, WheelMode::Pixel, 0.0, 0.0, 0.0), &mut v, SIZE));
        assert!(!s.handle_event(&down(1, 0.0, 0.0, 0.0), &mut v, SIZE));
        assert_eq!(v.resolution(), 1.0);
    }

    #[test]
    fn wheel_cancels_running_animation() {
        let mut s = set();
        let mut v = view();
        v.animate(AnimateOptions {
            center: Some([500.0, 0.0]),
            ..Default::default()
        });
        s.handle_event(
            &wheel(-100.0, WheelMode::Pixel, 100.0, 50.0, 0.0),
            &mut v,
            SIZE,
        );
        s.tick(100.0, &mut v, SIZE);
        finish(&mut v);
        assert_eq!(v.center(), [0.0, 0.0]);
    }
}
