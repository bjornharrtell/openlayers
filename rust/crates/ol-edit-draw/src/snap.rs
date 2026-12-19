//! Snap (port of `ol/interaction/Snap.js`), as a pure query.
//!
//! JS differences: vertices always win over edges when one is within the
//! pixel tolerance (JS compares against the end points of the closest
//! segment); there is no intersection snapping; sources are passed to the
//! query instead of being tracked through events.

use crate::dist;
use ol_core::Coordinate;
use ol_source::{Uid, VectorSource};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapKind {
    Vertex,
    Edge,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SnapResult {
    pub coord: Coordinate,
    pub vertex_or_edge: SnapKind,
}

#[derive(Clone, Copy, Debug)]
pub struct Snap {
    pub edge: bool,
    pub vertex: bool,
    /// Tolerance in css pixels (JS default 10).
    pub pixel_tolerance: f64,
}

impl Default for Snap {
    fn default() -> Self {
        Self {
            edge: true,
            vertex: true,
            pixel_tolerance: 10.0,
        }
    }
}

impl Snap {
    pub fn new() -> Self {
        Self::default()
    }

    /// Snap `coord` to the features of `sources` at `resolution`.
    pub fn snap(
        &self,
        sources: &[&VectorSource],
        coord: Coordinate,
        resolution: f64,
    ) -> Option<SnapResult> {
        self.snap_excluding(sources, coord, resolution, &[])
    }

    /// Like [`Self::snap`], ignoring features whose uid is in `exclude`
    /// (applied to every source; meant for the single-source case, e.g.
    /// the feature being dragged).
    pub fn snap_excluding(
        &self,
        sources: &[&VectorSource],
        coord: Coordinate,
        resolution: f64,
        exclude: &[Uid],
    ) -> Option<SnapResult> {
        let tol = self.pixel_tolerance * resolution;
        let ext = [
            coord[0] - tol,
            coord[1] - tol,
            coord[0] + tol,
            coord[1] + tol,
        ];
        let mut best_v: Option<(f64, Coordinate)> = None;
        let mut best_e: Option<(f64, Coordinate)> = None;
        for src in sources {
            for (uid, f) in src.get_features_in_extent(ext) {
                if exclude.contains(&uid) {
                    continue;
                }
                let Some(g) = &f.geometry else { continue };
                if self.vertex {
                    for v in g.vertex_candidates() {
                        let d = dist(v.coord, coord);
                        if d <= tol && best_v.is_none_or(|b| d < b.0) {
                            best_v = Some((d, v.coord));
                        }
                    }
                }
                if self.edge {
                    if let Some(h) = g.closest_segment_point(coord) {
                        if h.distance <= tol && best_e.is_none_or(|b| h.distance < b.0) {
                            best_e = Some((h.distance, h.point));
                        }
                    }
                }
            }
        }
        if let Some((_, c)) = best_v {
            return Some(SnapResult {
                coord: c,
                vertex_or_edge: SnapKind::Vertex,
            });
        }
        best_e.map(|(_, c)| SnapResult {
            coord: c,
            vertex_or_edge: SnapKind::Edge,
        })
    }

    /// A closure usable as `EditCtx::snap` (queries the context's source).
    pub fn hook(
        &self,
    ) -> impl Fn(&VectorSource, Coordinate, f64, &[Uid]) -> Option<SnapResult> + '_ {
        move |src, c, res, ex| self.snap_excluding(&[src], c, res, ex)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ol_geom::geo_types::{line_string, Geometry as G};
    use ol_geom::{Feature, Geometry};

    fn src() -> VectorSource {
        let mut s = VectorSource::new();
        s.add_feature(Feature::with_geometry(Geometry::new(G::LineString(
            line_string![(x: 0.0, y: 0.0), (x: 100.0, y: 0.0)],
        ))));
        s
    }

    #[test]
    fn vertex_priority_over_edge() {
        let s = src();
        let snap = Snap::new();
        // 4 px from the vertex, 3 px from the edge: vertex wins.
        let r = snap.snap(&[&s], [4.0, 3.0], 1.0).unwrap();
        assert_eq!(r.vertex_or_edge, SnapKind::Vertex);
        assert_eq!(r.coord, [0.0, 0.0]);
    }

    #[test]
    fn edge_and_tolerance_scale_with_resolution() {
        let s = src();
        let snap = Snap::new();
        let r = snap.snap(&[&s], [50.0, 5.0], 1.0).unwrap();
        assert_eq!((r.vertex_or_edge, r.coord), (SnapKind::Edge, [50.0, 0.0]));
        assert!(snap.snap(&[&s], [50.0, 11.0], 1.0).is_none());
        // 11 map units is within 10 px at resolution 2
        assert!(snap.snap(&[&s], [50.0, 11.0], 2.0).is_some());
    }

    #[test]
    fn options_disable_kinds() {
        let s = src();
        let v_only = Snap {
            edge: false,
            ..Snap::new()
        };
        assert!(v_only.snap(&[&s], [50.0, 2.0], 1.0).is_none());
        let e_only = Snap {
            vertex: false,
            ..Snap::new()
        };
        let r = e_only.snap(&[&s], [2.0, 2.0], 1.0).unwrap();
        assert_eq!((r.vertex_or_edge, r.coord), (SnapKind::Edge, [2.0, 0.0]));
    }

    #[test]
    fn exclude_and_multiple_sources() {
        let s = src();
        let mut t = VectorSource::new();
        t.add_feature(Feature::with_geometry(Geometry::new(G::Point(
            ol_geom::geo_types::Point::new(50.0, 3.0),
        ))));
        let snap = Snap::new();
        let r = snap.snap(&[&s, &t], [50.0, 2.0], 1.0).unwrap();
        assert_eq!((r.vertex_or_edge, r.coord), (SnapKind::Vertex, [50.0, 3.0]));
        let uid = s.get_uids()[0];
        assert!(snap
            .snap_excluding(&[&s], [50.0, 2.0], 1.0, &[uid])
            .is_none());
        let h = snap.hook();
        assert!(h(&s, [50.0, 2.0], 1.0, &[]).is_some());
    }
}
