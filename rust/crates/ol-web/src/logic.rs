//! Pure (native-testable) logic shared by the web glue and the JS facade.
use crate::edit::{Cursor, EditEnv, EditHandle};
use crate::vector::{FeatureCell, LayerRender, SourceCell, StyleDef};
use ol_core::interaction::*;
use ol_core::view::View;
use ol_core::Size;
use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

/// Map event names supported by `map.on` / `map.un`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapEventType {
    MoveStart,
    MoveEnd,
    Click,
    PointerMove,
    PostRender,
    SingleClick,
    DblClick,
    PointerDrag,
    RenderComplete,
    LoadStart,
    LoadEnd,
}

impl MapEventType {
    pub fn from_name(n: &str) -> Option<Self> {
        Some(match n {
            "movestart" => Self::MoveStart,
            "moveend" => Self::MoveEnd,
            "click" => Self::Click,
            "pointermove" => Self::PointerMove,
            "postrender" => Self::PostRender,
            "singleclick" => Self::SingleClick,
            "dblclick" => Self::DblClick,
            "pointerdrag" => Self::PointerDrag,
            "rendercomplete" => Self::RenderComplete,
            "loadstart" => Self::LoadStart,
            "loadend" => Self::LoadEnd,
            _ => return None,
        })
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::MoveStart => "movestart",
            Self::MoveEnd => "moveend",
            Self::Click => "click",
            Self::PointerMove => "pointermove",
            Self::PostRender => "postrender",
            Self::SingleClick => "singleclick",
            Self::DblClick => "dblclick",
            Self::PointerDrag => "pointerdrag",
            Self::RenderComplete => "rendercomplete",
            Self::LoadStart => "loadstart",
            Self::LoadEnd => "loadend",
        }
    }
}

/// A fit request (`View.fit`): extent in view coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct FitRequest {
    pub extent: ol_core::extent::Extent,
    /// top, right, bottom, left (css pixels)
    pub padding: [f64; 4],
    pub max_zoom: Option<f64>,
    /// Milliseconds; 0 applies immediately.
    pub duration: f64,
}

/// A view shared between a JS `View` object and the map rendering it.
/// Every mutation through `update` bumps a revision the frame loop polls,
/// which is how the renderer learns it must redraw.
pub struct ViewCell {
    view: std::cell::RefCell<ol_core::view::View>,
    rev: std::cell::Cell<u64>,
    /// Css size of the map showing this view; None until a map measured it.
    size: std::cell::Cell<Option<[f64; 2]>>,
    pending_fit: std::cell::RefCell<Option<FitRequest>>,
}

impl ViewCell {
    pub fn new(view: ol_core::view::View) -> Self {
        Self {
            view: std::cell::RefCell::new(view),
            rev: std::cell::Cell::new(0),
            size: std::cell::Cell::new(None),
            pending_fit: std::cell::RefCell::new(None),
        }
    }
    pub fn size(&self) -> Option<[f64; 2]> {
        self.size.get()
    }
    /// Record the map size; applies a fit that was waiting for it.
    pub fn set_size(&self, size: [f64; 2]) {
        self.size.set(Some(size));
        self.update(|v| v.set_viewport_size(size));
        let pending = self.pending_fit.borrow_mut().take();
        if let Some(req) = pending {
            self.fit(req);
        }
    }
    /// Fit the view to `req`. When the map size is not known yet the request
    /// is kept (the latest wins) and applied by `set_size`. Returns whether
    /// it was applied now.
    pub fn fit(&self, req: FitRequest) -> bool {
        let Some(size) = self.size.get() else {
            *self.pending_fit.borrow_mut() = Some(req);
            return false;
        };
        let mut target = self.read(|v| v.clone());
        target.cancel_animations();
        target.fit_extent(
            &req.extent,
            size,
            &ol_core::view::FitOptions {
                padding: req.padding,
                max_zoom: req.max_zoom,
                min_resolution: None,
            },
        );
        let (c, r) = (target.center(), target.resolution());
        self.update(|v| {
            v.cancel_animations();
            if req.duration > 0.0 {
                v.animate(ol_core::view::AnimateOptions {
                    center: Some(c),
                    resolution: Some(r),
                    duration: req.duration,
                    ..Default::default()
                });
            } else {
                v.set_constrained(Some(c), Some(r), None);
            }
        });
        true
    }
    /// Read access. Do not call JS while the closure runs.
    pub fn read<R>(&self, f: impl FnOnce(&ol_core::view::View) -> R) -> R {
        f(&self.view.borrow())
    }
    /// Mutate the view and signal a change.
    pub fn update<R>(&self, f: impl FnOnce(&mut ol_core::view::View) -> R) -> R {
        let r = f(&mut self.view.borrow_mut());
        self.rev.set(self.rev.get() + 1);
        r
    }
    pub fn rev(&self) -> u64 {
        self.rev.get()
    }
    /// Like `update`, but the revision is bumped only when the view's
    /// center, resolution, rotation or animating state changed. Used for
    /// interaction dispatch and ticks, which mostly leave the view alone
    /// (no redraw per frame).
    pub fn update_if_changed<R>(&self, f: impl FnOnce(&mut ol_core::view::View) -> R) -> R {
        let snap = |v: &ol_core::view::View| {
            let c = v.center();
            [c[0], c[1], v.resolution(), v.rotation()]
        };
        let mut work = self.view.borrow().clone();
        let (before, was) = (snap(&work), work.is_animating());
        let r = f(&mut work);
        // A restarted animation can leave the snapshot equal; the new state
        // is always kept, only the redraw signal is conditional.
        if snap(&work) != before || work.is_animating() != was {
            self.rev.set(self.rev.get() + 1);
        }
        *self.view.borrow_mut() = work;
        r
    }
}

/// Features under a css `pixel`, topmost first, as `(feature, layer)`.
/// Layers are visited topmost first; `filter` selects layers; only visible
/// vector layers with a source take part. `tolerance_px` widens hits.
pub fn hit_layers(
    layers: &LayerSet,
    view: &ViewCell,
    pixel: [f64; 2],
    tolerance_px: f64,
    filter: &dyn Fn(&Rc<LayerCell>) -> bool,
) -> Vec<(Rc<FeatureCell>, Rc<LayerCell>)> {
    let Some(size) = view.size() else {
        return Vec::new();
    };
    let (coord, res, zoom) = view.read(|v| {
        (
            v.pixel_to_coordinate(pixel[0], pixel[1], size[0], size[1]),
            v.resolution(),
            v.zoom(),
        )
    });
    let mut out = Vec::new();
    for l in layers.ordered().into_iter().rev() {
        // Layers out of range or extent are not hit.
        if !l.in_view(res, zoom)
            || !crate::layer_limits::coord_in_extent(l.limits().extent.as_ref(), coord)
        {
            continue;
        }
        if *l.kind() == LayerKind::VectorTile && filter(&l) {
            let fs = crate::vector_tiles::hit_layer(l.uid(), coord, res, tolerance_px);
            out.extend(fs.into_iter().flatten().map(|f| (f, l.clone())));
            continue;
        }
        if *l.kind() != LayerKind::GeoJson || !l.props().visible || !filter(&l) {
            continue;
        }
        for f in l.hit(coord, res, tolerance_px) {
            out.push((f, l.clone()));
        }
    }
    out
}

/// Whether two projection codes denote equivalent projections (same code,
/// or aliases of the built-in 3857 / 4326).
pub fn same_projection(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    match (ol_proj::get(a), ol_proj::get(b)) {
        (Some(x), Some(y)) => ol_proj::equivalent(&x, &y),
        _ => false,
    }
}

/// Clamp to 0..=1; NaN becomes 1 (the JS default).
pub fn clamp_opacity(o: f64) -> f64 {
    if o.is_nan() {
        1.0
    } else {
        o.clamp(0.0, 1.0)
    }
}

/// Multiply the alpha of a straight RGBA color by `opacity`.
pub fn scale_alpha(mut c: [f32; 4], opacity: f64) -> [f32; 4] {
    c[3] *= clamp_opacity(opacity) as f32;
    c
}

/// Facade-side state of a layer, shared between the JS layer object and the
/// map that renders it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayerProps {
    pub visible: bool,
    pub opacity: f64,
}

impl Default for LayerProps {
    fn default() -> Self {
        Self {
            visible: true,
            opacity: 1.0,
        }
    }
}

/// Layer kind with its source settings.
#[derive(Clone, Debug, PartialEq)]
pub enum LayerKind {
    Xyz,
    GeoJson,
    /// Vector tile layer; state lives in `vector_tiles::entry(uid)`.
    VectorTile,
    /// `ol/layer/Image` (ImageWMS / ImageStatic): one image per layer.
    Image,
}

/// Layer state shared between a JS layer object and the map rendering it.
/// Setters bump a revision the frame loop polls.
pub struct LayerCell {
    uid: u32,
    kind: LayerKind,
    props: std::cell::Cell<LayerProps>,
    url: std::cell::RefCell<String>,
    max_zoom: std::cell::Cell<u32>,
    min_zoom: std::cell::Cell<u32>,
    tile_size: std::cell::Cell<u32>,
    /// Source `projection` code (None: the view projection).
    projection: RefCell<Option<String>>,
    /// Explicit `tileGrid` of the source (None: the projection default).
    custom_grid: RefCell<Option<ol_core::tilegrid::TileGrid>>,
    z_index: std::cell::Cell<i32>,
    attributions: std::cell::RefCell<String>,
    rev: std::cell::Cell<u64>,
    /// Vector layers: the source, style and the cached render features.
    source: RefCell<Option<Rc<SourceCell>>>,
    style: RefCell<StyleDef>,
    style_gen: std::cell::Cell<u64>,
    render: RefCell<LayerRender>,
    render_ver: std::cell::Cell<u64>,
    /// Selection style overrides (see `set_highlights`).
    highlights: RefCell<crate::vector::Highlights>,
    hl_gen: std::cell::Cell<u64>,
    /// `TileWMS` source of an Xyz-kind layer (url built per tile).
    wms: RefCell<Option<Rc<crate::wms::WmsTileCell>>>,
    /// Image source of an Image-kind layer.
    image: RefCell<Option<Rc<crate::image_layers::ImageSourceCell>>>,
    /// Layer options (limits, extent, background; see `layer_limits`).
    opts: RefCell<crate::layer_limits::LayerOpts>,
}

impl LayerCell {
    pub fn new(kind: LayerKind, props: LayerProps, url: String, max_zoom: u32) -> Self {
        static NEXT_LAYER_UID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
        Self {
            uid: NEXT_LAYER_UID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            kind,
            props: std::cell::Cell::new(LayerProps {
                visible: props.visible,
                opacity: clamp_opacity(props.opacity),
            }),
            url: std::cell::RefCell::new(url),
            max_zoom: std::cell::Cell::new(max_zoom),
            min_zoom: std::cell::Cell::new(0),
            tile_size: std::cell::Cell::new(256),
            projection: RefCell::new(None),
            custom_grid: RefCell::new(None),
            z_index: std::cell::Cell::new(0),
            attributions: std::cell::RefCell::new(String::new()),
            rev: std::cell::Cell::new(0),
            source: RefCell::new(None),
            style: RefCell::new(StyleDef::Static(crate::style_spec::default_style())),
            style_gen: std::cell::Cell::new(0),
            render: RefCell::new(LayerRender::default()),
            render_ver: std::cell::Cell::new(0),
            highlights: RefCell::new(Default::default()),
            hl_gen: std::cell::Cell::new(0),
            wms: RefCell::new(None),
            image: RefCell::new(None),
            opts: RefCell::new(Default::default()),
        }
    }
    /// A copy of the layer options.
    pub fn opts(&self) -> crate::layer_limits::LayerOpts {
        self.opts.borrow().clone()
    }
    /// Edit the layer options; the map re-syncs on the next frame.
    pub fn update_opts(&self, f: impl FnOnce(&mut crate::layer_limits::LayerOpts)) {
        f(&mut self.opts.borrow_mut());
        self.bump();
    }
    /// Limits and extent of the layer.
    pub fn limits(&self) -> crate::layer_limits::LayerLimits {
        self.opts.borrow().limits
    }
    /// `Layer.js` inView for the given view state.
    pub fn in_view(&self, resolution: f64, zoom: f64) -> bool {
        crate::layer_limits::in_view(self.props().visible, &self.limits(), resolution, zoom)
    }
    /// Draw options for the renderer at the given view and viewport.
    pub fn clip_for(
        &self,
        view: &ol_core::view::View,
        css: [f64; 2],
        fb: [u32; 2],
    ) -> ol_render::LayerClip {
        let o = self.opts();
        let res = view.resolution();
        let mut c = ol_render::LayerClip {
            hidden: !crate::layer_limits::in_view(
                self.props().visible,
                &o.limits,
                res,
                view.zoom(),
            ),
            ..Default::default()
        };
        if let Some(e) = o.limits.extent {
            c.extent = Some(e);
            // The renderer's clip matrix maps one map resolution unit to one
            // framebuffer pixel (it is built from the framebuffer size), so
            // the scissor uses the framebuffer as the viewport.
            let fbf = [fb[0] as f64, fb[1] as f64];
            let _ = css;
            c.scissor = crate::layer_limits::scissor_rect(view, &e, fbf, fb);
            c.hidden |= c.scissor.is_none();
        }
        if matches!(
            self.kind,
            LayerKind::Xyz | LayerKind::VectorTile | LayerKind::GeoJson
        ) {
            c.background = o.background.resolve(res);
        }
        c
    }
    /// The `TileWMS` source of this tile layer, if it has one.
    pub fn wms(&self) -> Option<Rc<crate::wms::WmsTileCell>> {
        self.wms.borrow().clone()
    }
    pub fn set_wms(&self, s: Option<Rc<crate::wms::WmsTileCell>>) {
        // Keep `rev` monotonic when the old source's own revision goes away.
        let old = self.rev() - self.rev.get();
        *self.wms.borrow_mut() = s;
        self.rev.set(self.rev.get() + old + 1);
    }
    /// The image source of this image layer, if it has one.
    pub fn image(&self) -> Option<Rc<crate::image_layers::ImageSourceCell>> {
        self.image.borrow().clone()
    }
    pub fn set_image(&self, s: Option<Rc<crate::image_layers::ImageSourceCell>>) {
        let old = self.rev() - self.rev.get();
        *self.image.borrow_mut() = s;
        self.rev.set(self.rev.get() + old + 1);
    }
    /// Load events and url function of the layer's WMS / image source.
    pub fn hooks(&self) -> Option<Rc<crate::load_events::SourceHooks>> {
        if let Some(w) = self.wms.borrow().as_ref() {
            return Some(w.hooks().clone());
        }
        self.image.borrow().as_ref().map(|i| i.hooks().clone())
    }
    /// Replace the per-feature style overrides applied at render time (the
    /// selection style). Feature styles are not touched; the cache is
    /// invalidated through a generation counter. Returns whether the set
    /// of overridden uids or a style changed (`changed` forces it).
    pub fn set_highlights(&self, h: crate::vector::Highlights, changed: bool) {
        let same_keys = {
            let cur = self.highlights.borrow();
            if cur.is_empty() && h.is_empty() {
                return;
            }
            cur.len() == h.len() && h.keys().all(|k| cur.contains_key(k))
        };
        if same_keys && !changed {
            return;
        }
        *self.highlights.borrow_mut() = h;
        self.hl_gen.set(self.hl_gen.get() + 1);
    }
    pub fn highlight_gen(&self) -> u64 {
        self.hl_gen.get()
    }
    pub fn source(&self) -> Option<Rc<SourceCell>> {
        self.source.borrow().clone()
    }
    pub fn set_source(&self, s: Option<Rc<SourceCell>>) {
        *self.source.borrow_mut() = s;
        self.bump();
    }
    pub fn style(&self) -> StyleDef {
        self.style.borrow().clone()
    }
    /// Replace the layer style; all features are re-styled.
    pub fn set_style(&self, s: StyleDef) {
        *self.style.borrow_mut() = s;
        self.style_gen.set(self.style_gen.get() + 1);
        self.bump();
    }
    /// Whether the render features are stale for `resolution` (source
    /// revision, style, or resolution with a style function).
    pub fn needs_refresh(&self, resolution: f64) -> bool {
        let src = self.source();
        self.render.borrow().needs_update_hl(
            src.as_deref(),
            self.style_gen.get(),
            resolution,
            self.hl_gen.get(),
        )
    }
    /// Re-evaluate styles when stale; returns whether anything was
    /// recomputed. JS style functions run here with no cell borrowed.
    pub fn refresh(&self, resolution: f64) -> bool {
        let Some(src) = self.source() else {
            let changed = self.render.borrow().needs_update(None, 0, resolution);
            if changed {
                *self.render.borrow_mut() = LayerRender::default();
                self.render_ver.set(self.render_ver.get() + 1);
            }
            return changed;
        };
        if !self.needs_refresh(resolution) {
            return false;
        }
        let mut lr = std::mem::take(&mut *self.render.borrow_mut());
        let style = self.style();
        let hl = self.highlights.borrow().clone();
        lr.update_hl(
            &src,
            &style,
            self.style_gen.get(),
            resolution,
            &hl,
            self.hl_gen.get(),
        );
        *self.render.borrow_mut() = lr;
        self.render_ver.set(self.render_ver.get() + 1);
        true
    }
    /// Counts recomputations of the render features; the frame loop pushes
    /// a layer to the renderer when this differs from what it last pushed
    /// (hit tests may refresh a layer between frames).
    pub fn render_version(&self) -> u64 {
        self.render_ver.get()
    }
    /// Data for `Renderer::set_vector_layers` from the current cache.
    pub fn render_data(&self) -> ol_render::VectorLayerData {
        ol_render::VectorLayerData {
            features: self.render.borrow().features.clone(),
            opacity: self.props().opacity as f32,
        }
    }
    /// Process-unique layer id (the `layer` of edit-interaction hits).
    pub fn uid(&self) -> u32 {
        self.uid
    }
    /// Features hit at `coord` (topmost first); refreshes styles first.
    pub fn hit(&self, coord: [f64; 2], resolution: f64, tolerance_px: f64) -> Vec<Rc<FeatureCell>> {
        let Some(src) = self.source() else {
            return Vec::new();
        };
        self.hit_uids(coord, resolution, tolerance_px)
            .into_iter()
            .map(|u| src.cell(u))
            .collect()
    }
    /// Source uids hit at `coord` (topmost first); refreshes styles first.
    pub fn hit_uids(&self, coord: [f64; 2], resolution: f64, tolerance_px: f64) -> Vec<u64> {
        let Some(src) = self.source() else {
            return Vec::new();
        };
        self.refresh(resolution);
        self.render
            .borrow()
            .hit(&src, coord, resolution, tolerance_px)
    }
    /// Attribution text (HTML) of the layer's source; empty for none.
    pub fn attributions(&self) -> String {
        self.attributions.borrow().clone()
    }
    pub fn set_attributions(&self, a: &str) {
        if *self.attributions.borrow() != a {
            *self.attributions.borrow_mut() = a.to_string();
            self.bump();
        }
    }
    fn bump(&self) {
        self.rev.set(self.rev.get() + 1);
    }
    pub fn kind(&self) -> &LayerKind {
        &self.kind
    }
    pub fn url(&self) -> String {
        self.url.borrow().clone()
    }
    /// Change the source url (XYZ template or GeoJSON url).
    pub fn set_url(&self, u: &str) {
        if *self.url.borrow() != u {
            *self.url.borrow_mut() = u.to_string();
            self.bump();
        }
    }
    pub fn max_zoom(&self) -> u32 {
        self.max_zoom.get()
    }
    pub fn min_zoom(&self) -> u32 {
        self.min_zoom.get()
    }
    pub fn tile_size(&self) -> u32 {
        self.tile_size.get()
    }
    /// XYZ grid options (`minZoom`, `maxZoom`, square `tileSize`).
    pub fn set_tile_options(&self, min_zoom: u32, max_zoom: u32, tile_size: u32) {
        self.max_zoom.set(max_zoom);
        self.min_zoom.set(min_zoom.min(max_zoom));
        self.tile_size.set(tile_size.max(1));
        self.bump();
    }
    /// The tile grid described by this layer's options, in the default
    /// EPSG:3857 projection.
    pub fn tile_grid(&self) -> ol_core::tilegrid::TileGrid {
        self.tile_grid_for(&ol_core::view::ViewProjection::web_mercator())
    }
    /// Source projection code, or None when it follows the view.
    pub fn projection_code(&self) -> Option<String> {
        self.projection.borrow().clone()
    }
    pub fn set_projection_code(&self, code: Option<String>) {
        if *self.projection.borrow() != code {
            *self.projection.borrow_mut() = code;
            self.bump();
        }
    }
    /// An explicit grid (`tileGrid` option) replacing the default one.
    pub fn set_custom_grid(&self, g: Option<ol_core::tilegrid::TileGrid>) {
        *self.custom_grid.borrow_mut() = g;
        self.bump();
    }
    pub fn custom_grid(&self) -> Option<ol_core::tilegrid::TileGrid> {
        self.custom_grid.borrow().clone()
    }
    /// The grid for a map whose view is in `view_proj`: the explicit grid,
    /// else the default grid of the projection extent (`createXYZ`).
    pub fn tile_grid_for(
        &self,
        view_proj: &ol_core::view::ViewProjection,
    ) -> ol_core::tilegrid::TileGrid {
        if let Some(g) = self.custom_grid.borrow().as_ref() {
            return g.clone();
        }
        let ext = view_proj.extent.unwrap_or(ol_core::tilegrid::WORLD_EXTENT);
        ol_core::tilegrid::TileGrid::for_extent(
            ext,
            self.max_zoom.get(),
            self.min_zoom.get(),
            self.tile_size.get(),
        )
    }
    /// Error text when this layer's projection differs from the view's
    /// (layers are not reprojected).
    pub fn projection_mismatch(&self, view_code: &str) -> Option<String> {
        match self.projection.borrow().as_deref() {
            Some(p) if !same_projection(p, view_code) => Some(format!(
                "layer projection {p} differs from view projection {view_code}: \
                 reprojection is not supported"
            )),
            _ => None,
        }
    }
    pub fn z_index(&self) -> i32 {
        self.z_index.get()
    }
    pub fn set_z_index(&self, z: i32) {
        self.z_index.set(z);
        self.bump();
    }
    pub fn props(&self) -> LayerProps {
        self.props.get()
    }
    pub fn set_visible(&self, v: bool) {
        let mut p = self.props.get();
        p.visible = v;
        self.props.set(p);
        self.bump();
    }
    pub fn set_opacity(&self, o: f64) {
        let mut p = self.props.get();
        p.opacity = clamp_opacity(o);
        self.props.set(p);
        self.bump();
    }
    pub fn rev(&self) -> u64 {
        // Source revisions are part of the layer's: a param or url change
        // of a shared source makes the map re-sync its layers.
        let w = self
            .wms
            .borrow()
            .as_ref()
            .map_or(0, |w| w.rev() + w.hooks().rev());
        let i = self
            .image
            .borrow()
            .as_ref()
            .map_or(0, |i| i.rev() + i.hooks().rev());
        self.rev.get() + w + i
    }
}

/// The ordered layer list of a map (insertion order, like `map.getLayers()`).
/// Drawing order is by z-index, ties keeping insertion order.
#[derive(Default)]
pub struct LayerSet {
    layers: std::cell::RefCell<Vec<std::rc::Rc<LayerCell>>>,
    rev: std::cell::Cell<u64>,
}

impl LayerSet {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn len(&self) -> usize {
        self.layers.borrow().len()
    }
    pub fn is_empty(&self) -> bool {
        self.layers.borrow().is_empty()
    }
    pub fn get(&self, i: usize) -> Option<std::rc::Rc<LayerCell>> {
        self.layers.borrow().get(i).cloned()
    }
    pub fn position(&self, c: &std::rc::Rc<LayerCell>) -> Option<usize> {
        self.layers
            .borrow()
            .iter()
            .position(|l| std::rc::Rc::ptr_eq(l, c))
    }
    /// The layer with `LayerCell::uid` `uid`.
    pub fn by_uid(&self, uid: u32) -> Option<std::rc::Rc<LayerCell>> {
        self.layers
            .borrow()
            .iter()
            .find(|l| l.uid() == uid)
            .cloned()
    }
    /// Insert at `index` (clamped to the length); false if already present.
    pub fn insert(&self, index: usize, c: std::rc::Rc<LayerCell>) -> bool {
        if self.position(&c).is_some() {
            return false;
        }
        let mut l = self.layers.borrow_mut();
        let i = index.min(l.len());
        l.insert(i, c);
        self.rev.set(self.rev.get() + 1);
        true
    }
    pub fn push(&self, c: std::rc::Rc<LayerCell>) -> bool {
        self.insert(usize::MAX, c)
    }
    pub fn remove_at(&self, i: usize) -> Option<std::rc::Rc<LayerCell>> {
        let mut l = self.layers.borrow_mut();
        if i >= l.len() {
            return None;
        }
        self.rev.set(self.rev.get() + 1);
        Some(l.remove(i))
    }
    pub fn remove(&self, c: &std::rc::Rc<LayerCell>) -> bool {
        match self.position(c) {
            Some(i) => self.remove_at(i).is_some(),
            None => false,
        }
    }
    /// Layers in drawing order (bottom first).
    pub fn ordered(&self) -> Vec<std::rc::Rc<LayerCell>> {
        let mut v = self.layers.borrow().clone();
        v.sort_by_key(|l| l.z_index());
        v
    }
    /// Changes whenever the list or any layer in it changes.
    pub fn signature(&self) -> u64 {
        self.layers.borrow().iter().fold(self.rev.get(), |a, l| {
            a.wrapping_mul(31).wrapping_add(l.rev() + 1)
        })
    }
    /// The layer whose tiles are drawn: the topmost visible XYZ layer.
    pub fn active_tile_layer(&self) -> Option<std::rc::Rc<LayerCell>> {
        self.ordered()
            .into_iter()
            .rev()
            .find(|l| *l.kind() == LayerKind::Xyz && l.props().visible)
    }
}

type ListenerEntry<F> = (u32, MapEventType, F, bool);

/// Event listeners with keys and one-shot support.
pub struct ListenerSet<F> {
    items: Vec<ListenerEntry<F>>,
    next: u32,
}

impl<F> Default for ListenerSet<F> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            next: 1,
        }
    }
}

impl<F: Clone + PartialEq> ListenerSet<F> {
    pub fn add(&mut self, t: MapEventType, f: F, once: bool) -> u32 {
        let k = self.next;
        self.next += 1;
        self.items.push((k, t, f, once));
        k
    }
    pub fn remove_key(&mut self, key: u32) -> bool {
        let n = self.items.len();
        self.items.retain(|e| e.0 != key);
        self.items.len() != n
    }
    /// Remove the first registration of `f` for `t`.
    pub fn remove_fn(&mut self, t: MapEventType, f: &F) -> bool {
        match self.items.iter().position(|e| e.1 == t && e.2 == *f) {
            Some(i) => {
                self.items.remove(i);
                true
            }
            None => false,
        }
    }
    /// Listeners to call for `t`; one-shot ones are removed.
    pub fn take_for(&mut self, t: MapEventType) -> Vec<F> {
        let fs = self
            .items
            .iter()
            .filter(|e| e.1 == t)
            .map(|e| e.2.clone())
            .collect();
        self.items.retain(|e| !(e.1 == t && e.3));
        fs
    }
    pub fn clear(&mut self) {
        self.items.clear();
    }
}

/// Result of feeding one frame to a `MoveTracker`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveChange {
    Nothing,
    Start,
    End,
}

/// Derives `movestart` / `moveend` from per-frame view snapshots
/// `[center x, center y, resolution, rotation]`. A move ends on the first
/// frame where the view is unchanged and nothing keeps it busy (drag or
/// running animation).
#[derive(Default, Debug)]
pub struct MoveTracker {
    last: Option<[f64; 4]>,
    moving: bool,
}

impl MoveTracker {
    pub fn update(&mut self, cur: [f64; 4], busy: bool) -> MoveChange {
        let changed = self.last.is_some_and(|l| l != cur);
        self.last = Some(cur);
        if changed && !self.moving {
            self.moving = true;
            MoveChange::Start
        } else if !changed && !busy && self.moving {
            self.moving = false;
            MoveChange::End
        } else {
            MoveChange::Nothing
        }
    }
}

/// Milliseconds a click waits for a second one before it is a `singleclick`.
pub const SINGLE_CLICK_DELAY_MS: f64 = 250.0;

/// Derives `singleclick` from `click`: a click is reported once
/// `SINGLE_CLICK_DELAY_MS` passed without a second click.
#[derive(Default, Debug)]
pub struct SingleClickTracker {
    pending: Option<(f64, [f64; 2])>,
}

impl SingleClickTracker {
    /// A click at `pixel` at time `now` (ms). A click within the delay of
    /// a pending one cancels it (double click) and is itself dropped.
    pub fn click(&mut self, now: f64, pixel: [f64; 2]) {
        self.pending = match self.pending {
            Some((t, _)) if now - t < SINGLE_CLICK_DELAY_MS => None,
            _ => Some((now, pixel)),
        };
    }
    /// The DOM `dblclick` arrived: nothing is pending any more.
    pub fn cancel(&mut self) {
        self.pending = None;
    }
    /// The pixel of a click whose delay has elapsed at `now`.
    pub fn due(&mut self, now: f64) -> Option<[f64; 2]> {
        match self.pending {
            Some((t, p)) if now - t >= SINGLE_CLICK_DELAY_MS => {
                self.pending = None;
                Some(p)
            }
            _ => None,
        }
    }
}

/// Edge of a `loading` flag: `loadstart` / `loadend`.
#[derive(Default, Debug)]
pub struct LoadTracker {
    loading: bool,
}

impl LoadTracker {
    pub fn update(&mut self, loading: bool) -> Option<MapEventType> {
        if loading == self.loading {
            return None;
        }
        self.loading = loading;
        Some(if loading {
            MapEventType::LoadStart
        } else {
            MapEventType::LoadEnd
        })
    }
}

/// `rendercomplete`: fires once on the first frame after a render where
/// nothing is busy (no animation, drag, pending tile or overlay re-raster).
/// This approximates OpenLayers, which also waits for sources to be ready.
#[derive(Default, Debug)]
pub struct RenderCompleteTracker {
    armed: bool,
}

impl RenderCompleteTracker {
    pub fn frame(&mut self, rendered: bool, busy: bool) -> bool {
        if rendered {
            self.armed = true;
        }
        if self.armed && !busy {
            self.armed = false;
            return true;
        }
        false
    }
}

/// DOM modifier flags as interaction modifiers.
pub fn modifiers(alt: bool, shift: bool, ctrl: bool, meta: bool) -> Modifiers {
    Modifiers {
        alt,
        shift,
        ctrl,
        meta,
    }
}

/// `WheelEvent.deltaMode` (0 pixel, 1 line, 2 page); unknown is pixel.
pub fn wheel_mode(delta_mode: u32) -> WheelMode {
    match delta_mode {
        1 => WheelMode::Line,
        2 => WheelMode::Page,
        _ => WheelMode::Pixel,
    }
}

/// Button that changed for a pointer event. `button` is -1 on moves; then
/// the `buttons` bit mask is used (1 left, 2 right, 4 middle). No button
/// pressed maps to 0 (main).
pub fn pointer_button(button: i32, buttons: u32) -> i32 {
    if button >= 0 {
        return button;
    }
    if buttons & 1 != 0 {
        0
    } else if buttons & 4 != 0 {
        1
    } else if buttons & 2 != 0 {
        2
    } else {
        0
    }
}

/// Position relative to the element whose bounding rect origin is `origin`.
pub fn relative_pos(client: [f64; 2], origin: [f64; 2]) -> [f64; 2] {
    [client[0] - origin[0], client[1] - origin[1]]
}

/// Event time in ms: `event.timeStamp`, or `fallback` (performance.now)
/// when it is missing (0, negative or not finite).
pub fn event_time(time_stamp: f64, fallback: f64) -> f64 {
    if time_stamp.is_finite() && time_stamp > 0.0 {
        time_stamp
    } else {
        fallback
    }
}

/// Whether a key event target takes text input.
pub fn is_editable_target(tag: &str, content_editable: bool) -> bool {
    content_editable
        || ["input", "textarea", "select"]
            .iter()
            .any(|t| tag.eq_ignore_ascii_case(t))
}

/// A DOM pointer event as plain data.
#[derive(Clone, Debug)]
pub struct DomPointer {
    pub id: i32,
    pub pointer_type: String,
    pub is_primary: bool,
    pub button: i32,
    pub buttons: u32,
    pub client: [f64; 2],
    pub mods: Modifiers,
    pub time: f64,
}

/// Translate a DOM pointer event; `origin` is the element's client origin.
pub fn pointer_event(p: &DomPointer, origin: [f64; 2]) -> PointerEvent {
    PointerEvent {
        id: p.id as i64,
        pos: relative_pos(p.client, origin),
        time: p.time,
        button: pointer_button(p.button, p.buttons),
        is_primary: p.is_primary,
        is_mouse: p.pointer_type == "mouse",
        mods: p.mods,
    }
}

/// Kind of an interaction, for the JS wrapper class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InteractionKind {
    DragPan,
    MouseWheelZoom,
    DoubleClickZoom,
    PinchZoom,
    PinchRotate,
    KeyboardPan,
    KeyboardZoom,
    DragRotate,
    DragZoom,
    Select,
    Translate,
    Draw,
    Modify,
    Snap,
}

fn kind_of(i: &dyn Interaction) -> Option<InteractionKind> {
    let a = i.as_any();
    Some(if a.is::<DragPan>() {
        InteractionKind::DragPan
    } else if a.is::<MouseWheelZoom>() {
        InteractionKind::MouseWheelZoom
    } else if a.is::<DoubleClickZoom>() {
        InteractionKind::DoubleClickZoom
    } else if a.is::<PinchZoom>() {
        InteractionKind::PinchZoom
    } else if a.is::<PinchRotate>() {
        InteractionKind::PinchRotate
    } else if a.is::<KeyboardPan>() {
        InteractionKind::KeyboardPan
    } else if a.is::<KeyboardZoom>() {
        InteractionKind::KeyboardZoom
    } else if a.is::<DragRotate>() {
        InteractionKind::DragRotate
    } else if a.is::<DragZoom>() {
        InteractionKind::DragZoom
    } else {
        return None;
    })
}

/// An interaction shared between a JS object and the map using it.
pub struct InteractionCell {
    id: u32,
    kind: InteractionKind,
    inner: RefCell<Box<dyn Interaction>>,
    edit: Option<Rc<dyn EditHandle>>,
}

impl InteractionCell {
    pub fn new(id: u32, kind: InteractionKind, i: Box<dyn Interaction>) -> Self {
        Self {
            id,
            kind,
            inner: RefCell::new(i),
            edit: None,
        }
    }
    /// An editing interaction: `handle` is attached to the map's
    /// [`EditEnv`] while the cell is in a set.
    pub fn new_edit(
        id: u32,
        kind: InteractionKind,
        i: Box<dyn Interaction>,
        handle: Rc<dyn EditHandle>,
    ) -> Self {
        Self {
            edit: Some(handle),
            ..Self::new(id, kind, i)
        }
    }
    pub fn edit_handle(&self) -> Option<Rc<dyn EditHandle>> {
        self.edit.clone()
    }
    pub fn id(&self) -> u32 {
        self.id
    }
    pub fn kind(&self) -> InteractionKind {
        self.kind
    }
    pub fn is_active(&self) -> bool {
        self.inner.borrow().is_active()
    }
    pub fn set_active(&self, a: bool) {
        self.inner.borrow_mut().set_active(a);
    }
    /// Run `f` on the concrete interaction (e.g. `MouseWheelZoom`).
    pub fn with<T: 'static, R>(&self, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        self.inner
            .borrow_mut()
            .as_any_mut()
            .downcast_mut::<T>()
            .map(f)
    }
}

/// Adapter putting a shared cell into the core collection.
struct Shared(Rc<InteractionCell>);

impl Interaction for Shared {
    fn is_active(&self) -> bool {
        self.0.is_active()
    }
    fn set_active(&mut self, active: bool) {
        self.0.set_active(active);
    }
    fn handle_event(&mut self, ev: &InputEvent, ctx: &mut Ctx) -> Flow {
        self.0.inner.borrow_mut().handle_event(ev, ctx)
    }
    fn tick(&mut self, now: f64, view: &mut View, size: Size) {
        self.0.inner.borrow_mut().tick(now, view, size);
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// The ordered interaction list of a map (`map.getInteractions()`): the
/// core dispatcher plus the shared cells it runs, in the same order.
pub struct InteractionSet {
    core: RefCell<Interactions>,
    cells: RefCell<Vec<Rc<InteractionCell>>>,
    env: Rc<EditEnv>,
}

impl Default for InteractionSet {
    fn default() -> Self {
        Self {
            core: RefCell::new(Interactions::new()),
            cells: RefCell::new(Vec::new()),
            env: EditEnv::new(),
        }
    }
}

impl InteractionSet {
    pub fn new() -> Self {
        Self::default()
    }
    /// The OpenLayers default set; `next_id` allocates cell ids.
    pub fn defaults(next_id: impl FnMut() -> u32) -> Self {
        Self::with_defaults(&DefaultOptions::default(), next_id)
    }
    /// `defaults(options)`: the default set minus the disabled entries.
    pub fn with_defaults(o: &DefaultOptions, mut next_id: impl FnMut() -> u32) -> Self {
        let s = Self::new();
        for i in default_interactions_with(o).into_vec() {
            if let Some(kind) = kind_of(i.as_ref()) {
                s.push(Rc::new(InteractionCell::new(next_id(), kind, i)));
            }
        }
        s
    }
    pub fn len(&self) -> usize {
        self.cells.borrow().len()
    }
    pub fn is_empty(&self) -> bool {
        self.cells.borrow().is_empty()
    }
    pub fn get(&self, i: usize) -> Option<Rc<InteractionCell>> {
        self.cells.borrow().get(i).cloned()
    }
    pub fn position(&self, c: &Rc<InteractionCell>) -> Option<usize> {
        self.cells.borrow().iter().position(|x| Rc::ptr_eq(x, c))
    }
    /// Insert at `index` (clamped); false if already present.
    pub fn insert(&self, index: usize, c: Rc<InteractionCell>) -> bool {
        if self.position(&c).is_some() {
            return false;
        }
        let at = index.min(self.len());
        self.core
            .borrow_mut()
            .insert(at, Box::new(Shared(c.clone())));
        if let Some(h) = c.edit_handle() {
            self.env.attach_handle(h);
        }
        self.cells.borrow_mut().insert(at, c);
        true
    }
    pub fn push(&self, c: Rc<InteractionCell>) -> bool {
        self.insert(usize::MAX, c)
    }
    pub fn remove_at(&self, i: usize) -> Option<Rc<InteractionCell>> {
        if i >= self.len() {
            return None;
        }
        self.core.borrow_mut().remove(i);
        let c = self.cells.borrow_mut().remove(i);
        if let Some(h) = c.edit_handle() {
            self.env.detach_handle(&h);
        }
        Some(c)
    }
    pub fn remove(&self, c: &Rc<InteractionCell>) -> bool {
        match self.position(c) {
            Some(i) => self.remove_at(i).is_some(),
            None => false,
        }
    }
    /// Number of pointers currently pressed.
    pub fn pointer_count(&self) -> usize {
        self.core.borrow().pointers().len()
    }
    /// Dispatch to the active interactions; true if one stopped propagation.
    /// Callbacks of editing interactions are queued; call `run_deferred`
    /// afterwards with no borrow held.
    pub fn handle_event(&self, ev: &InputEvent, view: &mut View, size: Size) -> bool {
        self.core.borrow_mut().handle_event(ev, view, size)
    }
    /// Fire elapsed interaction timeouts.
    pub fn tick(&self, now: f64, view: &mut View, size: Size) {
        self.core.borrow_mut().tick(now, view, size);
    }
    /// The shared state of the editing interactions in this set.
    pub fn edit_env(&self) -> &Rc<EditEnv> {
        &self.env
    }
    /// The layers editing interactions hit-test and edit.
    pub fn set_layers(&self, layers: Rc<LayerSet>) {
        self.env.set_layers(Some(layers));
    }
    /// A pointer was cancelled: abort drags and drawings.
    pub fn cancel_pointer(&self) {
        self.env.cancel();
    }
    /// Apply selection styles; call once per frame before drawing.
    pub fn sync_edit(&self) {
        self.env.sync();
    }
    /// Run queued interaction callbacks (JS listeners).
    pub fn run_deferred(&self) {
        self.env.run_deferred();
    }
    pub fn cursor(&self) -> Cursor {
        self.env.cursor()
    }
}

/// A pointer press/release pair is a click when it moved at most 5 css px.
pub fn is_click(down: (f64, f64), up: (f64, f64)) -> bool {
    (up.0 - down.0).hypot(up.1 - down.1) <= 5.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_names_roundtrip() {
        for t in [
            MapEventType::MoveStart,
            MapEventType::MoveEnd,
            MapEventType::Click,
            MapEventType::PointerMove,
            MapEventType::PostRender,
            MapEventType::SingleClick,
            MapEventType::DblClick,
            MapEventType::PointerDrag,
            MapEventType::RenderComplete,
            MapEventType::LoadStart,
            MapEventType::LoadEnd,
        ] {
            assert_eq!(MapEventType::from_name(t.name()), Some(t));
        }
        assert_eq!(MapEventType::from_name("nope"), None);
    }

    #[test]
    fn opacity() {
        assert_eq!(clamp_opacity(2.0), 1.0);
        assert_eq!(clamp_opacity(-1.0), 0.0);
        assert_eq!(clamp_opacity(f64::NAN), 1.0);
        assert_eq!(scale_alpha([0.1, 0.2, 0.3, 0.8], 0.5)[3], 0.4);
    }

    #[test]
    fn move_tracker() {
        let mut t = MoveTracker::default();
        let a = [0.0, 0.0, 1.0, 0.0];
        let b = [1.0, 0.0, 1.0, 0.0];
        assert_eq!(t.update(a, false), MoveChange::Nothing);
        assert_eq!(t.update(b, false), MoveChange::Start);
        assert_eq!(t.update([2.0, 0.0, 1.0, 0.0], false), MoveChange::Nothing);
        assert_eq!(t.update([2.0, 0.0, 1.0, 0.0], true), MoveChange::Nothing);
        assert_eq!(t.update([2.0, 0.0, 1.0, 0.0], false), MoveChange::End);
        assert_eq!(t.update([2.0, 0.0, 1.0, 0.0], false), MoveChange::Nothing);
    }

    #[test]
    fn view_cell_revision() {
        let c = ViewCell::new(ol_core::view::View::default());
        assert_eq!(c.rev(), 0);
        c.update(|v| v.set_zoom(3.0));
        assert_eq!(c.rev(), 1);
        assert!((c.read(|v| v.zoom()) - 3.0).abs() < 1e-9);
        assert_eq!(c.rev(), 1);
    }

    #[test]
    fn layer_cell() {
        let c = LayerCell::new(
            LayerKind::GeoJson,
            LayerProps::default(),
            "a.json".into(),
            0,
        );
        c.set_opacity(3.0);
        c.set_visible(false);
        assert_eq!(
            c.props(),
            LayerProps {
                visible: false,
                opacity: 1.0
            }
        );
        assert_eq!(c.rev(), 2);
        c.set_url("a.json");
        assert_eq!(c.rev(), 2);
        c.set_url("b.json");
        c.set_z_index(4);
        assert_eq!(
            (c.url(), c.z_index(), c.rev()),
            ("b.json".to_string(), 4, 4)
        );
    }

    #[test]
    fn layer_attributions() {
        let c = LayerCell::new(LayerKind::Xyz, LayerProps::default(), String::new(), 19);
        assert_eq!(c.attributions(), "");
        c.set_attributions("&copy; OSM");
        c.set_attributions("&copy; OSM");
        assert_eq!((c.attributions().as_str(), c.rev()), ("&copy; OSM", 1));
    }

    fn cell(kind: LayerKind, z: i32) -> std::rc::Rc<LayerCell> {
        let c = LayerCell::new(kind, LayerProps::default(), String::new(), 19);
        c.set_z_index(z);
        std::rc::Rc::new(c)
    }

    #[test]
    fn layer_set_order_and_active_tile() {
        let s = LayerSet::new();
        let (a, b, v) = (
            cell(LayerKind::Xyz, 0),
            cell(LayerKind::Xyz, 0),
            cell(LayerKind::GeoJson, 0),
        );
        assert!(s.push(a.clone()) && s.push(v.clone()) && s.push(b.clone()));
        assert!(!s.push(a.clone()));
        assert_eq!(s.len(), 3);
        // ties keep insertion order; topmost visible tile layer is active
        assert!(std::rc::Rc::ptr_eq(&s.active_tile_layer().unwrap(), &b));
        b.set_visible(false);
        assert!(std::rc::Rc::ptr_eq(&s.active_tile_layer().unwrap(), &a));
        a.set_z_index(5);
        b.set_visible(true);
        let o = s.ordered();
        assert!(std::rc::Rc::ptr_eq(&o[2], &a));
        assert!(std::rc::Rc::ptr_eq(&s.get(0).unwrap(), &a));
        let sig = s.signature();
        assert!(s.remove(&a));
        assert!(!s.remove(&a));
        assert_ne!(sig, s.signature());
        assert_eq!(s.position(&b), Some(1));
        assert!(s.insert(0, a.clone()));
        assert_eq!(s.position(&a), Some(0));
        assert!(s.remove_at(9).is_none());
    }

    #[test]
    fn tile_options_build_grid() {
        let c = LayerCell::new(
            LayerKind::Xyz,
            LayerProps {
                visible: true,
                opacity: 1.0,
            },
            String::new(),
            12,
        );
        let g = c.tile_grid();
        assert_eq!((g.min_zoom, g.max_zoom, g.tile_size), (0, 12, 256));
        c.set_tile_options(3, 14, 512);
        let g = c.tile_grid();
        assert_eq!((g.min_zoom, g.max_zoom, g.tile_size), (3, 14, 512));
        assert!((g.resolution(0) - 156543.03392804097 / 2.0).abs() < 1e-6);
    }

    #[test]
    fn layer_grid_follows_view_projection_and_flags_mismatch() {
        let c = LayerCell::new(LayerKind::Xyz, LayerProps::default(), String::new(), 5);
        let p4326 = ol_core::view::ViewProjection {
            code: "EPSG:4326".into(),
            extent: Some([-180.0, -90.0, 180.0, 90.0]),
            meters_per_unit: 111319.49079327357,
            global: true,
            wrap_x: true,
        };
        let g = c.tile_grid_for(&p4326);
        assert_eq!(g.origin(), [-180.0, 90.0]);
        assert!((g.resolution(0) - 360.0 / 256.0).abs() < 1e-12);
        assert!(c.projection_mismatch("EPSG:4326").is_none());
        c.set_projection_code(Some("EPSG:3857".into()));
        assert!(c.projection_mismatch("EPSG:900913").is_none());
        let m = c.projection_mismatch("EPSG:4326").unwrap();
        assert!(m.contains("reprojection is not supported"));
        c.set_custom_grid(Some(ol_core::tilegrid::TileGrid::with_origin(
            [0.0, 100.0],
            None,
            10,
            vec![1.0, 0.5],
            0,
        )));
        assert_eq!(c.tile_grid_for(&p4326).origin(), [0.0, 100.0]);
    }

    #[test]
    fn single_click_waits_and_double_cancels() {
        let mut t = SingleClickTracker::default();
        t.click(1000.0, [1.0, 2.0]);
        assert_eq!(t.due(1100.0), None);
        assert_eq!(t.due(1250.0), Some([1.0, 2.0]));
        assert_eq!(t.due(1300.0), None);
        t.click(2000.0, [1.0, 1.0]);
        t.click(2100.0, [1.0, 1.0]);
        assert_eq!(t.due(2500.0), None);
        t.click(3000.0, [3.0, 3.0]);
        t.cancel();
        assert_eq!(t.due(4000.0), None);
    }

    #[test]
    fn load_and_render_complete_trackers() {
        let mut l = LoadTracker::default();
        assert_eq!(l.update(false), None);
        assert_eq!(l.update(true), Some(MapEventType::LoadStart));
        assert_eq!(l.update(true), None);
        assert_eq!(l.update(false), Some(MapEventType::LoadEnd));
        let mut r = RenderCompleteTracker::default();
        assert!(!r.frame(false, false));
        assert!(!r.frame(true, true));
        assert!(!r.frame(false, true));
        assert!(r.frame(false, false));
        assert!(!r.frame(false, false));
        assert!(r.frame(true, false));
    }

    #[test]
    fn listener_set_keys_and_once() {
        let mut l: ListenerSet<i32> = ListenerSet::default();
        let k1 = l.add(MapEventType::Click, 1, false);
        let k2 = l.add(MapEventType::Click, 2, true);
        l.add(MapEventType::MoveEnd, 3, false);
        assert_eq!(l.take_for(MapEventType::Click), vec![1, 2]);
        assert_eq!(l.take_for(MapEventType::Click), vec![1]);
        assert!(!l.remove_key(k2));
        assert!(l.remove_key(k1));
        assert!(!l.remove_fn(MapEventType::Click, &3));
        assert!(l.remove_fn(MapEventType::MoveEnd, &3));
        assert!(l.take_for(MapEventType::MoveEnd).is_empty());
    }

    #[test]
    fn view_cell_fit_pending_and_animated() {
        let c = ViewCell::new(ol_core::view::View::default());
        let req = FitRequest {
            extent: [0.0, 0.0, 1000.0, 500.0],
            padding: [0.0; 4],
            max_zoom: None,
            duration: 0.0,
        };
        assert!(!c.fit(req.clone()));
        let r0 = c.read(|v| v.resolution());
        c.set_size([100.0, 100.0]);
        assert!((c.read(|v| v.resolution()) - 10.0).abs() < 1e-9);
        assert_ne!(r0, 10.0);
        assert_eq!(c.read(|v| v.center()), [500.0, 250.0]);
        let e = c.read(|v| v.calculate_extent(100.0, 100.0));
        assert!(e[0] <= 0.0 && e[2] >= 1000.0);
        // animated fit leaves the view untouched until advanced
        let mut a = req;
        a.extent = [0.0, 0.0, 100.0, 100.0];
        a.duration = 100.0;
        assert!(c.fit(a));
        assert!(c.read(|v| v.is_animating()));
        assert!((c.read(|v| v.resolution()) - 10.0).abs() < 1e-9);
        c.update(|v| {
            v.advance_animations(0.0);
            v.advance_animations(500.0);
        });
        assert!((c.read(|v| v.resolution()) - 1.0).abs() < 1e-9);
        assert_eq!(c.read(|v| v.center()), [50.0, 50.0]);
    }

    #[test]
    fn click_threshold() {
        assert!(is_click((10.0, 10.0), (12.0, 11.0)));
        assert!(!is_click((10.0, 10.0), (30.0, 10.0)));
    }

    #[test]
    fn dom_translation() {
        assert_eq!(wheel_mode(0), WheelMode::Pixel);
        assert_eq!(wheel_mode(1), WheelMode::Line);
        assert_eq!(wheel_mode(2), WheelMode::Page);
        assert_eq!(wheel_mode(9), WheelMode::Pixel);
        assert_eq!(pointer_button(2, 2), 2);
        assert_eq!(pointer_button(-1, 1), 0);
        assert_eq!(pointer_button(-1, 4), 1);
        assert_eq!(pointer_button(-1, 2), 2);
        assert_eq!(pointer_button(-1, 0), 0);
        assert_eq!(relative_pos([15.0, 30.0], [10.0, 5.0]), [5.0, 25.0]);
        assert_eq!(event_time(12.5, 99.0), 12.5);
        assert_eq!(event_time(0.0, 99.0), 99.0);
        assert_eq!(event_time(f64::NAN, 99.0), 99.0);
        assert!(is_editable_target("INPUT", false));
        assert!(is_editable_target("div", true));
        assert!(!is_editable_target("canvas", false));
        let m = modifiers(true, false, true, false);
        assert!(m.alt && m.ctrl && !m.shift && !m.meta);
        let p = pointer_event(
            &DomPointer {
                id: 7,
                pointer_type: "touch".into(),
                is_primary: false,
                button: -1,
                buttons: 1,
                client: [110.0, 60.0],
                mods: Modifiers::SHIFT,
                time: 5.0,
            },
            [100.0, 50.0],
        );
        assert_eq!((p.id, p.pos, p.button), (7, [10.0, 10.0], 0));
        assert!(!p.is_mouse && !p.is_primary && p.mods.shift);
    }

    #[test]
    fn interaction_set_defaults_and_dispatch() {
        let mut n = 0;
        let s = InteractionSet::defaults(|| {
            n += 1;
            n
        });
        assert_eq!(s.len(), 9);
        assert_eq!(s.get(0).unwrap().kind(), InteractionKind::DragRotate);
        let pan = s.get(2).unwrap();
        assert_eq!(pan.kind(), InteractionKind::DragPan);
        let mut v = ol_core::view::View::new([0.0, 0.0], 1.0);
        let size = [200.0, 100.0];
        let ptr = |x: f64, t: f64| PointerEvent::mouse(1, [x, 50.0], t);
        s.handle_event(&InputEvent::PointerDown(ptr(100.0, 0.0)), &mut v, size);
        s.handle_event(&InputEvent::PointerMove(ptr(100.0, 1.0)), &mut v, size);
        s.handle_event(&InputEvent::PointerMove(ptr(90.0, 2.0)), &mut v, size);
        s.handle_event(&InputEvent::PointerUp(ptr(90.0, 3.0)), &mut v, size);
        assert!(v.center()[0] > 5.0);
        // an inactive DragPan no longer pans
        pan.set_active(false);
        let c = v.center();
        s.handle_event(&InputEvent::PointerDown(ptr(100.0, 1000.0)), &mut v, size);
        s.handle_event(&InputEvent::PointerMove(ptr(100.0, 1001.0)), &mut v, size);
        s.handle_event(&InputEvent::PointerMove(ptr(50.0, 1002.0)), &mut v, size);
        assert_eq!(v.center(), c);
        // list management
        assert!(!s.insert(0, pan.clone()));
        assert!(s.remove(&pan));
        assert!(!s.remove(&pan));
        assert_eq!(s.len(), 8);
        assert!(s.insert(0, pan.clone()));
        assert_eq!(s.position(&pan), Some(0));
        assert_eq!(pan.with::<DragPan, _>(|d| d.kinetic.is_some()), Some(true));
        assert!(s.remove_at(99).is_none());
    }
}
