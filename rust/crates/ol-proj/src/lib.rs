//! Projections: registry, `Projection`, transforms on top of proj4rs, with
//! pure-Rust EPSG:3857/4326 fast paths. See PORT_STATUS.md.

pub mod projection;
pub mod transform;
pub mod units;

pub use projection::{
    add, add_as, add_equivalent, add_proj4_def, clear, equivalent, get, set_extent,
    set_world_extent,
};
pub use projection::{Extent, ProjOptions, Projection};
pub use transform::{
    add_custom_transform, clear_custom_transforms, from_3857_to_lonlat, get_distance,
    get_point_resolution, get_transform, get_transform_from_projections, lonlat_to_3857, transform,
    transform_extent, transform_extent_codes,
};
pub use units::Units;

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() < tol
    }

    #[test]
    fn custom_transform_overrides_and_clears() {
        add_custom_transform(
            "EPSG:4326",
            "EPSG:9999",
            std::rc::Rc::new(|c| [c[0] * 2.0, c[1]]),
        );
        let p = Projection::geographic("EPSG:9999");
        add(p);
        assert_eq!(
            transform([1.0, 3.0], "EPSG:4326", "EPSG:9999"),
            Some([2.0, 3.0])
        );
        clear();
        assert!(get("EPSG:9999").is_none());
        assert!(get_transform("EPSG:4326", "EPSG:3857").is_some());
    }

    #[test]
    fn known_values() {
        let m = lonlat_to_3857([180.0, 0.0]);
        assert!(near(m[0], 20037508.342789244, 1e-6));
        assert!(m[1].abs() < 1e-6);
    }

    #[test]
    fn roundtrip() {
        let p = [12.5, 41.9];
        let q = from_3857_to_lonlat(lonlat_to_3857(p));
        assert!(near(p[0], q[0], 1e-9) && near(p[1], q[1], 1e-9));
    }

    #[test]
    fn builtin_aliases() {
        for c in ["EPSG:3857", "EPSG:900913", "EPSG:102113", "EPSG:102100"] {
            let p = get(c).unwrap();
            assert_eq!(p.units(), Units::Meters);
            assert!(p.is_global());
            assert!(equivalent(&p, &get("EPSG:3857").unwrap()));
        }
        for c in ["EPSG:4326", "CRS:84", "urn:ogc:def:crs:EPSG::4326"] {
            assert_eq!(get(c).unwrap().units(), Units::Degrees);
        }
        assert_eq!(get("EPSG:4326").unwrap().axis_orientation(), "neu");
        assert!(get("EPSG:nope").is_none());
    }

    #[test]
    fn meters_per_unit_of_4326() {
        let p = get("EPSG:4326").unwrap();
        assert!(near(p.meters_per_unit().unwrap(), 111319.49079327357, 1e-6));
    }

    #[test]
    fn transform_3857_4326() {
        let c = transform(
            [-12356463.478053365, 5700582.732404122],
            "EPSG:900913",
            "CRS:84",
        )
        .unwrap();
        assert!(
            near(c[0], -111.0, 1e-9) && near(c[1], 45.5, 1e-9),
            "got {c:?}"
        );
        let same = transform([1.0, 2.0], "EPSG:3857", "EPSG:900913").unwrap();
        assert_eq!(same, [1.0, 2.0]);
    }

    #[test]
    fn cache_returns_same_fn() {
        let a = get_transform("EPSG:4326", "EPSG:3857").unwrap();
        let b = get_transform("EPSG:4326", "EPSG:3857").unwrap();
        assert!(std::rc::Rc::ptr_eq(&a, &b));
    }

    #[test]
    fn register_proj4_and_transform() {
        add_proj4_def(
            "EPSG:21781",
            "+proj=somerc +lat_0=46.95240555555556 +lon_0=7.439583333333333 +k_0=1 \
             +x_0=600000 +y_0=200000 +ellps=bessel +towgs84=674.4,15.1,405.3,0,0,0,0 +units=m +no_defs",
            ProjOptions { extent: Some([485071.54, 75346.36, 828515.78, 299941.84]), ..Default::default() },
        )
        .unwrap();
        let c = transform([7.438632495, 46.951082877], "EPSG:4326", "EPSG:21781").unwrap();
        assert!(
            near(c[0], 600000.0, 3.0) && near(c[1], 200000.0, 3.0),
            "got {c:?}"
        );
        let back = transform(c, "EPSG:21781", "EPSG:4326").unwrap();
        assert!(near(back[0], 7.438632495, 1e-6));
        let m = transform(c, "EPSG:21781", "EPSG:3857").unwrap();
        assert!(near(m[0], 828_000.0, 5_000.0));
    }

    #[test]
    fn set_extent_on_registered_projection() {
        add_proj4_def(
            "EPSG:27700",
            "+proj=tmerc +lat_0=49 +lon_0=-2 +k=0.9996012717 +x_0=400000 +y_0=-100000 \
             +ellps=airy +units=m +no_defs",
            ProjOptions::default(),
        )
        .unwrap();
        assert_eq!(get("EPSG:27700").unwrap().extent(), None);
        let e = [0.0, 0.0, 700000.0, 1300000.0];
        let p = set_extent("EPSG:27700", Some(e)).unwrap();
        assert_eq!(p.extent(), Some(e));
        assert_eq!(get("EPSG:27700").unwrap().extent(), Some(e));
        let w = [-9.0, 49.0, 3.0, 61.0];
        set_world_extent("EPSG:27700", Some(w)).unwrap();
        let q = get("EPSG:27700").unwrap();
        assert_eq!((q.extent(), q.world_extent()), (Some(e), Some(w)));
        // Still transforms after the rebuild.
        assert!(transform([-2.0, 49.0], "EPSG:4326", "EPSG:27700").is_some());
        assert!(set_extent("EPSG:nope", None).is_none());
    }

    #[test]
    fn unit_only_projection() {
        let p = Projection::unit_only(
            "unit-test-pixel",
            Units::Pixels,
            None,
            ProjOptions {
                extent: Some([0.0, 0.0, 1024.0, 968.0]),
                ..Default::default()
            },
        );
        assert!(p.is_unit_only());
        add(p);
        let g = get("unit-test-pixel").unwrap();
        assert_eq!(g.units(), Units::Pixels);
        assert_eq!(g.meters_per_unit(), None);
        assert_eq!(g.extent(), Some([0.0, 0.0, 1024.0, 968.0]));
        assert_eq!(
            transform([3.0, 4.0], "unit-test-pixel", "unit-test-pixel"),
            Some([3.0, 4.0])
        );
        assert!(transform([3.0, 4.0], "unit-test-pixel", "EPSG:3857").is_none());
        assert!(transform([3.0, 4.0], "EPSG:4326", "unit-test-pixel").is_none());
        let e = set_extent("unit-test-pixel", Some([0.0, 0.0, 1.0, 1.0])).unwrap();
        assert!(e.is_unit_only());
        let m = Projection::unit_only("unit-test-m", Units::Meters, Some(2.0), Default::default());
        assert_eq!(m.meters_per_unit(), Some(2.0));
    }

    #[test]
    fn custom_transforms() {
        add(Projection::unit_only(
            "unit-test-ch",
            Units::Meters,
            None,
            Default::default(),
        ));
        assert!(transform([1.0, 2.0], "EPSG:4326", "unit-test-ch").is_none());
        add_custom_transform(
            "EPSG:4326",
            "unit-test-ch",
            std::rc::Rc::new(|c| [c[0] * 10.0, c[1] * 10.0]),
        );
        add_custom_transform(
            "unit-test-ch",
            "EPSG:4326",
            std::rc::Rc::new(|c| [c[0] / 10.0, c[1] / 10.0]),
        );
        assert_eq!(
            transform([1.0, 2.0], "EPSG:4326", "unit-test-ch"),
            Some([10.0, 20.0])
        );
        assert_eq!(
            transform([10.0, 20.0], "unit-test-ch", "EPSG:4326"),
            Some([1.0, 2.0])
        );
        let f = get_transform("EPSG:4326", "unit-test-ch").unwrap();
        let e = transform_extent([0.0, 0.0, 1.0, 2.0], &*f, 1);
        assert_eq!(e, [0.0, 0.0, 10.0, 20.0]);
    }

    #[test]
    fn extent_transform() {
        let e = transform_extent_codes(
            [-180.0, -85.0511287798, 180.0, 85.0511287798],
            "EPSG:4326",
            "EPSG:3857",
        )
        .unwrap();
        assert!(near(e[0], -20037508.342789244, 1e-3) && near(e[3], 20037508.34, 1.0));
    }

    #[test]
    fn point_resolution() {
        let p = get("EPSG:3857").unwrap();
        assert!(near(
            get_point_resolution(&p, 1.0, [0.0, 0.0], None),
            1.0,
            1e-9
        ));
        let r = get_point_resolution(&p, 1.0, [0.0, 4_000_000.0], None);
        assert!(r < 1.0 && near(r, 0.8, 0.1));
        let g = get("EPSG:4326").unwrap();
        assert_eq!(get_point_resolution(&g, 0.5, [0.0, 0.0], None), 0.5);
        let m = get_point_resolution(&g, 1.0, [0.0, 0.0], Some(Units::Meters));
        assert!(near(m, 111195.0, 200.0));
    }
}
