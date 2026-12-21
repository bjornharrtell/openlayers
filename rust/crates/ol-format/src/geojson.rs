//! GeoJSON read/write on top of the `geojson` crate.
use crate::{Error, Result};
use ::geojson::{feature::Id as GId, GeoJson};
use ol_geom::{feature::Id, Feature, Geometry};

fn max_pos_len(v: &::geojson::GeometryValue) -> usize {
    use ::geojson::GeometryValue as GV;
    match v {
        GV::Point { coordinates: p } => p.len(),
        GV::MultiPoint { coordinates: ps } => ps.iter().map(|p| p.len()).max().unwrap_or(0),
        GV::LineString { coordinates: ls } => ls.iter().map(|p| p.len()).max().unwrap_or(0),
        GV::MultiLineString { coordinates: mls } => mls
            .iter()
            .flat_map(|ls| ls.iter())
            .map(|p| p.len())
            .max()
            .unwrap_or(0),
        GV::Polygon { coordinates: rings } => rings
            .iter()
            .flat_map(|r| r.iter())
            .map(|p| p.len())
            .max()
            .unwrap_or(0),
        GV::MultiPolygon { coordinates: mp } => mp
            .iter()
            .flat_map(|rings| rings.iter())
            .flat_map(|r| r.iter())
            .map(|p| p.len())
            .max()
            .unwrap_or(0),
        GV::GeometryCollection { geometries } => geometries
            .iter()
            .map(|g| max_pos_len(&g.value))
            .max()
            .unwrap_or(0),
    }
}

fn push_extra(p: &::geojson::Position, extra_stride: usize, out: &mut Vec<f64>) {
    for i in 0..extra_stride {
        let idx = 2 + i;
        out.push(if idx < p.len() { p[idx] } else { 0.0 });
    }
}

fn collect_extra(v: &::geojson::GeometryValue, extra_stride: usize, out: &mut Vec<f64>) {
    use ::geojson::GeometryValue as GV;
    if extra_stride == 0 {
        return;
    }
    match v {
        GV::Point { coordinates: p } => push_extra(p, extra_stride, out),
        GV::MultiPoint { coordinates: ps } | GV::LineString { coordinates: ps } => {
            for p in ps {
                push_extra(p, extra_stride, out);
            }
        }
        GV::MultiLineString { coordinates: mls } | GV::Polygon { coordinates: mls } => {
            for ls in mls {
                for p in ls {
                    push_extra(p, extra_stride, out);
                }
            }
        }
        GV::MultiPolygon { coordinates: mp } => {
            for rings in mp {
                for r in rings {
                    for p in r {
                        push_extra(p, extra_stride, out);
                    }
                }
            }
        }
        GV::GeometryCollection { geometries } => {
            for g in geometries {
                collect_extra(&g.value, extra_stride, out);
            }
        }
    }
}

fn geom_in(g: &::geojson::Geometry) -> Result<Geometry> {
    let dim = max_pos_len(&g.value);
    let layout = if dim >= 4 {
        ol_geom::Layout::XYZM
    } else if dim == 3 {
        ol_geom::Layout::XYZ
    } else {
        ol_geom::Layout::XY
    };
    let gt = geo_types::Geometry::<f64>::try_from(&g.value).map_err(|e| Error(e.to_string()))?;
    let mut extra = Vec::new();
    collect_extra(&g.value, layout.extra_stride(), &mut extra);
    Ok(Geometry::with_layout_and_extra(gt, layout, extra))
}

fn feature_in(f: ::geojson::Feature) -> Result<Feature> {
    Ok(Feature {
        id: f.id.map(|i| match i {
            GId::String(s) => Id::String(s),
            GId::Number(n) => Id::Number(n.as_f64().unwrap_or(f64::NAN)),
        }),
        geometry: f.geometry.as_ref().map(geom_in).transpose()?,
        properties: f.properties.unwrap_or_default(),
    })
}

/// Read a FeatureCollection, Feature or bare geometry into features.
pub fn read_features(s: &str) -> Result<Vec<Feature>> {
    match s.parse::<GeoJson>().map_err(|e| Error(e.to_string()))? {
        GeoJson::FeatureCollection(c) => c.features.into_iter().map(feature_in).collect(),
        GeoJson::Feature(f) => Ok(vec![feature_in(f)?]),
        GeoJson::Geometry(g) => Ok(vec![Feature::with_geometry(geom_in(&g)?)]),
    }
}

pub fn read_geometry(s: &str) -> Result<Geometry> {
    match s.parse::<GeoJson>().map_err(|e| Error(e.to_string()))? {
        GeoJson::Geometry(g) => geom_in(&g),
        _ => Err(Error("not a geometry".into())),
    }
}

fn pos_out(c: geo_types::Coord<f64>, g: &Geometry, idx: &mut usize) -> ::geojson::Position {
    let mut p = vec![c.x, c.y];
    let es = g.layout.extra_stride();
    if es > 0 {
        let start = *idx * es;
        if let Some(slice) = g.extra.get(start..start + es) {
            p.extend_from_slice(slice);
        } else {
            p.resize(2 + es, 0.0);
        }
    }
    *idx += 1;
    p.into()
}

fn gv_out(
    gt: &geo_types::Geometry<f64>,
    g: &Geometry,
    idx: &mut usize,
) -> ::geojson::GeometryValue {
    use ::geojson::GeometryValue as GV;
    use geo_types::Geometry as G;
    let ring_out = |l: &geo_types::LineString<f64>, idx: &mut usize| -> Vec<::geojson::Position> {
        l.0.iter().map(|c| pos_out(*c, g, idx)).collect()
    };
    let poly_out =
        |p: &geo_types::Polygon<f64>, idx: &mut usize| -> Vec<Vec<::geojson::Position>> {
            std::iter::once(ring_out(p.exterior(), idx))
                .chain(p.interiors().iter().map(|r| ring_out(r, idx)))
                .collect()
        };
    match gt {
        G::Point(p) => GV::Point {
            coordinates: pos_out(p.0, g, idx),
        },
        G::MultiPoint(m) => GV::MultiPoint {
            coordinates: m.0.iter().map(|p| pos_out(p.0, g, idx)).collect(),
        },
        G::LineString(l) => GV::LineString {
            coordinates: ring_out(l, idx),
        },
        G::MultiLineString(m) => GV::MultiLineString {
            coordinates: m.0.iter().map(|l| ring_out(l, idx)).collect(),
        },
        G::Polygon(p) => GV::Polygon {
            coordinates: poly_out(p, idx),
        },
        G::MultiPolygon(m) => GV::MultiPolygon {
            coordinates: m.0.iter().map(|p| poly_out(p, idx)).collect(),
        },
        G::GeometryCollection(c) => GV::GeometryCollection {
            geometries: c
                .0
                .iter()
                .map(|sub| ::geojson::Geometry::new(gv_out(sub, g, idx)))
                .collect(),
        },
        G::Line(l) => GV::LineString {
            coordinates: vec![pos_out(l.start, g, idx), pos_out(l.end, g, idx)],
        },
        G::Rect(r) => GV::Polygon {
            coordinates: poly_out(&r.to_polygon(), idx),
        },
        G::Triangle(t) => GV::Polygon {
            coordinates: poly_out(&t.to_polygon(), idx),
        },
    }
}

fn geom_out(g: &Geometry) -> ::geojson::Geometry {
    if g.layout.extra_stride() == 0 || g.extra.is_empty() {
        return ::geojson::Geometry::new(::geojson::GeometryValue::from(&g.geom));
    }
    let mut idx = 0usize;
    ::geojson::Geometry::new(gv_out(&g.geom, g, &mut idx))
}

pub fn feature_to_geojson(f: &Feature) -> ::geojson::Feature {
    ::geojson::Feature {
        bbox: None,
        geometry: f.geometry.as_ref().map(geom_out),
        id: f.id.as_ref().map(|i| match i {
            Id::String(s) => GId::String(s.clone()),
            Id::Number(n) => {
                GId::Number(serde_json::Number::from_f64(*n).unwrap_or_else(|| 0.into()))
            }
        }),
        properties: Some(f.properties.clone()),
        foreign_members: None,
    }
}

pub fn write_features(fs: &[Feature]) -> String {
    let c = ::geojson::FeatureCollection {
        bbox: None,
        features: fs.iter().map(feature_to_geojson).collect(),
        foreign_members: None,
    };
    GeoJson::FeatureCollection(c).to_string()
}

pub fn write_geometry(g: &Geometry) -> String {
    GeoJson::Geometry(geom_out(g)).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use geo_types::Geometry as G;

    const FC: &str = r#"{"type":"FeatureCollection","features":[
      {"type":"Feature","id":"a","geometry":{"type":"Point","coordinates":[1,2]},"properties":{"name":"x","n":3}},
      {"type":"Feature","id":7,"geometry":{"type":"LineString","coordinates":[[0,0],[1,1]]},"properties":null},
      {"type":"Feature","geometry":null,"properties":{}}]}"#;

    #[test]
    fn reads_collection() {
        let fs = read_features(FC).unwrap();
        assert_eq!(fs.len(), 3);
        assert_eq!(fs[0].id, Some(Id::String("a".into())));
        assert_eq!(fs[0].get("name"), Some(&serde_json::json!("x")));
        assert_eq!(fs[1].id, Some(Id::Number(7.0)));
        assert!(matches!(
            fs[1].geometry.as_ref().unwrap().geom,
            G::LineString(_)
        ));
        assert!(fs[2].geometry.is_none());
    }

    #[test]
    fn roundtrip() {
        let fs = read_features(FC).unwrap();
        let again = read_features(&write_features(&fs)).unwrap();
        assert_eq!(fs, again);
    }

    #[test]
    fn polygon_with_hole() {
        let g = read_geometry(r#"{"type":"Polygon","coordinates":[[[0,0],[10,0],[10,10],[0,0]],[[1,1],[2,1],[2,2],[1,1]]]}"#).unwrap();
        match &g.geom {
            G::Polygon(p) => assert_eq!(p.interiors().len(), 1),
            _ => panic!(),
        }
        assert_eq!(read_geometry(&write_geometry(&g)).unwrap(), g);
    }

    #[test]
    fn bare_feature_and_errors() {
        let fs = read_features(r#"{"type":"Feature","geometry":{"type":"Point","coordinates":[1,2,3]},"properties":{}}"#).unwrap();
        assert_eq!(
            fs[0].geometry.as_ref().unwrap().layout,
            ol_geom::Layout::XYZ
        );
        assert_eq!(
            fs[0].geometry.as_ref().unwrap().flat_coordinates(),
            vec![1.0, 2.0, 3.0]
        );
        let written = write_geometry(fs[0].geometry.as_ref().unwrap());
        assert!(written.contains("[1.0,2.0,3.0]") || written.contains("[1,2,3]"));
        assert!(read_features("{nope").is_err());
    }
    #[test]
    fn zm_roundtrip() {
        let g =
            read_geometry(r#"{"type":"LineString","coordinates":[[1,2,3,4],[5,6,7,8]]}"#).unwrap();
        assert_eq!(g.layout, ol_geom::Layout::XYZM);
        assert_eq!(g.extra, vec![3.0, 4.0, 7.0, 8.0]);
        let again = read_geometry(&write_geometry(&g)).unwrap();
        assert_eq!(again, g);
    }
}
