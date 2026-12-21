//! View model: center, resolution, rotation, constraints, animation and fit.
use crate::constraints::{CenterConstraint, ResolutionConstraint, RotationConstraint};
use crate::easing;
use crate::extent::Extent;
use crate::math::modulo;
use crate::{Coordinate, Size};
use std::collections::VecDeque;
use std::f64::consts::PI;

const MAX_RES: f64 = 156543.03392804097;
/// Default tile size used to derive the maximum resolution (`DEFAULT_TILE_SIZE`).
pub const DEFAULT_TILE_SIZE: f64 = 256.0;
/// Meters per degree on the WGS84 sphere used by OpenLayers.
const METERS_PER_DEGREE: f64 = 111319.49079327357;

/// What the view needs to know about its projection (kept free of ol-proj:
/// the facade fills it from an `ol_proj::Projection`).
#[derive(Clone, Debug, PartialEq)]
pub struct ViewProjection {
    pub code: String,
    pub extent: Option<Extent>,
    pub meters_per_unit: f64,
    pub global: bool,
    /// Whether the world repeats horizontally (`wrapX`).
    pub wrap_x: bool,
}

impl ViewProjection {
    /// EPSG:3857.
    pub fn web_mercator() -> Self {
        Self {
            code: "EPSG:3857".into(),
            extent: Some(crate::tilegrid::WORLD_EXTENT),
            meters_per_unit: 1.0,
            global: true,
            wrap_x: true,
        }
    }

    /// Resolution of zoom 0: the longest side of the extent over the tile
    /// size, or the whole globe in degrees when there is no extent (cf.
    /// `View.js` `resolveConstraints_`).
    pub fn max_resolution(&self) -> f64 {
        let size = match self.extent {
            Some(e) => (e[2] - e[0]).max(e[3] - e[1]),
            None => 360.0 * METERS_PER_DEGREE / self.meters_per_unit,
        };
        size / DEFAULT_TILE_SIZE
    }
}

/// One animation step: target values for any subset of the view state.
#[derive(Clone, Debug)]
pub struct AnimateOptions {
    pub center: Option<Coordinate>,
    pub resolution: Option<f64>,
    pub zoom: Option<f64>,
    pub rotation: Option<f64>,
    /// Fixed point (map coordinate) for resolution/rotation changes.
    pub anchor: Option<Coordinate>,
    /// Duration in milliseconds.
    pub duration: f64,
    pub easing: fn(f64) -> f64,
    /// When set, used instead of `easing` (for example a JS function).
    pub custom_easing: Option<CustomEasing>,
}

/// A shared easing closure `t in [0, 1] -> progress`.
#[derive(Clone)]
pub struct CustomEasing(pub std::rc::Rc<dyn Fn(f64) -> f64>);

impl std::fmt::Debug for CustomEasing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CustomEasing")
    }
}

impl AnimateOptions {
    /// Apply the easing (custom one first).
    pub fn ease(&self, t: f64) -> f64 {
        match &self.custom_easing {
            Some(c) => (c.0)(t),
            None => (self.easing)(t),
        }
    }
}

impl Default for AnimateOptions {
    fn default() -> Self {
        Self {
            center: None,
            resolution: None,
            zoom: None,
            rotation: None,
            anchor: None,
            duration: 1000.0,
            easing: easing::in_and_out,
            custom_easing: None,
        }
    }
}

#[derive(Clone, Debug)]
struct Animation {
    opts: AnimateOptions,
    start: Option<f64>,
    source_center: Coordinate,
    source_resolution: f64,
    source_rotation: f64,
    target_resolution: Option<f64>,
    target_rotation: Option<f64>,
}

/// Options for `View::fit_extent`.
#[derive(Clone, Debug)]
pub struct FitOptions {
    /// Padding in pixels: top, right, bottom, left.
    pub padding: [f64; 4],
    /// Snap to the nearest allowed resolution instead of showing the full extent.
    pub max_zoom: Option<f64>,
    pub min_resolution: Option<f64>,
}

impl Default for FitOptions {
    fn default() -> Self {
        Self {
            padding: [0.0; 4],
            max_zoom: None,
            min_resolution: None,
        }
    }
}

/// `constrainRotation` option.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ConstrainRotation {
    /// `true` (default): snap to 0 within 5 degrees.
    SnapZero,
    /// `false`: free rotation.
    Off,
    /// A number `n`: snap to multiples of `2 * PI / n`.
    Steps(f64),
}

/// Constraint-related `View` options (see `View::apply_constraint_options`).
#[derive(Clone, Debug, Default)]
pub struct ConstraintOptions {
    pub extent: Option<Extent>,
    pub constrain_only_center: bool,
    /// `smoothExtentConstraint`, default true.
    pub smooth_extent_constraint: Option<bool>,
    pub show_full_extent: bool,
    pub multi_world: bool,
    /// Explicit resolutions, sorted descending.
    pub resolutions: Option<Vec<f64>>,
    pub zoom_factor: Option<f64>,
    pub max_resolution: Option<f64>,
    pub min_resolution: Option<f64>,
    pub min_zoom: Option<f64>,
    pub max_zoom: Option<f64>,
    pub constrain_resolution: bool,
    /// `enableRotation`, default true.
    pub enable_rotation: Option<bool>,
    pub constrain_rotation: Option<ConstrainRotation>,
}

#[derive(Clone)]
pub struct View {
    center: Coordinate,
    resolution: f64,
    rotation: f64,
    pub min_resolution: f64,
    pub max_resolution: f64,
    /// Optional extent the center is clamped to.
    pub extent: Option<Extent>,
    /// Viewport size in pixels, used by constraints and `fit_extent`.
    pub viewport_size: Size,
    pub center_constraint: Option<CenterConstraint>,
    pub resolution_constraint: Option<ResolutionConstraint>,
    pub rotation_constraint: Option<RotationConstraint>,
    min_zoom: f64,
    max_zoom: f64,
    constrain_resolution: bool,
    animations: VecDeque<Animation>,
    projection: ViewProjection,
    zoom_factor: f64,
    resolutions: Option<Vec<f64>>,
    multi_world: bool,
    show_full_extent: bool,
    constrain_only_center: bool,
    smooth_extent: bool,
    constraint_extent: Option<Extent>,
    /// Set by `set_projection`: the projection-derived world constraints
    /// (unless `multi_world`) apply.
    world_constrained: bool,
    enable_rotation: bool,
    constrain_rotation: ConstrainRotation,
    padding: [f64; 4],
}

impl std::fmt::Debug for View {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("View")
            .field("center", &self.center)
            .field("resolution", &self.resolution)
            .field("rotation", &self.rotation)
            .finish()
    }
}

impl Default for View {
    fn default() -> Self {
        Self {
            center: [0.0, 0.0],
            resolution: MAX_RES,
            rotation: 0.0,
            min_resolution: 0.0,
            max_resolution: MAX_RES,
            extent: None,
            viewport_size: [100.0, 100.0],
            center_constraint: None,
            resolution_constraint: None,
            rotation_constraint: None,
            min_zoom: 0.0,
            max_zoom: 28.0,
            constrain_resolution: false,
            animations: VecDeque::new(),
            projection: ViewProjection::web_mercator(),
            zoom_factor: 2.0,
            resolutions: None,
            multi_world: false,
            show_full_extent: false,
            constrain_only_center: false,
            smooth_extent: true,
            constraint_extent: None,
            world_constrained: false,
            enable_rotation: true,
            constrain_rotation: ConstrainRotation::SnapZero,
            padding: [0.0; 4],
        }
    }
}

impl View {
    /// A view in `projection`: the max resolution comes from the projection
    /// extent and, for a global projection, the center is limited vertically
    /// to the extent (no limit horizontally), like `createCenterConstraint`.
    /// Call before setting zoom limits, resolution and center.
    pub fn with_projection(projection: ViewProjection) -> Self {
        let mut v = Self::default();
        v.set_projection(projection);
        v
    }

    /// Replace the projection. Resets the zoom-0 resolution and the
    /// projection part of the center constraint; keeps the numeric center
    /// and resolution (the caller transforms them if needed).
    pub fn set_projection(&mut self, projection: ViewProjection) {
        self.max_resolution = match &self.resolutions {
            Some(l) => l[0],
            None => projection.max_resolution(),
        };
        self.min_resolution = 0.0;
        self.projection = projection;
        self.world_constrained = true;
        self.update_center_constraint();
        self.update_resolution_constraint();
    }

    /// Whether the projection extent constrains the view (global
    /// projection, `multiWorld` false).
    fn world_applies(&self) -> bool {
        self.world_constrained
            && !self.multi_world
            && self.projection.global
            && self.projection.extent.is_some()
    }

    /// Rebuild the center constraint (`createCenterConstraint`).
    fn update_center_constraint(&mut self) {
        self.center_constraint = if let Some(e) = self.constraint_extent {
            Some(crate::constraints::create_extent_center(
                e,
                self.constrain_only_center,
                self.smooth_extent,
            ))
        } else if self.world_applies() && self.extent.is_none() {
            let e = self.projection.extent.unwrap_or([0.0; 4]);
            Some(crate::constraints::create_extent_center(
                [f64::NEG_INFINITY, e[1], f64::INFINITY, e[3]],
                false,
                false,
            ))
        } else {
            None
        };
    }

    /// Extent that caps the resolution so it fits the viewport.
    fn cap_extent(&self) -> Option<Extent> {
        match self.constraint_extent {
            Some(e) => (!self.constrain_only_center).then_some(e),
            None if self.world_applies() => self.projection.extent,
            None => None,
        }
    }

    /// Apply `extent`, `resolutions`, `zoomFactor`, zoom/resolution limits,
    /// `multiWorld`, `showFullExtent`, `constrainOnlyCenter`,
    /// `smoothExtentConstraint`, `enableRotation` and `constrainRotation`
    /// like the `View.js` `create*Constraint` functions. Call after
    /// `set_projection` and before setting center/resolution.
    pub fn apply_constraint_options(&mut self, o: &ConstraintOptions) {
        self.constraint_extent = o.extent;
        self.constrain_only_center = o.constrain_only_center;
        self.smooth_extent = o.smooth_extent_constraint.unwrap_or(true);
        self.show_full_extent = o.show_full_extent;
        self.multi_world = o.multi_world;
        self.zoom_factor = o.zoom_factor.filter(|f| *f > 1.0).unwrap_or(2.0);
        self.constrain_resolution = o.constrain_resolution;
        let f = self.zoom_factor;
        let list = o.resolutions.clone().filter(|l| !l.is_empty());
        self.resolutions = list;
        let default_base = self.projection.max_resolution();
        self.min_zoom = 0.0;
        match (&self.resolutions, o.max_resolution) {
            (Some(l), _) => {
                self.max_resolution = l[0];
                self.min_zoom = o.min_zoom.unwrap_or(0.0);
                self.max_zoom = o.max_zoom.unwrap_or(l.len() as f64 - 1.0);
            }
            (None, mr) => {
                self.max_resolution = mr.unwrap_or(default_base);
                if mr.is_none() {
                    self.min_zoom = o.min_zoom.unwrap_or(0.0);
                }
                self.max_zoom = match (o.max_zoom, o.min_resolution) {
                    (Some(z), _) => z,
                    (None, Some(m)) if m > 0.0 => {
                        ((self.max_resolution / m).ln() / f.ln() + 1e-9).floor()
                    }
                    _ => ((self.max_resolution / (default_base / 2f64.powi(28))).ln() / f.ln()
                        + 1e-9)
                        .floor(),
                };
            }
        }
        self.enable_rotation = o.enable_rotation.unwrap_or(true);
        self.constrain_rotation = o.constrain_rotation.unwrap_or(ConstrainRotation::SnapZero);
        self.update_rotation_constraint();
        self.update_center_constraint();
        self.update_resolution_constraint();
    }

    fn update_rotation_constraint(&mut self) {
        self.rotation_constraint = Some(if !self.enable_rotation {
            crate::constraints::disable_rotation()
        } else {
            match self.constrain_rotation {
                ConstrainRotation::SnapZero => crate::constraints::create_snap_to_zero(None),
                ConstrainRotation::Off => crate::constraints::no_rotation_constraint(),
                ConstrainRotation::Steps(n) => crate::constraints::create_snap_to_n(n),
            }
        });
        self.set_rotation(self.rotation);
    }

    pub fn set_enable_rotation(&mut self, on: bool) {
        self.enable_rotation = on;
        self.update_rotation_constraint();
    }

    pub fn set_constrain_rotation(&mut self, c: ConstrainRotation) {
        self.constrain_rotation = c;
        self.update_rotation_constraint();
    }

    pub fn enable_rotation(&self) -> bool {
        self.enable_rotation
    }

    pub fn zoom_factor(&self) -> f64 {
        self.zoom_factor
    }

    /// The explicit `resolutions` list, if any.
    pub fn resolutions(&self) -> Option<&[f64]> {
        self.resolutions.as_deref()
    }

    pub fn multi_world(&self) -> bool {
        self.multi_world
    }

    /// Largest resolution allowed by the zoom limits (`getMaxResolution`).
    pub fn max_resolution_limit(&self) -> f64 {
        match &self.resolutions {
            Some(l) => l[(self.min_zoom.max(0.0) as usize).min(l.len() - 1)],
            None => self.max_resolution / self.zoom_factor.powf(self.min_zoom),
        }
    }

    /// Smallest resolution allowed by the zoom limits (`getMinResolution`).
    pub fn min_resolution_limit(&self) -> f64 {
        match &self.resolutions {
            Some(l) => l[(self.max_zoom.max(0.0) as usize).min(l.len() - 1)],
            None => self.max_resolution / self.zoom_factor.powf(self.max_zoom),
        }
    }

    /// Change the viewport size and re-apply the constraints that depend on
    /// it (like `View.setViewportSize`).
    pub fn set_viewport_size(&mut self, size: Size) {
        if self.viewport_size == size {
            return;
        }
        self.viewport_size = size;
        self.set_resolution(self.resolution);
        self.set_center(self.center);
    }

    /// Zoom level for a resolution (`getZoomForResolution`); interpolates
    /// between the entries of an explicit `resolutions` list.
    pub fn zoom_for_resolution(&self, r: f64) -> f64 {
        match &self.resolutions {
            Some(l) => {
                let n = crate::array::linear_find_nearest(l, r, 1);
                let zf = if n == l.len() - 1 {
                    2.0
                } else {
                    l[n] / l[n + 1]
                };
                n as f64 + (l[n] / r).ln() / zf.ln()
            }
            None => (self.max_resolution / r).ln() / self.zoom_factor.ln(),
        }
    }

    pub fn projection(&self) -> &ViewProjection {
        &self.projection
    }

    /// Meters on the ground per view unit at latitude 0 (for tolerances and
    /// scale computations in non-meter views).
    pub fn meters_per_unit(&self) -> f64 {
        self.projection.meters_per_unit
    }

    /// Extent of the view projection, if it has one.
    pub fn projection_extent(&self) -> Option<Extent> {
        self.projection.extent
    }
}

impl View {
    pub fn new(center: Coordinate, resolution: f64) -> Self {
        let mut v = Self::default();
        v.set_resolution(resolution);
        v.set_center(center);
        v
    }

    pub fn center(&self) -> Coordinate {
        self.center
    }
    pub fn resolution(&self) -> f64 {
        self.resolution
    }
    pub fn rotation(&self) -> f64 {
        self.rotation
    }

    pub fn set_center(&mut self, c: Coordinate) {
        self.center = self.constrained_center(c);
    }

    /// The center `set_center` would store for `c`, without changing the view.
    pub fn constrained_center(&self, c: Coordinate) -> Coordinate {
        self.constrain_center_value(c, false)
    }

    fn constrain_center_value(&self, c: Coordinate, moving: bool) -> Coordinate {
        let c = match self.extent {
            Some(e) => [c[0].clamp(e[0], e[2]), c[1].clamp(e[1], e[3])],
            None => c,
        };
        match &self.center_constraint {
            Some(f) => f(
                Some(c),
                Some(self.resolution),
                self.viewport_size,
                moving,
                None,
            )
            .unwrap_or(c),
            None => c,
        }
    }

    /// Set the center while moving (animation step or drag): with
    /// `smoothExtentConstraint` the view may go past the extent.
    pub fn set_center_moving(&mut self, c: Coordinate) {
        self.center = self.constrain_center_value(c, true);
    }

    pub fn set_resolution(&mut self, r: f64) {
        self.set_resolution_dir(r, 0);
    }

    /// Like `set_resolution`; `direction` biases snapping when the view
    /// constrains resolution (positive: larger resolution, negative: smaller).
    pub fn set_resolution_dir(&mut self, r: f64, direction: i32) {
        self.apply_resolution(r, direction, false);
    }

    fn apply_resolution(&mut self, r: f64, direction: i32, moving: bool) {
        self.resolution = self.constrain_resolution_value(r, direction, moving);
    }

    fn constrain_resolution_value(&self, r: f64, direction: i32, moving: bool) -> f64 {
        let r = r.clamp(self.min_resolution, self.max_resolution);
        match &self.resolution_constraint {
            Some(f) => f(Some(r), direction, self.viewport_size, moving).unwrap_or(r),
            None => r,
        }
    }

    /// The resolution `set_resolution_dir` would store, without changing the view.
    pub fn constrained_resolution(&self, r: f64, direction: i32) -> f64 {
        self.constrain_resolution_value(r, direction, false)
    }

    /// Zoom level after applying the resolution constraint to `z`.
    pub fn constrained_zoom(&self, z: f64) -> f64 {
        let z = z.clamp(self.min_zoom, self.max_zoom);
        let r = self.constrained_resolution(self.resolution_for_zoom(z), 0);
        self.zoom_for_resolution(r)
    }

    /// Set the resolution while interacting: clamps to limits but does not
    /// snap (like OpenLayers' `isMoving` constraint mode).
    pub fn set_resolution_moving(&mut self, r: f64) {
        self.apply_resolution(r, 0, true);
    }

    /// The rotation `set_rotation` would store, without changing the view.
    pub fn constrained_rotation(&self, r: f64) -> f64 {
        match &self.rotation_constraint {
            Some(f) => f(Some(r), false).unwrap_or(r),
            None => r,
        }
    }

    /// Set the rotation while interacting: the constraint runs in its
    /// `is_moving` mode (no snapping).
    pub fn set_rotation_moving(&mut self, r: f64) {
        self.rotation = match &self.rotation_constraint {
            Some(f) => f(Some(r), true).unwrap_or(r),
            None => r,
        };
    }

    /// Whether rotation is disabled by the rotation constraint.
    pub fn rotation_disabled(&self) -> bool {
        self.rotation_constraint.is_some() && self.constrained_rotation(1.0) == 0.0
    }

    pub fn min_zoom(&self) -> f64 {
        self.min_zoom
    }
    pub fn max_zoom(&self) -> f64 {
        self.max_zoom
    }
    pub fn constrain_resolution(&self) -> bool {
        self.constrain_resolution
    }
    pub fn set_min_zoom(&mut self, z: f64) {
        self.min_zoom = z;
        self.update_resolution_constraint();
    }
    pub fn set_max_zoom(&mut self, z: f64) {
        self.max_zoom = z;
        self.update_resolution_constraint();
    }
    pub fn set_constrain_resolution(&mut self, on: bool) {
        self.constrain_resolution = on;
        self.update_resolution_constraint();
    }

    /// The `padding` (top, right, bottom, left; css pixels).
    pub fn padding(&self) -> [f64; 4] {
        self.padding
    }

    /// Set the `padding`; the center moves so that the map point shown in
    /// the middle of the padded area stays there (`View#padding` setter).
    pub fn set_padding(&mut self, new: [f64; 4]) {
        let old = self.padding;
        self.padding = new;
        let r = self.resolution;
        let dx = r / 2.0 * (new[3] - old[3] + old[1] - new[1]);
        let dy = r / 2.0 * (new[0] - old[0] + old[2] - new[2]);
        let c = self.center;
        self.set_center([c[0] + dx, c[1] - dy]);
    }

    /// `setMaxResolution`: no effect when explicit resolutions are set.
    /// The smallest allowed resolution stays the same (the max zoom level
    /// is re-derived); the current resolution is re-constrained.
    pub fn set_max_resolution(&mut self, r: f64) {
        if self.resolutions.is_some() || !(r > 0.0) {
            return;
        }
        let min = self.min_resolution_limit();
        self.max_resolution = r;
        self.max_zoom = ((r / min).ln() / self.zoom_factor.ln() + 1e-9)
            .floor()
            .max(0.0);
        self.update_resolution_constraint();
    }

    /// `setMinResolution`: no effect when explicit resolutions are set.
    /// The max zoom level becomes the one of `r`.
    pub fn set_min_resolution(&mut self, r: f64) {
        if self.resolutions.is_some() || !(r > 0.0) {
            return;
        }
        self.max_zoom = ((self.max_resolution / r).ln() / self.zoom_factor.ln() + 1e-9)
            .floor()
            .max(0.0);
        self.update_resolution_constraint();
    }

    /// `setExtent`: the new constraint extent (view coordinates, `None`
    /// removes it); center and resolution are re-constrained.
    pub fn set_constraint_extent(&mut self, e: Option<Extent>) {
        self.constraint_extent = e;
        self.update_center_constraint();
        self.update_resolution_constraint();
        self.set_center(self.center);
    }

    /// `setResolutions`: replaces (or with `None` removes) the explicit
    /// resolutions. A zoom limit whose resolution is in the new list moves
    /// to that index; otherwise it is clamped to the last level. If the
    /// limits would cross, the matched one is kept. A max zoom that was the
    /// default (last level of the old list) becomes the last level of the
    /// new list. The current state is constrained to the new range.
    pub fn set_resolutions(&mut self, new: Option<Vec<f64>>) {
        let new = new.filter(|l| !l.is_empty());
        let Some(list) = new else {
            let keep = self.resolution;
            self.resolutions = None;
            self.max_resolution = self.projection.max_resolution();
            self.min_zoom = 0.0;
            self.max_zoom = 28.0;
            self.update_resolution_constraint();
            self.set_resolution(keep);
            return;
        };
        let last = (list.len() - 1) as f64;
        let old = self.resolutions.clone();
        let default_max = old
            .as_ref()
            .is_some_and(|o| self.max_zoom == (o.len() - 1) as f64);
        let update = |zoom: f64| -> (f64, bool) {
            let r = old.as_ref().and_then(|o| o.get(zoom.max(0.0) as usize));
            match r.and_then(|r| list.iter().position(|x| x == r)) {
                Some(i) => (i as f64, true),
                None => (zoom.min(last), false),
            }
        };
        let (mut min, min_matched) = update(self.min_zoom);
        let (mut max, _) = if default_max {
            (last, false)
        } else {
            update(self.max_zoom)
        };
        if min > max {
            if min_matched {
                max = min;
            } else {
                min = max;
            }
        }
        self.resolutions = Some(list.clone());
        self.max_resolution = list[0];
        self.min_zoom = min;
        self.max_zoom = max;
        self.update_resolution_constraint();
    }

    /// Rebuild `resolution_constraint` from min/max zoom and
    /// `constrain_resolution` (snap to integer zoom levels), then re-apply it
    /// to the current resolution. Replaces a custom constraint. With default
    /// limits (0..28) and no snapping the constraint is removed.
    fn update_resolution_constraint(&mut self) {
        let base = self.max_resolution;
        let f = self.zoom_factor;
        let cap = self.cap_extent();
        let full = self.show_full_extent;
        let max_res = self.max_resolution_limit();
        let min_res = self.min_resolution_limit();
        self.resolution_constraint = if let Some(l) = &self.resolutions {
            let lo = (self.min_zoom.max(0.0) as usize).min(l.len() - 1);
            let hi = (self.max_zoom.max(0.0) as usize).min(l.len() - 1).max(lo);
            let sub = l[lo..=hi].to_vec();
            Some(if self.constrain_resolution {
                crate::constraints::create_snap_to_resolutions(sub, false, cap, full)
            } else {
                crate::constraints::create_min_max_resolution(max_res, min_res, false, cap, full)
            })
        } else if self.constrain_resolution {
            let inner =
                crate::constraints::create_snap_to_power(f, base, Some(min_res), false, cap, full);
            Some(std::rc::Rc::new(move |r, d, s, m| {
                inner(r, d, s, m).map(|r| r.min(max_res).max(min_res))
            }))
        } else if self.min_zoom != 0.0 || self.max_zoom != 28.0 || f != 2.0 || cap.is_some() {
            Some(crate::constraints::create_min_max_resolution(
                max_res, min_res, false, cap, full,
            ))
        } else {
            None
        };
        self.set_resolution(self.resolution);
    }

    pub fn set_rotation(&mut self, r: f64) {
        self.rotation = self.constrained_rotation(r);
    }

    /// Resolution for a zoom level (base 2 from `max_resolution`).
    pub fn resolution_for_zoom(&self, z: f64) -> f64 {
        match &self.resolutions {
            Some(l) if l.len() == 1 => l[0],
            Some(l) => {
                let base = (z.floor().max(0.0) as usize).min(l.len() - 2);
                let zf = l[base] / l[base + 1];
                l[base] / zf.powf((z - base as f64).clamp(0.0, 1.0))
            }
            None => self.max_resolution / self.zoom_factor.powf(z),
        }
    }

    /// Apply the constraint functions to a target state, the way
    /// `View.applyTargetState_` does, and set it.
    pub fn set_constrained(
        &mut self,
        center: Option<Coordinate>,
        resolution: Option<f64>,
        rotation: Option<f64>,
    ) {
        if let Some(r) = rotation {
            self.set_rotation(r);
        }
        if let Some(r) = resolution {
            self.set_resolution(r);
        }
        if let Some(c) = center {
            self.set_center(c);
        }
    }

    /// Resolution that fits `extent` (in view frame, rotation applied) into
    /// `size` minus `padding`.
    pub fn resolution_for_extent(&self, extent: &Extent, size: Size, padding: [f64; 4]) -> f64 {
        let (w, h) = self.rotated_extent_size(extent);
        let avail_w = (size[0] - padding[1] - padding[3]).max(1.0);
        let avail_h = (size[1] - padding[0] - padding[2]).max(1.0);
        (w / avail_w).max(h / avail_h)
    }

    fn rotated_extent_size(&self, e: &Extent) -> (f64, f64) {
        let (s, c) = (-self.rotation).sin_cos();
        let mut minx = f64::INFINITY;
        let mut miny = f64::INFINITY;
        let mut maxx = f64::NEG_INFINITY;
        let mut maxy = f64::NEG_INFINITY;
        for (x, y) in [(e[0], e[1]), (e[2], e[1]), (e[2], e[3]), (e[0], e[3])] {
            let rx = x * c - y * s;
            let ry = y * c + x * s;
            minx = minx.min(rx);
            maxx = maxx.max(rx);
            miny = miny.min(ry);
            maxy = maxy.max(ry);
        }
        (maxx - minx, maxy - miny)
    }

    /// Center and resolution so that `extent` fills a viewport of `size`.
    pub fn fit_extent(&mut self, extent: &Extent, size: Size, opts: &FitOptions) {
        self.viewport_size = size;
        let mut res = self.resolution_for_extent(extent, size, opts.padding);
        if let Some(m) = opts.min_resolution {
            res = res.max(m);
        }
        if let Some(z) = opts.max_zoom {
            res = res.max(self.resolution_for_zoom(z));
        }
        let c = crate::extent::get_center(extent);
        let dx = res * (opts.padding[1] - opts.padding[3]) / 2.0;
        let dy = res * (opts.padding[0] - opts.padding[2]) / 2.0;
        // Offset is defined in the view frame; rotate it to map space.
        let (s, co) = self.rotation.sin_cos();
        let center = [c[0] + dx * co - dy * s, c[1] + dy * co + dx * s];
        self.set_resolution(res);
        self.set_center(center);
    }

    // ---- animation ----

    /// Queue an animation; steps run one after another.
    pub fn animate(&mut self, opts: AnimateOptions) {
        let source_resolution = self.resolution;
        let target_resolution = opts
            .resolution
            .or(opts.zoom.map(|z| self.resolution_for_zoom(z)));
        self.animations.push_back(Animation {
            source_center: self.center,
            source_resolution,
            source_rotation: self.rotation,
            target_resolution,
            target_rotation: opts.rotation,
            opts,
            start: None,
        });
    }

    pub fn is_animating(&self) -> bool {
        !self.animations.is_empty()
    }

    pub fn cancel_animations(&mut self) {
        self.animations.clear();
    }

    /// Advance the animation to time `now` (ms). Returns whether an
    /// animation is still running afterwards.
    pub fn advance_animations(&mut self, now: f64) -> bool {
        while let Some(a) = self.animations.front_mut() {
            let start = *a.start.get_or_insert(now);
            let progress = if a.opts.duration <= 0.0 {
                1.0
            } else {
                ((now - start) / a.opts.duration).clamp(0.0, 1.0)
            };
            let f = a.opts.ease(progress);
            let a = a.clone();
            let mut center = None;
            let mut resolution = None;
            let mut rotation = None;
            if let Some(tc) = a.opts.center {
                center = Some([
                    a.source_center[0] + (tc[0] - a.source_center[0]) * f,
                    a.source_center[1] + (tc[1] - a.source_center[1]) * f,
                ]);
            }
            if let Some(tr) = a.target_resolution {
                resolution = Some(a.source_resolution + (tr - a.source_resolution) * f);
            }
            if let Some(tr) = a.target_rotation {
                let delta = modulo(tr - a.source_rotation + PI, 2.0 * PI) - PI;
                rotation = Some(a.source_rotation + delta * f);
            }
            if let (Some(anchor), None) = (a.opts.anchor, a.opts.center) {
                // Keep `anchor` fixed on screen while resolution/rotation change.
                let (r0, rot0) = (self.resolution, self.rotation);
                let off = [self.center[0] - anchor[0], self.center[1] - anchor[1]];
                let nr = resolution.unwrap_or(r0);
                let nrot = rotation.unwrap_or(rot0);
                let (s, c) = (nrot - rot0).sin_cos();
                let k = nr / r0;
                center = Some([
                    anchor[0] + (off[0] * c - off[1] * s) * k,
                    anchor[1] + (off[1] * c + off[0] * s) * k,
                ]);
            }
            // Intermediate steps only clamp (no snapping), like OpenLayers'
            // is_moving; the last step snaps.
            if progress < 1.0 {
                if let Some(r) = rotation {
                    self.set_rotation(r);
                }
                if let Some(r) = resolution {
                    self.apply_resolution(r, 0, true);
                }
                if let Some(c) = center {
                    self.set_center_moving(c);
                }
            } else {
                self.set_constrained(center, resolution, rotation);
            }
            if progress >= 1.0 {
                self.animations.pop_front();
                // The next step starts from the state reached now.
                if let Some(next) = self.animations.front_mut() {
                    next.source_center = self.center;
                    next.source_resolution = self.resolution;
                    next.source_rotation = self.rotation;
                }
                // Continue with the next step starting at `now`.
                continue;
            }
            break;
        }
        !self.animations.is_empty()
    }

    /// Zoom level relative to `max_resolution` (base 2).
    pub fn zoom(&self) -> f64 {
        self.zoom_for_resolution(self.resolution)
    }

    pub fn set_zoom(&mut self, z: f64) {
        self.set_resolution(self.resolution_for_zoom(z));
    }

    /// Pan by a pixel delta (screen space, y down): the map follows the pointer.
    pub fn pan_pixels(&mut self, dx: f64, dy: f64) {
        let (s, c) = self.rotation.sin_cos();
        let mx = (dx * c + dy * s) * self.resolution;
        let my = (dx * s - dy * c) * self.resolution;
        self.set_center([self.center[0] - mx, self.center[1] - my]);
    }

    /// Zoom by `factor` (>1 zooms in) keeping the point under pixel (px, py) fixed.
    pub fn zoom_at(&mut self, factor: f64, px: f64, py: f64, w: f64, h: f64) {
        self.zoom_at_dir(factor, px, py, w, h, 0);
    }

    /// `zoom_at` with a snapping direction (see `set_resolution_dir`).
    pub fn zoom_at_dir(&mut self, factor: f64, px: f64, py: f64, w: f64, h: f64, dir: i32) {
        let before = self.pixel_to_coordinate(px, py, w, h);
        self.set_resolution_dir(self.resolution / factor, dir);
        let after = self.pixel_to_coordinate(px, py, w, h);
        self.set_center([
            self.center[0] + before[0] - after[0],
            self.center[1] + before[1] - after[1],
        ]);
    }

    pub fn pixel_to_coordinate(&self, px: f64, py: f64, w: f64, h: f64) -> Coordinate {
        let dx = px - w / 2.0;
        let dy = py - h / 2.0;
        let (s, c) = self.rotation.sin_cos();
        [
            self.center[0] + (dx * c + dy * s) * self.resolution,
            self.center[1] + (dx * s - dy * c) * self.resolution,
        ]
    }

    /// Inverse of `pixel_to_coordinate`: css pixel of a map coordinate.
    pub fn coordinate_to_pixel(&self, c: Coordinate, w: f64, h: f64) -> [f64; 2] {
        let a = (c[0] - self.center[0]) / self.resolution;
        let b = (c[1] - self.center[1]) / self.resolution;
        let (s, co) = self.rotation.sin_cos();
        [w / 2.0 + a * co + b * s, h / 2.0 + a * s - b * co]
    }

    /// Visible extent (bounding box when rotated) for a `w` x `h` viewport.
    pub fn calculate_extent(&self, w: f64, h: f64) -> Extent {
        let mut e = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        for (x, y) in [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)] {
            let c = self.pixel_to_coordinate(x, y, w, h);
            e = [
                e[0].min(c[0]),
                e[1].min(c[1]),
                e[2].max(c[0]),
                e[3].max(c[1]),
            ];
        }
        e
    }

    /// Column-major 4x4 matrix mapping map coordinates to clip space.
    pub fn clip_matrix(&self, w: f64, h: f64) -> [f32; 16] {
        let (s, c) = self.rotation.sin_cos();
        let sx = 2.0 / (w * self.resolution);
        let sy = 2.0 / (h * self.resolution);
        let (cx, cy) = (self.center[0], self.center[1]);
        // clip = S * R^-1 * (p - center)
        let a = sx * c;
        let b = -sy * s;
        let cc = sx * s;
        let d = sy * c;
        let tx = -(a * cx + cc * cy);
        let ty = -(b * cx + d * cy);
        [
            a as f32, b as f32, 0.0, 0.0, cc as f32, d as f32, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0,
            tx as f32, ty as f32, 0.0, 1.0,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn resolution_constraints() {
        let mut v = View::default();
        v.min_resolution = 1.0;
        v.set_resolution(0.1);
        assert_eq!(v.resolution(), 1.0);
        v.set_resolution(1e9);
        assert_eq!(v.resolution(), v.max_resolution);
    }

    #[test]
    fn set_resolutions_keeps_matched_limits() {
        let mut v = View::default();
        v.apply_constraint_options(&ConstraintOptions {
            resolutions: Some(vec![8.0, 4.0, 2.0, 1.0]),
            min_zoom: Some(1.0),
            max_zoom: Some(2.0),
            ..Default::default()
        });
        v.set_resolutions(Some(vec![32.0, 16.0, 8.0, 4.0, 1.0]));
        assert_eq!((v.min_zoom(), v.max_zoom()), (3.0, 3.0));
        v.set_resolutions(None);
        assert!(v.resolutions().is_none());
    }

    #[test]
    fn set_min_resolution_derives_max_zoom() {
        let mut v = View::default();
        v.apply_constraint_options(&ConstraintOptions {
            max_resolution: Some(100000.0),
            ..Default::default()
        });
        v.set_min_resolution(25000.0);
        assert_eq!(v.min_resolution_limit(), 25000.0);
        v.set_max_resolution(50000.0);
        assert_eq!(v.max_resolution_limit(), 50000.0);
    }

    #[test]
    fn padding_shifts_center() {
        let mut v = View::new([0.0, 0.0], 2.0);
        v.set_padding([0.0, 0.0, 0.0, 10.0]);
        assert_eq!(v.center(), [10.0, 0.0]);
        v.set_padding([0.0; 4]);
        assert_eq!(v.center(), [0.0, 0.0]);
    }

    #[test]
    fn center_extent_constraint() {
        let mut v = View::default();
        v.extent = Some([-10.0, -10.0, 10.0, 10.0]);
        v.set_center([50.0, -50.0]);
        assert_eq!(v.center(), [10.0, -10.0]);
    }

    #[test]
    fn zoom_roundtrip() {
        let mut v = View::default();
        v.set_zoom(4.0);
        assert!(close(v.zoom(), 4.0));
    }

    #[test]
    fn pan_moves_opposite() {
        let mut v = View::new([0.0, 0.0], 2.0);
        v.pan_pixels(10.0, 0.0);
        assert_eq!(v.center(), [-20.0, 0.0]);
        v.pan_pixels(0.0, 5.0);
        assert_eq!(v.center(), [-20.0, 10.0]);
    }

    #[test]
    fn zoom_at_keeps_point() {
        let mut v = View::new([100.0, 200.0], 10.0);
        let before = v.pixel_to_coordinate(300.0, 100.0, 800.0, 600.0);
        v.zoom_at(2.0, 300.0, 100.0, 800.0, 600.0);
        let after = v.pixel_to_coordinate(300.0, 100.0, 800.0, 600.0);
        assert!(close(before[0], after[0]) && close(before[1], after[1]));
        assert!(close(v.resolution(), 5.0));
    }

    #[test]
    fn extent_unrotated() {
        let v = View::new([0.0, 0.0], 1.0);
        assert_eq!(v.calculate_extent(100.0, 50.0), [-50.0, -25.0, 50.0, 25.0]);
    }

    #[test]
    fn coordinate_pixel_roundtrip() {
        let mut v = View::new([100.0, 200.0], 10.0);
        v.set_rotation(0.7);
        let c = [345.0, -120.0];
        let p = v.coordinate_to_pixel(c, 800.0, 600.0);
        let b = v.pixel_to_coordinate(p[0], p[1], 800.0, 600.0);
        assert!(close(b[0], c[0]) && close(b[1], c[1]));
        let u = View::new([0.0, 0.0], 2.0);
        assert_eq!(
            u.coordinate_to_pixel([10.0, 10.0], 100.0, 100.0),
            [55.0, 45.0]
        );
    }

    #[test]
    fn zoom_limits_and_snapping() {
        let mut v = View::default();
        v.set_min_zoom(2.0);
        v.set_max_zoom(5.0);
        v.set_zoom(0.0);
        assert!(close(v.zoom(), 2.0));
        v.set_zoom(9.0);
        assert!(close(v.zoom(), 5.0));
        v.set_constrain_resolution(true);
        v.set_zoom(3.4);
        assert!(close(v.zoom(), 3.0));
        v.set_resolution_dir(v.resolution() / 1.001, -1);
        assert!(close(v.zoom(), 4.0));
        v.set_resolution_dir(v.resolution() * 1.001, 1);
        assert!(close(v.zoom(), 3.0));
        v.set_constrain_resolution(false);
        v.set_zoom(3.4);
        assert!(close(v.zoom(), 3.4));
        v.set_min_zoom(0.0);
        v.set_max_zoom(28.0);
        assert!(v.resolution_constraint.is_none());
    }

    #[test]
    fn clip_matrix_center_maps_to_origin() {
        let v = View::new([10.0, 20.0], 2.0);
        let m = v.clip_matrix(100.0, 100.0);
        let x = m[0] * 10.0 + m[4] * 20.0 + m[12];
        let y = m[1] * 10.0 + m[5] * 20.0 + m[13];
        assert!(x.abs() < 1e-6 && y.abs() < 1e-6);
        // one pixel to the right maps to 2/w in clip space
        let x1 = m[0] * 12.0 + m[4] * 20.0 + m[12];
        assert!((x1 - 0.02).abs() < 1e-6);
    }

    #[test]
    fn rotation_constraint_applies() {
        let mut v = View::default();
        v.rotation_constraint = Some(crate::constraints::create_snap_to_n(4.0));
        v.set_rotation(PI / 2.0 + 0.1);
        assert!((v.rotation() - PI / 2.0).abs() < 1e-12);
        v.rotation_constraint = Some(crate::constraints::disable_rotation());
        v.set_rotation(1.0);
        assert_eq!(v.rotation(), 0.0);
    }

    #[test]
    fn center_constraint_applies() {
        let mut v = View::new([0.0, 0.0], 1.0);
        v.center_constraint = Some(crate::constraints::create_extent_center(
            [0.0, 0.0, 100.0, 100.0],
            true,
            false,
        ));
        v.set_center([500.0, -5.0]);
        assert_eq!(v.center(), [100.0, 0.0]);
    }

    #[test]
    fn resolution_constraint_snaps() {
        let mut v = View::default();
        v.resolution_constraint = Some(crate::constraints::create_snap_to_resolutions(
            vec![100.0, 10.0, 1.0],
            false,
            None,
            false,
        ));
        v.set_resolution(40.0);
        assert_eq!(v.resolution(), 10.0);
        v.set_zoom(0.0);
        assert_eq!(v.resolution(), 100.0);
    }

    #[test]
    fn animation_interpolates_and_finishes() {
        let mut v = View::new([0.0, 0.0], 10.0);
        v.animate(AnimateOptions {
            center: Some([100.0, 0.0]),
            resolution: Some(2.0),
            duration: 100.0,
            easing: easing::linear,
            ..Default::default()
        });
        assert!(v.is_animating());
        assert!(v.advance_animations(1000.0)); // start
        assert!(v.advance_animations(1050.0));
        assert!(close(v.center()[0], 50.0));
        assert!(close(v.resolution(), 6.0));
        assert!(!v.advance_animations(1200.0));
        assert_eq!(v.center(), [100.0, 0.0]);
        assert!(close(v.resolution(), 2.0));
        assert!(!v.is_animating());
    }

    #[test]
    fn custom_easing_is_used() {
        let mut v = View::new([0.0, 0.0], 10.0);
        v.animate(AnimateOptions {
            center: Some([100.0, 0.0]),
            duration: 100.0,
            custom_easing: Some(CustomEasing(std::rc::Rc::new(|t| t * t))),
            ..Default::default()
        });
        v.advance_animations(0.0);
        v.advance_animations(50.0);
        assert!(close(v.center()[0], 25.0));
        v.advance_animations(100.0);
        assert_eq!(v.center(), [100.0, 0.0]);
    }

    #[test]
    fn animation_steps_run_sequentially_and_rotation_takes_short_way() {
        let mut v = View::new([0.0, 0.0], 1.0);
        v.set_rotation(0.1);
        let lin = AnimateOptions {
            duration: 10.0,
            easing: easing::linear,
            ..Default::default()
        };
        v.animate(AnimateOptions {
            rotation: Some(2.0 * PI - 0.1),
            ..lin.clone()
        });
        v.animate(AnimateOptions {
            center: Some([10.0, 0.0]),
            ..lin
        });
        v.advance_animations(0.0);
        v.advance_animations(5.0);
        assert!(v.rotation() < 0.1 && v.rotation() > -0.1);
        assert_eq!(v.center(), [0.0, 0.0]);
        v.advance_animations(10.0);
        v.advance_animations(15.0);
        assert!(close(v.center()[0], 5.0));
        assert!(!v.advance_animations(30.0));
        assert_eq!(v.center(), [10.0, 0.0]);
        v.cancel_animations();
    }

    #[test]
    fn animation_anchor_keeps_point() {
        let mut v = View::new([0.0, 0.0], 4.0);
        let anchor = [40.0, 0.0];
        let (w, h) = (100.0, 100.0);
        // pixel under the anchor before
        let px = (anchor[0] - v.center()[0]) / v.resolution() + w / 2.0;
        v.animate(AnimateOptions {
            resolution: Some(2.0),
            anchor: Some(anchor),
            duration: 10.0,
            easing: easing::linear,
            ..Default::default()
        });
        v.advance_animations(0.0);
        v.advance_animations(10.0);
        let p = v.pixel_to_coordinate(px, h / 2.0, w, h);
        assert!(close(p[0], anchor[0]) && close(p[1], 0.0));
    }

    #[test]
    fn fit_extent_unrotated() {
        let mut v = View::default();
        v.fit_extent(
            &[0.0, 0.0, 1000.0, 500.0],
            [100.0, 100.0],
            &FitOptions::default(),
        );
        assert!(close(v.resolution(), 10.0));
        assert_eq!(v.center(), [500.0, 250.0]);
        let e = v.calculate_extent(100.0, 100.0);
        assert!(e[0] <= 0.0 && e[2] >= 1000.0 && e[1] <= 0.0 && e[3] >= 500.0);
    }

    #[test]
    fn fit_extent_padding_and_limits() {
        let mut v = View::default();
        let o = FitOptions {
            padding: [0.0, 0.0, 0.0, 50.0],
            ..Default::default()
        };
        v.fit_extent(&[0.0, 0.0, 100.0, 100.0], [150.0, 100.0], &o);
        assert!(close(v.resolution(), 1.0));
        // extent sits in the right 100px; view center is 25px left of its center
        assert!(close(v.center()[0], 50.0 - 25.0));
        let o = FitOptions {
            min_resolution: Some(5.0),
            ..Default::default()
        };
        v.fit_extent(&[0.0, 0.0, 10.0, 10.0], [100.0, 100.0], &o);
        assert!(close(v.resolution(), 5.0));
        let o = FitOptions {
            max_zoom: Some(2.0),
            ..Default::default()
        };
        v.fit_extent(&[0.0, 0.0, 1.0, 1.0], [100.0, 100.0], &o);
        assert!(close(v.resolution(), v.max_resolution / 4.0));
    }

    #[test]
    fn projection_max_resolution_and_constraints() {
        // Default stays EPSG:3857.
        assert!(close(View::default().max_resolution, 156543.03392804097));
        let g = ViewProjection {
            code: "EPSG:4326".into(),
            extent: Some([-180.0, -90.0, 180.0, 90.0]),
            meters_per_unit: 111319.49079327357,
            global: true,
            wrap_x: true,
        };
        let mut v = View::with_projection(g.clone());
        assert!(close(v.max_resolution, 360.0 / 256.0));
        v.set_zoom(2.0);
        assert!(close(v.resolution(), 360.0 / 256.0 / 4.0));
        assert!(close(v.zoom(), 2.0));
        // Global: x is free, y is clamped to the extent.
        v.set_center([500.0, 200.0]);
        assert_eq!(v.center()[0], 500.0);
        assert!(v.center()[1] <= 90.0);
        // Projected CRS (EPSG:27700-like), not global: no center constraint.
        let p = ViewProjection {
            code: "EPSG:27700".into(),
            extent: Some([-238375.0, 0.0, 900000.0, 1376256.0]),
            meters_per_unit: 1.0,
            global: false,
            wrap_x: false,
        };
        let mut v = View::with_projection(p);
        assert!(close(v.max_resolution, 1376256.0 / 256.0));
        v.set_center([5e7, 5e7]);
        assert_eq!(v.center(), [5e7, 5e7]);
        v.set_min_zoom(1.0);
        v.set_max_zoom(4.0);
        v.set_zoom(0.0);
        assert!(close(v.zoom(), 1.0));
        v.set_zoom(9.0);
        assert!(close(v.zoom(), 4.0));
        // Fit in a projected view.
        v.fit_extent(
            &[0.0, 0.0, 100000.0, 50000.0],
            [100.0, 100.0],
            &FitOptions::default(),
        );
        assert!(v.resolution() <= 1000.0 + 1e-9);
        // No extent: whole globe in degrees converted to the unit.
        let n = ViewProjection {
            code: "X".into(),
            extent: None,
            meters_per_unit: 1.0,
            global: false,
            wrap_x: false,
        };
        assert!(close(
            n.max_resolution(),
            360.0 * 111319.49079327357 / 256.0
        ));
    }

    #[test]
    fn fit_extent_rotated() {
        let mut v = View::default();
        v.set_rotation(PI / 2.0);
        v.fit_extent(
            &[0.0, 0.0, 200.0, 100.0],
            [100.0, 200.0],
            &FitOptions::default(),
        );
        assert!(close(v.resolution(), 1.0));
    }

    fn degrees() -> ViewProjection {
        ViewProjection {
            code: "EPSG:4326".into(),
            extent: Some([-180.0, -90.0, 180.0, 90.0]),
            meters_per_unit: 111319.49079327357,
            global: true,
            wrap_x: true,
        }
    }

    fn with(p: ViewProjection, o: ConstraintOptions) -> View {
        let mut v = View::with_projection(p);
        v.viewport_size = [256.0, 256.0];
        v.apply_constraint_options(&o);
        v
    }

    #[test]
    fn extent_constraint_smooth_and_not() {
        let o = ConstraintOptions {
            extent: Some([0.0, 0.0, 1000.0, 1000.0]),
            ..Default::default()
        };
        let mut v = with(ViewProjection::web_mercator(), o.clone());
        v.set_resolution(1.0);
        // viewport 256 units wide: center in [128, 872]
        v.set_center([0.0, 2000.0]);
        assert_eq!(v.center(), [128.0, 872.0]);
        // moving + smooth: may exceed the clamp
        v.set_center_moving([0.0, 500.0]);
        assert!(v.center()[0] < 128.0 && v.center()[0] > 0.0);
        let mut n = with(
            ViewProjection::web_mercator(),
            ConstraintOptions {
                smooth_extent_constraint: Some(false),
                ..o.clone()
            },
        );
        n.set_resolution(1.0);
        n.set_center_moving([0.0, 500.0]);
        assert_eq!(n.center()[0], 128.0);
        // constrainOnlyCenter: viewport may leave the extent
        let mut c = with(
            ViewProjection::web_mercator(),
            ConstraintOptions {
                constrain_only_center: true,
                ..o
            },
        );
        c.set_resolution(1.0);
        c.set_center([-5.0, 2000.0]);
        assert_eq!(c.center(), [0.0, 1000.0]);
    }

    #[test]
    fn show_full_extent_limits_zoom_out() {
        let e = [0.0, 0.0, 1000.0, 500.0];
        let mk = |full| {
            with(
                ViewProjection::web_mercator(),
                ConstraintOptions {
                    extent: Some(e),
                    show_full_extent: full,
                    ..Default::default()
                },
            )
        };
        let mut a = mk(false);
        a.set_resolution(1e6);
        // extent fits the viewport on its smaller side
        assert!(close(a.resolution(), 500.0 / 256.0));
        let mut b = mk(true);
        b.set_resolution(1e6);
        assert!(close(b.resolution(), 1000.0 / 256.0));
    }

    #[test]
    fn resolutions_snap_and_fractional_zoom() {
        let o = ConstraintOptions {
            resolutions: Some(vec![100.0, 10.0, 5.0, 1.0]),
            constrain_resolution: true,
            ..Default::default()
        };
        let mut v = with(ViewProjection::web_mercator(), o.clone());
        v.set_resolution(40.0);
        assert_eq!(v.resolution(), 10.0);
        assert_eq!(v.min_resolution_limit(), 1.0);
        assert_eq!(v.max_resolution_limit(), 100.0);
        v.set_zoom(2.0);
        assert_eq!(v.resolution(), 5.0);
        let mut f = with(
            ViewProjection::web_mercator(),
            ConstraintOptions {
                constrain_resolution: false,
                ..o
            },
        );
        f.set_zoom(0.5);
        assert!(close(f.resolution(), 100.0 / 10f64.powf(0.5)));
        assert!(close(f.zoom(), 0.5));
        assert!(close(f.zoom_for_resolution(1.0), 3.0));
        // min/max zoom pick from the list
        f.apply_constraint_options(&ConstraintOptions {
            resolutions: Some(vec![100.0, 10.0, 5.0, 1.0]),
            min_zoom: Some(1.0),
            max_zoom: Some(2.0),
            ..Default::default()
        });
        assert_eq!(f.max_resolution_limit(), 10.0);
        assert_eq!(f.min_resolution_limit(), 5.0);
        f.set_resolution(1000.0);
        assert_eq!(f.resolution(), 10.0);
    }

    #[test]
    fn zoom_factor_and_explicit_limits() {
        let v = with(
            ViewProjection::web_mercator(),
            ConstraintOptions {
                zoom_factor: Some(3.0),
                max_resolution: Some(81.0),
                min_resolution: Some(1.0),
                constrain_resolution: true,
                ..Default::default()
            },
        );
        let mut v = v;
        assert_eq!(v.max_resolution_limit(), 81.0);
        assert!(close(v.min_resolution_limit(), 1.0));
        v.set_resolution(10.0);
        assert!(close(v.resolution(), 9.0));
        assert!(close(v.zoom(), 2.0));
        assert!(close(v.resolution_for_zoom(1.0), 27.0));
    }

    #[test]
    fn rotation_options() {
        let mut v = with(
            ViewProjection::web_mercator(),
            ConstraintOptions {
                enable_rotation: Some(false),
                ..Default::default()
            },
        );
        v.set_rotation(1.0);
        assert_eq!(v.rotation(), 0.0);
        assert!(v.rotation_disabled());
        let mut v = with(ViewProjection::web_mercator(), ConstraintOptions::default());
        v.set_rotation(0.05);
        assert_eq!(v.rotation(), 0.0);
        v.set_rotation(0.5);
        assert_eq!(v.rotation(), 0.5);
        assert!(!v.rotation_disabled());
        v.set_constrain_rotation(ConstrainRotation::Off);
        v.set_rotation(0.05);
        assert_eq!(v.rotation(), 0.05);
        v.set_constrain_rotation(ConstrainRotation::Steps(4.0));
        v.set_rotation(PI / 2.0 + 0.1);
        assert!(close(v.rotation(), PI / 2.0));
        v.set_enable_rotation(false);
        assert_eq!(v.rotation(), 0.0);
    }

    #[test]
    fn multi_world_min_zoom() {
        for p in [ViewProjection::web_mercator(), degrees()] {
            let base = p.max_resolution();
            let ext = p.extent.unwrap();
            let side = (ext[2] - ext[0]).min(ext[3] - ext[1]);
            // viewport 256: the world's smaller side just fits
            let mut v = with(p.clone(), ConstraintOptions::default());
            v.set_resolution(base * 8.0);
            assert!(close(v.resolution(), side / 256.0));
            let mut m = with(
                p,
                ConstraintOptions {
                    multi_world: true,
                    ..Default::default()
                },
            );
            m.set_resolution(base * 8.0);
            assert!(close(m.resolution(), base));
            m.set_viewport_size([512.0, 512.0]);
            m.set_resolution(base * 8.0);
            assert!(close(m.resolution(), base));
            // single world with a larger viewport zooms in to avoid repeats
            v.set_viewport_size([1024.0, 1024.0]);
            assert!(close(v.resolution(), side / 1024.0));
        }
    }
}
