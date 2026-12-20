//! `ol/format/{KML, GPX, TopoJSON, WKT, Polyline, WKB}`: read and write
//! features and geometries with `dataProjection` / `featureProjection`
//! conversion (ol-format + ol-web::formats). See PORT_STATUS.md.
use crate::get;
use crate::helpers::proj_code;
use crate::vector::{feature_cell_arg, geometry_arg, styles_arg, wrap_geometry, Feature, Reg};
use js_sys::{Array, Reflect, Uint8Array};
use ol_geom::{Feature as CoreFeature, Layout};
use ol_web::formats::{self as fm, Kind, Output, Payload, Srid, WkbOptions};
use ol_web::vector::{FeatureCell, StyleDef};
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

fn err(s: impl Into<String>) -> JsValue {
    JsValue::from_str(&s.into())
}

/// State shared by the format classes; `VectorSource({format})` looks it
/// up by `_id`.
pub(crate) struct FormatCell {
    pub(crate) kind: Kind,
    data: String,
    feature: Option<String>,
}

impl FormatCell {
    /// Reader for `SourceCell::set_format`.
    pub(crate) fn reader(&self) -> fm::FormatReader {
        let kind = self.kind.clone();
        Rc::new(move |p, d, f| fm::read_features(&kind, p, d, Some(f)))
    }
}

/// The format behind a JS format object (None for GeoJSON or others).
pub(crate) fn format_of(v: &JsValue) -> Option<Rc<FormatCell>> {
    crate::vector::lookup::<FormatCell>(v)
}

struct Fmt {
    r: Reg<FormatCell>,
}

impl Fmt {
    fn new(kind: Kind, options: &JsValue) -> Fmt {
        let data =
            proj_code(&get(options, "dataProjection")).unwrap_or_else(|| "EPSG:4326".to_string());
        let feature = proj_code(&get(options, "featureProjection"));
        Fmt {
            r: Reg::new(Rc::new(FormatCell {
                kind,
                data,
                feature,
            })),
        }
    }
    fn c(&self) -> &FormatCell {
        self.r.rc()
    }
    /// `(data, feature)` projections: call `options` override the format.
    fn proj(&self, options: &JsValue) -> (String, Option<String>) {
        let c = self.c();
        (
            proj_code(&get(options, "dataProjection")).unwrap_or_else(|| c.data.clone()),
            proj_code(&get(options, "featureProjection")).or_else(|| c.feature.clone()),
        )
    }
}

/// A string, an XML `Document` / `Element` (serialized), or an object
/// (JSON text), as text.
fn text_arg(v: &JsValue) -> Result<String, JsValue> {
    if let Some(s) = v.as_string() {
        return Ok(s);
    }
    if !v.is_object() {
        return Err(err("expected a string or an object"));
    }
    if get(v, "nodeType").as_f64().is_some() {
        let ctor = Reflect::get(&js_sys::global(), &JsValue::from_str("XMLSerializer"))?;
        let ctor: js_sys::Function = ctor.dyn_into()?;
        let ser = Reflect::construct(&ctor, &Array::new())?;
        let f: js_sys::Function = get(&ser, "serializeToString").dyn_into()?;
        return f
            .call1(&ser, v)?
            .as_string()
            .ok_or_else(|| err("XMLSerializer failed"));
    }
    js_sys::JSON::stringify(v)
        .ok()
        .and_then(|s| s.as_string())
        .ok_or_else(|| err("source is not serializable"))
}

/// Text, or binary (`ArrayBuffer`, `Uint8Array`) for WKB.
fn payload_arg(v: &JsValue, binary: bool) -> Result<Payload, JsValue> {
    if binary && v.is_object() && get(v, "nodeType").is_undefined() {
        let is_buf = v.is_instance_of::<js_sys::ArrayBuffer>()
            || js_sys::ArrayBuffer::is_view(v)
            || v.is_instance_of::<Uint8Array>();
        if is_buf {
            return Ok(Payload::Bytes(Uint8Array::new(v).to_vec()));
        }
    }
    Ok(Payload::Text(text_arg(v)?))
}

fn out_js(o: Output) -> JsValue {
    match o {
        Output::Text(s) => JsValue::from_str(&s),
        Output::Bytes(b) => Uint8Array::from(b.as_slice()).into(),
    }
}

fn features_to_js(fs: Vec<fm::ReadFeature>) -> Array {
    fs.into_iter()
        .map(|(f, styles)| {
            let cell = FeatureCell::new(f);
            if let Some(s) = styles {
                cell.set_own_style(Some(StyleDef::Static(s)));
            }
            JsValue::from(Feature::from_cell(cell))
        })
        .collect()
}

fn features_arg(v: &JsValue) -> Result<Vec<CoreFeature>, JsValue> {
    let one = |f: &JsValue| -> Result<CoreFeature, JsValue> {
        feature_cell_arg(f)?
            .snapshot()
            .ok_or_else(|| err("feature has no data"))
    };
    match crate::array_arg(v) {
        Some(a) => a.iter().map(|f| one(&f)).collect(),
        None => Ok(vec![one(v)?]),
    }
}

impl Fmt {
    fn read_features(&self, source: &JsValue, options: &JsValue) -> Result<Array, JsValue> {
        let (d, f) = self.proj(options);
        let p = payload_arg(source, self.c().kind.accepts_bytes())?;
        let fs = fm::read_features(&self.c().kind, &p, &d, f.as_deref()).map_err(err)?;
        Ok(features_to_js(fs))
    }
    fn read_geometry(&self, source: &JsValue, options: &JsValue) -> Result<JsValue, JsValue> {
        let (d, f) = self.proj(options);
        let p = payload_arg(source, self.c().kind.accepts_bytes())?;
        let g = fm::read_geometry(&self.c().kind, &p, &d, f.as_deref()).map_err(err)?;
        Ok(wrap_geometry(g, None))
    }
    fn write_features(&self, features: &JsValue, options: &JsValue) -> Result<JsValue, JsValue> {
        let (d, f) = self.proj(options);
        let fs = features_arg(features)?;
        fm::write_features(&self.c().kind, &fs, f.as_deref(), &d)
            .map(out_js)
            .map_err(err)
    }
    fn write_geometry(&self, geometry: &JsValue, options: &JsValue) -> Result<JsValue, JsValue> {
        let (d, f) = self.proj(options);
        let g = geometry_arg(geometry)?.ok_or_else(|| err("writeGeometry: no geometry"))?;
        fm::write_geometry(&self.c().kind, &g, f.as_deref(), &d)
            .map(out_js)
            .map_err(err)
    }
}

macro_rules! format_class {
    ($rust:ident, $js:literal) => {
        #[wasm_bindgen(js_name = $js)]
        pub struct $rust {
            f: Fmt,
        }

        #[wasm_bindgen(js_class = $js)]
        impl $rust {
            #[wasm_bindgen(getter, js_name = _id)]
            pub fn id(&self) -> u32 {
                self.f.r.id()
            }
            #[wasm_bindgen(getter, js_name = dataProjection)]
            pub fn data_projection(&self) -> String {
                self.f.c().data.clone()
            }
            #[wasm_bindgen(getter, js_name = featureProjection)]
            pub fn feature_projection(&self) -> Option<String> {
                self.f.c().feature.clone()
            }
            #[wasm_bindgen(js_name = getType)]
            pub fn get_type(&self) -> String {
                self.f.c().kind.format_type().into()
            }
            /// Features of `source` (this port: a string, XML Document or
            /// Element, parsed object or binary data as the format needs).
            #[wasm_bindgen(js_name = readFeatures)]
            pub fn read_features(
                &self,
                source: &JsValue,
                options: &JsValue,
            ) -> Result<Array, JsValue> {
                self.f.read_features(source, options)
            }
            /// The first feature of `source`.
            #[wasm_bindgen(js_name = readFeature)]
            pub fn read_feature(
                &self,
                source: &JsValue,
                options: &JsValue,
            ) -> Result<JsValue, JsValue> {
                Ok(self.f.read_features(source, options)?.get(0))
            }
            /// A geometry (GeometryCollections are not exposed: undefined).
            #[wasm_bindgen(js_name = readGeometry)]
            pub fn read_geometry(
                &self,
                source: &JsValue,
                options: &JsValue,
            ) -> Result<JsValue, JsValue> {
                self.f.read_geometry(source, options)
            }
            /// Text (a `Uint8Array` for WKB with `hex: false`).
            #[wasm_bindgen(js_name = writeFeatures)]
            pub fn write_features(
                &self,
                features: &JsValue,
                options: &JsValue,
            ) -> Result<JsValue, JsValue> {
                self.f.write_features(features, options)
            }
            #[wasm_bindgen(js_name = writeFeature)]
            pub fn write_feature(
                &self,
                feature: &JsValue,
                options: &JsValue,
            ) -> Result<JsValue, JsValue> {
                let one = features_arg(feature)?
                    .into_iter()
                    .next()
                    .ok_or_else(|| err("writeFeature: no feature"))?;
                let (d, f) = self.f.proj(options);
                fm::write_features(&self.f.c().kind, &[one], f.as_deref(), &d)
                    .map(out_js)
                    .map_err(err)
            }
            #[wasm_bindgen(js_name = writeGeometry)]
            pub fn write_geometry(
                &self,
                geometry: &JsValue,
                options: &JsValue,
            ) -> Result<JsValue, JsValue> {
                self.f.write_geometry(geometry, options)
            }
        }
    };
}

fn flag(o: &JsValue, k: &str, default: bool) -> bool {
    get(o, k).as_bool().unwrap_or(default)
}

format_class!(Kml, "KML");

#[wasm_bindgen(js_class = KML)]
impl Kml {
    /// `new KML({extractStyles = true, showPointNames = true, defaultStyle,
    /// dataProjection, featureProjection})`. Placemark styles become
    /// `Style` objects set on the features. Not supported: `gx:Track`,
    /// NetworkLink, `writeStyles`, `iconUrlFunction`, `crossOrigin`.
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Result<Kml, JsValue> {
        let ds = get(options, "defaultStyle");
        let default_style = if ds.is_undefined() || ds.is_null() {
            None
        } else {
            Some(styles_arg(&ds)?)
        };
        let kind = Kind::Kml {
            extract_styles: flag(options, "extractStyles", true),
            show_point_names: flag(options, "showPointNames", true),
            default_style,
        };
        Ok(Kml {
            f: Fmt::new(kind, options),
        })
    }
    /// Name of the document (first `name`), or undefined.
    #[wasm_bindgen(js_name = readName)]
    pub fn read_name(&self, source: &JsValue) -> Result<Option<String>, JsValue> {
        fm::kml::read_name(&text_arg(source)?).map_err(|e| err(e.to_string()))
    }
    /// Not supported (network links are not followed).
    #[wasm_bindgen(js_name = readNetworkLinks)]
    pub fn read_network_links(&self, _source: &JsValue) -> Result<Array, JsValue> {
        Err(err("KML.readNetworkLinks is not supported in this port"))
    }
}

format_class!(Gpx, "GPX");

#[wasm_bindgen(js_class = GPX)]
impl Gpx {
    /// `new GPX({dataProjection, featureProjection})` (`readExtensions` is
    /// not supported).
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Gpx {
        Gpx {
            f: Fmt::new(Kind::Gpx, options),
        }
    }
    /// `<metadata>` as an object (name, desc, keywords, time in seconds,
    /// author, link) or null.
    #[wasm_bindgen(js_name = readMetadata)]
    pub fn read_metadata(&self, source: &JsValue) -> Result<JsValue, JsValue> {
        match fm::gpx::read_metadata(&text_arg(source)?).map_err(|e| err(e.to_string()))? {
            Some(m) => js_sys::JSON::parse(&serde_json::Value::Object(m).to_string()),
            None => Ok(JsValue::NULL),
        }
    }
}

format_class!(TopoJson, "TopoJSON");

#[wasm_bindgen(js_class = TopoJSON)]
impl TopoJson {
    /// `new TopoJSON({layerName, layers, dataProjection})`; read only.
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> TopoJson {
        let layers = crate::array_arg(&get(options, "layers")).map(|a| {
            a.iter()
                .filter_map(|x| x.as_string())
                .collect::<Vec<String>>()
        });
        let o = fm::topojson::Options {
            layer_name: get(options, "layerName").as_string(),
            layers,
        };
        TopoJson {
            f: Fmt::new(Kind::TopoJson(o), options),
        }
    }
}

format_class!(Wkt, "WKT");

#[wasm_bindgen(js_class = WKT)]
impl Wkt {
    /// `new WKT({splitCollection = false, dataProjection,
    /// featureProjection})`. XY only (Z/M dropped on read).
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Wkt {
        let kind = Kind::Wkt {
            split_collection: flag(options, "splitCollection", false),
        };
        Wkt {
            f: Fmt::new(kind, options),
        }
    }
}

format_class!(Polyline, "Polyline");

#[wasm_bindgen(js_class = Polyline)]
impl Polyline {
    /// `new Polyline({factor = 1e5, geometryLayout = 'XY'})`; `XY` or
    /// `XYZ`. LineStrings only.
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Result<Polyline, JsValue> {
        let layout = match get(options, "geometryLayout").as_string().as_deref() {
            None | Some("XY") => Layout::XY,
            Some("XYZ") => Layout::XYZ,
            Some(o) => return Err(err(format!("Polyline: unsupported geometryLayout {o}"))),
        };
        let factor = get(options, "factor")
            .as_f64()
            .filter(|f| *f > 0.0)
            .unwrap_or(1e5);
        Ok(Polyline {
            f: Fmt::new(Kind::Polyline { factor, layout }, options),
        })
    }
}

format_class!(Wkb, "WKB");

#[wasm_bindgen(js_class = WKB)]
impl Wkb {
    /// `new WKB({splitCollection, hex = true, littleEndian = true, ewkb =
    /// true, srid = true})`. With `hex: false` input and output are
    /// binary (`ArrayBuffer` / `Uint8Array`); sources load as ArrayBuffer.
    /// Z and M are not stored (read skipped, written as 0).
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Wkb {
        let s = get(options, "srid");
        let srid = if let Some(n) = s.as_f64() {
            Srid::Value(n as u32)
        } else if s.as_bool() == Some(false) {
            Srid::Omit
        } else {
            Srid::FromProjection
        };
        let o = WkbOptions {
            split_collection: flag(options, "splitCollection", false),
            hex: flag(options, "hex", true),
            little_endian: flag(options, "littleEndian", true),
            ewkb: flag(options, "ewkb", true),
            srid,
        };
        Wkb {
            f: Fmt::new(Kind::Wkb(o), options),
        }
    }
}
