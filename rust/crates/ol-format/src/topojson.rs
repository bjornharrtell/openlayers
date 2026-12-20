//! TopoJSON read (`ol/format/TopoJSON`): Topology with optional transform,
//! delta-encoded arcs, reversed arcs, and the standard geometry objects.
use crate::{Error, Result};
use ol_geom::feature::Id;
use ol_geom::geo_types::{
    Coord, Geometry as G, LineString, MultiLineString, MultiPoint, MultiPolygon, Point, Polygon,
};
use ol_geom::{Feature, Geometry};
use serde_json::Value;

#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Property name that receives the name of the `objects` member.
    pub layer_name: Option<String>,
    /// Only read these `objects` members.
    pub layers: Option<Vec<String>>,
}

type Arc = Vec<Coord<f64>>;

fn num(v: &Value) -> Result<f64> {
    v.as_f64()
        .ok_or_else(|| Error("TopoJSON: expected a number".into()))
}

fn pair(v: &Value) -> Result<[f64; 2]> {
    let a = v.as_array().filter(|a| a.len() >= 2);
    let a = a.ok_or_else(|| Error("TopoJSON: expected a position".into()))?;
    Ok([num(&a[0])?, num(&a[1])?])
}

fn pair_opt(v: Option<&Value>, default: [f64; 2]) -> Result<[f64; 2]> {
    v.map_or(Ok(default), pair)
}

struct Ctx {
    arcs: Vec<Arc>,
    scale: [f64; 2],
    translate: [f64; 2],
    transformed: bool,
}

impl Ctx {
    fn vertex(&self, p: [f64; 2]) -> Coord<f64> {
        if self.transformed {
            Coord {
                x: p[0] * self.scale[0] + self.translate[0],
                y: p[1] * self.scale[1] + self.translate[1],
            }
        } else {
            Coord { x: p[0], y: p[1] }
        }
    }
    /// Arcs are delta encoded only when a transform is present.
    fn read_arcs(v: &Value, c: &Ctx) -> Result<Vec<Arc>> {
        let arr = v
            .as_array()
            .ok_or_else(|| Error("TopoJSON: arcs must be an array".into()))?;
        arr.iter()
            .map(|arc| {
                let pts = arc
                    .as_array()
                    .ok_or_else(|| Error("TopoJSON: arc must be an array".into()))?;
                let (mut x, mut y) = (0.0, 0.0);
                pts.iter()
                    .map(|p| {
                        let mut p = pair(p)?;
                        if c.transformed {
                            x += p[0];
                            y += p[1];
                            p = [x, y];
                        }
                        Ok(c.vertex(p))
                    })
                    .collect()
            })
            .collect()
    }
    /// Stitch arc indices (negative = reversed, `!i`) into one line, dropping
    /// the repeated joint vertex.
    fn concat(&self, idx: &Value) -> Result<Vec<Coord<f64>>> {
        let idx = idx
            .as_array()
            .ok_or_else(|| Error("TopoJSON: arc indices must be an array".into()))?;
        let mut out: Vec<Coord<f64>> = Vec::new();
        for (n, i) in idx.iter().enumerate() {
            let i = i
                .as_i64()
                .ok_or_else(|| Error("TopoJSON: arc index must be an integer".into()))?;
            let (k, rev) = if i < 0 { (!i, true) } else { (i, false) };
            let arc = self
                .arcs
                .get(k as usize)
                .ok_or_else(|| Error(format!("TopoJSON: arc index {i} out of range")))?;
            if n > 0 {
                out.pop();
            }
            if rev {
                out.extend(arc.iter().rev());
            } else {
                out.extend(arc.iter());
            }
        }
        Ok(out)
    }
    fn rings(&self, v: &Value) -> Result<Vec<LineString<f64>>> {
        v.as_array()
            .ok_or_else(|| Error("TopoJSON: rings must be an array".into()))?
            .iter()
            .map(|r| self.concat(r).map(LineString::new))
            .collect()
    }
    fn polygon(&self, v: &Value) -> Result<Polygon<f64>> {
        let mut rings = self.rings(v)?;
        if rings.is_empty() {
            return Ok(Polygon::new(LineString::new(vec![]), vec![]));
        }
        let ext = rings.remove(0);
        Ok(Polygon::new(ext, rings))
    }
    fn geometry(&self, o: &Value) -> Result<Option<Geometry>> {
        let Some(t) = o.get("type").and_then(Value::as_str) else {
            return Ok(None);
        };
        let field = |k: &str| {
            o.get(k)
                .ok_or_else(|| Error(format!("TopoJSON: {t} without {k}")))
        };
        let g = match t {
            "Point" => G::Point(Point(self.vertex(pair(field("coordinates")?)?))),
            "MultiPoint" => {
                let a = field("coordinates")?
                    .as_array()
                    .ok_or_else(|| Error("TopoJSON: bad MultiPoint".into()))?;
                let pts = a
                    .iter()
                    .map(|p| Ok(Point(self.vertex(pair(p)?))))
                    .collect::<Result<Vec<_>>>()?;
                G::MultiPoint(MultiPoint(pts))
            }
            "LineString" => G::LineString(LineString::new(self.concat(field("arcs")?)?)),
            "MultiLineString" => {
                let ls = self.rings(field("arcs")?)?;
                G::MultiLineString(MultiLineString(ls))
            }
            "Polygon" => G::Polygon(self.polygon(field("arcs")?)?),
            "MultiPolygon" => {
                let ps = field("arcs")?
                    .as_array()
                    .ok_or_else(|| Error("TopoJSON: bad MultiPolygon".into()))?
                    .iter()
                    .map(|p| self.polygon(p))
                    .collect::<Result<Vec<_>>>()?;
                G::MultiPolygon(MultiPolygon(ps))
            }
            // A nested collection inside a feature has no single geometry in
            // OpenLayers either (unknown reader); leave it empty.
            _ => return Ok(None),
        };
        Ok(Some(Geometry::new(g)))
    }
    fn feature(&self, o: &Value, layer: Option<(&str, &str)>) -> Result<Feature> {
        let mut f = Feature::new();
        f.geometry = self.geometry(o)?;
        f.id = match o.get("id") {
            Some(Value::String(s)) => Some(Id::String(s.clone())),
            Some(Value::Number(n)) => n.as_f64().map(Id::Number),
            _ => None,
        };
        if let Some(Value::Object(p)) = o.get("properties") {
            f.properties = p.clone();
        }
        if let Some((prop, name)) = layer {
            f.set(prop, Value::String(name.to_string()));
        }
        Ok(f)
    }
}

/// Read all features of a Topology. Non-topology JSON yields no features
/// (as OpenLayers).
pub fn read_features(text: &str, opts: &Options) -> Result<Vec<Feature>> {
    let v: Value = serde_json::from_str(text).map_err(|e| Error(e.to_string()))?;
    if v.get("type").and_then(Value::as_str) != Some("Topology") {
        return Ok(Vec::new());
    }
    let mut ctx = Ctx {
        arcs: Vec::new(),
        scale: [1.0, 1.0],
        translate: [0.0, 0.0],
        transformed: false,
    };
    if let Some(t) = v.get("transform") {
        ctx.scale = pair_opt(t.get("scale"), [1.0, 1.0])?;
        ctx.translate = pair_opt(t.get("translate"), [0.0, 0.0])?;
        ctx.transformed = true;
    }
    if let Some(a) = v.get("arcs") {
        ctx.arcs = Ctx::read_arcs(a, &ctx)?;
    }
    let mut out = Vec::new();
    let Some(objects) = v.get("objects").and_then(Value::as_object) else {
        return Ok(out);
    };
    for (name, obj) in objects {
        if let Some(l) = &opts.layers {
            if !l.iter().any(|n| n == name) {
                continue;
            }
        }
        let layer = opts.layer_name.as_deref().map(|p| (p, name.as_str()));
        if obj.get("type").and_then(Value::as_str) == Some("GeometryCollection") {
            if let Some(gs) = obj.get("geometries").and_then(Value::as_array) {
                for g in gs {
                    out.push(ctx.feature(g, layer)?);
                }
            }
        } else {
            out.push(ctx.feature(obj, layer)?);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Square split in two arcs plus a reversed use, quantized with a
    // transform (the fixture shape of the OpenLayers TopoJSON spec).
    const TOPO: &str = r#"{"type":"Topology","transform":{"scale":[0.5,0.5],"translate":[10,20]},
      "objects":{
        "example":{"type":"GeometryCollection","geometries":[
          {"type":"Point","id":"p","coordinates":[2,2],"properties":{"n":1}},
          {"type":"MultiPoint","coordinates":[[0,0],[4,4]]},
          {"type":"LineString","id":3,"arcs":[0,1]},
          {"type":"Polygon","arcs":[[0,1,~0]]},
          {"type":"Polygon","arcs":[[0,-3]]},
          {"type":"MultiLineString","arcs":[[0],[1]]},
          {"type":"MultiPolygon","arcs":[[[0,1,2]]]},
          {"type":null}]},
        "single":{"type":"LineString","arcs":[-1]}},
      "arcs":[[[0,0],[2,0]],[[2,0],[0,2],[-2,0]],[[0,0],[0,2]]]}"#;

    fn tweak() -> String {
        // `~0` is not JSON; the spec writes it as -1.
        TOPO.replace("~0", "-1")
    }

    fn coords(f: &Feature) -> Vec<(f64, f64)> {
        match &f.geometry.as_ref().unwrap().geom {
            G::LineString(l) => l.0.iter().map(|c| (c.x, c.y)).collect(),
            G::Polygon(p) => p.exterior().0.iter().map(|c| (c.x, c.y)).collect(),
            g => panic!("{g:?}"),
        }
    }

    #[test]
    fn reads_all_objects_with_transform() {
        let fs = read_features(&tweak(), &Options::default()).unwrap();
        assert_eq!(fs.len(), 9);
        assert_eq!(fs[0].id, Some(Id::String("p".into())));
        assert_eq!(fs[0].get("n"), Some(&serde_json::json!(1)));
        assert_eq!(
            fs[0].geometry.as_ref().unwrap().geom,
            G::Point(Point::new(11.0, 21.0))
        );
        let G::MultiPoint(m) = &fs[1].geometry.as_ref().unwrap().geom else {
            panic!()
        };
        assert_eq!(m.0[1], Point::new(12.0, 22.0));
        // arcs 0 + 1 stitched: joint vertex (11,20) once
        assert_eq!(fs[2].id, Some(Id::Number(3.0)));
        assert_eq!(
            coords(&fs[2]),
            vec![(10.0, 20.0), (11.0, 20.0), (11.0, 21.0), (10.0, 21.0)]
        );
        assert!(fs[7].geometry.is_none());
    }

    #[test]
    fn reversed_arcs() {
        let fs = read_features(&tweak(), &Options::default()).unwrap();
        // arc 0 reversed: [-1] of the single LineString
        assert_eq!(coords(&fs[8]), vec![(11.0, 20.0), (10.0, 20.0)]);
        // [0,-3]: -3 is arc 2 reversed; the joint vertex is kept once
        assert_eq!(
            coords(&fs[4]),
            vec![(10.0, 20.0), (10.0, 21.0), (10.0, 20.0)]
        );
    }

    #[test]
    fn layers_and_layer_name() {
        let o = Options {
            layer_name: Some("layer".into()),
            layers: Some(vec!["single".into()]),
        };
        let fs = read_features(&tweak(), &o).unwrap();
        assert_eq!(fs.len(), 1);
        assert_eq!(fs[0].get("layer"), Some(&serde_json::json!("single")));
        let o = Options {
            layer_name: Some("layer".into()),
            layers: None,
        };
        let fs = read_features(&tweak(), &o).unwrap();
        assert_eq!(fs[0].get("layer"), Some(&serde_json::json!("example")));
        assert_eq!(fs[8].get("layer"), Some(&serde_json::json!("single")));
    }

    #[test]
    fn no_transform_arcs_are_absolute() {
        let t = r#"{"type":"Topology","objects":{"a":{"type":"LineString","arcs":[0,1]}},
          "arcs":[[[0,0],[1,1]],[[1,1],[3,0]]]}"#;
        let fs = read_features(t, &Options::default()).unwrap();
        assert_eq!(coords(&fs[0]), vec![(0.0, 0.0), (1.0, 1.0), (3.0, 0.0)]);
    }

    #[test]
    fn not_a_topology_and_errors() {
        assert!(
            read_features(r#"{"type":"FeatureCollection"}"#, &Options::default())
                .unwrap()
                .is_empty()
        );
        assert!(read_features("{bad", &Options::default()).is_err());
        let bad =
            r#"{"type":"Topology","objects":{"a":{"type":"LineString","arcs":[5]}},"arcs":[]}"#;
        assert!(read_features(bad, &Options::default()).is_err());
    }
}
