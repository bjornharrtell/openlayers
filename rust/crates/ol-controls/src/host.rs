//! The link between a map and its controls/overlays. The map facade owns
//! one `MapHost`, forwards map events to it and calls `dispose`.
use crate::dom::create;
use crate::overlay::Overlay;
use ol_web::logic::{LayerSet, MapEventType, ViewCell};
use ol_web::MapEvent;
use std::cell::RefCell;
use std::rc::{Rc, Weak};

/// A map control. Methods are called by the host with no borrows held.
pub trait Control {
    fn element(&self) -> web_sys::HtmlElement;
    fn on_add(&self, _host: &Rc<MapHost>) {}
    fn on_remove(&self) {}
    /// Called after every map render (and once when added).
    fn render(&self, _host: &MapHost) {}
    /// Called for every map event.
    fn on_event(&self, _e: &MapEvent, _host: &MapHost) {}
}

struct Containers {
    overlays: web_sys::HtmlElement,
    controls: web_sys::HtmlElement,
}

pub struct MapHost {
    pub view: Rc<ViewCell>,
    pub layers: Rc<LayerSet>,
    target: Rc<RefCell<Option<web_sys::HtmlElement>>>,
    containers: RefCell<Option<Containers>>,
    controls: RefCell<Vec<Rc<dyn Control>>>,
    overlays: RefCell<Vec<Rc<Overlay>>>,
    me: Weak<MapHost>,
}

fn same_node(a: Option<web_sys::Element>, b: &web_sys::HtmlElement) -> bool {
    a.is_some_and(|a| wasm_bindgen::JsValue::from(a) == wasm_bindgen::JsValue::from(b.clone()))
}

impl MapHost {
    pub fn new(
        view: Rc<ViewCell>,
        layers: Rc<LayerSet>,
        target: Rc<RefCell<Option<web_sys::HtmlElement>>>,
    ) -> Rc<Self> {
        Rc::new_cyclic(|me| Self {
            view,
            layers,
            target,
            containers: RefCell::new(None),
            controls: RefCell::new(Vec::new()),
            overlays: RefCell::new(Vec::new()),
            me: me.clone(),
        })
    }

    pub fn target(&self) -> Option<web_sys::HtmlElement> {
        self.target.borrow().clone()
    }

    /// Css size of the map, once known.
    pub fn size(&self) -> Option<[f64; 2]> {
        self.view.size()
    }

    /// Make sure the container elements (and the widgets in them) live in
    /// the current target. Call after the map target changed.
    pub fn sync(&self) {
        let Some(t) = self.target() else {
            if let Some(c) = self.containers.borrow().as_ref() {
                c.overlays.remove();
                c.controls.remove();
            }
            return;
        };
        if self.containers.borrow().is_none() {
            *self.containers.borrow_mut() = Some(Containers {
                overlays: create("div", "ol-overlaycontainer"),
                controls: create("div", "ol-overlaycontainer-stopevent"),
            });
        }
        if let Some(w) = web_sys::window() {
            if let Ok(Some(cs)) = w.get_computed_style(&t) {
                if cs.get_property_value("position").as_deref() == Ok("static") {
                    let _ = t.style().set_property("position", "relative");
                }
            }
        }
        if let Some(c) = self.containers.borrow().as_ref() {
            for el in [&c.overlays, &c.controls] {
                if !same_node(el.parent_element(), &t) {
                    let _ = t.append_child(el);
                }
            }
            for ctl in self.controls.borrow().iter() {
                let el = ctl.element();
                if !same_node(el.parent_element(), &c.controls) {
                    let _ = c.controls.append_child(&el);
                }
            }
            for o in self.overlays.borrow().iter() {
                let el = o.element();
                let cont = if o.stop_event() {
                    &c.controls
                } else {
                    &c.overlays
                };
                if !same_node(el.parent_element(), cont) {
                    let _ = cont.append_child(&el);
                }
            }
        }
    }

    fn container(&self, controls: bool) -> Option<web_sys::HtmlElement> {
        self.sync();
        self.containers.borrow().as_ref().map(|c| {
            if controls {
                c.controls.clone()
            } else {
                c.overlays.clone()
            }
        })
    }

    pub fn add_control(self: &Rc<Self>, c: Rc<dyn Control>) {
        if self.controls.borrow().iter().any(|x| Rc::ptr_eq(x, &c)) {
            return;
        }
        if let Some(cont) = self.container(true) {
            let _ = cont.append_child(&c.element());
        }
        c.on_add(self);
        self.controls.borrow_mut().push(c.clone());
        c.render(self);
    }

    pub fn remove_control(&self, c: &Rc<dyn Control>) -> bool {
        let pos = self.controls.borrow().iter().position(|x| Rc::ptr_eq(x, c));
        let Some(i) = pos else { return false };
        let c = self.controls.borrow_mut().remove(i);
        c.element().remove();
        c.on_remove();
        true
    }

    pub fn add_overlay(self: &Rc<Self>, o: Rc<Overlay>) {
        if self.overlays.borrow().iter().any(|x| Rc::ptr_eq(x, &o)) {
            return;
        }
        if let Some(cont) = self.container(o.stop_event()) {
            let el = o.element();
            if o.insert_first() {
                let first = cont.first_child();
                let _ = cont.insert_before(&el, first.as_ref());
            } else {
                let _ = cont.append_child(&el);
            }
        }
        o.on_add(self);
        self.overlays.borrow_mut().push(o.clone());
        o.render(self);
    }

    pub fn remove_overlay(&self, o: &Rc<Overlay>) -> bool {
        let pos = self.overlays.borrow().iter().position(|x| Rc::ptr_eq(x, o));
        let Some(i) = pos else { return false };
        let o = self.overlays.borrow_mut().remove(i);
        o.element().remove();
        o.on_remove();
        true
    }

    /// Forward a map event; renders controls and overlays on `postrender`.
    pub fn handle_event(&self, e: &MapEvent) {
        let controls: Vec<_> = self.controls.borrow().clone();
        let overlays: Vec<_> = self.overlays.borrow().clone();
        if e.typ == MapEventType::PostRender {
            self.sync();
            for c in &controls {
                c.render(self);
            }
            for o in &overlays {
                o.render(self);
            }
        }
        for c in &controls {
            c.on_event(e, self);
        }
    }

    /// The controls on the map, in insertion order.
    pub fn controls(&self) -> Vec<Rc<dyn Control>> {
        self.controls.borrow().clone()
    }

    /// The overlays on the map, in insertion order.
    pub fn overlays(&self) -> Vec<Rc<Overlay>> {
        self.overlays.borrow().clone()
    }

    /// Remove everything from the DOM (map disposed). Idempotent.
    pub fn dispose(&self) {
        let controls: Vec<_> = self.controls.borrow_mut().drain(..).collect();
        for c in controls {
            c.element().remove();
            c.on_remove();
        }
        let overlays: Vec<_> = self.overlays.borrow_mut().drain(..).collect();
        for o in overlays {
            o.element().remove();
            o.on_remove();
        }
        if let Some(c) = self.containers.borrow_mut().take() {
            c.overlays.remove();
            c.controls.remove();
        }
    }

    /// A strong reference to this host (when still alive).
    pub fn rc(&self) -> Option<Rc<MapHost>> {
        self.me.upgrade()
    }
}
