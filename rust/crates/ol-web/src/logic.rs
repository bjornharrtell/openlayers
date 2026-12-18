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

/// A view shared between a JS `View` object and the map rendering it.
/// Every mutation through `update` bumps a revision the frame loop polls,
/// which is how the renderer learns it must redraw.
pub struct ViewCell {
    view: std::cell::RefCell<ol_core::view::View>,
    rev: std::cell::Cell<u64>,
}

impl ViewCell {
    pub fn new(view: ol_core::view::View) -> Self {
        Self {
            view: std::cell::RefCell::new(view),
            rev: std::cell::Cell::new(0),
        }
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

/// Layer state shared between a JS layer object and the map rendering it.
/// Setters bump a revision the frame loop polls.
pub struct LayerCell {
    props: std::cell::Cell<LayerProps>,
    rev: std::cell::Cell<u64>,
}

impl LayerCell {
    pub fn new(props: LayerProps) -> Self {
        Self {
            props: std::cell::Cell::new(LayerProps {
                visible: props.visible,
                opacity: clamp_opacity(props.opacity),
            }),
            rev: std::cell::Cell::new(0),
        }
    }
    pub fn props(&self) -> LayerProps {
        self.props.get()
    }
    pub fn set_visible(&self, v: bool) {
        let mut p = self.props.get();
        p.visible = v;
        self.props.set(p);
        self.rev.set(self.rev.get() + 1);
    }
    pub fn set_opacity(&self, o: f64) {
        let mut p = self.props.get();
        p.opacity = clamp_opacity(o);
        self.props.set(p);
        self.rev.set(self.rev.get() + 1);
    }
    pub fn rev(&self) -> u64 {
        self.rev.get()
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
        let c = LayerCell::new(LayerProps::default());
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
    }

    #[test]
    fn click_threshold() {
        assert!(is_click((10.0, 10.0), (12.0, 11.0)));
        assert!(!is_click((10.0, 10.0), (30.0, 10.0)));
    }
}
