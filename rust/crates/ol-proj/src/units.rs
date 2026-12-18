//! Projection units and meters-per-unit table (port of `ol/proj/Units.js`).

use std::f64::consts::PI;

/// Radius of the WGS84 sphere used by EPSG:3857, in meters.
pub const RADIUS: f64 = 6378137.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Units {
    Radians,
    Degrees,
    Feet,
    Meters,
    Pixels,
    TilePixels,
    UsFeet,
}

impl Units {
    /// Parse a proj4 / OL unit name.
    pub fn from_name(name: &str) -> Option<Units> {
        match name {
            "radians" => Some(Units::Radians),
            "degrees" => Some(Units::Degrees),
            "ft" => Some(Units::Feet),
            "m" => Some(Units::Meters),
            "pixels" => Some(Units::Pixels),
            "tile-pixels" => Some(Units::TilePixels),
            "us-ft" => Some(Units::UsFeet),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Units::Radians => "radians",
            Units::Degrees => "degrees",
            Units::Feet => "ft",
            Units::Meters => "m",
            Units::Pixels => "pixels",
            Units::TilePixels => "tile-pixels",
            Units::UsFeet => "us-ft",
        }
    }

    /// Meters per unit; `None` for pixel units.
    pub fn meters_per_unit(self) -> Option<f64> {
        match self {
            Units::Radians => Some(RADIUS),
            Units::Degrees => Some(2.0 * PI * RADIUS / 360.0),
            Units::Feet => Some(0.3048),
            Units::Meters => Some(1.0),
            Units::UsFeet => Some(1200.0 / 3937.0),
            Units::Pixels | Units::TilePixels => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meters_per_unit() {
        assert_eq!(Units::Meters.meters_per_unit(), Some(1.0));
        assert!((Units::Degrees.meters_per_unit().unwrap() - 111319.49079327357).abs() < 1e-6);
        assert_eq!(Units::Pixels.meters_per_unit(), None);
    }

    #[test]
    fn names_round_trip() {
        for u in [
            Units::Radians,
            Units::Degrees,
            Units::Feet,
            Units::Meters,
            Units::UsFeet,
        ] {
            assert_eq!(Units::from_name(u.name()), Some(u));
        }
    }
}
