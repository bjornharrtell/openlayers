//! Map interactions as pure state machines (port of `ol/interaction/*`).
//!
//! Interactions consume abstract [`InputEvent`]s and act on a [`View`]. They
//! have no web dependencies; time is taken from the events, and pending
//! timeouts (mouse wheel) are driven by [`Interactions::tick`]. Running view
//! animations (`View::advance_animations`) is the host's job.
//!
//! Dispatch order follows `ol/Map`: the collection is walked from the last
//! interaction to the first, and an interaction that returns
//! [`Flow::Stop`] hides the event from the remaining ones.
//!
//! `View` has no interaction hints, so `beginInteraction` is a no-op and
//! `endInteraction` is [`end_interaction`].

use crate::easing;
use crate::view::{AnimateOptions, View};
use crate::{Coordinate, Size};
use std::any::Any;

pub mod click_zoom;
pub mod drag_pan;
pub mod drag_rotate;
pub mod drag_zoom;
pub mod event;
pub mod keyboard;
pub mod kinetic;
pub mod pinch;
pub mod wheel;

pub use click_zoom::DoubleClickZoom;
pub use drag_pan::DragPan;
pub use drag_rotate::DragRotate;
pub use drag_zoom::DragZoom;
pub use event::*;
pub use keyboard::{KeyboardPan, KeyboardZoom};
pub use kinetic::Kinetic;
pub use pinch::{PinchRotate, PinchZoom};
pub use wheel::MouseWheelZoom;

/// Whether an event keeps propagating to the next interaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    Continue,
    Stop,
}

/// What an interaction can see and change.
pub struct Ctx<'a> {
    pub view: &'a mut View,
    /// Viewport size in css pixels.
    pub size: Size,
    /// Pointers currently pressed (already updated for this event).
    pub pointers: &'a [Pointer],
}

pub trait Interaction: Any {
    fn is_active(&self) -> bool;
    fn set_active(&mut self, active: bool);
    fn handle_event(&mut self, ev: &InputEvent, ctx: &mut Ctx) -> Flow;
    /// Fire elapsed timeouts. `now` is in milliseconds.
    fn tick(&mut self, _now: f64, _view: &mut View, _size: Size) {}
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

/// Implements the `active` flag and `Any` accessors; needs an `active` field.
macro_rules! interaction_base {
    () => {
        fn is_active(&self) -> bool {
            self.active
        }
        fn set_active(&mut self, active: bool) {
            self.active = active;
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
    };
}
pub(crate) use interaction_base;

/// Down/drag/up handling shared by pointer interactions (`ol/interaction/Pointer`).
pub(crate) trait PointerHandler {
    fn handling(&mut self) -> &mut bool;
    fn handle_down(&mut self, ie: &InputEvent, ev: &PointerEvent, ctx: &mut Ctx) -> bool;
    fn handle_drag(&mut self, ie: &InputEvent, ev: &PointerEvent, ctx: &mut Ctx);
    /// Returns whether the up event was consumed (keeps the sequence going
    /// while pointers remain).
    fn handle_up(&mut self, ie: &InputEvent, ev: &PointerEvent, ctx: &mut Ctx) -> bool;
    fn stop_down(&self, handled: bool) -> bool {
        handled
    }
}

pub(crate) fn dispatch_pointer<T: PointerHandler>(
    t: &mut T,
    ie: &InputEvent,
    ctx: &mut Ctx,
) -> Flow {
    let Some(ev) = ie.pointer().copied() else {
        return Flow::Continue;
    };
    let mut stop = false;
    if *t.handling() {
        match ie {
            InputEvent::PointerMove(_) => t.handle_drag(ie, &ev, ctx),
            InputEvent::PointerUp(_) => {
                let handled_up = t.handle_up(ie, &ev, ctx);
                *t.handling() = handled_up && !ctx.pointers.is_empty();
            }
            _ => {}
        }
    } else if let InputEvent::PointerDown(_) = ie {
        let handled = t.handle_down(ie, &ev, ctx);
        *t.handling() = handled;
        stop = t.stop_down(handled);
    }
    if stop {
        Flow::Stop
    } else {
        Flow::Continue
    }
}

/// Map coordinate under a css pixel.
pub fn pixel_to_coordinate(ctx: &Ctx, p: Coordinate) -> Coordinate {
    ctx.view
        .pixel_to_coordinate(p[0], p[1], ctx.size[0], ctx.size[1])
}

/// Run `f` on the view, then shift the center so `anchor` stays under the
/// same screen pixel.
pub fn adjust_about(
    view: &mut View,
    size: Size,
    anchor: Option<Coordinate>,
    f: impl FnOnce(&mut View),
) {
    let px = anchor.map(|a| view.coordinate_to_pixel(a, size[0], size[1]));
    f(view);
    if let (Some(a), Some(p)) = (anchor, px) {
        let c = view.pixel_to_coordinate(p[0], p[1], size[0], size[1]);
        let ctr = view.center();
        view.set_center([ctr[0] + a[0] - c[0], ctr[1] + a[1] - c[1]]);
    }
}

/// Multiply the resolution by `ratio` without snapping (`adjustResolution`).
pub fn adjust_resolution(view: &mut View, size: Size, ratio: f64, anchor: Option<Coordinate>) {
    adjust_about(view, size, anchor, |v| {
        v.set_resolution_moving(v.resolution() * ratio)
    });
}

/// Add `delta` radians to the rotation without snapping (`adjustRotation`).
pub fn adjust_rotation(view: &mut View, size: Size, delta: f64, anchor: Option<Coordinate>) {
    adjust_about(view, size, anchor, |v| {
        v.set_rotation_moving(v.rotation() + delta)
    });
}

/// `View.endInteraction`: animate (or jump, with `duration` 0) to the
/// constrained state. `direction` biases resolution snapping.
pub fn end_interaction(
    view: &mut View,
    size: Size,
    duration: f64,
    direction: i32,
    anchor: Option<Coordinate>,
) {
    let rotation = view.constrained_rotation(view.rotation());
    let resolution = view.constrained_resolution(view.resolution(), direction);
    let center = {
        let mut v = view.clone();
        v.cancel_animations();
        v.set_resolution_dir(resolution, 0);
        v.set_center(v.center());
        v.center()
    };
    if duration <= 0.0 {
        view.cancel_animations();
        adjust_about(view, size, anchor, |v| {
            v.set_rotation(rotation);
            v.set_resolution_dir(resolution, direction);
        });
        if anchor.is_none() {
            view.set_center(center);
        }
        return;
    }
    let c = view.center();
    if view.resolution() == resolution && view.rotation() == rotation && c == center {
        return;
    }
    view.cancel_animations();
    view.animate(AnimateOptions {
        rotation: Some(rotation),
        resolution: Some(resolution),
        center: if anchor.is_some() { None } else { Some(center) },
        anchor,
        duration,
        easing: easing::ease_out,
        ..Default::default()
    });
}

/// `zoomByDelta`: animate the zoom level by `delta`, constrained.
pub fn zoom_by_delta(view: &mut View, delta: f64, anchor: Option<Coordinate>, duration: f64) {
    let zoom = view.constrained_zoom(view.zoom() + delta);
    view.cancel_animations();
    view.animate(AnimateOptions {
        resolution: Some(view.resolution_for_zoom(zoom)),
        anchor,
        duration,
        easing: easing::ease_out,
        ..Default::default()
    });
}

/// `pan`: animate the center by a map-unit `delta`, linear easing.
pub fn pan(view: &mut View, delta: Coordinate, duration: f64) {
    let c = view.center();
    let target = view.constrained_center([c[0] + delta[0], c[1] + delta[1]]);
    view.animate(AnimateOptions {
        center: Some(target),
        duration,
        easing: easing::linear,
        ..Default::default()
    });
}

/// Ordered set of interactions.
#[derive(Default)]
pub struct Interactions {
    items: Vec<Box<dyn Interaction>>,
    pointers: Vec<Pointer>,
}

impl Interactions {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, i: Box<dyn Interaction>) {
        self.items.push(i);
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Take the interactions out of the collection, in order.
    pub fn into_vec(self) -> Vec<Box<dyn Interaction>> {
        self.items
    }

    /// Insert at `index` (clamped to the length).
    pub fn insert(&mut self, index: usize, i: Box<dyn Interaction>) {
        let at = index.min(self.items.len());
        self.items.insert(at, i);
    }

    /// Remove and return the interaction at `index`.
    pub fn remove(&mut self, index: usize) -> Option<Box<dyn Interaction>> {
        (index < self.items.len()).then(|| self.items.remove(index))
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &dyn Interaction> {
        self.items.iter().map(|b| b.as_ref())
    }

    /// First interaction of type `T`.
    pub fn get<T: 'static>(&self) -> Option<&T> {
        self.items
            .iter()
            .find_map(|i| i.as_any().downcast_ref::<T>())
    }

    pub fn get_mut<T: 'static>(&mut self) -> Option<&mut T> {
        self.items
            .iter_mut()
            .find_map(|i| i.as_any_mut().downcast_mut::<T>())
    }

    /// Currently pressed pointers.
    pub fn pointers(&self) -> &[Pointer] {
        &self.pointers
    }

    fn track(&mut self, ev: &InputEvent) {
        match ev {
            InputEvent::PointerDown(p) => match self.pointers.iter_mut().find(|q| q.id == p.id) {
                Some(q) => q.pos = p.pos,
                None => self.pointers.push(Pointer {
                    id: p.id,
                    pos: p.pos,
                }),
            },
            InputEvent::PointerMove(p) => {
                if let Some(q) = self.pointers.iter_mut().find(|q| q.id == p.id) {
                    q.pos = p.pos;
                }
            }
            InputEvent::PointerUp(p) => self.pointers.retain(|q| q.id != p.id),
            _ => {}
        }
    }

    /// Fire elapsed timeouts of all active interactions.
    pub fn tick(&mut self, now: f64, view: &mut View, size: Size) {
        for i in self.items.iter_mut().filter(|i| i.is_active()) {
            i.tick(now, view, size);
        }
    }

    /// Dispatch an event, last interaction first. Returns `true` if an
    /// interaction stopped propagation. Timeouts due at the event's time
    /// fire first.
    pub fn handle_event(&mut self, ev: &InputEvent, view: &mut View, size: Size) -> bool {
        let time = match ev {
            InputEvent::PointerDown(p) | InputEvent::PointerMove(p) | InputEvent::PointerUp(p) => {
                Some(p.time)
            }
            InputEvent::Wheel(w) => Some(w.time),
            InputEvent::DblClick(d) => Some(d.time),
            InputEvent::KeyDown(_) => None,
        };
        if let Some(t) = time {
            self.tick(t, view, size);
        }
        self.track(ev);
        let pointers = self.pointers.clone();
        for i in self.items.iter_mut().rev() {
            if !i.is_active() {
                continue;
            }
            let mut ctx = Ctx {
                view,
                size,
                pointers: &pointers,
            };
            if i.handle_event(ev, &mut ctx) == Flow::Stop {
                return true;
            }
        }
        false
    }
}

/// Options of [`default_interactions_with`] (`ol/interaction/defaults`).
#[derive(Clone, Debug)]
pub struct DefaultOptions {
    pub alt_shift_drag_rotate: bool,
    pub double_click_zoom: bool,
    pub drag_pan: bool,
    pub pinch_rotate: bool,
    pub pinch_zoom: bool,
    pub keyboard: bool,
    pub mouse_wheel_zoom: bool,
    pub shift_drag_zoom: bool,
    pub zoom_delta: Option<f64>,
    pub zoom_duration: Option<f64>,
}

impl Default for DefaultOptions {
    fn default() -> Self {
        Self {
            alt_shift_drag_rotate: true,
            double_click_zoom: true,
            drag_pan: true,
            pinch_rotate: true,
            pinch_zoom: true,
            keyboard: true,
            mouse_wheel_zoom: true,
            shift_drag_zoom: true,
            zoom_delta: None,
            zoom_duration: None,
        }
    }
}

/// The OpenLayers default interactions, in OpenLayers order.
pub fn default_interactions() -> Interactions {
    default_interactions_with(&DefaultOptions::default())
}

pub fn default_interactions_with(o: &DefaultOptions) -> Interactions {
    let mut s = Interactions::new();
    if o.alt_shift_drag_rotate {
        s.push(Box::new(DragRotate::new()));
    }
    if o.double_click_zoom {
        let mut i = DoubleClickZoom::new();
        if let Some(d) = o.zoom_delta {
            i.delta = d;
        }
        if let Some(d) = o.zoom_duration {
            i.duration = d;
        }
        s.push(Box::new(i));
    }
    if o.drag_pan {
        s.push(Box::new(DragPan::new(Some(Kinetic::new(
            -0.005, 0.05, 100.0,
        )))));
    }
    if o.pinch_rotate {
        s.push(Box::new(PinchRotate::new()));
    }
    if o.pinch_zoom {
        let mut i = PinchZoom::new();
        if let Some(d) = o.zoom_duration {
            i.duration = d;
        }
        s.push(Box::new(i));
    }
    if o.keyboard {
        s.push(Box::new(KeyboardPan::new()));
        let mut i = KeyboardZoom::new();
        if let Some(d) = o.zoom_delta {
            i.delta = d;
        }
        if let Some(d) = o.zoom_duration {
            i.duration = d;
        }
        s.push(Box::new(i));
    }
    if o.mouse_wheel_zoom {
        let mut i = MouseWheelZoom::new();
        if let Some(d) = o.zoom_duration {
            i.duration = d;
        }
        s.push(Box::new(i));
    }
    if o.shift_drag_zoom {
        let mut i = DragZoom::new();
        if let Some(d) = o.zoom_duration {
            i.duration = d;
        }
        s.push(Box::new(i));
    }
    s
}

#[cfg(test)]
pub(crate) mod testutil {
    use super::*;

    pub const SIZE: Size = [200.0, 100.0];

    pub fn view() -> View {
        View::new([0.0, 0.0], 1.0)
    }

    /// Run animations to completion.
    pub fn finish(v: &mut View) {
        v.advance_animations(0.0);
        v.advance_animations(1.0e6);
    }

    pub fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    pub fn down(id: i64, x: f64, y: f64, t: f64) -> InputEvent {
        InputEvent::PointerDown(PointerEvent::mouse(id, [x, y], t))
    }
    pub fn mv(id: i64, x: f64, y: f64, t: f64) -> InputEvent {
        InputEvent::PointerMove(PointerEvent::mouse(id, [x, y], t))
    }
    pub fn up(id: i64, x: f64, y: f64, t: f64) -> InputEvent {
        InputEvent::PointerUp(PointerEvent::mouse(id, [x, y], t))
    }
    pub fn tdown(id: i64, x: f64, y: f64, t: f64) -> InputEvent {
        InputEvent::PointerDown(PointerEvent::touch(id, [x, y], t, id == 1))
    }
    pub fn tmv(id: i64, x: f64, y: f64, t: f64) -> InputEvent {
        InputEvent::PointerMove(PointerEvent::touch(id, [x, y], t, id == 1))
    }
    pub fn tup(id: i64, x: f64, y: f64, t: f64) -> InputEvent {
        InputEvent::PointerUp(PointerEvent::touch(id, [x, y], t, id == 1))
    }
}

#[cfg(test)]
mod tests {
    use super::testutil::*;
    use super::*;

    struct Recorder {
        active: bool,
        stop: bool,
        seen: std::rc::Rc<std::cell::RefCell<Vec<&'static str>>>,
        name: &'static str,
    }
    impl Interaction for Recorder {
        interaction_base!();
        fn handle_event(&mut self, _: &InputEvent, _: &mut Ctx) -> Flow {
            self.seen.borrow_mut().push(self.name);
            if self.stop {
                Flow::Stop
            } else {
                Flow::Continue
            }
        }
    }

    #[test]
    fn dispatch_is_reverse_order_and_can_stop() {
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let mk = |name, stop| {
            Box::new(Recorder {
                active: true,
                stop,
                seen: seen.clone(),
                name,
            })
        };
        let mut s = Interactions::new();
        s.push(mk("a", false));
        s.push(mk("b", true));
        s.push(mk("c", false));
        let mut v = view();
        let ev = InputEvent::KeyDown(KeyEvent::new("x"));
        assert!(s.handle_event(&ev, &mut v, SIZE));
        assert_eq!(*seen.borrow(), vec!["c", "b"]);
    }

    #[test]
    fn inactive_interactions_are_skipped() {
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut s = Interactions::new();
        s.push(Box::new(Recorder {
            active: false,
            stop: true,
            seen: seen.clone(),
            name: "a",
        }));
        let mut v = view();
        let ev = InputEvent::KeyDown(KeyEvent::new("x"));
        assert!(!s.handle_event(&ev, &mut v, SIZE));
        assert!(seen.borrow().is_empty());
    }

    #[test]
    fn defaults_order() {
        let s = default_interactions();
        assert_eq!(s.len(), 9);
        let ids: Vec<_> = s.iter().map(|i| i.as_any().type_id()).collect();
        use std::any::TypeId;
        let want = [
            TypeId::of::<DragRotate>(),
            TypeId::of::<DoubleClickZoom>(),
            TypeId::of::<DragPan>(),
            TypeId::of::<PinchRotate>(),
            TypeId::of::<PinchZoom>(),
            TypeId::of::<KeyboardPan>(),
            TypeId::of::<KeyboardZoom>(),
            TypeId::of::<MouseWheelZoom>(),
            TypeId::of::<DragZoom>(),
        ];
        assert_eq!(ids, want);
        assert!(s.iter().all(|i| i.is_active()));
    }

    #[test]
    fn pointer_tracking() {
        let mut s = Interactions::new();
        let mut v = view();
        s.handle_event(&down(1, 1.0, 2.0, 0.0), &mut v, SIZE);
        s.handle_event(&tdown(2, 5.0, 5.0, 1.0), &mut v, SIZE);
        s.handle_event(&mv(1, 3.0, 4.0, 2.0), &mut v, SIZE);
        assert_eq!(s.pointers().len(), 2);
        assert_eq!(s.pointers()[0].pos, [3.0, 4.0]);
        s.handle_event(&up(1, 3.0, 4.0, 3.0), &mut v, SIZE);
        assert_eq!(s.pointers().len(), 1);
    }

    #[test]
    fn end_interaction_snaps_with_direction() {
        let mut v = view();
        v.set_constrain_resolution(true);
        v.set_resolution_moving(v.max_resolution / 2f64.powf(3.3));
        end_interaction(&mut v, SIZE, 100.0, 1, None);
        finish(&mut v);
        assert!(close(v.zoom(), 3.0));
        v.set_resolution_moving(v.max_resolution / 2f64.powf(3.3));
        end_interaction(&mut v, SIZE, 0.0, -1, None);
        assert!(close(v.zoom(), 4.0));
    }

    #[test]
    fn adjust_resolution_keeps_anchor() {
        let mut v = View::new([10.0, 20.0], 2.0);
        let a = v.pixel_to_coordinate(30.0, 20.0, 200.0, 100.0);
        adjust_resolution(&mut v, SIZE, 0.5, Some(a));
        let p = v.coordinate_to_pixel(a, 200.0, 100.0);
        assert!(close(p[0], 30.0) && close(p[1], 20.0));
        assert!(close(v.resolution(), 1.0));
    }
}
