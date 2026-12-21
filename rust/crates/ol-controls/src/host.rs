//! The link between a map and its controls/overlays. The map facade owns
//! one `MapHost`, forwards map events to it and calls `dispose`.
use crate::dom::create;
use crate::overlay::Overlay;
use ol_web::logic::{LayerSet, MapEventType, ViewCell};
use ol_web::MapEvent;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

thread_local! {
    /// `Control#setTarget`: the element a control is placed in instead of the
    /// map's control container, keyed by the control's address.
    static TARGETS: RefCell<HashMap<usize, web_sys::HtmlElement>> = RefCell::new(HashMap::new());
    /// The map host a control is currently on (for `Control#dispose`).
    static HOSTS: RefCell<HashMap<usize, Weak<MapHost>>> = RefCell::new(HashMap::new());
}

fn key(c: &Rc<dyn Control>) -> usize {
    Rc::as_ptr(c) as *const () as usize
}

/// Place a control in `el` instead of the map's container (`None` resets).
/// Takes effect the next time the control is added to a map.
pub fn set_control_target(c: &Rc<dyn Control>, el: Option<web_sys::HtmlElement>) {
    TARGETS.with(|t| match el {
        Some(el) => {
            t.borrow_mut().insert(key(c), el);
        }
        None => {
            t.borrow_mut().remove(&key(c));
        }
    });
}

pub fn control_target(c: &Rc<dyn Control>) -> Option<web_sys::HtmlElement> {
    TARGETS.with(|t| t.borrow().get(&key(c)).cloned())
}

/// The host a control is on, if any.
pub fn control_host(c: &Rc<dyn Control>) -> Option<Rc<MapHost>> {
    HOSTS.with(|h| h.borrow().get(&key(c)).and_then(Weak::upgrade))
}

/// A map control. Methods are called by the host with no borrows held.
pub trait Control {
    fn element(&self) -> web_sys::HtmlElement;
    fn on_add(&self, _host: &Rc<MapHost>) {}
    fn on_remove(&self) {}
    /// Called after every map render (and once when added).
    fn render(&self, _host: &MapHost) {}
    /// Called on every map postrender (and by `renderSync`); defaults to
    /// `render`.
    fn on_postrender(&self, host: &MapHost) {
        self.render(host);
    }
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
                let cont = control_target(ctl).unwrap_or_else(|| c.controls.clone());
                if !same_node(el.parent_element(), &cont) {
                    let _ = cont.append_child(&el);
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
        if let Some(cont) = control_target(&c).or_else(|| self.container(true)) {
            let _ = cont.append_child(&c.element());
        }
        HOSTS.with(|h| h.borrow_mut().insert(key(&c), Rc::downgrade(self)));
        c.on_add(self);
        self.controls.borrow_mut().push(c.clone());
        c.render(self);
    }

    pub fn remove_control(&self, c: &Rc<dyn Control>) -> bool {
        let pos = self.controls.borrow().iter().position(|x| Rc::ptr_eq(x, c));
        let Some(i) = pos else { return false };
        let c = self.controls.borrow_mut().remove(i);
        HOSTS.with(|h| h.borrow_mut().remove(&key(&c)));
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
        if e.typ == MapEventType::PostRender {
            self.render_widgets();
        }
        for c in &controls {
            c.on_event(e, self);
        }
    }

    /// What happens on `postrender`: re-sync the containers and render
    /// every control and overlay (also called by `map.renderSync()`).
    pub fn render_widgets(&self) {
        let controls: Vec<_> = self.controls.borrow().clone();
        let overlays: Vec<_> = self.overlays.borrow().clone();
        self.sync();
        for c in &controls {
            c.on_postrender(self);
        }
        for o in &overlays {
            o.render(self);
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
