//! Pure (native-testable) logic shared by the web glue and the JS facade.

/// Map event names supported by `map.on` / `map.un`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapEventType {
    MoveStart,
    MoveEnd,
    Click,
    PointerMove,
    PostRender,
}

impl MapEventType {
    pub fn from_name(n: &str) -> Option<Self> {
        Some(match n {
            "movestart" => Self::MoveStart,
            "moveend" => Self::MoveEnd,
            "click" => Self::Click,
            "pointermove" => Self::PointerMove,
            "postrender" => Self::PostRender,
            _ => return None,
        })
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::MoveStart => "movestart",
            Self::MoveEnd => "moveend",
            Self::Click => "click",
            Self::PointerMove => "pointermove",
            Self::PostRender => "postrender",
        }
    }
}

/// A fit request (`View.fit`): extent in view coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct FitRequest {
    pub extent: ol_core::extent::Extent,
    /// top, right, bottom, left (css pixels)
    pub padding: [f64; 4],
    pub max_zoom: Option<f64>,
    /// Milliseconds; 0 applies immediately.
    pub duration: f64,
}

/// A view shared between a JS `View` object and the map rendering it.
/// Every mutation through `update` bumps a revision the frame loop polls,
/// which is how the renderer learns it must redraw.
pub struct ViewCell {
    view: std::cell::RefCell<ol_core::view::View>,
    rev: std::cell::Cell<u64>,
    /// Css size of the map showing this view; None until a map measured it.
    size: std::cell::Cell<Option<[f64; 2]>>,
    pending_fit: std::cell::RefCell<Option<FitRequest>>,
}

impl ViewCell {
    pub fn new(view: ol_core::view::View) -> Self {
        Self {
            view: std::cell::RefCell::new(view),
            rev: std::cell::Cell::new(0),
            size: std::cell::Cell::new(None),
            pending_fit: std::cell::RefCell::new(None),
        }
    }
    pub fn size(&self) -> Option<[f64; 2]> {
        self.size.get()
    }
    /// Record the map size; applies a fit that was waiting for it.
    pub fn set_size(&self, size: [f64; 2]) {
        self.size.set(Some(size));
        self.update(|v| v.viewport_size = size);
        let pending = self.pending_fit.borrow_mut().take();
        if let Some(req) = pending {
            self.fit(req);
        }
    }
    /// Fit the view to `req`. When the map size is not known yet the request
    /// is kept (the latest wins) and applied by `set_size`. Returns whether
    /// it was applied now.
    pub fn fit(&self, req: FitRequest) -> bool {
        let Some(size) = self.size.get() else {
            *self.pending_fit.borrow_mut() = Some(req);
            return false;
        };
        let mut target = self.read(|v| v.clone());
        target.cancel_animations();
        target.fit_extent(
            &req.extent,
            size,
            &ol_core::view::FitOptions {
                padding: req.padding,
                max_zoom: req.max_zoom,
                min_resolution: None,
            },
        );
        let (c, r) = (target.center(), target.resolution());
        self.update(|v| {
            v.cancel_animations();
            if req.duration > 0.0 {
                v.animate(ol_core::view::AnimateOptions {
                    center: Some(c),
                    resolution: Some(r),
                    duration: req.duration,
                    ..Default::default()
                });
            } else {
                v.set_constrained(Some(c), Some(r), None);
            }
        });
        true
    }
    /// Read access. Do not call JS while the closure runs.
    pub fn read<R>(&self, f: impl FnOnce(&ol_core::view::View) -> R) -> R {
        f(&self.view.borrow())
    }
    /// Mutate the view and signal a change.
    pub fn update<R>(&self, f: impl FnOnce(&mut ol_core::view::View) -> R) -> R {
        let r = f(&mut self.view.borrow_mut());
        self.rev.set(self.rev.get() + 1);
        r
    }
    pub fn rev(&self) -> u64 {
        self.rev.get()
    }
}

/// Clamp to 0..=1; NaN becomes 1 (the JS default).
pub fn clamp_opacity(o: f64) -> f64 {
    if o.is_nan() {
        1.0
    } else {
        o.clamp(0.0, 1.0)
    }
}

/// Multiply the alpha of a straight RGBA color by `opacity`.
pub fn scale_alpha(mut c: [f32; 4], opacity: f64) -> [f32; 4] {
    c[3] *= clamp_opacity(opacity) as f32;
    c
}

/// Facade-side state of a layer, shared between the JS layer object and the
/// map that renders it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayerProps {
    pub visible: bool,
    pub opacity: f64,
}

impl Default for LayerProps {
    fn default() -> Self {
        Self {
            visible: true,
            opacity: 1.0,
        }
    }
}

/// Layer kind with its source settings.
#[derive(Clone, Debug, PartialEq)]
pub enum LayerKind {
    Xyz,
    GeoJson,
}

/// Layer state shared between a JS layer object and the map rendering it.
/// Setters bump a revision the frame loop polls.
pub struct LayerCell {
    kind: LayerKind,
    props: std::cell::Cell<LayerProps>,
    url: std::cell::RefCell<String>,
    max_zoom: std::cell::Cell<u32>,
    z_index: std::cell::Cell<i32>,
    attributions: std::cell::RefCell<String>,
    rev: std::cell::Cell<u64>,
}

impl LayerCell {
    pub fn new(kind: LayerKind, props: LayerProps, url: String, max_zoom: u32) -> Self {
        Self {
            kind,
            props: std::cell::Cell::new(LayerProps {
                visible: props.visible,
                opacity: clamp_opacity(props.opacity),
            }),
            url: std::cell::RefCell::new(url),
            max_zoom: std::cell::Cell::new(max_zoom),
            z_index: std::cell::Cell::new(0),
            attributions: std::cell::RefCell::new(String::new()),
            rev: std::cell::Cell::new(0),
        }
    }
    /// Attribution text (HTML) of the layer's source; empty for none.
    pub fn attributions(&self) -> String {
        self.attributions.borrow().clone()
    }
    pub fn set_attributions(&self, a: &str) {
        if *self.attributions.borrow() != a {
            *self.attributions.borrow_mut() = a.to_string();
            self.bump();
        }
    }
    fn bump(&self) {
        self.rev.set(self.rev.get() + 1);
    }
    pub fn kind(&self) -> &LayerKind {
        &self.kind
    }
    pub fn url(&self) -> String {
        self.url.borrow().clone()
    }
    /// Change the source url (XYZ template or GeoJSON url).
    pub fn set_url(&self, u: &str) {
        if *self.url.borrow() != u {
            *self.url.borrow_mut() = u.to_string();
            self.bump();
        }
    }
    pub fn max_zoom(&self) -> u32 {
        self.max_zoom.get()
    }
    pub fn z_index(&self) -> i32 {
        self.z_index.get()
    }
    pub fn set_z_index(&self, z: i32) {
        self.z_index.set(z);
        self.bump();
    }
    pub fn props(&self) -> LayerProps {
        self.props.get()
    }
    pub fn set_visible(&self, v: bool) {
        let mut p = self.props.get();
        p.visible = v;
        self.props.set(p);
        self.bump();
    }
    pub fn set_opacity(&self, o: f64) {
        let mut p = self.props.get();
        p.opacity = clamp_opacity(o);
        self.props.set(p);
        self.bump();
    }
    pub fn rev(&self) -> u64 {
        self.rev.get()
    }
}

/// The ordered layer list of a map (insertion order, like `map.getLayers()`).
/// Drawing order is by z-index, ties keeping insertion order.
#[derive(Default)]
pub struct LayerSet {
    layers: std::cell::RefCell<Vec<std::rc::Rc<LayerCell>>>,
    rev: std::cell::Cell<u64>,
}

impl LayerSet {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn len(&self) -> usize {
        self.layers.borrow().len()
    }
    pub fn is_empty(&self) -> bool {
        self.layers.borrow().is_empty()
    }
    pub fn get(&self, i: usize) -> Option<std::rc::Rc<LayerCell>> {
        self.layers.borrow().get(i).cloned()
    }
    pub fn position(&self, c: &std::rc::Rc<LayerCell>) -> Option<usize> {
        self.layers
            .borrow()
            .iter()
            .position(|l| std::rc::Rc::ptr_eq(l, c))
    }
    /// Insert at `index` (clamped to the length); false if already present.
    pub fn insert(&self, index: usize, c: std::rc::Rc<LayerCell>) -> bool {
        if self.position(&c).is_some() {
            return false;
        }
        let mut l = self.layers.borrow_mut();
        let i = index.min(l.len());
        l.insert(i, c);
        self.rev.set(self.rev.get() + 1);
        true
    }
    pub fn push(&self, c: std::rc::Rc<LayerCell>) -> bool {
        self.insert(usize::MAX, c)
    }
    pub fn remove_at(&self, i: usize) -> Option<std::rc::Rc<LayerCell>> {
        let mut l = self.layers.borrow_mut();
        if i >= l.len() {
            return None;
        }
        self.rev.set(self.rev.get() + 1);
        Some(l.remove(i))
    }
    pub fn remove(&self, c: &std::rc::Rc<LayerCell>) -> bool {
        match self.position(c) {
            Some(i) => self.remove_at(i).is_some(),
            None => false,
        }
    }
    /// Layers in drawing order (bottom first).
    pub fn ordered(&self) -> Vec<std::rc::Rc<LayerCell>> {
        let mut v = self.layers.borrow().clone();
        v.sort_by_key(|l| l.z_index());
        v
    }
    /// Changes whenever the list or any layer in it changes.
    pub fn signature(&self) -> u64 {
        self.layers.borrow().iter().fold(self.rev.get(), |a, l| {
            a.wrapping_mul(31).wrapping_add(l.rev() + 1)
        })
    }
    /// The layer whose tiles are drawn: the topmost visible XYZ layer.
    pub fn active_tile_layer(&self) -> Option<std::rc::Rc<LayerCell>> {
        self.ordered()
            .into_iter()
            .rev()
            .find(|l| *l.kind() == LayerKind::Xyz && l.props().visible)
    }
}

type ListenerEntry<F> = (u32, MapEventType, F, bool);

/// Event listeners with keys and one-shot support.
pub struct ListenerSet<F> {
    items: Vec<ListenerEntry<F>>,
    next: u32,
}

impl<F> Default for ListenerSet<F> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            next: 1,
        }
    }
}

impl<F: Clone + PartialEq> ListenerSet<F> {
    pub fn add(&mut self, t: MapEventType, f: F, once: bool) -> u32 {
        let k = self.next;
        self.next += 1;
        self.items.push((k, t, f, once));
        k
    }
    pub fn remove_key(&mut self, key: u32) -> bool {
        let n = self.items.len();
        self.items.retain(|e| e.0 != key);
        self.items.len() != n
    }
    /// Remove the first registration of `f` for `t`.
    pub fn remove_fn(&mut self, t: MapEventType, f: &F) -> bool {
        match self.items.iter().position(|e| e.1 == t && e.2 == *f) {
            Some(i) => {
                self.items.remove(i);
                true
            }
            None => false,
        }
    }
    /// Listeners to call for `t`; one-shot ones are removed.
    pub fn take_for(&mut self, t: MapEventType) -> Vec<F> {
        let fs = self
            .items
            .iter()
            .filter(|e| e.1 == t)
            .map(|e| e.2.clone())
            .collect();
        self.items.retain(|e| !(e.1 == t && e.3));
        fs
    }
    pub fn clear(&mut self) {
        self.items.clear();
    }
}

/// Result of feeding one frame to a `MoveTracker`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveChange {
    Nothing,
    Start,
    End,
}

/// Derives `movestart` / `moveend` from per-frame view snapshots
/// `[center x, center y, resolution, rotation]`. A move ends on the first
/// frame where the view is unchanged and nothing keeps it busy (drag or
/// running animation).
#[derive(Default, Debug)]
pub struct MoveTracker {
    last: Option<[f64; 4]>,
    moving: bool,
}

impl MoveTracker {
    pub fn update(&mut self, cur: [f64; 4], busy: bool) -> MoveChange {
        let changed = self.last.is_some_and(|l| l != cur);
        self.last = Some(cur);
        if changed && !self.moving {
            self.moving = true;
            MoveChange::Start
        } else if !changed && !busy && self.moving {
            self.moving = false;
            MoveChange::End
        } else {
            MoveChange::Nothing
        }
    }
}

/// A pointer press/release pair is a click when it moved at most 5 css px.
pub fn is_click(down: (f64, f64), up: (f64, f64)) -> bool {
    (up.0 - down.0).hypot(up.1 - down.1) <= 5.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_names_roundtrip() {
        for t in [
            MapEventType::MoveStart,
            MapEventType::MoveEnd,
            MapEventType::Click,
            MapEventType::PointerMove,
            MapEventType::PostRender,
        ] {
            assert_eq!(MapEventType::from_name(t.name()), Some(t));
        }
        assert_eq!(MapEventType::from_name("nope"), None);
    }

    #[test]
    fn opacity() {
        assert_eq!(clamp_opacity(2.0), 1.0);
        assert_eq!(clamp_opacity(-1.0), 0.0);
        assert_eq!(clamp_opacity(f64::NAN), 1.0);
        assert_eq!(scale_alpha([0.1, 0.2, 0.3, 0.8], 0.5)[3], 0.4);
    }

    #[test]
    fn move_tracker() {
        let mut t = MoveTracker::default();
        let a = [0.0, 0.0, 1.0, 0.0];
        let b = [1.0, 0.0, 1.0, 0.0];
        assert_eq!(t.update(a, false), MoveChange::Nothing);
        assert_eq!(t.update(b, false), MoveChange::Start);
        assert_eq!(t.update([2.0, 0.0, 1.0, 0.0], false), MoveChange::Nothing);
        assert_eq!(t.update([2.0, 0.0, 1.0, 0.0], true), MoveChange::Nothing);
        assert_eq!(t.update([2.0, 0.0, 1.0, 0.0], false), MoveChange::End);
        assert_eq!(t.update([2.0, 0.0, 1.0, 0.0], false), MoveChange::Nothing);
    }

    #[test]
    fn view_cell_revision() {
        let c = ViewCell::new(ol_core::view::View::default());
        assert_eq!(c.rev(), 0);
        c.update(|v| v.set_zoom(3.0));
        assert_eq!(c.rev(), 1);
        assert!((c.read(|v| v.zoom()) - 3.0).abs() < 1e-9);
        assert_eq!(c.rev(), 1);
    }

    #[test]
    fn layer_cell() {
        let c = LayerCell::new(
            LayerKind::GeoJson,
            LayerProps::default(),
            "a.json".into(),
            0,
        );
        c.set_opacity(3.0);
        c.set_visible(false);
        assert_eq!(
            c.props(),
            LayerProps {
                visible: false,
                opacity: 1.0
            }
        );
        assert_eq!(c.rev(), 2);
        c.set_url("a.json");
        assert_eq!(c.rev(), 2);
        c.set_url("b.json");
        c.set_z_index(4);
        assert_eq!(
            (c.url(), c.z_index(), c.rev()),
            ("b.json".to_string(), 4, 4)
        );
    }

    #[test]
    fn layer_attributions() {
        let c = LayerCell::new(LayerKind::Xyz, LayerProps::default(), String::new(), 19);
        assert_eq!(c.attributions(), "");
        c.set_attributions("&copy; OSM");
        c.set_attributions("&copy; OSM");
        assert_eq!((c.attributions().as_str(), c.rev()), ("&copy; OSM", 1));
    }

    fn cell(kind: LayerKind, z: i32) -> std::rc::Rc<LayerCell> {
        let c = LayerCell::new(kind, LayerProps::default(), String::new(), 19);
        c.set_z_index(z);
        std::rc::Rc::new(c)
    }

    #[test]
    fn layer_set_order_and_active_tile() {
        let s = LayerSet::new();
        let (a, b, v) = (
            cell(LayerKind::Xyz, 0),
            cell(LayerKind::Xyz, 0),
            cell(LayerKind::GeoJson, 0),
        );
        assert!(s.push(a.clone()) && s.push(v.clone()) && s.push(b.clone()));
        assert!(!s.push(a.clone()));
        assert_eq!(s.len(), 3);
        // ties keep insertion order; topmost visible tile layer is active
        assert!(std::rc::Rc::ptr_eq(&s.active_tile_layer().unwrap(), &b));
        b.set_visible(false);
        assert!(std::rc::Rc::ptr_eq(&s.active_tile_layer().unwrap(), &a));
        a.set_z_index(5);
        b.set_visible(true);
        let o = s.ordered();
        assert!(std::rc::Rc::ptr_eq(&o[2], &a));
        assert!(std::rc::Rc::ptr_eq(&s.get(0).unwrap(), &a));
        let sig = s.signature();
        assert!(s.remove(&a));
        assert!(!s.remove(&a));
        assert_ne!(sig, s.signature());
        assert_eq!(s.position(&b), Some(1));
        assert!(s.insert(0, a.clone()));
        assert_eq!(s.position(&a), Some(0));
        assert!(s.remove_at(9).is_none());
    }

    #[test]
    fn listener_set_keys_and_once() {
        let mut l: ListenerSet<i32> = ListenerSet::default();
        let k1 = l.add(MapEventType::Click, 1, false);
        let k2 = l.add(MapEventType::Click, 2, true);
        l.add(MapEventType::MoveEnd, 3, false);
        assert_eq!(l.take_for(MapEventType::Click), vec![1, 2]);
        assert_eq!(l.take_for(MapEventType::Click), vec![1]);
        assert!(!l.remove_key(k2));
        assert!(l.remove_key(k1));
        assert!(!l.remove_fn(MapEventType::Click, &3));
        assert!(l.remove_fn(MapEventType::MoveEnd, &3));
        assert!(l.take_for(MapEventType::MoveEnd).is_empty());
    }

    #[test]
    fn view_cell_fit_pending_and_animated() {
        let c = ViewCell::new(ol_core::view::View::default());
        let req = FitRequest {
            extent: [0.0, 0.0, 1000.0, 500.0],
            padding: [0.0; 4],
            max_zoom: None,
            duration: 0.0,
        };
        assert!(!c.fit(req.clone()));
        let r0 = c.read(|v| v.resolution());
        c.set_size([100.0, 100.0]);
        assert!((c.read(|v| v.resolution()) - 10.0).abs() < 1e-9);
        assert_ne!(r0, 10.0);
        assert_eq!(c.read(|v| v.center()), [500.0, 250.0]);
        let e = c.read(|v| v.calculate_extent(100.0, 100.0));
        assert!(e[0] <= 0.0 && e[2] >= 1000.0);
        // animated fit leaves the view untouched until advanced
        let mut a = req;
        a.extent = [0.0, 0.0, 100.0, 100.0];
        a.duration = 100.0;
        assert!(c.fit(a));
        assert!(c.read(|v| v.is_animating()));
        assert!((c.read(|v| v.resolution()) - 10.0).abs() < 1e-9);
        c.update(|v| {
            v.advance_animations(0.0);
            v.advance_animations(500.0);
        });
        assert!((c.read(|v| v.resolution()) - 1.0).abs() < 1e-9);
        assert_eq!(c.read(|v| v.center()), [50.0, 50.0]);
    }

    #[test]
    fn click_threshold() {
        assert!(is_click((10.0, 10.0), (12.0, 11.0)));
        assert!(!is_click((10.0, 10.0), (30.0, 10.0)));
    }
}
