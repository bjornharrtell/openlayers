//! Drag to pan with optional kinetic inertia (port of `ol/interaction/DragPan.js`).

use super::*;

pub struct DragPan {
    active: bool,
    pub kinetic: Option<Kinetic>,
    pub condition: Condition,
    /// Duration of the inertia animation (ms).
    pub kinetic_duration: f64,
    handling: bool,
    last_centroid: Option<Coordinate>,
    last_pointers: usize,
    no_kinetic: bool,
}

impl DragPan {
    pub fn new(kinetic: Option<Kinetic>) -> Self {
        fn cond(e: &InputEvent) -> bool {
            no_modifier_keys(e) && primary_action(e)
        }
        Self {
            active: true,
            kinetic,
            condition: cond,
            kinetic_duration: 500.0,
            handling: false,
            last_centroid: None,
            last_pointers: 0,
            no_kinetic: false,
        }
    }
}

impl PointerHandler for DragPan {
    fn handling(&mut self) -> &mut bool {
        &mut self.handling
    }

    fn stop_down(&self, _handled: bool) -> bool {
        false
    }

    fn handle_down(&mut self, ie: &InputEvent, _ev: &PointerEvent, ctx: &mut Ctx) -> bool {
        if !ctx.pointers.is_empty() && (self.condition)(ie) {
            self.last_centroid = None;
            ctx.view.cancel_animations();
            if let Some(k) = &mut self.kinetic {
                k.begin();
            }
            // No kinetic once more than one pointer is down, to avoid
            // nasty pans after a pinch.
            self.no_kinetic = ctx.pointers.len() > 1;
            return true;
        }
        false
    }

    fn handle_drag(&mut self, _ie: &InputEvent, ev: &PointerEvent, ctx: &mut Ctx) {
        let centroid = centroid(ctx.pointers);
        if ctx.pointers.len() == self.last_pointers {
            if let Some(k) = &mut self.kinetic {
                k.update(centroid[0], centroid[1], ev.time);
            }
            if let Some(last) = self.last_centroid {
                ctx.view
                    .pan_pixels(centroid[0] - last[0], centroid[1] - last[1]);
            }
        } else if let Some(k) = &mut self.kinetic {
            // Do not overestimate the energy after one finger down, tiny
            // drag, second finger down.
            k.begin();
        }
        self.last_centroid = Some(centroid);
        self.last_pointers = ctx.pointers.len();
    }

    fn handle_up(&mut self, _ie: &InputEvent, ev: &PointerEvent, ctx: &mut Ctx) -> bool {
        if ctx.pointers.is_empty() {
            if let Some(k) = &mut self.kinetic {
                if !self.no_kinetic && k.end(ev.time) {
                    let (w, h) = (ctx.size[0], ctx.size[1]);
                    let (distance, angle) = (k.distance(), k.angle());
                    let c = ctx.view.center();
                    let px = ctx.view.coordinate_to_pixel(c, w, h);
                    let dest = ctx.view.pixel_to_coordinate(
                        px[0] - distance * angle.cos(),
                        px[1] - distance * angle.sin(),
                        w,
                        h,
                    );
                    let dest = ctx.view.constrained_center(dest);
                    ctx.view.animate(AnimateOptions {
                        center: Some(dest),
                        duration: self.kinetic_duration,
                        easing: easing::ease_out,
                        ..Default::default()
                    });
                }
            }
            self.last_pointers = 0;
            return false;
        }
        if let Some(k) = &mut self.kinetic {
            k.begin();
        }
        self.last_centroid = None;
        true
    }
}

impl Interaction for DragPan {
    interaction_base!();
    fn handle_event(&mut self, ev: &InputEvent, ctx: &mut Ctx) -> Flow {
        dispatch_pointer(self, ev, ctx)
    }
}

#[cfg(test)]
mod tests {
    use super::super::testutil::*;
    use super::*;

    fn run(s: &mut Interactions, v: &mut View, evs: &[InputEvent]) {
        for e in evs {
            s.handle_event(e, v, SIZE);
        }
    }

    fn set(kinetic: bool) -> Interactions {
        let mut s = Interactions::new();
        let k = kinetic.then(|| Kinetic::new(-0.005, 0.05, 100.0));
        s.push(Box::new(DragPan::new(k)));
        s
    }

    #[test]
    fn drag_moves_map_with_pointer() {
        let mut s = set(false);
        let mut v = view();
        run(
            &mut s,
            &mut v,
            &[
                down(1, 50.0, 50.0, 0.0),
                // the first drag event only records the centroid, as in OL
                mv(1, 50.0, 50.0, 5.0),
                mv(1, 60.0, 45.0, 10.0),
            ],
        );
        assert!(close(v.center()[0], -10.0) && close(v.center()[1], -5.0));
        run(&mut s, &mut v, &[up(1, 60.0, 45.0, 20.0)]);
        assert!(!v.is_animating());
    }

    #[test]
    fn does_not_stop_down_events() {
        let mut s = set(false);
        let mut v = view();
        assert!(!s.handle_event(&down(1, 1.0, 1.0, 0.0), &mut v, SIZE));
    }

    #[test]
    fn modifier_or_secondary_button_blocks_drag() {
        let mut s = set(false);
        let mut v = view();
        let d = InputEvent::PointerDown(
            PointerEvent::mouse(1, [0.0, 0.0], 0.0).with_mods(Modifiers::SHIFT),
        );
        run(&mut s, &mut v, &[d, mv(1, 10.0, 0.0, 5.0)]);
        assert_eq!(v.center(), [0.0, 0.0]);
        let mut p = PointerEvent::mouse(2, [0.0, 0.0], 0.0);
        p.button = 2;
        run(
            &mut s,
            &mut v,
            &[InputEvent::PointerDown(p), mv(2, 10.0, 0.0, 5.0)],
        );
        assert_eq!(v.center(), [0.0, 0.0]);
    }

    #[test]
    fn inactive_does_nothing() {
        let mut s = set(false);
        s.get_mut::<DragPan>().unwrap().set_active(false);
        let mut v = view();
        run(
            &mut s,
            &mut v,
            &[down(1, 0.0, 0.0, 0.0), mv(1, 10.0, 0.0, 5.0)],
        );
        assert_eq!(v.center(), [0.0, 0.0]);
    }

    #[test]
    fn fast_release_starts_kinetic_animation() {
        let mut s = set(true);
        let mut v = view();
        run(
            &mut s,
            &mut v,
            &[
                down(1, 100.0, 50.0, 0.0),
                mv(1, 110.0, 50.0, 20.0),
                mv(1, 130.0, 50.0, 40.0),
                mv(1, 150.0, 50.0, 60.0),
                up(1, 150.0, 50.0, 70.0),
            ],
        );
        assert!(v.is_animating());
        let before = v.center()[0];
        // velocity 1 px/ms -> distance (0.05 - 1)/-0.005 = 190 px to the right
        finish(&mut v);
        assert!(close(v.center()[0] - before, -190.0));
    }

    #[test]
    fn pause_before_release_cancels_kinetic() {
        let mut s = set(true);
        let mut v = view();
        run(
            &mut s,
            &mut v,
            &[
                down(1, 100.0, 50.0, 0.0),
                mv(1, 150.0, 50.0, 40.0),
                up(1, 150.0, 50.0, 500.0),
            ],
        );
        assert!(!v.is_animating());
    }

    #[test]
    fn pinch_then_release_has_no_kinetic() {
        let mut s = set(true);
        let mut v = view();
        run(
            &mut s,
            &mut v,
            &[
                down(1, 100.0, 50.0, 0.0),
                tdown(2, 120.0, 50.0, 1.0),
                tmv(2, 160.0, 50.0, 30.0),
                tmv(2, 200.0, 50.0, 60.0),
                tup(2, 200.0, 50.0, 70.0),
                up(1, 100.0, 50.0, 71.0),
            ],
        );
        assert!(!v.is_animating());
    }

    #[test]
    fn down_cancels_running_animation() {
        let mut s = set(false);
        let mut v = view();
        v.animate(AnimateOptions {
            center: Some([100.0, 0.0]),
            ..Default::default()
        });
        run(&mut s, &mut v, &[down(1, 0.0, 0.0, 0.0)]);
        assert!(!v.is_animating());
    }

    #[test]
    fn pan_respects_rotation() {
        let mut s = set(false);
        let mut v = view();
        v.set_rotation(std::f64::consts::FRAC_PI_2);
        run(
            &mut s,
            &mut v,
            &[
                down(1, 0.0, 0.0, 0.0),
                mv(1, 0.0, 0.0, 2.0),
                mv(1, 10.0, 0.0, 5.0),
            ],
        );
        // pointer moved right on screen; map up axis is screen right
        assert!(close(v.center()[0], 0.0) && close(v.center()[1], -10.0));
    }
}
