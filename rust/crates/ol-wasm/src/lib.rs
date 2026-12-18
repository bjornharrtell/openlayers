//! JS-compatible facade (Phase 0 subset):
//!   new Map({target, layers, view}); new View({center, zoom|resolution, rotation});
//!   new TileLayer({source: new XYZ({url})}); new VectorLayer({url}); fromLonLat([lon, lat]).
//! Construction is async internally (WebGPU adapter request): `new Map(opts)`
//! returns immediately and initialization continues in the background;
//! errors go to the console. See README for the limitation.
//! wasm32 only; an empty crate on native targets.
#![cfg(target_arch = "wasm32")]
use js_sys::{Array, Reflect};
use ol_core::view::View as CoreView;
use ol_web::{LayerSpec, MapHandle};
use std::cell::RefCell;
use std::rc::Rc;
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

#[wasm_bindgen(js_name = TileLayer)]
pub struct TileLayer {
    url: String,
    max_zoom: u32,
}

#[wasm_bindgen(js_class = TileLayer)]
impl TileLayer {
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> TileLayer {
        let src = get(options, "source");
        TileLayer {
            url: get(&src, "url").as_string().unwrap_or_default(),
            max_zoom: get(&src, "maxZoom").as_f64().unwrap_or(19.0) as u32,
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
}

/// Phase 0 simplification: `new VectorLayer({url})` loads GeoJSON from a URL.
#[wasm_bindgen(js_name = VectorLayer)]
pub struct VectorLayer {
    url: String,
}

#[wasm_bindgen(js_class = VectorLayer)]
impl VectorLayer {
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> VectorLayer {
        VectorLayer {
            url: get(options, "url").as_string().unwrap_or_default(),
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
}

#[wasm_bindgen(js_name = View)]
pub struct View {
    center: [f64; 2],
    resolution: f64,
    rotation: f64,
}

#[wasm_bindgen(js_class = View)]
impl View {
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> View {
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
        View {
            center,
            resolution,
            rotation: get(options, "rotation").as_f64().unwrap_or(0.0),
        }
    }
    #[wasm_bindgen(getter)]
    pub fn center(&self) -> Vec<f64> {
        self.center.to_vec()
    }
    #[wasm_bindgen(getter)]
    pub fn resolution(&self) -> f64 {
        self.resolution
    }
    #[wasm_bindgen(getter)]
    pub fn rotation(&self) -> f64 {
        self.rotation
    }
}

#[wasm_bindgen(js_name = Map)]
pub struct Map {
    handle: Rc<RefCell<Option<MapHandle>>>,
}

fn parse(options: &JsValue) -> Result<(web_sys::HtmlElement, Vec<LayerSpec>, CoreView), String> {
    let t = get(options, "target");
    let target: web_sys::HtmlElement = if let Some(id) = t.as_string() {
        web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.get_element_by_id(&id))
            .ok_or("target element not found")?
            .dyn_into()
            .map_err(|_| "target is not an HTMLElement")?
    } else {
        t.dyn_into()
            .map_err(|_| "target must be an element or id")?
    };
    let mut layers = Vec::new();
    for l in Array::from(&get(options, "layers")).iter() {
        let url = get(&l, "url").as_string().unwrap_or_default();
        match get(&l, "kind").as_string().as_deref() {
            Some("xyz") => layers.push(LayerSpec::Xyz {
                url,
                max_zoom: get(&l, "maxZoom").as_f64().unwrap_or(19.0) as u32,
            }),
            Some("geojson") => layers.push(LayerSpec::GeoJson { url }),
            _ => return Err("unsupported layer".into()),
        }
    }
    let v = get(options, "view");
    let (c, r, rot) = (
        Array::from(&get(&v, "center")),
        get(&v, "resolution").as_f64().unwrap_or(156543.03392804097),
        get(&v, "rotation").as_f64().unwrap_or(0.0),
    );
    let mut view = CoreView::new(
        [
            c.get(0).as_f64().unwrap_or(0.0),
            c.get(1).as_f64().unwrap_or(0.0),
        ],
        r,
    );
    view.set_rotation(rot);
    Ok((target, layers, view))
}

#[wasm_bindgen(js_class = Map)]
impl Map {
    /// `new Map({target, layers, view})`: initialization (WebGPU adapter
    /// request) continues asynchronously; errors are logged to the console.
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Result<Map, JsValue> {
        web_sys::console::log_1(&JsValue::from_str("ol: Map constructor"));
        let (target, layers, view) = parse(options).map_err(|e| JsValue::from_str(&e))?;
        let handle = Rc::new(RefCell::new(None));
        let h = handle.clone();
        wasm_bindgen_futures::spawn_local(async move {
            match ol_web::create_map(target, layers, view).await {
                Ok(m) => *h.borrow_mut() = Some(m),
                Err(e) => web_sys::console::error_1(&JsValue::from_str(&e)),
            }
        });
        Ok(Map { handle })
    }

    #[wasm_bindgen(js_name = getCenter)]
    pub fn get_center(&self) -> Option<Vec<f64>> {
        self.handle
            .borrow()
            .as_ref()
            .map(|m| m.view_center().to_vec())
    }

    #[wasm_bindgen(js_name = getResolution)]
    pub fn get_resolution(&self) -> Option<f64> {
        self.handle.borrow().as_ref().map(|m| m.view_resolution())
    }
}
