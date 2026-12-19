//! Modify (port of `ol/interaction/Modify.js`).
//!
//! Press on a vertex (within `pixel_tolerance`) and drag to move it;
//! vertices shared by several features (same coordinate) move together.
//! Press on a segment and drag to insert a vertex there (the vertex is
//! inserted on the first move, so a plain click changes nothing). The
//! `delete_condition` (alt, by default) plus a press on a vertex removes
//! it, unless that would go below the minimum (2 vertices for lines, 3
//! for rings, 1 for multi points). Geometry changes go through
//! `update_feature`. `modifystart`/`modifyend` carry the feature uids.
//!
//! Supported: Point, MultiPoint, LineString, MultiLineString, Polygon
//! (holes), MultiPolygon. Circle is not supported because `ol_geom`
//! geometries have no Circle variant (polygon-approximated circles edit
//! as polygons). GeometryCollections are ignored.
//! Differences from JS: deletion happens on press rather than on a
//! single click release; `insert_vertex_condition` is not ported (a press
//! on a segment always inserts on drag); the vertex-hover feature is
//! exposed via [`Modify::vertex_point`] for the overlay.

use crate::{dist, geomedit, EditCtx};
use ol_core::interaction::{primary_action, Condition, Flow, InputEvent, Modifiers};
use ol_core::Coordinate;
use ol_source::Uid;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModifyEventKind {
    Start,
    End,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModifyEvent {
    pub kind: ModifyEventKind,
    pub uids: Vec<Uid>,
}

type Path = Vec<usize>;

enum Drag {
    /// Moving these vertices.
    Vertices(Vec<(Uid, Path)>),
    /// A segment was pressed; insert on first move.
    Segment {
        uid: Uid,
        chain: Path,
        segment: usize,
    },
}

pub struct Modify {
    pub active: bool,
    /// Pixels (JS default 10).
    pub pixel_tolerance: f64,
    pub condition: Condition,
    pub delete_condition: Condition,
    /// Restrict to these features (like a Select's features).
    pub only: Option<HashSet<Uid>>,
    drag: Option<Drag>,
    touched: Vec<Uid>,
    moved: bool,
    vertex: Option<Coordinate>,
    events: Vec<ModifyEvent>,
}

fn alt_only(e: &InputEvent) -> bool {
    let m: Modifiers = e.mods();
    m.alt && !m.shift && !m.ctrl && !m.meta
}

fn always_true(_: &InputEvent) -> bool {
    true
}

impl Default for Modify {
    fn default() -> Self {
        Self::new()
    }
}

impl Modify {
    pub fn new() -> Self {
        Self {
            active: true,
            pixel_tolerance: 10.0,
            condition: always_true,
            delete_condition: alt_only,
            only: None,
            drag: None,
            touched: vec![],
            moved: false,
            vertex: None,
            events: vec![],
        }
    }

    pub fn take_events(&mut self) -> Vec<ModifyEvent> {
        std::mem::take(&mut self.events)
    }

    /// Vertex or segment point under the pointer, for the overlay.
    pub fn vertex_point(&self) -> Option<Coordinate> {
        self.vertex
    }

    pub fn is_modifying(&self) -> bool {
        self.drag.is_some()
    }

    fn candidates(&self, ctx: &EditCtx, px: Coordinate) -> Vec<(Uid, ol_geom::Geometry)> {
        let c = ctx.pixel_to_coord(px);
        let t = self.pixel_tolerance * ctx.resolution() * 1.5;
        ctx.source
            .get_features_in_extent([c[0] - t, c[1] - t, c[0] + t, c[1] + t])
            .into_iter()
            .filter(|(u, _)| self.only.as_ref().is_none_or(|s| s.contains(u)))
            .filter_map(|(u, f)| f.geometry.clone().map(|g| (u, g)))
            .collect()
    }

    /// Vertices at the closest vertex within tolerance.
    fn hit_vertices(
        &self,
        ctx: &EditCtx,
        px: Coordinate,
    ) -> Option<(Coordinate, Vec<(Uid, Path)>)> {
        let cands = self.candidates(ctx, px);
        let mut best: Option<(f64, Coordinate)> = None;
        for (_, g) in &cands {
            for v in g.vertex_candidates() {
                let d = dist(ctx.coord_to_pixel(v.coord), px);
                if d <= self.pixel_tolerance && best.is_none_or(|b| d < b.0) {
                    best = Some((d, v.coord));
                }
            }
        }
        let (_, at) = best?;
        let mut hits = vec![];
        for (u, g) in &cands {
            for v in g.vertex_candidates() {
                if v.coord == at {
                    hits.push((*u, v.path));
                }
            }
        }
        Some((at, hits))
    }

    fn hit_segment(&self, ctx: &EditCtx, px: Coordinate) -> Option<(Uid, Path, usize)> {
        let coord = ctx.pixel_to_coord(px);
        let mut best: Option<(f64, Uid, Path, usize)> = None;
        for (u, g) in self.candidates(ctx, px) {
            if let Some(h) = g.closest_segment_point(coord) {
                let d = dist(ctx.coord_to_pixel(h.point), px);
                if d <= self.pixel_tolerance && best.as_ref().is_none_or(|b| d < b.0) {
                    best = Some((d, u, h.path, h.segment));
                }
            }
        }
        best.map(|b| (b.1, b.2, b.3))
    }

    fn start(&mut self, uids: Vec<Uid>) {
        self.touched = uids.clone();
        self.events.push(ModifyEvent {
            kind: ModifyEventKind::Start,
            uids,
        });
    }

    fn end(&mut self) {
        let uids = std::mem::take(&mut self.touched);
        self.events.push(ModifyEvent {
            kind: ModifyEventKind::End,
            uids,
        });
    }

    fn uids_of(hits: &[(Uid, Path)]) -> Vec<Uid> {
        let mut u: Vec<Uid> = hits.iter().map(|h| h.0).collect();
        u.sort_unstable();
        u.dedup();
        u
    }

    pub fn handle_event(&mut self, ev: &InputEvent, ctx: &mut EditCtx) -> Flow {
        if !self.active {
            return Flow::Continue;
        }
        match ev {
            InputEvent::PointerDown(p) => {
                if !primary_action(ev) || !(self.condition)(ev) || self.drag.is_some() {
                    return Flow::Continue;
                }
                if let Some((at, hits)) = self.hit_vertices(ctx, p.pos) {
                    if (self.delete_condition)(ev) {
                        return self.delete(ctx, hits);
                    }
                    self.vertex = Some(at);
                    self.start(Self::uids_of(&hits));
                    self.moved = false;
                    self.drag = Some(Drag::Vertices(hits));
                    return Flow::Stop;
                }
                if (self.delete_condition)(ev) {
                    return Flow::Continue;
                }
                if let Some((uid, chain, segment)) = self.hit_segment(ctx, p.pos) {
                    self.moved = false;
                    self.drag = Some(Drag::Segment {
                        uid,
                        chain,
                        segment,
                    });
                    return Flow::Stop;
                }
                Flow::Continue
            }
            InputEvent::PointerMove(p) => {
                if self.drag.is_none() {
                    self.vertex = self.hit_vertices(ctx, p.pos).map(|h| h.0).or_else(|| {
                        self.hit_segment(ctx, p.pos).and_then(|(u, chain, s)| {
                            let g = ctx.source.get_feature(u)?.geometry.as_ref()?;
                            let _ = (chain, s);
                            g.closest_segment_point(ctx.pixel_to_coord(p.pos))
                                .map(|h| h.point)
                        })
                    });
                    return Flow::Continue;
                }
                self.drag_to(ctx, p.pos);
                Flow::Stop
            }
            InputEvent::PointerUp(_) => {
                let Some(d) = self.drag.take() else {
                    return Flow::Continue;
                };
                if matches!(d, Drag::Vertices(_)) {
                    self.end();
                } else {
                    self.touched.clear();
                }
                self.vertex = None;
                Flow::Stop
            }
            _ => Flow::Continue,
        }
    }

    fn drag_to(&mut self, ctx: &mut EditCtx, px: Coordinate) {
        if matches!(self.drag, Some(Drag::Segment { .. })) {
            let Some(Drag::Segment {
                uid,
                chain,
                segment,
            }) = self.drag.take()
            else {
                return;
            };
            let coord = ctx.pixel_to_coord(px);
            let mut inserted = false;
            ctx.source.update_feature(uid, |f| {
                if let Some(g) = f.geometry.as_mut() {
                    inserted = geomedit::insert_vertex(&mut g.geom, &chain, segment, coord);
                }
            });
            if !inserted {
                return;
            }
            let mut path = chain;
            path.push(segment + 1);
            self.start(vec![uid]);
            self.drag = Some(Drag::Vertices(vec![(uid, path)]));
        }
        let Some(Drag::Vertices(hits)) = &self.drag else {
            return;
        };
        let uids = Self::uids_of(hits);
        let coord = ctx.snapped(ctx.pixel_to_coord(px), &uids);
        self.vertex = Some(coord);
        self.moved = true;
        for (u, path) in hits {
            ctx.source.update_feature(*u, |f| {
                if let Some(g) = f.geometry.as_mut() {
                    geomedit::set_vertex(&mut g.geom, path, coord);
                }
            });
        }
    }

    fn delete(&mut self, ctx: &mut EditCtx, hits: Vec<(Uid, Path)>) -> Flow {
        // Remove higher indices first so paths of the same line stay valid.
        let mut sorted = hits;
        sorted.sort_by(|a, b| b.cmp(a));
        let mut removed_any = false;
        let mut uids = vec![];
        for (u, path) in &sorted {
            let mut ok = false;
            let probe = ctx
                .source
                .get_feature(*u)
                .and_then(|f| f.geometry.clone())
                .map(|mut g| {
                    ok = geomedit::remove_vertex(&mut g.geom, path);
                    g
                });
            if let (true, Some(g)) = (ok, probe) {
                ctx.source.update_feature(*u, |f| f.geometry = Some(g));
                removed_any = true;
                if !uids.contains(u) {
                    uids.push(*u);
                }
            }
        }
        if !removed_any {
            return Flow::Continue;
        }
        self.start(uids);
        self.end();
        Flow::Stop
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::*;
    use crate::Snap;
    use ol_geom::circle::polygon_from_extent;
    use ol_geom::geo_types::{
        line_string, polygon, Geometry as G, MultiLineString, MultiPoint, MultiPolygon, Point,
    };
    use ol_geom::{Feature, Geometry};
    use ol_source::VectorSource;

    const N: Modifiers = Modifiers::NONE;
    const ALT: Modifiers = Modifiers {
        alt: true,
        shift: false,
        ctrl: false,
        meta: false,
    };

    fn add(s: &mut VectorSource, g: G<f64>) -> Uid {
        s.add_feature(Feature::with_geometry(Geometry::new(g)))
            .unwrap()
    }

    fn feed(m: &mut Modify, s: &mut VectorSource, e: InputEvent) -> Flow {
        let v = view();
        let mut ctx = EditCtx {
            source: s,
            view: &v,
            size: SIZE,
            snap: None,
        };
        m.handle_event(&e, &mut ctx)
    }

    fn drag(m: &mut Modify, s: &mut VectorSource, from: Coordinate, to: Coordinate) {
        feed(m, s, down(from, N));
        feed(m, s, mv(to));
        feed(m, s, up(to, N));
    }

    fn geom(s: &VectorSource, u: Uid) -> G<f64> {
        s.get_feature(u).unwrap().geometry.clone().unwrap().geom
    }

    fn line(s: &mut VectorSource) -> Uid {
        add(
            s,
            G::LineString(line_string![(x: -30.0, y: 0.0), (x: 0.0, y: 0.0), (x: 30.0, y: 0.0)]),
        )
    }

    #[test]
    fn drag_vertex_updates_index() {
        let mut s = VectorSource::new();
        let u = line(&mut s);
        let mut m = Modify::new();
        drag(&mut m, &mut s, [3.0, 2.0], [0.0, 20.0]);
        let G::LineString(l) = geom(&s, u) else {
            panic!()
        };
        assert_eq!((l.0[1].x, l.0[1].y), (0.0, 20.0));
        assert_eq!(s.get_features_in_extent([-1.0, 19.0, 1.0, 21.0]).len(), 1);
        let k: Vec<_> = m
            .take_events()
            .iter()
            .map(|e| (e.kind, e.uids.clone()))
            .collect();
        assert_eq!(
            k,
            vec![
                (ModifyEventKind::Start, vec![u]),
                (ModifyEventKind::End, vec![u])
            ]
        );
    }

    #[test]
    fn drag_segment_inserts_vertex() {
        let mut s = VectorSource::new();
        let u = line(&mut s);
        let mut m = Modify::new();
        drag(&mut m, &mut s, [-15.0, 4.0], [-15.0, 20.0]);
        let G::LineString(l) = geom(&s, u) else {
            panic!()
        };
        assert_eq!(l.0.len(), 4);
        assert_eq!((l.0[1].x, l.0[1].y), (-15.0, 20.0));
        assert_eq!(m.take_events().len(), 2);
    }

    #[test]
    fn click_on_segment_does_not_change() {
        let mut s = VectorSource::new();
        let u = line(&mut s);
        let before = geom(&s, u);
        let mut m = Modify::new();
        feed(&mut m, &mut s, down([-15.0, 2.0], N));
        feed(&mut m, &mut s, up([-15.0, 2.0], N));
        assert_eq!(geom(&s, u), before);
        assert!(m.take_events().is_empty());
    }

    #[test]
    fn far_press_ignored() {
        let mut s = VectorSource::new();
        line(&mut s);
        let mut m = Modify::new();
        assert_eq!(feed(&mut m, &mut s, down([0.0, 40.0], N)), Flow::Continue);
        assert_eq!(feed(&mut m, &mut s, mv([0.0, 50.0])), Flow::Continue);
    }

    #[test]
    fn delete_vertex_with_alt() {
        let mut s = VectorSource::new();
        let u = line(&mut s);
        let mut m = Modify::new();
        assert_eq!(feed(&mut m, &mut s, down([0.0, 1.0], ALT)), Flow::Stop);
        feed(&mut m, &mut s, up([0.0, 1.0], ALT));
        let G::LineString(l) = geom(&s, u) else {
            panic!()
        };
        assert_eq!(l.0.len(), 2);
        // now at minimum: delete is refused
        feed(&mut m, &mut s, down([30.0, 0.0], ALT));
        let G::LineString(l) = geom(&s, u) else {
            panic!()
        };
        assert_eq!(l.0.len(), 2);
    }

    #[test]
    fn minimum_ring_not_deleted() {
        let mut s = VectorSource::new();
        let u = add(
            &mut s,
            G::Polygon(polygon![(x: 0.0, y: 0.0), (x: 30.0, y: 0.0), (x: 0.0, y: 30.0)]),
        );
        let mut m = Modify::new();
        feed(&mut m, &mut s, down([30.0, 0.0], ALT));
        let G::Polygon(p) = geom(&s, u) else { panic!() };
        assert_eq!(p.exterior().0.len(), 4);
    }

    #[test]
    fn polygon_hole_vertex_and_closing_vertex() {
        let mut s = VectorSource::new();
        let u = add(
            &mut s,
            G::Polygon(polygon!(
                exterior: [(x: -40.0, y: -40.0), (x: 40.0, y: -40.0), (x: 40.0, y: 40.0), (x: -40.0, y: 40.0)],
                interiors: [[(x: -10.0, y: -10.0), (x: 10.0, y: -10.0), (x: 10.0, y: 10.0), (x: -10.0, y: 10.0)]],
            )),
        );
        let mut m = Modify::new();
        drag(&mut m, &mut s, [10.0, 10.0], [15.0, 15.0]);
        drag(&mut m, &mut s, [-40.0, -40.0], [-45.0, -45.0]);
        let G::Polygon(p) = geom(&s, u) else { panic!() };
        assert_eq!(p.interiors()[0].0[2].x, 15.0);
        assert_eq!(p.exterior().0[0], p.exterior().0[4]);
        assert_eq!(p.exterior().0[0].x, -45.0);
        // delete a hole vertex: hole is a quad, becomes a triangle
        feed(&mut m, &mut s, down([-10.0, -10.0], ALT));
        let G::Polygon(p) = geom(&s, u) else { panic!() };
        assert_eq!(p.interiors()[0].0.len(), 4);
        // insert on hole edge
        drag(&mut m, &mut s, [0.0, 15.0], [0.0, 25.0]);
    }

    #[test]
    fn multi_geometries() {
        let mut s = VectorSource::new();
        let mp = add(
            &mut s,
            G::MultiPoint(MultiPoint(vec![
                Point::new(-40.0, 0.0),
                Point::new(40.0, 0.0),
            ])),
        );
        let ml = add(
            &mut s,
            G::MultiLineString(MultiLineString(vec![
                line_string![(x: 0.0, y: 30.0), (x: 20.0, y: 30.0)],
                line_string![(x: 0.0, y: -30.0), (x: 20.0, y: -30.0)],
            ])),
        );
        let mpoly = add(
            &mut s,
            G::MultiPolygon(MultiPolygon(vec![
                polygon_from_extent(&[-30.0, 35.0, -20.0, 45.0]),
                polygon_from_extent(&[20.0, 35.0, 30.0, 45.0]),
            ])),
        );
        let mut m = Modify::new();
        drag(&mut m, &mut s, [40.0, 0.0], [41.0, 5.0]);
        drag(&mut m, &mut s, [20.0, -30.0], [25.0, -30.0]);
        drag(&mut m, &mut s, [30.0, 45.0], [35.0, 45.0]);
        let G::MultiPoint(p) = geom(&s, mp) else {
            panic!()
        };
        assert_eq!(p.0[1].x(), 41.0);
        let G::MultiLineString(l) = geom(&s, ml) else {
            panic!()
        };
        assert_eq!(l.0[1].0[1].x, 25.0);
        let G::MultiPolygon(pp) = geom(&s, mpoly) else {
            panic!()
        };
        assert!(pp.0[1].exterior().0.iter().any(|c| c.x == 35.0));
        // multipoint: delete one, then the last is kept
        feed(&mut m, &mut s, down([-40.0, 0.0], ALT));
        let G::MultiPoint(p) = geom(&s, mp) else {
            panic!()
        };
        assert_eq!(p.0.len(), 1);
        feed(&mut m, &mut s, down([41.0, 5.0], ALT));
        let G::MultiPoint(p) = geom(&s, mp) else {
            panic!()
        };
        assert_eq!(p.0.len(), 1);
    }

    #[test]
    fn restricted_to_selected_uids() {
        let mut s = VectorSource::new();
        let a = line(&mut s);
        let b = add(
            &mut s,
            G::LineString(line_string![(x: 0.0, y: 40.0), (x: 30.0, y: 40.0)]),
        );
        let mut m = Modify::new();
        m.only = Some([a].into_iter().collect());
        assert_eq!(feed(&mut m, &mut s, down([0.0, 40.0], N)), Flow::Continue);
        m.only = Some([b].into_iter().collect());
        assert_eq!(feed(&mut m, &mut s, down([0.0, 40.0], N)), Flow::Stop);
    }

    #[test]
    fn shared_vertex_moves_both() {
        let mut s = VectorSource::new();
        let a = add(
            &mut s,
            G::LineString(line_string![(x: -30.0, y: 0.0), (x: 0.0, y: 0.0)]),
        );
        let b = add(
            &mut s,
            G::LineString(line_string![(x: 0.0, y: 0.0), (x: 30.0, y: 0.0)]),
        );
        let mut m = Modify::new();
        drag(&mut m, &mut s, [0.0, 0.0], [0.0, 10.0]);
        for (u, i) in [(a, 1), (b, 0)] {
            let G::LineString(l) = geom(&s, u) else {
                panic!()
            };
            assert_eq!(l.0[i].y, 10.0);
        }
        let e = m.take_events();
        assert_eq!(e[0].uids, vec![a, b]);
    }

    #[test]
    fn snap_while_dragging_excludes_self() {
        let mut s = VectorSource::new();
        let u = line(&mut s);
        add(&mut s, G::Point(Point::new(0.0, 30.0)));
        let snap = Snap::new();
        let hook = snap.hook();
        let v = view();
        let mut m = Modify::new();
        let mut ctx = EditCtx {
            source: &mut s,
            view: &v,
            size: SIZE,
            snap: Some(&hook),
        };
        m.handle_event(&down([0.0, 0.0], N), &mut ctx);
        m.handle_event(&mv([2.0, 27.0]), &mut ctx);
        m.handle_event(&up([2.0, 27.0], N), &mut ctx);
        let G::LineString(l) = geom(&s, u) else {
            panic!()
        };
        assert_eq!((l.0[1].x, l.0[1].y), (0.0, 30.0));
    }

    #[test]
    fn hover_vertex_point_and_inactive() {
        let mut s = VectorSource::new();
        line(&mut s);
        let mut m = Modify::new();
        feed(&mut m, &mut s, mv([2.0, 2.0]));
        assert_eq!(m.vertex_point(), Some([0.0, 0.0]));
        feed(&mut m, &mut s, mv([-15.0, 3.0]));
        assert_eq!(m.vertex_point(), Some([-15.0, 0.0]));
        feed(&mut m, &mut s, mv([0.0, 50.0]));
        assert_eq!(m.vertex_point(), None);
        m.active = false;
        assert_eq!(feed(&mut m, &mut s, down([0.0, 0.0], N)), Flow::Continue);
    }
}
