//! Double click zoom (port of `ol/interaction/DoubleClickZoom.js`).

use super::*;

pub struct DoubleClickZoom {
    active: bool,
    /// Zoom levels per double click.
    pub delta: f64,
    pub duration: f64,
}

impl DoubleClickZoom {
    pub fn new() -> Self {
        Self {
            active: true,
            delta: 1.0,
            duration: 250.0,
        }
    }
}

impl Default for DoubleClickZoom {
    fn default() -> Self {
        Self::new()
    }
}

impl Interaction for DoubleClickZoom {
    interaction_base!();
    fn handle_event(&mut self, ev: &InputEvent, ctx: &mut Ctx) -> Flow {
        if let InputEvent::DblClick(d) = ev {
            let anchor = pixel_to_coordinate(ctx, d.pos);
            let delta = if d.mods.shift {
                -self.delta
            } else {
                self.delta
            };
            zoom_by_delta(ctx.view, delta, Some(anchor), self.duration);
            return Flow::Stop;
        }
        Flow::Continue
    }
}

#[cfg(test)]
mod tests {
    use super::super::testutil::*;
    use super::*;

    fn dbl(x: f64, y: f64, mods: Modifiers) -> InputEvent {
        InputEvent::DblClick(DblClickEvent {
            pos: [x, y],
            time: 0.0,
            mods,
        })
    }

    #[test]
    fn zooms_in_about_the_click() {
        let mut s = Interactions::new();
        s.push(Box::new(DoubleClickZoom::new()));
        let mut v = view();
        let a = v.pixel_to_coordinate(30.0, 70.0, SIZE[0], SIZE[1]);
        assert!(s.handle_event(&dbl(30.0, 70.0, Modifiers::NONE), &mut v, SIZE));
        finish(&mut v);
        assert!(close(v.resolution(), 0.5));
        let p = v.coordinate_to_pixel(a, SIZE[0], SIZE[1]);
        assert!(close(p[0], 30.0) && close(p[1], 70.0));
    }

    #[test]
    fn shift_zooms_out_and_delta_applies() {
        let mut s = Interactions::new();
        let mut i = DoubleClickZoom::new();
        i.delta = 2.0;
        s.push(Box::new(i));
        let mut v = view();
        s.handle_event(&dbl(100.0, 50.0, Modifiers::SHIFT), &mut v, SIZE);
        finish(&mut v);
        assert!(close(v.resolution(), 4.0));
    }

    #[test]
    fn respects_max_zoom_and_ignores_other_events() {
        let mut s = Interactions::new();
        s.push(Box::new(DoubleClickZoom::new()));
        let mut v = view();
        v.set_max_zoom(1.0);
        v.set_zoom(1.0);
        s.handle_event(&dbl(100.0, 50.0, Modifiers::NONE), &mut v, SIZE);
        finish(&mut v);
        assert!(close(v.zoom(), 1.0));
        assert!(!s.handle_event(&down(1, 0.0, 0.0, 0.0), &mut v, SIZE));
    }
}
