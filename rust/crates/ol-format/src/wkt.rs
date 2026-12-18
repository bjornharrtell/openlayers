//! WKT read/write (XY geometries; Z/M values are dropped on read).
use crate::{Error, Result};
use ::wkt::{ToWkt, TryFromWkt};
use ol_geom::Geometry;

pub fn read_geometry(s: &str) -> Result<Geometry> {
    let g =
        geo_types::Geometry::<f64>::try_from_wkt_str(s.trim()).map_err(|e| Error(e.to_string()))?;
    Ok(Geometry::new(g))
}

pub fn write_geometry(g: &Geometry) -> String {
    g.geom.wkt_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use geo_types::*;
    #[test]
    fn point() {
        let g = read_geometry("POINT(30 10)").unwrap();
        assert_eq!(g.geom, geo_types::Geometry::Point(Point::new(30.0, 10.0)));
        assert_eq!(write_geometry(&g), "POINT(30 10)");
    }
    #[test]
    fn polygon_with_hole_roundtrip() {
        let s = "POLYGON((35 10,45 45,15 40,10 20,35 10),(20 30,35 35,30 20,20 30))";
        let g = read_geometry(s).unwrap();
        match &g.geom {
            geo_types::Geometry::Polygon(p) => assert_eq!(p.interiors().len(), 1),
            _ => panic!(),
        }
        assert_eq!(read_geometry(&write_geometry(&g)).unwrap(), g);
    }
    #[test]
    fn collection_and_multi() {
        for s in [
            "MULTIPOINT((10 40),(40 30))",
            "MULTILINESTRING((10 10,20 20,10 40),(40 40,30 30,40 20,30 10))",
            "GEOMETRYCOLLECTION(POINT(4 6),LINESTRING(4 6,7 10))",
        ] {
            let g = read_geometry(s).unwrap();
            assert_eq!(read_geometry(&write_geometry(&g)).unwrap(), g);
        }
    }
    #[test]
    fn invalid() {
        assert!(read_geometry("POINT(").is_err());
    }
}
