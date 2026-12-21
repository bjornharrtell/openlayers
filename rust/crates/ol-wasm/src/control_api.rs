//! Interface parity of the control and overlay classes with
//! `ol/control/Control` and `ol/Overlay`: `setMap/getMap/setTarget/
//! getTarget/dispose/render`, the `element` property, class specific
//! getters (`ScaleLine#getUnits`, `ZoomToExtent#handleZoomToExtent`,
//! `FullScreen#button_` ...) and `Overlay#setVisible`.
//!
//! Limits: the classes are Rust structs, not subclassable JS classes, so
//! `render` cannot be replaced by assigning a property (the `render` option
//! of `ScaleLine` is supported through a hook instead) and `getMap()` only
//! knows a map the control was given through `setMap`.
use crate::controls::{
    Attribution, FullScreen, MousePosition, Overlay, Rotate, ScaleLine, Zoom, ZoomToExtent,
};
use crate::get;
use js_sys::Function;
use ol_controls::Control;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

thread_local! {
    /// The map object given to `setMap`, by control address.
    static MAPS: RefCell<HashMap<usize, JsValue>> = RefCell::new(HashMap::new());
}

fn key(c: &Rc<dyn Control>) -> usize {
    Rc::as_ptr(c) as *const () as usize
}

/// Called when a control was removed from its map through the map.
pub(crate) fn detached(c: &Rc<dyn Control>) {
    MAPS.with(|m| m.borrow_mut().remove(&key(c)));
}

/// `setTarget` argument: an element, an element id, or null.
fn element_arg(t: &JsValue) -> Option<web_sys::HtmlElement> {
    if let Some(id) = t.as_string() {
        return web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.get_element_by_id(&id))
            .and_then(|e| e.dyn_into().ok());
    }
    t.clone().dyn_into().ok()
}

fn remove_from_map(c: &Rc<dyn Control>) {
    if let Some(h) = ol_controls::control_host(c) {
        h.remove_control(c);
    }
    detached(c);
}

macro_rules! control_api {
    ($name:ident, $js:literal) => {
        #[wasm_bindgen(js_class = $js)]
        impl $name {
            /// The DOM element (`control.element`).
            #[wasm_bindgen(getter)]
            pub fn element(&self) -> web_sys::HtmlElement {
                self.inner.element()
            }
            /// The map given to `setMap`, else `null` (a control added
            /// with `map.addControl` does not know its map object).
            #[wasm_bindgen(js_name = getMap)]
            pub fn get_map(&self) -> JsValue {
                let c: Rc<dyn Control> = self.inner.clone();
                MAPS.with(|m| m.borrow().get(&key(&c)).cloned())
                    .unwrap_or(JsValue::NULL)
            }
            /// `setMap(map)` adds the control to the map (moving it from
            /// another one), `setMap(null)` removes it.
            #[wasm_bindgen(js_name = setMap)]
            pub fn set_map(&self, map: &JsValue) -> Result<(), JsValue> {
                let c: Rc<dyn Control> = self.inner.clone();
                remove_from_map(&c);
                if map.is_null() || map.is_undefined() {
                    return Ok(());
                }
                // A second JS object sharing this control's state.
                let me: JsValue = $name::wrap(self.inner.clone()).into();
                let add = get(map, "addControl");
                add.dyn_ref::<Function>()
                    .ok_or_else(|| JsValue::from_str("setMap: not a map"))?
                    .call1(map, &me)?;
                MAPS.with(|m| m.borrow_mut().insert(key(&c), map.clone()));
                Ok(())
            }
            /// Element (or id) to place the control in instead of the map
            /// container; applies when the control is added to a map.
            #[wasm_bindgen(js_name = setTarget)]
            pub fn set_target(&self, target: &JsValue) {
                let c: Rc<dyn Control> = self.inner.clone();
                ol_controls::set_control_target(&c, element_arg(target));
            }
            #[wasm_bindgen(js_name = getTarget)]
            pub fn get_target(&self) -> JsValue {
                let c: Rc<dyn Control> = self.inner.clone();
                ol_controls::control_target(&c).map_or(JsValue::NULL, JsValue::from)
            }
            /// Removes the control from its map and its element from the
            /// document. The object stays usable.
            pub fn dispose(&self) {
                let c: Rc<dyn Control> = self.inner.clone();
                remove_from_map(&c);
                ol_controls::set_control_target(&c, None);
                self.inner.element().remove();
            }
            /// Redraws the control for the current map state (called on
            /// every map render; the event argument is ignored).
            pub fn render(&self, _map_event: &JsValue) {
                let c: Rc<dyn Control> = self.inner.clone();
                if let Some(h) = ol_controls::control_host(&c) {
                    c.on_postrender(&h);
                }
            }
        }
    };
}

control_api!(Zoom, "Zoom");
control_api!(Rotate, "Rotate");
control_api!(Attribution, "Attribution");
control_api!(ScaleLine, "ScaleLine");
control_api!(MousePosition, "MousePosition");
control_api!(FullScreen, "FullScreen");
control_api!(ZoomToExtent, "ZoomToExtent");

#[wasm_bindgen(js_class = ScaleLine)]
impl ScaleLine {
    #[wasm_bindgen(js_name = getUnits)]
    pub fn get_units(&self) -> String {
        self.inner.options().units.name().to_string()
    }
    #[wasm_bindgen(getter, js_name = minWidth_)]
    pub fn min_width_(&self) -> f64 {
        self.inner.options().min_width
    }
    #[wasm_bindgen(getter, js_name = maxWidth_)]
    pub fn max_width_(&self) -> Option<f64> {
        self.inner.options().max_width
    }
    #[wasm_bindgen(getter, js_name = innerElement_)]
    pub fn inner_element_(&self) -> web_sys::HtmlElement {
        self.inner.inner_element()
    }
}

/// The `render` option of `ScaleLine`: `f(mapEvent)` replaces the default
/// rendering and runs on every map postrender (and `map.renderSync()`).
pub(crate) fn scale_render_option(c: &Rc<ol_controls::ScaleLine>, f: JsValue) {
    let Some(f) = f.dyn_ref::<Function>().cloned() else {
        return;
    };
    c.set_render_hook(Rc::new(move || {
        let ev = js_sys::Object::new();
        let _ = js_sys::Reflect::set(&ev, &"type".into(), &"postrender".into());
        if let Err(e) = f.call1(&JsValue::NULL, &ev) {
            web_sys::console::error_1(&e);
        }
    }));
}

#[wasm_bindgen(js_class = ZoomToExtent)]
impl ZoomToExtent {
    /// What the button does: fits the view to the extent.
    #[wasm_bindgen(js_name = handleZoomToExtent)]
    pub fn handle_zoom_to_extent(&self) {
        self.inner.handle_zoom_to_extent();
    }
}

#[wasm_bindgen(js_class = FullScreen)]
impl FullScreen {
    #[wasm_bindgen(getter, js_name = button_)]
    pub fn button_(&self) -> web_sys::HtmlElement {
        self.inner.button()
    }
    #[wasm_bindgen(getter, js_name = labelNode_)]
    pub fn label_node_(&self) -> web_sys::Node {
        self.inner.label_node()
    }
    #[wasm_bindgen(getter, js_name = labelActiveNode_)]
    pub fn label_active_node_(&self) -> web_sys::Node {
        self.inner.label_active_node()
    }
}

#[wasm_bindgen(js_class = Overlay)]
impl Overlay {
    /// The container element placed in the map (`overlay.element`); the
    /// user's element is `getElement()`.
    #[wasm_bindgen(getter)]
    pub fn element(&self) -> web_sys::HtmlElement {
        self.inner.element()
    }
    #[wasm_bindgen(js_name = setVisible)]
    pub fn set_visible(&self, v: bool) {
        self.inner.set_visible(v);
    }
    #[wasm_bindgen(js_name = getVisible)]
    pub fn get_visible(&self) -> bool {
        self.inner.visible()
    }
}
