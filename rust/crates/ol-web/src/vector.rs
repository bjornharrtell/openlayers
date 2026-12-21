//! Vector sources, features, style evaluation cache and hit detection.
//! Pure Rust (no JS, no GPU) so it is tested natively; the facade supplies
//! JS style functions and event listeners as closures.
//!
//! * `FeatureCell` is the state behind a JS `Feature`. Detached it owns its
//!   data; once added to a `SourceCell` it is a handle on (source, uid), so
//!   edits go through `VectorSource::update_feature` (re-index, revisions,
//!   events) and layers notice via the source revision.
//! * `LayerRender` caches `RenderFeature`s per feature and revision.
//! * `LayerRender::hit` runs the spatial index + `ol_geom` queries.
use crate::style_spec::symbol_radius_px;
use ol_geom::feature::Id;
use ol_geom::geo_types::{Coord, Geometry as G};
use ol_geom::query;
use ol_geom::{Feature, Geometry};
use ol_render::label::icon_hit_box;
use ol_render::shapes::{flatten_map, Shapes};
use ol_render::style::{FeatureStyle, GeometrySource, ImageStyle, RenderFeature};
use ol_source::{ReadOptions, Uid, VectorSource};
use serde_json::{Map, Value};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU64, Ordering};

/// Style function: (feature, resolution) -> styles; `None` = not drawn.
pub type StyleFn = Rc<dyn Fn(&Rc<FeatureCell>, f64) -> Option<Vec<FeatureStyle>>>;

/// A layer or feature style.
#[derive(Clone)]
pub enum StyleDef {
    Static(Vec<FeatureStyle>),
    Func(StyleFn),
}

impl StyleDef {
    pub fn is_fn(&self) -> bool {
        matches!(self, StyleDef::Func(_))
    }
}

/// Function `feature -> geometry` of a style `geometry` option.
pub type GeometryFn = Rc<dyn Fn(&Rc<FeatureCell>) -> Option<Geometry>>;

/// The `geometry` option of a `Style`.
#[derive(Clone)]
pub enum StyleGeometry {
    Static(Geometry),
    /// Name of a feature property holding the geometry (`geometry` = the
    /// feature geometry; other names: a GeoJSON object value).
    Property(String),
    Func(GeometryFn),
}

impl StyleGeometry {
    /// Wrap for `FeatureStyle::geometry_src`.
    pub fn into_source(self) -> GeometrySource {
        GeometrySource(Rc::new(self))
    }

    /// The geometry to draw the style on, for one feature.
    pub fn resolve(&self, cell: &Rc<FeatureCell>) -> Option<Geometry> {
        match self {
            StyleGeometry::Static(g) => Some(g.clone()),
            StyleGeometry::Property(name) => {
                if name == "geometry" {
                    cell.geometry()
                } else {
                    crate::geomjson::from_geojson(&cell.get(name)?).ok()
                }
            }
            StyleGeometry::Func(f) => f(cell),
        }
    }
}

/// Resolve the geometry options of `styles` for one feature: each such
/// style gets a key (`style-geometry-<i>`) in the returned map and its
/// `geometry` set to it; a style whose geometry resolves to nothing keeps
/// a key without an entry (the renderer then skips it, as OpenLayers does).
pub fn resolve_style_geometries(
    styles: Vec<FeatureStyle>,
    cell: &Rc<FeatureCell>,
) -> (Vec<FeatureStyle>, BTreeMap<String, Geometry>) {
    let mut map = BTreeMap::new();
    let out = styles
        .into_iter()
        .enumerate()
        .map(|(i, mut st)| {
            if let Some(src) = st.geometry_src.take() {
                if let Ok(sg) = src.0.downcast::<StyleGeometry>() {
                    let key = format!("style-geometry-{i}");
                    if let Some(g) = sg.resolve(cell) {
                        map.insert(key.clone(), g);
                    }
                    st.geometry = Some(key);
                }
            }
            st
        })
        .collect();
    (out, map)
}

type FeatureListener = Rc<dyn Fn(&str, Option<Rc<FeatureCell>>)>;

enum FState {
    Detached(Feature),
    Attached(Weak<SourceCell>, Uid),
}

/// State behind a JS `Feature`.
pub struct FeatureCell {
    state: RefCell<FState>,
    style: RefCell<Option<StyleDef>>,
    /// Opaque id for the JS facade (0 = unset).
    pub tag: Cell<u32>,
}

impl FeatureCell {
    pub fn new(f: Feature) -> Rc<Self> {
        Rc::new(Self {
            state: RefCell::new(FState::Detached(f)),
            style: RefCell::new(None),
            tag: Cell::new(0),
        })
    }

    fn attached(&self) -> Option<(Rc<SourceCell>, Uid)> {
        match &*self.state.borrow() {
            FState::Attached(w, uid) => w.upgrade().map(|s| (s, *uid)),
            FState::Detached(_) => None,
        }
    }

    pub fn source(&self) -> Option<Rc<SourceCell>> {
        self.attached().map(|a| a.0)
    }

    pub fn uid(&self) -> Option<Uid> {
        self.attached().map(|a| a.1)
    }

    fn read<R>(&self, f: impl FnOnce(&Feature) -> R) -> Option<R> {
        if let Some((s, uid)) = self.attached() {
            return s.src.borrow().get_feature(uid).map(f);
        }
        match &*self.state.borrow() {
            FState::Detached(feat) => Some(f(feat)),
            FState::Attached(..) => None,
        }
    }

    fn write<R>(&self, f: impl FnOnce(&mut Feature) -> R) -> Option<R> {
        if let Some((s, uid)) = self.attached() {
            return s.update(uid, f);
        }
        match &mut *self.state.borrow_mut() {
            FState::Detached(feat) => Some(f(feat)),
            FState::Attached(..) => None,
        }
    }

    fn detached_clone(&self) -> Option<Feature> {
        match &*self.state.borrow() {
            FState::Detached(f) => Some(f.clone()),
            FState::Attached(..) => None,
        }
    }

    fn attach(&self, s: Weak<SourceCell>, uid: Uid) {
        *self.state.borrow_mut() = FState::Attached(s, uid);
    }

    fn set_detached(&self, f: Feature) {
        *self.state.borrow_mut() = FState::Detached(f);
    }

    /// A snapshot of the feature data.
    pub fn snapshot(&self) -> Option<Feature> {
        self.read(|f| f.clone())
    }
    pub fn geometry(&self) -> Option<Geometry> {
        self.read(|f| f.geometry.clone()).flatten()
    }
    pub fn set_geometry(&self, g: Option<Geometry>) {
        self.write(|f| f.geometry = g);
    }
    pub fn get(&self, key: &str) -> Option<Value> {
        self.read(|f| f.get(key).cloned()).flatten()
    }
    pub fn set(&self, key: &str, v: Value) {
        self.write(|f| f.set(key, v));
    }
    pub fn unset(&self, key: &str) {
        self.write(|f| f.properties.remove(key));
    }
    pub fn properties(&self) -> Map<String, Value> {
        self.read(|f| f.properties.clone()).unwrap_or_default()
    }
    pub fn id(&self) -> Option<Id> {
        self.read(|f| f.id.clone()).flatten()
    }
    pub fn set_id(&self, id: Option<Id>) {
        self.write(|f| f.id = id);
    }
    /// The feature's own style (overrides the layer style).
    pub fn own_style(&self) -> Option<StyleDef> {
        self.style.borrow().clone()
    }
    /// Set the own style; an attached feature is touched so layers redraw.
    pub fn set_own_style(&self, s: Option<StyleDef>) {
        *self.style.borrow_mut() = s;
        self.write(|_| ());
    }
}

static NEXT_SOURCE_ID: AtomicU64 = AtomicU64::new(1);

type Queue = Rc<RefCell<Vec<(String, Option<Uid>)>>>;

/// A `VectorSource` plus the shared feature cells, JS-facing listeners and
/// url/projection settings.
pub struct SourceCell {
    id: u64,
    /// Opaque id for the JS facade (0 = unset).
    pub tag: Cell<u32>,
    me: Weak<SourceCell>,
    pub src: RefCell<VectorSource>,
    cells: RefCell<HashMap<Uid, Rc<FeatureCell>>>,
    queue: Queue,
    listeners: RefCell<Vec<(u32, String, FeatureListener)>>,
    next_key: Cell<u32>,
    url: RefCell<String>,
    url_gen: Cell<u64>,
    started_url: RefCell<Option<String>>,
    projections: RefCell<(String, String)>,
    /// The feature projection was given explicitly (else it follows the
    /// view projection of the map the source is attached to).
    feature_explicit: Cell<bool>,
    /// View projection of the map showing this source (set lazily by the
    /// map before a load starts, so creation order does not matter).
    view_projection: RefCell<Option<String>>,
    /// Format of `url` data other than GeoJSON (None = GeoJSON).
    format: RefCell<Option<(crate::formats::Kind, crate::formats::FormatReader)>>,
}

impl SourceCell {
    pub fn new() -> Rc<Self> {
        let queue: Queue = Rc::new(RefCell::new(Vec::new()));
        let mut src = VectorSource::new();
        for t in [
            ol_source::ADD_FEATURE,
            ol_source::REMOVE_FEATURE,
            ol_source::CHANGE_FEATURE,
            ol_source::CLEAR,
            ol_source::CHANGE,
        ] {
            let q = queue.clone();
            src.on(t, move |e| {
                q.borrow_mut().push((e.type_.clone(), e.data.uid));
            });
        }
        Rc::new_cyclic(|me| Self {
            id: NEXT_SOURCE_ID.fetch_add(1, Ordering::Relaxed),
            tag: Cell::new(0),
            me: me.clone(),
            src: RefCell::new(src),
            cells: RefCell::new(HashMap::new()),
            queue,
            listeners: RefCell::new(Vec::new()),
            next_key: Cell::new(1),
            url: RefCell::new(String::new()),
            url_gen: Cell::new(0),
            started_url: RefCell::new(None),
            projections: RefCell::new(("EPSG:4326".into(), "EPSG:3857".into())),
            feature_explicit: Cell::new(false),
            view_projection: RefCell::new(None),
            format: RefCell::new(None),
        })
    }

    pub fn id(&self) -> u64 {
        self.id
    }
    pub fn revision(&self) -> u64 {
        self.src.borrow().revision()
    }
    pub fn feature_revision(&self, uid: Uid) -> Option<u64> {
        self.src.borrow().feature_revision(uid)
    }
    pub fn uids(&self) -> Vec<Uid> {
        self.src.borrow().get_uids()
    }

    // ---- url / projections ----
    pub fn url(&self) -> String {
        self.url.borrow().clone()
    }
    /// Changing the url makes `pending_load` hand out a new load.
    pub fn set_url(&self, u: &str) {
        if *self.url.borrow() != u {
            *self.url.borrow_mut() = u.to_string();
            self.url_gen.set(self.url_gen.get() + 1);
        }
    }
    /// `(url, generation)` when the url has not been requested yet.
    pub fn pending_load(&self) -> Option<(String, u64)> {
        let url = self.url();
        if url.is_empty() || self.started_url.borrow().as_deref() == Some(url.as_str()) {
            return None;
        }
        *self.started_url.borrow_mut() = Some(url.clone());
        Some((url, self.url_gen.get()))
    }
    /// A response for generation `g` is still wanted.
    pub fn is_current_load(&self, g: u64) -> bool {
        self.url_gen.get() == g
    }
    /// Data and feature projection codes. A feature projection equal to the
    /// current one is not treated as explicit (the facade passes the current
    /// value when the option is absent); use `set_feature_projection` to
    /// pin or unpin it.
    pub fn set_projections(&self, data: &str, feature: &str) {
        let changed = self.projections.borrow().1 != feature;
        *self.projections.borrow_mut() = (data.to_string(), feature.to_string());
        if changed {
            self.feature_explicit.set(true);
        }
    }
    /// `Some(code)` pins the feature projection; `None` makes it follow the
    /// view projection of the map again.
    pub fn set_feature_projection(&self, feature: Option<&str>) {
        match feature {
            Some(f) => {
                self.projections.borrow_mut().1 = f.to_string();
                self.feature_explicit.set(true);
            }
            None => self.feature_explicit.set(false),
        }
    }
    /// Record the view projection of the attached map. A url source that
    /// converts to the view projection and already loaded under another one
    /// is loaded again.
    pub fn set_view_projection(&self, code: &str) {
        let same = self.view_projection.borrow().as_deref() == Some(code);
        if same {
            return;
        }
        let had = self.view_projection.borrow_mut().replace(code.to_string());
        if had.is_some() && !self.feature_explicit.get() && self.started_url.borrow().is_some() {
            *self.started_url.borrow_mut() = None;
            self.url_gen.set(self.url_gen.get() + 1);
        }
    }
    /// `(data, feature)` projection codes in effect.
    pub fn projections(&self) -> (String, String) {
        let (d, f) = self.projections.borrow().clone();
        if self.feature_explicit.get() {
            return (d, f);
        }
        match self.view_projection.borrow().as_ref() {
            Some(v) => (d, v.clone()),
            None => (d, f),
        }
    }

    // ---- events ----
    pub fn on(&self, typ: &str, f: FeatureListener) -> u32 {
        let k = self.next_key.get();
        self.next_key.set(k + 1);
        self.listeners.borrow_mut().push((k, typ.to_string(), f));
        k
    }
    pub fn un(&self, key: u32) -> bool {
        let mut l = self.listeners.borrow_mut();
        let n = l.len();
        l.retain(|e| e.0 != key);
        l.len() != n
    }

    /// Deliver events queued by direct edits of `src` (the edit
    /// interactions mutate the source in place). No borrow may be held.
    pub fn flush_events(&self) {
        self.flush(&[]);
    }

    /// Deliver queued source events to listeners (no borrow is held).
    /// `hold` supplies cells of features that are no longer in the source.
    fn flush(&self, hold: &[(Uid, Rc<FeatureCell>)]) {
        let q = std::mem::take(&mut *self.queue.borrow_mut());
        for (t, uid) in q {
            let fs: Vec<FeatureListener> = self
                .listeners
                .borrow()
                .iter()
                .filter(|l| l.1 == t)
                .map(|l| l.2.clone())
                .collect();
            if fs.is_empty() {
                continue;
            }
            let cell = uid.and_then(|u| {
                hold.iter()
                    .find(|h| h.0 == u)
                    .map(|h| h.1.clone())
                    .or_else(|| {
                        self.src
                            .borrow()
                            .get_feature(u)
                            .is_some()
                            .then(|| self.cell(u))
                    })
            });
            for f in fs {
                f(&t, cell.clone());
            }
        }
    }

    // ---- cells ----
    pub fn existing_cell(&self, uid: Uid) -> Option<Rc<FeatureCell>> {
        self.cells.borrow().get(&uid).cloned()
    }
    /// The cell of a feature, created (attached) when missing.
    pub fn cell(&self, uid: Uid) -> Rc<FeatureCell> {
        if let Some(c) = self.existing_cell(uid) {
            return c;
        }
        let c = FeatureCell::new(Feature::default());
        c.attach(self.me.clone(), uid);
        self.cells.borrow_mut().insert(uid, c.clone());
        c
    }

    // ---- mutation ----
    pub(crate) fn update<R>(&self, uid: Uid, f: impl FnOnce(&mut Feature) -> R) -> Option<R> {
        let r = self.src.borrow_mut().update_feature(uid, f);
        self.flush(&[]);
        r
    }

    /// Add a detached feature; false when it is attached already or its id
    /// is taken.
    pub fn add_feature(&self, cell: &Rc<FeatureCell>) -> bool {
        let Some(f) = cell.detached_clone() else {
            return false;
        };
        let added = self.src.borrow_mut().add_feature(f);
        let Some(uid) = added else {
            self.queue.borrow_mut().clear();
            return false;
        };
        cell.attach(self.me.clone(), uid);
        self.cells.borrow_mut().insert(uid, cell.clone());
        self.flush(&[]);
        true
    }

    pub fn add_features(&self, cells: &[Rc<FeatureCell>]) -> usize {
        cells.iter().filter(|c| self.add_feature(c)).count()
    }

    /// Remove an attached feature; it becomes a detached cell again.
    pub fn remove_feature(&self, cell: &Rc<FeatureCell>) -> bool {
        let Some((s, uid)) = cell.attached() else {
            return false;
        };
        if s.id != self.id {
            return false;
        }
        let removed = self.src.borrow_mut().remove_feature(uid);
        self.cells.borrow_mut().remove(&uid);
        if let Some(f) = removed {
            cell.set_detached(f);
        }
        self.flush(&[(uid, cell.clone())]);
        true
    }

    /// Snapshot and detach all existing cells (before their data goes away).
    fn snapshot_cells(&self) -> Vec<(Rc<FeatureCell>, Feature)> {
        let b = self.src.borrow();
        self.cells
            .borrow()
            .iter()
            .filter_map(|(u, c)| b.get_feature(*u).map(|f| (c.clone(), f.clone())))
            .collect()
    }

    pub fn clear(&self) {
        let snap = self.snapshot_cells();
        self.cells.borrow_mut().clear();
        for (c, f) in snap {
            c.set_detached(f);
        }
        self.src.borrow_mut().clear();
        self.flush(&[]);
    }

    /// Replace the contents with GeoJSON `text`, converting coordinates from
    /// the data to the feature projection. Returns the feature count; on
    /// error the source is unchanged.
    pub fn set_from_text(&self, text: &str) -> Result<usize, String> {
        let (data, feature) = self.projections();
        let transform = if data == feature {
            None
        } else {
            let t = ol_proj::get_transform(&data, &feature)
                .ok_or_else(|| format!("unknown projection pair {data} -> {feature}"))?;
            Some(Box::new(move |c: Coord<f64>| {
                let o = t([c.x, c.y]);
                Coord { x: o[0], y: o[1] }
            }) as ol_source::Transform)
        };
        let snap = self.snapshot_cells();
        let uids = self
            .src
            .borrow_mut()
            .set_features_from_text(text, ReadOptions { transform })
            .map_err(|e| e.to_string())?;
        self.cells.borrow_mut().clear();
        for (c, f) in snap {
            c.set_detached(f);
        }
        self.flush(&[]);
        Ok(uids.len())
    }

    /// Use a non-GeoJSON format for `url` loads.
    pub fn set_format(&self, kind: Option<(crate::formats::Kind, crate::formats::FormatReader)>) {
        *self.format.borrow_mut() = kind;
    }
    /// The format wants binary responses.
    pub fn format_is_binary(&self) -> bool {
        self.format
            .borrow()
            .as_ref()
            .is_some_and(|f| f.0.is_binary())
    }
    /// Replace the contents with features read by the installed format
    /// (GeoJSON text when none). On error the source is unchanged.
    pub fn set_from_payload(&self, p: &crate::formats::Payload) -> Result<usize, String> {
        let reader = self.format.borrow().as_ref().map(|f| f.1.clone());
        let Some(reader) = reader else {
            return match p {
                crate::formats::Payload::Text(t) => self.set_from_text(t),
                crate::formats::Payload::Bytes(b) => {
                    self.set_from_text(&String::from_utf8_lossy(b))
                }
            };
        };
        let (data, feature) = self.projections();
        let read = reader(p, &data, &feature)?;
        self.clear();
        let cells: Vec<Rc<FeatureCell>> = read
            .into_iter()
            .map(|(f, styles)| {
                let c = FeatureCell::new(f);
                if let Some(s) = styles {
                    c.set_own_style(Some(StyleDef::Static(s)));
                }
                c
            })
            .collect();
        Ok(self.add_features(&cells))
    }

    // ---- queries (cells) ----
    pub fn features(&self) -> Vec<Rc<FeatureCell>> {
        self.uids().into_iter().map(|u| self.cell(u)).collect()
    }
    pub fn feature_by_id(&self, id: &Id) -> Option<Rc<FeatureCell>> {
        let uid = self.src.borrow().get_feature_by_id(id).map(|(u, _)| u)?;
        Some(self.cell(uid))
    }
    pub fn features_in_extent(&self, e: [f64; 4]) -> Vec<Rc<FeatureCell>> {
        let uids: Vec<Uid> = self
            .src
            .borrow()
            .get_features_in_extent(e)
            .into_iter()
            .map(|(u, _)| u)
            .collect();
        uids.into_iter().map(|u| self.cell(u)).collect()
    }
    pub fn closest_feature(&self, c: [f64; 2]) -> Option<Rc<FeatureCell>> {
        self.closest_feature_filtered(c, &|_| true)
    }
    /// Closest feature accepted by `filter`. The filter runs with no
    /// source borrow held (it may call back into JS).
    pub fn closest_feature_filtered(
        &self,
        c: [f64; 2],
        filter: &dyn Fn(&Rc<FeatureCell>) -> bool,
    ) -> Option<Rc<FeatureCell>> {
        let mut rejected: Vec<Uid> = Vec::new();
        loop {
            let uid = self
                .src
                .borrow()
                .get_closest_feature_with_uid(c, |u, _| !rejected.contains(&u))
                .map(|(u, _)| u)?;
            let cell = self.cell(uid);
            if filter(&cell) {
                return Some(cell);
            }
            rejected.push(uid);
        }
    }
    pub fn extent(&self) -> [f64; 4] {
        self.src.borrow().get_extent()
    }
}

// ---- render conversion cache ----

/// Selection style overrides: feature uid -> style used instead of the
/// feature's own or the layer style.
pub type Highlights = HashMap<Uid, StyleDef>;

struct Entry {
    frev: u64,
    res: f64,
    uses_fn: bool,
    /// Highlight generation the entry was computed with (None = not
    /// highlighted).
    hl: Option<u64>,
    feature: Option<RenderFeature>,
    /// Resolved style geometries (for hit detection).
    geoms: BTreeMap<String, Geometry>,
}

/// Per-layer cache of render features computed through the style.
#[derive(Default)]
pub struct LayerRender {
    entries: HashMap<Uid, Entry>,
    /// Render features in source order (what the renderer draws).
    pub features: Vec<RenderFeature>,
    /// Source uid of each element of `features`.
    pub uids: Vec<Uid>,
    idx: HashMap<Uid, usize>,
    geoms: HashMap<Uid, BTreeMap<String, Geometry>>,
    src_id: u64,
    src_rev: Option<u64>,
    style_gen: u64,
    resolution: f64,
    any_fn: bool,
    max_px: f32,
    hl_gen: u64,
}

fn style_extent_px(st: &FeatureStyle) -> f32 {
    let half = st.stroke.as_ref().map_or(0.0, |s| s.width / 2.0);
    half.max(st.image.as_ref().map_or(0.0, symbol_radius_px))
}

fn compute(
    source: &SourceCell,
    uid: Uid,
    layer_style: &StyleDef,
    res: f64,
    hl: Option<(&StyleDef, u64)>,
) -> Entry {
    let existing = source.existing_cell(uid);
    let own = existing.as_ref().and_then(|c| c.own_style());
    let style = match hl {
        Some((h, _)) => h.clone(),
        None => own.unwrap_or_else(|| layer_style.clone()),
    };
    let uses_fn = style.is_fn();
    let styles = match &style {
        StyleDef::Static(v) => Some(v.clone()),
        StyleDef::Func(f) => {
            let cell = existing.clone().unwrap_or_else(|| source.cell(uid));
            f(&cell, res)
        }
    };
    let (styles, geoms) = match styles {
        Some(v) if v.iter().any(|s| s.geometry_src.is_some()) => {
            let cell = existing.unwrap_or_else(|| source.cell(uid));
            let (v, m) = resolve_style_geometries(v, &cell);
            (Some(v), m)
        }
        v => (v, BTreeMap::new()),
    };
    let shapes = source
        .src
        .borrow()
        .get_feature(uid)
        .and_then(|f| f.geometry.as_ref())
        .map(|g| {
            let mut s = Shapes::default();
            flatten_map(&g.geom, &mut s);
            s
        });
    let feature = match (styles, shapes) {
        (Some(style), Some(shapes)) if !style.is_empty() => {
            let geometries = geoms
                .iter()
                .map(|(k, g)| {
                    let mut s = Shapes::default();
                    flatten_map(&g.geom, &mut s);
                    (k.clone(), s)
                })
                .collect();
            Some(RenderFeature {
                shapes,
                geometries,
                style,
                ..Default::default()
            })
        }
        _ => None,
    };
    Entry {
        frev: source.feature_revision(uid).unwrap_or(0),
        res,
        uses_fn,
        hl: hl.map(|h| h.1),
        feature,
        geoms,
    }
}

impl LayerRender {
    /// Whether `update` must run: source or style changed, or a style
    /// function is in use and the resolution changed.
    pub fn needs_update(
        &self,
        source: Option<&SourceCell>,
        style_gen: u64,
        resolution: f64,
    ) -> bool {
        self.needs_update_hl(source, style_gen, resolution, 0)
    }

    /// [`Self::needs_update`] with the highlight generation (a change of
    /// the selection style set invalidates the cache).
    pub fn needs_update_hl(
        &self,
        source: Option<&SourceCell>,
        style_gen: u64,
        resolution: f64,
        hl_gen: u64,
    ) -> bool {
        let (id, rev) = source.map_or((0, None), |s| (s.id(), Some(s.revision())));
        self.src_id != id
            || self.src_rev != rev
            || self.style_gen != style_gen
            || self.hl_gen != hl_gen
            || (self.any_fn && self.resolution != resolution)
    }

    /// Recompute stale entries. Style functions run only for features
    /// whose revision changed, or when the resolution changed.
    pub fn update(
        &mut self,
        source: &SourceCell,
        layer_style: &StyleDef,
        style_gen: u64,
        resolution: f64,
    ) {
        self.update_hl(
            source,
            layer_style,
            style_gen,
            resolution,
            &Highlights::new(),
            0,
        );
    }

    /// [`Self::update`] with selection style overrides. Entries are reused
    /// unless their highlight state or the generation changed; the features'
    /// own styles are never modified.
    pub fn update_hl(
        &mut self,
        source: &SourceCell,
        layer_style: &StyleDef,
        style_gen: u64,
        resolution: f64,
        highlights: &Highlights,
        hl_gen: u64,
    ) {
        let valid = self.src_id == source.id() && self.style_gen == style_gen;
        let mut old = std::mem::take(&mut self.entries);
        let mut entries = HashMap::new();
        let (mut features, mut uids, mut idx) = (Vec::new(), Vec::new(), HashMap::new());
        let mut geoms = HashMap::new();
        let (mut any_fn, mut max_px) = (false, 0f32);
        for uid in source.uids() {
            let Some(frev) = source.feature_revision(uid) else {
                continue;
            };
            let hl = highlights.get(&uid);
            let reuse = old.remove(&uid).filter(|e| {
                valid
                    && e.frev == frev
                    && (!e.uses_fn || e.res == resolution)
                    && e.hl == hl.map(|_| hl_gen)
            });
            let e = reuse.unwrap_or_else(|| {
                compute(
                    source,
                    uid,
                    layer_style,
                    resolution,
                    hl.map(|h| (h, hl_gen)),
                )
            });
            any_fn |= e.uses_fn;
            if let Some(f) = &e.feature {
                for st in &f.style {
                    max_px = max_px.max(style_extent_px(st));
                }
                idx.insert(uid, features.len());
                if !e.geoms.is_empty() {
                    geoms.insert(uid, e.geoms.clone());
                }
                uids.push(uid);
                features.push(f.clone());
            }
            entries.insert(uid, e);
        }
        *self = Self {
            entries,
            features,
            uids,
            idx,
            geoms,
            src_id: source.id(),
            // Read after evaluation: style functions may have edited
            // features, which then count as seen.
            src_rev: Some(source.revision()),
            style_gen,
            resolution,
            any_fn,
            max_px,
            hl_gen,
        };
    }

    /// Features under `coord` (map units), topmost first. `tolerance_px` is
    /// added to symbol radii and half stroke widths; `resolution` converts
    /// pixels to map units.
    pub fn hit(
        &self,
        source: &SourceCell,
        coord: [f64; 2],
        resolution: f64,
        tolerance_px: f64,
    ) -> Vec<Uid> {
        let tol = if tolerance_px.is_finite() && tolerance_px > 0.0 {
            tolerance_px
        } else {
            0.0
        };
        let r = (self.max_px as f64 + tol) * resolution;
        let ext = [coord[0] - r, coord[1] - r, coord[0] + r, coord[1] + r];
        let b = source.src.borrow();
        let mut hits: Vec<(i32, i32, usize, usize)> = Vec::new();
        for (uid, _) in b.get_features_in_extent(ext) {
            let Some(&fi) = self.idx.get(&uid) else {
                continue;
            };
            let Some(g) = b.get_feature(uid).and_then(|f| f.geometry.as_ref()) else {
                continue;
            };
            let rf = &self.features[fi];
            for (si, st) in rf.style.iter().enumerate() {
                let sg = match &st.geometry {
                    Some(k) => match self.geoms.get(&uid).and_then(|m| m.get(k)) {
                        Some(sg) => &sg.geom,
                        None => continue,
                    },
                    None => &g.geom,
                };
                if style_hits(sg, coord, resolution, tol, st) {
                    hits.push((rf.z_index, st.z_index.unwrap_or(0), fi, si));
                }
            }
        }
        // Same key as `ol_render::raster::draw_order`, reversed.
        hits.sort_by(|a, b| b.cmp(a));
        let mut out: Vec<Uid> = Vec::new();
        for (_, _, fi, _) in hits {
            let u = self.uids[fi];
            if !out.contains(&u) {
                out.push(u);
            }
        }
        out
    }
}

/// Does `st` drawn on `g` cover `c`? Tolerance and symbol size are in
/// pixels; `res` maps pixels to map units.
pub fn style_hits(g: &G<f64>, c: [f64; 2], res: f64, tol_px: f64, st: &FeatureStyle) -> bool {
    let half = st.stroke.as_ref().map_or(0.0, |s| s.width as f64 / 2.0);
    match g {
        G::Point(_) | G::MultiPoint(_) => {
            let Some(img) = &st.image else {
                return false;
            };
            if let ImageStyle::Icon(icon) = img {
                // Hit area = scaled icon box (declared size only).
                let Some(b) = icon_hit_box(icon) else {
                    return false;
                };
                let pts: Vec<Coord<f64>> = match g {
                    G::Point(p) => vec![p.0],
                    G::MultiPoint(m) => m.0.iter().map(|p| p.0).collect(),
                    _ => vec![],
                };
                let t = tol_px;
                return pts.iter().any(|p| {
                    // Screen y is down; map y is up.
                    let dx = (c[0] - p.x) / res;
                    let dy = -(c[1] - p.y) / res;
                    dx >= b[0] as f64 - t
                        && dx <= b[2] as f64 + t
                        && dy >= b[1] as f64 - t
                        && dy <= b[3] as f64 + t
                });
            }
            let r = symbol_radius_px(img) as f64;
            query::distance_to_point(g, c).is_some_and(|d| d <= (r + tol_px) * res)
        }
        G::LineString(_) | G::MultiLineString(_) | G::Line(_) => {
            st.stroke.is_some()
                && query::closest_segment_point(g, c)
                    .is_some_and(|h| h.distance <= (half + tol_px) * res)
        }
        G::Polygon(_) | G::MultiPolygon(_) | G::Rect(_) | G::Triangle(_) => {
            if st.fill.is_some() {
                // 0 inside; otherwise the distance to the outline.
                let reach = tol_px + if st.stroke.is_some() { half } else { 0.0 };
                query::distance_to_point(g, c).is_some_and(|d| d <= reach * res)
            } else {
                st.stroke.is_some()
                    && query::closest_segment_point(g, c)
                        .is_some_and(|h| h.distance <= (half + tol_px) * res)
            }
        }
        G::GeometryCollection(gc) => gc.0.iter().any(|m| style_hits(m, c, res, tol_px, st)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geomjson::from_kind_coords;
    use crate::style_spec::{circle, default_style, fill, stroke, StrokeOpts};
    use ol_render::style::{Fill, ImageStyle};
    use serde_json::json;
    use std::cell::Cell as StdCell;

    fn feat(kind: &str, coords: Value) -> Rc<FeatureCell> {
        FeatureCell::new(Feature::with_geometry(
            from_kind_coords(kind, &coords).unwrap(),
        ))
    }

    fn static_style() -> StyleDef {
        StyleDef::Static(default_style())
    }

    fn render(src: &SourceCell, st: &StyleDef, res: f64) -> LayerRender {
        let mut lr = LayerRender::default();
        lr.update(src, st, 0, res);
        lr
    }

    #[test]
    fn feature_cell_shares_state_with_source() {
        let s = SourceCell::new();
        let f = feat("Point", json!([1.0, 2.0]));
        f.set("a", json!(1));
        assert!(s.add_feature(&f));
        assert!(!s.add_feature(&f));
        assert_eq!(f.uid(), Some(1));
        let r0 = s.revision();
        f.set("a", json!(2));
        assert!(s.revision() > r0);
        // another handle on the same feature sees the edit
        assert_eq!(s.features()[0].get("a"), Some(json!(2)));
        // geometry edit re-indexes
        f.set_geometry(Some(
            from_kind_coords("Point", &json!([100.0, 100.0])).unwrap(),
        ));
        assert!(s.features_in_extent([0.0, 0.0, 5.0, 5.0]).is_empty());
        assert_eq!(s.features_in_extent([99.0, 99.0, 101.0, 101.0]).len(), 1);
        assert_eq!(s.extent(), [100.0, 100.0, 100.0, 100.0]);
    }

    #[test]
    fn remove_detaches_and_clear_detaches() {
        let s = SourceCell::new();
        let (a, b) = (
            feat("Point", json!([0.0, 0.0])),
            feat("Point", json!([1.0, 1.0])),
        );
        s.add_features(&[a.clone(), b.clone()]);
        assert!(s.remove_feature(&a));
        assert_eq!(a.uid(), None);
        assert!(a.geometry().is_some());
        assert!(!s.remove_feature(&a));
        s.clear();
        assert_eq!(b.uid(), None);
        assert!(b.geometry().is_some());
        assert!(s.features().is_empty());
    }

    #[test]
    fn duplicate_id_rejected_and_by_id() {
        let s = SourceCell::new();
        let (a, b) = (
            feat("Point", json!([0.0, 0.0])),
            feat("Point", json!([1.0, 1.0])),
        );
        a.set_id(Some(Id::String("x".into())));
        b.set_id(Some(Id::String("x".into())));
        assert!(s.add_feature(&a));
        assert!(!s.add_feature(&b));
        assert_eq!(b.uid(), None);
        assert!(s.feature_by_id(&Id::String("x".into())).is_some());
        assert!(s.feature_by_id(&Id::String("y".into())).is_none());
    }

    #[test]
    fn events_are_delivered_after_the_operation() {
        let s = SourceCell::new();
        let log: Rc<RefCell<Vec<String>>> = Rc::default();
        for t in [
            "addfeature",
            "removefeature",
            "changefeature",
            "clear",
            "change",
        ] {
            let l = log.clone();
            s.on(
                t,
                Rc::new(move |t, c| l.borrow_mut().push(format!("{t}:{}", c.is_some()))),
            );
        }
        let f = feat("Point", json!([0.0, 0.0]));
        s.add_feature(&f);
        f.set("k", json!(1));
        s.remove_feature(&f);
        s.clear();
        assert_eq!(
            *log.borrow(),
            [
                "addfeature:true",
                "change:false",
                "changefeature:true",
                "change:false",
                "removefeature:true",
                "change:false",
                "clear:false",
                "change:false"
            ]
        );
    }

    #[test]
    fn feature_projection_follows_view_lazily() {
        let s = SourceCell::new();
        let text = r#"{"type":"FeatureCollection","features":[
            {"type":"Feature","properties":{},"geometry":{"type":"Point","coordinates":[10,20]}}]}"#;
        s.set_url("x.json");
        // Attached to a 4326 view after creation: no conversion.
        s.set_view_projection("EPSG:4326");
        assert_eq!(s.projections().1, "EPSG:4326");
        assert_eq!(s.set_from_text(text), Ok(1));
        let e = s.features()[0].geometry().unwrap().extent();
        assert!((e[0] - 10.0).abs() < 1e-9 && (e[1] - 20.0).abs() < 1e-9);
        // A pinned feature projection wins over the view.
        s.set_feature_projection(Some("EPSG:3857"));
        s.set_view_projection("EPSG:4326");
        assert_eq!(s.projections().1, "EPSG:3857");
        s.set_feature_projection(None);
        assert_eq!(s.projections().1, "EPSG:4326");
        // A view projection change makes a started url load again.
        assert!(s.pending_load().is_some());
        assert!(s.pending_load().is_none());
        s.set_view_projection("EPSG:3857");
        assert!(s.pending_load().is_some());
    }

    #[test]
    fn loads_geojson_with_projection() {
        let s = SourceCell::new();
        let text = r#"{"type":"FeatureCollection","features":[
            {"type":"Feature","properties":{"n":1},"geometry":{"type":"Point","coordinates":[180,0]}}]}"#;
        assert_eq!(s.set_from_text(text), Ok(1));
        let g = s.features()[0].geometry().unwrap();
        assert!((g.extent()[0] - 20037508.342789244).abs() < 1e-3);
        // already in map projection: no conversion
        s.set_projections("EPSG:3857", "EPSG:3857");
        s.set_from_text(text).unwrap();
        assert_eq!(s.features()[0].geometry().unwrap().extent()[0], 180.0);
        assert!(s.set_from_text("nope").is_err());
        assert_eq!(s.features().len(), 1);
    }

    #[test]
    fn pending_load_follows_url() {
        let s = SourceCell::new();
        assert!(s.pending_load().is_none());
        s.set_url("a.json");
        let (u, g) = s.pending_load().unwrap();
        assert_eq!(u, "a.json");
        assert!(s.pending_load().is_none());
        s.set_url("b.json");
        assert!(!s.is_current_load(g));
        assert_eq!(s.pending_load().unwrap().0, "b.json");
    }

    #[test]
    fn style_cache_by_revision_and_resolution() {
        let s = SourceCell::new();
        let (a, b) = (
            feat("Point", json!([0.0, 0.0])),
            feat("Point", json!([50.0, 0.0])),
        );
        s.add_features(&[a.clone(), b.clone()]);
        let calls = Rc::new(StdCell::new(0));
        let c = calls.clone();
        let st = StyleDef::Func(Rc::new(move |_, _| {
            c.set(c.get() + 1);
            Some(default_style())
        }));
        let mut lr = LayerRender::default();
        assert!(lr.needs_update(Some(&s), 0, 1.0));
        lr.update(&s, &st, 0, 1.0);
        assert_eq!(calls.get(), 2);
        // pan frame: same resolution, nothing changes
        assert!(!lr.needs_update(Some(&s), 0, 1.0));
        // zoom: re-evaluated
        assert!(lr.needs_update(Some(&s), 0, 2.0));
        lr.update(&s, &st, 0, 2.0);
        assert_eq!(calls.get(), 4);
        // one feature edited: only it is re-evaluated
        a.set("k", json!(1));
        assert!(lr.needs_update(Some(&s), 0, 2.0));
        lr.update(&s, &st, 0, 2.0);
        assert_eq!(calls.get(), 5);
        // layer style change re-evaluates all
        lr.update(&s, &st, 1, 2.0);
        assert_eq!(calls.get(), 7);
        assert_eq!(lr.features.len(), 2);
    }

    #[test]
    fn style_geometry_resolves_per_feature_and_caches_by_revision() {
        use ol_geom::geo_types::Geometry as GG;
        let f = feat(
            "Polygon",
            json!([[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 0.0]]]),
        );
        let s = SourceCell::new();
        s.add_feature(&f);
        let calls = Rc::new(StdCell::new(0));
        let c2 = calls.clone();
        let vertices = StyleGeometry::Func(Rc::new(move |cell| {
            c2.set(c2.get() + 1);
            let g = cell.geometry()?;
            let GG::Polygon(p) = &g.geom else { return None };
            Some(Geometry::new(GG::MultiPoint(
                p.exterior()
                    .0
                    .iter()
                    .copied()
                    .map(ol_geom::geo_types::Point)
                    .collect::<Vec<_>>()
                    .into(),
            )))
        }));
        let mut dots = red_circle(3.0);
        dots.geometry_src = Some(vertices.into_source());
        let st = StyleDef::Static(vec![default_style().remove(0), dots]);
        let lr = render(&s, &st, 1.0);
        let rf = &lr.features[0];
        assert_eq!(rf.style[1].geometry.as_deref(), Some("style-geometry-1"));
        assert!(rf.style[0].geometry.is_none());
        assert_eq!(rf.geometries["style-geometry-1"].points.len(), 4);
        assert_eq!(calls.get(), 1);
        // A vertex is hit through the second style only.
        assert_eq!(lr.hit(&s, [10.0, 0.0], 1.0, 0.0).len(), 1);
        // Feature edit: new revision re-resolves.
        f.set_geometry(Some(
            from_kind_coords(
                "Polygon",
                &json!([[[0.0, 0.0], [5.0, 0.0], [0.0, 5.0], [0.0, 0.0]]]),
            )
            .unwrap(),
        ));
        let mut lr = lr;
        lr.update(&s, &st, 0, 1.0);
        assert_eq!(calls.get(), 2);
        lr.update(&s, &st, 0, 1.0);
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn style_geometry_property_and_static() {
        let f = feat("Point", json!([1.0, 2.0]));
        f.set("alt", json!({"type": "Point", "coordinates": [7.0, 8.0]}));
        let g = StyleGeometry::Property("alt".into()).resolve(&f).unwrap();
        assert_eq!(g.extent()[0], 7.0);
        assert!(StyleGeometry::Property("nope".into()).resolve(&f).is_none());
        assert_eq!(
            StyleGeometry::Property("geometry".into())
                .resolve(&f)
                .unwrap()
                .extent()[0],
            1.0
        );
        let st = StyleGeometry::Static(g);
        assert_eq!(st.resolve(&f).unwrap().extent()[1], 8.0);
        let mut s = red_circle(2.0);
        s.geometry_src = Some(StyleGeometry::Property("nope".into()).into_source());
        let (out, m) = resolve_style_geometries(vec![s], &f);
        assert!(m.is_empty());
        assert!(out[0].geometry.is_some());
    }

    #[test]
    fn closest_with_filter() {
        let s = SourceCell::new();
        let (a, b) = (
            feat("Point", json!([0.0, 0.0])),
            feat("Point", json!([10.0, 0.0])),
        );
        b.set("ok", json!(true));
        s.add_features(&[a, b]);
        assert_eq!(s.closest_feature(c0()).unwrap().uid(), Some(1));
        let f = s.closest_feature_filtered(c0(), &|f| f.get("ok").is_some());
        assert_eq!(f.unwrap().uid(), Some(2));
        assert!(s.closest_feature_filtered(c0(), &|_| false).is_none());
    }

    fn c0() -> [f64; 2] {
        [1.0, 0.0]
    }

    #[test]
    fn static_style_ignores_resolution() {
        let s = SourceCell::new();
        s.add_feature(&feat("Point", json!([0.0, 0.0])));
        let lr = render(&s, &static_style(), 1.0);
        assert!(!lr.needs_update(Some(&s), 0, 50.0));
    }

    #[test]
    fn null_style_hides_and_own_style_overrides() {
        let s = SourceCell::new();
        let (a, b) = (
            feat("Point", json!([0.0, 0.0])),
            feat("Point", json!([9.0, 9.0])),
        );
        s.add_features(&[a.clone(), b.clone()]);
        let hide = StyleDef::Func(Rc::new(|f, _| f.get("hide").is_none().then(default_style)));
        a.set("hide", json!(true));
        let lr = render(&s, &hide, 1.0);
        assert_eq!(lr.features.len(), 1);
        // own style wins over the layer function
        a.set_own_style(Some(static_style()));
        let lr = render(&s, &hide, 1.0);
        assert_eq!(lr.features.len(), 2);
        assert_eq!(lr.uids, vec![1, 2]);
    }

    #[test]
    fn feature_to_render_conversion_uses_map_coordinates() {
        let s = SourceCell::new();
        s.add_feature(&feat(
            "Polygon",
            json!([[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 0.0]]]),
        ));
        s.add_feature(&feat("MultiPoint", json!([[1.0, 2.0], [3.0, 4.0]])));
        let lr = render(&s, &static_style(), 1.0);
        assert_eq!(lr.features[0].shapes.polygons[0][0][1], [10.0, 0.0]);
        assert_eq!(lr.features[1].shapes.points, vec![[1.0, 2.0], [3.0, 4.0]]);
    }

    fn red_circle(radius: f64) -> FeatureStyle {
        FeatureStyle {
            image: Some(ImageStyle::Circle(
                circle(Some(radius), Some(fill(Some("red")).unwrap()), None).unwrap(),
            )),
            ..Default::default()
        }
    }

    #[test]
    fn point_hit_uses_symbol_radius_tolerance_and_resolution() {
        let s = SourceCell::new();
        s.add_feature(&feat("Point", json!([1000.0, 1000.0])));
        let st = StyleDef::Static(vec![red_circle(6.0)]);
        let lr = render(&s, &st, 10.0);
        // 6 px radius at 10 m/px = 60 m
        assert_eq!(lr.hit(&s, [1050.0, 1000.0], 10.0, 0.0).len(), 1);
        assert!(lr.hit(&s, [1070.0, 1000.0], 10.0, 0.0).is_empty());
        // tolerance of 2 px adds 20 m
        assert_eq!(lr.hit(&s, [1070.0, 1000.0], 10.0, 2.0).len(), 1);
        assert!(lr.hit(&s, [1090.0, 1000.0], 10.0, 2.0).is_empty());
    }

    #[test]
    fn line_and_polygon_hits() {
        let s = SourceCell::new();
        s.add_feature(&feat("LineString", json!([[0.0, 0.0], [100.0, 0.0]])));
        s.add_feature(&feat(
            "Polygon",
            json!([[
                [200.0, 0.0],
                [300.0, 0.0],
                [300.0, 100.0],
                [200.0, 100.0],
                [200.0, 0.0]
            ]]),
        ));
        let lr = render(&s, &static_style(), 1.0);
        // line: half stroke 0.625 px
        assert_eq!(lr.hit(&s, [50.0, 0.5], 1.0, 0.0).len(), 1);
        assert!(lr.hit(&s, [50.0, 3.0], 1.0, 0.0).is_empty());
        assert_eq!(lr.hit(&s, [50.0, 3.0], 1.0, 3.0).len(), 1);
        // polygon: inside hits via fill, outside does not
        assert_eq!(lr.hit(&s, [250.0, 50.0], 1.0, 0.0), vec![2]);
        assert!(lr.hit(&s, [250.0, 150.0], 1.0, 0.0).is_empty());
    }

    #[test]
    fn unfilled_polygon_hits_only_on_outline_and_unstyled_parts_miss() {
        let s = SourceCell::new();
        s.add_feature(&feat(
            "Polygon",
            json!([[
                [0.0, 0.0],
                [100.0, 0.0],
                [100.0, 100.0],
                [0.0, 100.0],
                [0.0, 0.0]
            ]]),
        ));
        let line_only = StyleDef::Static(vec![FeatureStyle {
            stroke: Some(stroke(&StrokeOpts::default()).unwrap()),
            ..Default::default()
        }]);
        let lr = render(&s, &line_only, 1.0);
        assert!(lr.hit(&s, [50.0, 50.0], 1.0, 0.0).is_empty());
        assert_eq!(lr.hit(&s, [50.0, 0.2], 1.0, 0.0).len(), 1);
        // point without image is not drawn, so not hit
        let p = SourceCell::new();
        p.add_feature(&feat("Point", json!([0.0, 0.0])));
        let no_img = StyleDef::Static(vec![FeatureStyle {
            fill: Some(Fill::default()),
            ..Default::default()
        }]);
        assert!(render(&p, &no_img, 1.0)
            .hit(&p, [0.0, 0.0], 1.0, 5.0)
            .is_empty());
    }

    #[test]
    fn hits_are_topmost_first_by_style_z_then_order() {
        let s = SourceCell::new();
        for _ in 0..3 {
            s.add_feature(&feat("Point", json!([0.0, 0.0])));
        }
        let lr_style = StyleDef::Func(Rc::new(|f, _| {
            let z = if f.uid() == Some(1) { 5 } else { 0 };
            let mut st = red_circle(5.0);
            st.z_index = Some(z);
            Some(vec![st])
        }));
        let lr = render(&s, &lr_style, 1.0);
        // uid 1 has the highest z so it is on top; then later input first
        assert_eq!(lr.hit(&s, [0.0, 0.0], 1.0, 0.0), vec![1, 3, 2]);
    }

    #[test]
    fn icon_hit_box_and_text_only_style() {
        use ol_render::style::{IconStyle, TextStyle};
        let s = SourceCell::new();
        s.add_feature(&feat("Point", json!([0.0, 0.0])));
        let icon = FeatureStyle {
            image: Some(ImageStyle::Icon(IconStyle {
                img_size: Some([20.0, 10.0]),
                scale: [2.0, 2.0],
                ..Default::default()
            })),
            ..Default::default()
        };
        let lr = render(&s, &StyleDef::Static(vec![icon]), 1.0);
        // Box is x in [-20, 20], y in [-10, 10] px around the point.
        assert_eq!(lr.hit(&s, [19.0, 9.0], 1.0, 0.0).len(), 1);
        assert_eq!(lr.hit(&s, [-19.0, -9.0], 1.0, 0.0).len(), 1);
        assert!(lr.hit(&s, [22.0, 0.0], 1.0, 0.0).is_empty());
        assert!(lr.hit(&s, [0.0, 12.0], 1.0, 0.0).is_empty());
        // An icon without a known size cannot be hit; text alone is never hit.
        let unsized_icon = FeatureStyle {
            image: Some(ImageStyle::Icon(IconStyle::default())),
            ..Default::default()
        };
        let text = FeatureStyle {
            text: Some(TextStyle {
                text: "x".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let st = StyleDef::Static(vec![unsized_icon, text]);
        assert!(render(&s, &st, 1.0)
            .hit(&s, [0.0, 0.0], 1.0, 3.0)
            .is_empty());
    }

    #[test]
    fn text_from_style_function_is_cached_per_feature_revision() {
        use ol_render::style::TextStyle;
        let s = SourceCell::new();
        let a = feat("Point", json!([0.0, 0.0]));
        let b = feat("Point", json!([5.0, 0.0]));
        s.add_feature(&a);
        s.add_feature(&b);
        let calls = Rc::new(StdCell::new(0));
        let c2 = calls.clone();
        let st = StyleDef::Func(Rc::new(move |f, _| {
            c2.set(c2.get() + 1);
            Some(vec![FeatureStyle {
                text: Some(TextStyle {
                    text: format!("f{}", f.uid().unwrap()),
                    ..Default::default()
                }),
                ..Default::default()
            }])
        }));
        let mut lr = render(&s, &st, 1.0);
        assert_eq!(calls.get(), 2);
        let t = |lr: &LayerRender, i: usize| lr.features[i].style[0].text.clone().unwrap().text;
        assert_eq!((t(&lr, 0), t(&lr, 1)), ("f1".into(), "f2".into()));
        // Unchanged: no re-evaluation. Changed feature: only it re-runs.
        lr.update(&s, &st, 0, 1.0);
        assert_eq!(calls.get(), 2);
        b.set("k", json!(1));
        lr.update(&s, &st, 0, 1.0);
        assert_eq!(calls.get(), 3);
    }

    #[test]
    fn moved_feature_is_hit_at_new_position_after_update() {
        let s = SourceCell::new();
        let f = feat("Point", json!([0.0, 0.0]));
        s.add_feature(&f);
        let st = StyleDef::Static(vec![red_circle(5.0)]);
        let mut lr = render(&s, &st, 1.0);
        f.set_geometry(Some(
            from_kind_coords("Point", &json!([500.0, 0.0])).unwrap(),
        ));
        assert!(lr.needs_update(Some(&s), 0, 1.0));
        lr.update(&s, &st, 0, 1.0);
        assert!(lr.hit(&s, [0.0, 0.0], 1.0, 0.0).is_empty());
        assert_eq!(lr.hit(&s, [500.0, 0.0], 1.0, 0.0).len(), 1);
    }
}
