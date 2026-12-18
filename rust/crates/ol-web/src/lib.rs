//! Web glue: map target, pointer/wheel events, tile fetching, frame loop.
//! wasm32 only; an empty crate on native targets.
#![cfg(target_arch = "wasm32")]
use ol_core::tilegrid::{expand_url, TileCoord, TileGrid};
use ol_core::view::View;
use ol_render::Renderer;
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

pub enum LayerSpec {
    Xyz { url: String, max_zoom: u32 },
    GeoJson { url: String },
}

struct State {
    view: View,
    grid: TileGrid,
    xyz_url: Option<String>,
    renderer: Renderer,
    pending: HashSet<TileCoord>,
    dirty: bool,
    css_w: f64,
    css_h: f64,
    drag: Option<(f64, f64)>,
}

type Shared = Rc<RefCell<State>>;

pub struct MapHandle {
    state: Shared,
    // Keep closures alive for the lifetime of the map.
    _closures: Vec<Closure<dyn FnMut(web_sys::Event)>>,
}

impl MapHandle {
    pub fn view_center(&self) -> [f64; 2] {
        self.state.borrow().view.center()
    }
    pub fn view_resolution(&self) -> f64 {
        self.state.borrow().view.resolution()
    }
    pub fn set_view(&self, center: [f64; 2], resolution: f64, rotation: f64) {
        let mut s = self.state.borrow_mut();
        s.view.set_center(center);
        s.view.set_resolution(resolution);
        s.view.set_rotation(rotation);
        s.dirty = true;
    }
}

fn log(msg: &str) {
    web_sys::console::log_1(&JsValue::from_str(msg));
}

fn win() -> web_sys::Window {
    web_sys::window().expect("window")
}

fn visible_tiles(s: &State) -> Vec<TileCoord> {
    let ext = s.view.calculate_extent(s.css_w, s.css_h);
    let z = s.grid.zoom_for_resolution(s.view.resolution());
    s.grid.tiles_in_extent(&ext, z)
}

fn request_tiles(state: &Shared) {
    let (url, tiles) = {
        let s = state.borrow();
        match &s.xyz_url {
            Some(u) => (u.clone(), visible_tiles(&s)),
            None => return,
        }
    };
    for t in tiles {
        {
            let mut s = state.borrow_mut();
            if s.renderer.has_tile(&t) || !s.pending.insert(t) {
                continue;
            }
        }
        let st = state.clone();
        let u = expand_url(&url, t);
        wasm_bindgen_futures::spawn_local(async move {
            if let Err(e) = load_tile(&st, t, &u).await {
                web_sys::console::warn_1(&format!("tile {u}: {e:?}").into());
            }
            st.borrow_mut().pending.remove(&t);
        });
    }
}

async fn load_tile(st: &Shared, t: TileCoord, url: &str) -> Result<(), JsValue> {
    let resp: web_sys::Response = JsFuture::from(win().fetch_with_str(url))
        .await?
        .dyn_into()?;
    let blob: web_sys::Blob = JsFuture::from(resp.blob()?).await?.dyn_into()?;
    let bmp: web_sys::ImageBitmap = JsFuture::from(win().create_image_bitmap_with_blob(&blob)?)
        .await?
        .dyn_into()?;
    let mut s = st.borrow_mut();
    s.renderer.add_tile(t, bmp);
    s.dirty = true;
    Ok(())
}

async fn load_geojson(st: Shared, url: String) -> Result<(), JsValue> {
    let resp: web_sys::Response = JsFuture::from(win().fetch_with_str(&url))
        .await?
        .dyn_into()?;
    let text = JsFuture::from(resp.text()?)
        .await?
        .as_string()
        .unwrap_or_default();
    let shapes = ol_render::shapes::parse_geojson(&text).map_err(|e| JsValue::from_str(&e))?;
    let mut s = st.borrow_mut();
    s.renderer.set_vector(shapes);
    s.dirty = true;
    Ok(())
}

/// Create a map on `target` (an element; a canvas is appended to it).
pub async fn create_map(
    target: web_sys::HtmlElement,
    layers: Vec<LayerSpec>,
    view: View,
) -> Result<MapHandle, String> {
    let doc = win().document().ok_or("no document")?;
    let canvas: web_sys::HtmlCanvasElement = doc
        .create_element("canvas")
        .map_err(|_| "canvas")?
        .unchecked_into();
    let dpr = win().device_pixel_ratio();
    let (cw, ch) = (
        (target.client_width().max(1)) as f64,
        (target.client_height().max(1)) as f64,
    );
    canvas.set_width((cw * dpr) as u32);
    canvas.set_height((ch * dpr) as u32);
    let style = canvas.style();
    let _ = style.set_property("width", "100%");
    let _ = style.set_property("height", "100%");
    let _ = style.set_property("touch-action", "none");
    target.append_child(&canvas).map_err(|_| "append")?;

    log("ol: canvas created, requesting WebGPU adapter/device");
    let renderer = Renderer::new(canvas.clone()).await?;
    log("ol: WebGPU renderer ready");
    let mut xyz_url = None;
    let mut grid = TileGrid::xyz(19);
    let mut geojson = Vec::new();
    for l in layers {
        match l {
            LayerSpec::Xyz { url, max_zoom } => {
                grid = TileGrid::xyz(max_zoom);
                xyz_url = Some(url);
            }
            LayerSpec::GeoJson { url } => geojson.push(url),
        }
    }
    let state = Rc::new(RefCell::new(State {
        view,
        grid,
        xyz_url,
        renderer,
        pending: HashSet::new(),
        dirty: true,
        css_w: cw,
        css_h: ch,
        drag: None,
    }));
    for url in geojson {
        let st = state.clone();
        wasm_bindgen_futures::spawn_local(async move {
            if let Err(e) = load_geojson(st, url).await {
                web_sys::console::warn_1(&e);
            }
        });
    }

    let mut closures: Vec<Closure<dyn FnMut(web_sys::Event)>> = Vec::new();
    let mut listen = |name: &str, f: Box<dyn FnMut(web_sys::Event)>| {
        let c = Closure::wrap(f);
        let _ = canvas.add_event_listener_with_callback(name, c.as_ref().unchecked_ref());
        closures.push(c);
    };
    let st = state.clone();
    let cv = canvas.clone();
    listen(
        "pointerdown",
        Box::new(move |e| {
            let p: web_sys::PointerEvent = e.unchecked_into();
            let _ = cv.set_pointer_capture(p.pointer_id());
            st.borrow_mut().drag = Some((p.offset_x() as f64, p.offset_y() as f64));
        }),
    );
    let st = state.clone();
    listen(
        "pointermove",
        Box::new(move |e| {
            let p: web_sys::PointerEvent = e.unchecked_into();
            let mut s = st.borrow_mut();
            if let Some((lx, ly)) = s.drag {
                let (x, y) = (p.offset_x() as f64, p.offset_y() as f64);
                s.view.pan_pixels(x - lx, y - ly);
                s.drag = Some((x, y));
                s.dirty = true;
            }
        }),
    );
    let st = state.clone();
    listen("pointerup", Box::new(move |_| st.borrow_mut().drag = None));
    let st = state.clone();
    listen(
        "wheel",
        Box::new(move |e| {
            e.prevent_default();
            let w: web_sys::WheelEvent = e.unchecked_into();
            let factor = (-w.delta_y() * 0.0015).exp();
            let mut s = st.borrow_mut();
            let (cw, ch) = (s.css_w, s.css_h);
            s.view
                .zoom_at(factor, w.offset_x() as f64, w.offset_y() as f64, cw, ch);
            s.dirty = true;
        }),
    );

    // Frame loop; also tracks element size.
    let st = state.clone();
    let target2 = target.clone();
    type RafSlot = Rc<RefCell<Option<Closure<dyn FnMut()>>>>;
    let raf: RafSlot = Rc::new(RefCell::new(None));
    let raf2 = raf.clone();
    *raf.borrow_mut() = Some(Closure::wrap(Box::new(move || {
        {
            let mut s = st.borrow_mut();
            let (w, h) = (
                target2.client_width().max(1) as f64,
                target2.client_height().max(1) as f64,
            );
            if (w - s.css_w).abs() > 0.5 || (h - s.css_h).abs() > 0.5 {
                s.css_w = w;
                s.css_h = h;
                let d = win().device_pixel_ratio();
                s.renderer.resize((w * d) as u32, (h * d) as u32);
                s.dirty = true;
            }
        }
        request_tiles(&st);
        {
            let mut s = st.borrow_mut();
            if s.dirty {
                s.dirty = false;
                let ids = visible_tiles(&s);
                let (view, grid) = (s.view.clone(), s.grid.clone());
                s.renderer.render(&view, &grid, &ids);
            }
        }
        let _ =
            win().request_animation_frame(raf2.borrow().as_ref().unwrap().as_ref().unchecked_ref());
    }) as Box<dyn FnMut()>));
    let _ = win().request_animation_frame(raf.borrow().as_ref().unwrap().as_ref().unchecked_ref());
    // The frame loop owns itself through the Rc cycle for the page lifetime
    // (Phase 0 has no Map.dispose()).
    std::mem::forget(raf);

    // Phase 0 has no Map.dispose(): leak the listeners so they survive the JS
    // Map wrapper being garbage-collected.
    for c in closures.drain(..) {
        c.forget();
    }
    log("ol: map started");
    Ok(MapHandle {
        state,
        _closures: closures,
    })
}
