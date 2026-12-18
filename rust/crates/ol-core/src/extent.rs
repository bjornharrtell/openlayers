//! Extents as `[minx, miny, maxx, maxy]`.

pub type Extent = [f64; 4];

pub fn get_width(e: &Extent) -> f64 {
    e[2] - e[0]
}

pub fn get_height(e: &Extent) -> f64 {
    e[3] - e[1]
}

pub fn get_center(e: &Extent) -> [f64; 2] {
    [(e[0] + e[2]) / 2.0, (e[1] + e[3]) / 2.0]
}

pub fn intersects(a: &Extent, b: &Extent) -> bool {
    a[0] <= b[2] && a[2] >= b[0] && a[1] <= b[3] && a[3] >= b[1]
}

pub fn contains_coordinate(e: &Extent, c: [f64; 2]) -> bool {
    e[0] <= c[0] && c[0] <= e[2] && e[1] <= c[1] && c[1] <= e[3]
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
}
