//! Extents as `[minx, miny, maxx, maxy]` (port of `ol/extent.js`).
//!
//! Functions that mutate in JS take `&mut Extent`; those that optionally
//! write to a destination return a new value instead.
use crate::Coordinate;

pub type Extent = [f64; 4];

/// Bit flags describing a coordinate relative to an extent.
pub mod relationship {
    pub const UNKNOWN: u8 = 0;
    pub const INTERSECTING: u8 = 1;
    pub const ABOVE: u8 = 2;
    pub const RIGHT: u8 = 4;
    pub const BELOW: u8 = 8;
    pub const LEFT: u8 = 16;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Corner {
    BottomLeft,
    BottomRight,
    TopLeft,
    TopRight,
}

pub fn create_empty() -> Extent {
    [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ]
}

pub fn bounding_extent(coordinates: &[Coordinate]) -> Extent {
    let mut e = create_empty();
    extend_coordinates(&mut e, coordinates);
    e
}

pub fn buffer(e: &Extent, value: f64) -> Extent {
    [e[0] - value, e[1] - value, e[2] + value, e[3] + value]
}

pub fn closest_squared_distance_xy(e: &Extent, x: f64, y: f64) -> f64 {
    let dx = if x < e[0] {
        e[0] - x
    } else if e[2] < x {
        x - e[2]
    } else {
        0.0
    };
    let dy = if y < e[1] {
        e[1] - y
    } else if e[3] < y {
        y - e[3]
    } else {
        0.0
    };
    dx * dx + dy * dy
}

pub fn contains_coordinate(e: &Extent, c: Coordinate) -> bool {
    contains_xy(e, c[0], c[1])
}

pub fn contains_extent(a: &Extent, b: &Extent) -> bool {
    a[0] <= b[0] && b[2] <= a[2] && a[1] <= b[1] && b[3] <= a[3]
}

pub fn contains_xy(e: &Extent, x: f64, y: f64) -> bool {
    e[0] <= x && x <= e[2] && e[1] <= y && y <= e[3]
}

pub fn coordinate_relationship(e: &Extent, c: Coordinate) -> u8 {
    use relationship::*;
    let mut r = UNKNOWN;
    if c[0] < e[0] {
        r |= LEFT;
    } else if c[0] > e[2] {
        r |= RIGHT;
    }
    if c[1] < e[1] {
        r |= BELOW;
    } else if c[1] > e[3] {
        r |= ABOVE;
    }
    if r == UNKNOWN {
        r = INTERSECTING;
    }
    r
}

pub fn create_or_update_from_coordinate(c: Coordinate) -> Extent {
    [c[0], c[1], c[0], c[1]]
}

pub fn create_or_update_from_coordinates(coordinates: &[Coordinate]) -> Extent {
    bounding_extent(coordinates)
}

pub fn create_or_update_from_flat_coordinates(
    flat: &[f64],
    offset: usize,
    end: usize,
    stride: usize,
) -> Extent {
    let mut e = create_empty();
    extend_flat_coordinates(&mut e, flat, offset, end, stride);
    e
}

pub fn create_or_update_from_rings(rings: &[Vec<Coordinate>]) -> Extent {
    let mut e = create_empty();
    extend_rings(&mut e, rings);
    e
}

pub fn equals(a: &Extent, b: &Extent) -> bool {
    a[0] == b[0] && a[2] == b[2] && a[1] == b[1] && a[3] == b[3]
}

pub fn approximately_equals(a: &Extent, b: &Extent, tolerance: f64) -> bool {
    (a[0] - b[0]).abs() < tolerance
        && (a[2] - b[2]).abs() < tolerance
        && (a[1] - b[1]).abs() < tolerance
        && (a[3] - b[3]).abs() < tolerance
}

/// Extend `a` to include `b`; returns `a`.
pub fn extend<'a>(a: &'a mut Extent, b: &Extent) -> &'a mut Extent {
    if b[0] < a[0] {
        a[0] = b[0];
    }
    if b[2] > a[2] {
        a[2] = b[2];
    }
    if b[1] < a[1] {
        a[1] = b[1];
    }
    if b[3] > a[3] {
        a[3] = b[3];
    }
    a
}

pub fn extend_coordinate(e: &mut Extent, c: Coordinate) {
    if c[0] < e[0] {
        e[0] = c[0];
    }
    if c[0] > e[2] {
        e[2] = c[0];
    }
    if c[1] < e[1] {
        e[1] = c[1];
    }
    if c[1] > e[3] {
        e[3] = c[1];
    }
}

pub fn extend_coordinates<'a>(e: &'a mut Extent, coordinates: &[Coordinate]) -> &'a mut Extent {
    for c in coordinates {
        extend_coordinate(e, *c);
    }
    e
}

pub fn extend_flat_coordinates<'a>(
    e: &'a mut Extent,
    flat: &[f64],
    mut offset: usize,
    end: usize,
    stride: usize,
) -> &'a mut Extent {
    while offset < end {
        extend_xy(e, flat[offset], flat[offset + 1]);
        offset += stride;
    }
    e
}

pub fn extend_rings<'a>(e: &'a mut Extent, rings: &[Vec<Coordinate>]) -> &'a mut Extent {
    for r in rings {
        extend_coordinates(e, r);
    }
    e
}

pub fn extend_xy(e: &mut Extent, x: f64, y: f64) {
    e[0] = e[0].min(x);
    e[1] = e[1].min(y);
    e[2] = e[2].max(x);
    e[3] = e[3].max(y);
}

/// Call `f` for each corner (bottom-left, bottom-right, top-right,
/// top-left); return the first `Some` result.
pub fn for_each_corner<S>(e: &Extent, mut f: impl FnMut(Coordinate) -> Option<S>) -> Option<S> {
    f(get_bottom_left(e))
        .or_else(|| f(get_bottom_right(e)))
        .or_else(|| f(get_top_right(e)))
        .or_else(|| f(get_top_left(e)))
}

pub fn get_area(e: &Extent) -> f64 {
    if is_empty(e) {
        0.0
    } else {
        get_width(e) * get_height(e)
    }
}

pub fn get_bottom_left(e: &Extent) -> Coordinate {
    [e[0], e[1]]
}

pub fn get_bottom_right(e: &Extent) -> Coordinate {
    [e[2], e[1]]
}

pub fn get_center(e: &Extent) -> Coordinate {
    [(e[0] + e[2]) / 2.0, (e[1] + e[3]) / 2.0]
}

pub fn get_corner(e: &Extent, corner: Corner) -> Coordinate {
    match corner {
        Corner::BottomLeft => get_bottom_left(e),
        Corner::BottomRight => get_bottom_right(e),
        Corner::TopLeft => get_top_left(e),
        Corner::TopRight => get_top_right(e),
    }
}

pub fn get_enlarged_area(a: &Extent, b: &Extent) -> f64 {
    let min_x = a[0].min(b[0]);
    let min_y = a[1].min(b[1]);
    let max_x = a[2].max(b[2]);
    let max_y = a[3].max(b[3]);
    (max_x - min_x) * (max_y - min_y)
}

/// Rotated viewport ring (5 points, flat `x0,y0,...,x4,y4`).
pub fn get_rotated_viewport(
    center: Coordinate,
    resolution: f64,
    rotation: f64,
    size: [f64; 2],
) -> [f64; 10] {
    let dx = resolution * size[0] / 2.0;
    let dy = resolution * size[1] / 2.0;
    let (sin_r, cos_r) = rotation.sin_cos();
    let x_cos = dx * cos_r;
    let x_sin = dx * sin_r;
    let y_cos = dy * cos_r;
    let y_sin = dy * sin_r;
    let [x, y] = center;
    [
        x - x_cos + y_sin,
        y - x_sin - y_cos,
        x - x_cos - y_sin,
        y - x_sin + y_cos,
        x + x_cos - y_sin,
        y + x_sin + y_cos,
        x + x_cos + y_sin,
        y + x_sin - y_cos,
        x - x_cos + y_sin,
        y - x_sin - y_cos,
    ]
}

pub fn get_for_view_and_size(
    center: Coordinate,
    resolution: f64,
    rotation: f64,
    size: [f64; 2],
) -> Extent {
    let v = get_rotated_viewport(center, resolution, rotation, size);
    [
        v[0].min(v[2]).min(v[4]).min(v[6]),
        v[1].min(v[3]).min(v[5]).min(v[7]),
        v[0].max(v[2]).max(v[4]).max(v[6]),
        v[1].max(v[3]).max(v[5]).max(v[7]),
    ]
}

pub fn get_height(e: &Extent) -> f64 {
    e[3] - e[1]
}

pub fn get_intersection_area(a: &Extent, b: &Extent) -> f64 {
    get_area(&get_intersection(a, b))
}

pub fn get_intersection(a: &Extent, b: &Extent) -> Extent {
    if intersects(a, b) {
        [
            a[0].max(b[0]),
            a[1].max(b[1]),
            a[2].min(b[2]),
            a[3].min(b[3]),
        ]
    } else {
        create_empty()
    }
}

/// Parts of `a` not covered by `b` (0 to 4 extents).
pub fn get_difference(a: &Extent, b: &Extent) -> Vec<Extent> {
    if !intersects(a, b) {
        return vec![*a];
    }
    if contains_extent(b, a) {
        return vec![];
    }
    let [x1, y1, x2, y2] = *a;
    let ix1 = x1.max(b[0]);
    let iy1 = y1.max(b[1]);
    let ix2 = x2.min(b[2]);
    let iy2 = y2.min(b[3]);
    let mut r = Vec::new();
    if ix1 > x1 {
        r.push([x1, y1, ix1, y2]);
    }
    if ix2 < x2 {
        r.push([ix2, y1, x2, y2]);
    }
    if iy1 > y1 {
        r.push([ix1, y1, ix2, iy1]);
    }
    if iy2 < y2 {
        r.push([ix1, iy2, ix2, y2]);
    }
    r
}

pub fn get_margin(e: &Extent) -> f64 {
    get_width(e) + get_height(e)
}

pub fn get_size(e: &Extent) -> [f64; 2] {
    [e[2] - e[0], e[3] - e[1]]
}

pub fn get_top_left(e: &Extent) -> Coordinate {
    [e[0], e[3]]
}

pub fn get_top_right(e: &Extent) -> Coordinate {
    [e[2], e[3]]
}

pub fn get_width(e: &Extent) -> f64 {
    e[2] - e[0]
}

pub fn intersects(a: &Extent, b: &Extent) -> bool {
    a[0] <= b[2] && a[2] >= b[0] && a[1] <= b[3] && a[3] >= b[1]
}

pub fn is_empty(e: &Extent) -> bool {
    e[2] < e[0] || e[3] < e[1]
}

pub fn scale_from_center(e: &mut Extent, value: f64) {
    let dx = (e[2] - e[0]) / 2.0 * (value - 1.0);
    let dy = (e[3] - e[1]) / 2.0 * (value - 1.0);
    e[0] -= dx;
    e[2] += dx;
    e[1] -= dy;
    e[3] += dy;
}

pub fn intersects_segment(e: &Extent, start: Coordinate, end: Coordinate) -> bool {
    use relationship::*;
    let start_rel = coordinate_relationship(e, start);
    let end_rel = coordinate_relationship(e, end);
    if start_rel == INTERSECTING || end_rel == INTERSECTING {
        return true;
    }
    let [min_x, min_y, max_x, max_y] = *e;
    let [sx, sy] = start;
    let [ex, ey] = end;
    let slope = (ey - sy) / (ex - sx);
    if end_rel & ABOVE != 0 && start_rel & ABOVE == 0 {
        let x = ex - (ey - max_y) / slope;
        if x >= min_x && x <= max_x {
            return true;
        }
    }
    if end_rel & RIGHT != 0 && start_rel & RIGHT == 0 {
        let y = ey - (ex - max_x) * slope;
        if y >= min_y && y <= max_y {
            return true;
        }
    }
    if end_rel & BELOW != 0 && start_rel & BELOW == 0 {
        let x = ex - (ey - min_y) / slope;
        if x >= min_x && x <= max_x {
            return true;
        }
    }
    if end_rel & LEFT != 0 && start_rel & LEFT == 0 {
        let y = ey - (ex - min_x) * slope;
        if y >= min_y && y <= max_y {
            return true;
        }
    }
    false
}

/// Apply a transform to the extent corners (or `stops` points per side when
/// `stops > 1`). `f` receives flat `[x0, y0, x1, y1, ...]` coordinates and
/// transforms them in place.
pub fn apply_transform(e: &Extent, f: impl FnOnce(&mut [f64]), stops: Option<usize>) -> Extent {
    if is_empty(e) {
        return create_empty();
    }
    let mut coords: Vec<f64> = Vec::new();
    match stops {
        Some(n) if n > 1 => {
            let w = e[2] - e[0];
            let h = e[3] - e[1];
            for i in 0..n {
                let i = i as f64;
                let n = n as f64;
                coords.extend_from_slice(&[
                    e[0] + w * i / n,
                    e[1],
                    e[2],
                    e[1] + h * i / n,
                    e[2] - w * i / n,
                    e[3],
                    e[0],
                    e[3] - h * i / n,
                ]);
            }
        }
        _ => coords.extend_from_slice(&[e[0], e[1], e[2], e[1], e[2], e[3], e[0], e[3]]),
    }
    f(&mut coords);
    let mut out = create_empty();
    for p in coords.chunks_exact(2) {
        extend_xy(&mut out, p[0], p[1]);
    }
    out
}

/// Shift `e` into the real world extent `proj_extent` (X wrapping).
pub fn wrap_x<'a>(e: &'a mut Extent, proj_extent: &Extent, can_wrap_x: bool) -> &'a mut Extent {
    let center = get_center(e);
    if can_wrap_x && (center[0] < proj_extent[0] || center[0] >= proj_extent[2]) {
        let world = get_width(proj_extent);
        let away = ((center[0] - proj_extent[0]) / world).floor();
        let offset = away * world;
        e[0] -= offset;
        e[2] -= offset;
    }
    e
}

/// Fit an extent to the real world, slicing at the antimeridian.
pub fn wrap_and_slice_x(
    e: &mut Extent,
    proj_extent: &Extent,
    can_wrap_x: bool,
    multi_world: bool,
) -> Vec<Extent> {
    if can_wrap_x {
        if !e[0].is_finite() || !e[2].is_finite() {
            return vec![[proj_extent[0], e[1], proj_extent[2], e[3]]];
        }
        wrap_x(e, proj_extent, can_wrap_x);
        let world = get_width(proj_extent);
        if get_width(e) > world && !multi_world {
            return vec![[proj_extent[0], e[1], proj_extent[2], e[3]]];
        }
        if e[0] < proj_extent[0] {
            return vec![
                [e[0] + world, e[1], proj_extent[2], e[3]],
                [proj_extent[0], e[1], e[2], e[3]],
            ];
        }
        if e[2] > proj_extent[2] {
            return vec![
                [e[0], e[1], proj_extent[2], e[3]],
                [proj_extent[0], e[1], e[2] - world, e[3]],
            ];
        }
    }
    vec![*e]
}

pub fn subtract_extents(base: &Extent, subtract: &[Extent]) -> Vec<Extent> {
    let mut remainder = vec![*base];
    for s in subtract {
        if remainder.is_empty() {
            break;
        }
        remainder = remainder
            .iter()
            .flat_map(|r| get_difference(r, s))
            .collect();
    }
    remainder
}

/// Horizontal offsets of repeated world copies intersecting `target`.
pub fn get_world_offsets(e: &Extent, target: &Extent, world_width: Option<f64>) -> Vec<f64> {
    match world_width {
        Some(w) if w != 0.0 => {
            let start = ((target[0] - e[2]) / w).ceil() as i64;
            let end = ((target[2] - e[0]) / w).floor() as i64;
            (start..=end).map(|i| i as f64 * w).collect()
        }
        _ => vec![0.0],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basics() {
        let e = [0.0, 0.0, 10.0, 4.0];
        assert_eq!(get_width(&e), 10.0);
        assert_eq!(get_height(&e), 4.0);
        assert_eq!(get_center(&e), [5.0, 2.0]);
        assert!(intersects(&e, &[10.0, 4.0, 11.0, 5.0]));
        assert!(!intersects(&e, &[11.0, 0.0, 12.0, 1.0]));
        assert!(contains_coordinate(&e, [1.0, 1.0]));
        assert!(!contains_coordinate(&e, [-1.0, 1.0]));
    }

    #[test]
    fn bounding_and_empty() {
        assert_eq!(
            bounding_extent(&[[0.0, 1.0], [2.0, -1.0], [-3.0, 0.0]]),
            [-3.0, -1.0, 2.0, 1.0]
        );
        assert!(is_empty(&create_empty()));
        assert_eq!(get_area(&create_empty()), 0.0);
        assert_eq!(get_area(&[0.0, 0.0, 2.0, 3.0]), 6.0);
    }

    #[test]
    fn buffer_scale_extend() {
        assert_eq!(buffer(&[1.0, 2.0, 3.0, 4.0], 1.0), [0.0, 1.0, 4.0, 5.0]);
        let mut e = [0.0, 0.0, 2.0, 2.0];
        scale_from_center(&mut e, 2.0);
        assert_eq!(e, [-1.0, -1.0, 3.0, 3.0]);
        let mut a = [0.0, 0.0, 1.0, 1.0];
        extend(&mut a, &[-1.0, 0.5, 0.5, 3.0]);
        assert_eq!(a, [-1.0, 0.0, 1.0, 3.0]);
    }

    #[test]
    fn contains_extent_cases() {
        let a = [0.0, 0.0, 10.0, 10.0];
        assert!(contains_extent(&a, &a));
        assert!(contains_extent(&a, &[1.0, 1.0, 2.0, 2.0]));
        assert!(!contains_extent(&a, &[-1.0, 1.0, 2.0, 2.0]));
    }

    #[test]
    fn relationships() {
        use relationship::*;
        let e = [0.0, 0.0, 10.0, 10.0];
        assert_eq!(coordinate_relationship(&e, [5.0, 5.0]), INTERSECTING);
        assert_eq!(coordinate_relationship(&e, [-1.0, 11.0]), LEFT | ABOVE);
        assert_eq!(coordinate_relationship(&e, [11.0, -1.0]), RIGHT | BELOW);
    }

    #[test]
    fn corners() {
        let e = [1.0, 2.0, 3.0, 4.0];
        assert_eq!(get_corner(&e, Corner::TopLeft), [1.0, 4.0]);
        assert_eq!(get_corner(&e, Corner::BottomRight), [3.0, 2.0]);
        let r = for_each_corner(&e, |c| if c == [3.0, 4.0] { Some(c) } else { None });
        assert_eq!(r, Some([3.0, 4.0]));
        assert_eq!(for_each_corner(&e, |_| None::<u8>), None);
    }

    #[test]
    fn closest_distance() {
        let e = [0.0, 0.0, 10.0, 10.0];
        assert_eq!(closest_squared_distance_xy(&e, 5.0, 5.0), 0.0);
        assert_eq!(closest_squared_distance_xy(&e, 13.0, 14.0), 25.0);
        assert_eq!(closest_squared_distance_xy(&e, -3.0, 5.0), 9.0);
    }

    #[test]
    fn intersection() {
        let a = [0.0, 0.0, 10.0, 10.0];
        assert_eq!(
            get_intersection(&a, &[5.0, 5.0, 15.0, 15.0]),
            [5.0, 5.0, 10.0, 10.0]
        );
        assert!(is_empty(&get_intersection(&a, &[11.0, 11.0, 12.0, 12.0])));
        assert_eq!(get_intersection_area(&a, &[5.0, 5.0, 15.0, 15.0]), 25.0);
        assert_eq!(get_enlarged_area(&a, &[5.0, 5.0, 20.0, 20.0]), 400.0);
    }

    #[test]
    fn difference() {
        let a = [0.0, 0.0, 10.0, 10.0];
        assert_eq!(get_difference(&a, &[20.0, 20.0, 30.0, 30.0]), vec![a]);
        assert!(get_difference(&a, &[-1.0, -1.0, 11.0, 11.0]).is_empty());
        let d = get_difference(&a, &[3.0, 3.0, 7.0, 7.0]);
        assert_eq!(d.len(), 4);
        let area: f64 = d.iter().map(get_area).sum();
        assert_eq!(area, 100.0 - 16.0);
        assert_eq!(
            get_difference(&a, &[5.0, -5.0, 15.0, 15.0]),
            vec![[0.0, 0.0, 5.0, 10.0]]
        );
    }

    #[test]
    fn subtract() {
        let a = [0.0, 0.0, 10.0, 10.0];
        let r = subtract_extents(&a, &[[0.0, 0.0, 5.0, 10.0], [5.0, 0.0, 10.0, 5.0]]);
        let area: f64 = r.iter().map(get_area).sum();
        assert_eq!(area, 25.0);
        assert!(subtract_extents(&a, &[a]).is_empty());
    }

    #[test]
    fn viewport() {
        let e = get_for_view_and_size([0.0, 0.0], 1.0, 0.0, [100.0, 50.0]);
        assert_eq!(e, [-50.0, -25.0, 50.0, 25.0]);
        let r = get_for_view_and_size([0.0, 0.0], 1.0, std::f64::consts::FRAC_PI_2, [100.0, 50.0]);
        assert!(approximately_equals(&r, &[-25.0, -50.0, 25.0, 50.0], 1e-9));
    }

    #[test]
    fn segments() {
        let e = [0.0, 0.0, 10.0, 10.0];
        assert!(intersects_segment(&e, [-5.0, 5.0], [15.0, 5.0]));
        assert!(intersects_segment(&e, [5.0, 5.0], [6.0, 6.0]));
        assert!(!intersects_segment(&e, [-5.0, 15.0], [15.0, 20.0]));
        assert!(intersects_segment(&e, [-5.0, 5.0], [5.0, 15.0]));
        assert!(!intersects_segment(&e, [-5.0, 11.0], [11.0, 20.0]));
    }

    #[test]
    fn transform() {
        let e = [1.0, 2.0, 3.0, 4.0];
        let r = apply_transform(&e, |c| c.iter_mut().for_each(|v| *v *= 2.0), None);
        assert_eq!(r, [2.0, 4.0, 6.0, 8.0]);
        let r = apply_transform(&e, |c| c.iter_mut().for_each(|v| *v += 1.0), Some(4));
        assert_eq!(r, [2.0, 3.0, 4.0, 5.0]);
        assert!(is_empty(&apply_transform(&create_empty(), |_| {}, None)));
    }

    #[test]
    fn flat_and_rings() {
        let flat = [0.0, 0.0, 5.0, -1.0, 2.0, 7.0];
        assert_eq!(
            create_or_update_from_flat_coordinates(&flat, 0, 6, 2),
            [0.0, -1.0, 5.0, 7.0]
        );
        assert_eq!(
            create_or_update_from_rings(&[vec![[0.0, 0.0], [1.0, 1.0]], vec![[-2.0, 5.0]]]),
            [-2.0, 0.0, 1.0, 5.0]
        );
        assert_eq!(
            create_or_update_from_coordinate([1.0, 2.0]),
            [1.0, 2.0, 1.0, 2.0]
        );
    }

    #[test]
    fn wrapping() {
        let world = [-180.0, -90.0, 180.0, 90.0];
        let mut e = [170.0, 0.0, 190.0, 10.0];
        let r = wrap_and_slice_x(&mut e, &world, true, false);
        assert_eq!(
            r,
            vec![[170.0, 0.0, 180.0, 10.0], [-180.0, 0.0, -170.0, 10.0]]
        );
        let mut e = [190.0, 0.0, 200.0, 10.0];
        wrap_x(&mut e, &world, true);
        assert_eq!(e, [-170.0, 0.0, -160.0, 10.0]);
        let mut e = [-400.0, 0.0, 400.0, 10.0];
        assert_eq!(
            wrap_and_slice_x(&mut e, &world, true, false),
            vec![[-180.0, 0.0, 180.0, 10.0]]
        );
        let mut e = [1.0, 0.0, 2.0, 1.0];
        assert_eq!(
            wrap_and_slice_x(&mut e, &world, false, false),
            vec![[1.0, 0.0, 2.0, 1.0]]
        );
    }

    #[test]
    fn world_offsets() {
        let e = [-180.0, -90.0, 180.0, 90.0];
        assert_eq!(
            get_world_offsets(&e, &[0.0, 0.0, 10.0, 10.0], None),
            vec![0.0]
        );
        assert_eq!(
            get_world_offsets(&e, &[170.0, 0.0, 400.0, 10.0], Some(360.0)),
            vec![0.0, 360.0]
        );
    }
}
