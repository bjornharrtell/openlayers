//! Draw, Modify and Snap interactions as pure state machines
//! (ports of `ol/interaction/{Draw,Modify,Snap}.js`).
//!
//! Design: the interactions consume `ol_core` [`InputEvent`]s and act
//! directly on a `&mut VectorSource` carried by [`EditCtx`] (geometry edits
//! go through `update_feature`, so the spatial index stays consistent).
//! Lifecycle events (`drawstart`, `modifyend`, ...) are queued inside the
//! interaction and read with `take_events()`. Sketch state for rendering is
//! exposed through accessors (`Draw::sketch_geometry`, `sketch_point`,
//! `Modify::vertex_point`). Nothing here depends on the web.
//!
//! Snapping is an optional hook ([`SnapHook`]) so `Draw`/`Modify` do not
//! need to know about [`Snap`]: `ctx.snap = Some(&snap.hook(res))` style, see
//! [`Snap::hook`].

pub mod draw;
pub mod geomedit;
pub mod modify;
pub mod snap;

pub use draw::{default_geometry, Draw, DrawEvent, DrawEventKind, DrawType, GeometryFn};
pub use modify::{Modify, ModifyEvent, ModifyEventKind};
pub use snap::{Snap, SnapKind, SnapResult};

use ol_core::view::View;
use ol_core::{Coordinate, Size};
use ol_source::{Uid, VectorSource};

/// Snap hook: `(source, coordinate, resolution, excluded uids)`.
pub type SnapHook<'a> = &'a dyn Fn(&VectorSource, Coordinate, f64, &[Uid]) -> Option<SnapResult>;

/// What the editing interactions can see and change.
pub struct EditCtx<'a> {
    pub source: &'a mut VectorSource,
    pub view: &'a View,
    /// Viewport size in css pixels.
    pub size: Size,
    pub snap: Option<SnapHook<'a>>,
}

impl EditCtx<'_> {
    pub fn pixel_to_coord(&self, p: Coordinate) -> Coordinate {
        self.view
            .pixel_to_coordinate(p[0], p[1], self.size[0], self.size[1])
    }
    pub fn coord_to_pixel(&self, c: Coordinate) -> Coordinate {
        self.view.coordinate_to_pixel(c, self.size[0], self.size[1])
    }
    pub fn resolution(&self) -> f64 {
        self.view.resolution()
    }
    /// The snapped coordinate (or `c` when there is no hook or no hit).
    pub fn snapped(&self, c: Coordinate, exclude: &[Uid]) -> Coordinate {
        self.snap
            .and_then(|h| h(self.source, c, self.resolution(), exclude))
            .map_or(c, |r| r.coord)
    }
}

pub(crate) fn dist(a: Coordinate, b: Coordinate) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

#[cfg(test)]
pub(crate) mod testutil {
    use super::*;
    use ol_core::interaction::{DblClickEvent, InputEvent, Modifiers, PointerEvent};

    pub const SIZE: Size = [100.0, 100.0];

    pub fn view() -> View {
        View::new([0.0, 0.0], 1.0)
    }
    /// Pixel of a map coordinate at resolution 1.
    pub fn px(c: Coordinate) -> Coordinate {
        view().coordinate_to_pixel(c, SIZE[0], SIZE[1])
    }
    pub fn down(c: Coordinate, m: Modifiers) -> InputEvent {
        InputEvent::PointerDown(PointerEvent::mouse(1, px(c), 0.0).with_mods(m))
    }
    pub fn up(c: Coordinate, m: Modifiers) -> InputEvent {
        InputEvent::PointerUp(PointerEvent::mouse(1, px(c), 0.0).with_mods(m))
    }
    pub fn mv(c: Coordinate) -> InputEvent {
        InputEvent::PointerMove(PointerEvent::mouse(1, px(c), 0.0))
    }
    pub fn dbl(c: Coordinate) -> InputEvent {
        InputEvent::DblClick(DblClickEvent {
            pos: px(c),
            time: 0.0,
            mods: Modifiers::NONE,
        })
    }
}
