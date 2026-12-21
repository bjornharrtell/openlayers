//! Projection type and registry (ports of `ol/proj/Projection.js` and the
//! registry part of `ol/proj.js`).

use crate::units::{Units, RADIUS};
use proj4rs::Proj;
use std::cell::RefCell;
use std::collections::HashMap;
use std::f64::consts::PI;
use std::fmt;
use std::rc::Rc;

pub type Extent = [f64; 4];

/// Half the Web Mercator world width in meters.
pub const HALF_SIZE: f64 = PI * RADIUS;
pub const WEB_MERCATOR_EXTENT: Extent = [-HALF_SIZE, -HALF_SIZE, HALF_SIZE, HALF_SIZE];
pub const WEB_MERCATOR_LAT: f64 = 85.0511287798;

#[derive(Clone)]
pub(crate) enum Kind {
    WebMercator,
    Geographic,
    Proj4(Rc<Proj>),
    /// No definition: units and extent only (`new Projection({code, units})`).
    /// Transforms exist only to itself, or via registered custom transforms.
    UnitOnly,
}

struct Inner {
    code: String,
    units: Units,
    extent: Option<Extent>,
    world_extent: Option<Extent>,
    global: bool,
    axis_orientation: String,
    meters_per_unit: Option<f64>,
    kind: Kind,
}

/// A projection. Cheap to clone (shared state).
#[derive(Clone)]
pub struct Projection(Rc<Inner>);

impl fmt::Debug for Projection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Projection({})", self.0.code)
    }
}

impl PartialEq for Projection {
    fn eq(&self, o: &Self) -> bool {
        Rc::ptr_eq(&self.0, &o.0) || self.0.code == o.0.code
    }
}

impl Projection {
    pub fn code(&self) -> &str {
        &self.0.code
    }
    pub fn units(&self) -> Units {
        self.0.units
    }
    pub fn extent(&self) -> Option<Extent> {
        self.0.extent
    }
    pub fn world_extent(&self) -> Option<Extent> {
        self.0.world_extent
    }
    pub fn is_global(&self) -> bool {
        self.0.global
    }
    pub fn axis_orientation(&self) -> &str {
        &self.0.axis_orientation
    }
    pub fn meters_per_unit(&self) -> Option<f64> {
        self.0.meters_per_unit
    }
    pub(crate) fn kind(&self) -> &Kind {
        &self.0.kind
    }

    /// Return a copy with a different extent (e.g. user-supplied for a proj4 def).
    pub fn with_extent(&self, extent: Option<Extent>) -> Projection {
        self.rebuild(|i| i.extent = extent)
    }
    pub fn with_world_extent(&self, extent: Option<Extent>) -> Projection {
        self.rebuild(|i| i.world_extent = extent)
    }
    pub fn with_global(&self, global: bool) -> Projection {
        self.rebuild(|i| i.global = global)
    }
    pub fn with_axis_orientation(&self, axis: &str) -> Projection {
        self.rebuild(|i| i.axis_orientation = axis.to_string())
    }

    fn rebuild(&self, f: impl FnOnce(&mut Inner)) -> Projection {
        let o = &self.0;
        let kind = o.kind.clone();
        let mut inner = Inner {
            code: o.code.clone(),
            units: o.units,
            extent: o.extent,
            world_extent: o.world_extent,
            global: o.global,
            axis_orientation: o.axis_orientation.clone(),
            meters_per_unit: o.meters_per_unit,
            kind,
        };
        f(&mut inner);
        Projection(Rc::new(inner))
    }

    /// Build a projection from a proj4 definition string.
    pub fn from_proj4(code: &str, def: &str, opts: ProjOptions) -> Result<Projection, String> {
        let proj = Proj::from_proj_string(def).map_err(|e| format!("{e}"))?;
        let latlong = proj.is_latlong();
        let mut units = if latlong {
            Units::Degrees
        } else {
            Units::Meters
        };
        let mut to_meter = None;
        for tok in def.split_whitespace() {
            if let Some(v) = tok.strip_prefix("+units=") {
                if let Some(u) = Units::from_name(v) {
                    units = u;
                }
            } else if let Some(v) = tok.strip_prefix("+to_meter=") {
                to_meter = v.parse::<f64>().ok();
            }
        }
        Ok(Projection(Rc::new(Inner {
            code: code.to_string(),
            units,
            extent: opts.extent,
            world_extent: opts.world_extent,
            global: opts.global,
            axis_orientation: opts.axis_orientation.unwrap_or_else(|| "enu".into()),
            meters_per_unit: to_meter.or_else(|| units.meters_per_unit()),
            kind: Kind::Proj4(Rc::new(proj)),
        })))
    }

    /// A projection without a proj4 definition (units and extent only).
    /// `meters_per_unit` defaults to the table value for `units`.
    pub fn unit_only(
        code: &str,
        units: Units,
        meters_per_unit: Option<f64>,
        opts: ProjOptions,
    ) -> Projection {
        Projection(Rc::new(Inner {
            code: code.to_string(),
            units,
            extent: opts.extent,
            world_extent: opts.world_extent,
            global: opts.global,
            axis_orientation: opts.axis_orientation.unwrap_or_else(|| "enu".into()),
            meters_per_unit: meters_per_unit.or_else(|| units.meters_per_unit()),
            kind: Kind::UnitOnly,
        }))
    }

    /// Whether this is the very same projection value (not just same code).
    pub fn same_instance(&self, o: &Projection) -> bool {
        Rc::ptr_eq(&self.0, &o.0)
    }

    /// Whether this is a unit-only projection.
    pub fn is_unit_only(&self) -> bool {
        matches!(self.0.kind, Kind::UnitOnly)
    }

    /// Built-in EPSG:3857 with the given code.
    pub fn web_mercator(code: &str) -> Projection {
        Projection(Rc::new(Inner {
            code: code.to_string(),
            units: Units::Meters,
            extent: Some(WEB_MERCATOR_EXTENT),
            world_extent: Some([-180.0, -WEB_MERCATOR_LAT, 180.0, WEB_MERCATOR_LAT]),
            global: true,
            axis_orientation: "enu".into(),
            meters_per_unit: Some(1.0),
            kind: Kind::WebMercator,
        }))
    }

    /// Built-in EPSG:4326 (lon/lat degrees) with the given code.
    pub fn geographic(code: &str) -> Projection {
        Projection(Rc::new(Inner {
            code: code.to_string(),
            units: Units::Degrees,
            extent: Some([-180.0, -90.0, 180.0, 90.0]),
            world_extent: Some([-180.0, -90.0, 180.0, 90.0]),
            global: true,
            axis_orientation: "neu".into(),
            meters_per_unit: Units::Degrees.meters_per_unit(),
            kind: Kind::Geographic,
        }))
    }
}

#[derive(Clone, Debug, Default)]
pub struct ProjOptions {
    pub extent: Option<Extent>,
    pub world_extent: Option<Extent>,
    pub global: bool,
    pub axis_orientation: Option<String>,
}

const WEB_MERCATOR_CODES: &[&str] = &[
    "EPSG:3857",
    "EPSG:102100",
    "EPSG:102113",
    "EPSG:900913",
    "http://www.opengis.net/def/crs/EPSG/0/3857",
    "http://www.opengis.net/gml/srs/epsg.xml#3857",
];

const GEOGRAPHIC_CODES: &[&str] = &[
    "CRS:84",
    "EPSG:4326",
    "urn:ogc:def:crs:EPSG::4326",
    "urn:ogc:def:crs:EPSG:6.6:4326",
    "urn:ogc:def:crs:OGC:1.3:CRS84",
    "urn:ogc:def:crs:OGC:2:84",
    "http://www.opengis.net/def/crs/OGC/1.3/CRS84",
    "http://www.opengis.net/gml/srs/epsg.xml#4326",
    "urn:x-ogc:def:crs:EPSG:4326",
];

thread_local! {
    static REGISTRY: RefCell<HashMap<String, Projection>> = RefCell::new(builtins());
}

fn builtins() -> HashMap<String, Projection> {
    let mut m = HashMap::new();
    for c in WEB_MERCATOR_CODES {
        m.insert(c.to_string(), Projection::web_mercator(c));
    }
    for c in GEOGRAPHIC_CODES {
        m.insert(c.to_string(), Projection::geographic(c));
    }
    m
}

/// Look up a projection by code.
pub fn get(code: &str) -> Option<Projection> {
    REGISTRY.with(|r| r.borrow().get(code).cloned())
}

/// Register a projection under its own code.
pub fn add(p: Projection) {
    add_as(p.code().to_string(), p);
}

/// Register a projection under an arbitrary code or alias.
/// Clears the transform cache.
pub fn add_as(code: String, p: Projection) {
    REGISTRY.with(|r| r.borrow_mut().insert(code, p));
    crate::transform::clear_cache();
}

/// Register several codes for one projection.
pub fn add_equivalent(codes: &[&str], p: &Projection) {
    for c in codes {
        add_as(c.to_string(), p.clone());
    }
}

/// Parse a proj4 definition and register it under `code`.
pub fn add_proj4_def(code: &str, def: &str, opts: ProjOptions) -> Result<Projection, String> {
    let p = Projection::from_proj4(code, def, opts)?;
    add(p.clone());
    Ok(p)
}

/// `get(code).setExtent(extent)`: replaces the extent of the projection
/// registered under `code` (projections are immutable values, so the
/// registry entry is rebuilt). `None` when `code` is unknown.
pub fn set_extent(code: &str, extent: Option<Extent>) -> Option<Projection> {
    let p = get(code)?.with_extent(extent);
    add_as(code.to_string(), p.clone());
    Some(p)
}

/// `get(code).setWorldExtent(extent)`, see [`set_extent`].
pub fn set_world_extent(code: &str, extent: Option<Extent>) -> Option<Projection> {
    let p = get(code)?.with_world_extent(extent);
    add_as(code.to_string(), p.clone());
    Some(p)
}

/// Remove all user registrations and restore the built-ins.
pub fn clear() {
    REGISTRY.with(|r| *r.borrow_mut() = builtins());
    crate::transform::clear_custom_transforms();
}

/// Whether two projections are equivalent (same code or same built-in family).
pub fn equivalent(a: &Projection, b: &Projection) -> bool {
    if a == b {
        return true;
    }
    match (a.kind(), b.kind()) {
        (Kind::WebMercator, Kind::WebMercator) | (Kind::Geographic, Kind::Geographic) => true,
        _ => false,
    }
}
