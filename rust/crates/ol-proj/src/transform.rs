//! Coordinate transforms (port of the transform part of `ol/proj.js`).

use crate::projection::{self, Extent, Kind, Projection, HALF_SIZE, WEB_MERCATOR_LAT};
use crate::units::{Units, RADIUS};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

pub type Coord = [f64; 2];
pub type TransformFn = Rc<dyn Fn(Coord) -> Coord>;

thread_local! {
    static CACHE: RefCell<HashMap<(String, String), Option<TransformFn>>> =
        RefCell::new(HashMap::new());
}

thread_local! {
    /// User transforms (`addCoordinateTransforms`), by (source, destination) code.
    static CUSTOM: RefCell<HashMap<(String, String), TransformFn>> =
        RefCell::new(HashMap::new());
}

pub(crate) fn clear_cache() {
    CACHE.with(|c| c.borrow_mut().clear());
}

/// Register a user transform for a pair of codes (`addTransform`). It
/// takes precedence over built-in transforms.
pub fn add_custom_transform(src: &str, dst: &str, f: TransformFn) {
    CUSTOM.with(|c| c.borrow_mut().insert((src.to_string(), dst.to_string()), f));
    clear_cache();
}

/// Remove all user transforms (used with `projection::clear`).
pub fn clear_custom_transforms() {
    CUSTOM.with(|c| c.borrow_mut().clear());
    clear_cache();
}

/// Degrees (lon, lat) to Web Mercator meters. Latitude is clamped.
pub fn lonlat_to_3857(c: Coord) -> Coord {
    let lat = c[1].clamp(-WEB_MERCATOR_LAT, WEB_MERCATOR_LAT).to_radians();
    [
        RADIUS * c[0].to_radians(),
        RADIUS * (std::f64::consts::FRAC_PI_4 + lat / 2.0).tan().ln(),
    ]
}

pub fn from_3857_to_lonlat(c: Coord) -> Coord {
    [
        (c[0] / RADIUS).to_degrees(),
        (2.0 * (c[1] / RADIUS).exp().atan() - std::f64::consts::FRAC_PI_2).to_degrees(),
    ]
}

/// Convert to lon/lat degrees. `None` for Proj4 kinds (handled separately).
fn proj4_apply(src: &Projection, dst: &Projection, c: Coord) -> Coord {
    use proj4rs::proj::Proj as P;
    let (sp, dp): (&P, &P) = match (src.kind(), dst.kind()) {
        (Kind::Proj4(a), Kind::Proj4(b)) => (a, b),
        _ => unreachable!(),
    };
    let mut pt = if sp.is_latlong() {
        (c[0].to_radians(), c[1].to_radians())
    } else {
        (c[0], c[1])
    };
    if proj4rs::transform::transform(sp, dp, &mut pt).is_err() {
        return [f64::NAN, f64::NAN];
    }
    if dp.is_latlong() {
        [pt.0.to_degrees(), pt.1.to_degrees()]
    } else {
        [pt.0, pt.1]
    }
}

fn build(src: &Projection, dst: &Projection) -> Option<TransformFn> {
    if projection::equivalent(src, dst) {
        return Some(Rc::new(|c| c));
    }
    match (src.kind(), dst.kind()) {
        (Kind::Geographic, Kind::WebMercator) => Some(Rc::new(lonlat_to_3857)),
        (Kind::WebMercator, Kind::Geographic) => Some(Rc::new(from_3857_to_lonlat)),
        (Kind::Proj4(_), Kind::Proj4(_)) => {
            let (s, d) = (src.clone(), dst.clone());
            Some(Rc::new(move |c| proj4_apply(&s, &d, c)))
        }
        // Mixed: route through EPSG:4326 using a proj4 lon/lat definition.
        (Kind::Proj4(_), _) => {
            let to_ll = build(src, &lonlat_proj4()?)?;
            let from_ll = build(&geographic_builtin(), dst)?;
            Some(Rc::new(move |c| from_ll(to_ll(c))))
        }
        (_, Kind::Proj4(_)) => {
            let to_ll = build(src, &geographic_builtin())?;
            let from_ll = build(&lonlat_proj4()?, dst)?;
            Some(Rc::new(move |c| from_ll(to_ll(c))))
        }
        _ => None,
    }
}

fn geographic_builtin() -> Projection {
    Projection::geographic("EPSG:4326")
}

fn lonlat_proj4() -> Option<Projection> {
    Projection::from_proj4(
        "EPSG:4326",
        "+proj=longlat +datum=WGS84 +no_defs",
        Default::default(),
    )
    .ok()
}

/// Get (and cache) a transform between two projections; `None` if impossible.
pub fn get_transform_from_projections(src: &Projection, dst: &Projection) -> Option<TransformFn> {
    let key = (src.code().to_string(), dst.code().to_string());
    if let Some(hit) = CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return hit;
    }
    let t = CUSTOM
        .with(|c| c.borrow().get(&key).cloned())
        .or_else(|| build(src, dst));
    CACHE.with(|c| c.borrow_mut().insert(key, t.clone()));
    t
}

/// Get a transform by projection codes.
pub fn get_transform(src: &str, dst: &str) -> Option<TransformFn> {
    get_transform_from_projections(&projection::get(src)?, &projection::get(dst)?)
}

/// Transform a coordinate between registered projection codes.
pub fn transform(c: Coord, src: &str, dst: &str) -> Option<Coord> {
    get_transform(src, dst).map(|f| f(c))
}

/// Transform an extent by sampling `stops` points per side (JS `transformExtent`
/// uses the four corners; stops=1 matches it).
pub fn transform_extent(e: Extent, f: &dyn Fn(Coord) -> Coord, stops: usize) -> Extent {
    let stops = stops.max(1);
    let mut pts = Vec::new();
    let (w, h) = (e[2] - e[0], e[3] - e[1]);
    for i in 0..stops {
        let t = i as f64 / stops as f64;
        pts.push([e[0] + w * t, e[1]]);
        pts.push([e[2], e[1] + h * t]);
        pts.push([e[2] - w * t, e[3]]);
        pts.push([e[0], e[3] - h * t]);
    }
    let mut out = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for p in pts {
        let q = f(p);
        out[0] = out[0].min(q[0]);
        out[1] = out[1].min(q[1]);
        out[2] = out[2].max(q[0]);
        out[3] = out[3].max(q[1]);
    }
    out
}

/// Transform an extent between registered projection codes.
pub fn transform_extent_codes(e: Extent, src: &str, dst: &str) -> Option<Extent> {
    let f = get_transform(src, dst)?;
    Some(transform_extent(e, &*f, 1))
}

const SPHERE_RADIUS: f64 = 6371008.8;

/// Haversine distance in meters on the OL default sphere.
pub fn get_distance(a: Coord, b: Coord) -> f64 {
    let (l1, l2) = (a[1].to_radians(), b[1].to_radians());
    let dl = (b[1] - a[1]).to_radians();
    let dg = (b[0] - a[0]).to_radians();
    let h = (dl / 2.0).sin().powi(2) + (dg / 2.0).sin().powi(2) * l1.cos() * l2.cos();
    2.0 * SPHERE_RADIUS * h.sqrt().atan2((1.0 - h).sqrt())
}

/// Resolution at a point, optionally expressed in `units`
/// (port of `getPointResolution`).
pub fn get_point_resolution(
    proj: &Projection,
    resolution: f64,
    point: Coord,
    units: Option<Units>,
) -> f64 {
    let proj_units = proj.units();
    if let Kind::WebMercator = proj.kind() {
        let mut r = resolution / (point[1] / RADIUS).cosh();
        if let Some(u) = units {
            if u != proj_units {
                if let (Some(m), Some(t)) = (proj.meters_per_unit(), u.meters_per_unit()) {
                    r = r * m / t;
                }
            }
        }
        return r;
    }
    if (proj_units == Units::Degrees && units.is_none()) || units == Some(Units::Degrees) {
        return resolution;
    }
    let ll = Projection::geographic("EPSG:4326");
    let t = get_transform_from_projections(proj, &ll);
    let mut r = match t {
        None if proj_units != Units::Degrees => resolution * proj.meters_per_unit().unwrap_or(1.0),
        None => resolution,
        Some(f) => {
            let h = resolution / 2.0;
            let a = f([point[0] - h, point[1]]);
            let b = f([point[0] + h, point[1]]);
            let c = f([point[0], point[1] - h]);
            let d = f([point[0], point[1] + h]);
            (get_distance(a, b) + get_distance(c, d)) / 2.0
        }
    };
    let mpu = match units {
        Some(u) => u.meters_per_unit(),
        None => proj.meters_per_unit(),
    };
    if let Some(m) = mpu {
        r /= m;
    }
    r
}

/// Meters-based scale helper: the full web mercator extent half-size.
pub fn half_size() -> f64 {
    HALF_SIZE
}
