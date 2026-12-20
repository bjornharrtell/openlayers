//! Pure tile helpers (no GPU): opacity clamping, LRU bookkeeping for the
//! texture cache and lower-zoom fallback lookup.
use ol_core::tilegrid::{TileCoord, TileGrid};
use std::collections::{HashMap, HashSet};
use std::hash::Hash;

/// Default maximum number of cached tile textures.
pub const DEFAULT_MAX_TILES: usize = 512;

/// Clamp an opacity to `0..=1`; NaN becomes 1 (fully opaque).
pub fn clamp_opacity(o: f32) -> f32 {
    if o.is_nan() {
        1.0
    } else {
        o.clamp(0.0, 1.0)
    }
}

/// Least-recently-used bookkeeping. Holds keys only; the owner stores values.
#[derive(Debug, Clone)]
pub struct Lru<K: Eq + Hash + Copy> {
    stamp: HashMap<K, u64>,
    tick: u64,
}

impl<K: Eq + Hash + Copy> Default for Lru<K> {
    fn default() -> Self {
        Self {
            stamp: HashMap::new(),
            tick: 0,
        }
    }
}

impl<K: Eq + Hash + Copy> Lru<K> {
    pub fn len(&self) -> usize {
        self.stamp.len()
    }
    pub fn is_empty(&self) -> bool {
        self.stamp.is_empty()
    }
    /// Mark `k` as most recently used (inserting it if new).
    pub fn touch(&mut self, k: K) {
        self.tick += 1;
        self.stamp.insert(k, self.tick);
    }
    pub fn remove(&mut self, k: &K) {
        self.stamp.remove(k);
    }
    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.stamp.keys()
    }
    /// Remove and return the oldest keys until at most `max` remain.
    /// Keys in `keep` are never evicted, so the result may stay above `max`.
    pub fn evict(&mut self, max: usize, keep: &HashSet<K>) -> Vec<K> {
        self.evict_where(max, keep, |_| true)
    }

    /// Like `evict`, but only keys for which `pred` is true are counted
    /// against `max` and may be evicted.
    pub fn evict_where(
        &mut self,
        max: usize,
        keep: &HashSet<K>,
        pred: impl Fn(&K) -> bool,
    ) -> Vec<K> {
        let total = self.stamp.keys().filter(|k| pred(k)).count();
        if total <= max {
            return Vec::new();
        }
        let mut cand: Vec<(u64, K)> = self
            .stamp
            .iter()
            .filter(|(k, _)| pred(k) && !keep.contains(k))
            .map(|(k, s)| (*s, *k))
            .collect();
        cand.sort_by_key(|c| c.0);
        let n = (total - max).min(cand.len());
        let out: Vec<K> = cand.into_iter().take(n).map(|c| c.1).collect();
        for k in &out {
            self.stamp.remove(k);
        }
        out
    }
}

/// Nearest lower-zoom ancestor of `t` for which `has` is true, with the
/// `[u0, v0, u1, v1]` sub-rectangle of the ancestor texture covering `t`
/// (v = 0 at the top edge).
pub fn find_ancestor(
    grid: &TileGrid,
    t: TileCoord,
    has: impl Fn(&TileCoord) -> bool,
) -> Option<(TileCoord, [f32; 4])> {
    let ext = grid.tile_extent(t);
    let c = [(ext[0] + ext[2]) / 2.0, (ext[1] + ext[3]) / 2.0];
    let mut z = t.z;
    while z > grid.min_zoom {
        z -= 1;
        let (x, y) = grid.tile_for_coordinate_and_z(c, z, false);
        if x < 0 || y < 0 {
            return None;
        }
        let a = TileCoord {
            z,
            x: x as u32,
            y: y as u32,
        };
        if has(&a) {
            return Some((a, sub_uv(&ext, &grid.tile_extent(a))));
        }
    }
    None
}

/// Layer id used by the single-layer legacy API (`set_tile_opacity`,
/// `add_tile`, `render`).
pub const LEGACY_LAYER: u32 = 0;
/// Default per-layer tile budget.
pub const DEFAULT_MAX_LAYER_TILES: usize = 512;
/// Default budget shared by all tile layers.
pub const DEFAULT_MAX_TOTAL_TILES: usize = 1024;

/// Cache key of a tile texture: the layer it belongs to plus its coordinate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TileKey {
    pub layer: u32,
    pub coord: TileCoord,
}

/// One tile layer as the renderer sees it.
#[derive(Clone, Debug)]
pub struct TileLayerSpec {
    pub id: u32,
    /// Clamped to `0..=1` when drawn.
    pub opacity: f32,
    pub visible: bool,
    /// Draw order key (lower first); ties keep list order.
    pub z: i32,
    /// Grid of the layer's source (carries the tile size).
    pub grid: TileGrid,
}

/// True when two grids place identical tiles.
pub fn same_grid(a: &TileGrid, b: &TileGrid) -> bool {
    a.extent == b.extent
        && a.origin == b.origin
        && a.tile_size == b.tile_size
        && a.min_zoom == b.min_zoom
        && a.max_zoom == b.max_zoom
        && a.resolutions() == b.resolutions()
}

/// Indices into `specs` of the layers to draw, bottom first: visible layers
/// with a non-zero opacity, sorted by `z`, ties in list order.
pub fn draw_order(specs: &[TileLayerSpec]) -> Vec<usize> {
    let mut v: Vec<usize> = (0..specs.len())
        .filter(|&i| specs[i].visible && clamp_opacity(specs[i].opacity) > 0.0)
        .collect();
    v.sort_by_key(|&i| specs[i].z);
    v
}

/// Draw plan of one layer for one frame.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct LayerPlan {
    /// `(wanted tile, cached ancestor, uv rect)`; drawn first.
    pub fallbacks: Vec<(TileCoord, TileCoord, [f32; 4])>,
    /// Cached wanted tiles; drawn over the fallbacks.
    pub direct: Vec<TileCoord>,
}

impl LayerPlan {
    /// Cached tiles this plan samples (never to be evicted this frame).
    pub fn used(&self) -> HashSet<TileCoord> {
        self.fallbacks
            .iter()
            .map(|f| f.1)
            .chain(self.direct.iter().copied())
            .collect()
    }
}

/// Plan one layer: a wanted tile that is cached is drawn directly, a missing
/// one from its nearest cached ancestor. Each wanted tile appears once, so
/// a layer never paints the same area twice (no double blending at
/// opacity < 1).
pub fn plan_layer(
    grid: &TileGrid,
    wanted: &[TileCoord],
    has: impl Fn(&TileCoord) -> bool,
) -> LayerPlan {
    let mut plan = LayerPlan::default();
    let mut seen = HashSet::new();
    for t in wanted {
        if !seen.insert(*t) {
            continue;
        }
        if has(t) {
            plan.direct.push(*t);
        } else if let Some((a, uv)) = find_ancestor(grid, *t, &has) {
            plan.fallbacks.push((*t, a, uv));
        }
    }
    plan
}

/// Bookkeeping for tile textures of all layers: LRU keyed by `TileKey`, a
/// per-layer and a shared budget, and the set of keys used this frame.
#[derive(Debug, Clone)]
pub struct TileCache {
    lru: Lru<TileKey>,
    pub max_layer: usize,
    pub max_total: usize,
    in_use: HashSet<TileKey>,
}

impl Default for TileCache {
    fn default() -> Self {
        Self {
            lru: Lru::default(),
            max_layer: DEFAULT_MAX_LAYER_TILES,
            max_total: DEFAULT_MAX_TOTAL_TILES,
            in_use: HashSet::new(),
        }
    }
}

impl TileCache {
    pub fn len(&self) -> usize {
        self.lru.len()
    }
    pub fn is_empty(&self) -> bool {
        self.lru.is_empty()
    }
    pub fn insert(&mut self, k: TileKey) {
        self.lru.touch(k);
    }
    pub fn remove(&mut self, k: &TileKey) {
        self.lru.remove(k);
        self.in_use.remove(k);
    }
    /// Forget every tile of `layer`; returns the keys.
    pub fn remove_layer(&mut self, layer: u32) -> Vec<TileKey> {
        let keys: Vec<TileKey> = self
            .lru
            .evict_where(0, &HashSet::new(), |k| k.layer == layer);
        for k in &keys {
            self.in_use.remove(k);
        }
        keys
    }
    /// Record the keys drawn by the frame: they become most recently used
    /// and are protected from eviction until the next call.
    pub fn begin_frame(&mut self, used: HashSet<TileKey>) {
        for k in &used {
            self.lru.touch(*k);
        }
        self.in_use = used;
    }
    /// Evict down to the budgets. Per-layer first (oldest of an over-budget
    /// layer), then the shared limit. Keys used this frame are never
    /// evicted, so a count may stay above its limit.
    pub fn evict(&mut self) -> Vec<TileKey> {
        let mut layers: Vec<u32> = self.lru_layers();
        layers.sort_unstable();
        let mut out = Vec::new();
        for l in layers {
            out.extend(
                self.lru
                    .evict_where(self.max_layer, &self.in_use, |k| k.layer == l),
            );
        }
        out.extend(self.lru.evict(self.max_total, &self.in_use));
        out
    }
    fn lru_layers(&self) -> Vec<u32> {
        let mut s: HashSet<u32> = HashSet::new();
        s.extend(self.lru.keys().map(|k| k.layer));
        s.into_iter().collect()
    }
    pub fn layer_len(&self, layer: u32) -> usize {
        self.lru.keys().filter(|k| k.layer == layer).count()
    }
}

/// UV rectangle of `child` extent inside `anc` extent.
pub fn sub_uv(child: &[f64; 4], anc: &[f64; 4]) -> [f32; 4] {
    let w = anc[2] - anc[0];
    let h = anc[3] - anc[1];
    [
        ((child[0] - anc[0]) / w) as f32,
        ((anc[3] - child[3]) / h) as f32,
        ((child[2] - anc[0]) / w) as f32,
        ((anc[3] - child[1]) / h) as f32,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tc(z: u32, x: u32, y: u32) -> TileCoord {
        TileCoord { z, x, y }
    }

    #[test]
    fn opacity_clamps() {
        assert_eq!(clamp_opacity(2.0), 1.0);
        assert_eq!(clamp_opacity(-1.0), 0.0);
        assert_eq!(clamp_opacity(0.4), 0.4);
        assert_eq!(clamp_opacity(f32::NAN), 1.0);
    }

    #[test]
    fn lru_evicts_oldest() {
        let mut l = Lru::default();
        for k in 0..5 {
            l.touch(k);
        }
        l.touch(0);
        let ev = l.evict(3, &HashSet::new());
        assert_eq!(ev, vec![1, 2]);
        assert_eq!(l.len(), 3);
        assert!(l.evict(3, &HashSet::new()).is_empty());
    }

    #[test]
    fn lru_keeps_protected() {
        let mut l = Lru::default();
        for k in 0..4 {
            l.touch(k);
        }
        let keep: HashSet<i32> = [0, 1].into_iter().collect();
        let ev = l.evict(1, &keep);
        assert_eq!(ev, vec![2, 3]);
        assert_eq!(l.len(), 2);
    }

    #[test]
    fn ancestor_found_with_uv() {
        let g = TileGrid::xyz(5);
        let mut have = HashSet::new();
        have.insert(tc(1, 1, 0));
        let (a, uv) = find_ancestor(&g, tc(3, 5, 3), |t| have.contains(t)).unwrap();
        assert_eq!(a, tc(1, 1, 0));
        // (5,3) at z3 inside (1,0) at z1: local x 1 of 4, y 3 of 4.
        assert_eq!(uv, [0.25, 0.75, 0.5, 1.0]);
    }

    fn spec(id: u32, z: i32, visible: bool, opacity: f32) -> TileLayerSpec {
        TileLayerSpec {
            id,
            opacity,
            visible,
            z,
            grid: TileGrid::xyz(5),
        }
    }

    fn key(layer: u32, z: u32, x: u32, y: u32) -> TileKey {
        TileKey {
            layer,
            coord: tc(z, x, y),
        }
    }

    #[test]
    fn draw_order_by_z_then_list() {
        let s = vec![
            spec(1, 5, true, 1.0),
            spec(2, 0, true, 1.0),
            spec(3, 5, false, 1.0),
            spec(4, 0, true, 0.0),
            spec(5, 0, true, 0.5),
        ];
        assert_eq!(draw_order(&s), vec![1, 4, 0]);
    }

    #[test]
    fn plan_is_per_layer_and_single_paint() {
        let g = TileGrid::xyz(5);
        // Layer A has the ancestor, layer B does not.
        let a: HashSet<TileKey> = [key(1, 1, 1, 0)].into_iter().collect();
        let w = [tc(3, 5, 3), tc(3, 5, 3)];
        let pa = plan_layer(&g, &w, |c| {
            a.contains(&TileKey {
                layer: 1,
                coord: *c,
            })
        });
        let pb = plan_layer(&g, &w, |c| {
            a.contains(&TileKey {
                layer: 2,
                coord: *c,
            })
        });
        assert_eq!(pa.fallbacks.len(), 1);
        assert!(pa.direct.is_empty());
        assert_eq!(pa.used(), [tc(1, 1, 0)].into_iter().collect());
        assert_eq!(pb, LayerPlan::default());
        // A cached tile is drawn directly and not also as fallback.
        let pc = plan_layer(&g, &[tc(3, 5, 3)], |c| {
            *c == tc(3, 5, 3) || *c == tc(1, 1, 0)
        });
        assert_eq!(pc.direct, vec![tc(3, 5, 3)]);
        assert!(pc.fallbacks.is_empty());
    }

    #[test]
    fn cache_per_layer_budget_and_protection() {
        let mut c = TileCache {
            max_layer: 2,
            max_total: 100,
            ..Default::default()
        };
        for x in 0..4 {
            c.insert(key(1, 3, x, 0));
        }
        c.insert(key(2, 3, 0, 0));
        c.begin_frame([key(1, 3, 0, 0)].into_iter().collect());
        let ev = c.evict();
        // Oldest unprotected of layer 1 go: x=1,2 (x=0 is protected).
        assert_eq!(ev.len(), 2);
        assert!(ev.contains(&key(1, 3, 1, 0)) && ev.contains(&key(1, 3, 2, 0)));
        assert_eq!(c.layer_len(1), 2);
        assert_eq!(c.layer_len(2), 1);
    }

    #[test]
    fn cache_shared_limit_and_remove_layer() {
        let mut c = TileCache {
            max_layer: 10,
            max_total: 3,
            ..Default::default()
        };
        for x in 0..2 {
            c.insert(key(1, 3, x, 0));
            c.insert(key(2, 3, x, 0));
        }
        let used: HashSet<TileKey> = [key(1, 3, 0, 0), key(1, 3, 1, 0)].into_iter().collect();
        c.begin_frame(used);
        let ev = c.evict();
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].layer, 2);
        let gone = c.remove_layer(1);
        assert_eq!(gone.len(), 2);
        assert_eq!(c.layer_len(1), 0);
        assert_eq!(c.len(), 1);
    }

    #[test]
    fn grid_compare() {
        assert!(same_grid(&TileGrid::xyz(5), &TileGrid::xyz(5)));
        assert!(!same_grid(&TileGrid::xyz(5), &TileGrid::xyz(6)));
        let g4326 = TileGrid::for_extent([-180.0, -90.0, 180.0, 90.0], 5, 0, 256);
        assert!(!same_grid(&TileGrid::xyz(5), &g4326));
        let mut moved = TileGrid::xyz(5);
        moved.origin = [0.0, 0.0];
        assert!(!same_grid(&TileGrid::xyz(5), &moved));
    }

    #[test]
    fn ancestor_prefers_nearest_and_none() {
        let g = TileGrid::xyz(5);
        let mut have = HashSet::new();
        have.insert(tc(0, 0, 0));
        have.insert(tc(2, 1, 1));
        let (a, _) = find_ancestor(&g, tc(3, 2, 3), |t| have.contains(t)).unwrap();
        assert_eq!(a, tc(2, 1, 1));
        assert!(find_ancestor(&g, tc(3, 2, 3), |_| false).is_none());
        assert!(find_ancestor(&g, tc(0, 0, 0), |_| true).is_none());
    }
}
