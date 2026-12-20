//! Pure model of image layers (`ol/layer/Image` with `ImageWMS` /
//! `ImageStatic`): one image per layer, requested for the view extent
//! enlarged by `ratio`, re-requested when the view leaves it (debounced),
//! stale responses ignored, the previous image kept until the new one is
//! ready. No DOM; tested natively.
use crate::load_events::SourceHooks;
use crate::wms::{self, Params, WmsConfig, DECIMALS};
use ol_core::extent::{contains_extent, get_center, get_for_view_and_size, Extent};
use ol_core::math;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// `ImageWMS` default `ratio`.
pub const DEFAULT_RATIO: f64 = 1.5;
/// A new image is requested once the wanted view has been unchanged for
/// this long (unless the layer has no image yet).
pub const DEBOUNCE_MS: f64 = 100.0;

/// `ol/source/Image.js#getRequestExtent`: the view `extent` grown by
/// `ratio` (1 = the view itself), aligned to whole image pixels.
pub fn request_extent(extent: &Extent, resolution: f64, pixel_ratio: f64, ratio: f64) -> Extent {
    let image_res = resolution / pixel_ratio;
    let center = get_center(extent);
    let vw = math::ceil((extent[2] - extent[0]) / image_res, DECIMALS);
    let vh = math::ceil((extent[3] - extent[1]) / image_res, DECIMALS);
    let mw = math::ceil((ratio - 1.0) * vw / 2.0, DECIMALS);
    let mh = math::ceil((ratio - 1.0) * vh / 2.0, DECIMALS);
    get_for_view_and_size(center, image_res, 0.0, [vw + 2.0 * mw, vh + 2.0 * mh])
}

/// For each image layer in a z-ordered layer list (`true` = tile layer,
/// `false` = image layer), the number of tile layers before it: the
/// `ImageLayerSpec::after_tiles` values, in list order.
pub fn after_tiles(order: &[bool]) -> Vec<usize> {
    let mut tiles = 0;
    let mut out = Vec::new();
    for is_tile in order {
        if *is_tile {
            tiles += 1;
        } else {
            out.push(tiles);
        }
    }
    out
}

/// The two kinds of image sources.
#[derive(Clone, Debug, PartialEq)]
pub enum ImageKind {
    /// `ImageWMS`: `cfg.urls` holds the single url (or none).
    Wms { cfg: WmsConfig, ratio: f64 },
    /// `ImageStatic`: one image over `extent`.
    Static { url: String, extent: Extent },
}

/// State of an image source shared by its JS object and the layers using
/// it. Every change bumps `rev`.
pub struct ImageSourceCell {
    kind: RefCell<ImageKind>,
    hooks: Rc<SourceHooks>,
    rev: Cell<u64>,
    attributions: String,
}

impl ImageSourceCell {
    pub fn new(kind: ImageKind, attributions: String) -> Rc<Self> {
        Rc::new(Self {
            kind: RefCell::new(kind),
            hooks: SourceHooks::new(),
            rev: Cell::new(0),
            attributions,
        })
    }
    pub fn kind(&self) -> ImageKind {
        self.kind.borrow().clone()
    }
    pub fn hooks(&self) -> &Rc<SourceHooks> {
        &self.hooks
    }
    pub fn rev(&self) -> u64 {
        self.rev.get()
    }
    pub fn attributions(&self) -> &str {
        &self.attributions
    }
    fn bump(&self) {
        self.rev.set(self.rev.get() + 1);
    }
    /// The url (WMS service url or static image url); empty for none.
    pub fn url(&self) -> String {
        match &*self.kind.borrow() {
            ImageKind::Wms { cfg, .. } => cfg.urls.first().cloned().unwrap_or_default(),
            ImageKind::Static { url, .. } => url.clone(),
        }
    }
    pub fn set_url(&self, u: &str) {
        if self.url() == u {
            return;
        }
        match &mut *self.kind.borrow_mut() {
            ImageKind::Wms { cfg, .. } => {
                cfg.urls = if u.is_empty() { vec![] } else { vec![u.into()] }
            }
            ImageKind::Static { url, .. } => *url = u.to_string(),
        }
        self.bump();
    }
    /// The WMS params (empty for a static image).
    pub fn params(&self) -> Params {
        match &*self.kind.borrow() {
            ImageKind::Wms { cfg, .. } => cfg.params.clone(),
            ImageKind::Static { .. } => Vec::new(),
        }
    }
    pub fn set_params(&self, p: Params) {
        if let ImageKind::Wms { cfg, .. } = &mut *self.kind.borrow_mut() {
            cfg.params = p;
        }
        self.bump();
    }
    pub fn update_params(&self, upd: &[(String, Option<String>)]) {
        if let ImageKind::Wms { cfg, .. } = &mut *self.kind.borrow_mut() {
            wms::params_update(&mut cfg.params, upd);
        }
        self.bump();
    }
}

/// An image source as the frame loop sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageDesc {
    /// Stable id (`LayerCell::uid`).
    pub id: u32,
    pub kind: ImageKind,
    /// View projection code (the WMS `CRS` when the source has none).
    pub view_code: String,
    /// Device pixel ratio.
    pub pixel_ratio: f64,
}

/// A request to start.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageRequest {
    pub layer: u32,
    /// Source generation at start; a response with another one is stale.
    pub generation: u64,
    /// Request number; only the latest one of a layer is accepted.
    pub seq: u64,
    pub url: String,
    /// Extent the image covers once loaded.
    pub extent: Extent,
}

type Key = [f64; 5];

#[derive(Debug, Clone)]
struct Shown {
    extent: Extent,
    resolution: f64,
}

#[derive(Debug, Clone)]
struct InFlight {
    seq: u64,
    extent: Extent,
    resolution: f64,
    key: Key,
}

#[derive(Debug)]
struct State {
    desc: ImageDesc,
    generation: u64,
    seq: u64,
    shown: Option<Shown>,
    in_flight: Option<InFlight>,
    failed: Option<Key>,
    pending: Option<(Key, f64)>,
}

/// What `ImageModel::sync` changed.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ImageSync {
    /// Layers whose source changed: their loaded image is outdated (the
    /// renderer may keep showing it until the new one arrives).
    pub cleared: Vec<u32>,
    /// Layers that left the map.
    pub removed: Vec<u32>,
}

#[derive(Debug, Default)]
pub struct ImageModel {
    layers: HashMap<u32, State>,
    next_gen: u64,
}

impl ImageModel {
    pub fn sync(&mut self, descs: &[ImageDesc]) -> ImageSync {
        let mut r = ImageSync::default();
        let ids: HashSet<u32> = descs.iter().map(|d| d.id).collect();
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
        for d in descs {
            self.next_gen += 1;
            let generation = self.next_gen;
            match self.layers.get_mut(&d.id) {
                Some(l) if l.desc == *d => {
                    self.next_gen -= 1;
                }
                Some(l) => {
                    l.generation = generation;
                    l.desc = d.clone();
                    l.shown = None;
                    l.in_flight = None;
                    l.failed = None;
                    l.pending = None;
                    r.cleared.push(d.id);
                }
                None => {
                    self.layers.insert(
                        d.id,
                        State {
                            desc: d.clone(),
                            generation,
                            seq: 0,
                            shown: None,
                            in_flight: None,
                            failed: None,
                            pending: None,
                        },
                    );
                }
            }
        }
        r
    }

    pub fn in_flight_total(&self) -> usize {
        self.layers
            .values()
            .filter(|l| l.in_flight.is_some())
            .count()
    }

    pub fn in_flight(&self, layer: u32) -> bool {
        self.layers
            .get(&layer)
            .is_some_and(|l| l.in_flight.is_some())
    }

    /// Extent of the image the layer shows, if any.
    pub fn shown_extent(&self, layer: u32) -> Option<Extent> {
        self.layers.get(&layer)?.shown.as_ref().map(|s| s.extent)
    }

    /// Decide whether layer `id` needs a new image for the view
    /// (`view_extent`, `resolution`) at time `now` (ms). At most one
    /// request per call; it replaces any request in flight (whose answer
    /// then becomes stale).
    pub fn plan(
        &mut self,
        id: u32,
        view_extent: &Extent,
        resolution: f64,
        now: f64,
    ) -> Option<ImageRequest> {
        let l = self.layers.get_mut(&id)?;
        match l.desc.kind.clone() {
            ImageKind::Static { url, extent } => {
                if url.is_empty()
                    || l.shown.is_some()
                    || l.in_flight.is_some()
                    || l.failed.is_some()
                {
                    return None;
                }
                Some(issue(l, url, extent, 0.0, [0.0; 5]))
            }
            ImageKind::Wms { cfg, ratio } => {
                if cfg.urls.is_empty()
                    || resolution.is_nan()
                    || resolution <= 0.0
                    || view_extent[2] <= view_extent[0]
                    || view_extent[3] <= view_extent[1]
                {
                    return None;
                }
                let pr = if l.desc.pixel_ratio > 0.0 {
                    l.desc.pixel_ratio
                } else {
                    1.0
                };
                let want = request_extent(view_extent, resolution, pr, 1.0);
                let key = [want[0], want[1], want[2], want[3], resolution];
                let covers = |e: &Extent, r: f64| r == resolution && contains_extent(e, &want);
                if l.shown
                    .as_ref()
                    .is_some_and(|s| covers(&s.extent, s.resolution))
                {
                    l.pending = None;
                    return None;
                }
                if l.in_flight
                    .as_ref()
                    .is_some_and(|f| covers(&f.extent, f.resolution))
                {
                    l.pending = None;
                    return None;
                }
                if l.failed == Some(key) {
                    return None;
                }
                if l.shown.is_some() {
                    match l.pending {
                        Some((k, since)) if k == key => {
                            if now - since < DEBOUNCE_MS {
                                return None;
                            }
                        }
                        _ => {
                            l.pending = Some((key, now));
                            return None;
                        }
                    }
                }
                l.pending = None;
                let ext = request_extent(view_extent, resolution, pr, ratio.max(1.0));
                let eff = wms::effective_pixel_ratio(cfg.hidpi, cfg.server_type.as_deref(), pr);
                let code = cfg.projection.as_deref().unwrap_or(&l.desc.view_code);
                let src = wms::image_src(
                    &ext,
                    resolution,
                    eff,
                    code,
                    &wms::axis_of(code),
                    &cfg.urls[0],
                    &wms::request_params(&cfg.params, "GetMap"),
                    cfg.server_type.as_deref(),
                );
                match src {
                    Ok(url) => Some(issue(l, url, ext, resolution, key)),
                    Err(_) => {
                        l.failed = Some(key);
                        None
                    }
                }
            }
        }
    }

    /// A request finished. Returns true when it is the latest request of the
    /// current generation of an existing layer: on success the caller then
    /// shows the image (the layer's `shown` extent is updated here); stale
    /// results change nothing.
    pub fn complete(&mut self, layer: u32, generation: u64, seq: u64, ok: bool) -> bool {
        let Some(l) = self.layers.get_mut(&layer) else {
            return false;
        };
        if l.generation != generation || l.in_flight.as_ref().map(|f| f.seq) != Some(seq) {
            return false;
        }
        let f = l.in_flight.take().expect("checked above");
        if ok {
            l.shown = Some(Shown {
                extent: f.extent,
                resolution: f.resolution,
            });
            l.failed = None;
        } else {
            l.failed = Some(f.key);
        }
        true
    }

    /// Whether `generation` is the current one of an existing `layer`.
    pub fn is_current(&self, layer: u32, generation: u64) -> bool {
        self.layers
            .get(&layer)
            .is_some_and(|l| l.generation == generation)
    }

    /// Forget a layer's failure so it is retried.
    pub fn retry_failed(&mut self, layer: u32) {
        if let Some(l) = self.layers.get_mut(&layer) {
            l.failed = None;
        }
    }
}

fn issue(l: &mut State, url: String, extent: Extent, resolution: f64, key: Key) -> ImageRequest {
    l.seq += 1;
    l.in_flight = Some(InFlight {
        seq: l.seq,
        extent,
        resolution,
        key,
    });
    ImageRequest {
        layer: l.desc.id,
        generation: l.generation,
        seq: l.seq,
        url,
        extent,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wms_desc(id: u32, ratio: f64) -> ImageDesc {
        ImageDesc {
            id,
            kind: ImageKind::Wms {
                cfg: WmsConfig {
                    urls: vec!["https://x/wms".into()],
                    params: vec![("LAYERS".into(), "l".into())],
                    server_type: None,
                    hidpi: true,
                    projection: None,
                },
                ratio,
            },
            view_code: "EPSG:3857".into(),
            pixel_ratio: 1.0,
        }
    }
    fn view(cx: f64, cy: f64, half: f64) -> Extent {
        [cx - half, cy - half, cx + half, cy + half]
    }

    #[test]
    fn request_extent_ratio() {
        let e = [0.0, 0.0, 100.0, 100.0];
        assert_eq!(
            request_extent(&e, 1.0, 1.0, 1.5),
            [-25.0, -25.0, 125.0, 125.0]
        );
        assert_eq!(request_extent(&e, 1.0, 1.0, 1.0), e);
        // Device pixels: same extent, snapped to whole image pixels.
        assert_eq!(
            request_extent(&e, 1.0, 2.0, 1.5),
            [-25.0, -25.0, 125.0, 125.0]
        );
        // Fractional: 10.5 px wide at res 1 -> 11 px, margin ceil(2.75)=3.
        let r = request_extent(&[0.0, 0.0, 10.5, 10.5], 1.0, 1.0, 1.5);
        assert_eq!(r[2] - r[0], 17.0);
    }

    #[test]
    fn after_tiles_counts_preceding_tile_layers() {
        assert_eq!(
            after_tiles(&[true, false, true, false, false]),
            vec![1, 2, 2]
        );
        assert_eq!(after_tiles(&[false, true]), vec![0]);
        assert!(after_tiles(&[true]).is_empty());
    }

    #[test]
    fn first_request_is_immediate_and_url_has_bbox() {
        let mut m = ImageModel::default();
        m.sync(&[wms_desc(1, 1.5)]);
        let r = m.plan(1, &view(0.0, 0.0, 50.0), 1.0, 0.0).unwrap();
        assert_eq!(r.extent, [-75.0, -75.0, 75.0, 75.0]);
        assert!(r.url.contains("WIDTH=150&HEIGHT=150"), "{}", r.url);
        assert!(r.url.contains("BBOX=-75%2C-75%2C75%2C75"), "{}", r.url);
        assert!(r.url.contains("CRS=EPSG%3A3857"));
        // In flight and covering: nothing more.
        assert!(m.plan(1, &view(0.0, 0.0, 50.0), 1.0, 1.0).is_none());
        assert!(m.in_flight(1));
    }

    #[test]
    fn image_kept_while_view_inside_then_debounced_refetch() {
        let mut m = ImageModel::default();
        m.sync(&[wms_desc(1, 1.5)]);
        let r = m.plan(1, &view(0.0, 0.0, 50.0), 1.0, 0.0).unwrap();
        assert!(m.complete(1, r.generation, r.seq, true));
        assert_eq!(m.shown_extent(1), Some([-75.0, -75.0, 75.0, 75.0]));
        // Pan inside the loaded image: no request.
        assert!(m.plan(1, &view(20.0, 0.0, 50.0), 1.0, 10.0).is_none());
        // Pan outside: waits for the view to settle.
        let out = view(200.0, 0.0, 50.0);
        assert!(m.plan(1, &out, 1.0, 20.0).is_none());
        assert!(m.plan(1, &out, 1.0, 100.0).is_none());
        // The view moved again: the timer restarts.
        let out2 = view(210.0, 0.0, 50.0);
        assert!(m.plan(1, &out2, 1.0, 130.0).is_none());
        assert!(m.plan(1, &out2, 1.0, 200.0).is_none());
        let r2 = m.plan(1, &out2, 1.0, 231.0).unwrap();
        assert_eq!(r2.seq, 2);
        // The old image is still known until the new one arrives.
        assert_eq!(m.shown_extent(1), Some([-75.0, -75.0, 75.0, 75.0]));
        assert!(m.complete(1, r2.generation, r2.seq, true));
        assert_eq!(m.shown_extent(1), Some([135.0, -75.0, 285.0, 75.0]));
    }

    #[test]
    fn resolution_change_refetches() {
        let mut m = ImageModel::default();
        m.sync(&[wms_desc(1, 1.0)]);
        let r = m.plan(1, &view(0.0, 0.0, 50.0), 1.0, 0.0).unwrap();
        m.complete(1, r.generation, r.seq, true);
        let v = view(0.0, 0.0, 25.0);
        assert!(m.plan(1, &v, 0.5, 10.0).is_none());
        assert!(m.plan(1, &v, 0.5, 200.0).is_some());
    }

    #[test]
    fn superseded_request_is_stale() {
        let mut m = ImageModel::default();
        m.sync(&[wms_desc(1, 1.0)]);
        let r1 = m.plan(1, &view(0.0, 0.0, 50.0), 1.0, 0.0).unwrap();
        // The view moves away before the first image arrives: a new request
        // replaces it (the layer has no image yet, so no debounce).
        let r2 = m.plan(1, &view(500.0, 0.0, 50.0), 1.0, 5.0).unwrap();
        assert!(r2.seq > r1.seq);
        assert!(!m.complete(1, r1.generation, r1.seq, true));
        assert!(m.in_flight(1));
        assert_eq!(m.shown_extent(1), None);
        assert!(m.complete(1, r2.generation, r2.seq, true));
        assert!(!m.in_flight(1));
    }

    #[test]
    fn param_change_makes_responses_stale_and_refetches() {
        let mut m = ImageModel::default();
        m.sync(&[wms_desc(1, 1.0)]);
        let r = m.plan(1, &view(0.0, 0.0, 50.0), 1.0, 0.0).unwrap();
        let mut d = wms_desc(1, 1.0);
        if let ImageKind::Wms { cfg, .. } = &mut d.kind {
            cfg.params.push(("TIME".into(), "2020".into()));
        }
        assert_eq!(m.sync(&[d.clone()]).cleared, vec![1]);
        assert!(!m.complete(1, r.generation, r.seq, true));
        let r2 = m.plan(1, &view(0.0, 0.0, 50.0), 1.0, 1.0).unwrap();
        assert!(r2.url.contains("TIME=2020"));
        assert!(r2.generation > r.generation);
        // Unchanged sync keeps state.
        assert_eq!(m.sync(&[d]), ImageSync::default());
        assert!(m.in_flight(1));
    }

    #[test]
    fn failure_is_not_retried_until_the_view_changes() {
        let mut m = ImageModel::default();
        m.sync(&[wms_desc(1, 1.0)]);
        let v = view(0.0, 0.0, 50.0);
        let r = m.plan(1, &v, 1.0, 0.0).unwrap();
        assert!(m.complete(1, r.generation, r.seq, false));
        assert!(m.plan(1, &v, 1.0, 1000.0).is_none());
        assert!(m.plan(1, &view(1.0, 0.0, 50.0), 1.0, 1001.0).is_some());
        m.retry_failed(1);
    }

    #[test]
    fn removed_layer_and_unknown_server_type() {
        let mut m = ImageModel::default();
        m.sync(&[wms_desc(1, 1.0), wms_desc(2, 1.0)]);
        let r = m.plan(1, &view(0.0, 0.0, 50.0), 1.0, 0.0).unwrap();
        assert_eq!(m.sync(&[wms_desc(2, 1.0)]).removed, vec![1]);
        assert!(!m.complete(1, r.generation, r.seq, true));
        assert!(m.plan(1, &view(0.0, 0.0, 50.0), 1.0, 0.0).is_none());
        // hidpi with an unknown server type: no request.
        let mut d = wms_desc(3, 1.0);
        d.pixel_ratio = 2.0;
        if let ImageKind::Wms { cfg, .. } = &mut d.kind {
            cfg.server_type = Some("nope".into());
        }
        m.sync(&[d]);
        assert!(m.plan(3, &view(0.0, 0.0, 50.0), 1.0, 0.0).is_none());
    }

    #[test]
    fn hidpi_geoserver_doubles_the_size() {
        let mut m = ImageModel::default();
        let mut d = wms_desc(1, 1.0);
        d.pixel_ratio = 2.0;
        if let ImageKind::Wms { cfg, .. } = &mut d.kind {
            cfg.server_type = Some("geoserver".into());
        }
        m.sync(&[d]);
        let r = m.plan(1, &view(0.0, 0.0, 50.0), 1.0, 0.0).unwrap();
        assert!(r.url.contains("WIDTH=200&HEIGHT=200"), "{}", r.url);
        assert!(r.url.contains("dpi%3A180"));
    }

    #[test]
    fn static_image_requested_once() {
        let mut m = ImageModel::default();
        let ext = [0.0, 0.0, 10.0, 5.0];
        m.sync(&[ImageDesc {
            id: 7,
            kind: ImageKind::Static {
                url: "https://x/a.png".into(),
                extent: ext,
            },
            view_code: "EPSG:3857".into(),
            pixel_ratio: 1.0,
        }]);
        let r = m.plan(7, &view(0.0, 0.0, 1e6), 100.0, 0.0).unwrap();
        assert_eq!((r.url.as_str(), r.extent), ("https://x/a.png", ext));
        assert!(m.plan(7, &view(0.0, 0.0, 1e6), 100.0, 1.0).is_none());
        assert!(m.complete(7, r.generation, r.seq, true));
        assert_eq!(m.shown_extent(7), Some(ext));
        assert!(m.plan(7, &view(5.0, 0.0, 1.0), 1.0, 500.0).is_none());
    }

    #[test]
    fn source_cell_edits_bump_revision() {
        let kind = wms_desc(1, 1.5).kind;
        let c = ImageSourceCell::new(kind, String::new());
        assert_eq!(c.url(), "https://x/wms");
        c.set_url("https://x/wms");
        assert_eq!(c.rev(), 0);
        c.set_url("https://y/wms");
        c.update_params(&[("TIME".into(), Some("1".into()))]);
        assert_eq!(c.rev(), 2);
        assert_eq!(wms::params_get(&c.params(), "TIME"), Some("1"));
        c.set_params(vec![]);
        assert!(c.params().is_empty());
        c.set_url("");
        assert_eq!(c.url(), "");
    }
}
