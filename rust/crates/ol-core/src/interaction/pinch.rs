//! Two-pointer pinch gestures (ports of `PinchZoom.js` and `PinchRotate.js`).

use super::*;

/// Distance between the first two pointers.
pub fn pinch_distance(p: &[Pointer]) -> f64 {
    let dx = p[0].pos[0] - p[1].pos[0];
    let dy = p[0].pos[1] - p[1].pos[1];
    (dx * dx + dy * dy).sqrt()
}

/// Angle of the line from the first to the second pointer.
pub fn pinch_angle(p: &[Pointer]) -> f64 {
    (p[1].pos[1] - p[0].pos[1]).atan2(p[1].pos[0] - p[0].pos[0])
}

/// Resolution ratio for a change of finger distance.
pub fn pinch_scale_delta(last_distance: f64, distance: f64) -> f64 {
    last_distance / distance
}

pub struct PinchZoom {
    active: bool,
    /// Duration of the snap animation at the end (ms).
    pub duration: f64,
    handling: bool,
    last_distance: Option<f64>,
    last_scale_delta: f64,
}

impl PinchZoom {
    pub fn new() -> Self {
        Self {
            active: true,
            duration: 400.0,
            handling: false,
            last_distance: None,
            last_scale_delta: 1.0,
        }
    }
}

impl Default for PinchZoom {
    fn default() -> Self {
        Self::new()
    }
}

impl PointerHandler for PinchZoom {
    fn handling(&mut self) -> &mut bool {
        &mut self.handling
    }
    fn stop_down(&self, _handled: bool) -> bool {
        false
    }
    fn handle_down(&mut self, _ie: &InputEvent, _ev: &PointerEvent, ctx: &mut Ctx) -> bool {
        if ctx.pointers.len() >= 2 {
            self.last_distance = None;
            self.last_scale_delta = 1.0;
            return true;
        }
        false
    }
    fn handle_drag(&mut self, _ie: &InputEvent, _ev: &PointerEvent, ctx: &mut Ctx) {
        if ctx.pointers.len() < 2 {
            return;
        }
        let distance = pinch_distance(ctx.pointers);
        let mut scale_delta = 1.0;
        if let Some(last) = self.last_distance {
            if distance > 0.0 {
                scale_delta = pinch_scale_delta(last, distance);
            }
        }
        self.last_distance = Some(distance);
        if scale_delta != 1.0 {
            self.last_scale_delta = scale_delta;
        }
        let anchor = pixel_to_coordinate(ctx, centroid(ctx.pointers));
        // Bypasses the resolution snapping.
        adjust_resolution(ctx.view, ctx.size, scale_delta, Some(anchor));
    }
    fn handle_up(&mut self, _ie: &InputEvent, _ev: &PointerEvent, ctx: &mut Ctx) -> bool {
        if ctx.pointers.len() < 2 {
            let direction = if self.last_scale_delta > 1.0 { 1 } else { -1 };
            end_interaction(ctx.view, ctx.size, self.duration, direction, None);
            return false;
        }
        true
    }
}

impl Interaction for PinchZoom {
    interaction_base!();
    fn handle_event(&mut self, ev: &InputEvent, ctx: &mut Ctx) -> Flow {
        dispatch_pointer(self, ev, ctx)
    }
}

pub struct PinchRotate {
    active: bool,
    /// Rotation (radians) that must accumulate before rotating starts.
    pub threshold: f64,
    pub duration: f64,
    handling: bool,
    last_angle: Option<f64>,
    rotating: bool,
    rotation_delta: f64,
}

impl PinchRotate {
    pub fn new() -> Self {
        Self {
            active: true,
            threshold: 0.3,
            duration: 250.0,
            handling: false,
            last_angle: None,
            rotating: false,
            rotation_delta: 0.0,
        }
    }
}

impl Default for PinchRotate {
    fn default() -> Self {
        Self::new()
    }
}

impl PointerHandler for PinchRotate {
    fn handling(&mut self) -> &mut bool {
        &mut self.handling
    }
    fn stop_down(&self, _handled: bool) -> bool {
        false
    }
    fn handle_down(&mut self, _ie: &InputEvent, _ev: &PointerEvent, ctx: &mut Ctx) -> bool {
        if ctx.pointers.len() >= 2 {
            self.last_angle = None;
            self.rotating = false;
            self.rotation_delta = 0.0;
            return true;
        }
        false
    }
    fn handle_drag(&mut self, _ie: &InputEvent, _ev: &PointerEvent, ctx: &mut Ctx) {
        if ctx.pointers.len() < 2 {
            return;
        }
        let angle = pinch_angle(ctx.pointers);
        let mut delta_angle = 0.0;
        if let Some(last) = self.last_angle {
            let d = angle - last;
            self.rotation_delta += d;
            if !self.rotating && self.rotation_delta.abs() > self.threshold {
                self.rotating = true;
            }
            delta_angle = d;
        }
        self.last_angle = Some(angle);
        if ctx.view.rotation_disabled() {
            return;
        }
        if self.rotating {
            let anchor = pixel_to_coordinate(ctx, centroid(ctx.pointers));
            adjust_rotation(ctx.view, ctx.size, delta_angle, Some(anchor));
        }
    }
    fn handle_up(&mut self, _ie: &InputEvent, _ev: &PointerEvent, ctx: &mut Ctx) -> bool {
        if ctx.pointers.len() < 2 {
            end_interaction(ctx.view, ctx.size, self.duration, 0, None);
            return false;
        }
        true
    }
}

impl Interaction for PinchRotate {
    interaction_base!();
    fn handle_event(&mut self, ev: &InputEvent, ctx: &mut Ctx) -> Flow {
        dispatch_pointer(self, ev, ctx)
    }
}

#[cfg(test)]
mod tests {
    use super::super::testutil::*;
    use super::*;
    use std::f64::consts::FRAC_PI_2;

    fn ptr(id: i64, x: f64, y: f64) -> Pointer {
        Pointer { id, pos: [x, y] }
    }

    #[test]
    fn pinch_math() {
        let p = [ptr(1, 0.0, 0.0), ptr(2, 3.0, 4.0)];
        assert!(close(pinch_distance(&p), 5.0));
        assert!(close(pinch_angle(&p), 4f64.atan2(3.0)));
        // fingers move apart: distance doubles, resolution halves
        assert!(close(pinch_scale_delta(5.0, 10.0), 0.5));
        assert!(close(
            pinch_angle(&[ptr(1, 0.0, 0.0), ptr(2, 0.0, 1.0)]),
            FRAC_PI_2
        ));
    }

    fn set() -> Interactions {
        let mut s = Interactions::new();
        s.push(Box::new(PinchZoom::new()));
        s.push(Box::new(PinchRotate::new()));
        s
    }

    #[test]
    fn spreading_fingers_zooms_in_about_centroid() {
        let mut s = set();
        let mut v = view();
        // after the last move the centroid is at (110, 50)
        let anchor = v.pixel_to_coordinate(110.0, 50.0, SIZE[0], SIZE[1]);
        for e in [
            tdown(1, 90.0, 50.0, 0.0),
            tdown(2, 110.0, 50.0, 1.0),
            tmv(2, 110.0, 50.0, 2.0), // baseline: first drag only records
            tmv(2, 130.0, 50.0, 11.0),
        ] {
            s.handle_event(&e, &mut v, SIZE);
        }
        // distance 20 -> 40
        assert!(close(v.resolution(), 0.5));
        let p = v.coordinate_to_pixel(anchor, SIZE[0], SIZE[1]);
        assert!(close(p[0], 110.0) && close(p[1], 50.0));
    }

    #[test]
    fn end_snaps_when_constrained() {
        let mut s = set();
        let mut v = view();
        v.set_constrain_resolution(true);
        v.set_zoom(3.0);
        for e in [
            tdown(1, 90.0, 50.0, 0.0),
            tdown(2, 110.0, 50.0, 1.0),
            tmv(2, 110.0, 50.0, 2.0), // baseline: first drag only records
            tmv(2, 120.0, 50.0, 11.0),
            tup(2, 120.0, 50.0, 20.0),
        ] {
            s.handle_event(&e, &mut v, SIZE);
        }
        // zoom is now ~3.8 (not snapped while moving); animation snaps up
        assert!(v.zoom() > 3.5 && v.zoom() < 4.0);
        finish(&mut v);
        assert!(close(v.zoom(), 4.0));
    }

    #[test]
    fn rotation_needs_threshold_then_follows() {
        let mut s = set();
        let mut v = view();
        for e in [tdown(1, 90.0, 50.0, 0.0), tdown(2, 110.0, 50.0, 1.0)] {
            s.handle_event(&e, &mut v, SIZE);
        }
        s.handle_event(&tmv(2, 110.0, 50.0, 2.0), &mut v, SIZE);
        // small twist below 0.3 rad: no rotation
        let (dx, dy) = (10.0 * 0.1f64.cos(), 10.0 * 0.1f64.sin());
        s.handle_event(&tmv(2, 90.0 + 2.0 * dx, 50.0 + 2.0 * dy, 5.0), &mut v, SIZE);
        assert_eq!(v.rotation(), 0.0);
        // twist to 0.5 rad total: rotates by the latest delta only
        let (dx, dy) = (10.0 * 0.5f64.cos(), 10.0 * 0.5f64.sin());
        s.handle_event(&tmv(2, 90.0 + 2.0 * dx, 50.0 + 2.0 * dy, 6.0), &mut v, SIZE);
        assert!(close(v.rotation(), 0.4));
    }

    #[test]
    fn rotation_disabled_by_constraint() {
        let mut s = set();
        let mut v = view();
        v.rotation_constraint = Some(crate::constraints::disable_rotation());
        for e in [
            tdown(1, 90.0, 50.0, 0.0),
            tdown(2, 110.0, 50.0, 1.0),
            tmv(2, 100.0, 60.0, 5.0),
            tmv(2, 90.0, 50.0, 6.0),
        ] {
            s.handle_event(&e, &mut v, SIZE);
        }
        assert_eq!(v.rotation(), 0.0);
    }

    #[test]
    fn rotate_anchor_stays_fixed() {
        let mut s = Interactions::new();
        s.push(Box::new(PinchRotate::new()));
        let mut v = View::new([30.0, 10.0], 1.0);
        // the centroid ends at (90, 60)
        let anchor = v.pixel_to_coordinate(90.0, 60.0, SIZE[0], SIZE[1]);
        for e in [
            tdown(1, 90.0, 50.0, 0.0),
            tdown(2, 110.0, 50.0, 1.0),
            tmv(2, 110.0, 50.0, 2.0), // baseline: first drag only records
            tmv(2, 90.0, 70.0, 5.0),  // 90 degrees
        ] {
            s.handle_event(&e, &mut v, SIZE);
        }
        assert!(close(v.rotation(), FRAC_PI_2));
        let p = v.coordinate_to_pixel(anchor, SIZE[0], SIZE[1]);
        assert!(close(p[0], 90.0) && close(p[1], 60.0));
    }

    #[test]
    fn single_pointer_is_ignored() {
        let mut s = set();
        let mut v = view();
        s.handle_event(&tdown(1, 90.0, 50.0, 0.0), &mut v, SIZE);
        s.handle_event(&tmv(1, 10.0, 50.0, 5.0), &mut v, SIZE);
        assert_eq!(v.resolution(), 1.0);
    }
}
