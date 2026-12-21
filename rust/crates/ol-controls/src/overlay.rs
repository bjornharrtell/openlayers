//! `Overlay`: an HTML element positioned at a map coordinate (port of
//! `ol/Overlay.js`, without events or `stopEvent`/`insertFirst` options).
use crate::autopan::auto_pan_delta;
use crate::dom::{create, show};
use crate::host::MapHost;
use crate::logic::{overlay_transform, Positioning};
use ol_core::view::AnimateOptions;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

/// `autoPan` settings: pan the map so the overlay is fully visible.
#[derive(Clone, Copy, Debug)]
pub struct AutoPan {
    /// Css pixels kept between overlay and map edge.
    pub margin: f64,
    /// Pan animation duration, milliseconds.
    pub duration: f64,
}

impl Default for AutoPan {
    fn default() -> Self {
        Self {
            margin: 20.0,
            duration: 250.0,
        }
    }
}

pub struct Overlay {
    wrapper: web_sys::HtmlElement,
    element: RefCell<web_sys::HtmlElement>,
    stop_event: Cell<bool>,
    insert_first: Cell<bool>,
    position: Cell<Option<[f64; 2]>>,
    offset: Cell<[f64; 2]>,
    positioning: Cell<Positioning>,
    auto_pan: Cell<Option<AutoPan>>,
    pan_pending: Cell<bool>,
    visible: Cell<bool>,
    rendered: RefCell<String>,
    host: RefCell<Weak<MapHost>>,
}

impl Overlay {
    pub fn new(
        element: web_sys::HtmlElement,
        position: Option<[f64; 2]>,
        offset: [f64; 2],
        positioning: Positioning,
        auto_pan: Option<AutoPan>,
    ) -> Rc<Self> {
        let wrapper = create("div", "ol-overlay-container ol-selectable");
        let _ = wrapper.style().set_property("position", "absolute");
        let _ = wrapper.style().set_property("will-change", "transform");
        let _ = wrapper.append_child(&element);
        show(&wrapper, false);
        Rc::new(Self {
            wrapper,
            element: RefCell::new(element),
            stop_event: Cell::new(true),
            insert_first: Cell::new(true),
            position: Cell::new(position),
            offset: Cell::new(offset),
            positioning: Cell::new(positioning),
            auto_pan: Cell::new(auto_pan),
            pan_pending: Cell::new(position.is_some()),
            visible: Cell::new(true),
            rendered: RefCell::new(String::new()),
            host: RefCell::new(Weak::new()),
        })
    }

    /// The wrapper placed in the map's overlay container.
    pub fn element(&self) -> web_sys::HtmlElement {
        self.wrapper.clone()
    }

    /// The user's element.
    pub fn content(&self) -> web_sys::HtmlElement {
        self.element.borrow().clone()
    }

    /// Replace the user's element (`setElement`).
    pub fn set_content(&self, el: web_sys::HtmlElement) {
        let old = self.element.replace(el.clone());
        old.remove();
        let _ = self.wrapper.append_child(&el);
    }

    /// `className` option: css class of the wrapper.
    pub fn set_class_name(&self, c: &str) {
        self.wrapper.set_class_name(c);
    }

    /// `stopEvent` / `insertFirst` options; call before adding to a map.
    pub fn set_container_options(&self, stop_event: bool, insert_first: bool) {
        self.stop_event.set(stop_event);
        self.insert_first.set(insert_first);
    }

    /// Whether events are stopped (the overlay lives in the controls
    /// container).
    pub fn stop_event(&self) -> bool {
        self.stop_event.get()
    }

    pub fn insert_first(&self) -> bool {
        self.insert_first.get()
    }

    /// Whether the overlay is on a map.
    pub fn on_map(&self) -> bool {
        self.host.borrow().upgrade().is_some()
    }

    /// Remove the overlay from its map (`setMap(null)`).
    pub fn detach(&self) -> bool {
        let host = self.host.borrow().upgrade();
        host.is_some_and(|h| {
            h.overlays()
                .iter()
                .find(|o| std::ptr::eq(o.as_ref(), self))
                .cloned()
                .is_some_and(|me| h.remove_overlay(&me))
        })
    }

    pub fn position(&self) -> Option<[f64; 2]> {
        self.position.get()
    }

    pub fn set_position(&self, p: Option<[f64; 2]>) {
        self.position.set(p);
        self.pan_pending.set(p.is_some());
        self.refresh();
    }

    pub fn offset(&self) -> [f64; 2] {
        self.offset.get()
    }

    pub fn set_offset(&self, o: [f64; 2]) {
        self.offset.set(o);
        self.refresh();
    }

    pub fn positioning(&self) -> Positioning {
        self.positioning.get()
    }

    pub fn set_positioning(&self, p: Positioning) {
        self.positioning.set(p);
        self.refresh();
    }

    pub fn set_auto_pan(&self, a: Option<AutoPan>) {
        self.auto_pan.set(a);
    }

    pub(crate) fn on_add(&self, host: &Rc<MapHost>) {
        *self.host.borrow_mut() = Rc::downgrade(host);
    }

    pub(crate) fn on_remove(&self) {
        *self.host.borrow_mut() = Weak::new();
        self.rendered.borrow_mut().clear();
    }

    fn refresh(&self) {
        let host = self.host.borrow().upgrade();
        if let Some(h) = host {
            self.render(&h);
        }
    }

    /// `setVisible`: a hidden overlay stays hidden until shown again.
    pub fn set_visible(&self, v: bool) {
        self.visible.set(v);
        if v {
            self.refresh();
        } else {
            self.hide();
        }
    }

    pub fn visible(&self) -> bool {
        self.visible.get()
    }

    /// Reposition (called on every postrender and on changes).
    pub fn render(&self, host: &MapHost) {
        if !self.visible.get() {
            self.hide();
            return;
        }
        let (Some(p), Some(s)) = (self.position.get(), host.size()) else {
            self.hide();
            return;
        };
        let px = host.view.read(|v| v.coordinate_to_pixel(p, s[0], s[1]));
        if !(px[0].is_finite() && px[1].is_finite()) {
            self.hide();
            return;
        }
        let t = overlay_transform(px, self.offset.get(), self.positioning.get());
        if *self.rendered.borrow() != t {
            let _ = self.wrapper.style().set_property("transform", &t);
            *self.rendered.borrow_mut() = t;
        }
        show(&self.wrapper, true);
        if self.pan_pending.replace(false) {
            if let Some(a) = self.auto_pan.get() {
                self.pan_into_view(host, a);
            }
        }
    }

    fn hide(&self) {
        show(&self.wrapper, false);
        self.rendered.borrow_mut().clear();
    }

    /// Pan the map so the overlay is fully visible (`panIntoView`).
    pub fn pan_into_view(&self, host: &MapHost, a: AutoPan) {
        let (Some(t), Some(s)) = (host.target(), host.size()) else {
            return;
        };
        let (m, o) = (
            t.get_bounding_client_rect(),
            self.wrapper.get_bounding_client_rect(),
        );
        let d = auto_pan_delta(
            [m.left(), m.top(), m.right(), m.bottom()],
            [o.left(), o.top(), o.right(), o.bottom()],
            a.margin,
        );
        if d == [0.0, 0.0] {
            return;
        }
        host.view.update(|v| {
            let cp = v.coordinate_to_pixel(v.center(), s[0], s[1]);
            let nc = v.pixel_to_coordinate(cp[0] + d[0], cp[1] + d[1], s[0], s[1]);
            v.cancel_animations();
            v.animate(AnimateOptions {
                center: Some(nc),
                duration: a.duration,
                ..Default::default()
            });
        });
    }
}
