//! Shared layer options and observable parity for every facade layer
//! class (`TileLayer`, `VectorLayer`, `ImageLayer`, `VectorTileLayer`):
//! `minResolution`, `maxResolution`, `minZoom`, `maxZoom`, `extent`,
//! `background`, `className`, `preload` as constructor options and
//! getters/setters, plus `get/set/getProperties/setProperties/on/once/un`
//! with `change:<key>` events. The decision logic is in
//! `ol_web::layer_limits` (native tests); this file only converts JS values.
//!
//! The state of `properties` and listeners lives in a thread-local table
//! keyed by the layer's process-unique uid (several JS wrapper objects may
//! share one cell); entries are never freed (small, per layer created).
use crate::{array_arg, get};
use js_sys::{Array, Function, Object, Reflect};
use ol_web::layer_limits::Background;
use ol_web::logic::LayerCell;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

type Listener = (u32, String, Function, bool);

#[derive(Default)]
struct Obs {
    props: Vec<(String, JsValue)>,
    listeners: Vec<Listener>,
    next_key: u32,
    background: JsValue,
}

thread_local! {
    static OBS: RefCell<HashMap<u32, Obs>> = RefCell::new(HashMap::new());
}

fn with_obs<R>(cell: &LayerCell, f: impl FnOnce(&mut Obs) -> R) -> R {
    OBS.with(|o| f(o.borrow_mut().entry(cell.uid()).or_default()))
}

fn num(o: &JsValue, k: &str) -> Option<f64> {
    get(o, k).as_f64()
}

fn extent_arg(v: &JsValue) -> Option<[f64; 4]> {
    let a = array_arg(v)?;
    let mut e = [0.0; 4];
    for (i, slot) in e.iter_mut().enumerate() {
        *slot = a.get(i as u32).as_f64()?;
    }
    // The API takes the extent in the user projection (`useGeographic`).
    Some(ol_web::userproj::from_user_extent(
        e,
        &crate::active_view_code(),
    ))
}

fn background_of(v: &JsValue) -> Background {
    if let Some(s) = v.as_string() {
        return Background::Color(s);
    }
    if let Some(f) = v.dyn_ref::<Function>() {
        let f = f.clone();
        return Background::Func(Rc::new(move |r| {
            f.call1(&JsValue::NULL, &JsValue::from_f64(r))
                .ok()
                .and_then(|v| v.as_string())
        }));
    }
    Background::None
}

/// Apply the layer options of a constructor `options` object.
pub(crate) fn apply_options(cell: &LayerCell, options: &JsValue) {
    let ext = extent_arg(&get(options, "extent"));
    let bg = get(options, "background");
    let class = get(options, "className").as_string();
    let (minr, maxr) = (num(options, "minResolution"), num(options, "maxResolution"));
    let (minz, maxz) = (num(options, "minZoom"), num(options, "maxZoom"));
    let pre = num(options, "preload");
    cell.update_opts(|o| {
        if let Some(v) = minr {
            o.limits.min_resolution = v;
        }
        if let Some(v) = maxr {
            o.limits.max_resolution = v;
        }
        if let Some(v) = minz {
            o.limits.min_zoom = v;
        }
        if let Some(v) = maxz {
            o.limits.max_zoom = v;
        }
        o.limits.extent = ext;
        o.background = background_of(&bg);
        if let Some(c) = class {
            o.class_name = c;
        }
        if let Some(p) = pre {
            o.preload = p;
        }
    });
    with_obs(cell, |s| s.background = bg);
    let props = get(options, "properties");
    if props.is_object() {
        set_properties(cell, &props, true);
    }
}

fn event_obj(typ: &str, key: &str, old: &JsValue) -> JsValue {
    let o = Object::new();
    let set = |k: &str, v: &JsValue| {
        let _ = Reflect::set(&o, &JsValue::from_str(k), v);
    };
    set("type", &JsValue::from_str(typ));
    set("key", &JsValue::from_str(key));
    set("oldValue", old);
    o.into()
}

/// Dispatch `change:<key>` and `change` to the layer's listeners with no
/// table borrow held (listeners may call back into the layer).
pub(crate) fn fire(cell: &LayerCell, key: &str, old: &JsValue) {
    let typ = format!("change:{key}");
    let fs: Vec<Function> = with_obs(cell, |s| {
        let fs = s
            .listeners
            .iter()
            .filter(|l| l.1 == typ || l.1 == "propertychange")
            .map(|l| l.2.clone())
            .collect();
        s.listeners.retain(|l| !(l.3 && l.1 == typ));
        fs
    });
    let ev = event_obj(&typ, key, old);
    for f in fs {
        if let Err(e) = f.call1(&JsValue::NULL, &ev) {
            web_sys::console::error_1(&e);
        }
    }
}

fn get_prop(cell: &LayerCell, key: &str) -> JsValue {
    let o = cell.opts();
    let l = o.limits;
    let n = JsValue::from_f64;
    match key {
        "opacity" => n(cell.props().opacity),
        "visible" => JsValue::from_bool(cell.props().visible),
        "zIndex" => n(cell.z_index() as f64),
        "minResolution" => n(l.min_resolution),
        "maxResolution" => n(l.max_resolution),
        "minZoom" => n(l.min_zoom),
        "maxZoom" => n(l.max_zoom),
        "extent" => l.extent.map_or(JsValue::UNDEFINED, |e| {
            let e = ol_web::userproj::to_user_extent(e, &crate::active_view_code());
            e.iter().map(|v| n(*v)).collect::<Array>().into()
        }),
        "className" => JsValue::from_str(&o.class_name),
        "preload" => n(o.preload),
        "background" => with_obs(cell, |s| s.background.clone()),
        k => with_obs(cell, |s| {
            s.props
                .iter()
                .find(|p| p.0 == k)
                .map_or(JsValue::UNDEFINED, |p| p.1.clone())
        }),
    }
}

fn set_prop(cell: &LayerCell, key: &str, v: &JsValue, silent: bool) {
    let old = get_prop(cell, key);
    let f = v.as_f64();
    match key {
        "opacity" => cell.set_opacity(f.unwrap_or(1.0)),
        "visible" => cell.set_visible(v.as_bool().unwrap_or(true)),
        "zIndex" => cell.set_z_index(f.unwrap_or(0.0) as i32),
        "minResolution" => cell.update_opts(|o| o.limits.min_resolution = f.unwrap_or(0.0)),
        "maxResolution" => {
            cell.update_opts(|o| o.limits.max_resolution = f.unwrap_or(f64::INFINITY))
        }
        "minZoom" => cell.update_opts(|o| o.limits.min_zoom = f.unwrap_or(f64::NEG_INFINITY)),
        "maxZoom" => cell.update_opts(|o| o.limits.max_zoom = f.unwrap_or(f64::INFINITY)),
        "extent" => {
            let e = extent_arg(v);
            cell.update_opts(|o| o.limits.extent = e)
        }
        "className" => {
            let c = v.as_string().unwrap_or_default();
            cell.update_opts(|o| o.class_name = c)
        }
        "preload" => cell.update_opts(|o| o.preload = f.unwrap_or(0.0)),
        "background" => {
            let b = background_of(v);
            cell.update_opts(|o| o.background = b);
            with_obs(cell, |s| s.background = v.clone());
        }
        k => with_obs(cell, |s| match s.props.iter_mut().find(|p| p.0 == k) {
            Some(p) => p.1 = v.clone(),
            None => s.props.push((k.to_string(), v.clone())),
        }),
    }
    if !silent {
        fire(cell, key, &old);
    }
}

fn set_properties(cell: &LayerCell, props: &JsValue, silent: bool) {
    let Some(o) = props.dyn_ref::<Object>() else {
        return;
    };
    for k in Object::keys(o).iter() {
        if let Some(k) = k.as_string() {
            set_prop(cell, &k, &get(props, &k), silent);
        }
    }
}

fn properties(cell: &LayerCell) -> JsValue {
    let o = Object::new();
    for (k, v) in with_obs(cell, |s| s.props.clone()) {
        let _ = Reflect::set(&o, &JsValue::from_str(&k), &v);
    }
    // Built-ins, like `getProperties()` of an OL layer.
    for k in ["opacity", "visible", "zIndex"] {
        let _ = Reflect::set(&o, &JsValue::from_str(k), &get_prop(cell, k));
    }
    o.into()
}

fn add_listener(
    cell: &Rc<LayerCell>,
    typ: &str,
    f: &Function,
    once: bool,
) -> Result<JsValue, JsValue> {
    let key = with_obs(cell, |s| {
        s.next_key += 1;
        s.listeners
            .push((s.next_key, typ.to_string(), f.clone(), once));
        s.next_key
    });
    let o = Object::new();
    let set = |k: &str, v: &JsValue| {
        let _ = Reflect::set(&o, &JsValue::from_str(k), v);
    };
    set("type", &JsValue::from_str(typ));
    set("listener", f);
    set("key", &JsValue::from_f64(key as f64));
    let c = cell.clone();
    crate::helpers::add_unlisten(&o, move || {
        with_obs(&c, |s| s.listeners.retain(|l| l.0 != key));
    });
    Ok(o.into())
}

fn remove_listener(cell: &LayerCell, typ: &JsValue, f: &JsValue) {
    if let Some(k) = get(typ, "key").as_f64() {
        with_obs(cell, |s| s.listeners.retain(|l| l.0 != k as u32));
        return;
    }
    if let (Some(t), Some(f)) = (typ.as_string(), f.dyn_ref::<Function>()) {
        with_obs(cell, |s| {
            if let Some(i) = s.listeners.iter().position(|l| l.1 == t && l.2 == *f) {
                s.listeners.remove(i);
            }
        });
    }
}

/// Adds the shared option accessors and the observable API to a layer
/// class that has a `cell: Rc<LayerCell>` field.
macro_rules! layer_common {
    ($ty:ident) => {
        #[wasm_bindgen::prelude::wasm_bindgen(js_class = $ty)]
        impl $ty {
            #[wasm_bindgen::prelude::wasm_bindgen(js_name = getMinResolution)]
            pub fn lo_get_min_resolution(&self) -> f64 {
                self.cell.limits().min_resolution
            }
            #[wasm_bindgen::prelude::wasm_bindgen(js_name = setMinResolution)]
            pub fn lo_set_min_resolution(&self, v: f64) {
                $crate::layer_opts::set_js(&self.cell, "minResolution", &v.into());
            }
            #[wasm_bindgen::prelude::wasm_bindgen(js_name = getMaxResolution)]
            pub fn lo_get_max_resolution(&self) -> f64 {
                self.cell.limits().max_resolution
            }
            #[wasm_bindgen::prelude::wasm_bindgen(js_name = setMaxResolution)]
            pub fn lo_set_max_resolution(&self, v: f64) {
                $crate::layer_opts::set_js(&self.cell, "maxResolution", &v.into());
            }
            #[wasm_bindgen::prelude::wasm_bindgen(js_name = getMinZoom)]
            pub fn lo_get_min_zoom(&self) -> f64 {
                self.cell.limits().min_zoom
            }
            #[wasm_bindgen::prelude::wasm_bindgen(js_name = setMinZoom)]
            pub fn lo_set_min_zoom(&self, v: f64) {
                $crate::layer_opts::set_js(&self.cell, "minZoom", &v.into());
            }
            #[wasm_bindgen::prelude::wasm_bindgen(js_name = getMaxZoom)]
            pub fn lo_get_max_zoom(&self) -> f64 {
                self.cell.limits().max_zoom
            }
            #[wasm_bindgen::prelude::wasm_bindgen(js_name = setMaxZoom)]
            pub fn lo_set_max_zoom(&self, v: f64) {
                $crate::layer_opts::set_js(&self.cell, "maxZoom", &v.into());
            }
            /// `[minx, miny, maxx, maxy]` or undefined.
            #[wasm_bindgen::prelude::wasm_bindgen(js_name = getExtent)]
            pub fn lo_get_extent(&self) -> wasm_bindgen::JsValue {
                $crate::layer_opts::get_js(&self.cell, "extent")
            }
            #[wasm_bindgen::prelude::wasm_bindgen(js_name = setExtent)]
            pub fn lo_set_extent(&self, v: &wasm_bindgen::JsValue) {
                $crate::layer_opts::set_js(&self.cell, "extent", v);
            }
            #[wasm_bindgen::prelude::wasm_bindgen(js_name = getBackground)]
            pub fn lo_get_background(&self) -> wasm_bindgen::JsValue {
                $crate::layer_opts::get_js(&self.cell, "background")
            }
            #[wasm_bindgen::prelude::wasm_bindgen(js_name = setBackground)]
            pub fn lo_set_background(&self, v: &wasm_bindgen::JsValue) {
                $crate::layer_opts::set_js(&self.cell, "background", v);
            }
            #[wasm_bindgen::prelude::wasm_bindgen(js_name = getClassName)]
            pub fn lo_get_class_name(&self) -> String {
                self.cell.opts().class_name
            }
            #[wasm_bindgen::prelude::wasm_bindgen(js_name = getPreload)]
            pub fn lo_get_preload(&self) -> f64 {
                self.cell.opts().preload
            }
            #[wasm_bindgen::prelude::wasm_bindgen(js_name = setPreload)]
            pub fn lo_set_preload(&self, v: f64) {
                $crate::layer_opts::set_js(&self.cell, "preload", &v.into());
            }
            #[wasm_bindgen::prelude::wasm_bindgen(js_name = get)]
            pub fn lo_get(&self, key: &str) -> wasm_bindgen::JsValue {
                $crate::layer_opts::get_js(&self.cell, key)
            }
            #[wasm_bindgen::prelude::wasm_bindgen(js_name = set)]
            pub fn lo_set(&self, key: &str, v: &wasm_bindgen::JsValue, silent: Option<bool>) {
                $crate::layer_opts::set_js_silent(&self.cell, key, v, silent.unwrap_or(false));
            }
            #[wasm_bindgen::prelude::wasm_bindgen(js_name = getProperties)]
            pub fn lo_get_properties(&self) -> wasm_bindgen::JsValue {
                $crate::layer_opts::properties_js(&self.cell)
            }
            #[wasm_bindgen::prelude::wasm_bindgen(js_name = setProperties)]
            pub fn lo_set_properties(&self, p: &wasm_bindgen::JsValue, silent: Option<bool>) {
                $crate::layer_opts::set_properties_js(&self.cell, p, silent.unwrap_or(false));
            }
            #[wasm_bindgen::prelude::wasm_bindgen(js_name = on)]
            pub fn lo_on(
                &self,
                typ: &str,
                f: &js_sys::Function,
            ) -> Result<wasm_bindgen::JsValue, wasm_bindgen::JsValue> {
                $crate::layer_opts::on_js(&self.cell, typ, f, false)
            }
            #[wasm_bindgen::prelude::wasm_bindgen(js_name = once)]
            pub fn lo_once(
                &self,
                typ: &str,
                f: &js_sys::Function,
            ) -> Result<wasm_bindgen::JsValue, wasm_bindgen::JsValue> {
                $crate::layer_opts::on_js(&self.cell, typ, f, true)
            }
            #[wasm_bindgen::prelude::wasm_bindgen(js_name = un)]
            pub fn lo_un(&self, typ: &wasm_bindgen::JsValue, f: &wasm_bindgen::JsValue) {
                $crate::layer_opts::un_js(&self.cell, typ, f);
            }
        }
    };
}
pub(crate) use layer_common;

pub(crate) fn get_js(cell: &LayerCell, key: &str) -> JsValue {
    get_prop(cell, key)
}
pub(crate) fn set_js(cell: &LayerCell, key: &str, v: &JsValue) {
    set_prop(cell, key, v, false);
}
pub(crate) fn set_js_silent(cell: &LayerCell, key: &str, v: &JsValue, silent: bool) {
    set_prop(cell, key, v, silent);
}
pub(crate) fn properties_js(cell: &LayerCell) -> JsValue {
    properties(cell)
}
pub(crate) fn set_properties_js(cell: &LayerCell, p: &JsValue, silent: bool) {
    set_properties(cell, p, silent);
}
pub(crate) fn on_js(
    cell: &Rc<LayerCell>,
    typ: &str,
    f: &Function,
    once: bool,
) -> Result<JsValue, JsValue> {
    add_listener(cell, typ, f, once)
}
pub(crate) fn un_js(cell: &LayerCell, typ: &JsValue, f: &JsValue) {
    remove_listener(cell, typ, f);
}
