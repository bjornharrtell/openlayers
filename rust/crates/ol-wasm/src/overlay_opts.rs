//! Overlay extras: `id`/`getId`, `className`, `stopEvent`, `insertFirst`,
//! `getOptions`, `setElement`, `getPositioning`, `getMap`/`setMap`,
//! `on/un/once` for `change:*`, and `map.getOverlayById`.
use crate::controls::Overlay;
use crate::{get, Map};
use js_sys::{Function, Object, Reflect};
use ol_controls::{AutoPan, Overlay as CoreOverlay};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

#[derive(Default)]
struct Extra {
    options: JsValue,
    id: JsValue,
    listeners: Vec<(String, Function, bool)>,
}

thread_local! {
    static EXTRA: RefCell<HashMap<u32, Extra>> = RefCell::new(HashMap::new());
}

fn with<R>(id: u32, f: impl FnOnce(&mut Extra) -> R) -> R {
    EXTRA.with(|m| f(m.borrow_mut().entry(id).or_default()))
}

/// Apply the constructor options not handled by `Overlay::new`.
pub(crate) fn init(id: u32, inner: &Rc<CoreOverlay>, options: &JsValue) {
    let opt_bool = |k: &str, d: bool| get(options, k).as_bool().unwrap_or(d);
    inner.set_container_options(opt_bool("stopEvent", true), opt_bool("insertFirst", true));
    if let Some(c) = get(options, "className").as_string() {
        inner.set_class_name(&c);
    }
    // Older `autoPanMargin` / `autoPanAnimation` options.
    if get(options, "autoPan").is_truthy() {
        let d = AutoPan::default();
        let margin = get(options, "autoPanMargin").as_f64();
        let dur = get(&get(options, "autoPanAnimation"), "duration").as_f64();
        if margin.is_some() || dur.is_some() {
            let cur = get(&get(options, "autoPan"), "margin").as_f64();
            inner.set_auto_pan(Some(AutoPan {
                margin: margin.or(cur).unwrap_or(d.margin),
                duration: dur
                    .or_else(|| {
                        get(&get(&get(options, "autoPan"), "animation"), "duration").as_f64()
                    })
                    .unwrap_or(d.duration),
            }));
        }
    }
    with(id, |e| {
        e.options = options.clone();
        e.id = get(options, "id");
    });
}

pub(crate) fn forget(id: u32) {
    EXTRA.with(|m| m.borrow_mut().remove(&id));
}

/// Call the listeners of `typ` (`once` listeners are dropped).
pub(crate) fn fire(id: u32, typ: &str) {
    let calls: Vec<Function> = with(id, |e| {
        let c = e
            .listeners
            .iter()
            .filter(|(t, _, _)| t == typ)
            .map(|(_, f, _)| f.clone())
            .collect();
        e.listeners.retain(|(t, _, once)| !(t == typ && *once));
        c
    });
    if calls.is_empty() {
        return;
    }
    let ev = Object::new();
    let _ = Reflect::set(&ev, &"type".into(), &typ.into());
    let _ = Reflect::set(
        &ev,
        &"key".into(),
        &typ.trim_start_matches("change:").into(),
    );
    for f in calls {
        let _ = f.call1(&JsValue::NULL, &ev);
    }
}

#[wasm_bindgen(js_class = Overlay)]
impl Overlay {
    #[wasm_bindgen(js_name = getId)]
    pub fn get_id(&self) -> JsValue {
        with(self.id, |e| e.id.clone())
    }

    #[wasm_bindgen(js_name = getOptions)]
    pub fn get_options(&self) -> JsValue {
        with(self.id, |e| e.options.clone())
    }

    #[wasm_bindgen(js_name = getPositioning)]
    pub fn get_positioning(&self) -> String {
        ol_controls::autopan::positioning_name(self.inner.positioning()).to_string()
    }

    #[wasm_bindgen(js_name = setElement)]
    pub fn set_element(&self, el: &JsValue) -> Result<(), JsValue> {
        let el: web_sys::HtmlElement = el
            .clone()
            .dyn_into()
            .map_err(|_| JsValue::from_str("Overlay: element must be an HTMLElement"))?;
        self.inner.set_content(el);
        fire(self.id, "change:element");
        Ok(())
    }

    /// `getMap` is not tracked (the facade cannot see the map's JS object):
    /// returns `null`.
    #[wasm_bindgen(js_name = getMap)]
    pub fn get_map(&self) -> JsValue {
        JsValue::NULL
    }

    /// `setMap(null)` removes the overlay from its map. `setMap(map)` is
    /// not supported: use `map.addOverlay(overlay)`.
    #[wasm_bindgen(js_name = setMap)]
    pub fn set_map(&self, map: &JsValue) -> Result<(), JsValue> {
        if map.is_null() || map.is_undefined() {
            if self.inner.detach() {
                fire(self.id, "change:map");
            }
            return Ok(());
        }
        Err(JsValue::from_str(
            "Overlay.setMap(map) is not supported: use map.addOverlay(overlay)",
        ))
    }

    pub fn on(&self, typ: &str, f: &Function) {
        with(self.id, |e| {
            e.listeners.push((typ.to_string(), f.clone(), false))
        });
    }

    pub fn once(&self, typ: &str, f: &Function) {
        with(self.id, |e| {
            e.listeners.push((typ.to_string(), f.clone(), true))
        });
    }

    pub fn un(&self, typ: &str, f: &Function) {
        with(self.id, |e| {
            e.listeners.retain(|(t, g, _)| {
                !(t == typ && JsValue::from(g.clone()) == JsValue::from(f.clone()))
            })
        });
    }
}

#[wasm_bindgen(js_class = Map)]
impl Map {
    /// The overlay with this id (compared as strings), or `null`.
    #[wasm_bindgen(js_name = getOverlayById)]
    pub fn get_overlay_by_id(&self, id: &JsValue) -> JsValue {
        let key = |v: &JsValue| String::from(js_sys::JsString::from(v.clone()));
        if id.is_undefined() || id.is_null() {
            return JsValue::NULL;
        }
        let want = key(id);
        let found = self.overlays.borrow().iter().find_map(|o| {
            let oid = get(o, "_oid").as_f64()? as u32;
            let v = with(oid, |e| e.id.clone());
            (!v.is_undefined() && !v.is_null() && key(&v) == want).then(|| o.clone())
        });
        found.unwrap_or(JsValue::NULL)
    }
}
