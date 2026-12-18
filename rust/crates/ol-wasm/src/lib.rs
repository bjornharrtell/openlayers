//! JS-compatible facade. See PORT_STATUS.md for the surface and gaps.
//!   new Map({target, layers, view}); new View({center, zoom|resolution, rotation});
//!   new TileLayer({source: new XYZ({url})}); new VectorLayer({url}); fromLonLat([lon, lat]).
//! Construction is async internally (WebGPU adapter request): `new Map(opts)`
//! returns immediately and initialization continues in the background;
//! errors go to the console. See README for the limitation.
//! wasm32 only; an empty crate on native targets.
#![cfg(target_arch = "wasm32")]
use js_sys::{Array, Function, Object, Reflect};
use ol_core::view::{AnimateOptions, View as CoreView};
use ol_web::logic::{LayerCell, LayerProps, MapEventType, ViewCell};
use ol_web::{EventSink, LayerSpec, MapEvent, MapHandle};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

#[wasm_bindgen(start)]
fn start() {
    console_error_panic_hook::set_once();
}

fn get(o: &JsValue, k: &str) -> JsValue {
    Reflect::get(o, &JsValue::from_str(k)).unwrap_or(JsValue::UNDEFINED)
}

#[wasm_bindgen(js_name = fromLonLat)]
pub fn from_lon_lat(c: Vec<f64>) -> Vec<f64> {
    if c.len() < 2 {
        return c;
    }
    ol_proj::lonlat_to_3857([c[0], c[1]]).to_vec()
}

#[wasm_bindgen(js_name = XYZ)]
pub struct Xyz {
    url: String,
    max_zoom: u32,
}

#[wasm_bindgen(js_class = XYZ)]
impl Xyz {
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Xyz {
        Xyz {
            url: get(options, "url").as_string().unwrap_or_default(),
            max_zoom: get(options, "maxZoom").as_f64().unwrap_or(19.0) as u32,
        }
    }
    #[wasm_bindgen(getter)]
    pub fn url(&self) -> String {
        self.url.clone()
    }
    #[wasm_bindgen(getter, js_name = maxZoom)]
    pub fn max_zoom(&self) -> u32 {
        self.max_zoom
    }
}

thread_local! {
    static NEXT_ID: Cell<u32> = const { Cell::new(1) };
    static VIEWS: RefCell<HashMap<u32, Weak<ViewCell>>> = RefCell::new(HashMap::new());
    static LAYERS: RefCell<HashMap<u32, Weak<LayerCell>>> = RefCell::new(HashMap::new());
}

fn next_id() -> u32 {
    NEXT_ID.with(|n| {
        let id = n.get();
        n.set(id + 1);
        id
    })
}

fn register_layer(cell: &Rc<LayerCell>) -> u32 {
    let id = next_id();
    LAYERS.with(|l| l.borrow_mut().insert(id, Rc::downgrade(cell)));
    id
}

fn layer_cell_of(o: &JsValue) -> Rc<LayerCell> {
    get(o, "_id")
        .as_f64()
        .and_then(|id| LAYERS.with(|l| l.borrow().get(&(id as u32)).and_then(Weak::upgrade)))
        .unwrap_or_else(|| Rc::new(LayerCell::new(LayerProps::default())))
}

fn layer_props(options: &JsValue) -> LayerProps {
    LayerProps {
        visible: get(options, "visible").as_bool().unwrap_or(true),
        opacity: get(options, "opacity").as_f64().unwrap_or(1.0),
    }
}

/// Layers share visibility/opacity state with the map that renders them.
/// Opacity is applied to the vector layer's fill/stroke alpha. The tile
/// layer stores it, but ol-render cannot yet apply a per-layer opacity to
/// tiles, so it has no visual effect there (visibility does work).
#[wasm_bindgen(js_name = TileLayer)]
pub struct TileLayer {
    url: String,
    max_zoom: u32,
    cell: Rc<LayerCell>,
    id: u32,
}

#[wasm_bindgen(js_class = TileLayer)]
impl TileLayer {
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> TileLayer {
        let src = get(options, "source");
        let cell = Rc::new(LayerCell::new(layer_props(options)));
        TileLayer {
            url: get(&src, "url").as_string().unwrap_or_default(),
            max_zoom: get(&src, "maxZoom").as_f64().unwrap_or(19.0) as u32,
            id: register_layer(&cell),
            cell,
        }
    }
    #[wasm_bindgen(getter)]
    pub fn kind(&self) -> String {
        "xyz".into()
    }
    #[wasm_bindgen(getter)]
    pub fn url(&self) -> String {
        self.url.clone()
    }
    #[wasm_bindgen(getter, js_name = maxZoom)]
    pub fn max_zoom(&self) -> u32 {
        self.max_zoom
    }
    #[wasm_bindgen(getter, js_name = _id)]
    pub fn id(&self) -> u32 {
        self.id
    }
    #[wasm_bindgen(js_name = setVisible)]
    pub fn set_visible(&self, v: bool) {
        self.cell.set_visible(v);
    }
    #[wasm_bindgen(js_name = getVisible)]
    pub fn get_visible(&self) -> bool {
        self.cell.props().visible
    }
    #[wasm_bindgen(js_name = setOpacity)]
    pub fn set_opacity(&self, o: f64) {
        self.cell.set_opacity(o);
    }
    #[wasm_bindgen(js_name = getOpacity)]
    pub fn get_opacity(&self) -> f64 {
        self.cell.props().opacity
    }
}

impl Drop for TileLayer {
    fn drop(&mut self) {
        LAYERS.with(|l| l.borrow_mut().remove(&self.id));
    }
}

/// Phase 0 simplification: `new VectorLayer({url})` loads GeoJSON from a URL.
#[wasm_bindgen(js_name = VectorLayer)]
pub struct VectorLayer {
    url: String,
    cell: Rc<LayerCell>,
    id: u32,
}

#[wasm_bindgen(js_class = VectorLayer)]
impl VectorLayer {
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> VectorLayer {
        let cell = Rc::new(LayerCell::new(layer_props(options)));
        VectorLayer {
            url: get(options, "url").as_string().unwrap_or_default(),
            id: register_layer(&cell),
            cell,
        }
    }
    #[wasm_bindgen(getter)]
    pub fn kind(&self) -> String {
        "geojson".into()
    }
    #[wasm_bindgen(getter)]
    pub fn url(&self) -> String {
        self.url.clone()
    }
    #[wasm_bindgen(getter, js_name = _id)]
    pub fn id(&self) -> u32 {
        self.id
    }
    #[wasm_bindgen(js_name = setVisible)]
    pub fn set_visible(&self, v: bool) {
        self.cell.set_visible(v);
    }
    #[wasm_bindgen(js_name = getVisible)]
    pub fn get_visible(&self) -> bool {
        self.cell.props().visible
    }
    #[wasm_bindgen(js_name = setOpacity)]
    pub fn set_opacity(&self, o: f64) {
        self.cell.set_opacity(o);
    }
    #[wasm_bindgen(js_name = getOpacity)]
    pub fn get_opacity(&self) -> f64 {
        self.cell.props().opacity
    }
}

impl Drop for VectorLayer {
    fn drop(&mut self) {
        LAYERS.with(|l| l.borrow_mut().remove(&self.id));
    }
}

/// A view that is live-linked to any map using it: both JS objects share
/// one `ViewCell`, and the map redraws when its revision changes.
#[wasm_bindgen(js_name = View)]
pub struct View {
    cell: Rc<ViewCell>,
    id: u32,
}

fn wrap_view(cell: Rc<ViewCell>) -> View {
    let id = next_id();
    VIEWS.with(|v| v.borrow_mut().insert(id, Rc::downgrade(&cell)));
    View { cell, id }
}

impl Drop for View {
    fn drop(&mut self) {
        VIEWS.with(|v| v.borrow_mut().remove(&self.id));
    }
}

fn view_from_options(options: &JsValue) -> CoreView {
    let max = CoreView::default().max_resolution;
    let c = Array::from(&get(options, "center"));
    let center = [
        c.get(0).as_f64().unwrap_or(0.0),
        c.get(1).as_f64().unwrap_or(0.0),
    ];
    let resolution = match (
        get(options, "resolution").as_f64(),
        get(options, "zoom").as_f64(),
    ) {
        (Some(r), _) => r,
        (None, Some(z)) => max / 2f64.powf(z),
        _ => max,
    };
    let mut v = CoreView::new(center, resolution);
    v.set_rotation(get(options, "rotation").as_f64().unwrap_or(0.0));
    v
}

fn coord_arg(c: &JsValue) -> Option<[f64; 2]> {
    let a = Array::from(c);
    Some([a.get(0).as_f64()?, a.get(1).as_f64()?])
}

fn easing_by_name(n: &str) -> fn(f64) -> f64 {
    match n {
        "linear" => ol_core::easing::linear,
        "easeIn" => ol_core::easing::ease_in,
        "easeOut" => ol_core::easing::ease_out,
        "upAndDown" => ol_core::easing::up_and_down,
        _ => ol_core::easing::in_and_out,
    }
}

#[wasm_bindgen(js_class = View)]
impl View {
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> View {
        wrap_view(Rc::new(ViewCell::new(view_from_options(options))))
    }
    #[wasm_bindgen(getter, js_name = _id)]
    pub fn id(&self) -> u32 {
        self.id
    }
    #[wasm_bindgen(getter)]
    pub fn center(&self) -> Vec<f64> {
        self.get_center()
    }
    #[wasm_bindgen(getter)]
    pub fn resolution(&self) -> f64 {
        self.get_resolution()
    }
    #[wasm_bindgen(getter)]
    pub fn rotation(&self) -> f64 {
        self.get_rotation()
    }
    #[wasm_bindgen(js_name = getCenter)]
    pub fn get_center(&self) -> Vec<f64> {
        self.cell.read(|v| v.center().to_vec())
    }
    #[wasm_bindgen(js_name = setCenter)]
    pub fn set_center(&self, c: &JsValue) {
        if let Some(c) = coord_arg(c) {
            self.cell.update(|v| {
                v.cancel_animations();
                v.set_center(c)
            });
        }
    }
    #[wasm_bindgen(js_name = getResolution)]
    pub fn get_resolution(&self) -> f64 {
        self.cell.read(|v| v.resolution())
    }
    #[wasm_bindgen(js_name = setResolution)]
    pub fn set_resolution(&self, r: f64) {
        self.cell.update(|v| {
            v.cancel_animations();
            v.set_resolution(r)
        });
    }
    #[wasm_bindgen(js_name = getZoom)]
    pub fn get_zoom(&self) -> f64 {
        self.cell.read(|v| v.zoom())
    }
    #[wasm_bindgen(js_name = setZoom)]
    pub fn set_zoom(&self, z: f64) {
        self.cell.update(|v| {
            v.cancel_animations();
            v.set_zoom(z)
        });
    }
    #[wasm_bindgen(js_name = getRotation)]
    pub fn get_rotation(&self) -> f64 {
        self.cell.read(|v| v.rotation())
    }
    #[wasm_bindgen(js_name = setRotation)]
    pub fn set_rotation(&self, r: f64) {
        self.cell.update(|v| {
            v.cancel_animations();
            v.set_rotation(r)
        });
    }
    #[wasm_bindgen(js_name = getAnimating)]
    pub fn get_animating(&self) -> bool {
        self.cell.read(|v| v.is_animating())
    }
    #[wasm_bindgen(js_name = cancelAnimations)]
    pub fn cancel_animations(&self) {
        self.cell.update(|v| v.cancel_animations());
    }

    /// `animate({center, zoom, resolution, rotation, duration, easing})`.
    /// `easing` is a name ("linear", "easeIn", "easeOut", "inAndOut",
    /// "upAndDown"), not a function. Steps advance only while the view is
    /// attached to a running map; the end state matches OpenLayers.
    pub fn animate(&self, options: &JsValue) {
        let opts = AnimateOptions {
            center: coord_arg(&get(options, "center")),
            resolution: get(options, "resolution").as_f64(),
            zoom: get(options, "zoom").as_f64(),
            rotation: get(options, "rotation").as_f64(),
            anchor: coord_arg(&get(options, "anchor")),
            duration: get(options, "duration").as_f64().unwrap_or(1000.0),
            easing: easing_by_name(&get(options, "easing").as_string().unwrap_or_default()),
        };
        self.cell.update(|v| v.animate(opts));
    }
}

type Listeners = Rc<RefCell<Vec<(MapEventType, Function)>>>;

#[wasm_bindgen(js_name = Map)]
pub struct Map {
    handle: Rc<RefCell<Option<MapHandle>>>,
    view: Rc<ViewCell>,
    /// The target as given by JS (id string or element), for `getTarget`.
    target: Rc<RefCell<JsValue>>,
    target_el: Rc<RefCell<Option<web_sys::HtmlElement>>>,
    listeners: Listeners,
    disposed: Rc<Cell<bool>>,
}

fn resolve_target(t: &JsValue) -> Result<Option<web_sys::HtmlElement>, String> {
    if t.is_undefined() || t.is_null() {
        return Ok(None);
    }
    if let Some(id) = t.as_string() {
        return web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.get_element_by_id(&id))
            .ok_or_else(|| "target element not found".to_string())?
            .dyn_into()
            .map(Some)
            .map_err(|_| "target is not an HTMLElement".to_string());
    }
    t.clone()
        .dyn_into()
        .map(Some)
        .map_err(|_| "target must be an element or id".to_string())
}

type Parsed = (Option<web_sys::HtmlElement>, Vec<LayerSpec>, Rc<ViewCell>);

fn parse(options: &JsValue) -> Result<Parsed, String> {
    let target = resolve_target(&get(options, "target"))?;
    let mut layers = Vec::new();
    for l in Array::from(&get(options, "layers")).iter() {
        let url = get(&l, "url").as_string().unwrap_or_default();
        let cell = layer_cell_of(&l);
        match get(&l, "kind").as_string().as_deref() {
            Some("xyz") => layers.push(LayerSpec::Xyz {
                url,
                max_zoom: get(&l, "maxZoom").as_f64().unwrap_or(19.0) as u32,
                cell,
            }),
            Some("geojson") => layers.push(LayerSpec::GeoJson { url, cell }),
            _ => return Err("unsupported layer".into()),
        }
    }
    let v = get(options, "view");
    let cell = get(&v, "_id")
        .as_f64()
        .and_then(|id| VIEWS.with(|m| m.borrow().get(&(id as u32)).and_then(Weak::upgrade)))
        .unwrap_or_else(|| Rc::new(ViewCell::new(view_from_options(&v))));
    Ok((target, layers, cell))
}

fn make_sink(listeners: Listeners) -> EventSink {
    Rc::new(move |e: MapEvent| {
        let fs: Vec<Function> = listeners
            .borrow()
            .iter()
            .filter(|(t, _)| *t == e.typ)
            .map(|(_, f)| f.clone())
            .collect();
        if fs.is_empty() {
            return;
        }
        let ev = Object::new();
        let set = |k: &str, v: &JsValue| {
            let _ = Reflect::set(&ev, &JsValue::from_str(k), v);
        };
        set("type", &JsValue::from_str(e.typ.name()));
        if let Some(c) = e.coordinate {
            set("coordinate", &Array::of2(&c[0].into(), &c[1].into()));
        }
        if let Some(p) = e.pixel {
            set("pixel", &Array::of2(&p[0].into(), &p[1].into()));
        }
        for f in fs {
            if let Err(err) = f.call1(&JsValue::NULL, &ev) {
                web_sys::console::error_1(&err);
            }
        }
    })
}

#[wasm_bindgen(js_class = Map)]
impl Map {
    /// `new Map({target, layers, view})`: initialization (WebGPU adapter
    /// request) continues asynchronously; errors are logged to the console.
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Result<Map, JsValue> {
        let (target_el, layers, view) = parse(options).map_err(|e| JsValue::from_str(&e))?;
        let target_el = Rc::new(RefCell::new(target_el));
        let listeners: Listeners = Rc::new(RefCell::new(Vec::new()));
        let handle = Rc::new(RefCell::new(None));
        let disposed = Rc::new(Cell::new(false));
        let (h, d, te, v, sink) = (
            handle.clone(),
            disposed.clone(),
            target_el.clone(),
            view.clone(),
            make_sink(listeners.clone()),
        );
        let initial = te.borrow().clone();
        wasm_bindgen_futures::spawn_local(async move {
            match ol_web::create_map(initial, layers, v, sink).await {
                Ok(m) if d.get() => m.dispose(),
                Ok(m) => {
                    // The target may have changed while initializing.
                    m.set_target(te.borrow().clone());
                    *h.borrow_mut() = Some(m);
                }
                Err(e) => web_sys::console::error_1(&JsValue::from_str(&e)),
            }
        });
        Ok(Map {
            handle,
            view,
            target: Rc::new(RefCell::new(get(options, "target"))),
            target_el,
            listeners,
            disposed,
        })
    }

    /// The live view; shares state with this map.
    #[wasm_bindgen(js_name = getView)]
    pub fn get_view(&self) -> View {
        wrap_view(self.view.clone())
    }

    #[wasm_bindgen(js_name = getTarget)]
    pub fn get_target(&self) -> JsValue {
        self.target.borrow().clone()
    }

    /// Accepts an element, an element id, or null/undefined to detach.
    #[wasm_bindgen(js_name = setTarget)]
    pub fn set_target(&self, t: &JsValue) -> Result<(), JsValue> {
        let el = resolve_target(t).map_err(|e| JsValue::from_str(&e))?;
        *self.target.borrow_mut() = t.clone();
        *self.target_el.borrow_mut() = el.clone();
        if let Some(h) = self.handle.borrow().as_ref() {
            h.set_target(el);
        }
        Ok(())
    }

    /// `[width, height]` in css pixels, or undefined before the map is ready.
    #[wasm_bindgen(js_name = getSize)]
    pub fn get_size(&self) -> Option<Vec<f64>> {
        self.handle.borrow().as_ref().map(|h| h.size().to_vec())
    }

    #[wasm_bindgen(js_name = updateSize)]
    pub fn update_size(&self) {
        if let Some(h) = self.handle.borrow().as_ref() {
            h.update_size();
        }
    }

    #[wasm_bindgen(js_name = getCenter)]
    pub fn get_center(&self) -> Vec<f64> {
        self.view.read(|v| v.center().to_vec())
    }

    #[wasm_bindgen(js_name = getResolution)]
    pub fn get_resolution(&self) -> f64 {
        self.view.read(|v| v.resolution())
    }

    /// Events: moveend, movestart, click, pointermove, postrender. The
    /// listener receives `{type, coordinate, pixel}` (coordinate/pixel only
    /// for click and pointermove).
    pub fn on(&self, typ: &str, f: &Function) -> Result<(), JsValue> {
        let t = MapEventType::from_name(typ)
            .ok_or_else(|| JsValue::from_str(&format!("unsupported event type: {typ}")))?;
        self.listeners.borrow_mut().push((t, f.clone()));
        Ok(())
    }

    /// Removes the first registration of `f` for `typ`.
    pub fn un(&self, typ: &str, f: &Function) -> Result<(), JsValue> {
        let t = MapEventType::from_name(typ)
            .ok_or_else(|| JsValue::from_str(&format!("unsupported event type: {typ}")))?;
        let mut l = self.listeners.borrow_mut();
        if let Some(i) = l.iter().position(|(lt, lf)| {
            *lt == t && AsRef::<JsValue>::as_ref(lf) == AsRef::<JsValue>::as_ref(f)
        }) {
            l.remove(i);
        }
        Ok(())
    }

    /// Stops the frame loop, removes DOM and map listeners and the canvas.
    /// Idempotent. The Rust closures are freed in a microtask so disposing
    /// from inside an event callback is safe.
    pub fn dispose(&self) {
        self.disposed.set(true);
        self.listeners.borrow_mut().clear();
        let h = self.handle.borrow_mut().take();
        if let Some(h) = h {
            h.dispose();
            wasm_bindgen_futures::spawn_local(async move { drop(h) });
        }
    }
}
