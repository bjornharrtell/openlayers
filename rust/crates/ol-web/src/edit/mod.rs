//! Adapters putting the pure editing interactions (`ol-edit-select`,
//! `ol-edit-draw`) into the map's interaction set, plus the shared state
//! they need: the map's layers, snapping, selection styles, the sketch
//! overlay and the cursor.
//!
//! * Each interaction is a `*Shared` struct (options, the pure state
//!   machine, listeners) behind an `Rc`; a small adapter implementing
//!   `ol_core::interaction::Interaction` owns another `Rc` of it, so the JS
//!   wrapper, the adapter and the [`EditEnv`] all see the same state.
//! * Listener calls are deferred: the adapters queue them with [`defer`]
//!   while the interaction set is borrowed, and the host runs them with
//!   [`run_deferred`] once no borrow is held.
//! * The pure crates address features by `(layer uid, source uid)`; the
//!   `hit` module maps those to the facade's `FeatureCell`s.
pub mod cond;
pub mod hit;
mod interactions;

pub use interactions::*;

use crate::logic::LayerSet;
use crate::vector::{FeatureCell, Highlights};
use hit::{cell_of, hit_of};
use ol_core::Coordinate;
use ol_edit_draw::{DrawEventKind, ModifyEventKind};
use ol_edit_select::{Hit, TranslateKind};
use ol_geom::Geometry;
use ol_render::shapes::{flatten_map, Shapes};
use ol_render::style::{FeatureStyle, RenderFeature, VectorLayerData};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

/// Canvas cursor requested by the edit interactions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Cursor {
    #[default]
    Default,
    Pointer,
    Crosshair,
}

impl Cursor {
    /// The CSS `cursor` value (empty = the default).
    pub fn css(self) -> &'static str {
        match self {
            Cursor::Default => "",
            Cursor::Pointer => "pointer",
            Cursor::Crosshair => "crosshair",
        }
    }
}

// ---- deferred callbacks ----

type Deferred = Box<dyn FnOnce()>;

thread_local! {
    static DEFERRED: RefCell<Vec<Deferred>> = const { RefCell::new(Vec::new()) };
}

/// Queue a callback for [`run_deferred`].
pub fn defer(f: impl FnOnce() + 'static) {
    DEFERRED.with(|d| d.borrow_mut().push(Box::new(f)));
}

/// Run queued callbacks in order (callbacks may queue more).
pub fn run_deferred() {
    loop {
        let next = DEFERRED.with(|d| {
            let mut d = d.borrow_mut();
            (!d.is_empty()).then(|| d.remove(0))
        });
        match next {
            Some(f) => f(),
            None => break,
        }
    }
}

// ---- events ----

/// An event of an edit interaction, with JS-facing feature handles.
#[derive(Clone)]
pub enum EditEvent {
    Select {
        selected: Vec<Rc<FeatureCell>>,
        deselected: Vec<Rc<FeatureCell>>,
        pixel: Coordinate,
        coordinate: Coordinate,
    },
    Translate {
        kind: TranslateKind,
        features: Vec<Rc<FeatureCell>>,
        coordinate: Coordinate,
        start_coordinate: Coordinate,
        delta: Coordinate,
        pixel: Coordinate,
    },
    Draw {
        kind: DrawEventKind,
        feature: Rc<FeatureCell>,
    },
    Modify {
        kind: ModifyEventKind,
        features: Vec<Rc<FeatureCell>>,
    },
}

impl EditEvent {
    /// The JS event type name (`select`, `translatestart`, ...).
    pub fn type_name(&self) -> &'static str {
        match self {
            EditEvent::Select { .. } => "select",
            EditEvent::Translate { kind, .. } => match kind {
                TranslateKind::Start => "translatestart",
                TranslateKind::Translating => "translating",
                TranslateKind::End => "translateend",
            },
            EditEvent::Draw { kind, .. } => match kind {
                DrawEventKind::Start => "drawstart",
                DrawEventKind::End => "drawend",
                DrawEventKind::Abort => "drawabort",
            },
            EditEvent::Modify { kind, .. } => match kind {
                ModifyEventKind::Start => "modifystart",
                ModifyEventKind::End => "modifyend",
            },
        }
    }
}

pub type EditListener = Rc<dyn Fn(&EditEvent)>;

struct Entry {
    key: u32,
    typ: String,
    f: EditListener,
    once: bool,
    tag: Option<Rc<dyn Any>>,
}

/// Listener list with keys. A listener may carry an opaque `tag` (the JS
/// function) so it can be found again by `un(type, fn)`.
#[derive(Default)]
pub struct Emitter {
    listeners: RefCell<Vec<Entry>>,
    next: Cell<u32>,
}

impl Emitter {
    pub fn on(&self, typ: &str, f: EditListener, once: bool) -> u32 {
        self.on_tagged(typ, f, once, None)
    }
    pub fn on_tagged(
        &self,
        typ: &str,
        f: EditListener,
        once: bool,
        tag: Option<Rc<dyn Any>>,
    ) -> u32 {
        let key = self.next.get() + 1;
        self.next.set(key);
        self.listeners.borrow_mut().push(Entry {
            key,
            typ: typ.to_string(),
            f,
            once,
            tag,
        });
        key
    }
    pub fn un(&self, key: u32) -> bool {
        let mut l = self.listeners.borrow_mut();
        let n = l.len();
        l.retain(|e| e.key != key);
        l.len() != n
    }
    /// Key of the first listener of `typ` whose tag satisfies `pred`.
    pub fn find(&self, typ: &str, pred: &dyn Fn(&dyn Any) -> bool) -> Option<u32> {
        self.listeners
            .borrow()
            .iter()
            .find(|e| e.typ == typ && e.tag.as_ref().is_some_and(|t| pred(&**t)))
            .map(|e| e.key)
    }
    pub fn has_listeners(&self) -> bool {
        !self.listeners.borrow().is_empty()
    }
    /// Call the listeners of the event's type (no borrow is held).
    pub fn emit(&self, ev: &EditEvent) {
        let t = ev.type_name();
        let fs: Vec<EditListener> = {
            let mut l = self.listeners.borrow_mut();
            let fs = l
                .iter()
                .filter(|e| e.typ == t)
                .map(|e| e.f.clone())
                .collect();
            l.retain(|e| !(e.typ == t && e.once));
            fs
        };
        for f in fs {
            f(ev);
        }
    }
    /// Queue the event for [`run_deferred`].
    pub fn defer_emit(self: &Rc<Self>, ev: EditEvent) {
        let me = self.clone();
        defer(move || me.emit(&ev));
    }
}

// ---- features of a collection-like option ----

/// `features` option of Translate/Modify/Snap: the live selection of a
/// Select, or a fixed list.
#[derive(Clone)]
pub enum FeatureList {
    Select(Rc<SelectShared>),
    Fixed(Vec<Rc<FeatureCell>>),
}

impl FeatureList {
    /// Current features that still exist.
    pub fn cells(&self, layers: Option<&LayerSet>) -> Vec<Rc<FeatureCell>> {
        match (self, layers) {
            (FeatureList::Fixed(v), _) => v.iter().filter(|c| c.uid().is_some()).cloned().collect(),
            (FeatureList::Select(s), Some(l)) => s.cells(l),
            (FeatureList::Select(_), None) => Vec::new(),
        }
    }
    pub fn hits(&self, layers: &LayerSet) -> Vec<Hit> {
        match self {
            FeatureList::Select(s) => s.sel.borrow().get_hits().to_vec(),
            FeatureList::Fixed(v) => v.iter().filter_map(|c| hit_of(layers, c)).collect(),
        }
    }
}

// ---- the environment of a map's edit interactions ----

/// What the edit interactions of a map share. Handles are attached while
/// their interaction is in the map's set.
pub trait EditHandle {
    fn is_active(&self) -> bool;
    /// Added to / removed from a map's set.
    fn attach(&self, _env: &Rc<EditEnv>) {}
    fn detach(&self) {}
    /// The map's layers changed (None on detach).
    fn set_layers(&self, _layers: Option<Rc<LayerSet>>) {}
    /// Pointer cancel: abort drags and drawings.
    fn cancel(&self) {}
    fn cursor(&self) -> Option<Cursor> {
        None
    }
    /// Whether the interaction draws on the sketch overlay.
    fn has_sketch(&self) -> bool {
        false
    }
    /// Sketch features to draw on the overlay slot (active interactions).
    fn sketch(&self, _out: &mut Vec<RenderFeature>) {}
    fn as_rc_any(self: Rc<Self>) -> Rc<dyn Any>;
}

/// Link of a handle to the env it is attached to.
#[derive(Default)]
pub struct EnvLink(RefCell<Weak<EditEnv>>);

impl EnvLink {
    pub fn set(&self, env: Option<&Rc<EditEnv>>) {
        *self.0.borrow_mut() = env.map_or_else(Weak::new, Rc::downgrade);
    }
    pub fn get(&self) -> Option<Rc<EditEnv>> {
        self.0.borrow().upgrade()
    }
    pub fn mark_sketch(&self) {
        if let Some(e) = self.get() {
            e.sketch_dirty.set(true);
        }
    }
}

#[derive(Default)]
pub struct EditEnv {
    layers: RefCell<Option<Rc<LayerSet>>>,
    view: RefCell<Option<Rc<crate::logic::ViewCell>>>,
    handles: RefCell<Vec<Rc<dyn EditHandle>>>,
    sketch_dirty: Cell<bool>,
    hl_sig: RefCell<Vec<(usize, u64, u64)>>,
    me: RefCell<Weak<EditEnv>>,
}

impl EditEnv {
    pub fn new() -> Rc<Self> {
        let e = Rc::new(Self::default());
        *e.me.borrow_mut() = Rc::downgrade(&e);
        e
    }

    pub fn layers(&self) -> Option<Rc<LayerSet>> {
        self.layers.borrow().clone()
    }
    pub fn view(&self) -> Option<Rc<crate::logic::ViewCell>> {
        self.view.borrow().clone()
    }
    /// Set the map's layers and view (also pushed to attached handles).
    pub fn set_context(
        &self,
        layers: Option<Rc<LayerSet>>,
        view: Option<Rc<crate::logic::ViewCell>>,
    ) {
        *self.layers.borrow_mut() = layers.clone();
        *self.view.borrow_mut() = view;
        let hs = self.handles.borrow().clone();
        for h in hs {
            h.set_layers(layers.clone());
        }
        self.sketch_dirty.set(true);
    }
    pub fn set_layers(&self, layers: Option<Rc<LayerSet>>) {
        let view = self.view();
        self.set_context(layers, view);
    }

    pub fn attach_handle(&self, h: Rc<dyn EditHandle>) {
        if let Some(me) = self.me.borrow().upgrade() {
            h.attach(&me);
        }
        h.set_layers(self.layers());
        self.handles.borrow_mut().push(h);
        self.sketch_dirty.set(true);
    }
    pub fn detach_handle(&self, h: &Rc<dyn EditHandle>) {
        self.handles
            .borrow_mut()
            .retain(|x| !std::ptr::addr_eq(Rc::as_ptr(x), Rc::as_ptr(h)));
        h.detach();
        h.set_layers(None);
        self.sketch_dirty.set(true);
    }

    fn of<T: 'static>(&self) -> Vec<Rc<T>> {
        let hs = self.handles.borrow().clone();
        hs.into_iter()
            .filter_map(|h| h.as_rc_any().downcast::<T>().ok())
            .collect()
    }
    /// Select interactions of the map, in set order.
    pub fn selects(&self) -> Vec<Rc<SelectShared>> {
        self.of()
    }
    pub fn snaps(&self) -> Vec<Rc<SnapShared>> {
        self.of()
    }

    /// Snap `c` against the active Snap interactions. `own` is the source
    /// the caller has borrowed (it is read through `own_src`, not borrowed
    /// again).
    pub fn snap_at(
        &self,
        own_cell: &Rc<crate::vector::SourceCell>,
        own_src: &ol_source::VectorSource,
        c: Coordinate,
        res: f64,
        exclude: &[ol_source::Uid],
    ) -> Option<ol_edit_draw::SnapResult> {
        let layers = self.layers();
        for s in self.snaps().iter().filter(|s| s.is_active()) {
            let cells = s.sources(layers.as_deref());
            let mut guards = Vec::new();
            let mut use_own = false;
            for sc in &cells {
                if Rc::ptr_eq(sc, own_cell) {
                    use_own = true;
                } else if let Ok(g) = sc.src.try_borrow() {
                    guards.push(g);
                }
            }
            let mut refs: Vec<&ol_source::VectorSource> = guards.iter().map(|g| &**g).collect();
            if use_own {
                refs.push(own_src);
            }
            if let Some(r) = s.snap.borrow().snap_excluding(&refs, c, res, exclude) {
                return Some(r);
            }
        }
        None
    }

    /// Abort drags and drawings (pointer cancel).
    pub fn cancel(&self) {
        let hs = self.handles.borrow().clone();
        for h in hs {
            h.cancel();
        }
        run_deferred();
    }

    /// Apply the selection styles to the layers (render time only; feature
    /// styles are untouched). Cheap when nothing changed.
    pub fn sync(&self) {
        let Some(layers) = self.layers() else {
            return;
        };
        let mut sig = Vec::new();
        let mut per_layer: HashMap<u32, Highlights> = HashMap::new();
        for s in self.selects().iter().filter(|s| s.is_active()) {
            let Some(style) = s.style.borrow().clone() else {
                continue;
            };
            let sel = s.sel.borrow();
            sig.push((Rc::as_ptr(s) as usize, s.style_gen.get(), sel.revision()));
            for h in sel.get_hits() {
                per_layer
                    .entry(h.layer)
                    .or_default()
                    .insert(h.uid, style.clone());
            }
        }
        let changed = *self.hl_sig.borrow() != sig;
        *self.hl_sig.borrow_mut() = sig;
        for l in layers.ordered() {
            let h = per_layer.remove(&l.uid()).unwrap_or_default();
            l.set_highlights(h, changed);
        }
    }

    /// Run queued listener calls (no borrow may be held).
    pub fn run_deferred(&self) {
        run_deferred();
    }

    /// Requested canvas cursor.
    pub fn cursor(&self) -> Cursor {
        let hs = self.handles.borrow().clone();
        let mut cur = Cursor::Default;
        for h in hs.iter().filter(|h| h.is_active()) {
            match h.cursor() {
                Some(Cursor::Crosshair) => return Cursor::Crosshair,
                Some(c) => cur = c,
                None => {}
            }
        }
        cur
    }

    /// Whether an active interaction needs the sketch overlay slot.
    pub fn wants_sketch(&self) -> bool {
        self.handles.borrow().iter().any(|h| h.has_sketch())
    }

    /// Whether the sketch overlay changed since the last call.
    pub fn take_sketch_dirty(&self) -> bool {
        self.sketch_dirty.replace(false)
    }

    /// Content of the sketch overlay slot.
    pub fn sketch_data(&self) -> VectorLayerData {
        let mut features = Vec::new();
        let hs = self.handles.borrow().clone();
        for h in hs.iter().filter(|h| h.is_active()) {
            h.sketch(&mut features);
        }
        VectorLayerData {
            features,
            opacity: 1.0,
        }
    }
}

/// A render feature for `g` (or a single point) with `style`.
pub fn sketch_feature(
    g: Option<&Geometry>,
    point: Option<Coordinate>,
    style: &[FeatureStyle],
) -> Option<RenderFeature> {
    let mut shapes = Shapes::default();
    if let Some(g) = g {
        flatten_map(&g.geom, &mut shapes);
    }
    if let Some(p) = point {
        shapes.points.push(p);
    }
    let empty = shapes.points.is_empty() && shapes.lines.is_empty() && shapes.polygons.is_empty();
    (!empty).then(|| RenderFeature {
        shapes,
        style: style.to_vec(),
        ..Default::default()
    })
}

/// The cell of `h`, if the feature still exists.
pub(crate) fn cells_of(layers: Option<&LayerSet>, hits: &[Hit]) -> Vec<Rc<FeatureCell>> {
    let Some(l) = layers else {
        return Vec::new();
    };
    hits.iter()
        .filter_map(|h| cell_of(l, *h).map(|c| c.0))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geomjson::from_kind_coords;
    use crate::logic::{InteractionSet, LayerCell, LayerKind, LayerProps, ViewCell};
    use crate::style_spec::{circle, default_edit_style, default_style};
    use crate::vector::{SourceCell, StyleDef};
    use ol_core::interaction::{InputEvent, Modifiers, PointerEvent};
    use ol_core::view::View;
    use ol_edit_draw::{Draw, DrawType, Modify, Snap};
    use ol_edit_select::SelectMode;
    use ol_geom::Feature;
    use ol_render::style::{Fill, ImageStyle};
    use serde_json::json;

    const SIZE: [f64; 2] = [100.0, 100.0];

    fn layer_with(src: &Rc<SourceCell>) -> Rc<crate::logic::LayerCell> {
        let l = Rc::new(LayerCell::new(
            LayerKind::GeoJson,
            LayerProps::default(),
            String::new(),
            0,
        ));
        l.set_source(Some(src.clone()));
        l
    }

    fn point(x: f64, y: f64) -> Rc<FeatureCell> {
        FeatureCell::new(Feature::with_geometry(
            from_kind_coords("Point", &json!([x, y])).unwrap(),
        ))
    }

    fn big_point_style() -> StyleDef {
        StyleDef::Static(vec![FeatureStyle {
            image: Some(ImageStyle::Circle(
                circle(Some(6.0), Some(Fill::default()), None).unwrap(),
            )),
            ..Default::default()
        }])
    }

    /// A set with one Select, over two layers (a below b).
    struct Fixture {
        set: InteractionSet,
        layers: Rc<LayerSet>,
        a: Rc<SourceCell>,
        b: Rc<SourceCell>,
        la: Rc<LayerCell>,
        lb: Rc<LayerCell>,
        view: Rc<ViewCell>,
    }

    fn fixture() -> Fixture {
        let (a, b) = (SourceCell::new(), SourceCell::new());
        let (la, lb) = (layer_with(&a), layer_with(&b));
        la.set_style(big_point_style());
        lb.set_style(big_point_style());
        let layers = Rc::new(LayerSet::new());
        layers.push(la.clone());
        layers.push(lb.clone());
        let view = Rc::new(ViewCell::new(View::new([0.0, 0.0], 1.0)));
        view.set_size(SIZE);
        let set = InteractionSet::new();
        set.edit_env()
            .set_context(Some(layers.clone()), Some(view.clone()));
        Fixture {
            set,
            layers,
            a,
            b,
            la,
            lb,
            view,
        }
    }

    fn px(c: [f64; 2]) -> [f64; 2] {
        [50.0 + c[0], 50.0 - c[1]]
    }

    fn ev(f: &Fixture, e: InputEvent) -> bool {
        let r = f.view.update(|v| f.set.handle_event(&e, v, SIZE));
        f.set.run_deferred();
        r
    }

    fn down(c: [f64; 2], t: f64) -> InputEvent {
        InputEvent::PointerDown(PointerEvent::mouse(1, px(c), t))
    }
    fn up(c: [f64; 2], t: f64) -> InputEvent {
        InputEvent::PointerUp(PointerEvent::mouse(1, px(c), t))
    }
    fn mv(c: [f64; 2], t: f64) -> InputEvent {
        InputEvent::PointerMove(PointerEvent::mouse(1, px(c), t))
    }

    #[test]
    fn layer_hit_orders_topmost_layer_first() {
        let f = fixture();
        f.a.add_feature(&point(0.0, 0.0));
        f.b.add_feature(&point(1.0, 0.0));
        let h = hit::LayerHit::default();
        *h.layers.borrow_mut() = Some(f.layers.clone());
        let q = ol_edit_select::HitQuery {
            pixel: [50.0, 50.0],
            coordinate: [0.0, 0.0],
            resolution: 1.0,
            hit_tolerance: 0.0,
        };
        use ol_edit_select::FeatureHit;
        let hits = h.hits_at(&q);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].layer, f.lb.uid());
        assert_eq!(hits[1].layer, f.la.uid());
        // a hidden layer takes no part
        f.lb.set_visible(false);
        assert_eq!(h.hits_at(&q).len(), 1);
        // z-index reorders
        f.lb.set_visible(true);
        f.lb.set_z_index(-1);
        assert_eq!(h.hits_at(&q)[0].layer, f.la.uid());
    }

    #[test]
    fn select_click_selects_and_fires_after_delay() {
        let f = fixture();
        let feat = point(0.0, 0.0);
        f.a.add_feature(&feat);
        let sel = SelectShared::new(SelectMode::SingleClick, None, None, None);
        f.set
            .push(Rc::new(sel.cell(1, crate::logic::InteractionKind::Select)));
        let log: Rc<RefCell<Vec<usize>>> = Rc::default();
        let l = log.clone();
        sel.emitter.on(
            "select",
            Rc::new(move |e| {
                if let EditEvent::Select { selected, .. } = e {
                    l.borrow_mut().push(selected.len());
                }
            }),
            false,
        );
        assert!(!ev(&f, down([0.0, 0.0], 0.0)));
        ev(&f, up([0.0, 0.0], 10.0));
        assert!(log.borrow().is_empty(), "singleClick waits for its delay");
        f.view.update(|v| f.set.tick(400.0, v, SIZE));
        f.set.run_deferred();
        assert_eq!(*log.borrow(), vec![1]);
        assert_eq!(sel.len(), 1);
        let cells = sel.cells(&f.layers);
        assert!(Rc::ptr_eq(&cells[0], &feat));
    }

    #[test]
    fn selection_style_is_render_time_and_invalidates_cache() {
        let f = fixture();
        let feat = point(0.0, 0.0);
        f.a.add_feature(&feat);
        let sel = SelectShared::new(SelectMode::Click, None, None, None);
        f.set
            .push(Rc::new(sel.cell(1, crate::logic::InteractionKind::Select)));
        f.la.refresh(1.0);
        let base = f.la.render_data().features[0].style.clone();
        let v0 = f.la.render_version();
        ev(&f, down([0.0, 0.0], 0.0));
        ev(&f, up([0.0, 0.0], 10.0));
        f.set.sync_edit();
        assert!(f.la.needs_refresh(1.0), "selection invalidates the layer");
        f.la.refresh(1.0);
        assert!(f.la.render_version() > v0);
        assert_eq!(f.la.render_data().features[0].style, default_edit_style());
        // feature style untouched
        assert!(feat.own_style().is_none());
        // no change: no refresh needed
        f.set.sync_edit();
        assert!(!f.la.needs_refresh(1.0));
        // deselect restores the layer style
        sel.clear();
        f.set.sync_edit();
        f.la.refresh(1.0);
        assert_eq!(f.la.render_data().features[0].style, base);
        assert_ne!(base, default_style());
    }

    #[test]
    fn style_change_of_select_refreshes() {
        let f = fixture();
        f.a.add_feature(&point(0.0, 0.0));
        let sel = SelectShared::new(SelectMode::Click, None, None, None);
        f.set
            .push(Rc::new(sel.cell(1, crate::logic::InteractionKind::Select)));
        ev(&f, down([0.0, 0.0], 0.0));
        ev(&f, up([0.0, 0.0], 10.0));
        f.set.sync_edit();
        f.la.refresh(1.0);
        sel.set_style(Some(big_point_style()));
        f.set.sync_edit();
        assert!(f.la.needs_refresh(1.0));
        f.la.refresh(1.0);
        assert_eq!(f.la.render_data().features[0].style.len(), 1);
        // style None: selection not highlighted
        sel.set_style(None);
        f.set.sync_edit();
        f.la.refresh(1.0);
        assert_eq!(
            f.la.render_data().features[0].style,
            match big_point_style() {
                StyleDef::Static(v) => v,
                _ => unreachable!(),
            }
        );
    }

    #[test]
    fn select_layers_option_and_filter() {
        let f = fixture();
        f.a.add_feature(&point(0.0, 0.0));
        f.b.add_feature(&point(0.0, 0.0));
        let sel = SelectShared::new(SelectMode::Click, Some(vec![f.la.uid()]), None, None);
        f.set
            .push(Rc::new(sel.cell(1, crate::logic::InteractionKind::Select)));
        ev(&f, down([0.0, 0.0], 0.0));
        ev(&f, up([0.0, 0.0], 10.0));
        let hits = sel.sel.borrow().get_hits().to_vec();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].layer, f.la.uid());
        // layer predicate
        let lb = f.lb.uid();
        let sel2 = SelectShared::new(
            SelectMode::Click,
            None,
            Some(Rc::new(move |l: &Rc<LayerCell>| l.uid() == lb)),
            None,
        );
        f.set
            .push(Rc::new(sel2.cell(2, crate::logic::InteractionKind::Select)));
        ev(&f, down([0.0, 0.0], 100.0));
        ev(&f, up([0.0, 0.0], 110.0));
        let hits = sel2.sel.borrow().get_hits().to_vec();
        assert_eq!(hits[0].layer, f.lb.uid());
    }

    #[test]
    fn translate_follows_select_and_emits_events() {
        let f = fixture();
        let (p1, p2) = (point(0.0, 0.0), point(30.0, 0.0));
        f.a.add_features(&[p1.clone(), p2.clone()]);
        let sel = SelectShared::new(SelectMode::Click, None, None, None);
        let tr = TranslateShared::new(
            Some(FeatureList::Select(sel.clone())),
            None,
            None,
            None,
            0.0,
        );
        f.set
            .push(Rc::new(sel.cell(1, crate::logic::InteractionKind::Select)));
        f.set.push(Rc::new(
            tr.cell(2, crate::logic::InteractionKind::Translate),
        ));
        let log: Rc<RefCell<Vec<String>>> = Rc::default();
        let l = log.clone();
        tr.emitter.on(
            "translateend",
            Rc::new(move |e| {
                if let EditEvent::Translate {
                    features, delta, ..
                } = e
                {
                    l.borrow_mut()
                        .push(format!("{} {:?}", features.len(), delta));
                }
            }),
            false,
        );
        // nothing selected: translate has no target
        assert!(!ev(&f, down([30.0, 0.0], 0.0)));
        ev(&f, up([30.0, 0.0], 5.0));
        // select p1 (click), then drag it
        ev(&f, down([0.0, 0.0], 100.0));
        ev(&f, up([0.0, 0.0], 105.0));
        assert_eq!(sel.len(), 1);
        assert!(ev(&f, down([0.0, 0.0], 200.0)), "drag is stopped");
        ev(&f, mv([10.0, 0.0], 210.0));
        let moved = p1.geometry().unwrap().extent();
        assert_eq!(moved[0], 10.0);
        ev(&f, up([10.0, 0.0], 220.0));
        assert_eq!(log.borrow().len(), 1);
        assert!(log.borrow()[0].starts_with("1 [10."));
        // the unselected feature did not move
        assert_eq!(p2.geometry().unwrap().extent()[0], 30.0);
    }

    #[test]
    fn translate_cancel_restores() {
        let f = fixture();
        let p1 = point(0.0, 0.0);
        f.a.add_feature(&p1);
        let tr = TranslateShared::new(None, None, None, None, 0.0);
        f.set.push(Rc::new(
            tr.cell(1, crate::logic::InteractionKind::Translate),
        ));
        ev(&f, down([0.0, 0.0], 0.0));
        ev(&f, mv([10.0, 0.0], 10.0));
        assert_eq!(p1.geometry().unwrap().extent()[0], 10.0);
        f.set.cancel_pointer();
        assert_eq!(p1.geometry().unwrap().extent()[0], 0.0);
    }

    #[test]
    fn draw_adds_to_source_and_fires_addfeature() {
        let f = fixture();
        let added: Rc<RefCell<u32>> = Rc::default();
        let a2 = added.clone();
        f.b.on(
            "addfeature",
            Rc::new(move |_, c| {
                assert!(c.is_some());
                *a2.borrow_mut() += 1;
            }),
        );
        let dr = DrawShared::new(Draw::new(DrawType::Point), Some(f.b.clone()));
        f.set
            .push(Rc::new(dr.cell(1, crate::logic::InteractionKind::Draw)));
        let ends: Rc<RefCell<Vec<Option<u64>>>> = Rc::default();
        let e2 = ends.clone();
        dr.emitter.on(
            "drawend",
            Rc::new(move |e| {
                if let EditEvent::Draw { feature, .. } = e {
                    e2.borrow_mut().push(feature.uid());
                }
            }),
            false,
        );
        ev(&f, down([5.0, 5.0], 0.0));
        ev(&f, up([5.0, 5.0], 10.0));
        assert_eq!(f.b.uids().len(), 1);
        assert_eq!(*added.borrow(), 1);
        assert_eq!(*ends.borrow(), vec![Some(1)]);
        assert_eq!(f.set.cursor(), Cursor::Crosshair);
    }

    #[test]
    fn draw_escape_aborts_and_sketch_is_reported() {
        let f = fixture();
        let dr = DrawShared::new(Draw::new(DrawType::LineString), Some(f.b.clone()));
        f.set
            .push(Rc::new(dr.cell(1, crate::logic::InteractionKind::Draw)));
        let env = f.set.edit_env().clone();
        assert!(env.wants_sketch());
        let aborts: Rc<Cell<u32>> = Rc::default();
        let a2 = aborts.clone();
        dr.emitter
            .on("drawabort", Rc::new(move |_| a2.set(a2.get() + 1)), false);
        ev(&f, down([0.0, 0.0], 0.0));
        ev(&f, up([0.0, 0.0], 5.0));
        ev(&f, mv([20.0, 0.0], 10.0));
        assert!(env.take_sketch_dirty());
        assert!(!env.sketch_data().features.is_empty());
        ev(
            &f,
            InputEvent::KeyDown(ol_core::interaction::KeyEvent::new("Escape")),
        );
        assert_eq!(aborts.get(), 1);
        assert!(f.b.uids().is_empty());
        // pointer cancel aborts too
        ev(&f, down([0.0, 0.0], 20.0));
        ev(&f, up([0.0, 0.0], 25.0));
        f.set.cancel_pointer();
        assert_eq!(aborts.get(), 2);
        // inactive draw has no sketch and no crosshair
        dr.set_active(false);
        assert_eq!(f.set.cursor(), Cursor::Default);
    }

    #[test]
    fn modify_drags_vertex_with_features_restriction_and_events() {
        let f = fixture();
        let line = FeatureCell::new(Feature::with_geometry(
            from_kind_coords("LineString", &json!([[0.0, 0.0], [40.0, 0.0]])).unwrap(),
        ));
        f.a.add_feature(&line);
        let m = ModifyShared::new(Modify::new(), Some(f.a.clone()), None);
        f.set
            .push(Rc::new(m.cell(1, crate::logic::InteractionKind::Modify)));
        let log: Rc<RefCell<Vec<&'static str>>> = Rc::default();
        for t in ["modifystart", "modifyend"] {
            let l = log.clone();
            m.emitter.on(
                t,
                Rc::new(move |e| l.borrow_mut().push(e.type_name())),
                false,
            );
        }
        assert!(ev(&f, down([0.0, 0.0], 0.0)));
        ev(&f, mv([0.0, 10.0], 10.0));
        ev(&f, up([0.0, 10.0], 20.0));
        assert_eq!(*log.borrow(), vec!["modifystart", "modifyend"]);
        let e = line.geometry().unwrap().extent();
        assert_eq!((e[1], e[3]), (0.0, 10.0));
    }

    #[test]
    fn snap_pulls_draw_vertex_to_other_source() {
        let f = fixture();
        f.a.add_feature(&point(10.0, 10.0));
        let snap = SnapShared::new(Snap::new(), Some(f.a.clone()), None);
        let dr = DrawShared::new(Draw::new(DrawType::Point), Some(f.b.clone()));
        f.set
            .push(Rc::new(snap.cell(1, crate::logic::InteractionKind::Snap)));
        f.set
            .push(Rc::new(dr.cell(2, crate::logic::InteractionKind::Draw)));
        ev(&f, down([13.0, 12.0], 0.0));
        ev(&f, up([13.0, 12.0], 5.0));
        let b = f.b.features();
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].geometry().unwrap().extent()[0], 10.0);
        // inactive snap does not snap
        snap.set_active(false);
        ev(&f, down([13.0, 12.0], 100.0));
        ev(&f, up([13.0, 12.0], 105.0));
        assert_eq!(f.b.features()[1].geometry().unwrap().extent()[0], 13.0);
    }

    #[test]
    fn later_interactions_get_events_first() {
        let f = fixture();
        let p1 = point(0.0, 0.0);
        f.a.add_feature(&p1);
        // Draw (added later) is handled before Translate and does not stop
        // a plain press, but Translate (added last) stops its drag first.
        let dr = DrawShared::new(Draw::new(DrawType::Point), Some(f.b.clone()));
        let tr = TranslateShared::new(None, None, None, None, 0.0);
        f.set
            .push(Rc::new(dr.cell(1, crate::logic::InteractionKind::Draw)));
        f.set.push(Rc::new(
            tr.cell(2, crate::logic::InteractionKind::Translate),
        ));
        assert!(ev(&f, down([0.0, 0.0], 0.0)));
        assert!(tr.tr.borrow().is_translating());
        ev(&f, up([0.0, 0.0], 10.0));
        // Draw's pointer up still runs (translate returned Stop on up, so
        // draw did not see it and added nothing)
        assert!(f.b.uids().is_empty());
    }

    #[test]
    fn removing_a_handle_detaches_it() {
        let f = fixture();
        let sel = SelectShared::new(SelectMode::Click, None, None, None);
        let c = Rc::new(sel.cell(1, crate::logic::InteractionKind::Select));
        f.set.push(c.clone());
        assert_eq!(f.set.edit_env().selects().len(), 1);
        assert!(sel.link.get().is_some());
        f.set.remove(&c);
        assert!(f.set.edit_env().selects().is_empty());
        assert!(sel.link.get().is_none());
    }

    #[test]
    fn deferred_runs_in_order_and_nested() {
        let log: Rc<RefCell<Vec<u32>>> = Rc::default();
        let l = log.clone();
        defer(move || {
            l.borrow_mut().push(1);
            let l2 = l.clone();
            defer(move || l2.borrow_mut().push(3));
        });
        let l = log.clone();
        defer(move || l.borrow_mut().push(2));
        run_deferred();
        assert_eq!(*log.borrow(), vec![1, 2, 3]);
    }

    #[test]
    fn emitter_once_and_un() {
        let e = Emitter::default();
        let n: Rc<Cell<u32>> = Rc::default();
        let n2 = n.clone();
        e.on("select", Rc::new(move |_| n2.set(n2.get() + 1)), true);
        let n3 = n.clone();
        let k = e.on("select", Rc::new(move |_| n3.set(n3.get() + 10)), false);
        let ev = EditEvent::Select {
            selected: vec![],
            deselected: vec![],
            pixel: [0.0, 0.0],
            coordinate: [0.0, 0.0],
        };
        e.emit(&ev);
        e.emit(&ev);
        assert_eq!(n.get(), 1 + 10 + 10);
        assert!(e.un(k));
        assert!(!e.has_listeners());
        let _ = Modifiers::NONE;
    }
}
