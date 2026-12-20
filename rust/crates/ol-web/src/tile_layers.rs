//! Pure per-layer tile source model for the web glue: url templates,
//! request planning, in-flight/failed tracking, stale-response handling and
//! the shared concurrency limit. No DOM; tested natively.
use crate::load_events::UrlFn;
use crate::wms::WmsConfig;
use ol_core::tilegrid::{TileCoord, TileGrid};
use std::collections::{HashMap, HashSet};

/// Maximum tile requests in flight across all layers.
pub const MAX_IN_FLIGHT: usize = 16;

/// Expand a tile url template: `{z}`, `{x}`, `{y}`, `{-y}` (rows - 1 - y,
/// the TMS row) and one `{a-c}` / `{0-9}` subdomain range, picked by
/// `(x + y) % count` like OpenLayers. `rows` is the row count at `t.z`.
pub fn expand_template(template: &str, t: TileCoord, rows: i64) -> String {
    let mut s = template
        .replace("{z}", &t.z.to_string())
        .replace("{x}", &t.x.to_string())
        .replace("{y}", &t.y.to_string())
        .replace("{-y}", &(rows - 1 - t.y as i64).to_string());
    // First `{c-c}` range of single characters.
    let b = s.as_bytes();
    let mut i = 0;
    while i + 5 <= b.len() {
        if b[i] == b'{' && b[i + 2] == b'-' && b[i + 4] == b'}' {
            let (lo, hi) = (b[i + 1], b[i + 3]);
            let ok = (lo.is_ascii_lowercase() && hi.is_ascii_lowercase()
                || lo.is_ascii_digit() && hi.is_ascii_digit())
                && lo <= hi;
            if ok {
                let n = (hi - lo) as u64 + 1;
                let pick = lo + ((t.x as u64 + t.y as u64) % n) as u8;
                s.replace_range(i..i + 5, &(pick as char).to_string());
                break;
            }
        }
        i += 1;
    }
    s
}

/// Expand `template` for `t` on `grid`.
pub fn tile_url(template: &str, grid: &TileGrid, t: TileCoord) -> String {
    expand_template(template, t, grid.full_tile_range(t.z).height())
}

/// One source as the frame loop sees it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct LayerSource {
    /// Stable id (`LayerCell::uid`).
    pub id: u32,
    pub url: String,
    pub max_zoom: u32,
    /// A WMS source: the url is built from the tile coordinate (BBOX)
    /// instead of expanding `url`.
    pub wms: Option<WmsConfig>,
    /// A `tileUrlFunction`; wins over `wms` and `url`.
    pub url_fn: Option<UrlFn>,
    /// Device pixel ratio and view projection code (WMS / url function).
    pub pixel_ratio: f64,
    pub view_code: String,
}

/// The request url of tile `t` of a source; `None` when the source has no
/// url for it (outside the grid, or the url function returned nothing).
pub fn source_tile_url(src: &LayerSource, grid: &TileGrid, t: TileCoord) -> Option<String> {
    let pr = if src.pixel_ratio > 0.0 {
        src.pixel_ratio
    } else {
        1.0
    };
    if let Some(f) = &src.url_fn {
        return (f.0)(t, pr, &src.view_code);
    }
    if let Some(w) = &src.wms {
        return crate::wms::wms_tile_url(w, grid, t, pr, &src.view_code);
    }
    // An unconfigured source (e.g. a TileJSON that has not loaded yet)
    // draws nothing.
    if src.url.is_empty() {
        return None;
    }
    Some(tile_url(&src.url, grid, t))
}

/// A request to start.
#[derive(Clone, Debug, PartialEq)]
pub struct TileRequest {
    pub layer: u32,
    pub coord: TileCoord,
    /// Source generation at start; a response with another one is stale.
    pub generation: u64,
    pub url: String,
}

#[derive(Debug)]
struct LayerState {
    src: LayerSource,
    generation: u64,
    in_flight: HashSet<TileCoord>,
    failed: HashSet<TileCoord>,
}

/// What `TileModel::sync` changed.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SyncResult {
    /// Layers whose cached tiles must be dropped (url/max zoom changed).
    pub cleared: Vec<u32>,
    /// Layers that left the map (tiles must be freed).
    pub removed: Vec<u32>,
}

#[derive(Debug, Default)]
pub struct TileModel {
    layers: HashMap<u32, LayerState>,
    next_gen: u64,
}

impl TileModel {
    /// Reconcile with the current set of XYZ layers (visible or not). A new
    /// layer starts a fresh generation; a changed url or max zoom bumps the
    /// generation (older responses become stale) and clears failures.
    pub fn sync(&mut self, sources: &[LayerSource]) -> SyncResult {
        let mut r = SyncResult::default();
        let ids: HashSet<u32> = sources.iter().map(|s| s.id).collect();
        let mut gone: Vec<u32> = self
            .layers
            .keys()
            .copied()
            .filter(|k| !ids.contains(k))
            .collect();
        gone.sort_unstable();
        for k in gone {
            self.layers.remove(&k);
            r.removed.push(k);
        }
        for s in sources {
            match self.layers.get_mut(&s.id) {
                Some(l) if l.src == *s => {}
                Some(l) => {
                    self.next_gen += 1;
                    l.generation = self.next_gen;
                    l.src = s.clone();
                    l.in_flight.clear();
                    l.failed.clear();
                    r.cleared.push(s.id);
                }
                None => {
                    self.next_gen += 1;
                    self.layers.insert(
                        s.id,
                        LayerState {
                            src: s.clone(),
                            generation: self.next_gen,
                            in_flight: HashSet::new(),
                            failed: HashSet::new(),
                        },
                    );
                }
            }
        }
        r
    }

    pub fn in_flight_total(&self) -> usize {
        self.layers.values().map(|l| l.in_flight.len()).sum()
    }

    pub fn in_flight(&self, layer: u32) -> usize {
        self.layers.get(&layer).map_or(0, |l| l.in_flight.len())
    }

    pub fn failed(&self, layer: u32, t: &TileCoord) -> bool {
        self.layers
            .get(&layer)
            .is_some_and(|l| l.failed.contains(t))
    }

    /// Plan new requests. `wanted` is `(layer, grid, tiles)` in priority
    /// order (the caller lists visible layers only, topmost first). Tiles
    /// that are cached (`has`), in flight or failed are skipped; at most
    /// `MAX_IN_FLIGHT - in flight` are started, and they are marked in
    /// flight. Layers are served round-robin so one cannot starve another.
    pub fn plan(
        &mut self,
        wanted: &[(u32, &TileGrid, Vec<TileCoord>)],
        has: impl Fn(u32, &TileCoord) -> bool,
    ) -> Vec<TileRequest> {
        let mut budget = MAX_IN_FLIGHT.saturating_sub(self.in_flight_total());
        let mut queues: Vec<(u32, &TileGrid, Vec<TileCoord>, usize)> = Vec::new();
        for (id, grid, tiles) in wanted {
            let Some(l) = self.layers.get(id) else {
                continue;
            };
            let todo: Vec<TileCoord> = tiles
                .iter()
                .copied()
                .filter(|t| !has(*id, t) && !l.in_flight.contains(t) && !l.failed.contains(t))
                .collect();
            queues.push((*id, grid, todo, 0));
        }
        let mut out = Vec::new();
        while budget > 0 {
            let mut progressed = false;
            for (id, grid, todo, next) in &mut queues {
                if budget == 0 {
                    break;
                }
                let Some(t) = todo.get(*next).copied() else {
                    continue;
                };
                *next += 1;
                progressed = true;
                let Some(l) = self.layers.get_mut(id) else {
                    continue;
                };
                if !l.in_flight.insert(t) {
                    continue;
                }
                let Some(url) = source_tile_url(&l.src, grid, t) else {
                    // No url for this tile: do not ask again.
                    l.in_flight.remove(&t);
                    l.failed.insert(t);
                    continue;
                };
                budget -= 1;
                out.push(TileRequest {
                    layer: *id,
                    coord: t,
                    generation: l.generation,
                    url,
                });
            }
            if !progressed {
                break;
            }
        }
        out
    }

    /// A request finished. Returns true when the result belongs to the
    /// current generation of an existing layer (the caller then uploads the
    /// tile on success); stale results are ignored and change nothing.
    pub fn complete(&mut self, layer: u32, t: TileCoord, generation: u64, ok: bool) -> bool {
        let Some(l) = self.layers.get_mut(&layer) else {
            return false;
        };
        if l.generation != generation {
            return false;
        }
        l.in_flight.remove(&t);
        if !ok {
            l.failed.insert(t);
        }
        true
    }

    /// Whether `generation` is the current one of an existing `layer`.
    pub fn is_current(&self, layer: u32, generation: u64) -> bool {
        self.layers
            .get(&layer)
            .is_some_and(|l| l.generation == generation)
    }

    /// Forget failures of a layer so they are retried.
    pub fn retry_failed(&mut self, layer: u32) {
        if let Some(l) = self.layers.get_mut(&layer) {
            l.failed.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wms::WmsConfig;
    use std::rc::Rc;

    fn tc(z: u32, x: u32, y: u32) -> TileCoord {
        TileCoord { z, x, y }
    }
    fn src(id: u32, url: &str) -> LayerSource {
        LayerSource {
            id,
            url: url.into(),
            max_zoom: 19,
            ..Default::default()
        }
    }

    #[test]
    fn wms_and_url_function_sources() {
        let g = TileGrid::xyz(5);
        let mut s = src(1, "");
        s.view_code = "EPSG:3857".into();
        s.pixel_ratio = 1.0;
        s.wms = Some(WmsConfig {
            urls: vec!["w".into()],
            params: vec![("LAYERS".into(), "l".into())],
            server_type: None,
            hidpi: true,
            projection: None,
        });
        let u = source_tile_url(&s, &g, tc(1, 0, 0)).unwrap();
        assert!(
            u.starts_with("w?REQUEST=GetMap") && u.contains("BBOX="),
            "{u}"
        );
        // A url function wins and sees the pixel ratio and projection.
        s.pixel_ratio = 2.0;
        s.url_fn = Some(UrlFn(Rc::new(|t, pr, code| {
            (t.x == 0).then(|| format!("{}-{}-{}", t.z, pr, code))
        })));
        assert_eq!(
            source_tile_url(&s, &g, tc(1, 0, 0)).unwrap(),
            "1-2-EPSG:3857"
        );
        // No url for a tile: it is marked failed and no request is made.
        let mut m = TileModel::default();
        m.sync(std::slice::from_ref(&s));
        let w = vec![(1, &g, vec![tc(1, 0, 0), tc(1, 1, 0)])];
        let r = m.plan(&w, |_, _| false);
        assert_eq!(r.len(), 1);
        assert!(m.failed(1, &tc(1, 1, 0)));
        // Params change: the source differs, so the layer is cleared.
        let mut s2 = s.clone();
        s2.url_fn = None;
        s2.wms
            .as_mut()
            .unwrap()
            .params
            .push(("TIME".into(), "1".into()));
        assert_eq!(m.sync(&[s2]).cleared, vec![1]);
        assert!(!m.complete(1, tc(1, 0, 0), r[0].generation, true));
    }

    #[test]
    fn url_templates() {
        assert_eq!(
            expand_template("https://x/{z}/{x}/{y}.png", tc(3, 4, 5), 8),
            "https://x/3/4/5.png"
        );
        assert_eq!(expand_template("u/{z}/{x}/{-y}", tc(3, 4, 5), 8), "u/3/4/2");
        assert_eq!(expand_template("{a-c}.t/{z}", tc(1, 1, 1), 2), "c.t/1");
        assert_eq!(expand_template("{a-c}.t/{z}", tc(1, 1, 0), 2), "b.t/1");
        assert_eq!(expand_template("h{0-3}/{x}", tc(2, 3, 2), 4), "h1/3");
        // Not a range: left alone.
        assert_eq!(expand_template("{c-a}/{z}", tc(0, 0, 0), 1), "{c-a}/0");
    }

    #[test]
    fn url_uses_grid_rows() {
        let g = TileGrid::xyz(5);
        assert_eq!(tile_url("{z}/{x}/{-y}", &g, tc(2, 1, 0)), "2/1/3");
    }

    #[test]
    fn plan_skips_cached_inflight_failed() {
        let g = TileGrid::xyz(5);
        let mut m = TileModel::default();
        m.sync(&[src(1, "a/{z}/{x}/{y}")]);
        let w = vec![(1, &g, vec![tc(2, 0, 0), tc(2, 1, 0), tc(2, 2, 0)])];
        let r = m.plan(&w, |_, t| *t == tc(2, 0, 0));
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].url, "a/2/1/0");
        // Second pass: both in flight, nothing new.
        assert!(m.plan(&w, |_, t| *t == tc(2, 0, 0)).is_empty());
        assert!(m.complete(1, tc(2, 1, 0), r[0].generation, false));
        assert!(m.failed(1, &tc(2, 1, 0)));
        assert!(m.complete(1, tc(2, 2, 0), r[1].generation, true));
        assert!(m
            .plan(&w, |_, t| *t == tc(2, 0, 0) || *t == tc(2, 2, 0))
            .is_empty());
        m.retry_failed(1);
        assert_eq!(
            m.plan(&w, |_, t| *t == tc(2, 0, 0) || *t == tc(2, 2, 0))
                .len(),
            1
        );
    }

    #[test]
    fn concurrency_shared_and_fair() {
        let g = TileGrid::xyz(6);
        let mut m = TileModel::default();
        m.sync(&[src(1, "a"), src(2, "b")]);
        let tiles: Vec<TileCoord> = (0..20).map(|x| tc(5, x, 0)).collect();
        let w = vec![(1, &g, tiles.clone()), (2, &g, tiles)];
        let r = m.plan(&w, |_, _| false);
        assert_eq!(r.len(), MAX_IN_FLIGHT);
        assert_eq!(r.iter().filter(|q| q.layer == 1).count(), MAX_IN_FLIGHT / 2);
        assert_eq!(m.in_flight_total(), MAX_IN_FLIGHT);
        assert!(m.plan(&w, |_, _| false).is_empty());
        // One finishing frees one slot.
        assert!(m.complete(1, r[0].coord, r[0].generation, true));
        assert_eq!(m.plan(&w, |_, _| false).len(), 1);
    }

    #[test]
    fn url_change_makes_old_responses_stale() {
        let g = TileGrid::xyz(5);
        let mut m = TileModel::default();
        m.sync(&[src(1, "a")]);
        let w = vec![(1, &g, vec![tc(1, 0, 0)])];
        let r = m.plan(&w, |_, _| false);
        let res = m.sync(&[src(1, "b")]);
        assert_eq!(res.cleared, vec![1]);
        assert!(!m.complete(1, tc(1, 0, 0), r[0].generation, true));
        assert_eq!(m.in_flight(1), 0);
        let r2 = m.plan(&w, |_, _| false);
        assert_eq!(r2.len(), 1);
        assert_eq!(r2[0].url, "b");
        // Unchanged sync keeps state.
        assert_eq!(m.sync(&[src(1, "b")]), SyncResult::default());
        assert_eq!(m.in_flight(1), 1);
    }

    #[test]
    fn removed_layer_is_reported_and_stale() {
        let g = TileGrid::xyz(5);
        let mut m = TileModel::default();
        m.sync(&[src(1, "a"), src(2, "b")]);
        let r = m.plan(&[(1, &g, vec![tc(1, 0, 0)])], |_, _| false);
        let res = m.sync(&[src(2, "b")]);
        assert_eq!(res.removed, vec![1]);
        assert!(!m.complete(1, tc(1, 0, 0), r[0].generation, true));
        // Unknown layers are not planned.
        assert!(m
            .plan(&[(1, &g, vec![tc(1, 0, 0)])], |_, _| false)
            .is_empty());
    }
}
