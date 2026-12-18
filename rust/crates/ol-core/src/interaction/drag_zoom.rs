//! Shift+drag box zoom (ports `DragZoom.js` on top of `DragBox.js`).

use super::*;

/// Box state reported to the host so it can draw the rubber band.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DragBoxState {
    pub start: Coordinate,
    pub end: Coordinate,
}

pub struct DragZoom {
    active: bool,
    pub condition: Condition,
    pub duration: f64,
    /// Zoom out instead of in.
    pub out: bool,
    /// Minimum squared diagonal of the box, in css px squared (`minArea`).
    pub min_area: f64,
    handling: bool,
    box_: Option<DragBoxState>,
}

impl DragZoom {
    pub fn new() -> Self {
        Self {
            active: true,
            condition: shift_key_only,
            duration: 200.0,
            out: false,
            min_area: 64.0,
            handling: false,
            box_: None,
        }
    }

    /// The box being dragged, if any.
    pub fn current_box(&self) -> Option<DragBoxState> {
        self.box_
    }
}

impl Default for DragZoom {
    fn default() -> Self {
        Self::new()
    }
}

/// Resolution and center pixel after zooming to a screen-aligned box.
/// `ratio` is the box size over the viewport size (larger of both axes).
pub fn box_zoom_resolution(resolution: f64, box_size: [f64; 2], viewport: Size, out: bool) -> f64 {
    let ratio = (box_size[0] / viewport[0]).max(box_size[1] / viewport[1]);
    if out {
        resolution / ratio
    } else {
        resolution * ratio
    }
}

impl PointerHandler for DragZoom {
    fn handling(&mut self) -> &mut bool {
        &mut self.handling
    }
    fn handle_down(&mut self, ie: &InputEvent, ev: &PointerEvent, _ctx: &mut Ctx) -> bool {
        if mouse_action_button(ie) && (self.condition)(ie) {
            self.box_ = Some(DragBoxState {
                start: ev.pos,
                end: ev.pos,
            });
            return true;
        }
        false
    }
    fn handle_drag(&mut self, _ie: &InputEvent, ev: &PointerEvent, _ctx: &mut Ctx) {
        if let Some(b) = &mut self.box_ {
            b.end = ev.pos;
        }
    }
    fn handle_up(&mut self, _ie: &InputEvent, ev: &PointerEvent, ctx: &mut Ctx) -> bool {
        let Some(b) = self.box_.take() else {
            return false;
        };
        let (dx, dy) = (
            (ev.pos[0] - b.start[0]).abs(),
            (ev.pos[1] - b.start[1]).abs(),
        );
        if dx * dx + dy * dy >= self.min_area {
            let mid = [
                (ev.pos[0] + b.start[0]) / 2.0,
                (ev.pos[1] + b.start[1]) / 2.0,
            ];
            let res = box_zoom_resolution(ctx.view.resolution(), [dx, dy], ctx.size, self.out);
            let res = ctx.view.constrained_resolution(res, 0);
            let center = ctx.view.constrained_center(pixel_to_coordinate(ctx, mid));
            ctx.view.cancel_animations();
            ctx.view.animate(AnimateOptions {
                center: Some(center),
                resolution: Some(res),
                duration: self.duration,
                easing: easing::ease_out,
                ..Default::default()
            });
        }
        false
    }
}

impl Interaction for DragZoom {
    interaction_base!();
    fn handle_event(&mut self, ev: &InputEvent, ctx: &mut Ctx) -> Flow {
        dispatch_pointer(self, ev, ctx)
    }
}

#[cfg(test)]
mod tests {
    use super::super::testutil::*;
    use super::*;

    fn sd(x: f64, y: f64) -> InputEvent {
        InputEvent::PointerDown(PointerEvent::mouse(1, [x, y], 0.0).with_mods(Modifiers::SHIFT))
    }

    #[test]
    fn box_math() {
        assert!(close(
            box_zoom_resolution(2.0, [50.0, 10.0], [200.0, 100.0], false),
            0.5
        ));
        assert!(close(
            box_zoom_resolution(2.0, [50.0, 10.0], [200.0, 100.0], true),
            8.0
        ));
    }

    #[test]
    fn shift_drag_zooms_to_box() {
        let mut s = Interactions::new();
        s.push(Box::new(DragZoom::new()));
        let mut v = view();
        assert!(s.handle_event(&sd(20.0, 10.0), &mut v, SIZE));
        s.handle_event(&mv(1, 120.0, 60.0, 1.0), &mut v, SIZE);
        assert!(s.get::<DragZoom>().unwrap().current_box().is_some());
        s.handle_event(&up(1, 120.0, 60.0, 2.0), &mut v, SIZE);
        assert!(s.get::<DragZoom>().unwrap().current_box().is_none());
        finish(&mut v);
        // 100x50 box in a 200x100 viewport: half the resolution, centered on the box
        assert!(close(v.resolution(), 0.5));
        // box center (70, 35) is 30 px left of / 15 px above the viewport center
        assert!(close(v.center()[0], -30.0) && close(v.center()[1], 15.0));
    }

    #[test]
    fn zoom_out_box() {
        let mut s = Interactions::new();
        let mut z = DragZoom::new();
        z.out = true;
        s.push(Box::new(z));
        let mut v = view();
        s.handle_event(&sd(50.0, 25.0), &mut v, SIZE);
        s.handle_event(&up(1, 150.0, 75.0, 2.0), &mut v, SIZE);
        finish(&mut v);
        assert!(close(v.resolution(), 2.0));
    }

    #[test]
    fn small_box_is_cancelled() {
        let mut s = Interactions::new();
        s.push(Box::new(DragZoom::new()));
        let mut v = view();
        s.handle_event(&sd(50.0, 25.0), &mut v, SIZE);
        s.handle_event(&up(1, 53.0, 27.0, 2.0), &mut v, SIZE);
        assert!(!v.is_animating());
        assert_eq!(v.resolution(), 1.0);
    }

    #[test]
    fn requires_shift() {
        let mut s = Interactions::new();
        s.push(Box::new(DragZoom::new()));
        let mut v = view();
        assert!(!s.handle_event(&down(1, 20.0, 10.0, 0.0), &mut v, SIZE));
        s.handle_event(&up(1, 120.0, 60.0, 2.0), &mut v, SIZE);
        assert!(!v.is_animating());
    }

    #[test]
    fn result_is_constrained() {
        let mut s = Interactions::new();
        s.push(Box::new(DragZoom::new()));
        let mut v = view();
        v.set_constrain_resolution(true);
        v.set_zoom(3.0);
        s.handle_event(&sd(20.0, 10.0), &mut v, SIZE);
        s.handle_event(&up(1, 170.0, 85.0, 2.0), &mut v, SIZE);
        finish(&mut v);
        // ratio 0.75 -> zoom 3.415 -> snaps to 3
        assert!(close(v.zoom(), 3.0));
    }
}
