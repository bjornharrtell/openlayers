//! Tests, ported in spirit from the JS Select and Translate specs.

use crate::*;
use ol_core::interaction::*;
use ol_core::view::View;
use ol_geom::geo_types::{Geometry as G, LineString, Point, Polygon};
use ol_geom::{Feature, Geometry};
use ol_source::VectorSource;
use std::cell::RefCell;
use std::rc::Rc;

const SIZE: [f64; 2] = [200.0, 100.0];

fn pt(x: f64, y: f64) -> Feature {
    Feature {
        geometry: Some(Geometry::new(G::Point(Point::new(x, y)))),
        ..Default::default()
    }
}

/// Pixel of a map coordinate for the unrotated test view at the origin.
fn px(x: f64, y: f64) -> [f64; 2] {
    [100.0 + x, 50.0 - y]
}

fn down(p: [f64; 2], t: f64) -> InputEvent {
    InputEvent::PointerDown(PointerEvent::mouse(1, p, t))
}
fn mv(p: [f64; 2], t: f64) -> InputEvent {
    InputEvent::PointerMove(PointerEvent::mouse(1, p, t))
}
fn up(p: [f64; 2], t: f64) -> InputEvent {
    InputEvent::PointerUp(PointerEvent::mouse(1, p, t))
}
fn with(e: InputEvent, m: Modifiers) -> InputEvent {
    match e {
        InputEvent::PointerDown(p) => InputEvent::PointerDown(p.with_mods(m)),
        InputEvent::PointerUp(p) => InputEvent::PointerUp(p.with_mods(m)),
        InputEvent::PointerMove(p) => InputEvent::PointerMove(p.with_mods(m)),
        e => e,
    }
}

fn setup() -> (Rc<RefCell<VectorSource>>, Vec<u64>) {
    let src = Rc::new(RefCell::new(VectorSource::new()));
    let uids = {
        let mut s = src.borrow_mut();
        vec![
            s.add_feature(pt(0.0, 0.0)).unwrap(),
            s.add_feature(pt(20.0, 0.0)).unwrap(),
            s.add_feature(pt(40.0, 0.0)).unwrap(),
        ]
    };
    (src, uids)
}

fn click(i: &mut Interactions, v: &mut View, p: [f64; 2], m: Modifiers, t: f64) {
    i.handle_event(&with(down(p, t), m), v, SIZE);
    i.handle_event(&with(up(p, t + 10.0), m), v, SIZE);
}

fn select_set(
    src: &Rc<RefCell<VectorSource>>,
    f: impl FnOnce(&mut Select<SourceHit>),
) -> Interactions {
    let mut s = Select::new(SourceHit::new(1.0).with_layer(1, src.clone()));
    s.mode = SelectMode::Click;
    f(&mut s);
    let mut i = Interactions::new();
    i.push(Box::new(s));
    i
}

fn sel(i: &mut Interactions) -> &mut Select<SourceHit> {
    i.get_mut::<Select<SourceHit>>().unwrap()
}

fn h(layer: u32, uid: u64) -> Hit {
    Hit { layer, uid }
}

#[test]
fn click_selects_and_replaces() {
    let (src, u) = setup();
    let mut i = select_set(&src, |_| {});
    let mut v = View::new([0.0, 0.0], 1.0);
    click(&mut i, &mut v, px(0.0, 0.0), Modifiers::NONE, 0.0);
    assert_eq!(sel(&mut i).get_features(), vec![u[0]]);
    let evs = sel(&mut i).take_events();
    assert_eq!(evs.len(), 1);
    assert_eq!(evs[0].selected, vec![h(1, u[0])]);
    assert!(evs[0].deselected.is_empty());
    assert_eq!(evs[0].pixel, px(0.0, 0.0));
    click(&mut i, &mut v, px(20.0, 0.0), Modifiers::NONE, 100.0);
    assert_eq!(sel(&mut i).get_features(), vec![u[1]]);
    let evs = sel(&mut i).take_events();
    assert_eq!(evs[0].selected, vec![h(1, u[1])]);
    assert_eq!(evs[0].deselected, vec![h(1, u[0])]);
    assert_eq!(sel(&mut i).revision(), 2);
}

#[test]
fn click_on_empty_space_deselects() {
    let (src, _) = setup();
    let mut i = select_set(&src, |_| {});
    let mut v = View::new([0.0, 0.0], 1.0);
    click(&mut i, &mut v, px(0.0, 0.0), Modifiers::NONE, 0.0);
    sel(&mut i).take_events();
    click(&mut i, &mut v, px(-50.0, 30.0), Modifiers::NONE, 100.0);
    assert!(sel(&mut i).get_features().is_empty());
    let evs = sel(&mut i).take_events();
    assert_eq!(evs.len(), 1);
    assert_eq!(evs[0].deselected.len(), 1);
    // Clicking empty space again changes nothing and fires nothing.
    let rev = sel(&mut i).revision();
    click(&mut i, &mut v, px(-50.0, 30.0), Modifiers::NONE, 200.0);
    assert!(sel(&mut i).take_events().is_empty());
    assert_eq!(sel(&mut i).revision(), rev);
}

#[test]
fn reselecting_same_feature_fires_nothing() {
    let (src, _) = setup();
    let mut i = select_set(&src, |_| {});
    let mut v = View::new([0.0, 0.0], 1.0);
    click(&mut i, &mut v, px(0.0, 0.0), Modifiers::NONE, 0.0);
    sel(&mut i).take_events();
    click(&mut i, &mut v, px(0.0, 0.0), Modifiers::NONE, 100.0);
    assert!(sel(&mut i).take_events().is_empty());
}

#[test]
fn toggle_with_shift_multi() {
    let (src, u) = setup();
    let mut i = select_set(&src, |s| s.multi = true);
    let mut v = View::new([0.0, 0.0], 1.0);
    click(&mut i, &mut v, px(0.0, 0.0), Modifiers::SHIFT, 0.0);
    click(&mut i, &mut v, px(20.0, 0.0), Modifiers::SHIFT, 100.0);
    assert_eq!(sel(&mut i).get_features(), vec![u[0], u[1]]);
    click(&mut i, &mut v, px(0.0, 0.0), Modifiers::SHIFT, 200.0);
    assert_eq!(sel(&mut i).get_features(), vec![u[1]]);
    let evs = sel(&mut i).take_events();
    assert_eq!(evs.len(), 3);
    assert_eq!(evs[2].deselected, vec![h(1, u[0])]);
    assert!(evs[2].selected.is_empty());
    // plain click without shift replaces
    click(&mut i, &mut v, px(40.0, 0.0), Modifiers::NONE, 300.0);
    assert_eq!(sel(&mut i).get_features(), vec![u[2]]);
}

#[test]
fn multi_selects_all_features_under_pointer() {
    let (src, u) = setup();
    src.borrow_mut().add_feature(pt(0.0, 0.0)).unwrap();
    let mut i = select_set(&src, |s| s.multi = true);
    let mut v = View::new([0.0, 0.0], 1.0);
    click(&mut i, &mut v, px(0.0, 0.0), Modifiers::NONE, 0.0);
    // Topmost (newest) first.
    assert_eq!(sel(&mut i).get_features(), vec![4, u[0]]);
    // Without multi only the topmost.
    sel(&mut i).clear();
    sel(&mut i).multi = false;
    click(&mut i, &mut v, px(0.0, 0.0), Modifiers::NONE, 100.0);
    assert_eq!(sel(&mut i).get_features(), vec![4]);
}

#[test]
fn add_and_remove_conditions() {
    let (src, u) = setup();
    fn shift(e: &InputEvent) -> bool {
        e.mods().shift
    }
    fn alt(e: &InputEvent) -> bool {
        e.mods().alt
    }
    let mut i = select_set(&src, |s| {
        s.toggle_condition = select::never;
        s.add_condition = shift;
        s.remove_condition = alt;
    });
    let mut v = View::new([0.0, 0.0], 1.0);
    click(&mut i, &mut v, px(0.0, 0.0), Modifiers::SHIFT, 0.0);
    click(&mut i, &mut v, px(20.0, 0.0), Modifiers::SHIFT, 100.0);
    // add twice is a no-op
    click(&mut i, &mut v, px(20.0, 0.0), Modifiers::SHIFT, 200.0);
    assert_eq!(sel(&mut i).get_features(), vec![u[0], u[1]]);
    let alt_m = Modifiers {
        alt: true,
        ..Modifiers::NONE
    };
    click(&mut i, &mut v, px(0.0, 0.0), alt_m, 300.0);
    assert_eq!(sel(&mut i).get_features(), vec![u[1]]);
    // removing something not selected does nothing
    click(&mut i, &mut v, px(40.0, 0.0), alt_m, 400.0);
    assert_eq!(sel(&mut i).get_features(), vec![u[1]]);
    assert_eq!(sel(&mut i).take_events().len(), 3);
}

#[test]
fn layer_filter_and_topmost_layer() {
    let (a, ua) = setup();
    let (b, ub) = setup();
    let hit = SourceHit::new(1.0).with_layer(1, a).with_layer(2, b);
    let mut s = Select::new(hit);
    s.mode = SelectMode::Click;
    let mut i = Interactions::new();
    i.push(Box::new(s));
    let mut v = View::new([0.0, 0.0], 1.0);
    // Layer 2 is on top.
    click(&mut i, &mut v, px(0.0, 0.0), Modifiers::NONE, 0.0);
    assert_eq!(sel(&mut i).get_hits(), &[h(2, ub[0])]);
    sel(&mut i).layers = Some(vec![1]);
    click(&mut i, &mut v, px(0.0, 0.0), Modifiers::NONE, 100.0);
    assert_eq!(sel(&mut i).get_hits(), &[h(1, ua[0])]);
    sel(&mut i).layers = Some(vec![3]);
    click(&mut i, &mut v, px(0.0, 0.0), Modifiers::NONE, 200.0);
    assert!(sel(&mut i).get_hits().is_empty());
}

#[test]
fn filter_fn() {
    let (src, u) = setup();
    let skip = u[0];
    let mut i = select_set(&src, |s| s.filter = Some(Box::new(move |h| h.uid != skip)));
    let mut v = View::new([0.0, 0.0], 1.0);
    click(&mut i, &mut v, px(0.0, 0.0), Modifiers::NONE, 0.0);
    assert!(sel(&mut i).get_features().is_empty());
    click(&mut i, &mut v, px(20.0, 0.0), Modifiers::NONE, 100.0);
    assert_eq!(sel(&mut i).get_features(), vec![u[1]]);
}

#[test]
fn hit_tolerance_is_in_pixels() {
    let (src, u) = setup();
    let mut i = select_set(&src, |s| s.hit_tolerance = 5.0);
    sel(&mut i).hit_provider_mut().tolerance = 0.0;
    let mut v = View::new([0.0, 0.0], 2.0);
    // Resolution 2: 5 px tolerance = 10 map units. Pixel offset 4 = 8 units.
    click(&mut i, &mut v, [100.0 + 4.0, 50.0], Modifiers::NONE, 0.0);
    assert_eq!(sel(&mut i).get_features(), vec![u[0]]);
    sel(&mut i).clear();
    // 7 px (14 units) away vertically: outside
    click(&mut i, &mut v, [100.0, 50.0 + 7.0], Modifiers::NONE, 100.0);
    assert!(sel(&mut i).get_features().is_empty());
}

#[test]
fn polygon_interior_and_line_hits() {
    let src = Rc::new(RefCell::new(VectorSource::new()));
    let poly = Polygon::new(
        LineString::from(vec![
            (-10.0, -10.0),
            (10.0, -10.0),
            (10.0, 10.0),
            (-10.0, 10.0),
        ]),
        vec![],
    );
    let pu = src
        .borrow_mut()
        .add_feature(Feature {
            geometry: Some(Geometry::new(G::Polygon(poly))),
            ..Default::default()
        })
        .unwrap();
    let mut i = select_set(&src, |_| {});
    let mut v = View::new([0.0, 0.0], 1.0);
    click(&mut i, &mut v, px(3.0, 4.0), Modifiers::NONE, 0.0);
    assert_eq!(sel(&mut i).get_features(), vec![pu]);
}

#[test]
fn set_selection_clear_and_revision() {
    let (src, u) = setup();
    let mut i = select_set(&src, |_| {});
    let s = sel(&mut i);
    s.style = Some(7);
    assert_eq!(s.style, Some(7));
    s.set_selection(vec![h(1, u[2]), h(1, u[0]), h(1, u[2])]);
    assert_eq!(s.get_features(), vec![u[2], u[0]]);
    assert_eq!(s.revision(), 1);
    s.set_selection(vec![h(1, u[2]), h(1, u[0])]);
    assert_eq!(s.revision(), 1);
    s.clear();
    assert!(s.get_features().is_empty());
    assert_eq!(s.revision(), 2);
    assert!(s.take_events().is_empty());
}

#[test]
fn drag_does_not_select() {
    let (src, _) = setup();
    let mut i = select_set(&src, |_| {});
    let mut v = View::new([0.0, 0.0], 1.0);
    i.handle_event(&down(px(0.0, 0.0), 0.0), &mut v, SIZE);
    i.handle_event(&mv(px(30.0, 0.0), 5.0), &mut v, SIZE);
    i.handle_event(&up(px(0.0, 0.0), 10.0), &mut v, SIZE);
    assert!(sel(&mut i).get_features().is_empty());
}

#[test]
fn single_click_waits_and_dbl_click_cancels() {
    let (src, u) = setup();
    let mut i = select_set(&src, |s| s.mode = SelectMode::SingleClick);
    let mut v = View::new([0.0, 0.0], 1.0);
    click(&mut i, &mut v, px(0.0, 0.0), Modifiers::NONE, 0.0);
    assert!(sel(&mut i).get_features().is_empty());
    i.tick(300.0, &mut v, SIZE);
    assert_eq!(sel(&mut i).get_features(), vec![u[0]]);
    sel(&mut i).clear();
    click(&mut i, &mut v, px(0.0, 0.0), Modifiers::NONE, 1000.0);
    i.handle_event(
        &InputEvent::DblClick(DblClickEvent {
            pos: px(0.0, 0.0),
            time: 1100.0,
            mods: Modifiers::NONE,
        }),
        &mut v,
        SIZE,
    );
    i.tick(2000.0, &mut v, SIZE);
    assert!(sel(&mut i).get_features().is_empty());
}

#[test]
fn alt_click_needs_alt() {
    let (src, u) = setup();
    let mut i = select_set(&src, |s| {
        s.mode = SelectMode::AltClick;
        s.toggle_condition = select::never;
    });
    let mut v = View::new([0.0, 0.0], 1.0);
    click(&mut i, &mut v, px(0.0, 0.0), Modifiers::NONE, 0.0);
    i.tick(500.0, &mut v, SIZE);
    assert!(sel(&mut i).get_features().is_empty());
    let alt = Modifiers {
        alt: true,
        ..Modifiers::NONE
    };
    click(&mut i, &mut v, px(0.0, 0.0), alt, 1000.0);
    i.tick(1500.0, &mut v, SIZE);
    assert_eq!(sel(&mut i).get_features(), vec![u[0]]);
}

#[test]
fn pointer_move_mode_selects_on_hover() {
    let (src, u) = setup();
    let mut i = select_set(&src, |s| s.mode = SelectMode::PointerMove);
    let mut v = View::new([0.0, 0.0], 1.0);
    i.handle_event(&mv(px(20.0, 0.0), 0.0), &mut v, SIZE);
    assert_eq!(sel(&mut i).get_features(), vec![u[1]]);
    i.handle_event(&mv(px(-60.0, 20.0), 5.0), &mut v, SIZE);
    assert!(sel(&mut i).get_features().is_empty());
    // clicking does nothing in this mode
    click(&mut i, &mut v, px(0.0, 0.0), Modifiers::NONE, 100.0);
    assert!(sel(&mut i).get_features().is_empty());
}

#[test]
fn inactive_select_ignores_events() {
    let (src, _) = setup();
    let mut i = select_set(&src, |_| {});
    sel(&mut i).set_active(false);
    let mut v = View::new([0.0, 0.0], 1.0);
    click(&mut i, &mut v, px(0.0, 0.0), Modifiers::NONE, 0.0);
    assert!(sel(&mut i).get_features().is_empty());
}

// ---- Translate ----

fn translate_set(
    src: &Rc<RefCell<VectorSource>>,
    f: impl FnOnce(&mut Translate<SourceHit>),
) -> Interactions {
    let mut t = Translate::new(SourceHit::new(1.0).with_layer(1, src.clone()));
    f(&mut t);
    let mut i = Interactions::new();
    i.push(Box::new(DragPan::new(None)));
    i.push(Box::new(t));
    i
}

fn tr(i: &mut Interactions) -> &mut Translate<SourceHit> {
    i.get_mut::<Translate<SourceHit>>().unwrap()
}

fn xy(src: &Rc<RefCell<VectorSource>>, uid: u64) -> [f64; 2] {
    match &src
        .borrow()
        .get_feature(uid)
        .unwrap()
        .geometry
        .as_ref()
        .unwrap()
        .geom
    {
        G::Point(p) => [p.x(), p.y()],
        _ => unreachable!(),
    }
}

#[test]
fn translate_moves_feature_and_orders_events() {
    let (src, u) = setup();
    let mut i = translate_set(&src, |_| {});
    let mut v = View::new([0.0, 0.0], 1.0);
    assert!(i.handle_event(&down(px(20.0, 0.0), 0.0), &mut v, SIZE));
    assert!(tr(&mut i).is_translating());
    assert!(i.handle_event(&mv(px(25.0, 10.0), 5.0), &mut v, SIZE));
    assert!(i.handle_event(&mv(px(30.0, 5.0), 10.0), &mut v, SIZE));
    assert_eq!(xy(&src, u[1]), [30.0, 5.0]);
    assert!(i.handle_event(&up(px(35.0, 5.0), 15.0), &mut v, SIZE));
    assert_eq!(xy(&src, u[1]), [35.0, 5.0]);
    assert!(!tr(&mut i).is_translating());
    let evs = tr(&mut i).take_events();
    let kinds: Vec<_> = evs.iter().map(|e| e.kind).collect();
    use TranslateKind::*;
    assert_eq!(kinds, vec![Start, Translating, Translating, End]);
    assert_eq!(evs[0].delta, [0.0, 0.0]);
    assert_eq!(evs[1].delta, [5.0, 10.0]);
    assert_eq!(evs[3].delta, [15.0, 5.0]);
    assert_eq!(evs[3].coordinate, [35.0, 5.0]);
    assert_eq!(evs[3].start_coordinate, [20.0, 0.0]);
    assert_eq!(evs[3].features, vec![h(1, u[1])]);
    // other features untouched, view did not pan
    assert_eq!(xy(&src, u[0]), [0.0, 0.0]);
    assert_eq!(v.center(), [0.0, 0.0]);
}

#[test]
fn translate_reindexes_source() {
    let (src, u) = setup();
    let mut i = translate_set(&src, |_| {});
    let mut v = View::new([0.0, 0.0], 1.0);
    i.handle_event(&down(px(0.0, 0.0), 0.0), &mut v, SIZE);
    i.handle_event(&mv(px(0.0, -30.0), 5.0), &mut v, SIZE);
    i.handle_event(&up(px(0.0, -30.0), 10.0), &mut v, SIZE);
    let s = src.borrow();
    let near_new = s.get_features_in_extent([-1.0, -31.0, 1.0, -29.0]);
    assert_eq!(near_new.len(), 1);
    assert_eq!(near_new[0].0, u[0]);
    assert!(s.get_features_in_extent([-1.0, -1.0, 1.0, 1.0]).is_empty());
}

#[test]
fn down_on_empty_space_pans() {
    let (src, _) = setup();
    let mut i = translate_set(&src, |_| {});
    let mut v = View::new([0.0, 0.0], 1.0);
    assert!(!i.handle_event(&down(px(-50.0, 20.0), 0.0), &mut v, SIZE));
    assert!(!tr(&mut i).is_translating());
    i.handle_event(&mv(px(-50.0, 20.0), 1.0), &mut v, SIZE);
    i.handle_event(&mv(px(-40.0, 20.0), 5.0), &mut v, SIZE);
    assert_eq!(v.center(), [-10.0, 0.0]);
    assert!(tr(&mut i).take_events().is_empty());
}

#[test]
fn translate_only_given_features() {
    let (src, u) = setup();
    let mut i = translate_set(&src, |t| t.set_features(Some(vec![h(1, u[0]), h(1, u[1])])));
    let mut v = View::new([0.0, 0.0], 1.0);
    // not in the set
    assert!(!i.handle_event(&down(px(40.0, 0.0), 0.0), &mut v, SIZE));
    i.handle_event(&up(px(40.0, 0.0), 1.0), &mut v, SIZE);
    // in the set: the whole set moves
    assert!(i.handle_event(&down(px(20.0, 0.0), 10.0), &mut v, SIZE));
    i.handle_event(&mv(px(20.0, 10.0), 15.0), &mut v, SIZE);
    i.handle_event(&up(px(20.0, 10.0), 20.0), &mut v, SIZE);
    assert_eq!(xy(&src, u[0]), [0.0, 10.0]);
    assert_eq!(xy(&src, u[1]), [20.0, 10.0]);
    assert_eq!(xy(&src, u[2]), [40.0, 0.0]);
    let evs = tr(&mut i).take_events();
    assert_eq!(evs[0].features.len(), 2);
}

#[test]
fn translate_follows_select() {
    let (src, u) = setup();
    let hit = SourceHit::new(1.0).with_layer(1, src.clone());
    let mut s = Select::new(hit.clone());
    s.mode = SelectMode::Click;
    let mut i = Interactions::new();
    i.push(Box::new(DragPan::new(None)));
    i.push(Box::new(s));
    let mut t = Translate::new(hit);
    t.set_features(Some(vec![]));
    i.push(Box::new(t));
    let mut v = View::new([0.0, 0.0], 1.0);
    // nothing is selected: translate stays out of the way
    assert!(!i.handle_event(&down(px(0.0, 0.0), 0.0), &mut v, SIZE));
    i.handle_event(&up(px(0.0, 0.0), 10.0), &mut v, SIZE);
    assert_eq!(sel(&mut i).get_features(), vec![u[0]]);
    let selection = sel(&mut i).get_hits().to_vec();
    tr(&mut i).set_features(Some(selection));
    assert!(i.handle_event(&down(px(0.0, 0.0), 100.0), &mut v, SIZE));
}

#[test]
fn translate_layer_and_filter() {
    let (src, u) = setup();
    let mut i = translate_set(&src, |t| t.layers = Some(vec![9]));
    let mut v = View::new([0.0, 0.0], 1.0);
    assert!(!i.handle_event(&down(px(0.0, 0.0), 0.0), &mut v, SIZE));
    i.handle_event(&up(px(0.0, 0.0), 1.0), &mut v, SIZE);
    tr(&mut i).layers = None;
    let skip = u[0];
    tr(&mut i).filter = Some(Box::new(move |h| h.uid != skip));
    assert!(!i.handle_event(&down(px(0.0, 0.0), 2.0), &mut v, SIZE));
    i.handle_event(&up(px(0.0, 0.0), 3.0), &mut v, SIZE);
    tr(&mut i).filter = None;
    assert!(i.handle_event(&down(px(0.0, 0.0), 4.0), &mut v, SIZE));
}

#[test]
fn translate_with_rotated_view() {
    let (src, u) = setup();
    let mut i = translate_set(&src, |_| {});
    let mut v = View::new([0.0, 0.0], 1.0);
    v.set_rotation(std::f64::consts::FRAC_PI_2);
    let start = v.coordinate_to_pixel([0.0, 0.0], SIZE[0], SIZE[1]);
    assert!(i.handle_event(&down(start, 0.0), &mut v, SIZE));
    // pointer moves right on screen; map up axis is screen right, so the
    // feature moves +10 in y (the map pans -10 in DragPan's test)
    i.handle_event(&mv([start[0] + 10.0, start[1]], 5.0), &mut v, SIZE);
    i.handle_event(&up([start[0] + 10.0, start[1]], 10.0), &mut v, SIZE);
    let p = xy(&src, u[0]);
    assert!(p[0].abs() < 1e-9 && (p[1] - 10.0).abs() < 1e-9, "{p:?}");
    let evs = tr(&mut i).take_events();
    let d = evs.last().unwrap().delta;
    assert!(d[0].abs() < 1e-9 && (d[1] - 10.0).abs() < 1e-9);
}

#[test]
fn translate_scales_with_resolution() {
    let (src, u) = setup();
    let mut i = translate_set(&src, |t| t.hit_tolerance = 2.0);
    let mut v = View::new([0.0, 0.0], 4.0);
    // 1 px off the point: within 2 px tolerance
    assert!(i.handle_event(&down([101.0, 50.0], 0.0), &mut v, SIZE));
    i.handle_event(&up([111.0, 50.0], 5.0), &mut v, SIZE);
    assert_eq!(xy(&src, u[0]), [40.0, 0.0]);
}

#[test]
fn cancel_restores_geometry() {
    let (src, u) = setup();
    let mut i = translate_set(&src, |_| {});
    let mut v = View::new([0.0, 0.0], 1.0);
    i.handle_event(&down(px(0.0, 0.0), 0.0), &mut v, SIZE);
    i.handle_event(&mv(px(10.0, 10.0), 5.0), &mut v, SIZE);
    assert_eq!(xy(&src, u[0]), [10.0, 10.0]);
    tr(&mut i).cancel();
    assert_eq!(xy(&src, u[0]), [0.0, 0.0]);
    assert!(!tr(&mut i).is_translating());
    let evs = tr(&mut i).take_events();
    assert_eq!(evs.last().unwrap().kind, TranslateKind::End);
    assert_eq!(evs.last().unwrap().delta, [0.0, 0.0]);
    // later moves do not stop propagation
    assert!(!i.handle_event(&mv(px(30.0, 30.0), 10.0), &mut v, SIZE));
}

#[test]
fn deactivating_mid_drag_cancels() {
    let (src, u) = setup();
    let mut i = translate_set(&src, |_| {});
    let mut v = View::new([0.0, 0.0], 1.0);
    i.handle_event(&down(px(0.0, 0.0), 0.0), &mut v, SIZE);
    i.handle_event(&mv(px(10.0, 10.0), 5.0), &mut v, SIZE);
    tr(&mut i).set_active(false);
    assert_eq!(xy(&src, u[0]), [0.0, 0.0]);
}

#[test]
fn secondary_button_does_not_translate() {
    let (src, _) = setup();
    let mut i = translate_set(&src, |_| {});
    let mut v = View::new([0.0, 0.0], 1.0);
    let mut p = PointerEvent::mouse(1, px(0.0, 0.0), 0.0);
    p.button = 2;
    assert!(!i.handle_event(&InputEvent::PointerDown(p), &mut v, SIZE));
    assert!(!tr(&mut i).is_translating());
}
