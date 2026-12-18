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
    /// Remove and return the oldest keys until at most `max` remain.
    /// Keys in `keep` are never evicted, so the result may stay above `max`.
    pub fn evict(&mut self, max: usize, keep: &HashSet<K>) -> Vec<K> {
        if self.stamp.len() <= max {
            return Vec::new();
        }
        let mut cand: Vec<(u64, K)> = self
            .stamp
            .iter()
            .filter(|(k, _)| !keep.contains(k))
            .map(|(k, s)| (*s, *k))
            .collect();
        cand.sort_by_key(|c| c.0);
        let n = (self.stamp.len() - max).min(cand.len());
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
