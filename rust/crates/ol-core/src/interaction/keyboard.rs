//! Keyboard interactions (ports of `KeyboardPan.js` and `KeyboardZoom.js`).

use super::*;

fn pan_condition(e: &InputEvent) -> bool {
    no_modifier_keys(e) && target_not_editable(e)
}

fn zoom_condition(e: &InputEvent) -> bool {
    target_not_editable(e) && !platform_modifier_key(e)
}

pub struct KeyboardPan {
    active: bool,
    pub condition: Condition,
    pub duration: f64,
    /// Pixels moved per key press.
    pub pixel_delta: f64,
}

impl KeyboardPan {
    pub fn new() -> Self {
        Self {
            active: true,
            condition: pan_condition,
            duration: 100.0,
            pixel_delta: 128.0,
        }
    }
}

impl Default for KeyboardPan {
    fn default() -> Self {
        Self::new()
    }
}

impl Interaction for KeyboardPan {
    interaction_base!();
    fn handle_event(&mut self, ev: &InputEvent, ctx: &mut Ctx) -> Flow {
        let InputEvent::KeyDown(k) = ev else {
            return Flow::Continue;
        };
        if !(self.condition)(ev) {
            return Flow::Continue;
        }
        let d = ctx.view.resolution() * self.pixel_delta;
        let mut delta = match k.key.as_str() {
            "ArrowDown" => [0.0, -d],
            "ArrowLeft" => [-d, 0.0],
            "ArrowRight" => [d, 0.0],
            "ArrowUp" => [0.0, d],
            _ => return Flow::Continue,
        };
        crate::coordinate::rotate(&mut delta, ctx.view.rotation());
        pan(ctx.view, delta, self.duration);
        Flow::Stop
    }
}

pub struct KeyboardZoom {
    active: bool,
    pub condition: Condition,
    pub duration: f64,
    /// Zoom levels per key press.
    pub delta: f64,
}

impl KeyboardZoom {
    pub fn new() -> Self {
        Self {
            active: true,
            condition: zoom_condition,
            duration: 100.0,
            delta: 1.0,
        }
    }
}

impl Default for KeyboardZoom {
    fn default() -> Self {
        Self::new()
    }
}

impl Interaction for KeyboardZoom {
    interaction_base!();
    fn handle_event(&mut self, ev: &InputEvent, ctx: &mut Ctx) -> Flow {
        let InputEvent::KeyDown(k) = ev else {
            return Flow::Continue;
        };
        if !(self.condition)(ev) {
            return Flow::Continue;
        }
        let delta = match k.key.as_str() {
            "+" => self.delta,
            "-" => -self.delta,
            _ => return Flow::Continue,
        };
        zoom_by_delta(ctx.view, delta, None, self.duration);
        Flow::Stop
    }
}

#[cfg(test)]
mod tests {
    use super::super::testutil::*;
    use super::*;

    fn key(k: &str) -> InputEvent {
        InputEvent::KeyDown(KeyEvent::new(k))
    }

    #[test]
    fn arrows_pan_by_pixel_delta() {
        let mut s = Interactions::new();
        s.push(Box::new(KeyboardPan::new()));
        let mut v = View::new([0.0, 0.0], 2.0);
        assert!(s.handle_event(&key("ArrowRight"), &mut v, SIZE));
        finish(&mut v);
        assert!(close(v.center()[0], 256.0) && close(v.center()[1], 0.0));
        s.handle_event(&key("ArrowUp"), &mut v, SIZE);
        finish(&mut v);
        assert!(close(v.center()[1], 256.0));
        s.handle_event(&key("ArrowLeft"), &mut v, SIZE);
        finish(&mut v);
        s.handle_event(&key("ArrowDown"), &mut v, SIZE);
        finish(&mut v);
        assert!(close(v.center()[0], 0.0) && close(v.center()[1], 0.0));
    }

    #[test]
    fn pan_is_rotated_and_linear() {
        let mut s = Interactions::new();
        s.push(Box::new(KeyboardPan::new()));
        let mut v = view();
        v.set_rotation(std::f64::consts::FRAC_PI_2);
        s.handle_event(&key("ArrowRight"), &mut v, SIZE);
        v.advance_animations(0.0);
        v.advance_animations(50.0);
        assert!(close(v.center()[1], 64.0));
        finish(&mut v);
        assert!(close(v.center()[1], 128.0) && close(v.center()[0], 0.0));
    }

    #[test]
    fn pan_ignores_modifiers_editable_and_other_keys() {
        let mut s = Interactions::new();
        s.push(Box::new(KeyboardPan::new()));
        let mut v = view();
        let mut k = KeyEvent::new("ArrowUp");
        k.mods = Modifiers::SHIFT;
        assert!(!s.handle_event(&InputEvent::KeyDown(k), &mut v, SIZE));
        let mut k = KeyEvent::new("ArrowUp");
        k.target_editable = true;
        assert!(!s.handle_event(&InputEvent::KeyDown(k), &mut v, SIZE));
        assert!(!s.handle_event(&key("a"), &mut v, SIZE));
        assert!(!v.is_animating());
    }

    #[test]
    fn plus_minus_zoom() {
        let mut s = Interactions::new();
        s.push(Box::new(KeyboardZoom::new()));
        let mut v = view();
        assert!(s.handle_event(&key("+"), &mut v, SIZE));
        finish(&mut v);
        assert!(close(v.resolution(), 0.5));
        s.handle_event(&key("-"), &mut v, SIZE);
        finish(&mut v);
        s.handle_event(&key("-"), &mut v, SIZE);
        finish(&mut v);
        assert!(close(v.resolution(), 2.0));
    }

    #[test]
    fn zoom_ignores_platform_modifier() {
        let mut s = Interactions::new();
        s.push(Box::new(KeyboardZoom::new()));
        let mut v = view();
        let mut k = KeyEvent::new("+");
        k.mods.ctrl = true;
        assert!(!s.handle_event(&InputEvent::KeyDown(k), &mut v, SIZE));
        assert!(!v.is_animating());
    }
}
