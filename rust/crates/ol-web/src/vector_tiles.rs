//! Vector tile layer model: url templates, tile grid, decoded per-tile
//! feature cache with eviction, lazy per-tile style evaluation and hit
//! testing. Pure Rust (no DOM/GPU), natively tested.
//!
//! Rendering approach (merged, documented in PORT_STATUS.md): the styled
//! features of all visible, loaded tiles are concatenated into one vector
//! slot (`render_features`). Styles are cached per tile by
//! `(style generation, resolution when a style function is used)`; a pan
//! never re-runs a style function for a tile that is already styled. The
//! slot is re-pushed to the renderer only when `version` changes (visible
//! tile set, new tile, restyle).
use crate::logic::{LayerCell, LayerKind, LayerSet, ViewCell};
use crate::style_spec::symbol_radius_px;
use crate::tile_layers::{tile_url, LayerSource};
use crate::vector::{style_hits, FeatureCell, StyleDef};
use ol_core::tilegrid::{TileCoord, TileGrid, WORLD_EXTENT};
use ol_format::mvt::read_features;
pub use ol_format::mvt::MvtOptions;
use ol_geom::{Feature, Geometry};
use ol_render::shapes::{flatten_map, Shapes};
use ol_render::style::{FeatureStyle, RenderFeature};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// `tileUrlFunction`: tile coordinate -> url (None: no tile).
pub type UrlFn = Rc<dyn Fn(TileCoord) -> Option<String>>;

/// Source description of a vector tile layer.
#[derive(Clone)]
pub struct VtSpec {
    /// Url templates (`{z}/{x}/{y}`, `{-y}`, `{a-c}`); tiles pick one by
    /// `(x + y) % n`.
    pub urls: Vec<String>,
    pub url_fn: Option<UrlFn>,
    pub min_zoom: u32,
    pub max_zoom: u32,
    pub tile_size: u32,
    /// Source projection code (None: the view's).
    pub projection: Option<String>,
    pub format: MvtOptions,
    pub attributions: String,
}

impl Default for VtSpec {
    fn default() -> Self {
        Self {
            urls: Vec::new(),
            url_fn: None,
            min_zoom: 0,
            max_zoom: 22,
            tile_size: 512,
            projection: None,
            format: MvtOptions::default(),
            attributions: String::new(),
        }
    }
}

impl VtSpec {
    /// Changes whenever tiles of the old spec would be wrong.
    pub fn key(&self) -> String {
        let f = self
            .url_fn
            .as_ref()
            .map_or(0, |f| Rc::as_ptr(f) as *const () as usize);
        format!(
            "{}|{}|{}|{}|{:?}|{}",
            self.urls.join(","),
            self.min_zoom,
            self.max_zoom,
            self.tile_size,
            self.format,
            f
        )
    }
}

/// Tiles to show for a view `extent` and `resolution` on `grid`. Beyond
/// the grid's max zoom the max-zoom tiles are reused (overzoom).
pub fn visible_tiles(grid: &TileGrid, extent: &[f64; 4], resolution: f64) -> Vec<TileCoord> {
    let z = grid.zoom_for_resolution(resolution);
    grid.tiles_in_extent(extent, z)
}

struct TileFeature {
    cell: Rc<FeatureCell>,
    geom: Geometry,
    extent: [f64; 4],
    shapes: Shapes,
}

struct Styled {
    gen: u64,
    res: f64,
    uses_fn: bool,
    items: Vec<(usize, RenderFeature)>,
}

struct VtTile {
    features: Vec<TileFeature>,
    styled: Option<Styled>,
    used: u64,
}

impl VtTile {
    fn stale(&self, gen: u64, res: f64) -> bool {
        match &self.styled {
            None => true,
            Some(s) => s.gen != gen || (s.uses_fn && s.res != res),
        }
    }
}

/// Default cache size in tiles.
pub const MAX_TILES: usize = 256;

/// Per-layer vector tile state.
pub struct VtLayer {
    spec: RefCell<VtSpec>,
    tiles: RefCell<HashMap<TileCoord, VtTile>>,
    visible: RefCell<Vec<TileCoord>>,
    version: Cell<u64>,
    clock: Cell<u64>,
    max_tiles: Cell<usize>,
    style_evals: Cell<u64>,
}

fn style_extent_px(st: &FeatureStyle) -> f64 {
    let half = st.stroke.as_ref().map_or(0.0, |s| s.width as f64 / 2.0);
    half.max(
        st.image
            .as_ref()
            .map_or(0.0, |i| symbol_radius_px(i) as f64),
    )
}

impl VtLayer {
    pub fn new(spec: VtSpec) -> Rc<Self> {
        Rc::new(Self {
            spec: RefCell::new(spec),
            tiles: RefCell::new(HashMap::new()),
            visible: RefCell::new(Vec::new()),
            version: Cell::new(1),
            clock: Cell::new(0),
            max_tiles: Cell::new(MAX_TILES),
            style_evals: Cell::new(0),
        })
    }

    pub fn spec(&self) -> VtSpec {
        self.spec.borrow().clone()
    }

    /// Replace the source; all tiles are dropped.
    pub fn set_spec(&self, spec: VtSpec) {
        *self.spec.borrow_mut() = spec;
        self.clear();
    }

    pub fn source_key(&self) -> String {
        self.spec.borrow().key()
    }

    pub fn max_zoom(&self) -> u32 {
        self.spec.borrow().max_zoom
    }

    /// The tile grid for a view projection extent (default: the world).
    pub fn grid(&self, view_extent: Option<[f64; 4]>) -> TileGrid {
        let s = self.spec.borrow();
        TileGrid::for_extent(
            view_extent.unwrap_or(WORLD_EXTENT),
            s.max_zoom,
            s.min_zoom,
            s.tile_size,
        )
    }

    /// Request url of a tile, or None when the url function gives none.
    pub fn url_for(&self, grid: &TileGrid, t: TileCoord) -> Option<String> {
        let s = self.spec.borrow();
        if let Some(f) = &s.url_fn {
            return f(t);
        }
        if s.urls.is_empty() {
            return None;
        }
        let i = (t.x as usize + t.y as usize) % s.urls.len();
        Some(tile_url(&s.urls[i], grid, t))
    }

    /// Counts visible-set, tile and style changes; the frame loop pushes
    /// the layer to the renderer when it differs from the last push.
    pub fn version(&self) -> u64 {
        self.version.get()
    }

    fn bump(&self) {
        self.version.set(self.version.get() + 1);
    }

    /// How many times a style was evaluated for a feature (tests).
    pub fn style_evals(&self) -> u64 {
        self.style_evals.get()
    }

    pub fn set_max_tiles(&self, n: usize) {
        self.max_tiles.set(n.max(1));
    }

    pub fn tile_count(&self) -> usize {
        self.tiles.borrow().len()
    }

    pub fn has(&self, t: &TileCoord) -> bool {
        self.tiles.borrow().contains_key(t)
    }

    pub fn clear(&self) {
        self.tiles.borrow_mut().clear();
        self.visible.borrow_mut().clear();
        self.bump();
    }

    /// Decode `bytes` (an MVT tile at `t` on `grid`) into map-coordinate
    /// features and cache them. Returns the feature count.
    pub fn insert_tile(
        &self,
        grid: &TileGrid,
        t: TileCoord,
        bytes: &[u8],
    ) -> Result<usize, String> {
        let fmt = self.spec.borrow().format.clone();
        let feats =
            read_features(bytes, &fmt, Some(grid.tile_extent(t))).map_err(|e| e.to_string())?;
        Ok(self.insert_features(t, feats))
    }

    /// Cache already decoded features (map coordinates) for tile `t`.
    pub fn insert_features(&self, t: TileCoord, feats: Vec<Feature>) -> usize {
        let features: Vec<TileFeature> = feats
            .into_iter()
            .filter_map(|f| {
                let geom = f.geometry.clone()?;
                let mut shapes = Shapes::default();
                flatten_map(&geom.geom, &mut shapes);
                Some(TileFeature {
                    extent: geom.extent(),
                    geom,
                    shapes,
                    cell: FeatureCell::new(f),
                })
            })
            .collect();
        let n = features.len();
        let used = self.tick();
        self.tiles.borrow_mut().insert(
            t,
            VtTile {
                features,
                styled: None,
                used,
            },
        );
        self.evict();
        self.bump();
        n
    }

    fn tick(&self) -> u64 {
        let c = self.clock.get() + 1;
        self.clock.set(c);
        c
    }

    /// Evict least recently used tiles beyond the budget; visible tiles
    /// are kept.
    fn evict(&self) {
        let max = self.max_tiles.get();
        let vis = self.visible.borrow().clone();
        let mut tiles = self.tiles.borrow_mut();
        while tiles.len() > max {
            let victim = tiles
                .iter()
                .filter(|(k, _)| !vis.contains(k))
                .min_by_key(|(_, v)| v.used)
                .map(|(k, _)| *k);
            match victim {
                Some(k) => {
                    tiles.remove(&k);
                }
                None => break,
            }
        }
    }

    /// Set the tiles in view (in drawing order).
    pub fn set_visible(&self, tiles: Vec<TileCoord>) {
        if *self.visible.borrow() == tiles {
            return;
        }
        let used = self.tick();
        {
            let mut ts = self.tiles.borrow_mut();
            for t in &tiles {
                if let Some(e) = ts.get_mut(t) {
                    e.used = used;
                }
            }
        }
        *self.visible.borrow_mut() = tiles;
        self.bump();
    }

    pub fn visible(&self) -> Vec<TileCoord> {
        self.visible.borrow().clone()
    }

    /// Whether a visible loaded tile needs (re)styling.
    pub fn needs_refresh(&self, style_gen: u64, resolution: f64) -> bool {
        let tiles = self.tiles.borrow();
        self.visible
            .borrow()
            .iter()
            .any(|t| tiles.get(t).is_some_and(|e| e.stale(style_gen, resolution)))
    }

    /// Style the visible tiles that are stale. Style functions run with
    /// no borrow held. Returns whether any tile was styled.
    pub fn refresh(&self, layer_style: &StyleDef, style_gen: u64, resolution: f64) -> bool {
        let todo: Vec<TileCoord> = {
            let tiles = self.tiles.borrow();
            self.visible
                .borrow()
                .iter()
                .filter(|t| tiles.get(t).is_some_and(|e| e.stale(style_gen, resolution)))
                .copied()
                .collect()
        };
        for t in &todo {
            let cells: Vec<(usize, Rc<FeatureCell>, Shapes)> = {
                let tiles = self.tiles.borrow();
                let Some(e) = tiles.get(t) else { continue };
                e.features
                    .iter()
                    .enumerate()
                    .map(|(i, f)| (i, f.cell.clone(), f.shapes.clone()))
                    .collect()
            };
            let mut uses_fn = false;
            let mut items = Vec::new();
            for (i, cell, shapes) in cells {
                let style = cell.own_style().unwrap_or_else(|| layer_style.clone());
                let styles = match &style {
                    StyleDef::Static(v) => Some(v.clone()),
                    StyleDef::Func(f) => {
                        uses_fn = true;
                        self.style_evals.set(self.style_evals.get() + 1);
                        f(&cell, resolution)
                    }
                };
                if let Some(style) = styles.filter(|s| !s.is_empty()) {
                    items.push((
                        i,
                        RenderFeature {
                            shapes,
                            style,
                            ..Default::default()
                        },
                    ));
                }
            }
            if let Some(e) = self.tiles.borrow_mut().get_mut(t) {
                e.styled = Some(Styled {
                    gen: style_gen,
                    res: resolution,
                    uses_fn,
                    items,
                });
            }
        }
        if !todo.is_empty() {
            self.bump();
        }
        !todo.is_empty()
    }

    /// Styled features of the visible loaded tiles, in tile order.
    pub fn render_features(&self) -> Vec<RenderFeature> {
        let tiles = self.tiles.borrow();
        let mut out = Vec::new();
        for t in self.visible.borrow().iter() {
            if let Some(Styled { items, .. }) = tiles.get(t).and_then(|e| e.styled.as_ref()) {
                out.extend(items.iter().map(|(_, rf)| rf.clone()));
            }
        }
        out
    }

    /// Features under `coord` (map units), topmost first. Uses the
    /// current styles (call `refresh` first); `tolerance_px` widens hits.
    pub fn hit(&self, coord: [f64; 2], resolution: f64, tolerance_px: f64) -> Vec<Rc<FeatureCell>> {
        let tol = if tolerance_px.is_finite() && tolerance_px > 0.0 {
            tolerance_px
        } else {
            0.0
        };
        let tiles = self.tiles.borrow();
        let mut hits: Vec<(i32, i32, usize)> = Vec::new();
        let mut cells: Vec<Rc<FeatureCell>> = Vec::new();
        for t in self.visible.borrow().iter() {
            let Some(e) = tiles.get(t) else { continue };
            let Some(s) = &e.styled else { continue };
            for (fi, rf) in &s.items {
                let f = &e.features[*fi];
                let px = rf.style.iter().map(style_extent_px).fold(0.0, f64::max);
                let r = (px + tol) * resolution;
                let x = &f.extent;
                if coord[0] < x[0] - r
                    || coord[0] > x[2] + r
                    || coord[1] < x[1] - r
                    || coord[1] > x[3] + r
                {
                    continue;
                }
                let idx = cells.len();
                for st in &rf.style {
                    if style_hits(&f.geom.geom, coord, resolution, tol, st) {
                        hits.push((rf.z_index, st.z_index.unwrap_or(0), idx));
                    }
                }
                cells.push(f.cell.clone());
            }
        }
        hits.sort_by(|a, b| b.cmp(a));
        let mut out: Vec<Rc<FeatureCell>> = Vec::new();
        for (_, _, i) in hits {
            if !out.iter().any(|c| Rc::ptr_eq(c, &cells[i])) {
                out.push(cells[i].clone());
            }
        }
        out
    }
}

/// A vector tile layer as the map sees it: the tile state plus the layer
/// style (kept here so `LayerCell` stays unchanged).
pub struct VtEntry {
    pub layer: Rc<VtLayer>,
    style: RefCell<StyleDef>,
    style_gen: Cell<u64>,
}

impl VtEntry {
    pub fn new(spec: VtSpec) -> Rc<Self> {
        Rc::new(Self {
            layer: VtLayer::new(spec),
            style: RefCell::new(StyleDef::Static(crate::style_spec::default_style())),
            style_gen: Cell::new(1),
        })
    }
    pub fn style(&self) -> StyleDef {
        self.style.borrow().clone()
    }
    /// Replace the layer style; all tiles are styled again when shown.
    pub fn set_style(&self, s: StyleDef) {
        *self.style.borrow_mut() = s;
        self.style_gen.set(self.style_gen.get() + 1);
    }
    pub fn style_gen(&self) -> u64 {
        self.style_gen.get()
    }
    /// Style stale visible tiles (JS style functions run here).
    pub fn refresh(&self, resolution: f64) -> bool {
        let st = self.style();
        self.layer.refresh(&st, self.style_gen.get(), resolution)
    }
}

thread_local! {
    static ENTRIES: RefCell<HashMap<u32, Rc<VtEntry>>> = RefCell::new(HashMap::new());
}

/// Register the vector tile state of the layer with `LayerCell::uid`.
pub fn register(uid: u32, e: Rc<VtEntry>) {
    ENTRIES.with(|m| m.borrow_mut().insert(uid, e));
}

pub fn unregister(uid: u32) {
    ENTRIES.with(|m| m.borrow_mut().remove(&uid));
}

/// The vector tile state of a layer, if it is a vector tile layer.
pub fn entry(uid: u32) -> Option<Rc<VtEntry>> {
    ENTRIES.with(|m| m.borrow().get(&uid).cloned())
}

/// Render version of a vector tile layer (0 for other layers).
pub fn version(uid: u32) -> u64 {
    entry(uid).map_or(0, |e| e.layer.version())
}

/// Sources of all vector tile layers for `TileModel::sync`; the `url`
/// field carries the spec key (a changed spec makes old responses stale).
pub fn sources(layers: &LayerSet) -> Vec<LayerSource> {
    layers
        .ordered()
        .into_iter()
        .filter(|c| *c.kind() == LayerKind::VectorTile)
        .map(|c| LayerSource {
            id: c.uid(),
            url: c.url(),
            max_zoom: c.max_zoom(),
            ..Default::default()
        })
        .collect()
}

/// Update the visible tile set of every visible vector tile layer and
/// return `(layer uid, grid, tiles)` for the request planner, topmost
/// layer first.
pub fn visible_wanted(
    layers: &LayerSet,
    view: &ViewCell,
    w: f64,
    h: f64,
) -> Vec<(u32, TileGrid, Vec<TileCoord>)> {
    let (ext, res, vext, zoom) = view.read(|v| {
        (
            v.calculate_extent(w, h),
            v.resolution(),
            v.projection().extent,
            v.zoom(),
        )
    });
    let mut out = Vec::new();
    for c in layers.ordered().into_iter().rev() {
        // Out-of-range layers request no tiles.
        if *c.kind() != LayerKind::VectorTile || !c.in_view(res, zoom) {
            continue;
        }
        let Some(e) = entry(c.uid()) else { continue };
        let grid = e.layer.grid(vext);
        let tiles = visible_tiles(&grid, &ext, res);
        let tiles = crate::layer_limits::filter_tiles(&grid, tiles, c.limits().extent.as_ref());
        e.layer.set_visible(tiles.clone());
        out.push((c.uid(), grid, tiles));
    }
    out
}

/// Features of a vector tile layer for `Renderer::set_vector_layers`.
pub fn render_data(c: &LayerCell) -> ol_render::VectorLayerData {
    ol_render::VectorLayerData {
        features: entry(c.uid()).map_or_else(Vec::new, |e| e.layer.render_features()),
        opacity: c.props().opacity as f32,
    }
}

/// Hit test of a vector tile layer; `None` when `uid` is not one.
pub fn hit_layer(
    uid: u32,
    coord: [f64; 2],
    resolution: f64,
    tolerance_px: f64,
) -> Option<Vec<Rc<FeatureCell>>> {
    let e = entry(uid)?;
    e.refresh(resolution);
    Some(e.layer.hit(coord, resolution, tolerance_px))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tile_layers::{LayerSource, TileModel};
    use ol_render::style::Fill;
    use serde_json::json;

    /// Layer "poi", one POINT feature id 1 at (25, 17) of 4096, k=v.
    const FIXTURE: [u8; 35] = [
        0x1a, 0x21, 0x78, 0x02, 0x0a, 0x03, b'p', b'o', b'i', 0x12, 0x0d, 0x08, 0x01, 0x12, 0x02,
        0x00, 0x00, 0x18, 0x01, 0x22, 0x03, 0x09, 0x32, 0x22, 0x1a, 0x01, b'k', 0x22, 0x03, 0x0a,
        0x01, b'v', 0x28, 0x80, 0x20,
    ];

    fn tc(z: u32, x: u32, y: u32) -> TileCoord {
        TileCoord { z, x, y }
    }

    fn layer(max_zoom: u32) -> Rc<VtLayer> {
        VtLayer::new(VtSpec {
            urls: vec!["https://t/{z}/{x}/{y}.pbf".into()],
            max_zoom,
            ..Default::default()
        })
    }

    fn point_of(c: &Rc<FeatureCell>) -> [f64; 2] {
        use ol_geom::geo_types::Geometry as G;
        match c.geometry().unwrap().geom {
            G::Point(p) => [p.x(), p.y()],
            g => panic!("{g:?}"),
        }
    }

    #[test]
    fn plans_urls_with_shared_limit() {
        let vt = layer(5);
        let grid = vt.grid(None);
        let mut m = TileModel::default();
        m.sync(&[LayerSource {
            id: 1,
            url: vt.source_key(),
            max_zoom: 5,
            ..Default::default()
        }]);
        let ext = [-1.0e7, -1.0e7, 1.0e7, 1.0e7];
        let tiles = visible_tiles(&grid, &ext, grid.resolution(2));
        assert_eq!(tiles.len(), 4);
        let w = vec![(1u32, &grid, tiles)];
        let r = m.plan(&w, |_, t| vt.has(t));
        assert_eq!(r.len(), 4);
        assert_eq!(
            vt.url_for(&grid, r[0].coord).unwrap(),
            "https://t/2/1/1.pbf"
        );
        // Loaded tiles are not requested again.
        vt.insert_tile(&grid, r[0].coord, &FIXTURE).unwrap();
        assert!(m.complete(1, r[0].coord, r[0].generation, true));
        assert!(m.plan(&w, |_, t| vt.has(t)).is_empty());
    }

    #[test]
    fn url_variants() {
        let vt = VtLayer::new(VtSpec {
            urls: vec!["a/{z}/{x}/{-y}".into(), "b/{z}/{x}/{y}".into()],
            max_zoom: 5,
            ..Default::default()
        });
        let g = vt.grid(None);
        assert_eq!(vt.url_for(&g, tc(2, 1, 0)).unwrap(), "b/2/1/0");
        assert_eq!(vt.url_for(&g, tc(2, 1, 1)).unwrap(), "a/2/1/2");
        let f = VtSpec {
            url_fn: Some(Rc::new(|t| Some(format!("fn{}", t.z)))),
            ..Default::default()
        };
        vt.set_spec(f);
        assert_eq!(vt.url_for(&g, tc(3, 0, 0)).unwrap(), "fn3");
    }

    #[test]
    fn overzoom_reuses_max_zoom_tiles() {
        let vt = layer(2);
        let grid = vt.grid(None);
        let ext = [10.0, 10.0, 100.0, 100.0];
        let tiles = visible_tiles(&grid, &ext, 1.0);
        assert!(tiles.iter().all(|t| t.z == 2));
        assert_eq!(tiles.len(), 1);
    }

    #[test]
    fn decodes_to_map_coordinates() {
        let vt = layer(5);
        let grid = vt.grid(None);
        assert_eq!(vt.insert_tile(&grid, tc(1, 1, 0), &FIXTURE).unwrap(), 1);
        vt.set_visible(vec![tc(1, 1, 0)]);
        vt.refresh(
            &StyleDef::Static(crate::style_spec::default_style()),
            1,
            1.0,
        );
        let e = grid.tile_extent(tc(1, 1, 0));
        let hit_at = [
            e[0] + 25.0 / 4096.0 * (e[2] - e[0]),
            e[3] - 17.0 / 4096.0 * (e[3] - e[1]),
        ];
        let hits = vt.hit(hit_at, 1.0, 0.0);
        assert_eq!(hits.len(), 1);
        let p = point_of(&hits[0]);
        assert!((p[0] - hit_at[0]).abs() < 1e-6 && (p[1] - hit_at[1]).abs() < 1e-6);
        assert_eq!(hits[0].get("layer"), Some(json!("poi")));
        assert_eq!(hits[0].get("k"), Some(json!("v")));
        assert_eq!(vt.render_features().len(), 1);
        // Far away: no hit; tolerance of 5 px (radius) at res 1 = 5 m.
        assert!(vt.hit([hit_at[0] + 100.0, hit_at[1]], 1.0, 0.0).is_empty());
        assert_eq!(vt.hit([hit_at[0] + 7.0, hit_at[1]], 1.0, 3.0).len(), 1);
    }

    #[test]
    fn source_layer_filter() {
        let vt = VtLayer::new(VtSpec {
            max_zoom: 5,
            format: MvtOptions {
                layers: Some(vec!["other".into()]),
                ..Default::default()
            },
            ..Default::default()
        });
        let g = vt.grid(None);
        assert_eq!(vt.insert_tile(&g, tc(0, 0, 0), &FIXTURE).unwrap(), 0);
    }

    fn counting_style(n: Rc<Cell<u32>>) -> StyleDef {
        StyleDef::Func(Rc::new(move |_c, _r| {
            n.set(n.get() + 1);
            Some(vec![FeatureStyle {
                fill: Some(Fill::default()),
                ..Default::default()
            }])
        }))
    }

    #[test]
    fn style_cache_survives_pans_not_zoom() {
        let vt = layer(5);
        let g = vt.grid(None);
        for t in [tc(1, 0, 0), tc(1, 1, 0), tc(1, 1, 1)] {
            vt.insert_tile(&g, t, &FIXTURE).unwrap();
        }
        let n = Rc::new(Cell::new(0));
        let st = counting_style(n.clone());
        vt.set_visible(vec![tc(1, 0, 0), tc(1, 1, 0)]);
        assert!(vt.needs_refresh(1, 10.0));
        assert!(vt.refresh(&st, 1, 10.0));
        assert_eq!(n.get(), 2);
        assert!(!vt.needs_refresh(1, 10.0));
        // Pan: one tile stays, one is new; only the new one is styled.
        vt.set_visible(vec![tc(1, 1, 0), tc(1, 1, 1)]);
        assert!(vt.refresh(&st, 1, 10.0));
        assert_eq!(n.get(), 3);
        // Pan back: styled tiles are reused only if still cached styled.
        vt.set_visible(vec![tc(1, 1, 0)]);
        assert!(!vt.refresh(&st, 1, 10.0));
        assert_eq!(n.get(), 3);
        // New resolution or style generation re-evaluates.
        assert!(vt.refresh(&st, 1, 5.0));
        assert_eq!(n.get(), 4);
        assert!(vt.refresh(&st, 2, 5.0));
        assert_eq!(n.get(), 5);
        assert_eq!(vt.style_evals(), 5);
    }

    #[test]
    fn static_style_ignores_resolution() {
        let vt = layer(5);
        let g = vt.grid(None);
        vt.insert_tile(&g, tc(1, 0, 0), &FIXTURE).unwrap();
        vt.set_visible(vec![tc(1, 0, 0)]);
        let st = StyleDef::Static(crate::style_spec::default_style());
        assert!(vt.refresh(&st, 1, 10.0));
        assert!(!vt.needs_refresh(1, 99.0));
    }

    #[test]
    fn null_style_hides_and_version_changes() {
        let vt = layer(5);
        let g = vt.grid(None);
        vt.insert_tile(&g, tc(1, 0, 0), &FIXTURE).unwrap();
        vt.set_visible(vec![tc(1, 0, 0)]);
        let v0 = vt.version();
        vt.refresh(&StyleDef::Func(Rc::new(|_, _| None)), 1, 1.0);
        assert!(vt.version() > v0);
        assert!(vt.render_features().is_empty());
    }

    #[test]
    fn eviction_keeps_visible() {
        let vt = layer(5);
        vt.set_max_tiles(2);
        let g = vt.grid(None);
        vt.set_visible(vec![tc(2, 0, 0)]);
        for t in [tc(2, 0, 0), tc(2, 1, 0), tc(2, 2, 0), tc(2, 3, 0)] {
            vt.insert_tile(&g, t, &FIXTURE).unwrap();
        }
        assert_eq!(vt.tile_count(), 2);
        assert!(vt.has(&tc(2, 0, 0)));
        assert!(vt.has(&tc(2, 3, 0)));
    }

    #[test]
    fn registry_and_hit_layer() {
        let e = VtEntry::new(VtSpec {
            max_zoom: 5,
            ..Default::default()
        });
        register(987_654, e.clone());
        let g = e.layer.grid(None);
        e.layer.insert_tile(&g, tc(1, 1, 0), &FIXTURE).unwrap();
        e.layer.set_visible(vec![tc(1, 1, 0)]);
        let ext = g.tile_extent(tc(1, 1, 0));
        let at = [
            ext[0] + 25.0 / 4096.0 * (ext[2] - ext[0]),
            ext[3] - 17.0 / 4096.0 * (ext[3] - ext[1]),
        ];
        assert_eq!(hit_layer(987_654, at, 1.0, 0.0).unwrap().len(), 1);
        let n = e.layer.style_evals();
        e.set_style(StyleDef::Static(Vec::new()));
        assert!(hit_layer(987_654, at, 1.0, 0.0).unwrap().is_empty());
        assert_eq!(e.layer.style_evals(), n);
        assert!(hit_layer(1, at, 1.0, 0.0).is_none());
        assert!(version(987_654) > 0);
        unregister(987_654);
        assert!(entry(987_654).is_none());
    }

    #[test]
    fn bad_bytes_are_errors() {
        let vt = layer(5);
        let g = vt.grid(None);
        assert!(vt.insert_tile(&g, tc(0, 0, 0), &[0x1a, 0xff]).is_err());
        assert!(!vt.has(&tc(0, 0, 0)));
    }
}
