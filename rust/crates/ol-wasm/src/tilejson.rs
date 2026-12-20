//! `TileJSON` source: an XYZ-like source whose url template, zoom range,
//! attribution come from a TileJSON document (fetched from `url`, or
//! given inline as `tileJSON`). Parsing is `ol_web::tilejson`; this file is
//! the JS glue and is unverified at runtime (see PORT_STATUS.md).
//!
//! Layers using the source start unconfigured (empty url: nothing is
//! requested); when the document is ready the url, zoom range, tile size
//! and attribution are applied to every attached layer.
use super::{attributions_arg, get, tile_size_arg, TileSpec};
use crate::vector::{lookup, Reg};
use js_sys::{Array, Function, Object, Reflect};
use ol_web::logic::LayerCell;
use ol_web::tilejson::{parse_tilejson, TileJson};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    Loading,
    Ready,
    Error,
}

impl State {
    fn name(self) -> &'static str {
        match self {
            State::Loading => "loading",
            State::Ready => "ready",
            State::Error => "error",
        }
    }
}

type Listener = (u32, String, Function, bool);

pub(crate) struct TileJsonCell {
    state: Cell<State>,
    doc: RefCell<Option<TileJson>>,
    raw: RefCell<JsValue>,
    tile_size: u32,
    wrap_x: bool,
    /// `attributions` option: wins over the document's.
    attributions: Option<String>,
    layers: RefCell<Vec<Weak<LayerCell>>>,
    listeners: RefCell<Vec<Listener>>,
    next_key: Cell<u32>,
}

impl TileJsonCell {
    fn attribution(&self) -> String {
        match (&self.attributions, &*self.doc.borrow()) {
            (Some(a), _) => a.clone(),
            (None, Some(d)) => d.attribution.clone(),
            _ => String::new(),
        }
    }

    pub(crate) fn tile_spec(&self) -> TileSpec {
        let d = self.doc.borrow();
        TileSpec {
            url: d.as_ref().map(|d| d.url.clone()).unwrap_or_default(),
            min_zoom: d.as_ref().map_or(0, |d| d.min_zoom),
            max_zoom: d.as_ref().map_or(22, |d| d.max_zoom),
            tile_size: self.tile_size,
            attributions: self.attribution(),
            wrap_x: self.wrap_x,
            tile_pixel_ratio: 1,
            projection: None,
            grid: None,
        }
    }

    fn apply(&self, l: &LayerCell) {
        if self.state.get() != State::Ready {
            return;
        }
        let s = self.tile_spec();
        l.set_url(&s.url);
        l.set_tile_options(s.min_zoom, s.max_zoom, s.tile_size);
        l.set_attributions(&s.attributions);
    }

    fn finish(&self, result: Result<(TileJson, JsValue), String>) {
        match result {
            Ok((doc, raw)) => {
                *self.doc.borrow_mut() = Some(doc);
                *self.raw.borrow_mut() = raw;
                self.state.set(State::Ready);
                self.layers.borrow_mut().retain(|w| w.strong_count() > 0);
                for l in self.layers.borrow().iter().filter_map(Weak::upgrade) {
                    self.apply(&l);
                }
            }
            Err(e) => {
                web_sys::console::error_1(&JsValue::from_str(&format!("TileJSON: {e}")));
                self.state.set(State::Error);
            }
        }
        self.emit("change");
        if self.state.get() == State::Ready {
            self.emit("ready");
        }
    }

    fn emit(&self, typ: &str) {
        let hits: Vec<Listener> = self
            .listeners
            .borrow()
            .iter()
            .filter(|l| l.1 == typ)
            .cloned()
            .collect();
        for (k, _, f, once) in hits {
            if once {
                self.listeners.borrow_mut().retain(|l| l.0 != k);
            }
            let ev = Object::new();
            let _ = Reflect::set(&ev, &"type".into(), &JsValue::from_str(typ));
            if let Err(e) = f.call1(&JsValue::NULL, &ev) {
                web_sys::console::error_1(&e);
            }
        }
    }
}

fn json_parse(text: &str) -> JsValue {
    js_sys::JSON::parse(text).unwrap_or(JsValue::NULL)
}

fn parse_both(text: &str) -> Result<(TileJson, JsValue), String> {
    parse_tilejson(text).map(|d| (d, json_parse(text)))
}

/// `fetch(url)` through the global function (no extra web-sys features).
async fn fetch_text(url: &str) -> Result<String, String> {
    let js = |e: JsValue| format!("{e:?}");
    let global = js_sys::global();
    let fetch: Function = Reflect::get(&global, &"fetch".into())
        .map_err(js)?
        .dyn_into()
        .map_err(|_| "fetch is not available".to_string())?;
    let resp = JsFuture::from(
        fetch
            .call1(&global, &JsValue::from_str(url))
            .map_err(js)?
            .unchecked_into::<js_sys::Promise>(),
    )
    .await
    .map_err(js)?;
    if get(&resp, "ok").as_bool() == Some(false) {
        return Err(format!(
            "HTTP {} for {url}",
            get(&resp, "status").as_f64().unwrap_or(0.0)
        ));
    }
    let text: Function = get(&resp, "text")
        .dyn_into()
        .map_err(|_| "bad response".to_string())?;
    let t = JsFuture::from(
        text.call0(&resp)
            .map_err(js)?
            .unchecked_into::<js_sys::Promise>(),
    )
    .await
    .map_err(js)?;
    t.as_string().ok_or_else(|| "empty response".to_string())
}

/// `new TileJSON({url, tileJSON, crossOrigin, jsonp, tileSize, wrapX,
/// attributions})`. `crossOrigin`, `jsonp`, `reprojectionErrorThreshold`
/// are ignored; `bounds`, `grids` and `data` of the document are ignored
/// (use the layer `extent` option for bounds). Only `tiles[0]` is used.
#[wasm_bindgen(js_name = TileJSON)]
pub struct TileJsonSource {
    s: Reg<TileJsonCell>,
}

#[wasm_bindgen(js_class = TileJSON)]
impl TileJsonSource {
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Result<TileJsonSource, JsValue> {
        let attr = get(options, "attributions");
        let cell = Rc::new(TileJsonCell {
            state: Cell::new(State::Loading),
            doc: RefCell::new(None),
            raw: RefCell::new(JsValue::NULL),
            tile_size: tile_size_arg(&get(options, "tileSize"))?,
            wrap_x: get(options, "wrapX").as_bool().unwrap_or(true),
            attributions: (!attr.is_undefined()).then(|| attributions_arg(&attr)),
            layers: RefCell::new(Vec::new()),
            listeners: RefCell::new(Vec::new()),
            next_key: Cell::new(1),
        });
        let inline = get(options, "tileJSON");
        if !inline.is_undefined() && !inline.is_null() {
            let text = match inline.as_string() {
                Some(s) => s,
                None => js_sys::JSON::stringify(&inline)
                    .ok()
                    .and_then(|s| s.as_string())
                    .ok_or_else(|| JsValue::from_str("tileJSON must be an object"))?,
            };
            cell.finish(parse_both(&text));
        } else if let Some(url) = get(options, "url").as_string() {
            let c = cell.clone();
            wasm_bindgen_futures::spawn_local(async move {
                let r = match fetch_text(&url).await {
                    Ok(t) => parse_both(&t),
                    Err(e) => Err(e),
                };
                c.finish(r);
            });
        } else {
            return Err(JsValue::from_str(
                "TileJSON: `url` or `tileJSON` is required",
            ));
        }
        Ok(TileJsonSource { s: Reg::new(cell) })
    }
    #[wasm_bindgen(getter, js_name = _id)]
    pub fn id(&self) -> u32 {
        self.s.id()
    }
    /// `'loading'`, `'ready'` or `'error'`.
    #[wasm_bindgen(js_name = getState)]
    pub fn get_state(&self) -> String {
        self.s.rc().state.get().name().into()
    }
    /// The parsed document (a plain object), or `null` until loaded.
    #[wasm_bindgen(js_name = getTileJSON)]
    pub fn get_tile_json(&self) -> JsValue {
        self.s.rc().raw.borrow().clone()
    }
    #[wasm_bindgen(js_name = getAttributions)]
    pub fn get_attributions(&self) -> Array {
        Array::of1(&JsValue::from_str(&self.s.rc().attribution()))
    }
    #[wasm_bindgen(js_name = getUrls)]
    pub fn get_urls(&self) -> JsValue {
        match &*self.s.rc().doc.borrow() {
            Some(d) => Array::of1(&JsValue::from_str(&d.url)).into(),
            None => JsValue::NULL,
        }
    }
    /// Events `change` (state changed) and `ready` (document applied).
    /// Returns a key usable with `un` / `unByKey`.
    pub fn on(&self, typ: &str, f: &Function) -> JsValue {
        self.add(typ, f, false)
    }
    pub fn once(&self, typ: &str, f: &Function) -> JsValue {
        self.add(typ, f, true)
    }
    /// `un(key)` or `un(type, listener)`.
    pub fn un(&self, typ: &JsValue, f: &JsValue) {
        let c = self.s.rc();
        if let Some(k) = get(typ, "key").as_f64() {
            c.listeners.borrow_mut().retain(|l| l.0 != k as u32);
        } else if let Some(name) = typ.as_string() {
            c.listeners
                .borrow_mut()
                .retain(|l| !(l.1 == name && AsRef::<JsValue>::as_ref(&l.2) == f));
        }
    }
}

impl TileJsonSource {
    fn add(&self, typ: &str, f: &Function, once: bool) -> JsValue {
        let c = self.s.rc();
        let k = c.next_key.get();
        c.next_key.set(k + 1);
        c.listeners
            .borrow_mut()
            .push((k, typ.to_string(), f.clone(), once));
        let o = Object::new();
        let _ = Reflect::set(&o, &"type".into(), &JsValue::from_str(typ));
        let _ = Reflect::set(&o, &"listener".into(), f);
        let _ = Reflect::set(&o, &"key".into(), &JsValue::from_f64(k as f64));
        let w = Rc::downgrade(c);
        crate::helpers::add_unlisten(&o, move || {
            if let Some(c) = w.upgrade() {
                c.listeners.borrow_mut().retain(|l| l.0 != k);
            }
        });
        o.into()
    }
}

pub(crate) fn tilejson_source(v: &JsValue) -> Option<Rc<TileJsonCell>> {
    lookup::<TileJsonCell>(v)
}

/// Registers `layer` with a TileJSON `source` (no-op for other sources):
/// the document is applied now when ready, and when it loads later.
pub(crate) fn attach(source: &JsValue, layer: &Rc<LayerCell>) {
    let Some(c) = tilejson_source(source) else {
        return;
    };
    c.layers.borrow_mut().push(Rc::downgrade(layer));
    c.apply(layer);
}
