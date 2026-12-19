//! Hit detection abstraction shared by `Select` and `Translate`.

use ol_core::Coordinate;
use ol_geom::Geometry;
use ol_source::{Uid, VectorSource};
use std::cell::RefCell;
use std::rc::Rc;

/// Opaque layer identity chosen by the host.
pub type LayerId = u32;

/// A feature on a layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Hit {
    pub layer: LayerId,
    pub uid: Uid,
}

/// Where and how to look for features.
#[derive(Clone, Copy, Debug)]
pub struct HitQuery {
    /// Css pixel.
    pub pixel: Coordinate,
    /// Map coordinate under the pixel.
    pub coordinate: Coordinate,
    /// View resolution (map units per pixel).
    pub resolution: f64,
    /// Extra tolerance in css pixels.
    pub hit_tolerance: f64,
}

/// Feature hit detection; ol-web can implement it with style aware logic.
pub trait FeatureHit {
    /// Features under the query, topmost first.
    fn hits_at(&self, q: &HitQuery) -> Vec<Hit>;
}

/// Geometry access used by `Translate` to move features.
pub trait FeatureEdit {
    fn geometry(&self, hit: Hit) -> Option<Geometry>;
    /// Replace the geometry; returns false when the feature is unknown.
    fn set_geometry(&mut self, hit: Hit, g: Geometry) -> bool;
}

pub type SharedSource = Rc<RefCell<VectorSource>>;

/// Default provider over vector sources. Later layers are on top; within a
/// source later features are on top.
#[derive(Clone, Default)]
pub struct SourceHit {
    layers: Vec<(LayerId, SharedSource)>,
    /// Base tolerance in map units, added to `hit_tolerance * resolution`.
    pub tolerance: f64,
}

impl SourceHit {
    pub fn new(tolerance: f64) -> Self {
        Self {
            layers: Vec::new(),
            tolerance,
        }
    }

    /// Add a layer on top of the existing ones.
    pub fn with_layer(mut self, id: LayerId, source: SharedSource) -> Self {
        self.layers.push((id, source));
        self
    }

    fn source(&self, layer: LayerId) -> Option<&SharedSource> {
        self.layers
            .iter()
            .find(|(l, _)| *l == layer)
            .map(|(_, s)| s)
    }
}

impl FeatureHit for SourceHit {
    fn hits_at(&self, q: &HitQuery) -> Vec<Hit> {
        let tol = self.tolerance + q.hit_tolerance * q.resolution;
        let [x, y] = q.coordinate;
        let extent = [x - tol, y - tol, x + tol, y + tol];
        let mut out = Vec::new();
        for (layer, src) in self.layers.iter().rev() {
            let src = src.borrow();
            let mut uids: Vec<Uid> = src
                .get_features_in_extent(extent)
                .into_iter()
                .filter(|(_, f)| {
                    f.geometry
                        .as_ref()
                        .is_some_and(|g| g.intersects_coordinate_with_tolerance(q.coordinate, tol))
                })
                .map(|(u, _)| u)
                .collect();
            // Uids grow with insertion order: newest (topmost) first.
            uids.sort_unstable_by(|a, b| b.cmp(a));
            out.extend(uids.into_iter().map(|uid| Hit { layer: *layer, uid }));
        }
        out
    }
}

impl FeatureEdit for SourceHit {
    fn geometry(&self, hit: Hit) -> Option<Geometry> {
        let src = self.source(hit.layer)?.borrow();
        src.get_feature(hit.uid)?.geometry.clone()
    }

    fn set_geometry(&mut self, hit: Hit, g: Geometry) -> bool {
        match self.source(hit.layer) {
            Some(s) => s
                .borrow_mut()
                .update_feature(hit.uid, |f| f.geometry = Some(g))
                .is_some(),
            None => false,
        }
    }
}

/// Hit filter fn: receives the candidate hit.
pub type HitFilter = Box<dyn Fn(&Hit) -> bool>;

pub(crate) fn accepted(h: &Hit, layers: &Option<Vec<LayerId>>, filter: &Option<HitFilter>) -> bool {
    layers.as_ref().is_none_or(|l| l.contains(&h.layer)) && filter.as_ref().is_none_or(|f| f(h))
}
