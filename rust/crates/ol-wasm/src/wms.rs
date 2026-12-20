//! `TileWMS`, `ImageWMS`, `ImageStatic` sources and the `ImageLayer` class.
//! State lives in `ol_web::{wms, image_layers, load_events}`; this file is
//! the JS-facing glue (unverified at runtime, see PORT_STATUS.md).
use super::{
    array_arg, attributions_arg, get, layer_props, register_layer, tile_size_arg, TileSpec, LAYERS,
};
use crate::vector::{lookup, Reg};
use js_sys::{Array, Function, Object, Reflect};
use ol_core::tilegrid::TileCoord;
use ol_web::image_layers::{ImageKind, ImageSourceCell, DEFAULT_RATIO};
use ol_web::load_events::{LoadEvent, LoadEventType, SourceHooks, UrlFn};
use ol_web::logic::{LayerCell, LayerKind};
use ol_web::wms::{Params, WmsConfig, WmsTileCell, WmsTileOptions};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wasm_bindgen::prelude::*;

fn err(m: impl Into<String>) -> JsValue {
    JsValue::from_str(&m.into())
}

/// `String(v)` of a JS value (numbers, booleans, arrays as OpenLayers'
/// `appendParams` would stringify them).
fn js_string(v: &JsValue) -> String {
    if let Some(s) = v.as_string() {
        return s;
    }
    Function::new_with_args("v", "return String(v)")
        .call1(&JsValue::NULL, v)
        .ok()
        .and_then(|r| r.as_string())
        .unwrap_or_default()
}

/// `params` object -> ordered pairs; `null` / `undefined` values are `None`.
fn params_arg(o: &JsValue) -> Vec<(String, Option<String>)> {
    if !o.is_object() {
        return Vec::new();
    }
    Object::keys(&Object::from(o.clone()))
        .iter()
        .filter_map(|k| {
            let k = k.as_string()?;
            let v = get(o, &k);
            let s = (!v.is_null() && !v.is_undefined()).then(|| js_string(&v));
            Some((k, s))
        })
        .collect()
}

fn params_of(o: &JsValue) -> Params {
    params_arg(o)
        .into_iter()
        .filter_map(|(k, v)| v.map(|v| (k, v)))
        .collect()
}

fn params_to_js(p: &Params) -> JsValue {
    let o = Object::new();
    for (k, v) in p {
        let _ = Reflect::set(&o, &JsValue::from_str(k), &JsValue::from_str(v));
    }
    o.into()
}

fn urls_arg(options: &JsValue) -> Vec<String> {
    if let Some(a) = array_arg(&get(options, "urls")) {
        return a.iter().filter_map(|u| u.as_string()).collect();
    }
    get(options, "url").as_string().into_iter().collect()
}

fn projection_arg(options: &JsValue) -> Result<Option<String>, JsValue> {
    match get(options, "projection") {
        p if p.is_undefined() || p.is_null() => Ok(None),
        p => crate::helpers::proj_code(&p)
            .map(Some)
            .ok_or_else(|| err("projection must be a code or Projection")),
    }
}

fn server_type_arg(options: &JsValue) -> Option<String> {
    get(options, "serverType").as_string()
}

fn hidpi_arg(options: &JsValue) -> bool {
    get(options, "hidpi").as_bool().unwrap_or(true)
}

fn warn_unsupported(options: &JsValue, keys: &[&str]) {
    for k in keys {
        if get(options, k).is_truthy() {
            web_sys::console::warn_1(&JsValue::from_str(&format!(
                "ol-wasm: option `{k}` is not supported and is ignored"
            )));
        }
    }
}

// ---- events ----

thread_local! {
    #[allow(clippy::type_complexity)]
    static HOOK_FNS: RefCell<Vec<(usize, u32, String, Function)>> = const { RefCell::new(Vec::new()) };
}

fn hooks_key(h: &Rc<SourceHooks>) -> usize {
    Rc::as_ptr(h) as usize
}

fn event_object(e: &LoadEvent) -> JsValue {
    let o = Object::new();
    let set = |k: &str, v: &JsValue| {
        let _ = Reflect::set(&o, &JsValue::from_str(k), v);
    };
    set("type", &JsValue::from_str(e.typ.name()));
    set("url", &JsValue::from_str(&e.url));
    if let Some([z, x, y]) = e.tile {
        let tc = Array::of3(&z.into(), &x.into(), &y.into());
        set("tileCoord", &tc);
        let tile = Object::new();
        let _ = Reflect::set(&tile, &"src".into(), &JsValue::from_str(&e.url));
        let tc2 = tc.clone();
        let f = Closure::<dyn Fn() -> JsValue>::new(move || tc2.clone().into()).into_js_value();
        let _ = Reflect::set(&tile, &"getTileCoord".into(), &f);
        set("tile", &tile);
    }
    o.into()
}

fn add_listener(
    hooks: &Rc<SourceHooks>,
    allowed: &[LoadEventType],
    typ: &JsValue,
    f: &Function,
    once: bool,
) -> Result<JsValue, JsValue> {
    // OpenLayers accepts an array of types.
    if let Some(a) = array_arg(typ) {
        let keys = Array::new();
        for t in a.iter() {
            keys.push(&add_listener(hooks, allowed, &t, f, once)?);
        }
        return Ok(keys.into());
    }
    let name = typ
        .as_string()
        .ok_or_else(|| err("event type must be a string"))?;
    let t = LoadEventType::from_name(&name)
        .filter(|t| allowed.contains(t))
        .ok_or_else(|| err(format!("unsupported event type: {name}")))?;
    let key = Rc::new(Cell::new(0u32));
    let (weak, f2, kc) = (Rc::downgrade(hooks), f.clone(), key.clone());
    let listener = Rc::new(move |e: &LoadEvent| {
        if once {
            if let Some(h) = weak.upgrade() {
                h.events().un(kc.get());
                forget(hooks_key(&h), kc.get());
            }
        }
        if let Err(er) = f2.call1(&JsValue::NULL, &event_object(e)) {
            web_sys::console::error_1(&er);
        }
    });
    let k = hooks.events().on(t, listener);
    key.set(k);
    let hk = hooks_key(hooks);
    HOOK_FNS.with(|l| l.borrow_mut().push((hk, k, name.clone(), f.clone())));
    let o = Object::new();
    let set = |n: &str, v: &JsValue| {
        let _ = Reflect::set(&o, &JsValue::from_str(n), v);
    };
    set("type", &JsValue::from_str(&name));
    set("listener", f);
    set("key", &JsValue::from_f64(k as f64));
    let h2 = hooks.clone();
    crate::helpers::add_unlisten(&o, move || {
        h2.events().un(k);
        forget(hk, k);
    });
    Ok(o.into())
}

fn forget(src: usize, key: u32) {
    HOOK_FNS.with(|l| l.borrow_mut().retain(|e| !(e.0 == src && e.1 == key)));
}

fn remove_listener(hooks: &Rc<SourceHooks>, typ: &JsValue, f: &JsValue) {
    let hk = hooks_key(hooks);
    if let Some(k) = get(typ, "key").as_f64() {
        hooks.events().un(k as u32);
        forget(hk, k as u32);
        return;
    }
    let Some(name) = typ.as_string() else { return };
    let key = HOOK_FNS.with(|l| {
        l.borrow()
            .iter()
            .find(|e| e.0 == hk && e.2 == name && **e.3 == *f)
            .map(|e| e.1)
    });
    if let Some(k) = key {
        hooks.events().un(k);
        forget(hk, k);
    }
}

const TILE_EVENTS: &[LoadEventType] = &[
    LoadEventType::TileStart,
    LoadEventType::TileEnd,
    LoadEventType::TileError,
];
const IMAGE_EVENTS: &[LoadEventType] = &[
    LoadEventType::ImageStart,
    LoadEventType::ImageEnd,
    LoadEventType::ImageError,
];

// ---- TileWMS ----

/// `new TileWMS({url | urls, params, serverType, hidpi, projection,
/// tileGrid, tileSize, gutter, attributions, tileUrlFunction})`: see
/// PORT_STATUS.md for what is ignored.
#[wasm_bindgen(js_name = TileWMS)]
pub struct TileWMS {
    s: Reg<WmsTileCell>,
}

pub(crate) fn wms_source(v: &JsValue) -> Option<Rc<WmsTileCell>> {
    lookup::<WmsTileCell>(v)
}

/// The layer-level tile options of a `TileWMS`.
pub(crate) fn tile_spec(w: &WmsTileCell) -> TileSpec {
    let o = w.options();
    TileSpec {
        url: String::new(),
        min_zoom: o.min_zoom,
        max_zoom: o.max_zoom,
        tile_size: o.tile_size,
        attributions: o.attributions.clone(),
        wrap_x: true,
        tile_pixel_ratio: 1,
        projection: o.projection.clone(),
        grid: o.grid.clone(),
    }
}

fn url_fn_of(f: &Function) -> UrlFn {
    let f = f.clone();
    UrlFn(Rc::new(move |t: TileCoord, pr: f64, code: &str| {
        let tc = Array::of3(&t.z.into(), &t.x.into(), &t.y.into());
        let proj = crate::helpers::proj_get(&JsValue::from_str(code));
        match f.call3(&JsValue::NULL, &tc, &JsValue::from_f64(pr), &proj) {
            Ok(v) => v.as_string(),
            Err(e) => {
                web_sys::console::error_1(&e);
                None
            }
        }
    }))
}

#[wasm_bindgen(js_class = TileWMS)]
impl TileWMS {
    /// `tileUrlFunction(tileCoord, pixelRatio, projection)` is called on the
    /// main thread for every tile request while the map plans tiles (it
    /// must return a url and must not call into the map). `tileLoadFunction`
    /// and `crossOrigin` are ignored (a warning is logged); `gutter` is
    /// stored but no gutter is requested.
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Result<TileWMS, JsValue> {
        warn_unsupported(options, &["tileLoadFunction"]);
        let projection = projection_arg(options)?;
        let grid = crate::tilegrid::grid_of_option(&get(options, "tileGrid"))?;
        let (min_zoom, max_zoom, tile_size) = match &grid {
            Some(g) => (g.min_zoom, g.max_zoom, g.tile_size),
            None => (0, 19, tile_size_arg(&get(options, "tileSize"))?),
        };
        let attr = get(options, "attributions");
        let cfg = WmsConfig {
            urls: urls_arg(options),
            params: params_of(&get(options, "params")),
            server_type: server_type_arg(options),
            hidpi: hidpi_arg(options),
            projection: projection.clone(),
        };
        let opts = WmsTileOptions {
            min_zoom,
            max_zoom,
            tile_size,
            projection,
            grid,
            attributions: if attr.is_undefined() {
                String::new()
            } else {
                attributions_arg(&attr)
            },
            gutter: get(options, "gutter")
                .as_f64()
                .map_or(0, |g| g.max(0.0) as u32),
        };
        let cell = WmsTileCell::new(cfg, opts);
        if let Some(f) = get(options, "tileUrlFunction").dyn_ref::<Function>() {
            cell.hooks().set_url_fn(Some(url_fn_of(f)));
        }
        Ok(TileWMS { s: Reg::new(cell) })
    }
    #[wasm_bindgen(getter, js_name = _id)]
    pub fn id(&self) -> u32 {
        self.s.id()
    }
    /// The params (all values are strings; `null` / `undefined` values are
    /// dropped).
    #[wasm_bindgen(js_name = getParams)]
    pub fn get_params(&self) -> JsValue {
        params_to_js(&self.s.rc().config().params)
    }
    /// Replaces all params; layers using the source drop their tiles and
    /// reload.
    #[wasm_bindgen(js_name = setParams)]
    pub fn set_params(&self, params: &JsValue) {
        self.s.rc().set_params(params_of(params));
    }
    /// Merges `params` (a `null` / `undefined` value removes the key).
    #[wasm_bindgen(js_name = updateParams)]
    pub fn update_params(&self, params: &JsValue) {
        self.s.rc().update_params(&params_arg(params));
    }
    #[wasm_bindgen(js_name = getUrls)]
    pub fn get_urls(&self) -> Array {
        self.s
            .rc()
            .config()
            .urls
            .iter()
            .map(|u| JsValue::from_str(u))
            .collect()
    }
    #[wasm_bindgen(js_name = setUrl)]
    pub fn set_url(&self, u: &str) {
        self.s.rc().set_urls(vec![u.to_string()]);
    }
    #[wasm_bindgen(js_name = setUrls)]
    pub fn set_urls(&self, urls: &JsValue) {
        let v = array_arg(urls)
            .map(|a| a.iter().filter_map(|u| u.as_string()).collect())
            .unwrap_or_default();
        self.s.rc().set_urls(v);
    }
    #[wasm_bindgen(js_name = getGutter)]
    pub fn get_gutter(&self) -> u32 {
        self.s.rc().options().gutter
    }
    /// Sets (or with `null` removes) the `tileUrlFunction`.
    #[wasm_bindgen(js_name = setTileUrlFunction)]
    pub fn set_tile_url_function(&self, f: &JsValue) {
        let h = self.s.rc().hooks().clone();
        h.set_url_fn(f.dyn_ref::<Function>().map(url_fn_of));
    }
    #[wasm_bindgen(js_name = getAttributions)]
    pub fn get_attributions(&self) -> Array {
        Array::of1(&JsValue::from_str(&self.s.rc().options().attributions))
    }
    /// Events `tileloadstart`, `tileloadend`, `tileloaderror`; the listener
    /// gets `{type, url, tileCoord, tile: {src, getTileCoord()}}`. Returns
    /// a key usable with `un` / `unByKey`.
    pub fn on(&self, typ: &JsValue, f: &Function) -> Result<JsValue, JsValue> {
        add_listener(self.s.rc().hooks(), TILE_EVENTS, typ, f, false)
    }
    pub fn once(&self, typ: &JsValue, f: &Function) -> Result<JsValue, JsValue> {
        add_listener(self.s.rc().hooks(), TILE_EVENTS, typ, f, true)
    }
    /// `un(key)` or `un(type, listener)`.
    pub fn un(&self, typ: &JsValue, f: &JsValue) {
        remove_listener(self.s.rc().hooks(), typ, f);
    }
}

impl TileWMS {
    pub(crate) fn from_cell(c: Rc<WmsTileCell>) -> TileWMS {
        TileWMS { s: Reg::new(c) }
    }
}

// ---- ImageWMS / ImageStatic ----

#[wasm_bindgen(js_name = ImageWMS)]
pub struct ImageWMS {
    s: Reg<ImageSourceCell>,
}

#[wasm_bindgen(js_name = ImageStatic)]
pub struct ImageStatic {
    s: Reg<ImageSourceCell>,
}

pub(crate) fn image_source(v: &JsValue) -> Option<Rc<ImageSourceCell>> {
    lookup::<ImageSourceCell>(v)
}

fn image_attributions(options: &JsValue) -> String {
    let a = get(options, "attributions");
    if a.is_undefined() {
        String::new()
    } else {
        attributions_arg(&a)
    }
}

#[wasm_bindgen(js_class = ImageWMS)]
impl ImageWMS {
    /// `new ImageWMS({url, params, ratio = 1.5, hidpi, serverType,
    /// projection, attributions})`. `crossOrigin` is ignored;
    /// `imageLoadFunction` is not supported (ignored with a warning).
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Result<ImageWMS, JsValue> {
        warn_unsupported(options, &["imageLoadFunction", "loader"]);
        let cfg = WmsConfig {
            urls: urls_arg(options).into_iter().take(1).collect(),
            params: params_of(&get(options, "params")),
            server_type: server_type_arg(options),
            hidpi: hidpi_arg(options),
            projection: projection_arg(options)?,
        };
        let ratio = get(options, "ratio").as_f64().unwrap_or(DEFAULT_RATIO);
        let kind = ImageKind::Wms { cfg, ratio };
        Ok(ImageWMS {
            s: Reg::new(ImageSourceCell::new(kind, image_attributions(options))),
        })
    }
    #[wasm_bindgen(getter, js_name = _id)]
    pub fn id(&self) -> u32 {
        self.s.id()
    }
    #[wasm_bindgen(js_name = getParams)]
    pub fn get_params(&self) -> JsValue {
        params_to_js(&self.s.rc().params())
    }
    #[wasm_bindgen(js_name = setParams)]
    pub fn set_params(&self, params: &JsValue) {
        self.s.rc().set_params(params_of(params));
    }
    #[wasm_bindgen(js_name = updateParams)]
    pub fn update_params(&self, params: &JsValue) {
        self.s.rc().update_params(&params_arg(params));
    }
    #[wasm_bindgen(js_name = getUrl)]
    pub fn get_url(&self) -> JsValue {
        match self.s.rc().url() {
            u if u.is_empty() => JsValue::UNDEFINED,
            u => JsValue::from_str(&u),
        }
    }
    #[wasm_bindgen(js_name = setUrl)]
    pub fn set_url(&self, u: &JsValue) {
        self.s.rc().set_url(&u.as_string().unwrap_or_default());
    }
    #[wasm_bindgen(js_name = getAttributions)]
    pub fn get_attributions(&self) -> Array {
        Array::of1(&JsValue::from_str(self.s.rc().attributions()))
    }
    /// Events `imageloadstart`, `imageloadend`, `imageloaderror`; the
    /// listener gets `{type, url}`.
    pub fn on(&self, typ: &JsValue, f: &Function) -> Result<JsValue, JsValue> {
        add_listener(self.s.rc().hooks(), IMAGE_EVENTS, typ, f, false)
    }
    pub fn once(&self, typ: &JsValue, f: &Function) -> Result<JsValue, JsValue> {
        add_listener(self.s.rc().hooks(), IMAGE_EVENTS, typ, f, true)
    }
    pub fn un(&self, typ: &JsValue, f: &JsValue) {
        remove_listener(self.s.rc().hooks(), typ, f);
    }
}

#[wasm_bindgen(js_class = ImageStatic)]
impl ImageStatic {
    /// `new ImageStatic({url, imageExtent, projection, attributions})`.
    /// `crossOrigin` is ignored; `imageLoadFunction` is not supported.
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Result<ImageStatic, JsValue> {
        warn_unsupported(options, &["imageLoadFunction"]);
        let url = get(options, "url")
            .as_string()
            .ok_or_else(|| err("ImageStatic: `url` is required"))?;
        let extent = crate::extent_arg(&get(options, "imageExtent"))
            .ok_or_else(|| err("ImageStatic: `imageExtent` must be [minX, minY, maxX, maxY]"))?;
        projection_arg(options)?;
        let kind = ImageKind::Static { url, extent };
        Ok(ImageStatic {
            s: Reg::new(ImageSourceCell::new(kind, image_attributions(options))),
        })
    }
    #[wasm_bindgen(getter, js_name = _id)]
    pub fn id(&self) -> u32 {
        self.s.id()
    }
    #[wasm_bindgen(js_name = getUrl)]
    pub fn get_url(&self) -> String {
        self.s.rc().url()
    }
    #[wasm_bindgen(js_name = getImageExtent)]
    pub fn get_image_extent(&self) -> Vec<f64> {
        match self.s.rc().kind() {
            ImageKind::Static { extent, .. } => extent.to_vec(),
            _ => Vec::new(),
        }
    }
    #[wasm_bindgen(js_name = getAttributions)]
    pub fn get_attributions(&self) -> Array {
        Array::of1(&JsValue::from_str(self.s.rc().attributions()))
    }
    pub fn on(&self, typ: &JsValue, f: &Function) -> Result<JsValue, JsValue> {
        add_listener(self.s.rc().hooks(), IMAGE_EVENTS, typ, f, false)
    }
    pub fn once(&self, typ: &JsValue, f: &Function) -> Result<JsValue, JsValue> {
        add_listener(self.s.rc().hooks(), IMAGE_EVENTS, typ, f, true)
    }
    pub fn un(&self, typ: &JsValue, f: &JsValue) {
        remove_listener(self.s.rc().hooks(), typ, f);
    }
}

fn image_source_js(c: Rc<ImageSourceCell>) -> JsValue {
    match c.kind() {
        ImageKind::Wms { .. } => ImageWMS { s: Reg::new(c) }.into(),
        ImageKind::Static { .. } => ImageStatic { s: Reg::new(c) }.into(),
    }
}

// ---- ImageLayer ----

/// `new ImageLayer({source: ImageWMS | ImageStatic, opacity, visible,
/// zIndex})`. Drawn in the same stage as tile layers (below vector layers),
/// ordered by z-index, ties in layer list order. No min/max zoom or
/// resolution options (the other layer classes have none either).
#[wasm_bindgen(js_name = ImageLayer)]
pub struct ImageLayer {
    cell: Rc<LayerCell>,
    id: u32,
}

impl ImageLayer {
    pub(crate) fn from_cell(cell: Rc<LayerCell>, id: u32) -> ImageLayer {
        ImageLayer { cell, id }
    }
}

fn set_image_source(cell: &LayerCell, source: &JsValue) -> Result<(), JsValue> {
    if source.is_null() || source.is_undefined() {
        cell.set_image(None);
        cell.set_attributions("");
        return Ok(());
    }
    let s = image_source(source).ok_or_else(|| err("source must be an ImageWMS or ImageStatic"))?;
    cell.set_attributions(s.attributions());
    cell.set_image(Some(s));
    Ok(())
}

#[wasm_bindgen(js_class = ImageLayer)]
impl ImageLayer {
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Result<ImageLayer, JsValue> {
        let cell = Rc::new(LayerCell::new(
            LayerKind::Image,
            layer_props(options),
            String::new(),
            0,
        ));
        if let Some(z) = get(options, "zIndex").as_f64() {
            cell.set_z_index(z as i32);
        }
        set_image_source(&cell, &get(options, "source"))?;
        crate::layer_opts::apply_options(&cell, options);
        Ok(ImageLayer {
            id: register_layer(&cell),
            cell,
        })
    }
    #[wasm_bindgen(getter)]
    pub fn kind(&self) -> String {
        "image".into()
    }
    #[wasm_bindgen(getter, js_name = _id)]
    pub fn id(&self) -> u32 {
        self.id
    }
    /// The live source (shares state, not JS identity).
    #[wasm_bindgen(js_name = getSource)]
    pub fn get_source(&self) -> JsValue {
        self.cell.image().map_or(JsValue::NULL, image_source_js)
    }
    #[wasm_bindgen(js_name = setSource)]
    pub fn set_source(&self, source: &JsValue) -> Result<(), JsValue> {
        set_image_source(&self.cell, source)?;
        crate::layer_opts::fire(&self.cell, "source", &JsValue::UNDEFINED);
        Ok(())
    }
    #[wasm_bindgen(js_name = getZIndex)]
    pub fn get_z_index(&self) -> i32 {
        self.cell.z_index()
    }
    #[wasm_bindgen(js_name = setZIndex)]
    pub fn set_z_index(&self, z: i32) {
        crate::layer_opts::set_js(&self.cell, "zIndex", &z.into());
    }
    #[wasm_bindgen(js_name = setVisible)]
    pub fn set_visible(&self, v: bool) {
        crate::layer_opts::set_js(&self.cell, "visible", &v.into());
    }
    #[wasm_bindgen(js_name = getVisible)]
    pub fn get_visible(&self) -> bool {
        self.cell.props().visible
    }
    #[wasm_bindgen(js_name = setOpacity)]
    pub fn set_opacity(&self, o: f64) {
        crate::layer_opts::set_js(&self.cell, "opacity", &o.into());
    }
    #[wasm_bindgen(js_name = getOpacity)]
    pub fn get_opacity(&self) -> f64 {
        self.cell.props().opacity
    }
}

crate::layer_opts::layer_common!(ImageLayer);

impl Drop for ImageLayer {
    fn drop(&mut self) {
        LAYERS.with(|l| l.borrow_mut().remove(&self.id));
    }
}
