//! Alt+Shift drag to rotate about the viewport center (port of `DragRotate.js`).

use super::*;

pub struct DragRotate {
    active: bool,
    pub condition: Condition,
    pub duration: f64,
    handling: bool,
    last_angle: Option<f64>,
}

impl DragRotate {
    pub fn new() -> Self {
        Self {
            active: true,
            condition: alt_shift_keys_only,
            duration: 250.0,
            handling: false,
            last_angle: None,
        }
    }
}

impl Default for DragRotate {
    fn default() -> Self {
        Self::new()
    }
}

impl PointerHandler for DragRotate {
    fn handling(&mut self) -> &mut bool {
        &mut self.handling
    }
    fn stop_down(&self, _handled: bool) -> bool {
        false
    }
    fn handle_down(&mut self, ie: &InputEvent, _ev: &PointerEvent, _ctx: &mut Ctx) -> bool {
        if mouse_only(ie) && mouse_action_button(ie) && (self.condition)(ie) {
            self.last_angle = None;
            return true;
        }
        false
    }
    fn handle_drag(&mut self, ie: &InputEvent, ev: &PointerEvent, ctx: &mut Ctx) {
        if !mouse_only(ie) || ctx.view.rotation_disabled() {
            return;
        }
        let theta = (ctx.size[1] / 2.0 - ev.pos[1]).atan2(ev.pos[0] - ctx.size[0] / 2.0);
        if let Some(last) = self.last_angle {
            adjust_rotation(ctx.view, ctx.size, -(theta - last), None);
        }
        self.last_angle = Some(theta);
    }
    fn handle_up(&mut self, ie: &InputEvent, _ev: &PointerEvent, ctx: &mut Ctx) -> bool {
        if !mouse_only(ie) {
            return true;
        }
        end_interaction(ctx.view, ctx.size, self.duration, 0, None);
        false
    }
}

impl Interaction for DragRotate {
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

    fn d(mods: Modifiers, x: f64, y: f64) -> InputEvent {
        InputEvent::PointerDown(PointerEvent::mouse(1, [x, y], 0.0).with_mods(mods))
    }

    #[test]
    fn alt_shift_drag_rotates() {
        let mut s = Interactions::new();
        s.push(Box::new(DragRotate::new()));
        let mut v = view();
        // viewport 200x100, center (100, 50): start right of center, move below it
        s.handle_event(&d(Modifiers::ALT_SHIFT, 150.0, 50.0), &mut v, SIZE);
        s.handle_event(&mv(1, 150.0, 50.0, 1.0), &mut v, SIZE);
        s.handle_event(&mv(1, 100.0, 100.0, 2.0), &mut v, SIZE);
        // theta goes 0 -> -90 deg (y down), rotation changes by +90 deg
        assert!(close(v.rotation(), FRAC_PI_2));
        s.handle_event(&up(1, 100.0, 100.0, 3.0), &mut v, SIZE);
    }

    #[test]
    fn plain_drag_does_not_rotate() {
        let mut s = Interactions::new();
        s.push(Box::new(DragRotate::new()));
        let mut v = view();
        s.handle_event(&d(Modifiers::NONE, 150.0, 50.0), &mut v, SIZE);
        s.handle_event(&mv(1, 100.0, 100.0, 2.0), &mut v, SIZE);
        assert_eq!(v.rotation(), 0.0);
    }

    #[test]
    fn release_snaps_rotation() {
        let mut s = Interactions::new();
        s.push(Box::new(DragRotate::new()));
        let mut v = view();
        v.rotation_constraint = Some(crate::constraints::create_snap_to_n(4.0));
        s.handle_event(&d(Modifiers::ALT_SHIFT, 150.0, 50.0), &mut v, SIZE);
        s.handle_event(&mv(1, 150.0, 50.0, 1.0), &mut v, SIZE);
        s.handle_event(&mv(1, 140.0, 70.0, 2.0), &mut v, SIZE);
        let r = v.rotation();
        assert!(r > 0.1 && r < FRAC_PI_2 / 2.0 + 0.01);
        s.handle_event(&up(1, 140.0, 70.0, 3.0), &mut v, SIZE);
        finish(&mut v);
        assert!(close(v.rotation(), 0.0));
    }

    #[test]
    fn disabled_rotation_ignored() {
        let mut s = Interactions::new();
        s.push(Box::new(DragRotate::new()));
        let mut v = view();
        v.rotation_constraint = Some(crate::constraints::disable_rotation());
        s.handle_event(&d(Modifiers::ALT_SHIFT, 150.0, 50.0), &mut v, SIZE);
        s.handle_event(&mv(1, 150.0, 50.0, 1.0), &mut v, SIZE);
        s.handle_event(&mv(1, 100.0, 100.0, 2.0), &mut v, SIZE);
        assert_eq!(v.rotation(), 0.0);
    }
}
