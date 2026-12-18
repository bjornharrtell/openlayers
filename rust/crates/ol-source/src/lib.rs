//! Feature-aware vector source (port of `ol/source/Vector.js`).
//!
//! Features are addressed by an internal `Uid` (auto-assigned). Geometry
//! edits must go through [`VectorSource::update_feature`] (or
//! [`VectorSource::feature_mut`], which returns a [`FeatureHandle`]) so the
//! spatial index stays consistent.
use ol_core::events::{EventTarget, ListenerKey};
use ol_format::geojson;
use ol_geom::extent::{self, EMPTY};
use ol_geom::geo_types::Coord;
use ol_geom::{feature::Id, Feature};
use rstar::{PointDistance, RTree, RTreeObject, AABB};
use std::collections::HashMap;

pub use ol_format::{Error, Result};
pub use ol_geom;

/// Internal feature identifier, unique per source.
pub type Uid = u64;

pub const ADD_FEATURE: &str = "addfeature";
pub const REMOVE_FEATURE: &str = "removefeature";
pub const CHANGE_FEATURE: &str = "changefeature";
pub const CLEAR: &str = "clear";
pub const CHANGE: &str = "change";

/// Event payload. `feature` is a snapshot (for removal, the removed one).
#[derive(Clone, Debug, Default)]
pub struct VectorEvent {
    pub uid: Option<Uid>,
    pub feature: Option<Feature>,
}

/// Coordinate transform applied to geometries on load.
pub type Transform = Box<dyn Fn(Coord<f64>) -> Coord<f64>>;

#[derive(Default)]
pub struct ReadOptions {
    /// Applied to every vertex (e.g. data projection -> feature projection).
    pub transform: Option<Transform>,
}

#[derive(Clone, Debug)]
struct Entry {
    uid: Uid,
    env: AABB<[f64; 2]>,
}

impl PartialEq for Entry {
    fn eq(&self, o: &Self) -> bool {
        self.uid == o.uid
    }
}

impl RTreeObject for Entry {
    type Envelope = AABB<[f64; 2]>;
    fn envelope(&self) -> Self::Envelope {
        self.env
    }
}

impl PointDistance for Entry {
    fn distance_2(&self, p: &[f64; 2]) -> f64 {
        rstar::Envelope::distance_2(&self.env, p)
    }
}

fn id_key(id: &Id) -> String {
    match id {
        Id::String(s) => format!("s:{s}"),
        Id::Number(n) => format!("n:{}", n.to_bits()),
    }
}

fn entry_for(uid: Uid, f: &Feature) -> Option<Entry> {
    let e = f.geometry.as_ref()?.extent();
    if extent::is_empty(&e) {
        return None;
    }
    Some(Entry {
        uid,
        env: AABB::from_corners([e[0], e[1]], [e[2], e[3]]),
    })
}

pub struct VectorSource {
    features: HashMap<Uid, Feature>,
    order: Vec<Uid>,
    ids: HashMap<String, Uid>,
    tree: RTree<Entry>,
    feature_revs: HashMap<Uid, u64>,
    next_uid: Uid,
    revision: u64,
    events: EventTarget<VectorEvent>,
}

impl Default for VectorSource {
    fn default() -> Self {
        Self::new()
    }
}

impl VectorSource {
    pub fn new() -> Self {
        Self {
            features: HashMap::new(),
            order: Vec::new(),
            ids: HashMap::new(),
            tree: RTree::new(),
            feature_revs: HashMap::new(),
            next_uid: 1,
            revision: 0,
            events: EventTarget::new(),
        }
    }

    pub fn from_geojson(s: &str) -> Result<Self> {
        let mut src = Self::new();
        src.add_geojson(s, ReadOptions::default())?;
        Ok(src)
    }

    // ---- events ----
    pub fn on(
        &mut self,
        type_: &str,
        f: impl FnMut(&mut ol_core::events::Event<VectorEvent>) + 'static,
    ) -> ListenerKey {
        self.events.on(type_, f)
    }
    pub fn un(&mut self, key: ListenerKey) -> bool {
        self.events.un(key)
    }

    /// Incremented on every change; renderers compare it to cache state.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Revision at which the feature was added or last updated (compare
    /// with a remembered value to detect per-feature changes).
    pub fn feature_revision(&self, uid: Uid) -> Option<u64> {
        self.feature_revs.get(&uid).copied()
    }

    fn changed(&mut self) {
        self.revision += 1;
        self.events.dispatch(CHANGE, VectorEvent::default());
    }

    fn emit(&mut self, type_: &str, uid: Uid, feature: Option<Feature>) {
        self.events.dispatch(
            type_,
            VectorEvent {
                uid: Some(uid),
                feature,
            },
        );
    }

    // ---- add / remove ----
    /// Add a feature. Returns `None` (nothing added) when another feature
    /// already has the same id, as in `ol/source/Vector.js`.
    pub fn add_feature(&mut self, f: Feature) -> Option<Uid> {
        let uid = self.insert(f)?;
        self.changed();
        Some(uid)
    }

    pub fn add_features(&mut self, fs: Vec<Feature>) -> Vec<Uid> {
        let uids: Vec<Uid> = fs.into_iter().filter_map(|f| self.insert(f)).collect();
        if !uids.is_empty() {
            self.changed();
        }
        uids
    }

    fn insert(&mut self, f: Feature) -> Option<Uid> {
        if let Some(id) = &f.id {
            if self.ids.contains_key(&id_key(id)) {
                return None;
            }
        }
        let uid = self.next_uid;
        self.next_uid += 1;
        if let Some(id) = &f.id {
            self.ids.insert(id_key(id), uid);
        }
        if let Some(e) = entry_for(uid, &f) {
            self.tree.insert(e);
        }
        let snap = f.clone();
        self.feature_revs.insert(uid, self.revision + 1);
        self.features.insert(uid, f);
        self.order.push(uid);
        self.emit(ADD_FEATURE, uid, Some(snap));
        Some(uid)
    }

    pub fn remove_feature(&mut self, uid: Uid) -> Option<Feature> {
        let f = self.detach(uid)?;
        self.emit(REMOVE_FEATURE, uid, Some(f.clone()));
        self.changed();
        Some(f)
    }

    fn detach(&mut self, uid: Uid) -> Option<Feature> {
        let f = self.features.remove(&uid)?;
        self.feature_revs.remove(&uid);
        self.order.retain(|u| *u != uid);
        if let Some(id) = &f.id {
            self.ids.remove(&id_key(id));
        }
        if let Some(e) = entry_for(uid, &f) {
            self.tree.remove(&e);
        }
        Some(f)
    }

    pub fn clear(&mut self) {
        self.features.clear();
        self.order.clear();
        self.ids.clear();
        self.feature_revs.clear();
        self.tree = RTree::new();
        self.events.dispatch(CLEAR, VectorEvent::default());
        self.changed();
    }

    // ---- update ----
    /// Mutate a feature, then re-index it and dispatch `changefeature` and
    /// `change`. Returns `None` when `uid` is unknown.
    pub fn update_feature<R>(&mut self, uid: Uid, f: impl FnOnce(&mut Feature) -> R) -> Option<R> {
        let feat = self.features.get_mut(&uid)?;
        let old_entry = entry_for(uid, feat);
        let old_id = feat.id.clone();
        let r = f(feat);
        let new_id = feat.id.clone();
        let new_entry = entry_for(uid, feat);
        let snap = feat.clone();
        self.feature_revs.insert(uid, self.revision + 1);
        if old_entry.as_ref().map(|e| e.env) != new_entry.as_ref().map(|e| e.env) {
            if let Some(e) = old_entry {
                self.tree.remove(&e);
            }
            if let Some(e) = new_entry {
                self.tree.insert(e);
            }
        }
        if old_id != new_id {
            if let Some(i) = old_id {
                self.ids.remove(&id_key(&i));
            }
            if let Some(i) = new_id {
                self.ids.insert(id_key(&i), uid);
            }
        }
        self.emit(CHANGE_FEATURE, uid, Some(snap));
        self.changed();
        Some(r)
    }

    /// A handle that borrows the source and re-indexes on `update`.
    pub fn feature_mut(&mut self, uid: Uid) -> Option<FeatureHandle<'_>> {
        self.features
            .contains_key(&uid)
            .then_some(FeatureHandle { source: self, uid })
    }

    // ---- queries ----
    pub fn get_feature(&self, uid: Uid) -> Option<&Feature> {
        self.features.get(&uid)
    }

    pub fn get_feature_by_id(&self, id: &Id) -> Option<(Uid, &Feature)> {
        let uid = *self.ids.get(&id_key(id))?;
        self.features.get(&uid).map(|f| (uid, f))
    }

    pub fn get_uids(&self) -> Vec<Uid> {
        self.order.clone()
    }

    pub fn get_features(&self) -> Vec<&Feature> {
        self.order.iter().map(|u| &self.features[u]).collect()
    }

    pub fn len(&self) -> usize {
        self.features.len()
    }

    pub fn is_empty(&self) -> bool {
        self.features.is_empty()
    }

    /// Features whose geometry bounding box intersects `extent`.
    pub fn get_features_in_extent(&self, extent: [f64; 4]) -> Vec<(Uid, &Feature)> {
        let env = AABB::from_corners([extent[0], extent[1]], [extent[2], extent[3]]);
        self.tree
            .locate_in_envelope_intersecting(&env)
            .map(|e| (e.uid, &self.features[&e.uid]))
            .collect()
    }

    /// Calls `cb` for each feature in the extent; stops at the first `Some`.
    pub fn for_each_feature_in_extent<T>(
        &self,
        extent: [f64; 4],
        mut cb: impl FnMut(Uid, &Feature) -> Option<T>,
    ) -> Option<T> {
        let env = AABB::from_corners([extent[0], extent[1]], [extent[2], extent[3]]);
        for e in self.tree.locate_in_envelope_intersecting(&env) {
            if let Some(r) = cb(e.uid, &self.features[&e.uid]) {
                return Some(r);
            }
        }
        None
    }

    /// Calls `cb` for each feature in insertion order; stops at first `Some`.
    pub fn for_each_feature<T>(&self, mut cb: impl FnMut(Uid, &Feature) -> Option<T>) -> Option<T> {
        for u in &self.order {
            if let Some(r) = cb(*u, &self.features[u]) {
                return Some(r);
            }
        }
        None
    }

    /// Extent of all indexed features ([`EMPTY`] when none).
    pub fn get_extent(&self) -> [f64; 4] {
        let mut e = EMPTY;
        for x in self.tree.iter() {
            let (l, u) = (x.env.lower(), x.env.upper());
            e = [
                e[0].min(l[0]),
                e[1].min(l[1]),
                e[2].max(u[0]),
                e[3].max(u[1]),
            ];
        }
        e
    }

    /// Closest feature to `coord` (by distance to its geometry) among those
    /// accepted by `filter`.
    pub fn get_closest_feature_to_coordinate(
        &self,
        coord: [f64; 2],
        filter: impl Fn(&Feature) -> bool,
    ) -> Option<(Uid, &Feature)> {
        self.get_closest_feature_with_uid(coord, |_, f| filter(f))
    }

    /// Like [`Self::get_closest_feature_to_coordinate`], but the filter also
    /// receives the feature's uid.
    pub fn get_closest_feature_with_uid(
        &self,
        coord: [f64; 2],
        filter: impl Fn(Uid, &Feature) -> bool,
    ) -> Option<(Uid, &Feature)> {
        let mut best: Option<(Uid, f64)> = None;
        // Entries come ordered by envelope distance, a lower bound on the
        // geometry distance, so we can stop early.
        for (entry, env_d2) in self.tree.nearest_neighbor_iter_with_distance_2(&coord) {
            if best.is_some_and(|(_, d)| env_d2 > d) {
                break;
            }
            let f = &self.features[&entry.uid];
            if !filter(entry.uid, f) {
                continue;
            }
            let Some(c) = f.geometry.as_ref().and_then(|g| g.closest_point(coord)) else {
                continue;
            };
            let d = (c[0] - coord[0]).powi(2) + (c[1] - coord[1]).powi(2);
            if best.is_none_or(|(_, b)| d < b) {
                best = Some((entry.uid, d));
            }
        }
        best.map(|(u, _)| (u, &self.features[&u]))
    }

    // ---- reading ----
    /// Parse GeoJSON and add its features. Returns the new uids.
    pub fn add_geojson(&mut self, s: &str, opts: ReadOptions) -> Result<Vec<Uid>> {
        let mut fs = geojson::read_features(s)?;
        if let Some(t) = &opts.transform {
            for f in &mut fs {
                if let Some(g) = &f.geometry {
                    f.geometry = Some(g.transform(t));
                }
            }
        }
        Ok(self.add_features(fs))
    }

    /// Entry point for a loader: replaces the contents with the features
    /// parsed from `text` (GeoJSON). The text is parsed before the source
    /// is touched, so a parse error leaves it unchanged.
    pub fn set_features_from_text(&mut self, text: &str, opts: ReadOptions) -> Result<Vec<Uid>> {
        geojson::read_features(text)?;
        self.clear();
        self.add_geojson(text, opts)
    }
}

/// Mutable access to one feature that keeps the index consistent.
pub struct FeatureHandle<'a> {
    source: &'a mut VectorSource,
    uid: Uid,
}

impl FeatureHandle<'_> {
    pub fn uid(&self) -> Uid {
        self.uid
    }
    pub fn feature(&self) -> &Feature {
        &self.source.features[&self.uid]
    }
    /// Apply `f`, re-index, and dispatch change events.
    pub fn update<R>(&mut self, f: impl FnOnce(&mut Feature) -> R) -> R {
        self.source
            .update_feature(self.uid, f)
            .expect("handle uid is valid")
    }
    pub fn set_geometry(&mut self, g: Option<ol_geom::Geometry>) {
        self.update(|f| f.geometry = g);
    }
}

#[cfg(test)]
mod tests;
