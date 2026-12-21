//! Web glue: map target, pointer/wheel events, tile fetching, frame loop.
use crate::image_layers::{after_tiles, ImageDesc, ImageKind, ImageModel, ImageRequest};
use crate::load_events::{LoadEvent, LoadEventType};
use crate::logic::{
    event_time, is_click, is_editable_target, modifiers, pointer_event, wheel_mode, DomPointer,
    InteractionSet, LayerCell, LayerKind, LayerSet, LoadTracker, MapEventType, MoveChange,
    MoveTracker, RenderCompleteTracker, SingleClickTracker, ViewCell,
};
use crate::tile_layers::{LayerSource, TileModel, TileRequest};
use crate::vector::SourceCell;
use ol_core::interaction::{DblClickEvent, InputEvent, KeyEvent, Modifiers, WheelEvent};
use ol_core::tilegrid::{TileCoord, TileGrid};
use ol_render::tiles::same_grid;
use ol_render::{ImageLayerSpec, Renderer, TileLayerSpec};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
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
    /// Pointer details of the originating DOM event (pointer events only).
    pub detail: PointerDetail,
}

impl MapEvent {
    /// An event without pointer data.
    pub fn bare(typ: MapEventType) -> Self {
        Self {
            typ,
            pixel: None,
            coordinate: None,
            detail: PointerDetail::default(),
        }
    }
}

/// Modifier keys and pointer kind of a pointer-derived map event, for
/// `ol/events/condition` predicates in JS.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PointerDetail {
    pub alt: bool,
    pub shift: bool,
    pub ctrl: bool,
    pub meta: bool,
    pub button: i32,
    pub pointer_type: String,
    pub primary: bool,
}

/// Receives map events. Called with no internal borrows held, so the
/// receiver may call back into the map and view.
pub type EventSink = Rc<dyn Fn(MapEvent)>;

struct State {
    view: Rc<ViewCell>,
    layers: Rc<LayerSet>,
    /// Per XYZ layer (by `LayerCell::uid`): its tile grid.
    grids: HashMap<u32, TileGrid>,
    /// Per-layer request, in-flight and failure tracking.
    model: TileModel,
    /// Per image layer (by `LayerCell::uid`): request and image tracking.
    images: ImageModel,
    /// Image layers already reported for a projection mismatch.
    warned_images: std::collections::HashSet<u32>,
    /// The layer list or a layer prop changed: push vector layers again.
    vectors_dirty: bool,
    vectors_sig: Vec<(usize, u64)>,
    seen_layers_sig: Option<u64>,
    renderer: Renderer,
    dirty: bool,
    css_w: f64,
    css_h: f64,
    /// A pointer is pressed (per the interaction set's pointer tracking).
    drag: bool,
    down: Option<(f64, f64)>,
    seen_view_rev: u64,
    tracker: MoveTracker,
    single: SingleClickTracker,
    last_click: PointerDetail,
    load: LoadTracker,
    complete: RenderCompleteTracker,
    /// Edit interactions of the map (selection styles, sketch overlay).
    edit: Rc<crate::edit::EditEnv>,
    /// The last vector push included the sketch slot (always the last).
    sketch_slot: bool,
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

    /// Ask for a redraw on the next frame (`map.render()`).
    pub fn request_render(&self) {
        self.state.borrow_mut().dirty = true;
    }

    /// Issue a draw of the current state now (`map.renderSync()`): re-measure
    /// the target, then run the same draw the frame loop does. The GPU work
    /// is only submitted; it completes asynchronously.
    pub fn render_now(&self) {
        if self.cancelled.get() {
            return;
        }
        measure(&self.state, &self.target.borrow());
        sync_layers(&self.state);
        sync_vectors(&self.state);
        render_frame(&self.state);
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
        s.drag = false;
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

fn visible_tiles(s: &State, c: &LayerCell, grid: &TileGrid) -> Vec<TileCoord> {
    let ext = s.view.read(|v| v.calculate_extent(s.css_w, s.css_h));
    let z = grid.zoom_for_resolution(s.view.read(|v| v.resolution()));
    let tiles = grid.tiles_in_extent(&ext, z);
    crate::layer_limits::filter_tiles(grid, tiles, c.limits().extent.as_ref())
}

/// Layer visible (in range) at the current view, `Layer.js` inView.
fn layer_in_view(s: &State, c: &LayerCell) -> bool {
    let (res, zoom) = s.view.read(|v| (v.resolution(), v.zoom()));
    c.in_view(res, zoom)
}

/// Visible XYZ layers with their grid, topmost first. Layers out of their
/// resolution/zoom range are left out, so they request no tiles.
fn visible_xyz(s: &State) -> Vec<(Rc<LayerCell>, TileGrid)> {
    s.layers
        .ordered()
        .into_iter()
        .rev()
        .filter(|c| *c.kind() == LayerKind::Xyz && layer_in_view(s, c))
        .filter_map(|c| s.grids.get(&c.uid()).cloned().map(|g| (c, g)))
        .collect()
}

fn render_frame(st: &Shared) {
    let mut s = st.borrow_mut();
    s.dirty = false;
    let wanted: Vec<(u32, Vec<TileCoord>)> = visible_xyz(&s)
        .iter()
        .map(|(c, g)| (c.uid(), visible_tiles(&s, c, g)))
        .collect();
    let view = s.view.read(|v| v.clone());
    let (clips, vclips) = layer_clips(&s, &view);
    s.renderer.set_layer_clips(clips, vclips);
    s.renderer.render_layers(&view, None, &wanted);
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

fn request_tiles(state: &Shared) {
    let mut vt_grids: HashMap<u32, TileGrid> = HashMap::new();
    let reqs: Vec<TileRequest> = {
        let mut guard = state.borrow_mut();
        let s = &mut *guard;
        let vis = visible_xyz(s);
        let mut wanted: Vec<(u32, &TileGrid, Vec<TileCoord>)> = vis
            .iter()
            .map(|(c, g)| (c.uid(), g, visible_tiles(s, c, g)))
            .collect();
        // Vector tile layers share the planner and its concurrency limit.
        let vt = crate::vector_tiles::visible_wanted(&s.layers, &s.view, s.css_w, s.css_h);
        vt_grids.extend(vt.iter().map(|(id, g, _)| (*id, g.clone())));
        let vt_wanted: Vec<(u32, &TileGrid, Vec<TileCoord>)> = vt
            .iter()
            .filter_map(|(id, _, t)| Some((*id, vt_grids.get(id)?, t.clone())))
            .collect();
        wanted.extend(vt_wanted);
        let renderer = &s.renderer;
        s.model.plan(&wanted, |id, t| {
            renderer.has_layer_tile(id, t)
                || crate::vector_tiles::entry(id).is_some_and(|e| e.layer.has(t))
        })
    };
    for mut r in reqs {
        emit_load(
            state,
            r.layer,
            LoadEventType::TileStart,
            &r.url,
            Some([r.coord.z, r.coord.x, r.coord.y]),
        );
        let st = state.clone();
        let vt = crate::vector_tiles::entry(r.layer);
        if let (Some(e), Some(g)) = (&vt, vt_grids.get(&r.layer)) {
            match e.layer.url_for(g, r.coord) {
                Some(u) => r.url = u,
                None => {
                    let mut s = st.borrow_mut();
                    s.model.complete(r.layer, r.coord, r.generation, false);
                    continue;
                }
            }
        }
        let grid = vt_grids.get(&r.layer).cloned();
        wasm_bindgen_futures::spawn_local(async move {
            let res = match (vt, grid) {
                (Some(e), Some(g)) => load_vector_tile(&st, &e, &g, &r).await,
                _ => load_tile(&st, &r).await,
            };
            if let Err(e) = &res {
                web_sys::console::warn_1(&format!("tile {}: {e:?}", r.url).into());
            }
            // Stale results (url changed, layer removed) are ignored.
            let current = {
                let mut s = st.borrow_mut();
                let c = s
                    .model
                    .complete(r.layer, r.coord, r.generation, res.is_ok());
                s.dirty = true;
                c
            };
            if current {
                let typ = if res.is_ok() {
                    LoadEventType::TileEnd
                } else {
                    LoadEventType::TileError
                };
                emit_load(
                    &st,
                    r.layer,
                    typ,
                    &r.url,
                    Some([r.coord.z, r.coord.x, r.coord.y]),
                );
            }
        });
    }
}

/// Fetch one vector tile as an ArrayBuffer and decode it into the layer's
/// tile cache (if the request is still current).
async fn load_vector_tile(
    st: &Shared,
    e: &Rc<crate::vector_tiles::VtEntry>,
    grid: &TileGrid,
    r: &TileRequest,
) -> Result<(), JsValue> {
    let resp: web_sys::Response = JsFuture::from(win().fetch_with_str(&r.url))
        .await?
        .dyn_into()?;
    if !resp.ok() {
        return Err(JsValue::from_str(&format!("http {}", resp.status())));
    }
    let buf = JsFuture::from(resp.array_buffer()?).await?;
    let bytes = js_sys::Uint8Array::new(&buf).to_vec();
    if !st.borrow().model.is_current(r.layer, r.generation) {
        return Ok(());
    }
    e.layer
        .insert_tile(grid, r.coord, &bytes)
        .map_err(|m| JsValue::from_str(&m))?;
    st.borrow_mut().dirty = true;
    Ok(())
}

/// Dispatch a source load event to the listeners of `layer`'s source. No
/// State borrow is held while JS listeners run.
fn emit_load(state: &Shared, layer: u32, typ: LoadEventType, url: &str, tile: Option<[u32; 3]>) {
    let layers = state.borrow().layers.clone();
    if let Some(h) = layers.by_uid(layer).and_then(|c| c.hooks()) {
        h.events().emit(&LoadEvent {
            typ,
            url: url.to_string(),
            tile,
        });
    }
}

/// Start the image requests the planner asks for (image layers only).
fn request_images(state: &Shared, now: f64) {
    let reqs: Vec<ImageRequest> = {
        let mut guard = state.borrow_mut();
        let s = &mut *guard;
        let ext = s.view.read(|v| v.calculate_extent(s.css_w, s.css_h));
        let res = s.view.read(|v| v.resolution());
        let ids: Vec<(u32, Option<[f64; 4]>)> = s
            .layers
            .ordered()
            .into_iter()
            .filter(|c| *c.kind() == LayerKind::Image && layer_in_view(s, c))
            .map(|c| (c.uid(), c.limits().extent))
            .collect();
        ids.into_iter()
            .filter_map(|(id, le)| {
                let ext = crate::layer_limits::image_request_extent(&ext, le.as_ref())?;
                s.images.plan(id, &ext, res, now)
            })
            .collect()
    };
    for r in reqs {
        emit_load(state, r.layer, LoadEventType::ImageStart, &r.url, None);
        let st = state.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let res = load_image(&st, &r).await;
            if let Err(e) = &res {
                web_sys::console::warn_1(&format!("image {}: {e:?}", r.url).into());
            }
            let (current, shown) = {
                let mut s = st.borrow_mut();
                let c = s.images.complete(r.layer, r.generation, r.seq, res.is_ok());
                s.dirty = true;
                (c, res)
            };
            if !current {
                return;
            }
            match shown {
                Ok(bmp) => {
                    // The previous image is replaced (its texture freed)
                    // only now that the new one is ready.
                    st.borrow_mut()
                        .renderer
                        .set_layer_image(r.layer, r.extent, bmp);
                    emit_load(&st, r.layer, LoadEventType::ImageEnd, &r.url, None);
                }
                Err(_) => emit_load(&st, r.layer, LoadEventType::ImageError, &r.url, None),
            }
        });
    }
}

/// Fetch and decode one image.
async fn load_image(_st: &Shared, r: &ImageRequest) -> Result<web_sys::ImageBitmap, JsValue> {
    let resp: web_sys::Response = JsFuture::from(win().fetch_with_str(&r.url))
        .await?
        .dyn_into()?;
    if !resp.ok() {
        return Err(JsValue::from_str(&format!("http {}", resp.status())));
    }
    let blob: web_sys::Blob = JsFuture::from(resp.blob()?).await?.dyn_into()?;
    JsFuture::from(win().create_image_bitmap_with_blob(&blob)?)
        .await?
        .dyn_into()
}

/// Fetch and decode one tile. The bitmap is uploaded only when the request
/// is still current (checked again by the caller via `complete`).
async fn load_tile(st: &Shared, r: &TileRequest) -> Result<(), JsValue> {
    let resp: web_sys::Response = JsFuture::from(win().fetch_with_str(&r.url))
        .await?
        .dyn_into()?;
    if !resp.ok() {
        return Err(JsValue::from_str(&format!("http {}", resp.status())));
    }
    let blob: web_sys::Blob = JsFuture::from(resp.blob()?).await?.dyn_into()?;
    let bmp: web_sys::ImageBitmap = JsFuture::from(win().create_image_bitmap_with_blob(&blob)?)
        .await?
        .dyn_into()?;
    let mut s = st.borrow_mut();
    if !s.model.is_current(r.layer, r.generation) {
        return Ok(());
    }
    s.renderer.add_layer_tile(r.layer, r.coord, bmp);
    s.dirty = true;
    Ok(())
}

/// Per-frame clips (in-view, extent scissor, background) of the tile and
/// image layers by id, and of the vector layers in `sync_vectors` order.
fn layer_clips(
    s: &State,
    view: &ol_core::view::View,
) -> (
    HashMap<u32, ol_render::LayerClip>,
    Vec<ol_render::LayerClip>,
) {
    let (fw, fh) = s.renderer.size();
    let css = [s.css_w, s.css_h];
    let mut tiles = HashMap::new();
    let mut vecs = Vec::new();
    for c in s.layers.ordered() {
        let clip = c.clip_for(view, css, [fw, fh]);
        match c.kind() {
            LayerKind::Xyz | LayerKind::Image => {
                tiles.insert(c.uid(), clip);
            }
            LayerKind::GeoJson | LayerKind::VectorTile => {
                // Same filter as `sync_vectors`' slot list.
                if c.props().visible {
                    vecs.push(clip);
                }
            }
        }
    }
    // The sketch slot, when present, is the last one and has no clip.
    (tiles, vecs)
}

/// Reconcile renderer state with the layer list when it (or a layer)
/// changed: per-layer tile sources, grids and render specs.
fn sync_layers(state: &Shared) {
    let mut guard = state.borrow_mut();
    let s = &mut *guard;
    let sig = s.layers.signature();
    if s.seen_layers_sig == Some(sig) {
        return;
    }
    s.seen_layers_sig = Some(sig);
    let xyz: Vec<Rc<LayerCell>> = s
        .layers
        .ordered()
        .into_iter()
        .filter(|c| *c.kind() == LayerKind::Xyz)
        .collect();
    let dpr = win().device_pixel_ratio();
    let vcode = s.view.read(|v| v.projection().code.clone());
    let mut sources: Vec<LayerSource> = xyz
        .iter()
        .map(|c| {
            let wms = c.wms().map(|w| w.config());
            let url_fn = c.hooks().and_then(|h| h.url_fn());
            let custom = wms.is_some() || url_fn.is_some();
            LayerSource {
                id: c.uid(),
                url: c.url(),
                max_zoom: c.max_zoom(),
                wms,
                url_fn,
                pixel_ratio: if custom { dpr } else { 0.0 },
                view_code: if custom { vcode.clone() } else { String::new() },
            }
        })
        .collect();
    sources.extend(crate::vector_tiles::sources(&s.layers));
    let res = s.model.sync(&sources);
    for id in &res.removed {
        s.grids.remove(id);
        s.renderer.remove_layer(*id);
    }
    for id in &res.cleared {
        s.renderer.clear_layer_tiles(*id);
        if let Some(e) = crate::vector_tiles::entry(*id) {
            e.layer.clear();
        }
    }
    for c in &xyz {
        let vp = s.view.read(|v| v.projection().clone());
        if let Some(msg) = c.projection_mismatch(&vp.code) {
            // Layers are not reprojected: report instead of drawing wrong tiles.
            web_sys::console::error_1(&JsValue::from_str(&msg));
            continue;
        }
        let want = c.tile_grid_for(&vp);
        let g = s.grids.entry(c.uid()).or_insert_with(|| want.clone());
        if !same_grid(g, &want) {
            *g = want;
            // Tiles of another grid do not fit.
            s.renderer.clear_layer_tiles(c.uid());
        }
    }
    let specs: Vec<TileLayerSpec> = xyz
        .iter()
        .filter_map(|c| {
            let p = c.props();
            Some(TileLayerSpec {
                id: c.uid(),
                opacity: p.opacity as f32,
                visible: p.visible,
                z: c.z_index(),
                grid: s.grids.get(&c.uid())?.clone(),
            })
        })
        .collect();
    s.renderer.set_tile_layers(specs);
    sync_image_layers(s, dpr, &vcode);
    s.vectors_dirty = true;
    s.dirty = true;
}

/// Reconcile image layers with the layer list: sources, render specs (drawn
/// in the tile stage, ordered by z with the tile layers).
fn sync_image_layers(s: &mut State, dpr: f64, vcode: &str) {
    let ordered = s.layers.ordered();
    let imgs: Vec<Rc<LayerCell>> = ordered
        .iter()
        .filter(|c| *c.kind() == LayerKind::Image)
        .cloned()
        .collect();
    let descs: Vec<ImageDesc> = imgs
        .iter()
        .filter_map(|c| {
            let kind = c.image()?.kind();
            if let ImageKind::Wms { cfg, .. } = &kind {
                if let Some(p) = cfg.projection.as_deref() {
                    if !crate::logic::same_projection(p, vcode) {
                        if s.warned_images.insert(c.uid()) {
                            web_sys::console::error_1(&JsValue::from_str(&format!(
                                "image source projection {p} differs from view projection \
                                 {vcode}: reprojection is not supported"
                            )));
                        }
                        return None;
                    }
                }
            }
            Some(ImageDesc {
                id: c.uid(),
                kind,
                view_code: vcode.to_string(),
                pixel_ratio: dpr,
            })
        })
        .collect();
    let res = s.images.sync(&descs);
    for id in &res.cleared {
        s.renderer.clear_layer_image(*id);
    }
    // Tile layers that have a render spec, in the same order as above.
    let order: Vec<bool> = ordered
        .iter()
        .filter_map(|c| match c.kind() {
            LayerKind::Xyz => s.grids.contains_key(&c.uid()).then_some(true),
            LayerKind::Image => Some(false),
            _ => None,
        })
        .collect();
    let after = after_tiles(&order);
    let specs: Vec<ImageLayerSpec> = imgs
        .iter()
        .zip(after)
        .map(|(c, after_tiles)| ImageLayerSpec {
            id: c.uid(),
            opacity: c.props().opacity as f32,
            visible: c.props().visible,
            z: c.z_index(),
            after_tiles,
        })
        .collect();
    s.renderer.set_image_layers(specs);
}

/// Push every visible vector layer to the renderer as its own slot, in
/// drawing order. Style functions are evaluated only when a layer's
/// source/style changed or (for function styles) the resolution changed,
/// never on a plain pan frame. Also starts pending source url loads.
fn sync_vectors(state: &Shared) {
    let (cells, res, vcode) = {
        let s = state.borrow();
        let cells: Vec<Rc<LayerCell>> = s
            .layers
            .ordered()
            .into_iter()
            .filter(|c| {
                matches!(*c.kind(), LayerKind::GeoJson | LayerKind::VectorTile) && c.props().visible
            })
            .collect();
        let vcode = s.view.read(|v| v.projection().code.clone());
        (cells, s.view.read(|v| v.resolution()), vcode)
    };
    for c in &cells {
        if *c.kind() == LayerKind::VectorTile {
            // Tiles are styled lazily; JS style functions run here, never
            // for tiles that are already styled at this resolution.
            if let Some(e) = crate::vector_tiles::entry(c.uid()) {
                e.refresh(res);
            }
            continue;
        }
        if let Some(src) = c.source() {
            // Lazy: the feature projection follows the map's view.
            src.set_view_projection(&vcode);
        }
    }
    for c in &cells {
        if *c.kind() == LayerKind::VectorTile {
            continue;
        }
        // No State borrow is held: JS style functions run in here.
        c.refresh(res);
        if let Some(src) = c.source() {
            if let Some((url, generation)) = src.pending_load() {
                let src = src.clone();
                let st = state.clone();
                wasm_bindgen_futures::spawn_local(async move {
                    if let Err(e) = load_geojson(&st, &src, &url, generation).await {
                        web_sys::console::warn_1(&e);
                    }
                });
            }
        }
    }
    let mut s = state.borrow_mut();
    let edit = s.edit.clone();
    let want_sketch = edit.wants_sketch();
    // Pointers identify layers; versions count style/render recomputations
    // (a hit test may have refreshed a layer since the last push).
    let sig: Vec<(usize, u64)> = cells
        .iter()
        .map(|c| {
            let v = if *c.kind() == LayerKind::VectorTile {
                crate::vector_tiles::version(c.uid())
            } else {
                c.render_version()
            };
            (Rc::as_ptr(c) as usize, v)
        })
        .collect();
    if s.vectors_dirty || s.vectors_sig != sig || s.sketch_slot != want_sketch {
        s.vectors_dirty = false;
        s.vectors_sig = sig;
        let mut data: Vec<_> = cells
            .iter()
            .map(|c| {
                if *c.kind() == LayerKind::VectorTile {
                    crate::vector_tiles::render_data(c)
                } else {
                    c.render_data()
                }
            })
            .collect();
        if want_sketch {
            // The sketch overlay is the topmost slot.
            edit.take_sketch_dirty();
            data.push(edit.sketch_data());
        }
        s.sketch_slot = want_sketch;
        s.renderer.set_vector_layers(data);
        s.dirty = true;
    } else if want_sketch && edit.take_sketch_dirty() {
        s.renderer
            .update_vector_layer(cells.len(), edit.sketch_data());
        s.dirty = true;
    }
}

async fn load_geojson(
    st: &Shared,
    src: &Rc<SourceCell>,
    url: &str,
    generation: u64,
) -> Result<(), JsValue> {
    let resp: web_sys::Response = JsFuture::from(win().fetch_with_str(url))
        .await?
        .dyn_into()?;
    let payload = if src.format_is_binary() {
        let buf = JsFuture::from(resp.array_buffer()?).await?;
        crate::formats::Payload::Bytes(js_sys::Uint8Array::new(&buf).to_vec())
    } else {
        let text = JsFuture::from(resp.text()?)
            .await?
            .as_string()
            .unwrap_or_default();
        crate::formats::Payload::Text(text)
    };
    // A newer setUrl may have superseded this load.
    if src.is_current_load(generation) {
        src.set_from_payload(&payload)
            .map_err(|e| JsValue::from_str(&e))?;
        st.borrow_mut().dirty = true;
    }
    Ok(())
}

/// Build and send a pointer-derived event (no state borrow is held while the
/// sink runs).
fn emit_pointer(
    st: &Shared,
    sink: &EventSink,
    typ: MapEventType,
    x: f64,
    y: f64,
    detail: PointerDetail,
) {
    let coordinate = {
        let s = st.borrow();
        s.view
            .read(|v| v.pixel_to_coordinate(x, y, s.css_w, s.css_h))
    };
    sink(MapEvent {
        typ,
        pixel: Some([x, y]),
        coordinate: Some(coordinate),
        detail,
    });
}

fn detail_of(p: &web_sys::PointerEvent) -> PointerDetail {
    PointerDetail {
        alt: p.alt_key(),
        shift: p.shift_key(),
        ctrl: p.ctrl_key(),
        meta: p.meta_key(),
        button: p.button() as i32,
        pointer_type: p.pointer_type(),
        primary: p.is_primary(),
    }
}

fn now_ms() -> f64 {
    win().performance().map_or(0.0, |p| p.now())
}

/// Event time in ms on the performance.now timeline (the frame loop's).
fn dom_time(time_stamp: f64) -> f64 {
    event_time(time_stamp, now_ms())
}

/// Css position relative to the canvas (the map element).
fn client_pos(cv: &web_sys::HtmlCanvasElement, x: i32, y: i32) -> [f64; 2] {
    let r = cv.get_bounding_client_rect();
    crate::logic::relative_pos([x as f64, y as f64], [r.left(), r.top()])
}

fn dom_pointer(
    cv: &web_sys::HtmlCanvasElement,
    p: &web_sys::PointerEvent,
) -> ol_core::interaction::PointerEvent {
    let r = cv.get_bounding_client_rect();
    pointer_event(
        &DomPointer {
            id: p.pointer_id(),
            pointer_type: p.pointer_type(),
            is_primary: p.is_primary(),
            button: p.button() as i32,
            buttons: p.buttons() as u32,
            client: [p.client_x() as f64, p.client_y() as f64],
            mods: Modifiers {
                alt: p.alt_key(),
                shift: p.shift_key(),
                ctrl: p.ctrl_key(),
                meta: p.meta_key(),
            },
            time: dom_time(p.time_stamp()),
        },
        [r.left(), r.top()],
    )
}

/// Feed an event to the interaction set with no state borrow held; returns
/// whether an interaction consumed it. Keeps `State::drag` in sync with
/// the set's pointer tracking.
fn dispatch(st: &Shared, set: &InteractionSet, ev: &InputEvent) -> bool {
    let (view, size) = {
        let s = st.borrow();
        (s.view.clone(), [s.css_w, s.css_h])
    };
    let stopped = view.update_if_changed(|v| set.handle_event(ev, v, size));
    st.borrow_mut().drag = set.pointer_count() > 0;
    // Listener calls queued by edit interactions run with nothing borrowed.
    set.run_deferred();
    set.sync_edit();
    stopped
}

/// Create a map on `target` (an element; a canvas is appended to it).
pub async fn create_map(
    target: Option<web_sys::HtmlElement>,
    layers: Rc<LayerSet>,
    view: Rc<ViewCell>,
    interactions: Rc<InteractionSet>,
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
    // Focusable so keydown reaches the map; the focus ring is not wanted.
    let _ = canvas.set_attribute("tabindex", "0");
    let _ = style.set_property("outline", "none");
    if let Some(t) = &target {
        t.append_child(&canvas).map_err(|_| "append")?;
    }

    log("ol: canvas created, requesting WebGPU adapter/device");
    let renderer = Renderer::new(canvas.clone()).await?;
    let mut renderer = renderer;
    // Browser-backed icon decoding and label drawing (Canvas2D).
    renderer.set_providers(
        Some(Rc::new(crate::browser_style::CanvasImages::new())),
        crate::browser_style::CanvasText::new().map(|t| Rc::new(t) as Rc<_>),
    );
    log("ol: WebGPU renderer ready");
    view.set_size([cw, ch]);
    interactions
        .edit_env()
        .set_context(Some(layers.clone()), Some(view.clone()));
    let state = Rc::new(RefCell::new(State {
        seen_view_rev: view.rev(),
        view,
        layers,
        grids: HashMap::new(),
        model: TileModel::default(),
        images: ImageModel::default(),
        warned_images: Default::default(),
        vectors_dirty: true,
        vectors_sig: Vec::new(),
        seen_layers_sig: None,
        renderer,
        dirty: true,
        css_w: cw,
        css_h: ch,
        drag: false,
        down: None,
        tracker: MoveTracker::default(),
        single: SingleClickTracker::default(),
        last_click: PointerDetail::default(),
        load: LoadTracker::default(),
        complete: RenderCompleteTracker::default(),
        edit: interactions.edit_env().clone(),
        sketch_slot: false,
    }));
    sync_layers(&state);
    sync_vectors(&state);

    let mut listeners: Vec<(&'static str, DomClosure)> = Vec::new();
    let mut listen = |name: &'static str, f: Box<dyn FnMut(web_sys::Event)>| {
        let c = Closure::wrap(f);
        let _ = canvas.add_event_listener_with_callback(name, c.as_ref().unchecked_ref());
        listeners.push((name, c));
    };
    let (st, cv, is) = (state.clone(), canvas.clone(), interactions.clone());
    listen(
        "pointerdown",
        Box::new(move |e| {
            let p: web_sys::PointerEvent = e.unchecked_into();
            let _ = cv.set_pointer_capture(p.pointer_id());
            // Keyboard interactions need focus on the map.
            let _ = cv.focus();
            let pe = dom_pointer(&cv, &p);
            dispatch(&st, &is, &InputEvent::PointerDown(pe));
            let mut s = st.borrow_mut();
            // A click is a single primary press; a second finger voids it.
            s.down = (is.pointer_count() == 1 && pe.is_primary && pe.button == 0)
                .then_some((pe.pos[0], pe.pos[1]));
        }),
    );
    let (st, sk, cv, is) = (
        state.clone(),
        sink.clone(),
        canvas.clone(),
        interactions.clone(),
    );
    listen(
        "pointermove",
        Box::new(move |e| {
            let p: web_sys::PointerEvent = e.unchecked_into();
            let pe = dom_pointer(&cv, &p);
            dispatch(&st, &is, &InputEvent::PointerMove(pe));
            // Hover only: no pointermove event while a pointer is pressed.
            let dragging = st.borrow().drag;
            let typ = if dragging {
                MapEventType::PointerDrag
            } else {
                MapEventType::PointerMove
            };
            emit_pointer(&st, &sk, typ, pe.pos[0], pe.pos[1], detail_of(&p));
        }),
    );
    let (st, sk, cv, is) = (
        state.clone(),
        sink.clone(),
        canvas.clone(),
        interactions.clone(),
    );
    listen(
        "pointerup",
        Box::new(move |e| {
            let p: web_sys::PointerEvent = e.unchecked_into();
            let pe = dom_pointer(&cv, &p);
            dispatch(&st, &is, &InputEvent::PointerUp(pe));
            let down = st.borrow_mut().down.take();
            let up = (pe.pos[0], pe.pos[1]);
            if down.is_some_and(|d| is_click(d, up)) {
                let d = detail_of(&p);
                {
                    let mut s = st.borrow_mut();
                    s.single.click(now_ms(), [up.0, up.1]);
                    s.last_click = d.clone();
                }
                emit_pointer(&st, &sk, MapEventType::Click, up.0, up.1, d);
            }
        }),
    );
    let (st, cv, is) = (state.clone(), canvas.clone(), interactions.clone());
    listen(
        "pointercancel",
        Box::new(move |e| {
            let p: web_sys::PointerEvent = e.unchecked_into();
            // Abort translate drags and drawings before the pointer ends.
            is.cancel_pointer();
            // A cancel ends the pointer like an up, without a click.
            dispatch(&st, &is, &InputEvent::PointerUp(dom_pointer(&cv, &p)));
            st.borrow_mut().down = None;
        }),
    );
    let (st, sk, cv, is) = (
        state.clone(),
        sink.clone(),
        canvas.clone(),
        interactions.clone(),
    );
    listen(
        "dblclick",
        Box::new(move |e| {
            let m: web_sys::MouseEvent = e.unchecked_into();
            let pos = client_pos(&cv, m.client_x(), m.client_y());
            st.borrow_mut().single.cancel();
            let d = PointerDetail {
                alt: m.alt_key(),
                shift: m.shift_key(),
                ctrl: m.ctrl_key(),
                meta: m.meta_key(),
                button: m.button() as i32,
                pointer_type: "mouse".into(),
                primary: true,
            };
            emit_pointer(&st, &sk, MapEventType::DblClick, pos[0], pos[1], d);
            let ev = InputEvent::DblClick(DblClickEvent {
                pos: client_pos(&cv, m.client_x(), m.client_y()),
                time: dom_time(m.time_stamp()),
                mods: modifiers(m.alt_key(), m.shift_key(), m.ctrl_key(), m.meta_key()),
            });
            if dispatch(&st, &is, &ev) {
                m.prevent_default();
            }
        }),
    );
    let (st, is) = (state.clone(), interactions.clone());
    listen(
        "keydown",
        Box::new(move |e| {
            let k: web_sys::KeyboardEvent = e.unchecked_into();
            let editable = k
                .target()
                .and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok())
                .is_some_and(|el| is_editable_target(&el.tag_name(), el.is_content_editable()));
            let ev = InputEvent::KeyDown(KeyEvent {
                key: k.key(),
                mods: modifiers(k.alt_key(), k.shift_key(), k.ctrl_key(), k.meta_key()),
                target_editable: editable,
            });
            // Consumed keys (arrows, +/-) must not scroll the page.
            if dispatch(&st, &is, &ev) {
                k.prevent_default();
            }
        }),
    );
    let (st, cv, is) = (state.clone(), canvas.clone(), interactions.clone());
    listen(
        "wheel",
        Box::new(move |e| {
            // The page must not scroll while the map is wheeled over.
            e.prevent_default();
            let w: web_sys::WheelEvent = e.unchecked_into();
            let ev = InputEvent::Wheel(WheelEvent {
                pos: client_pos(&cv, w.client_x(), w.client_y()),
                time: dom_time(w.time_stamp()),
                delta_x: w.delta_x(),
                delta_y: w.delta_y(),
                mode: wheel_mode(w.delta_mode()),
                mods: modifiers(w.alt_key(), w.shift_key(), w.ctrl_key(), w.meta_key()),
            });
            dispatch(&st, &is, &ev);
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
    let canvas_tick = canvas.clone();
    let last_cursor = Cell::new(crate::edit::Cursor::Default);
    let (st, tc, cancel, rid, sk, is_tick) = (
        state.clone(),
        target_cell.clone(),
        cancelled.clone(),
        raf_id.clone(),
        sink,
        interactions.clone(),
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
        sync_vectors(&st);
        request_tiles(&st);
        request_images(&st, now);
        // Fire interaction deadlines (wheel zoom timeout) before advancing
        // animations they may start.
        {
            let (view, size) = {
                let s = st.borrow();
                (s.view.clone(), [s.css_w, s.css_h])
            };
            view.update_if_changed(|v| is_tick.tick(now, v, size));
            // singleClick selections fire from tick; run their listeners.
            is_tick.run_deferred();
            is_tick.sync_edit();
            let cur = is_tick.cursor();
            if cur != last_cursor.get() {
                last_cursor.set(cur);
                let _ = canvas_tick.style().set_property("cursor", cur.css());
            }
        }
        let due = st.borrow_mut().single.due(now);
        if let Some(p) = due {
            let d = st.borrow().last_click.clone();
            emit_pointer(&st, &sk, MapEventType::SingleClick, p[0], p[1], d);
        }
        let (change, render_needed, busy_now) = {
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
            let busy = s.drag || s.view.read(|v| v.is_animating());
            // A pending overlay re-raster (view settled) needs a render even
            // when nothing else changed, or the overlay never re-sharpens.
            let overlay_pending = s.renderer.overlay_pending();
            let busy_now = busy
                || overlay_pending
                || s.model.in_flight_total() > 0
                || s.images.in_flight_total() > 0;
            (
                s.tracker.update(snap, busy),
                dirty || s.dirty || overlay_pending,
                busy_now,
            )
        };
        if change == MoveChange::Start {
            sk(MapEvent::bare(MapEventType::MoveStart));
        }
        if render_needed {
            render_frame(&st);
            sk(MapEvent::bare(MapEventType::PostRender));
        }
        if change == MoveChange::End {
            sk(MapEvent::bare(MapEventType::MoveEnd));
        }
        // loadstart/loadend follow the pending tile requests;
        // rendercomplete is the first idle frame after a render.
        let (load, complete) = {
            let mut s = st.borrow_mut();
            let loading = s.model.in_flight_total() > 0 || s.images.in_flight_total() > 0;
            let busy = busy_now || loading || s.dirty;
            (
                s.load.update(loading),
                s.complete.frame(render_needed, busy),
            )
        };
        for typ in load
            .into_iter()
            .chain(complete.then_some(MapEventType::RenderComplete))
        {
            sk(MapEvent::bare(typ));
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
