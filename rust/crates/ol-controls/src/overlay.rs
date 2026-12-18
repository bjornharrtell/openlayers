//! `Overlay`: an HTML element positioned at a map coordinate (port of
//! `ol/Overlay.js`, without events or `stopEvent`/`insertFirst` options).
use crate::dom::{create, show};
use crate::host::MapHost;
use crate::logic::{overlay_transform, pan_delta, Positioning};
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
    element: web_sys::HtmlElement,
    position: Cell<Option<[f64; 2]>>,
    offset: Cell<[f64; 2]>,
    positioning: Cell<Positioning>,
    auto_pan: Cell<Option<AutoPan>>,
    pan_pending: Cell<bool>,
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
            element,
            position: Cell::new(position),
            offset: Cell::new(offset),
            positioning: Cell::new(positioning),
            auto_pan: Cell::new(auto_pan),
            pan_pending: Cell::new(position.is_some()),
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
        self.element.clone()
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

    /// Reposition (called on every postrender and on changes).
    pub fn render(&self, host: &MapHost) {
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
        let d = pan_delta(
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
