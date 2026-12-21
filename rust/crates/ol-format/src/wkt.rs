//! WKT read/write preserving Z/M layouts and extra coordinate values.
use crate::{Error, Result};
use ::wkt::{ToWkt, TryFromWkt};
use ol_geom::{Geometry, Layout};

fn detect_wkt_flags(w: &::wkt::Wkt<f64>) -> (bool, bool) {
    use ::wkt::Wkt as W;
    let check_coord = |c: &::wkt::types::Coord<f64>| (c.z.is_some(), c.m.is_some());
    let fold_flags = |acc: (bool, bool), x: (bool, bool)| (acc.0 || x.0, acc.1 || x.1);
    match w {
        W::Point(p) => p.coord().map(check_coord).unwrap_or((false, false)),
        W::LineString(l) => l
            .coords()
            .iter()
            .map(check_coord)
            .fold((false, false), fold_flags),
        W::Polygon(p) => p
            .rings()
            .iter()
            .flat_map(|r| r.coords().iter())
            .map(check_coord)
            .fold((false, false), fold_flags),
        W::MultiPoint(mp) => mp
            .points()
            .iter()
            .filter_map(|p| p.coord())
            .map(check_coord)
            .fold((false, false), fold_flags),
        W::MultiLineString(mls) => mls
            .line_strings()
            .iter()
            .flat_map(|l| l.coords().iter())
            .map(check_coord)
            .fold((false, false), fold_flags),
        W::MultiPolygon(mp) => mp
            .polygons()
            .iter()
            .flat_map(|p| p.rings().iter())
            .flat_map(|r| r.coords().iter())
            .map(check_coord)
            .fold((false, false), fold_flags),
        W::GeometryCollection(gc) => gc
            .geometries()
            .iter()
            .map(detect_wkt_flags)
            .fold((false, false), fold_flags),
    }
}

fn push_wkt_extra(c: &::wkt::types::Coord<f64>, layout: Layout, out: &mut Vec<f64>) {
    match layout {
        Layout::XY => {}
        Layout::XYZ => out.push(c.z.unwrap_or(0.0)),
        Layout::XYM => out.push(c.m.unwrap_or(0.0)),
        Layout::XYZM => {
            out.push(c.z.unwrap_or(0.0));
            out.push(c.m.unwrap_or(0.0));
        }
    }
}

fn collect_wkt_extra(w: &::wkt::Wkt<f64>, layout: Layout, out: &mut Vec<f64>) {
    use ::wkt::Wkt as W;
    if layout == Layout::XY {
        return;
    }
    match w {
        W::Point(p) => {
            if let Some(c) = p.coord() {
                push_wkt_extra(c, layout, out);
            }
        }
        W::LineString(l) => {
            for c in l.coords() {
                push_wkt_extra(c, layout, out);
            }
        }
        W::Polygon(p) => {
            for r in p.rings() {
                for c in r.coords() {
                    push_wkt_extra(c, layout, out);
                }
            }
        }
        W::MultiPoint(mp) => {
            for p in mp.points() {
                if let Some(c) = p.coord() {
                    push_wkt_extra(c, layout, out);
                }
            }
        }
        W::MultiLineString(mls) => {
            for l in mls.line_strings() {
                for c in l.coords() {
                    push_wkt_extra(c, layout, out);
                }
            }
        }
        W::MultiPolygon(mp) => {
            for p in mp.polygons() {
                for r in p.rings() {
                    for c in r.coords() {
                        push_wkt_extra(c, layout, out);
                    }
                }
            }
        }
        W::GeometryCollection(gc) => {
            for sub in gc.geometries() {
                collect_wkt_extra(sub, layout, out);
            }
        }
    }
}

pub fn read_geometry(s: &str) -> Result<Geometry> {
    let s = s.trim();
    let parsed: ::wkt::Wkt<f64> = s.parse().map_err(|e| Error(format!("{e}")))?;
    let (has_z, has_m) = detect_wkt_flags(&parsed);
    let layout = match (has_z, has_m) {
        (true, true) => Layout::XYZM,
        (true, false) => Layout::XYZ,
        (false, true) => Layout::XYM,
        (false, false) => Layout::XY,
    };
    let g = geo_types::Geometry::<f64>::try_from_wkt_str(s).map_err(|e| Error(e.to_string()))?;
    let mut extra = Vec::new();
    collect_wkt_extra(&parsed, layout, &mut extra);
    Ok(Geometry::with_layout_and_extra(g, layout, extra))
}

fn fmt_coord(c: geo_types::Coord<f64>, g: &Geometry, idx: &mut usize) -> String {
    let es = g.layout.extra_stride();
    let mut s = format!("{} {}", c.x, c.y);
    if es > 0 {
        let start = *idx * es;
        for i in 0..es {
            let v = g.extra.get(start + i).copied().unwrap_or(0.0);
            s.push(' ');
            s.push_str(&v.to_string());
        }
    }
    *idx += 1;
    s
}

fn layout_tag(layout: Layout) -> &'static str {
    match layout {
        Layout::XY => "",
        Layout::XYZ => " Z ",
        Layout::XYM => " M ",
        Layout::XYZM => " ZM ",
    }
}

fn fmt_geom(gt: &geo_types::Geometry<f64>, g: &Geometry, idx: &mut usize) -> String {
    use geo_types::Geometry as G;
    let tag = layout_tag(g.layout);
    let ring = |l: &geo_types::LineString<f64>, idx: &mut usize| -> String {
        let pts: Vec<String> = l.0.iter().map(|c| fmt_coord(*c, g, idx)).collect();
        format!("({})", pts.join(","))
    };
    let poly = |p: &geo_types::Polygon<f64>, idx: &mut usize| -> String {
        let mut rings = vec![ring(p.exterior(), idx)];
        rings.extend(p.interiors().iter().map(|r| ring(r, idx)));
        format!("({})", rings.join(","))
    };
    match gt {
        G::Point(p) => format!("POINT{tag}({})", fmt_coord(p.0, g, idx)),
        G::LineString(l) => format!("LINESTRING{tag}{}", ring(l, idx)),
        G::Polygon(p) => format!("POLYGON{tag}{}", poly(p, idx)),
        G::MultiPoint(m) => {
            let pts: Vec<String> =
                m.0.iter()
                    .map(|p| format!("({})", fmt_coord(p.0, g, idx)))
                    .collect();
            format!("MULTIPOINT{tag}({})", pts.join(","))
        }
        G::MultiLineString(m) => {
            let ls: Vec<String> = m.0.iter().map(|l| ring(l, idx)).collect();
            format!("MULTILINESTRING{tag}({})", ls.join(","))
        }
        G::MultiPolygon(m) => {
            let ps: Vec<String> = m.0.iter().map(|p| poly(p, idx)).collect();
            format!("MULTIPOLYGON{tag}({})", ps.join(","))
        }
        G::GeometryCollection(c) => {
            let gs: Vec<String> = c.0.iter().map(|sub| fmt_geom(sub, g, idx)).collect();
            format!("GEOMETRYCOLLECTION{tag}({})", gs.join(","))
        }
        _ => gt.wkt_string(),
    }
}

pub fn write_geometry(g: &Geometry) -> String {
    if g.layout == Layout::XY || g.extra.is_empty() {
        return g.geom.wkt_string();
    }
    let mut idx = 0usize;
    fmt_geom(&g.geom, g, &mut idx)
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
    #[test]
    fn zm_layouts_roundtrip() {
        for (s, layout, flat) in [
            ("POINT Z (1 2 3)", Layout::XYZ, vec![1.0, 2.0, 3.0]),
            ("POINT M (1 2 4)", Layout::XYM, vec![1.0, 2.0, 4.0]),
            ("POINT ZM (1 2 3 4)", Layout::XYZM, vec![1.0, 2.0, 3.0, 4.0]),
            (
                "MULTIPOINT Z ((1 2 3),(4 5 6))",
                Layout::XYZ,
                vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
            ),
        ] {
            let g = read_geometry(s).unwrap();
            assert_eq!(g.layout, layout, "for {s}");
            assert_eq!(g.flat_coordinates(), flat, "for {s}");
            let again = read_geometry(&write_geometry(&g)).unwrap();
            assert_eq!(again, g, "roundtrip for {s}");
        }
    }
}
