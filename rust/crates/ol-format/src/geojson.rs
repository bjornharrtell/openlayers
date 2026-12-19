//! GeoJSON read/write on top of the `geojson` crate.
use crate::{Error, Result};
use ::geojson::{feature::Id as GId, GeoJson};
use ol_geom::{feature::Id, Feature, Geometry};

fn geom_in(g: &::geojson::Geometry) -> Result<Geometry> {
    let has_z =
        matches!(&g.value, ::geojson::GeometryValue::Point { coordinates: p } if p.len() > 2);
    let gt = geo_types::Geometry::<f64>::try_from(&g.value).map_err(|e| Error(e.to_string()))?;
    let layout = if has_z {
        ol_geom::Layout::XYZ
    } else {
        ol_geom::Layout::XY
    };
    Ok(Geometry::with_layout(gt, layout))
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

fn geom_out(g: &Geometry) -> ::geojson::Geometry {
    ::geojson::Geometry::new(::geojson::GeometryValue::from(&g.geom))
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
        assert!(read_features("{nope").is_err());
    }
}
