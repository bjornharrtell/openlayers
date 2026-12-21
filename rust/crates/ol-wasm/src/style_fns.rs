//! `ol/style/Style.js` free functions, exported flat as `style_<name>`.
use js_sys::Array;
use wasm_bindgen::prelude::*;

/// `createDefaultStyle(feature, resolution)`: the default style as an
/// array with one Style. (`layer.getStyle()` still returns `undefined`
/// for the default, not this function.)
#[wasm_bindgen(js_name = style_createDefaultStyle)]
pub fn style_create_default_style(_feature: &JsValue, _resolution: &JsValue) -> Array {
    crate::vector::style_extra::default_style_array()
}
