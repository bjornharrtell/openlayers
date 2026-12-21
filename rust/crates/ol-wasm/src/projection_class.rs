//! `new Projection({code, units, extent, ...})` (`ol/proj/Projection.js`),
//! `addCoordinateTransforms` and `addProjection` with JS callbacks.
//!
//! A `Projection` built here has no proj4 definition: it is a `unit-only`
//! ol-proj entry (units + extent) that transforms only to itself unless
//! `addCoordinateTransforms` registers JS callbacks. Those callbacks are
//! called once per coordinate (JS <-> wasm boundary crossing each time), so
//! `transformExtent` costs 4 calls per stop and layer/vector reprojection of
//! many coordinates is slow compared with built-in transforms.
//!
//! The constructor registers the projection under its code when no
//! projection with that code exists yet (OpenLayers requires
//! `addProjection`, but examples pass unregistered projections straight to
//! `View`/`ImageStatic`, which here resolve projections by code).

use crate::helpers::{proj_code, JsProjection};
use crate::{array_arg, coord_arg, get};
use js_sys::{Array, Function};
use ol_proj::{ProjOptions, Projection, Units};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

thread_local! {
    /// `setGetPointResolution` callbacks by projection code.
    static POINT_RES: RefCell<HashMap<String, Function>> = RefCell::new(HashMap::new());
}

pub(crate) fn ext(v: &JsValue) -> Option<[f64; 4]> {
    let a = array_arg(v)?;
    if a.length() < 4 {
        return None;
    }
    let n = |i| a.get(i).as_f64();
    Some([n(0)?, n(1)?, n(2)?, n(3)?])
}

/// Replace `p` with `f(p)`, and the registry entry when `p` is registered
/// under its code (so `get(code)` sees the change).
pub(crate) fn update(p: &mut Projection, f: impl FnOnce(&Projection) -> Projection) {
    let n = f(p);
    if ol_proj::get(p.code()).is_some() {
        ol_proj::add_as(p.code().to_string(), n.clone());
    }
    *p = n;
}

/// Point resolution honoring a `setGetPointResolution` callback.
pub(crate) fn point_resolution(
    p: &Projection,
    resolution: f64,
    point: [f64; 2],
    units: Option<Units>,
) -> f64 {
    let f = POINT_RES.with(|m| m.borrow().get(p.code()).cloned());
    let Some(f) = f else {
        return ol_proj::get_point_resolution(p, resolution, point, units);
    };
    let pt = Array::of2(&point[0].into(), &point[1].into());
    let mut r = f
        .call2(&JsValue::NULL, &resolution.into(), &pt)
        .ok()
        .and_then(|v| v.as_f64())
        .unwrap_or(f64::NAN);
    if let Some(u) = units {
        if u != p.units() {
            if let (Some(m), Some(t)) = (p.meters_per_unit(), u.meters_per_unit()) {
                r = r * m / t;
            }
        }
    }
    r
}

#[wasm_bindgen(js_class = Projection)]
impl JsProjection {
    /// `new Projection({code, units, extent, axisOrientation, global,
    /// metersPerUnit, worldExtent, getPointResolution})`. `units` defaults
    /// to `'m'`. Registered under `code` unless that code already exists.
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Result<JsProjection, JsValue> {
        let code = get(options, "code")
            .as_string()
            .ok_or_else(|| JsValue::from_str("Projection: `code` is required"))?;
        let units = match get(options, "units").as_string() {
            None => Units::Meters,
            Some(n) => Units::from_name(&n)
                .ok_or_else(|| JsValue::from_str(&format!("Projection: unknown units {n}")))?,
        };
        let opts = ProjOptions {
            extent: ext(&get(options, "extent")),
            world_extent: ext(&get(options, "worldExtent")),
            global: get(options, "global").is_truthy(),
            axis_orientation: get(options, "axisOrientation").as_string(),
        };
        let p = Projection::unit_only(&code, units, get(options, "metersPerUnit").as_f64(), opts);
        if ol_proj::get(&code).is_none() {
            ol_proj::add(p.clone());
        }
        let f = get(options, "getPointResolution");
        if let Some(f) = f.dyn_ref::<Function>() {
            POINT_RES.with(|m| m.borrow_mut().insert(code, f.clone()));
        }
        Ok(JsProjection { p })
    }

    /// Replaces the point resolution function (`null` removes it).
    #[wasm_bindgen(js_name = setGetPointResolution)]
    pub fn set_get_point_resolution(&self, f: &JsValue) {
        let code = self.p.code().to_string();
        POINT_RES.with(|m| match f.dyn_ref::<Function>() {
            Some(f) => {
                m.borrow_mut().insert(code, f.clone());
            }
            None => {
                m.borrow_mut().remove(&code);
            }
        });
    }
}

/// `addProjection(projection)`: registers (or replaces) under its code.
pub(crate) fn add_projection(p: &JsProjection) {
    ol_proj::add(p.p.clone());
}

/// A projection argument; unregistered `Projection` objects are registered.
fn proj_arg_code(v: &JsValue) -> Result<String, JsValue> {
    proj_code(v).ok_or_else(|| JsValue::from_str("expected a projection code or Projection"))
}

fn callback(f: &Function) -> ol_proj::transform::TransformFn {
    let f = f.clone();
    Rc::new(move |c: [f64; 2]| {
        let arg = Array::of2(&c[0].into(), &c[1].into());
        match f.call1(&JsValue::NULL, &arg) {
            Ok(v) => coord_arg(&v).unwrap_or([f64::NAN, f64::NAN]),
            Err(_) => [f64::NAN, f64::NAN],
        }
    })
}

/// `addCoordinateTransforms(source, destination, forward, inverse)`:
/// `forward`/`inverse` take `[x, y]` and return `[x, y]`; they are called
/// per coordinate. Both projections must be registered (or be `Projection`
/// objects, which are registered when absent).
#[wasm_bindgen(js_name = proj_addCoordinateTransforms)]
pub fn proj_add_coordinate_transforms(
    source: &JsValue,
    destination: &JsValue,
    forward: &Function,
    inverse: &Function,
) -> Result<(), JsValue> {
    let s = proj_arg_code(source)?;
    let d = proj_arg_code(destination)?;
    for c in [&s, &d] {
        if ol_proj::get(c).is_none() {
            return Err(JsValue::from_str(&format!(
                "addCoordinateTransforms: unknown projection {c} (call addProjection first)"
            )));
        }
    }
    ol_proj::add_custom_transform(&s, &d, callback(forward));
    ol_proj::add_custom_transform(&d, &s, callback(inverse));
    Ok(())
}
