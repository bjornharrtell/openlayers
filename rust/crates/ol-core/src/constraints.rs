//! View constraints (ports of `centerconstraint.js`,
//! `resolutionconstraint.js` and `rotationconstraint.js`).
use crate::array::linear_find_nearest;
use crate::extent::{get_height, get_width, Extent};
use crate::math::{clamp, to_radians};
use crate::{Coordinate, Size};
use std::rc::Rc;

/// `(center, resolution, size, is_moving, center_shift) -> center`
pub type CenterConstraint = Rc<
    dyn Fn(Option<Coordinate>, Option<f64>, Size, bool, Option<Coordinate>) -> Option<Coordinate>,
>;
/// `(resolution, direction, size, is_moving) -> resolution`
pub type ResolutionConstraint = Rc<dyn Fn(Option<f64>, i32, Size, bool) -> Option<f64>>;
/// `(rotation, is_moving) -> rotation`
pub type RotationConstraint = Rc<dyn Fn(Option<f64>, bool) -> Option<f64>>;

// ---- center ----

pub fn create_extent_center(extent: Extent, only_center: bool, smooth: bool) -> CenterConstraint {
    Rc::new(move |center, resolution, size, is_moving, shift| {
        let center = center?;
        let res = resolution.unwrap_or(0.0);
        if res == 0.0 && !only_center {
            return Some(center);
        }
        let vw = if only_center { 0.0 } else { size[0] * res };
        let vh = if only_center { 0.0 } else { size[1] * res };
        let [sx, sy] = shift.unwrap_or([0.0, 0.0]);
        let mut min_x = extent[0] + vw / 2.0 + sx;
        let mut max_x = extent[2] - vw / 2.0 + sx;
        let mut min_y = extent[1] + vh / 2.0 + sy;
        let mut max_y = extent[3] - vh / 2.0 + sy;
        if min_x > max_x {
            min_x = (max_x + min_x) / 2.0;
            max_x = min_x;
        }
        if min_y > max_y {
            min_y = (max_y + min_y) / 2.0;
            max_y = min_y;
        }
        let mut x = clamp(center[0], min_x, max_x);
        let mut y = clamp(center[1], min_y, max_y);
        if is_moving && smooth && res != 0.0 {
            let ratio = 30.0 * res;
            x += -ratio * (1.0 + (min_x - center[0]).max(0.0) / ratio).ln()
                + ratio * (1.0 + (center[0] - max_x).max(0.0) / ratio).ln();
            y += -ratio * (1.0 + (min_y - center[1]).max(0.0) / ratio).ln()
                + ratio * (1.0 + (center[1] - max_y).max(0.0) / ratio).ln();
        }
        Some([x, y])
    })
}

pub fn no_center_constraint() -> CenterConstraint {
    Rc::new(|c, _, _, _, _| c)
}

// ---- resolution ----

fn viewport_clamped_resolution(res: f64, max_extent: &Extent, size: Size, show_full: bool) -> f64 {
    let xr = get_width(max_extent) / size[0];
    let yr = get_height(max_extent) / size[1];
    if show_full {
        res.min(xr.max(yr))
    } else {
        res.min(xr.min(yr))
    }
}

fn smooth_clamped_resolution(resolution: f64, max_res: f64, min_res: f64) -> f64 {
    let mut result = resolution.min(max_res);
    let ratio = 50.0;
    result *= (1.0 + ratio * (resolution / max_res - 1.0).max(0.0)).ln() / ratio + 1.0;
    if min_res != 0.0 {
        result = result.max(min_res);
        result /= (1.0 + ratio * (min_res / resolution - 1.0).max(0.0)).ln() / ratio + 1.0;
    }
    clamp(result, min_res / 2.0, max_res * 2.0)
}

fn capped_max(max_res: f64, max_extent: Option<Extent>, size: Size, show_full: bool) -> f64 {
    match max_extent {
        Some(e) => viewport_clamped_resolution(max_res, &e, size, show_full),
        None => max_res,
    }
}

/// Snap to a list of resolutions (sorted descending).
pub fn create_snap_to_resolutions(
    resolutions: Vec<f64>,
    smooth: bool,
    max_extent: Option<Extent>,
    show_full_extent: bool,
) -> ResolutionConstraint {
    Rc::new(move |resolution, direction, size, is_moving| {
        let resolution = resolution?;
        let max_res = resolutions[0];
        let min_res = resolutions[resolutions.len() - 1];
        let capped_max = capped_max(max_res, max_extent, size, show_full_extent);
        if is_moving {
            if !smooth {
                return Some(clamp(resolution, min_res, capped_max));
            }
            return Some(smooth_clamped_resolution(resolution, capped_max, min_res));
        }
        let capped = capped_max.min(resolution);
        let z = linear_find_nearest(&resolutions, capped, direction);
        if resolutions[z] > capped_max && z < resolutions.len() - 1 {
            return Some(resolutions[z + 1]);
        }
        Some(resolutions[z])
    })
}

/// Snap to `max_resolution / power^z`.
pub fn create_snap_to_power(
    power: f64,
    max_resolution: f64,
    min_resolution: Option<f64>,
    smooth: bool,
    max_extent: Option<Extent>,
    show_full_extent: bool,
) -> ResolutionConstraint {
    let min_resolution = min_resolution.unwrap_or(0.0);
    Rc::new(move |resolution, direction, size, is_moving| {
        let resolution = resolution?;
        let capped_max = capped_max(max_resolution, max_extent, size, show_full_extent);
        if is_moving {
            if !smooth {
                return Some(clamp(resolution, min_resolution, capped_max));
            }
            return Some(smooth_clamped_resolution(
                resolution,
                capped_max,
                min_resolution,
            ));
        }
        let tol = 1e-9;
        let min_zoom = ((max_resolution / capped_max).ln() / power.ln() - tol).ceil();
        let offset = -(direction as f64) * (0.5 - tol) + 0.5;
        let capped = capped_max.min(resolution);
        let capped_zoom = ((max_resolution / capped).ln() / power.ln() + offset).floor();
        let zoom = min_zoom.max(capped_zoom);
        let new_res = max_resolution / power.powf(zoom);
        Some(clamp(new_res, min_resolution, capped_max))
    })
}

/// Clamp only (no snapping when not moving beyond the limits).
pub fn create_min_max_resolution(
    max_resolution: f64,
    min_resolution: f64,
    smooth: bool,
    max_extent: Option<Extent>,
    show_full_extent: bool,
) -> ResolutionConstraint {
    Rc::new(move |resolution, _direction, size, is_moving| {
        let resolution = resolution?;
        let capped_max = capped_max(max_resolution, max_extent, size, show_full_extent);
        if !smooth || !is_moving {
            return Some(clamp(resolution, min_resolution, capped_max));
        }
        Some(smooth_clamped_resolution(
            resolution,
            capped_max,
            min_resolution,
        ))
    })
}

// ---- rotation ----

pub fn disable_rotation() -> RotationConstraint {
    Rc::new(|r, _| r.map(|_| 0.0))
}

pub fn no_rotation_constraint() -> RotationConstraint {
    Rc::new(|r, _| r)
}

pub fn create_snap_to_n(n: f64) -> RotationConstraint {
    let theta = 2.0 * std::f64::consts::PI / n;
    Rc::new(move |r, is_moving| {
        if is_moving {
            return r;
        }
        r.map(|r| (r / theta + 0.5).floor() * theta)
    })
}

pub fn create_snap_to_zero(tolerance: Option<f64>) -> RotationConstraint {
    let t = tolerance.unwrap_or_else(|| to_radians(5.0));
    Rc::new(move |r, is_moving| match r {
        Some(v) if !is_moving && v.abs() <= t => Some(0.0),
        other => other,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    const SIZE: Size = [100.0, 100.0];

    #[test]
    fn center_extent_clamps() {
        let c = create_extent_center([0.0, 0.0, 100.0, 100.0], true, false);
        assert_eq!(
            c(Some([-10.0, 50.0]), None, SIZE, false, None),
            Some([0.0, 50.0])
        );
        assert_eq!(
            c(Some([150.0, 150.0]), None, SIZE, false, None),
            Some([100.0, 100.0])
        );
        assert_eq!(c(None, None, SIZE, false, None), None);
    }

    #[test]
    fn center_extent_with_view_size() {
        let c = create_extent_center([0.0, 0.0, 1000.0, 1000.0], false, false);
        // view is 100px * 2 = 200 units wide: center in [100, 900]
        assert_eq!(
            c(Some([0.0, 2000.0]), Some(2.0), SIZE, false, None),
            Some([100.0, 900.0])
        );
        // view larger than extent: center on extent middle
        assert_eq!(
            c(Some([0.0, 0.0]), Some(20.0), SIZE, false, None),
            Some([500.0, 500.0])
        );
    }

    #[test]
    fn center_smooth_moving_goes_past_edge() {
        let c = create_extent_center([0.0, 0.0, 100.0, 100.0], true, true);
        let r = c(Some([-50.0, 50.0]), Some(1.0), SIZE, true, None).unwrap();
        assert!(r[0] < 0.0 && r[0] > -50.0);
        assert_eq!(r[1], 50.0);
    }

    #[test]
    fn resolution_snap_to_resolutions() {
        let c = create_snap_to_resolutions(vec![1000.0, 500.0, 100.0], false, None, false);
        assert_eq!(c(Some(2000.0), 0, SIZE, false), Some(1000.0));
        assert_eq!(c(Some(10.0), 0, SIZE, false), Some(100.0));
        assert_eq!(c(Some(300.0), 1, SIZE, false), Some(500.0));
        assert_eq!(c(Some(300.0), -1, SIZE, false), Some(100.0));
        assert_eq!(c(Some(2000.0), 0, SIZE, true), Some(1000.0));
        assert_eq!(c(None, 0, SIZE, false), None);
    }

    #[test]
    fn resolution_snap_to_power() {
        let c = create_snap_to_power(2.0, 1024.0, Some(1.0), false, None, false);
        assert_eq!(c(Some(1024.0), 0, SIZE, false), Some(1024.0));
        assert_eq!(c(Some(300.0), 0, SIZE, false), Some(256.0));
        assert_eq!(c(Some(300.0), 1, SIZE, false), Some(512.0));
        assert_eq!(c(Some(300.0), -1, SIZE, false), Some(256.0));
        assert_eq!(c(Some(0.1), 0, SIZE, false), Some(1.0));
        assert_eq!(c(Some(5000.0), 0, SIZE, false), Some(1024.0));
    }

    #[test]
    fn resolution_snap_to_power_with_max_extent() {
        // extent 1000x1000 in a 100x100 viewport: capped max resolution is 10
        let c = create_snap_to_power(
            2.0,
            1024.0,
            Some(1.0),
            false,
            Some([0.0, 0.0, 1000.0, 1000.0]),
            false,
        );
        let r = c(Some(1024.0), 0, SIZE, false).unwrap();
        assert!(r <= 10.0 && r >= 1.0);
    }

    #[test]
    fn resolution_min_max() {
        let c = create_min_max_resolution(100.0, 1.0, false, None, false);
        assert_eq!(c(Some(500.0), 0, SIZE, false), Some(100.0));
        assert_eq!(c(Some(0.5), 0, SIZE, false), Some(1.0));
        assert_eq!(c(Some(50.0), 0, SIZE, false), Some(50.0));
        let s = create_min_max_resolution(100.0, 1.0, true, None, false);
        let r = s(Some(150.0), 0, SIZE, true).unwrap();
        assert!(r > 100.0 && r < 150.0);
    }

    #[test]
    fn rotation_constraints() {
        assert_eq!(disable_rotation()(Some(1.0), false), Some(0.0));
        assert_eq!(disable_rotation()(None, false), None);
        assert_eq!(no_rotation_constraint()(Some(1.0), false), Some(1.0));
        let n = create_snap_to_n(4.0);
        assert!((n(Some(PI / 2.0 + 0.1), false).unwrap() - PI / 2.0).abs() < 1e-12);
        assert_eq!(n(Some(0.3), true), Some(0.3));
        let z = create_snap_to_zero(None);
        assert_eq!(z(Some(0.05), false), Some(0.0));
        assert_eq!(z(Some(0.5), false), Some(0.5));
        assert_eq!(z(Some(0.05), true), Some(0.05));
        assert_eq!(create_snap_to_zero(Some(1.0))(Some(0.9), false), Some(0.0));
    }
}
