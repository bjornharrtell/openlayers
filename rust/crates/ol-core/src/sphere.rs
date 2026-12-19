//! Spherical metrics on geographic coordinates (port of `ol/sphere.js`).
use crate::math::{to_degrees, to_radians};
use crate::Coordinate;

/// Mean Earth radius (1/3 * (2a + b)) of the WGS84 ellipsoid.
pub const DEFAULT_RADIUS: f64 = 6371008.8;

/// Great circle distance in meters between two `[lon, lat]` coordinates.
pub fn get_distance(c1: Coordinate, c2: Coordinate, radius: f64) -> f64 {
    let lat1 = to_radians(c1[1]);
    let lat2 = to_radians(c2[1]);
    let d_lat = (lat2 - lat1) / 2.0;
    let d_lon = to_radians(c2[0] - c1[0]) / 2.0;
    let a = d_lat.sin() * d_lat.sin() + d_lon.sin() * d_lon.sin() * lat1.cos() * lat2.cos();
    2.0 * radius * a.sqrt().atan2((1.0 - a).sqrt())
}

/// Cumulative great circle length of a line of `[lon, lat]` coordinates.
pub fn get_length_of_line(coordinates: &[Coordinate], radius: f64) -> f64 {
    coordinates
        .windows(2)
        .map(|w| get_distance(w[0], w[1], radius))
        .sum()
}

/// Signed spherical area of a ring (positive when clockwise), in square
/// meters (Chamberlain and Duquette, JPL Publication 07-03).
pub fn get_ring_area(coordinates: &[Coordinate], radius: f64) -> f64 {
    let Some(last) = coordinates.last() else {
        return 0.0;
    };
    let (mut x1, mut y1) = (last[0], last[1]);
    let mut area = 0.0;
    for c in coordinates {
        let (x2, y2) = (c[0], c[1]);
        area += to_radians(x2 - x1) * (2.0 + to_radians(y1).sin() + to_radians(y2).sin());
        x1 = x2;
        y1 = y2;
    }
    area * radius * radius / 2.0
}

/// Area of a polygon (exterior ring first, then holes), absolute values.
pub fn get_polygon_area(rings: &[Vec<Coordinate>], radius: f64) -> f64 {
    let mut it = rings.iter();
    let Some(outer) = it.next() else { return 0.0 };
    let mut area = get_ring_area(outer, radius).abs();
    for r in it {
        area -= get_ring_area(r, radius).abs();
    }
    area
}

/// The coordinate at `distance` meters and `bearing` radians from `c1`.
pub fn offset(c1: Coordinate, distance: f64, bearing: f64, radius: f64) -> Coordinate {
    let lat1 = to_radians(c1[1]);
    let lon1 = to_radians(c1[0]);
    let d = distance / radius;
    let lat = (lat1.sin() * d.cos() + lat1.cos() * d.sin() * bearing.cos()).asin();
    let lon = lon1 + (bearing.sin() * d.sin() * lat1.cos()).atan2(d.cos() - lat1.sin() * lat.sin());
    [to_degrees(lon), to_degrees(lat)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_matches_openlayers_test() {
        // ol test/browser/spec/ol/sphere.test.js: Ouessant - Paris ~ 4 degrees of lon
        let d = get_distance([0.0, 0.0], [0.0, 1.0], DEFAULT_RADIUS);
        assert!((d - 111195.0797).abs() < 0.01, "{d}");
        assert_eq!(get_distance([5.0, 5.0], [5.0, 5.0], DEFAULT_RADIUS), 0.0);
    }

    #[test]
    fn offset_round_trip() {
        let p = offset([10.0, 20.0], 50_000.0, 0.7, DEFAULT_RADIUS);
        let d = get_distance([10.0, 20.0], p, DEFAULT_RADIUS);
        assert!((d - 50_000.0).abs() < 1e-3, "{d}");
    }

    #[test]
    fn line_length_and_area() {
        let l = get_length_of_line(&[[0.0, 0.0], [0.0, 1.0], [0.0, 2.0]], DEFAULT_RADIUS);
        assert!((l - 2.0 * 111195.0797).abs() < 0.1);
        // 1 x 1 degree square at the equator, ~ 12364 km2
        let ring = vec![[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
        let a = get_polygon_area(std::slice::from_ref(&ring), DEFAULT_RADIUS);
        assert!((a / 1e6 - 12364.0).abs() < 10.0, "{a}");
        let hole = vec![
            [0.25, 0.25],
            [0.25, 0.75],
            [0.75, 0.75],
            [0.75, 0.25],
            [0.25, 0.25],
        ];
        let with_hole = get_polygon_area(&[ring, hole], DEFAULT_RADIUS);
        assert!(with_hole < a * 0.8);
        assert_eq!(get_ring_area(&[], DEFAULT_RADIUS), 0.0);
    }
}
