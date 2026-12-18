//! Web glue: map target, pointer/wheel events, tile fetching, frame loop.
use crate::logic::{
    is_click, scale_alpha, LayerCell, LayerKind, LayerSet, MapEventType, MoveChange, MoveTracker,
    ViewCell,
};
use ol_core::tilegrid::{expand_url, TileCoord, TileGrid};
use ol_render::shapes::Shapes;
use ol_render::{Renderer, Style};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::{Rc, Weak};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

/// Event passed to the sink. `pixel` is in css pixels relative to the map
/// element; `coordinate` is in view (map) coordinates.
#[derive(Clone, Debug)]
pub struct MapEvent {
    pub typ: MapEventType,
    pub pixel: Option<[f64; 2]>,
    pub coordinate: Option<[f64; 2]>,
}

/// Receives map events. Called with no internal borrows held, so the
/// receiver may call back into the map and view.
pub type EventSink = Rc<dyn Fn(MapEvent)>;

/// The tile source being drawn. ol-render keeps its tile cache keyed by tile
/// coordinate only (no source id, no clear), so the source is latched once
/// the first tile has loaded; see PORT_STATUS.md.
struct TileSrc {
    cell: Rc<LayerCell>,
    url: String,
}

/// A vector layer with its loaded GeoJSON shapes.
struct VecEntry {
    cell: Rc<LayerCell>,
    /// Url the shapes belong to (or are being loaded from).
    url: String,
    shapes: Option<Shapes>,
}

struct State {
    view: Rc<ViewCell>,
    layers: Rc<LayerSet>,
    grid: TileGrid,
    tile: Option<TileSrc>,
    tiles_loaded: bool,
    vectors: Vec<VecEntry>,
    seen_layers_sig: Option<u64>,
    renderer: Renderer,
    pending: HashSet<TileCoord>,
    dirty: bool,
    css_w: f64,
    css_h: f64,
    drag: Option<(f64, f64)>,
    down: Option<(f64, f64)>,
    seen_view_rev: u64,
    tracker: MoveTracker,
}

type Shared = Rc<RefCell<State>>;
type DomClosure = Closure<dyn FnMut(web_sys::Event)>;
type RafClosure = Closure<dyn FnMut(f64)>;
type RafSlot = Rc<RefCell<Option<RafClosure>>>;

/// Owns everything the map keeps alive on the JS side. `dispose` stops the
/// frame loop and detaches the DOM listeners; the closures themselves are
/// freed when the handle is dropped (never while one may be executing).
pub struct MapHandle {
    state: Shared,
    canvas: web_sys::HtmlCanvasElement,
    target: Rc<RefCell<Option<web_sys::HtmlElement>>>,
    listeners: Vec<(&'static str, DomClosure)>,
    raf: RafSlot,
    raf_id: Rc<Cell<i32>>,
    cancelled: Rc<Cell<bool>>,
}

impl MapHandle {
    /// Css size of the map element as last measured.
    pub fn size(&self) -> [f64; 2] {
        let s = self.state.borrow();
        [s.css_w, s.css_h]
    }

    /// Re-measure the target element now and resize the canvas if needed.
    pub fn update_size(&self) {
        measure(&self.state, &self.target.borrow());
    }

    /// Move the canvas to another element, or detach it with `None`.
    pub fn set_target(&self, t: Option<web_sys::HtmlElement>) {
        match &t {
            Some(el) => {
                let _ = el.append_child(&self.canvas);
            }
            None => self.canvas.remove(),
        }
        *self.target.borrow_mut() = t;
        self.update_size();
    }

    pub fn is_disposed(&self) -> bool {
        self.cancelled.get()
    }

    /// Stop the frame loop, remove the DOM listeners and the canvas.
    /// Idempotent.
    pub fn dispose(&self) {
        if self.cancelled.replace(true) {
            return;
        }
        let _ = win().cancel_animation_frame(self.raf_id.get());
        for (name, c) in &self.listeners {
            let _ = self
                .canvas
                .remove_event_listener_with_callback(name, c.as_ref().unchecked_ref());
        }
        self.canvas.remove();
        let mut s = self.state.borrow_mut();
        s.drag = None;
        s.down = None;
    }
}

impl Drop for MapHandle {
    fn drop(&mut self) {
        self.dispose();
        // Break the frame closure now that the loop is stopped.
        self.raf.borrow_mut().take();
    }
}

fn log(msg: &str) {
    web_sys::console::log_1(&JsValue::from_str(msg));
}

fn win() -> web_sys::Window {
    web_sys::window().expect("window")
}

fn visible_tiles(s: &State) -> Vec<TileCoord> {
    let ext = s.view.read(|v| v.calculate_extent(s.css_w, s.css_h));
    let z = s.grid.zoom_for_resolution(s.view.read(|v| v.resolution()));
    s.grid.tiles_in_extent(&ext, z)
}

fn measure(state: &Shared, target: &Option<web_sys::HtmlElement>) {
    let Some(t) = target else { return };
    let mut s = state.borrow_mut();
    let (w, h) = (
        t.client_width().max(1) as f64,
        t.client_height().max(1) as f64,
    );
    if (w - s.css_w).abs() > 0.5 || (h - s.css_h).abs() > 0.5 {
        s.css_w = w;
        s.css_h = h;
        s.view.set_size([w, h]);
        let d = win().device_pixel_ratio();
        s.renderer.resize((w * d) as u32, (h * d) as u32);
        s.dirty = true;
    }
}

/// Tile layer currently drawn: the latched source, if it is still in the
/// map and visible.
fn drawn_tile(s: &State) -> Option<&TileSrc> {
    s.tile
        .as_ref()
        .filter(|t| t.cell.props().visible && s.layers.position(&t.cell).is_some())
}

fn request_tiles(state: &Shared) {
    let (url, tiles) = {
        let s = state.borrow();
        match drawn_tile(&s) {
            Some(t) => (t.url.clone(), visible_tiles(&s)),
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
        let src = url.clone();
        wasm_bindgen_futures::spawn_local(async move {
            if let Err(e) = load_tile(&st, t, &u, &src).await {
                web_sys::console::warn_1(&format!("tile {u}: {e:?}").into());
            }
            st.borrow_mut().pending.remove(&t);
        });
    }
}

async fn load_tile(st: &Shared, t: TileCoord, url: &str, src: &str) -> Result<(), JsValue> {
    let resp: web_sys::Response = JsFuture::from(win().fetch_with_str(url))
        .await?
        .dyn_into()?;
    let blob: web_sys::Blob = JsFuture::from(resp.blob()?).await?.dyn_into()?;
    let bmp: web_sys::ImageBitmap = JsFuture::from(win().create_image_bitmap_with_blob(&blob)?)
        .await?
        .dyn_into()?;
    let mut s = st.borrow_mut();
    // Drop tiles of a source that is no longer the latched one.
    if s.tile.as_ref().is_none_or(|l| l.url != src) {
        return Ok(());
    }
    s.tiles_loaded = true;
    s.renderer.add_tile(t, bmp);
    s.dirty = true;
    Ok(())
}

/// Merge the shapes of the visible vector layers (z order) and push them to
/// the renderer, which has a single shape set and style: the style opacity
/// is that of the topmost visible vector layer.
fn apply_vector(s: &mut State) {
    let ordered = s.layers.ordered();
    let mut shapes = Shapes::default();
    let mut opacity = None;
    for c in ordered {
        if *c.kind() != LayerKind::GeoJson || !c.props().visible {
            continue;
        }
        let Some(e) = s.vectors.iter().find(|e| Rc::ptr_eq(&e.cell, &c)) else {
            continue;
        };
        if let Some(sh) = &e.shapes {
            shapes.polygons.extend(sh.polygons.iter().cloned());
            shapes.lines.extend(sh.lines.iter().cloned());
            shapes.points.extend(sh.points.iter().cloned());
        }
        opacity = Some(c.props().opacity);
    }
    let d = Style::default();
    let o = opacity.unwrap_or(1.0);
    s.renderer.set_style(Style {
        fill: scale_alpha(d.fill, o),
        stroke: scale_alpha(d.stroke, o),
        ..d
    });
    s.renderer.set_vector(shapes);
    s.dirty = true;
}

/// Reconcile renderer state with the layer list when it (or a layer)
/// changed: pick the tile source, start GeoJSON loads for new/changed urls.
fn sync_layers(state: &Shared) {
    let loads = {
        let mut s = state.borrow_mut();
        let sig = s.layers.signature();
        if s.seen_layers_sig == Some(sig) {
            return;
        }
        s.seen_layers_sig = Some(sig);
        if !s.tiles_loaded {
            match s.layers.active_tile_layer() {
                Some(c) => {
                    s.grid = TileGrid::xyz(c.max_zoom());
                    s.tile = Some(TileSrc {
                        url: c.url(),
                        cell: c,
                    });
                }
                None => s.tile = None,
            }
        }
        let cells: Vec<Rc<LayerCell>> = s
            .layers
            .ordered()
            .into_iter()
            .filter(|c| *c.kind() == LayerKind::GeoJson)
            .collect();
        let layers = s.layers.clone();
        s.vectors.retain(|e| layers.position(&e.cell).is_some());
        let mut loads = Vec::new();
        for c in cells {
            let url = c.url();
            match s.vectors.iter_mut().find(|e| Rc::ptr_eq(&e.cell, &c)) {
                Some(e) if e.url == url => {}
                Some(e) => {
                    e.url = url.clone();
                    e.shapes = None;
                    loads.push((c, url));
                }
                None => {
                    s.vectors.push(VecEntry {
                        cell: c.clone(),
                        url: url.clone(),
                        shapes: None,
                    });
                    loads.push((c, url));
                }
            }
        }
        apply_vector(&mut s);
        s.dirty = true;
        loads
    };
    for (cell, url) in loads {
        if url.is_empty() {
            continue;
        }
        let st = state.clone();
        wasm_bindgen_futures::spawn_local(async move {
            if let Err(e) = load_geojson(st, cell, url).await {
                web_sys::console::warn_1(&e);
            }
        });
    }
}

async fn load_geojson(st: Shared, cell: Rc<LayerCell>, url: String) -> Result<(), JsValue> {
    let resp: web_sys::Response = JsFuture::from(win().fetch_with_str(&url))
        .await?
        .dyn_into()?;
    let text = JsFuture::from(resp.text()?)
        .await?
        .as_string()
        .unwrap_or_default();
    let shapes = ol_render::shapes::parse_geojson(&text).map_err(|e| JsValue::from_str(&e))?;
    let mut s = st.borrow_mut();
    // A newer setUrl or removeLayer may have superseded this load.
    if let Some(e) = s
        .vectors
        .iter_mut()
        .find(|e| Rc::ptr_eq(&e.cell, &cell) && e.url == url)
    {
        e.shapes = Some(shapes);
        apply_vector(&mut s);
    }
    Ok(())
}

/// Build and send a pointer-derived event (no state borrow is held while the
/// sink runs).
fn emit_pointer(st: &Shared, sink: &EventSink, typ: MapEventType, x: f64, y: f64) {
    let coordinate = {
        let s = st.borrow();
        s.view
            .read(|v| v.pixel_to_coordinate(x, y, s.css_w, s.css_h))
    };
    sink(MapEvent {
        typ,
        pixel: Some([x, y]),
        coordinate: Some(coordinate),
    });
}

/// Create a map on `target` (an element; a canvas is appended to it).
pub async fn create_map(
    target: Option<web_sys::HtmlElement>,
    layers: Rc<LayerSet>,
    view: Rc<ViewCell>,
    sink: EventSink,
) -> Result<MapHandle, String> {
    let doc = win().document().ok_or("no document")?;
    let canvas: web_sys::HtmlCanvasElement = doc
        .create_element("canvas")
        .map_err(|_| "canvas")?
        .unchecked_into();
    let dpr = win().device_pixel_ratio();
    let (cw, ch) = match &target {
        Some(t) => (
            t.client_width().max(1) as f64,
            t.client_height().max(1) as f64,
        ),
        None => (300.0, 150.0),
    };
    canvas.set_width((cw * dpr) as u32);
    canvas.set_height((ch * dpr) as u32);
    let style = canvas.style();
    let _ = style.set_property("width", "100%");
    let _ = style.set_property("height", "100%");
    let _ = style.set_property("touch-action", "none");
    if let Some(t) = &target {
        t.append_child(&canvas).map_err(|_| "append")?;
    }

    log("ol: canvas created, requesting WebGPU adapter/device");
    let renderer = Renderer::new(canvas.clone()).await?;
    log("ol: WebGPU renderer ready");
    view.set_size([cw, ch]);
    let state = Rc::new(RefCell::new(State {
        seen_view_rev: view.rev(),
        view,
        layers,
        grid: TileGrid::xyz(19),
        tile: None,
        tiles_loaded: false,
        vectors: Vec::new(),
        seen_layers_sig: None,
        renderer,
        pending: HashSet::new(),
        dirty: true,
        css_w: cw,
        css_h: ch,
        drag: None,
        down: None,
        tracker: MoveTracker::default(),
    }));
    sync_layers(&state);

    let mut listeners: Vec<(&'static str, DomClosure)> = Vec::new();
    let mut listen = |name: &'static str, f: Box<dyn FnMut(web_sys::Event)>| {
        let c = Closure::wrap(f);
        let _ = canvas.add_event_listener_with_callback(name, c.as_ref().unchecked_ref());
        listeners.push((name, c));
    };
    let (st, cv) = (state.clone(), canvas.clone());
    listen(
        "pointerdown",
        Box::new(move |e| {
            let p: web_sys::PointerEvent = e.unchecked_into();
            let _ = cv.set_pointer_capture(p.pointer_id());
            let pos = (p.offset_x() as f64, p.offset_y() as f64);
            let mut s = st.borrow_mut();
            s.view.update(|v| v.cancel_animations());
            s.drag = Some(pos);
            s.down = Some(pos);
        }),
    );
    let (st, sk) = (state.clone(), sink.clone());
    listen(
        "pointermove",
        Box::new(move |e| {
            let p: web_sys::PointerEvent = e.unchecked_into();
            let (x, y) = (p.offset_x() as f64, p.offset_y() as f64);
            let dragging = {
                let mut s = st.borrow_mut();
                match s.drag {
                    Some((lx, ly)) => {
                        s.view.update(|v| v.pan_pixels(x - lx, y - ly));
                        s.drag = Some((x, y));
                        true
                    }
                    None => false,
                }
            };
            if !dragging {
                emit_pointer(&st, &sk, MapEventType::PointerMove, x, y);
            }
        }),
    );
    let (st, sk) = (state.clone(), sink.clone());
    listen(
        "pointerup",
        Box::new(move |e| {
            let p: web_sys::PointerEvent = e.unchecked_into();
            let up = (p.offset_x() as f64, p.offset_y() as f64);
            let down = {
                let mut s = st.borrow_mut();
                s.drag = None;
                s.down.take()
            };
            if down.is_some_and(|d| is_click(d, up)) {
                emit_pointer(&st, &sk, MapEventType::Click, up.0, up.1);
            }
        }),
    );
    let st = state.clone();
    listen(
        "pointercancel",
        Box::new(move |_| {
            let mut s = st.borrow_mut();
            s.drag = None;
            s.down = None;
        }),
    );
    let st = state.clone();
    let last_wheel = Rc::new(Cell::new(0.0f64));
    listen(
        "wheel",
        Box::new(move |e| {
            e.prevent_default();
            let w: web_sys::WheelEvent = e.unchecked_into();
            let s = st.borrow();
            let (cw, ch) = (s.css_w, s.css_h);
            let (x, y) = (w.offset_x() as f64, w.offset_y() as f64);
            if s.view.read(|v| v.constrain_resolution()) {
                // Snapped resolutions: one level per wheel gesture (250 ms).
                let now = js_sys::Date::now();
                if now - last_wheel.get() < 250.0 || w.delta_y() == 0.0 {
                    return;
                }
                last_wheel.set(now);
                let zoom_in = w.delta_y() < 0.0;
                let (factor, dir) = if zoom_in { (2.0, -1) } else { (0.5, 1) };
                s.view.update(|v| {
                    v.cancel_animations();
                    v.zoom_at_dir(factor, x, y, cw, ch, dir)
                });
                return;
            }
            let factor = (-w.delta_y() * 0.0015).exp();
            s.view.update(|v| {
                v.cancel_animations();
                v.zoom_at(factor, x, y, cw, ch)
            });
        }),
    );

    // Frame loop; also tracks element size and runs view animations. The
    // closure holds only a Weak reference to its own slot (no Rc cycle) and
    // stops rescheduling once `cancelled` is set.
    let target_cell = Rc::new(RefCell::new(target));
    let cancelled = Rc::new(Cell::new(false));
    let raf_id = Rc::new(Cell::new(0));
    let raf: RafSlot = Rc::new(RefCell::new(None));
    let weak_raf: Weak<RefCell<Option<RafClosure>>> = Rc::downgrade(&raf);
    let (st, tc, cancel, rid, sk) = (
        state.clone(),
        target_cell.clone(),
        cancelled.clone(),
        raf_id.clone(),
        sink,
    );
    *raf.borrow_mut() = Some(RafClosure::wrap(Box::new(move |now: f64| {
        if cancel.get() {
            return;
        }
        // Keep the slot (and so this closure) alive for the whole call.
        let Some(slot) = weak_raf.upgrade() else {
            return;
        };
        measure(&st, &tc.borrow());
        sync_layers(&st);
        request_tiles(&st);
        let (change, render_needed) = {
            let mut s = st.borrow_mut();
            if s.view.read(|v| v.is_animating()) {
                s.view.update(|v| {
                    v.advance_animations(now);
                });
            }
            let rev = s.view.rev();
            let dirty = s.dirty || rev != s.seen_view_rev;
            s.seen_view_rev = rev;
            let snap = s.view.read(|v| {
                let c = v.center();
                [c[0], c[1], v.resolution(), v.rotation()]
            });
            let busy = s.drag.is_some() || s.view.read(|v| v.is_animating());
            // A pending overlay re-raster (view settled) needs a render even
            // when nothing else changed, or the overlay never re-sharpens.
            let overlay_pending = s.renderer.overlay_pending();
            (
                s.tracker.update(snap, busy),
                dirty || s.dirty || overlay_pending,
            )
        };
        if change == MoveChange::Start {
            sk(MapEvent {
                typ: MapEventType::MoveStart,
                pixel: None,
                coordinate: None,
            });
        }
        if render_needed {
            let mut s = st.borrow_mut();
            s.dirty = false;
            let tile_opacity = drawn_tile(&s).map(|t| t.cell.props().opacity);
            let ids = if tile_opacity.is_some() {
                visible_tiles(&s)
            } else {
                Vec::new()
            };
            if let Some(o) = tile_opacity {
                s.renderer.set_tile_opacity(o as f32);
            }
            let view = s.view.read(|v| v.clone());
            let grid = s.grid.clone();
            s.renderer.render(&view, &grid, &ids);
            drop(s);
            sk(MapEvent {
                typ: MapEventType::PostRender,
                pixel: None,
                coordinate: None,
            });
        }
        if change == MoveChange::End {
            sk(MapEvent {
                typ: MapEventType::MoveEnd,
                pixel: None,
                coordinate: None,
            });
        }
        if !cancel.get() {
            if let Some(c) = slot.borrow().as_ref() {
                if let Ok(id) = win().request_animation_frame(c.as_ref().unchecked_ref()) {
                    rid.set(id);
                }
            }
        }
    }) as Box<dyn FnMut(f64)>));
    if let Ok(id) =
        win().request_animation_frame(raf.borrow().as_ref().unwrap().as_ref().unchecked_ref())
    {
        raf_id.set(id);
    }
    log("ol: map started");
    Ok(MapHandle {
        state,
        canvas,
        target: target_cell,
        listeners,
        raf,
        raf_id,
        cancelled,
    })
}
