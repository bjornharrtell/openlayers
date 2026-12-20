//! Mapbox Vector Tile reader. The protobuf schema (vector_tile.proto,
//! spec v2.1) is hand-written as prost structs, so no protoc is needed.
use crate::{Error, Result};
use geo_types::*;
use ol_geom::{feature::Id, Feature, Geometry as OlGeom};
use prost::Message;
use serde_json::{json, Value as J};

#[derive(Clone, PartialEq, Message)]
pub struct Tile {
    #[prost(message, repeated, tag = "3")]
    pub layers: Vec<Layer>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Layer {
    #[prost(uint32, required, tag = "15")]
    pub version: u32,
    #[prost(string, required, tag = "1")]
    pub name: String,
    #[prost(message, repeated, tag = "2")]
    pub features: Vec<RawFeature>,
    #[prost(string, repeated, tag = "3")]
    pub keys: Vec<String>,
    #[prost(message, repeated, tag = "4")]
    pub values: Vec<Value>,
    #[prost(uint32, optional, tag = "5")]
    pub extent: Option<u32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct RawFeature {
    #[prost(uint64, optional, tag = "1")]
    pub id: Option<u64>,
    #[prost(uint32, repeated, packed = "true", tag = "2")]
    pub tags: Vec<u32>,
    #[prost(int32, optional, tag = "3")]
    pub r#type: Option<i32>,
    #[prost(uint32, repeated, packed = "true", tag = "4")]
    pub geometry: Vec<u32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Value {
    #[prost(string, optional, tag = "1")]
    pub string_value: Option<String>,
    #[prost(float, optional, tag = "2")]
    pub float_value: Option<f32>,
    #[prost(double, optional, tag = "3")]
    pub double_value: Option<f64>,
    #[prost(int64, optional, tag = "4")]
    pub int_value: Option<i64>,
    #[prost(uint64, optional, tag = "5")]
    pub uint_value: Option<u64>,
    #[prost(sint64, optional, tag = "6")]
    pub sint_value: Option<i64>,
    #[prost(bool, optional, tag = "7")]
    pub bool_value: Option<bool>,
}

impl Value {
    pub fn to_json(&self) -> J {
        if let Some(s) = &self.string_value {
            json!(s)
        } else if let Some(v) = self.float_value {
            json!(v)
        } else if let Some(v) = self.double_value {
            json!(v)
        } else if let Some(v) = self.int_value {
            json!(v)
        } else if let Some(v) = self.uint_value {
            json!(v)
        } else if let Some(v) = self.sint_value {
            json!(v)
        } else if let Some(v) = self.bool_value {
            json!(v)
        } else {
            J::Null
        }
    }
}

/// A decoded layer; coordinates are in tile units (0..extent, y down).
#[derive(Clone, Debug, PartialEq)]
pub struct LayerData {
    pub name: String,
    pub extent: u32,
    pub features: Vec<Feature>,
}

const POINT: i32 = 1;
const LINESTRING: i32 = 2;
const POLYGON: i32 = 3;

fn zigzag(v: u32) -> i32 {
    ((v >> 1) as i32) ^ -((v & 1) as i32)
}

/// Decode geometry commands into parts (each a list of vertices; polygon
/// rings are closed).
pub fn decode_commands(cmds: &[u32]) -> Result<Vec<Vec<Coord<f64>>>> {
    let (mut x, mut y) = (0i32, 0i32);
    let mut parts: Vec<Vec<Coord<f64>>> = Vec::new();
    let mut i = 0;
    while i < cmds.len() {
        let c = cmds[i];
        i += 1;
        let (id, count) = (c & 7, (c >> 3) as usize);
        match id {
            1 | 2 => {
                for _ in 0..count {
                    if i + 2 > cmds.len() {
                        return Err(Error("truncated geometry".into()));
                    }
                    x = x.wrapping_add(zigzag(cmds[i]));
                    y = y.wrapping_add(zigzag(cmds[i + 1]));
                    i += 2;
                    let p = Coord {
                        x: x as f64,
                        y: y as f64,
                    };
                    if id == 1 {
                        parts.push(vec![p]);
                    } else {
                        parts
                            .last_mut()
                            .ok_or_else(|| Error("LineTo before MoveTo".into()))?
                            .push(p);
                    }
                }
            }
            7 => {
                let r = parts
                    .last_mut()
                    .ok_or_else(|| Error("ClosePath before MoveTo".into()))?;
                let first = r[0];
                r.push(first);
            }
            _ => return Err(Error(format!("bad command {id}"))),
        }
    }
    Ok(parts)
}

/// Shoelace sum; positive means exterior ring in MVT's y-down space.
fn ring_area(r: &[Coord<f64>]) -> f64 {
    r.windows(2)
        .map(|w| w[0].x * w[1].y - w[1].x * w[0].y)
        .sum::<f64>()
        / 2.0
}

fn build(ty: i32, parts: Vec<Vec<Coord<f64>>>) -> Option<Geometry<f64>> {
    if parts.is_empty() {
        return None;
    }
    Some(match ty {
        POINT => {
            let pts: Vec<Point<f64>> = parts.into_iter().flatten().map(Point).collect();
            if pts.len() == 1 {
                Geometry::Point(pts[0])
            } else {
                Geometry::MultiPoint(MultiPoint(pts))
            }
        }
        LINESTRING => {
            let mut ls: Vec<LineString<f64>> = parts.into_iter().map(LineString).collect();
            if ls.len() == 1 {
                Geometry::LineString(ls.remove(0))
            } else {
                Geometry::MultiLineString(MultiLineString(ls))
            }
        }
        POLYGON => {
            let mut polys: Vec<(LineString<f64>, Vec<LineString<f64>>)> = Vec::new();
            for r in parts {
                let a = ring_area(&r);
                if a > 0.0 || polys.is_empty() {
                    polys.push((LineString(r), vec![]));
                } else if a < 0.0 {
                    polys.last_mut().unwrap().1.push(LineString(r));
                }
            }
            let mut ps: Vec<Polygon<f64>> =
                polys.into_iter().map(|(e, h)| Polygon::new(e, h)).collect();
            if ps.len() == 1 {
                Geometry::Polygon(ps.remove(0))
            } else {
                Geometry::MultiPolygon(MultiPolygon(ps))
            }
        }
        _ => return None,
    })
}

pub fn decode_layer(l: &Layer) -> Result<LayerData> {
    let mut features = Vec::new();
    for f in &l.features {
        let ty = f.r#type.unwrap_or(0);
        let geom = build(ty, decode_commands(&f.geometry)?);
        let mut props = serde_json::Map::new();
        for kv in f.tags.chunks(2) {
            if kv.len() < 2 {
                return Err(Error("odd tag count".into()));
            }
            let k = l
                .keys
                .get(kv[0] as usize)
                .ok_or_else(|| Error("bad key index".into()))?;
            let v = l
                .values
                .get(kv[1] as usize)
                .ok_or_else(|| Error("bad value index".into()))?;
            props.insert(k.clone(), v.to_json());
        }
        features.push(Feature {
            id: f.id.map(|i| Id::Number(i as f64)),
            geometry: geom.map(OlGeom::new),
            properties: props,
        });
    }
    Ok(LayerData {
        name: l.name.clone(),
        extent: l.extent.unwrap_or(4096),
        features,
    })
}

/// Options of `ol/format/MVT.js` that affect decoding.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MvtOptions {
    /// Only these source layers are read (None: all).
    pub layers: Option<Vec<String>>,
    /// Property that receives the source layer name (default `layer`).
    pub layer_name: Option<String>,
    /// Property moved into the feature id (removed from the properties).
    pub id_property: Option<String>,
}

/// Map tile units (0..`units`, y down) to the map `extent` of the tile.
pub fn tile_to_extent(g: &OlGeom, units: f64, extent: [f64; 4]) -> OlGeom {
    let (w, h) = (extent[2] - extent[0], extent[3] - extent[1]);
    g.transform(|c| Coord {
        x: extent[0] + c.x / units * w,
        y: extent[3] - c.y / units * h,
    })
}

/// Decode a tile into features like `MVT#readFeatures`: filtered by
/// `opts.layers`, with the layer name and optional id property applied.
/// With `extent` (the tile's map extent) coordinates are converted to map
/// coordinates (y flipped); otherwise they stay in tile units. Features
/// without a geometry are skipped.
pub fn read_features(
    bytes: &[u8],
    opts: &MvtOptions,
    extent: Option<[f64; 4]>,
) -> Result<Vec<Feature>> {
    let t = Tile::decode(bytes).map_err(|e| Error(e.to_string()))?;
    let name_key = opts.layer_name.as_deref().unwrap_or("layer");
    let mut out = Vec::new();
    for l in &t.layers {
        if let Some(only) = &opts.layers {
            if !only.contains(&l.name) {
                continue;
            }
        }
        let ld = decode_layer(l)?;
        for mut f in ld.features {
            let Some(g) = f.geometry.take() else { continue };
            f.geometry = Some(match extent {
                Some(e) => tile_to_extent(&g, ld.extent as f64, e),
                None => g,
            });
            if let Some(p) = &opts.id_property {
                f.id = match f.properties.remove(p) {
                    Some(J::String(s)) => Some(Id::String(s)),
                    Some(v) => v.as_f64().map(Id::Number),
                    None => None,
                };
            }
            f.properties.insert(name_key.to_string(), json!(l.name));
            out.push(f);
        }
    }
    Ok(out)
}

/// Decode a whole tile.
pub fn read_tile(bytes: &[u8]) -> Result<Vec<LayerData>> {
    let t = Tile::decode(bytes).map_err(|e| Error(e.to_string()))?;
    t.layers.iter().map(decode_layer).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hand-assembled tile: layer "poi", one POINT feature id 1 at (25,17), k=v.
    const FIXTURE: [u8; 35] = [
        0x1a, 0x21, 0x78, 0x02, 0x0a, 0x03, b'p', b'o', b'i', 0x12, 0x0d, 0x08, 0x01, 0x12, 0x02,
        0x00, 0x00, 0x18, 0x01, 0x22, 0x03, 0x09, 0x32, 0x22, 0x1a, 0x01, b'k', 0x22, 0x03, 0x0a,
        0x01, b'v', 0x28, 0x80, 0x20,
    ];

    #[test]
    fn real_bytes() {
        let layers = read_tile(&FIXTURE).unwrap();
        assert_eq!(layers.len(), 1);
        let l = &layers[0];
        assert_eq!((l.name.as_str(), l.extent), ("poi", 4096));
        let f = &l.features[0];
        assert_eq!(f.id, Some(Id::Number(1.0)));
        assert_eq!(f.get("k"), Some(&json!("v")));
        assert_eq!(
            f.geometry.as_ref().unwrap().geom,
            Geometry::Point(Point::new(25.0, 17.0))
        );
    }

    #[test]
    fn read_features_options() {
        let mut two = FIXTURE.to_vec();
        let mut other = FIXTURE;
        other[6..9].copy_from_slice(b"abc");
        two.extend_from_slice(&other);
        let ext = [0.0, 0.0, 4096.0, 4096.0];
        let all = read_features(&two, &MvtOptions::default(), Some(ext)).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].get("layer"), Some(&json!("poi")));
        assert_eq!(all[1].get("layer"), Some(&json!("abc")));
        // y is flipped into map space.
        assert_eq!(
            all[0].geometry.as_ref().unwrap().geom,
            Geometry::Point(Point::new(25.0, 4096.0 - 17.0))
        );
        let o = MvtOptions {
            layers: Some(vec!["abc".into()]),
            layer_name: Some("src".into()),
            id_property: Some("k".into()),
        };
        let f = read_features(&two, &o, None).unwrap();
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].get("src"), Some(&json!("abc")));
        assert_eq!(f[0].id, Some(Id::String("v".into())));
        assert!(f[0].get("k").is_none());
        assert_eq!(
            f[0].geometry.as_ref().unwrap().geom,
            Geometry::Point(Point::new(25.0, 17.0))
        );
    }

    fn z(v: i32) -> u32 {
        ((v << 1) ^ (v >> 31)) as u32
    }

    #[test]
    fn polygon_rings_and_holes() {
        let cmds = vec![
            9,
            z(0),
            z(0),
            26,
            z(10),
            z(0),
            z(0),
            z(10),
            z(-10),
            z(0),
            15,
            9,
            z(2),
            z(-8),
            26,
            z(0),
            z(2),
            z(2),
            z(0),
            z(0),
            z(-2),
            15,
            9,
            z(16),
            z(-2),
            26,
            z(5),
            z(0),
            z(0),
            z(5),
            z(-5),
            z(0),
            15,
        ];
        let parts = decode_commands(&cmds).unwrap();
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0].first(), parts[0].last());
        match build(POLYGON, parts).unwrap() {
            Geometry::MultiPolygon(m) => {
                assert_eq!(m.0.len(), 2);
                assert_eq!(m.0[0].interiors().len(), 1);
                assert_eq!(m.0[1].interiors().len(), 0);
            }
            g => panic!("{g:?}"),
        }
    }

    #[test]
    fn line_and_multipoint() {
        let l = decode_commands(&[9, z(2), z(2), 18, z(3), z(2), z(0), z(4)]).unwrap();
        assert_eq!(
            l[0],
            vec![
                Coord { x: 2.0, y: 2.0 },
                Coord { x: 5.0, y: 4.0 },
                Coord { x: 5.0, y: 8.0 }
            ]
        );
        let m = build(
            POINT,
            decode_commands(&[17, z(1), z(1), z(1), z(1)]).unwrap(),
        )
        .unwrap();
        assert!(
            matches!(m, Geometry::MultiPoint(ref p) if p.0.len() == 2 && p.0[1] == Point::new(2.0, 2.0))
        );
    }

    #[test]
    fn empty_tile_and_errors() {
        let t = Tile {
            layers: vec![Layer {
                version: 2,
                name: "a".into(),
                features: vec![],
                keys: vec![],
                values: vec![],
                extent: None,
            }],
        };
        let l = read_tile(&t.encode_to_vec()).unwrap();
        assert_eq!(l[0].extent, 4096);
        assert!(decode_commands(&[10, 1]).is_err());
        assert!(read_tile(&[0x1a, 0xff]).is_err());
    }
}
