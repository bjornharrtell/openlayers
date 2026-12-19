//! Layer-aware hit detection and feature handles for the edit
//! interactions. Layer ids are `LayerCell::uid`s; features are source uids.
use crate::logic::{LayerCell, LayerKind, LayerSet};
use crate::vector::{FeatureCell, SourceCell};
use ol_edit_select::{FeatureEdit, FeatureHit, Hit, HitQuery};
use ol_geom::Geometry;
use std::cell::RefCell;
use std::rc::Rc;

/// The map's layers, set when the interaction is added to a map.
pub type LayersSlot = Rc<RefCell<Option<Rc<LayerSet>>>>;
/// Sources edited by an interaction since the last flush.
pub type TouchedSources = Rc<RefCell<Vec<Rc<SourceCell>>>>;

/// `FeatureHit`/`FeatureEdit` over the vector layers of a map: layers
/// topmost first (z-index order), within a layer the style-aware hit
/// detection of `LayerCell::hit_uids` (symbol radius, stroke width, fill,
/// `hit_tolerance`), topmost feature first.
#[derive(Clone, Default)]
pub struct LayerHit {
    pub layers: LayersSlot,
    pub touched: TouchedSources,
}

impl LayerHit {
    pub fn layer_set(&self) -> Option<Rc<LayerSet>> {
        self.layers.borrow().clone()
    }
}

impl FeatureHit for LayerHit {
    fn hits_at(&self, q: &HitQuery) -> Vec<Hit> {
        let Some(ls) = self.layer_set() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for l in ls.ordered().into_iter().rev() {
            if *l.kind() != LayerKind::GeoJson || !l.props().visible {
                continue;
            }
            for uid in l.hit_uids(q.coordinate, q.resolution, q.hit_tolerance) {
                out.push(Hit {
                    layer: l.uid(),
                    uid,
                });
            }
        }
        out
    }
}

impl FeatureEdit for LayerHit {
    fn geometry(&self, hit: Hit) -> Option<Geometry> {
        let ls = self.layer_set()?;
        let src = source_of(&ls, hit.layer)?;
        let b = src.src.borrow();
        let g = b.get_feature(hit.uid)?.geometry.clone();
        g
    }

    fn set_geometry(&mut self, hit: Hit, g: Geometry) -> bool {
        let Some(src) = self.layer_set().and_then(|ls| source_of(&ls, hit.layer)) else {
            return false;
        };
        // No flush here: listeners run later (see `edit::defer`).
        let ok = src
            .src
            .borrow_mut()
            .update_feature(hit.uid, |f| f.geometry = Some(g))
            .is_some();
        if ok {
            note_touched(&self.touched, &src);
        }
        ok
    }
}

pub(crate) fn note_touched(t: &TouchedSources, s: &Rc<SourceCell>) {
    let mut t = t.borrow_mut();
    if !t.iter().any(|x| Rc::ptr_eq(x, s)) {
        t.push(s.clone());
    }
}

/// The source of the layer with uid `layer`.
pub fn source_of(layers: &LayerSet, layer: u32) -> Option<Rc<SourceCell>> {
    layers.by_uid(layer)?.source()
}

/// The feature and layer of a hit, or None when either is gone.
pub fn cell_of(layers: &LayerSet, h: Hit) -> Option<(Rc<FeatureCell>, Rc<LayerCell>)> {
    let layer = layers.by_uid(h.layer)?;
    let src = layer.source()?;
    src.src.borrow().get_feature(h.uid)?;
    Some((src.cell(h.uid), layer))
}

/// The hit for an attached feature: the topmost layer showing its source.
pub fn hit_of(layers: &LayerSet, c: &FeatureCell) -> Option<Hit> {
    let (src, uid) = (c.source()?, c.uid()?);
    let l = layers
        .ordered()
        .into_iter()
        .rev()
        .find(|l| l.source().is_some_and(|s| Rc::ptr_eq(&s, &src)))?;
    Some(Hit {
        layer: l.uid(),
        uid,
    })
}

/// Queue delivery of the source events caused by direct edits.
pub(crate) fn defer_flush(t: &TouchedSources) {
    let srcs: Vec<Rc<SourceCell>> = std::mem::take(&mut *t.borrow_mut());
    if !srcs.is_empty() {
        super::defer(move || {
            for s in srcs {
                s.flush_events();
            }
        });
    }
}

/// Layer predicate (JS `layers: function`).
pub type LayerPred = Rc<dyn Fn(&Rc<LayerCell>) -> bool>;
/// Feature predicate (JS `filter(feature, layer)`).
pub type FeaturePred = Rc<dyn Fn(&Rc<FeatureCell>, &Rc<LayerCell>) -> bool>;

/// A `HitFilter` from optional layer and feature predicates; hits whose
/// feature or layer no longer exists are rejected. `None` when both are
/// absent. The predicates run synchronously inside the event dispatch.
pub fn hit_filter(
    layers: LayersSlot,
    layer_pred: Option<LayerPred>,
    feature_pred: Option<FeaturePred>,
) -> Option<ol_edit_select::HitFilter> {
    if layer_pred.is_none() && feature_pred.is_none() {
        return None;
    }
    Some(Box::new(move |h: &Hit| {
        let Some(ls) = layers.borrow().clone() else {
            return false;
        };
        let Some((cell, layer)) = cell_of(&ls, *h) else {
            return false;
        };
        layer_pred.as_ref().is_none_or(|p| p(&layer))
            && feature_pred.as_ref().is_none_or(|p| p(&cell, &layer))
    }))
}
