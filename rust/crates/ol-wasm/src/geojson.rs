//! `ol/format/GeoJSON`: read and write features and geometries with
//! optional projection conversion (ol-format + ol-proj).
use crate::get;
use crate::helpers::proj_code;
use crate::vector::{geometry_arg, wrap_geometry, Feature};
use js_sys::Array;
use ol_geom::Feature as CoreFeature;
use ol_web::geomjson as gj;
use ol_web::vector::FeatureCell;
use wasm_bindgen::prelude::*;

fn err(s: impl Into<String>) -> JsValue {
    JsValue::from_str(&s.into())
}

/// `new GeoJSON({dataProjection = 'EPSG:4326', featureProjection})`.
/// Without a `featureProjection` features are returned as read (no
/// conversion); a `VectorSource` using the format supplies EPSG:3857.
#[wasm_bindgen(js_name = GeoJSON)]
pub struct GeoJson {
    data: String,
    feature: Option<String>,
}

/// `(data, feature)` projections of a call: `options` override the format.
fn projections(fmt: &GeoJson, options: &JsValue) -> (String, Option<String>) {
    let data = proj_code(&get(options, "dataProjection")).unwrap_or_else(|| fmt.data.clone());
    let feature = proj_code(&get(options, "featureProjection")).or_else(|| fmt.feature.clone());
    (data, feature)
}

/// A JSON string or an already parsed object, as text.
fn text_arg(source: &JsValue) -> Result<String, JsValue> {
    if let Some(s) = source.as_string() {
        return Ok(s);
    }
    if source.is_object() {
        return js_sys::JSON::stringify(source)
            .ok()
            .and_then(|s| s.as_string())
            .ok_or_else(|| err("GeoJSON: source is not serializable"));
    }
    Err(err("GeoJSON: expected a string or an object"))
}

fn features_to_js(fs: Vec<CoreFeature>) -> Array {
    fs.into_iter()
        .map(|f| JsValue::from(Feature::from_cell(FeatureCell::new(f))))
        .collect()
}

/// Features from a JS array of Features, or one Feature.
fn features_arg(v: &JsValue) -> Result<Vec<CoreFeature>, JsValue> {
    let one = |f: &JsValue| -> Result<CoreFeature, JsValue> {
        crate::vector::feature_cell_arg(f)?
            .snapshot()
            .ok_or_else(|| err("feature has no data"))
    };
    match crate::array_arg(v) {
        Some(a) => a.iter().map(|f| one(&f)).collect(),
        None => Ok(vec![one(v)?]),
    }
}

#[wasm_bindgen(js_class = GeoJSON)]
impl GeoJson {
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> GeoJson {
        GeoJson {
            data: proj_code(&get(options, "dataProjection"))
                .unwrap_or_else(|| "EPSG:4326".to_string()),
            feature: proj_code(&get(options, "featureProjection")),
        }
    }
    #[wasm_bindgen(getter, js_name = dataProjection)]
    pub fn data_projection(&self) -> String {
        self.data.clone()
    }
    #[wasm_bindgen(getter, js_name = featureProjection)]
    pub fn feature_projection(&self) -> Option<String> {
        self.feature.clone()
    }
    #[wasm_bindgen(js_name = getType)]
    pub fn get_type(&self) -> String {
        "json".into()
    }
    /// `readFeatures(source, {dataProjection, featureProjection})`: a
    /// FeatureCollection, Feature or geometry (string or object).
    #[wasm_bindgen(js_name = readFeatures)]
    pub fn read_features(&self, source: &JsValue, options: &JsValue) -> Result<Array, JsValue> {
        let (d, f) = projections(self, options);
        let fs = gj::read_features(&text_arg(source)?, &d, f.as_deref()).map_err(err)?;
        Ok(features_to_js(fs))
    }
    /// The first feature of `source`.
    #[wasm_bindgen(js_name = readFeature)]
    pub fn read_feature(&self, source: &JsValue, options: &JsValue) -> Result<JsValue, JsValue> {
        let a = self.read_features(source, options)?;
        Ok(a.get(0))
    }
    /// A geometry object; `source` is a GeoJSON geometry (string or object).
    #[wasm_bindgen(js_name = readGeometry)]
    pub fn read_geometry(&self, source: &JsValue, options: &JsValue) -> Result<JsValue, JsValue> {
        let (d, f) = projections(self, options);
        let g = gj::read_geometry_text(&text_arg(source)?, &d, f.as_deref()).map_err(err)?;
        Ok(wrap_geometry(g, None))
    }
    /// `{type: 'FeatureCollection', ...}` as a JSON string (this port
    /// returns text; OpenLayers returns an object from `writeFeaturesObject`).
    #[wasm_bindgen(js_name = writeFeatures)]
    pub fn write_features(&self, features: &JsValue, options: &JsValue) -> Result<String, JsValue> {
        let (d, f) = projections(self, options);
        gj::write_features(&features_arg(features)?, f.as_deref(), &d).map_err(err)
    }
    #[wasm_bindgen(js_name = writeFeaturesObject)]
    pub fn write_features_object(
        &self,
        features: &JsValue,
        options: &JsValue,
    ) -> Result<JsValue, JsValue> {
        js_sys::JSON::parse(&self.write_features(features, options)?)
    }
    #[wasm_bindgen(js_name = writeFeature)]
    pub fn write_feature(&self, feature: &JsValue, options: &JsValue) -> Result<String, JsValue> {
        let (d, f) = projections(self, options);
        let fs = features_arg(feature)?;
        let one = fs.first().ok_or_else(|| err("writeFeature: no feature"))?;
        gj::write_feature_text(one, f.as_deref(), &d).map_err(err)
    }
    #[wasm_bindgen(js_name = writeFeatureObject)]
    pub fn write_feature_object(
        &self,
        feature: &JsValue,
        options: &JsValue,
    ) -> Result<JsValue, JsValue> {
        js_sys::JSON::parse(&self.write_feature(feature, options)?)
    }
    #[wasm_bindgen(js_name = writeGeometry)]
    pub fn write_geometry(&self, geometry: &JsValue, options: &JsValue) -> Result<String, JsValue> {
        let (d, f) = projections(self, options);
        let g = geometry_arg(geometry)?.ok_or_else(|| err("writeGeometry: no geometry"))?;
        gj::write_geometry_text(&g, f.as_deref(), &d).map_err(err)
    }
    #[wasm_bindgen(js_name = writeGeometryObject)]
    pub fn write_geometry_object(
        &self,
        geometry: &JsValue,
        options: &JsValue,
    ) -> Result<JsValue, JsValue> {
        js_sys::JSON::parse(&self.write_geometry(geometry, options)?)
    }
}
