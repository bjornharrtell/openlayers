use super::*;
use ol_geom::geo_types::{Geometry as G, LineString, Point};
use ol_geom::Geometry;
use std::cell::RefCell;
use std::rc::Rc;

fn pt(x: f64, y: f64) -> Feature {
    Feature::with_geometry(Geometry::new(G::Point(Point::new(x, y))))
}

fn pt_id(id: &str, x: f64, y: f64) -> Feature {
    let mut f = pt(x, y);
    f.id = Some(Id::String(id.into()));
    f
}

fn log(src: &mut VectorSource) -> Rc<RefCell<Vec<String>>> {
    let l = Rc::new(RefCell::new(Vec::new()));
    for t in [ADD_FEATURE, REMOVE_FEATURE, CHANGE_FEATURE, CLEAR, CHANGE] {
        let l2 = l.clone();
        src.on(t, move |e| l2.borrow_mut().push(e.type_.clone()));
    }
    l
}

#[test]
fn add_remove_and_empty() {
    let mut s = VectorSource::new();
    assert!(s.is_empty());
    let a = s.add_feature(pt(1.0, 1.0)).unwrap();
    let b = s.add_feature(pt(2.0, 2.0)).unwrap();
    assert_ne!(a, b);
    assert_eq!(s.len(), 2);
    assert!(s.remove_feature(a).is_some());
    assert!(s.remove_feature(a).is_none());
    assert_eq!(s.get_features().len(), 1);
    assert!(s.get_features_in_extent([0.0, 0.0, 1.5, 1.5]).is_empty());
}

#[test]
fn by_id_and_duplicates() {
    let mut s = VectorSource::new();
    let u = s.add_feature(pt_id("a", 0.0, 0.0)).unwrap();
    assert!(s.add_feature(pt_id("a", 5.0, 5.0)).is_none());
    assert_eq!(s.len(), 1);
    assert_eq!(s.get_feature_by_id(&Id::String("a".into())).unwrap().0, u);
    assert!(s.get_feature_by_id(&Id::String("b".into())).is_none());
    s.update_feature(u, |f| f.id = Some(Id::Number(3.0)));
    assert!(s.get_feature_by_id(&Id::String("a".into())).is_none());
    assert!(s.get_feature_by_id(&Id::Number(3.0)).is_some());
    s.remove_feature(u);
    assert!(s.get_feature_by_id(&Id::Number(3.0)).is_none());
}

#[test]
fn extent_query_and_extent() {
    let mut s = VectorSource::new();
    assert!(extent::is_empty(&s.get_extent()));
    s.add_features(vec![pt(0.0, 0.0), pt(10.0, 10.0), Feature::new()]);
    assert_eq!(s.len(), 3);
    assert_eq!(s.get_features_in_extent([-1.0, -1.0, 1.0, 1.0]).len(), 1);
    assert_eq!(s.get_features_in_extent([-1.0, -1.0, 11.0, 11.0]).len(), 2);
    assert_eq!(s.get_extent(), [0.0, 0.0, 10.0, 10.0]);
    let mut n = 0;
    s.for_each_feature(|_, _| -> Option<()> {
        n += 1;
        None
    });
    assert_eq!(n, 3);
    let hit = s.for_each_feature_in_extent([9.0, 9.0, 11.0, 11.0], |u, _| Some(u));
    assert!(hit.is_some());
}

#[test]
fn closest_feature() {
    let mut s = VectorSource::new();
    s.add_feature(pt_id("a", 0.0, 0.0));
    s.add_feature(pt_id("b", 10.0, 0.0));
    let mut l = Feature::with_geometry(Geometry::new(G::LineString(LineString::from(vec![
        (4.0, -5.0),
        (4.0, 5.0),
    ]))));
    l.id = Some(Id::String("l".into()));
    s.add_feature(l);
    let id_of = |r: Option<(Uid, &Feature)>| r.unwrap().1.id.clone().unwrap();
    assert_eq!(
        id_of(s.get_closest_feature_to_coordinate([1.0, 1.0], |_| true)),
        Id::String("a".into())
    );
    assert_eq!(
        id_of(s.get_closest_feature_to_coordinate([5.0, 0.0], |_| true)),
        Id::String("l".into())
    );
    assert_eq!(
        id_of(s.get_closest_feature_to_coordinate([5.0, 0.0], |f| {
            f.id != Some(Id::String("l".into()))
        })),
        Id::String("b".into())
    );
    assert!(s
        .get_closest_feature_to_coordinate([0.0, 0.0], |_| false)
        .is_none());
}

#[test]
fn events_and_revision() {
    let mut s = VectorSource::new();
    let l = log(&mut s);
    let r0 = s.revision();
    let u = s.add_feature(pt(0.0, 0.0)).unwrap();
    s.update_feature(u, |f| f.set("a", 1.into()));
    s.remove_feature(u);
    s.add_feature(pt(1.0, 1.0));
    s.clear();
    assert_eq!(
        *l.borrow(),
        [
            "addfeature",
            "change",
            "changefeature",
            "change",
            "removefeature",
            "change",
            "addfeature",
            "change",
            "clear",
            "change"
        ]
    );
    assert_eq!(s.revision(), r0 + 5);
    assert!(s.is_empty());
    assert!(extent::is_empty(&s.get_extent()));
}

#[test]
fn geometry_change_reindexes() {
    let mut s = VectorSource::new();
    let u = s.add_feature(pt(0.0, 0.0)).unwrap();
    assert_eq!(s.get_features_in_extent([-1.0, -1.0, 1.0, 1.0]).len(), 1);
    s.feature_mut(u)
        .unwrap()
        .set_geometry(Some(Geometry::new(G::Point(Point::new(50.0, 50.0)))));
    assert!(s.get_features_in_extent([-1.0, -1.0, 1.0, 1.0]).is_empty());
    assert_eq!(s.get_features_in_extent([49.0, 49.0, 51.0, 51.0]).len(), 1);
    assert_eq!(s.get_extent(), [50.0, 50.0, 50.0, 50.0]);
    s.update_feature(u, |f| f.geometry = None);
    let all = [-100.0, -100.0, 100.0, 100.0];
    assert!(s.get_features_in_extent(all).is_empty());
    assert_eq!(s.len(), 1);
    s.update_feature(u, |f| {
        f.geometry = Some(Geometry::new(G::Point(Point::new(1.0, 1.0))))
    });
    assert_eq!(s.get_features_in_extent([0.0, 0.0, 2.0, 2.0]).len(), 1);
    assert!(s.remove_feature(u).is_some());
    assert!(s.get_features_in_extent(all).is_empty());
}

const FC: &str = r#"{"type":"FeatureCollection","features":[
  {"type":"Feature","id":"a","geometry":{"type":"Point","coordinates":[1,2]},"properties":{}},
  {"type":"Feature","id":"b","geometry":{"type":"Point","coordinates":[3,4]},"properties":{}}]}"#;

#[test]
fn geojson_and_transform() {
    let s = VectorSource::from_geojson(FC).unwrap();
    assert_eq!(s.len(), 2);
    assert_eq!(s.get_extent(), [1.0, 2.0, 3.0, 4.0]);
    assert!(VectorSource::from_geojson("{nope").is_err());

    let mut s = VectorSource::new();
    s.add_geojson(
        FC,
        ReadOptions {
            transform: Some(Box::new(|c| Coord {
                x: c.x * 10.0,
                y: c.y * 10.0,
            })),
        },
    )
    .unwrap();
    assert_eq!(s.get_extent(), [10.0, 20.0, 30.0, 40.0]);
}

#[test]
fn set_from_text_replaces_and_keeps_on_error() {
    let mut s = VectorSource::new();
    s.add_feature(pt(100.0, 100.0));
    assert!(s
        .set_features_from_text("{bad", ReadOptions::default())
        .is_err());
    assert_eq!(s.len(), 1);
    let uids = s
        .set_features_from_text(FC, ReadOptions::default())
        .unwrap();
    assert_eq!(uids.len(), 2);
    assert_eq!(s.len(), 2);
}
