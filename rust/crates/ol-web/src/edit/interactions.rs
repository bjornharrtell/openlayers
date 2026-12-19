//! The edit interactions as shared state plus `ol_core::Interaction`
//! adapters. See the module docs of `edit`.
use super::cond;
use super::hit::{defer_flush, hit_filter, hit_of, FeaturePred, LayerHit, LayerPred};
use super::*;
use crate::logic::{InteractionCell, InteractionKind};
use crate::style_spec::default_edit_style;
use crate::vector::{SourceCell, StyleDef};
use ol_core::interaction::{Ctx, Flow, InputEvent, Interaction};
use ol_core::view::View;
use ol_core::Size;
use ol_edit_draw::{Draw, EditCtx, Modify, Snap};
use ol_edit_select::{Select, SelectMode, Translate};
use ol_source::{Uid, VectorSource};
use std::collections::HashSet;

fn is_escape(ev: &InputEvent) -> bool {
    matches!(ev, InputEvent::KeyDown(k) if k.key == "Escape")
}

macro_rules! adapter {
    ($adapter:ident, $shared:ident) => {
        /// `ol_core` adapter sharing state with the JS wrapper and the env.
        pub struct $adapter(pub Rc<$shared>);

        impl $shared {
            /// The cell to put into an interaction set.
            pub fn cell(self: &Rc<Self>, id: u32, kind: InteractionKind) -> InteractionCell {
                InteractionCell::new_edit(id, kind, Box::new($adapter(self.clone())), self.clone())
            }
        }
    };
}

macro_rules! interaction_base {
    () => {
        fn is_active(&self) -> bool {
            self.0.active.get()
        }
        fn set_active(&mut self, active: bool) {
            self.0.set_active(active);
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
    };
}

macro_rules! handle_base {
    () => {
        fn is_active(&self) -> bool {
            self.active.get()
        }
        fn attach(&self, env: &Rc<EditEnv>) {
            self.link.set(Some(env));
        }
        fn detach(&self) {
            self.link.set(None);
        }
        fn set_layers(&self, layers: Option<Rc<LayerSet>>) {
            *self.hit.layers.borrow_mut() = layers;
        }
        fn as_rc_any(self: Rc<Self>) -> Rc<dyn Any> {
            self
        }
    };
}

// ---- Select ----

pub struct SelectShared {
    pub sel: RefCell<Select<LayerHit>>,
    pub hit: LayerHit,
    pub emitter: Rc<Emitter>,
    /// Style applied to selected features at render time (None = none).
    pub style: RefCell<Option<StyleDef>>,
    pub style_gen: Cell<u64>,
    pub link: EnvLink,
    /// Keeps JS condition slots alive as long as the interaction.
    pub keep: RefCell<Vec<Box<dyn Any>>>,
    pub active: Cell<bool>,
    /// A JS function condition is in use: the view is exposed to it.
    pub js_cond: Cell<bool>,
}

adapter!(SelectAdapter, SelectShared);

impl SelectShared {
    /// `layers`/`filter` as in the Select options; `mode` is the trigger.
    pub fn new(
        mode: SelectMode,
        layer_ids: Option<Vec<u32>>,
        layer_pred: Option<LayerPred>,
        feature_pred: Option<FeaturePred>,
    ) -> Rc<Self> {
        let hit = LayerHit::default();
        let mut sel = Select::new(hit.clone()).with_mode(mode);
        sel.layers = layer_ids;
        sel.filter = hit_filter(hit.layers.clone(), layer_pred, feature_pred);
        Rc::new(Self {
            sel: RefCell::new(sel),
            hit,
            emitter: Rc::default(),
            style: RefCell::new(Some(StyleDef::Static(default_edit_style()))),
            style_gen: Cell::new(1),
            link: EnvLink::default(),
            keep: RefCell::default(),
            active: Cell::new(true),
            js_cond: Cell::new(false),
        })
    }

    pub fn set_style(&self, s: Option<StyleDef>) {
        *self.style.borrow_mut() = s;
        self.style_gen.set(self.style_gen.get() + 1);
    }

    pub fn set_active(&self, a: bool) {
        self.active.set(a);
        if let Ok(mut s) = self.sel.try_borrow_mut() {
            s.set_active(a);
        }
    }

    /// The selected features that still exist, in selection order.
    pub fn cells(&self, layers: &LayerSet) -> Vec<Rc<FeatureCell>> {
        match self.sel.try_borrow() {
            Ok(s) => cells_of(Some(layers), s.get_hits()),
            Err(_) => Vec::new(),
        }
    }

    /// Add a feature to the selection (no event, like Collection.push).
    /// False when it is not in a layer of the map or already selected.
    pub fn push(&self, c: &FeatureCell) -> bool {
        let Some(h) = self.hit.layer_set().and_then(|l| hit_of(&l, c)) else {
            return false;
        };
        let Ok(mut s) = self.sel.try_borrow_mut() else {
            return false;
        };
        let mut hits = s.get_hits().to_vec();
        if hits.contains(&h) {
            return false;
        }
        hits.push(h);
        s.set_selection(hits);
        true
    }

    /// Remove a feature from the selection.
    pub fn remove(&self, c: &FeatureCell) -> bool {
        let Some(l) = self.hit.layer_set() else {
            return false;
        };
        let Ok(mut s) = self.sel.try_borrow_mut() else {
            return false;
        };
        let before = s.get_hits().len();
        let hits: Vec<Hit> = s
            .get_hits()
            .iter()
            .copied()
            .filter(|h| cell_of_hit(&l, *h).is_none_or(|x| !std::ptr::eq(&*x, c)))
            .collect();
        let removed = hits.len() != before;
        s.set_selection(hits);
        removed
    }

    pub fn clear(&self) {
        if let Ok(mut s) = self.sel.try_borrow_mut() {
            s.clear();
        }
    }

    pub fn len(&self) -> usize {
        self.sel.try_borrow().map_or(0, |s| s.get_hits().len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn drain(&self, view: &View, size: Size) {
        let evs = self.sel.borrow_mut().take_events();
        let layers = self.hit.layer_set();
        for e in evs {
            self.emitter.defer_emit(EditEvent::Select {
                selected: cells_of(layers.as_deref(), &e.selected),
                deselected: cells_of(layers.as_deref(), &e.deselected),
                pixel: e.pixel,
                coordinate: view.pixel_to_coordinate(e.pixel[0], e.pixel[1], size[0], size[1]),
            });
        }
    }
}

/// Feature cell of a hit (without the layer).
fn cell_of_hit(layers: &LayerSet, h: Hit) -> Option<Rc<FeatureCell>> {
    hit::cell_of(layers, h).map(|c| c.0)
}

impl EditHandle for SelectShared {
    handle_base!();
    fn cursor(&self) -> Option<Cursor> {
        let s = self.sel.try_borrow().ok()?;
        (s.mode == SelectMode::PointerMove && !s.get_hits().is_empty()).then_some(Cursor::Pointer)
    }
}

impl Interaction for SelectAdapter {
    interaction_base!();
    fn handle_event(&mut self, ev: &InputEvent, ctx: &mut Ctx) -> Flow {
        let _g = cond::scope(self.0.js_cond.get(), ctx.view, ctx.size);
        let flow = self.0.sel.borrow_mut().handle_event(ev, ctx);
        self.0.drain(ctx.view, ctx.size);
        flow
    }
    fn tick(&mut self, now: f64, view: &mut View, size: Size) {
        let _g = cond::scope(self.0.js_cond.get(), view, size);
        self.0.sel.borrow_mut().tick(now, view, size);
        self.0.drain(view, size);
    }
}

// ---- Translate ----

pub struct TranslateShared {
    pub tr: RefCell<Translate<LayerHit>>,
    pub hit: LayerHit,
    pub emitter: Rc<Emitter>,
    /// Restricts translation (a Select's selection or a fixed list).
    pub features: RefCell<Option<FeatureList>>,
    /// (select, revision) last pushed to `tr`.
    last: Cell<Option<(usize, u64)>>,
    pub link: EnvLink,
    /// Keeps JS condition slots alive as long as the interaction.
    pub keep: RefCell<Vec<Box<dyn Any>>>,
    pub active: Cell<bool>,
    pub js_cond: Cell<bool>,
}

adapter!(TranslateAdapter, TranslateShared);

impl TranslateShared {
    pub fn new(
        features: Option<FeatureList>,
        layer_ids: Option<Vec<u32>>,
        layer_pred: Option<LayerPred>,
        feature_pred: Option<FeaturePred>,
        hit_tolerance: f64,
    ) -> Rc<Self> {
        let hit = LayerHit::default();
        let mut tr = Translate::new(hit.clone());
        tr.layers = layer_ids;
        tr.filter = hit_filter(hit.layers.clone(), layer_pred, feature_pred);
        tr.hit_tolerance = hit_tolerance;
        Rc::new(Self {
            tr: RefCell::new(tr),
            hit,
            emitter: Rc::default(),
            features: RefCell::new(features),
            last: Cell::new(None),
            link: EnvLink::default(),
            keep: RefCell::default(),
            active: Cell::new(true),
            js_cond: Cell::new(false),
        })
    }

    pub fn set_active(&self, a: bool) {
        self.active.set(a);
        if let Ok(mut t) = self.tr.try_borrow_mut() {
            Interaction::set_active(&mut *t, a);
        }
        self.drain();
    }

    /// Feed Translate with the current features list; for a Select only
    /// when its revision changed.
    fn sync_features(&self) {
        let Some(list) = self.features.borrow().clone() else {
            return;
        };
        let Some(layers) = self.hit.layer_set() else {
            return;
        };
        if let FeatureList::Select(s) = &list {
            let Ok(sel) = s.sel.try_borrow() else {
                return;
            };
            let key = (Rc::as_ptr(s) as usize, sel.revision());
            if self.last.get() == Some(key) {
                return;
            }
            self.last.set(Some(key));
        }
        self.tr.borrow_mut().set_features(Some(list.hits(&layers)));
    }

    fn cancel_drag(&self) {
        if let Ok(mut t) = self.tr.try_borrow_mut() {
            t.cancel();
        }
        self.drain();
    }

    fn drain(&self) {
        let Ok(mut t) = self.tr.try_borrow_mut() else {
            return;
        };
        let evs = t.take_events();
        drop(t);
        let layers = self.hit.layer_set();
        for e in evs {
            self.emitter.defer_emit(EditEvent::Translate {
                kind: e.kind,
                features: cells_of(layers.as_deref(), &e.features),
                coordinate: e.coordinate,
                start_coordinate: e.start_coordinate,
                delta: e.delta,
                pixel: e.pixel,
            });
        }
        defer_flush(&self.hit.touched);
    }
}

impl EditHandle for TranslateShared {
    handle_base!();
    fn cancel(&self) {
        self.cancel_drag();
    }
}

impl Interaction for TranslateAdapter {
    interaction_base!();
    fn handle_event(&mut self, ev: &InputEvent, ctx: &mut Ctx) -> Flow {
        if is_escape(ev) {
            self.0.cancel_drag();
            return Flow::Continue;
        }
        let _g = cond::scope(self.0.js_cond.get(), ctx.view, ctx.size);
        self.0.sync_features();
        let flow = self.0.tr.borrow_mut().handle_event(ev, ctx);
        self.0.drain();
        flow
    }
}

// ---- Draw ----

pub struct DrawShared {
    pub draw: RefCell<Draw>,
    pub source: RefCell<Option<Rc<SourceCell>>>,
    pub hit: LayerHit,
    pub style: RefCell<Vec<FeatureStyle>>,
    pub emitter: Rc<Emitter>,
    pub link: EnvLink,
    /// Keeps JS condition slots alive as long as the interaction.
    pub keep: RefCell<Vec<Box<dyn Any>>>,
    pub active: Cell<bool>,
    pub js_cond: Cell<bool>,
}

adapter!(DrawAdapter, DrawShared);

impl DrawShared {
    pub fn new(draw: Draw, source: Option<Rc<SourceCell>>) -> Rc<Self> {
        Rc::new(Self {
            draw: RefCell::new(draw),
            source: RefCell::new(source),
            hit: LayerHit::default(),
            style: RefCell::new(default_edit_style()),
            emitter: Rc::default(),
            link: EnvLink::default(),
            keep: RefCell::default(),
            active: Cell::new(true),
            js_cond: Cell::new(false),
        })
    }

    pub fn set_active(&self, a: bool) {
        self.active.set(a);
        if let Ok(mut d) = self.draw.try_borrow_mut() {
            if !a {
                d.abort_drawing();
            }
            d.active = a;
        }
        self.drain();
        self.link.mark_sketch();
    }

    pub fn abort_drawing(&self) {
        if let Ok(mut d) = self.draw.try_borrow_mut() {
            d.abort_drawing();
        }
        self.drain();
        self.link.mark_sketch();
    }

    pub fn remove_last_point(&self) {
        if let Ok(mut d) = self.draw.try_borrow_mut() {
            d.remove_last_point();
        }
        self.drain();
        self.link.mark_sketch();
    }

    pub fn finish_drawing(&self) {
        let (Some(src), Some(env)) = (self.source.borrow().clone(), self.link.get()) else {
            return;
        };
        let Some(vc) = env.view() else {
            return;
        };
        let view = vc.read(|v| v.clone());
        let size = vc.size().unwrap_or([1.0, 1.0]);
        let (Ok(mut sb), Ok(mut d)) = (src.src.try_borrow_mut(), self.draw.try_borrow_mut()) else {
            return;
        };
        let mut ec = EditCtx {
            source: &mut sb,
            view: &view,
            size,
            snap: None,
        };
        d.finish_drawing(&mut ec);
        drop(d);
        drop(sb);
        self.drain();
        self.link.mark_sketch();
    }

    fn drain(&self) {
        let Ok(mut d) = self.draw.try_borrow_mut() else {
            return;
        };
        let evs = d.take_events();
        drop(d);
        let src = self.source.borrow().clone();
        for e in evs {
            let feature = match (e.uid, &src) {
                (Some(u), Some(s)) => s.cell(u),
                _ => FeatureCell::new(e.feature),
            };
            self.emitter.defer_emit(EditEvent::Draw {
                kind: e.kind,
                feature,
            });
        }
        if let Some(s) = src {
            defer(move || s.flush_events());
        }
    }
}

impl EditHandle for DrawShared {
    handle_base!();
    fn cancel(&self) {
        self.abort_drawing();
    }
    fn has_sketch(&self) -> bool {
        true
    }
    fn cursor(&self) -> Option<Cursor> {
        Some(Cursor::Crosshair)
    }
    fn sketch(&self, out: &mut Vec<RenderFeature>) {
        let Ok(d) = self.draw.try_borrow() else {
            return;
        };
        let g = d.sketch_geometry();
        out.extend(sketch_feature(
            g.as_ref(),
            d.sketch_point(),
            &self.style.borrow(),
        ));
    }
}

impl Interaction for DrawAdapter {
    interaction_base!();
    fn handle_event(&mut self, ev: &InputEvent, ctx: &mut Ctx) -> Flow {
        let sh = &self.0;
        if is_escape(ev) {
            sh.abort_drawing();
            return Flow::Continue;
        }
        let Some(src) = sh.source.borrow().clone() else {
            return Flow::Continue;
        };
        let env = sh.link.get();
        let _g = cond::scope(sh.js_cond.get(), ctx.view, ctx.size);
        let hook = |s: &VectorSource, c, r, ex: &[Uid]| {
            env.as_ref().and_then(|e| e.snap_at(&src, s, c, r, ex))
        };
        let Ok(mut sb) = src.src.try_borrow_mut() else {
            return Flow::Continue;
        };
        let before = {
            let d = sh.draw.borrow();
            (d.is_drawing(), d.sketch_point())
        };
        let mut ec = EditCtx {
            source: &mut sb,
            view: &*ctx.view,
            size: ctx.size,
            snap: Some(&hook),
        };
        let flow = sh.draw.borrow_mut().handle_event(ev, &mut ec);
        drop(sb);
        sh.drain();
        let after = {
            let d = sh.draw.borrow();
            (d.is_drawing(), d.sketch_point())
        };
        if before != after || after.0 {
            sh.link.mark_sketch();
        }
        flow
    }
}

// ---- Modify ----

pub struct ModifyShared {
    pub modify: RefCell<Modify>,
    pub source: RefCell<Option<Rc<SourceCell>>>,
    pub features: RefCell<Option<FeatureList>>,
    pub hit: LayerHit,
    pub style: RefCell<Vec<FeatureStyle>>,
    pub emitter: Rc<Emitter>,
    pub link: EnvLink,
    /// Keeps JS condition slots alive as long as the interaction.
    pub keep: RefCell<Vec<Box<dyn Any>>>,
    pub active: Cell<bool>,
    pub js_cond: Cell<bool>,
}

adapter!(ModifyAdapter, ModifyShared);

impl ModifyShared {
    pub fn new(
        modify: Modify,
        source: Option<Rc<SourceCell>>,
        features: Option<FeatureList>,
    ) -> Rc<Self> {
        Rc::new(Self {
            modify: RefCell::new(modify),
            source: RefCell::new(source),
            features: RefCell::new(features),
            hit: LayerHit::default(),
            style: RefCell::new(default_edit_style()),
            emitter: Rc::default(),
            link: EnvLink::default(),
            keep: RefCell::default(),
            active: Cell::new(true),
            js_cond: Cell::new(false),
        })
    }

    pub fn set_active(&self, a: bool) {
        self.active.set(a);
        if let Ok(mut m) = self.modify.try_borrow_mut() {
            m.active = a;
        }
        self.link.mark_sketch();
    }

    /// The edited source and the uids it is restricted to. With
    /// `features` only the source of the first feature is editable.
    fn target(&self) -> Option<(Rc<SourceCell>, Option<HashSet<Uid>>)> {
        let list = self.features.borrow().clone();
        let src = self.source.borrow().clone();
        let Some(list) = list else {
            return src.map(|s| (s, None));
        };
        let layers = self.hit.layer_set();
        let cells = list.cells(layers.as_deref());
        let src = src.or_else(|| cells.iter().find_map(|c| c.source()))?;
        let uids = cells
            .iter()
            .filter(|c| c.source().is_some_and(|s| Rc::ptr_eq(&s, &src)))
            .filter_map(|c| c.uid())
            .collect();
        Some((src, Some(uids)))
    }

    fn drain(&self, src: &Rc<SourceCell>) {
        let Ok(mut m) = self.modify.try_borrow_mut() else {
            return;
        };
        let evs = m.take_events();
        drop(m);
        for e in evs {
            self.emitter.defer_emit(EditEvent::Modify {
                kind: e.kind,
                features: e.uids.iter().map(|u| src.cell(*u)).collect(),
            });
        }
    }
}

impl EditHandle for ModifyShared {
    handle_base!();
    fn has_sketch(&self) -> bool {
        true
    }
    fn cursor(&self) -> Option<Cursor> {
        let m = self.modify.try_borrow().ok()?;
        m.vertex_point().map(|_| Cursor::Pointer)
    }
    fn sketch(&self, out: &mut Vec<RenderFeature>) {
        let Ok(m) = self.modify.try_borrow() else {
            return;
        };
        out.extend(sketch_feature(None, m.vertex_point(), &self.style.borrow()));
    }
}

impl Interaction for ModifyAdapter {
    interaction_base!();
    fn handle_event(&mut self, ev: &InputEvent, ctx: &mut Ctx) -> Flow {
        let sh = &self.0;
        let Some((src, only)) = sh.target() else {
            return Flow::Continue;
        };
        let env = sh.link.get();
        let _g = cond::scope(sh.js_cond.get(), ctx.view, ctx.size);
        let hook = |s: &VectorSource, c, r, ex: &[Uid]| {
            env.as_ref().and_then(|e| e.snap_at(&src, s, c, r, ex))
        };
        let Ok(mut sb) = src.src.try_borrow_mut() else {
            return Flow::Continue;
        };
        let mut m = sh.modify.borrow_mut();
        m.only = only;
        let before = (m.is_modifying(), m.vertex_point());
        let mut ec = EditCtx {
            source: &mut sb,
            view: &*ctx.view,
            size: ctx.size,
            snap: Some(&hook),
        };
        let flow = m.handle_event(ev, &mut ec);
        let busy = m.is_modifying() || flow == Flow::Stop;
        let changed = before != (m.is_modifying(), m.vertex_point());
        drop(m);
        drop(sb);
        sh.drain(&src);
        if busy {
            let s = src.clone();
            defer(move || s.flush_events());
        }
        if changed {
            sh.link.mark_sketch();
        }
        flow
    }
}

// ---- Snap ----

pub struct SnapShared {
    pub snap: RefCell<Snap>,
    /// `source` option.
    pub source: RefCell<Option<Rc<SourceCell>>>,
    /// `features` option: the sources of these features are used.
    pub features: RefCell<Option<FeatureList>>,
    pub hit: LayerHit,
    pub link: EnvLink,
    /// Keeps JS condition slots alive as long as the interaction.
    pub keep: RefCell<Vec<Box<dyn Any>>>,
    pub active: Cell<bool>,
}

adapter!(SnapAdapter, SnapShared);

impl SnapShared {
    pub fn new(
        snap: Snap,
        source: Option<Rc<SourceCell>>,
        features: Option<FeatureList>,
    ) -> Rc<Self> {
        Rc::new(Self {
            snap: RefCell::new(snap),
            source: RefCell::new(source),
            features: RefCell::new(features),
            hit: LayerHit::default(),
            link: EnvLink::default(),
            keep: RefCell::default(),
            active: Cell::new(true),
        })
    }

    pub fn set_active(&self, a: bool) {
        self.active.set(a);
    }

    /// Sources to snap to: `source`, else the sources of `features`, else
    /// the sources of all vector layers.
    pub fn sources(&self, layers: Option<&LayerSet>) -> Vec<Rc<SourceCell>> {
        if let Some(s) = self.source.borrow().clone() {
            return vec![s];
        }
        let mut out: Vec<Rc<SourceCell>> = Vec::new();
        let mut add = |s: Rc<SourceCell>| {
            if !out.iter().any(|x| Rc::ptr_eq(x, &s)) {
                out.push(s);
            }
        };
        if let Some(list) = self.features.borrow().clone() {
            for c in list.cells(layers) {
                if let Some(s) = c.source() {
                    add(s);
                }
            }
        } else if let Some(ls) = layers {
            for l in ls.ordered() {
                if l.props().visible {
                    if let Some(s) = l.source() {
                        add(s);
                    }
                }
            }
        }
        out
    }
}

impl EditHandle for SnapShared {
    handle_base!();
}

impl Interaction for SnapAdapter {
    interaction_base!();
    fn handle_event(&mut self, _ev: &InputEvent, _ctx: &mut Ctx) -> Flow {
        Flow::Continue
    }
}
