//! Draw (port of `ol/interaction/Draw.js`).
//!
//! Types: Point, LineString, Polygon, Circle, MultiPoint. As in JS, a
//! MultiPoint draw places one point per interaction. `ol_geom::Geometry`
//! has no Circle variant, so Circle sketches and results are regular
//! polygons of [`CIRCLE_SIDES`] sides centred on the first click
//! (`Draw::sketch_circle` returns the exact centre and radius).
//!
//! Click flow: first click starts (`drawstart`), each further click adds a
//! vertex. A click within `snap_tolerance` px of the first vertex
//! (Polygon) or the last vertex (LineString) finishes, provided
//! `finish_condition` holds and `min_points` is reached; the vertex count
//! reaching `max_points` also finishes. A double click finishes too.
//! Finishing with too few vertices aborts. The feature is added to the
//! source on `drawend`.
//!
//! Differences from JS: `extend_existing` is [`Draw::extend_line`] (LineString
//! only, appends at the end); `geometry_function` receives the sketch
//! coordinates (cursor included while sketching) and the type, and
//! returns a geometry; feature ids are not generated.

use crate::{dist, EditCtx};
use ol_core::interaction::{
    always, no_modifier_keys, primary_action, shift_key_only, Condition, Flow, InputEvent,
};
use ol_core::Coordinate;
use ol_geom::circle::from_circle;
use ol_geom::geo_types::{Coord, Geometry as G, LineString, MultiPoint, Point, Polygon};
use ol_geom::{Feature, Geometry};
use ol_source::Uid;

pub const CIRCLE_SIDES: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawType {
    Point,
    LineString,
    Polygon,
    Circle,
    MultiPoint,
}

/// Builds the geometry from sketch coordinates.
pub type GeometryFn = fn(&[Coordinate], DrawType) -> Geometry;

fn co(c: Coordinate) -> Coord<f64> {
    Coord { x: c[0], y: c[1] }
}

/// Default geometry function; degrades to a lower dimension while there
/// are too few coordinates (for sketches).
pub fn default_geometry(coords: &[Coordinate], t: DrawType) -> Geometry {
    let cs: Vec<Coord<f64>> = coords.iter().map(|c| co(*c)).collect();
    let g = match (t, cs.len()) {
        (_, 0) => G::LineString(LineString(vec![])),
        (DrawType::Point, _) => G::Point(Point(cs[0])),
        (DrawType::MultiPoint, _) => G::MultiPoint(MultiPoint(vec![Point(cs[0])])),
        (_, 1) => G::Point(Point(cs[0])),
        (DrawType::LineString, _) => G::LineString(LineString(cs)),
        (DrawType::Polygon, 2) => G::LineString(LineString(cs)),
        (DrawType::Polygon, _) => {
            let mut ring = cs;
            ring.push(ring[0]);
            G::Polygon(Polygon::new(LineString(ring), vec![]))
        }
        (DrawType::Circle, _) => {
            let r = dist(coords[0], coords[1]);
            if r > 0.0 {
                G::Polygon(from_circle(
                    &ol_geom::Circle::new(coords[0], r),
                    CIRCLE_SIDES,
                ))
            } else {
                G::Point(Point(cs[0]))
            }
        }
    };
    Geometry::new(g)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawEventKind {
    Start,
    End,
    Abort,
}

#[derive(Clone, Debug)]
pub struct DrawEvent {
    pub kind: DrawEventKind,
    /// The sketch feature (`Start`, `Abort`) or the finished feature.
    pub feature: Feature,
    /// Uid in the source (`End` only, when the feature was added/updated).
    pub uid: Option<Uid>,
}

pub struct Draw {
    pub draw_type: DrawType,
    pub active: bool,
    pub min_points: Option<usize>,
    pub max_points: Option<usize>,
    /// Pixels; closing distance to the first/last vertex (JS 12).
    pub snap_tolerance: f64,
    /// Pixels; max movement between down and up for a click (JS 6).
    pub click_tolerance: f64,
    /// Always draw freehand (drag) instead of click by click.
    pub freehand: bool,
    pub condition: Condition,
    pub finish_condition: Condition,
    /// Starts a freehand stroke when `freehand` is false.
    pub freehand_condition: Condition,
    pub geometry_function: GeometryFn,
    pts: Vec<Coordinate>,
    drawing: bool,
    freehand_active: bool,
    down_px: Option<Coordinate>,
    cursor: Option<Coordinate>,
    extend: Option<Uid>,
    last_finish: Option<(f64, Coordinate)>,
    events: Vec<DrawEvent>,
}

impl Draw {
    pub fn new(draw_type: DrawType) -> Self {
        Self {
            draw_type,
            active: true,
            min_points: None,
            max_points: None,
            snap_tolerance: 12.0,
            click_tolerance: 6.0,
            freehand: false,
            condition: no_modifier_keys,
            finish_condition: always,
            freehand_condition: shift_key_only,
            geometry_function: default_geometry,
            pts: vec![],
            drawing: false,
            freehand_active: false,
            down_px: None,
            cursor: None,
            extend: None,
            last_finish: None,
            events: vec![],
        }
    }

    fn min(&self) -> usize {
        let (default, floor) = match self.draw_type {
            DrawType::Point | DrawType::MultiPoint => (1, 1),
            DrawType::LineString => (2, 2),
            DrawType::Polygon => (3, 3),
            DrawType::Circle => (2, 2),
        };
        self.min_points.unwrap_or(default).max(floor)
    }

    pub fn is_drawing(&self) -> bool {
        self.drawing
    }

    /// Cursor point for the sketch overlay (snapped), if the pointer has
    /// been seen.
    pub fn sketch_point(&self) -> Option<Coordinate> {
        self.cursor
    }

    fn sketch_coords(&self) -> Vec<Coordinate> {
        let mut c = self.pts.clone();
        if let Some(p) = self.cursor {
            if !matches!(self.draw_type, DrawType::Point | DrawType::MultiPoint) {
                c.push(p);
            }
        }
        c
    }

    /// Geometry being drawn (vertices plus the cursor), for rendering.
    pub fn sketch_geometry(&self) -> Option<Geometry> {
        self.drawing
            .then(|| (self.geometry_function)(&self.sketch_coords(), self.draw_type))
    }

    /// Centre and radius of the Circle sketch.
    pub fn sketch_circle(&self) -> Option<ol_geom::Circle> {
        if !self.drawing || self.draw_type != DrawType::Circle {
            return None;
        }
        let c = *self.pts.first()?;
        Some(ol_geom::Circle::new(c, dist(c, self.cursor.unwrap_or(c))))
    }

    /// Drain queued `drawstart`/`drawend`/`drawabort` events.
    pub fn take_events(&mut self) -> Vec<DrawEvent> {
        std::mem::take(&mut self.events)
    }

    fn sketch_feature(&self) -> Feature {
        Feature::with_geometry((self.geometry_function)(
            &self.sketch_coords(),
            self.draw_type,
        ))
    }

    fn start(&mut self, first: Coordinate) {
        self.pts = vec![first];
        self.drawing = true;
        self.cursor = Some(first);
        let feature = self.sketch_feature();
        self.events.push(DrawEvent {
            kind: DrawEventKind::Start,
            feature,
            uid: None,
        });
    }

    /// Continue an existing LineString feature of the source by appending
    /// vertices to its end. Returns false if it is not a LineString.
    pub fn extend_line(&mut self, ctx: &EditCtx, uid: Uid) -> bool {
        let Some(G::LineString(l)) = ctx
            .source
            .get_feature(uid)
            .and_then(|f| f.geometry.as_ref())
            .map(|g| &g.geom)
        else {
            return false;
        };
        if self.draw_type != DrawType::LineString || self.drawing || l.0.is_empty() {
            return false;
        }
        let pts: Vec<Coordinate> = l.0.iter().map(|c| [c.x, c.y]).collect();
        self.start(pts[0]);
        self.pts = pts;
        self.extend = Some(uid);
        true
    }

    fn reset(&mut self) {
        self.pts.clear();
        self.drawing = false;
        self.freehand_active = false;
        self.extend = None;
    }

    /// Abort the current drawing (`drawabort`); the source is unchanged.
    pub fn abort_drawing(&mut self) {
        if !self.drawing {
            return;
        }
        let feature = self.sketch_feature();
        self.reset();
        self.events.push(DrawEvent {
            kind: DrawEventKind::Abort,
            feature,
            uid: None,
        });
    }

    /// Finish with the vertices placed so far (`finishDrawing`); aborts
    /// when there are fewer than the minimum.
    pub fn finish_drawing(&mut self, ctx: &mut EditCtx) {
        let pts = self.pts.clone();
        self.finish(ctx, pts);
    }

    /// Remove the last placed vertex; aborts when none are left.
    pub fn remove_last_point(&mut self) {
        if !self.drawing {
            return;
        }
        self.pts.pop();
        if self.pts.is_empty() {
            self.abort_drawing();
        }
    }

    /// Finish with `coords` as the final vertices.
    fn finish(&mut self, ctx: &mut EditCtx, coords: Vec<Coordinate>) {
        if !self.drawing {
            return;
        }
        if coords.len() < self.min() {
            self.abort_drawing();
            return;
        }
        let feature = Feature::with_geometry((self.geometry_function)(&coords, self.draw_type));
        let uid = match self.extend {
            Some(u) => {
                let g = feature.geometry.clone();
                ctx.source.update_feature(u, |f| f.geometry = g).map(|_| u)
            }
            None => ctx.source.add_feature(feature.clone()),
        };
        self.reset();
        self.events.push(DrawEvent {
            kind: DrawEventKind::End,
            feature,
            uid,
        });
    }

    fn finish_pts(&mut self, ctx: &mut EditCtx) {
        let pts = self.pts.clone();
        self.finish(ctx, pts);
    }

    fn at_finish(&self, ctx: &EditCtx, px: Coordinate) -> bool {
        if self.pts.len() < self.min() {
            return false;
        }
        let target = match self.draw_type {
            DrawType::Polygon => self.pts[0],
            DrawType::LineString => self.pts[self.pts.len() - 1],
            _ => return false,
        };
        dist(ctx.coord_to_pixel(target), px) <= self.snap_tolerance
    }

    fn add_vertex(&mut self, ctx: &mut EditCtx, coord: Coordinate) {
        if let Some(last) = self.pts.last() {
            if dist(ctx.coord_to_pixel(*last), ctx.coord_to_pixel(coord)) < 1.0 {
                return;
            }
        }
        self.pts.push(coord);
        if self.max_points.is_some_and(|m| self.pts.len() >= m) {
            self.finish_pts(ctx);
        }
    }

    fn has_vertices(&self) -> bool {
        matches!(self.draw_type, DrawType::LineString | DrawType::Polygon)
    }

    fn click(&mut self, ctx: &mut EditCtx, px: Coordinate, time: f64, finish_ok: bool) {
        let coord = ctx.snapped(ctx.pixel_to_coord(px), &[]);
        if let Some((t, p)) = self.last_finish {
            // second click of a double click that already finished
            if time - t < 500.0 && dist(p, px) <= self.click_tolerance {
                return;
            }
        }
        match self.draw_type {
            DrawType::Point | DrawType::MultiPoint => {
                self.start(coord);
                self.finish_pts(ctx);
            }
            DrawType::Circle => {
                if self.drawing {
                    let c = vec![self.pts[0], coord];
                    self.finish(ctx, c);
                } else {
                    self.start(coord);
                }
            }
            DrawType::LineString | DrawType::Polygon => {
                if !self.drawing {
                    self.start(coord);
                } else if self.at_finish(ctx, px) {
                    // A finish click that fails finish_condition does nothing.
                    if finish_ok {
                        self.finish_pts(ctx);
                    }
                } else {
                    self.add_vertex(ctx, coord);
                }
            }
        }
    }

    pub fn handle_event(&mut self, ev: &InputEvent, ctx: &mut EditCtx) -> Flow {
        if !self.active {
            return Flow::Continue;
        }
        match ev {
            InputEvent::PointerDown(p) => {
                if !primary_action(ev) {
                    return Flow::Continue;
                }
                self.down_px = Some(p.pos);
                let can_freehand = self.draw_type != DrawType::Point
                    && self.draw_type != DrawType::MultiPoint
                    && (self.freehand || (self.freehand_condition)(ev));
                if can_freehand && !self.drawing {
                    let coord = ctx.snapped(ctx.pixel_to_coord(p.pos), &[]);
                    self.start(coord);
                    self.freehand_active = true;
                    return Flow::Stop;
                }
                Flow::Continue
            }
            InputEvent::PointerMove(p) => {
                let coord = ctx.snapped(ctx.pixel_to_coord(p.pos), &[]);
                self.cursor = Some(coord);
                if self.freehand_active {
                    if self.draw_type != DrawType::Circle {
                        self.add_vertex(ctx, coord);
                    }
                    return Flow::Stop;
                }
                Flow::Continue
            }
            InputEvent::PointerUp(p) => {
                if self.freehand_active {
                    let coord = ctx.snapped(ctx.pixel_to_coord(p.pos), &[]);
                    let mut pts = self.pts.clone();
                    if self.draw_type == DrawType::Circle {
                        pts.push(coord);
                    }
                    self.finish(ctx, pts);
                    self.last_finish = Some((p.time, p.pos));
                    return Flow::Stop;
                }
                let Some(d) = self.down_px.take() else {
                    return Flow::Continue;
                };
                if !(self.condition)(ev)
                    || !primary_action(ev)
                    || dist(d, p.pos) > self.click_tolerance
                {
                    return Flow::Continue;
                }
                let was = self.drawing;
                let ok = (self.finish_condition)(ev);
                self.click(ctx, p.pos, p.time, ok);
                if was && !self.drawing && self.has_vertices() {
                    self.last_finish = Some((p.time, p.pos));
                }
                Flow::Continue
            }
            InputEvent::DblClick(d) => {
                if self.drawing {
                    self.finish_pts(ctx);
                    self.last_finish = Some((d.time, d.pos));
                    Flow::Stop
                } else if self.last_finish.is_some_and(|(t, _)| d.time - t < 500.0) {
                    Flow::Stop
                } else {
                    Flow::Continue
                }
            }
            _ => Flow::Continue,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::*;
    use crate::Snap;
    use ol_core::interaction::Modifiers;
    use ol_source::VectorSource;

    const N: Modifiers = Modifiers::NONE;

    fn click(d: &mut Draw, s: &mut VectorSource, c: Coordinate) {
        let v = view();
        let mut ctx = EditCtx {
            source: s,
            view: &v,
            size: SIZE,
            snap: None,
        };
        d.handle_event(&down(c, N), &mut ctx);
        d.handle_event(&up(c, N), &mut ctx);
    }

    fn feed(d: &mut Draw, s: &mut VectorSource, e: InputEvent) -> Flow {
        let v = view();
        let mut ctx = EditCtx {
            source: s,
            view: &v,
            size: SIZE,
            snap: None,
        };
        d.handle_event(&e, &mut ctx)
    }

    fn kinds(d: &mut Draw) -> Vec<DrawEventKind> {
        d.take_events().iter().map(|e| e.kind).collect()
    }

    fn geom(s: &VectorSource, i: usize) -> G<f64> {
        s.get_features()[i].geometry.clone().unwrap().geom
    }

    #[test]
    fn point_adds_feature() {
        let mut s = VectorSource::new();
        let mut d = Draw::new(DrawType::Point);
        click(&mut d, &mut s, [10.0, 20.0]);
        assert_eq!(s.len(), 1);
        assert_eq!(geom(&s, 0), G::Point(Point::new(10.0, 20.0)));
        let ev = d.take_events();
        assert_eq!(ev[0].kind, DrawEventKind::Start);
        assert_eq!(ev[1].kind, DrawEventKind::End);
        assert!(ev[1].uid.is_some());
    }

    #[test]
    fn multipoint_single_point() {
        let mut s = VectorSource::new();
        let mut d = Draw::new(DrawType::MultiPoint);
        click(&mut d, &mut s, [1.0, 2.0]);
        assert!(matches!(geom(&s, 0), G::MultiPoint(m) if m.0.len() == 1));
    }

    #[test]
    fn drag_is_not_a_click() {
        let mut s = VectorSource::new();
        let mut d = Draw::new(DrawType::Point);
        feed(&mut d, &mut s, down([0.0, 0.0], N));
        feed(&mut d, &mut s, up([30.0, 0.0], N));
        assert!(s.is_empty());
    }

    #[test]
    fn linestring_finish_on_last_point_click() {
        let mut s = VectorSource::new();
        let mut d = Draw::new(DrawType::LineString);
        click(&mut d, &mut s, [0.0, 0.0]);
        click(&mut d, &mut s, [20.0, 0.0]);
        click(&mut d, &mut s, [20.0, 20.0]);
        assert!(d.is_drawing());
        click(&mut d, &mut s, [20.0, 21.0]);
        assert!(!d.is_drawing());
        let G::LineString(l) = geom(&s, 0) else {
            panic!()
        };
        assert_eq!(l.0.len(), 3);
        assert_eq!(
            kinds(&mut d),
            vec![DrawEventKind::Start, DrawEventKind::End]
        );
    }

    #[test]
    fn linestring_finish_on_dblclick_once() {
        let mut s = VectorSource::new();
        let mut d = Draw::new(DrawType::LineString);
        click(&mut d, &mut s, [0.0, 0.0]);
        click(&mut d, &mut s, [20.0, 0.0]);
        click(&mut d, &mut s, [40.0, 0.0]);
        click(&mut d, &mut s, [40.0, 0.0]);
        feed(&mut d, &mut s, dbl([40.0, 0.0]));
        assert_eq!(s.len(), 1);
        let G::LineString(l) = geom(&s, 0) else {
            panic!()
        };
        assert_eq!(l.0.len(), 3);
    }

    #[test]
    fn polygon_closes_on_first_point() {
        let mut s = VectorSource::new();
        let mut d = Draw::new(DrawType::Polygon);
        click(&mut d, &mut s, [0.0, 0.0]);
        click(&mut d, &mut s, [30.0, 0.0]);
        click(&mut d, &mut s, [30.0, 30.0]);
        assert!(matches!(d.sketch_geometry().unwrap().geom, G::Polygon(_)));
        click(&mut d, &mut s, [5.0, 5.0]); // within 12 px of the first point
        assert!(!d.is_drawing());
        let G::Polygon(p) = geom(&s, 0) else { panic!() };
        assert_eq!(p.exterior().0.len(), 4);
        assert_eq!(p.exterior().0[0], p.exterior().0[3]);
    }

    #[test]
    fn polygon_not_closed_with_two_points() {
        let mut s = VectorSource::new();
        let mut d = Draw::new(DrawType::Polygon);
        click(&mut d, &mut s, [0.0, 0.0]);
        click(&mut d, &mut s, [30.0, 0.0]);
        click(&mut d, &mut s, [3.0, 3.0]); // near first, but only 2 points: adds
        assert!(d.is_drawing());
        click(&mut d, &mut s, [3.0, 3.0]);
        assert!(!d.is_drawing());
    }

    #[test]
    fn dblclick_with_too_few_points_aborts() {
        let mut s = VectorSource::new();
        let mut d = Draw::new(DrawType::Polygon);
        click(&mut d, &mut s, [0.0, 0.0]);
        click(&mut d, &mut s, [30.0, 0.0]);
        feed(&mut d, &mut s, dbl([30.0, 0.0]));
        assert!(s.is_empty());
        assert_eq!(
            kinds(&mut d),
            vec![DrawEventKind::Start, DrawEventKind::Abort]
        );
    }

    #[test]
    fn max_points_finishes() {
        let mut s = VectorSource::new();
        let mut d = Draw::new(DrawType::LineString);
        d.max_points = Some(2);
        click(&mut d, &mut s, [0.0, 0.0]);
        click(&mut d, &mut s, [30.0, 0.0]);
        assert_eq!(s.len(), 1);
    }

    #[test]
    fn min_points_blocks_finish_click() {
        let mut s = VectorSource::new();
        let mut d = Draw::new(DrawType::LineString);
        d.min_points = Some(4);
        click(&mut d, &mut s, [0.0, 0.0]);
        click(&mut d, &mut s, [30.0, 0.0]);
        click(&mut d, &mut s, [30.0, 30.0]);
        click(&mut d, &mut s, [60.0, 30.0]);
        assert!(d.is_drawing());
        click(&mut d, &mut s, [60.0, 30.0]);
        assert_eq!(s.len(), 1);
    }

    #[test]
    fn finish_condition_blocks() {
        let mut s = VectorSource::new();
        let mut d = Draw::new(DrawType::LineString);
        d.finish_condition = |_| false;
        click(&mut d, &mut s, [0.0, 0.0]);
        click(&mut d, &mut s, [30.0, 0.0]);
        click(&mut d, &mut s, [30.0, 0.0]);
        assert!(d.is_drawing());
        assert!(s.is_empty());
    }

    #[test]
    fn abort_and_remove_last_point() {
        let mut s = VectorSource::new();
        let mut d = Draw::new(DrawType::LineString);
        click(&mut d, &mut s, [0.0, 0.0]);
        click(&mut d, &mut s, [30.0, 0.0]);
        click(&mut d, &mut s, [60.0, 0.0]);
        d.remove_last_point();
        assert!(d.is_drawing());
        d.abort_drawing();
        assert!(s.is_empty() && !d.is_drawing());
        d.take_events();
        // 2 pts then finish click
        click(&mut d, &mut s, [0.0, 0.0]);
        click(&mut d, &mut s, [30.0, 0.0]);
        d.abort_drawing();
        assert!(s.is_empty() && !d.is_drawing());
        let k = kinds(&mut d);
        assert_eq!(k.iter().filter(|k| **k == DrawEventKind::Abort).count(), 1);
        d.abort_drawing();
        assert!(d.take_events().is_empty());
        click(&mut d, &mut s, [0.0, 0.0]);
        d.remove_last_point();
        assert!(!d.is_drawing());
    }

    #[test]
    fn circle() {
        let mut s = VectorSource::new();
        let mut d = Draw::new(DrawType::Circle);
        click(&mut d, &mut s, [0.0, 0.0]);
        feed(&mut d, &mut s, mv([10.0, 0.0]));
        let c = d.sketch_circle().unwrap();
        assert_eq!((c.center, c.radius), ([0.0, 0.0], 10.0));
        click(&mut d, &mut s, [10.0, 0.0]);
        let G::Polygon(p) = geom(&s, 0) else { panic!() };
        assert_eq!(p.exterior().0.len(), CIRCLE_SIDES + 1);
    }

    #[test]
    fn freehand_stops_propagation() {
        let mut s = VectorSource::new();
        let mut d = Draw::new(DrawType::LineString);
        d.freehand = true;
        assert_eq!(feed(&mut d, &mut s, down([0.0, 0.0], N)), Flow::Stop);
        assert_eq!(feed(&mut d, &mut s, mv([10.0, 0.0])), Flow::Stop);
        assert_eq!(feed(&mut d, &mut s, mv([20.0, 5.0])), Flow::Stop);
        assert_eq!(feed(&mut d, &mut s, up([20.0, 5.0], N)), Flow::Stop);
        let G::LineString(l) = geom(&s, 0) else {
            panic!()
        };
        assert_eq!(l.0.len(), 3);
    }

    #[test]
    fn freehand_with_condition_only() {
        let mut s = VectorSource::new();
        let mut d = Draw::new(DrawType::Polygon);
        assert_eq!(feed(&mut d, &mut s, down([0.0, 0.0], N)), Flow::Continue);
        feed(&mut d, &mut s, up([0.0, 0.0], N));
        d.abort_drawing();
        let f = feed(&mut d, &mut s, down([0.0, 0.0], Modifiers::SHIFT));
        assert_eq!(f, Flow::Stop);
        feed(&mut d, &mut s, mv([30.0, 0.0]));
        feed(&mut d, &mut s, mv([30.0, 30.0]));
        feed(&mut d, &mut s, up([30.0, 30.0], N));
        assert!(matches!(geom(&s, 0), G::Polygon(_)));
    }

    #[test]
    fn modifier_click_ignored() {
        let mut s = VectorSource::new();
        let mut d = Draw::new(DrawType::Point);
        feed(&mut d, &mut s, down([0.0, 0.0], Modifiers::ALT_SHIFT));
        feed(&mut d, &mut s, up([0.0, 0.0], Modifiers::ALT_SHIFT));
        assert!(s.is_empty());
    }

    #[test]
    fn custom_geometry_function() {
        fn g(c: &[Coordinate], _t: DrawType) -> Geometry {
            Geometry::new(G::Point(Point::new(c[0][0] + 1.0, c[0][1])))
        }
        let mut s = VectorSource::new();
        let mut d = Draw::new(DrawType::Point);
        d.geometry_function = g;
        click(&mut d, &mut s, [1.0, 1.0]);
        assert_eq!(geom(&s, 0), G::Point(Point::new(2.0, 1.0)));
    }

    #[test]
    fn snap_hook_applies() {
        let mut s = VectorSource::new();
        s.add_feature(Feature::with_geometry(Geometry::new(G::Point(Point::new(
            50.0, 50.0,
        )))));
        let snap = Snap::new();
        let hook = snap.hook();
        let v = view();
        let mut d = Draw::new(DrawType::Point);
        let mut ctx = EditCtx {
            source: &mut s,
            view: &v,
            size: SIZE,
            snap: Some(&hook),
        };
        d.handle_event(&down([47.0, 48.0], N), &mut ctx);
        d.handle_event(&up([47.0, 48.0], N), &mut ctx);
        assert_eq!(geom(&s, 1), G::Point(Point::new(50.0, 50.0)));
    }

    #[test]
    fn extend_existing_line() {
        let mut s = VectorSource::new();
        let uid = s
            .add_feature(Feature::with_geometry(Geometry::new(G::LineString(
                LineString(vec![co([0.0, 0.0]), co([20.0, 0.0])]),
            ))))
            .unwrap();
        let mut d = Draw::new(DrawType::LineString);
        let v = view();
        {
            let ctx = EditCtx {
                source: &mut s,
                view: &v,
                size: SIZE,
                snap: None,
            };
            assert!(d.extend_line(&ctx, uid));
        }
        click(&mut d, &mut s, [20.0, 30.0]);
        click(&mut d, &mut s, [20.0, 30.0]);
        assert_eq!(s.len(), 1);
        let G::LineString(l) = geom(&s, 0) else {
            panic!()
        };
        assert_eq!(l.0.len(), 3);
    }

    #[test]
    fn inactive_ignores() {
        let mut s = VectorSource::new();
        let mut d = Draw::new(DrawType::Point);
        d.active = false;
        click(&mut d, &mut s, [1.0, 1.0]);
        assert!(s.is_empty());
    }
}
