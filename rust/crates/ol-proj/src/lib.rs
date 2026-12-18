//! Projections. Phase 0: EPSG:4326 <-> EPSG:3857 fast path only.
//! The proj4rs dependency is declared but not yet wired (Phase 1).

const R: f64 = 6378137.0;
const MAX_LAT: f64 = 85.0511287798;

/// Degrees (lon, lat) to Web Mercator meters. Latitude is clamped.
pub fn lonlat_to_3857(c: [f64; 2]) -> [f64; 2] {
    let lat = c[1].clamp(-MAX_LAT, MAX_LAT).to_radians();
    [
        R * c[0].to_radians(),
        R * (std::f64::consts::FRAC_PI_4 + lat / 2.0).tan().ln(),
    ]
}

pub fn from_3857_to_lonlat(c: [f64; 2]) -> [f64; 2] {
    [
        (c[0] / R).to_degrees(),
        (2.0 * (c[1] / R).exp().atan() - std::f64::consts::FRAC_PI_2).to_degrees(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_values() {
        let m = lonlat_to_3857([180.0, 0.0]);
        assert!((m[0] - 20037508.342789244).abs() < 1e-6);
        assert!(m[1].abs() < 1e-6);
    }

    #[test]
    fn roundtrip() {
        let p = [12.5, 41.9];
        let q = from_3857_to_lonlat(lonlat_to_3857(p));
        assert!((p[0] - q[0]).abs() < 1e-9 && (p[1] - q[1]).abs() < 1e-9);
    }
}
