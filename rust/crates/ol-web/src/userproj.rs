//! User projection (`ol/proj` `setUserProjection` / `useGeographic`): a
//! global projection code in which the facade API takes and returns
//! coordinates, while views, layers and features stay in the real view
//! projection. Pure logic on top of ol-proj; the facade calls these at its
//! boundary. State is per thread (one JS realm).
use ol_proj::transform::TransformFn;
use std::cell::RefCell;

thread_local! {
    static USER: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// `ViewProjection` (what ol-core's `View` needs) of a registered projection.
/// `wrapX` is true for global projections, as in OpenLayers.
pub fn view_projection(p: &ol_proj::Projection) -> ol_core::view::ViewProjection {
    ol_core::view::ViewProjection {
        code: p.code().to_string(),
        extent: p.extent(),
        meters_per_unit: p.meters_per_unit().unwrap_or(1.0),
        global: p.is_global(),
        wrap_x: p.is_global(),
    }
}

/// `setUserProjection(code)`; errors for an unknown projection.
pub fn set_user_projection(code: &str) -> Result<(), String> {
    if ol_proj::get(code).is_none() {
        return Err(format!("unknown projection: {code}"));
    }
    USER.with(|u| *u.borrow_mut() = Some(code.to_string()));
    Ok(())
}

/// `useGeographic()`: `setUserProjection('EPSG:4326')`.
pub fn use_geographic() {
    let _ = set_user_projection("EPSG:4326");
}

/// `clearUserProjection()`.
pub fn clear_user_projection() {
    USER.with(|u| *u.borrow_mut() = None);
}

/// `getUserProjection()`: the code, if set.
pub fn user_projection() -> Option<String> {
    USER.with(|u| u.borrow().clone())
}

fn user_transform(from_user: bool, view: &str) -> Option<TransformFn> {
    let user = user_projection()?;
    if ol_proj::get(&user).is_some() && crate::logic::same_projection(&user, view) {
        return None;
    }
    if from_user {
        ol_proj::get_transform(&user, view)
    } else {
        ol_proj::get_transform(view, &user)
    }
}

/// `toUserCoordinate(coordinate, sourceProjection)`: a coordinate in
/// `source` (usually the view projection) in the user projection. Without
/// a user projection, or if no transform exists, `c` is returned as is.
pub fn to_user_coordinate(c: [f64; 2], source: &str) -> [f64; 2] {
    match user_transform(false, source) {
        Some(f) => f(c),
        None => c,
    }
}

/// `fromUserCoordinate(coordinate, destProjection)`.
pub fn from_user_coordinate(c: [f64; 2], dest: &str) -> [f64; 2] {
    match user_transform(true, dest) {
        Some(f) => f(c),
        None => c,
    }
}

/// `toUserExtent(extent, sourceProjection)`.
pub fn to_user_extent(e: [f64; 4], source: &str) -> [f64; 4] {
    match user_transform(false, source) {
        Some(f) => ol_proj::transform_extent(e, &*f, 1),
        None => e,
    }
}

/// `fromUserExtent(extent, destProjection)`.
pub fn from_user_extent(e: [f64; 4], dest: &str) -> [f64; 4] {
    match user_transform(true, dest) {
        Some(f) => ol_proj::transform_extent(e, &*f, 1),
        None => e,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn view_projection_from_registry() {
        let v = view_projection(&ol_proj::get("EPSG:4326").unwrap());
        assert_eq!(v.extent, Some([-180.0, -90.0, 180.0, 90.0]));
        assert!(v.global && v.wrap_x);
        assert!((v.max_resolution() - 360.0 / 256.0).abs() < 1e-12);
        let m = view_projection(&ol_proj::get("EPSG:900913").unwrap());
        assert!((m.max_resolution() - 156543.03392804097).abs() < 1e-6);
    }

    #[test]
    fn no_user_projection_is_identity() {
        clear_user_projection();
        assert_eq!(to_user_coordinate([1.0, 2.0], "EPSG:3857"), [1.0, 2.0]);
        assert_eq!(from_user_coordinate([1.0, 2.0], "EPSG:3857"), [1.0, 2.0]);
        assert_eq!(user_projection(), None);
    }

    #[test]
    fn use_geographic_translates_to_and_from_view() {
        use_geographic();
        assert_eq!(user_projection().as_deref(), Some("EPSG:4326"));
        let m = from_user_coordinate([180.0, 0.0], "EPSG:3857");
        assert!(near(m[0], 20037508.342789244) && near(m[1], 0.0));
        let l = to_user_coordinate(m, "EPSG:900913");
        assert!(near(l[0], 180.0) && near(l[1], 0.0));
        // View already in the user projection: nothing to do.
        assert_eq!(to_user_coordinate([5.0, 6.0], "CRS:84"), [5.0, 6.0]);
        let e = from_user_extent([-180.0, -80.0, 180.0, 80.0], "EPSG:3857");
        assert!(near(e[0], -20037508.342789244) && e[3] > 1.0e7);
        let back = to_user_extent(e, "EPSG:3857");
        assert!(near(back[2], 180.0) && near(back[3], 80.0));
        clear_user_projection();
        assert_eq!(user_projection(), None);
    }

    #[test]
    fn user_projection_with_registered_crs() {
        ol_proj::add_proj4_def(
            "EPSG:2056",
            "+proj=somerc +lat_0=46.95240555555556 +lon_0=7.439583333333333 +k_0=1 \
             +x_0=2600000 +y_0=1200000 +ellps=bessel +towgs84=674.374,15.056,405.346,0,0,0,0 \
             +units=m +no_defs",
            ol_proj::ProjOptions {
                extent: Some([2485071.58, 1075346.31, 2828515.82, 1299941.79]),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(set_user_projection("EPSG:nope").is_err());
        assert!(set_user_projection("EPSG:2056").is_ok());
        let c = from_user_coordinate([2600000.0, 1200000.0], "EPSG:4326");
        assert!((c[0] - 7.4386).abs() < 1e-3 && (c[1] - 46.9511).abs() < 1e-3);
        let back = to_user_coordinate(c, "EPSG:4326");
        assert!((back[0] - 2600000.0).abs() < 0.1);
        clear_user_projection();
    }
}
