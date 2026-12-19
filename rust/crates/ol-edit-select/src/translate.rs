//! Translate interaction (port of `ol/interaction/Translate.js`).
//!
//! Like JS, `translatestart` fires on pointer down over a feature (delta
//! zero) and `translateend` on pointer up. The drag is hidden from the
//! interactions below (`Flow::Stop`) so `DragPan` does not pan. The delta is
//! computed in map units from the pointer coordinates, so it is correct for
//! rotated views. Features move to `original.translate(total)` on every drag
//! step, avoiding accumulated drift; the host source re-indexes through
//! `update_feature`.

use crate::hit::{accepted, FeatureEdit, FeatureHit, Hit, HitFilter, HitQuery, LayerId};
use ol_core::interaction::*;
use ol_core::view::View;
use ol_core::{Coordinate, Size};
use ol_geom::Geometry;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TranslateKind {
    Start,
    Translating,
    End,
}

/// `ol/interaction/Translate.TranslateEvent`.
#[derive(Clone, Debug, PartialEq)]
pub struct TranslateEvent {
    pub kind: TranslateKind,
    pub features: Vec<Hit>,
    /// Current map coordinate of the pointer.
    pub coordinate: Coordinate,
    /// Map coordinate where the drag started.
    pub start_coordinate: Coordinate,
    /// Total movement since the start, in map units.
    pub delta: Coordinate,
    pub pixel: Coordinate,
}

struct Drag {
    pointer: i64,
    start: Coordinate,
    last_delta: Coordinate,
    originals: Vec<(Hit, Geometry)>,
}

pub struct Translate<H: FeatureHit + FeatureEdit> {
    active: bool,
    hit: H,
    /// When set, only these features can be translated.
    features: Option<Vec<Hit>>,
    pub layers: Option<Vec<LayerId>>,
    pub filter: Option<HitFilter>,
    pub hit_tolerance: f64,
    pub condition: Condition,
    events: Vec<TranslateEvent>,
    drag: Option<Drag>,
}

impl<H: FeatureHit + FeatureEdit> Translate<H> {
    pub fn new(hit: H) -> Self {
        Self {
            active: true,
            hit,
            features: None,
            layers: None,
            filter: None,
            hit_tolerance: 0.0,
            condition: primary_action,
            events: Vec::new(),
            drag: None,
        }
    }

    pub fn hit_provider(&self) -> &H {
        &self.hit
    }

    pub fn hit_provider_mut(&mut self) -> &mut H {
        &mut self.hit
    }

    /// Restrict translation to these features (e.g. the selection), or
    /// `None` for any feature under the pointer.
    pub fn set_features(&mut self, features: Option<Vec<Hit>>) {
        self.features = features;
    }

    pub fn is_translating(&self) -> bool {
        self.drag.is_some()
    }

    pub fn take_events(&mut self) -> Vec<TranslateEvent> {
        std::mem::take(&mut self.events)
    }

    fn emit(&mut self, kind: TranslateKind, coordinate: Coordinate, pixel: Coordinate) {
        let Some(d) = &self.drag else { return };
        let ev = TranslateEvent {
            kind,
            features: d.originals.iter().map(|(h, _)| *h).collect(),
            coordinate,
            start_coordinate: d.start,
            delta: d.last_delta,
            pixel,
        };
        self.events.push(ev);
    }

    fn move_to(&mut self, delta: Coordinate) {
        let Some(d) = &mut self.drag else { return };
        d.last_delta = delta;
        for (h, g) in &d.originals {
            self.hit.set_geometry(*h, g.translate(delta[0], delta[1]));
        }
    }

    /// Abort the drag: features return to their original geometry and a
    /// `translateend` with a zero delta is queued. (JS has no cancel.)
    pub fn cancel(&mut self) {
        if self.drag.is_none() {
            return;
        }
        self.move_to([0.0, 0.0]);
        let s = self.drag.as_ref().map_or([0.0, 0.0], |d| d.start);
        self.emit(TranslateKind::End, s, [f64::NAN, f64::NAN]);
        self.drag = None;
    }

    fn feature_at(&self, pixel: Coordinate, coordinate: Coordinate, res: f64) -> Option<Hit> {
        let q = HitQuery {
            pixel,
            coordinate,
            resolution: res,
            hit_tolerance: self.hit_tolerance,
        };
        self.hit.hits_at(&q).into_iter().find(|h| {
            accepted(h, &self.layers, &self.filter)
                && self.features.as_ref().is_none_or(|f| f.contains(h))
        })
    }
}

impl<H: FeatureHit + FeatureEdit + 'static> Interaction for Translate<H> {
    fn is_active(&self) -> bool {
        self.active
    }
    fn set_active(&mut self, active: bool) {
        if !active {
            self.cancel();
        }
        self.active = active;
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn handle_event(&mut self, ie: &InputEvent, ctx: &mut Ctx) -> Flow {
        let Some(ev) = ie.pointer().copied() else {
            return Flow::Continue;
        };
        let coord = pixel_to_coordinate(ctx, ev.pos);
        match ie {
            InputEvent::PointerDown(_) => {
                if self.drag.is_some() {
                    return Flow::Stop;
                }
                if !(self.condition)(ie) {
                    return Flow::Continue;
                }
                let Some(top) = self.feature_at(ev.pos, coord, ctx.view.resolution()) else {
                    return Flow::Continue;
                };
                // A selected feature under the pointer drags the whole set.
                let targets = match &self.features {
                    Some(f) => f.clone(),
                    None => vec![top],
                };
                let originals: Vec<(Hit, Geometry)> = targets
                    .into_iter()
                    .filter_map(|h| self.hit.geometry(h).map(|g| (h, g)))
                    .collect();
                self.drag = Some(Drag {
                    pointer: ev.id,
                    start: coord,
                    last_delta: [0.0, 0.0],
                    originals,
                });
                self.emit(TranslateKind::Start, coord, ev.pos);
                Flow::Stop
            }
            InputEvent::PointerMove(_) => match &self.drag {
                Some(d) if d.pointer == ev.id => {
                    let delta = [coord[0] - d.start[0], coord[1] - d.start[1]];
                    self.move_to(delta);
                    self.emit(TranslateKind::Translating, coord, ev.pos);
                    Flow::Stop
                }
                Some(_) => Flow::Stop,
                None => Flow::Continue,
            },
            InputEvent::PointerUp(_) => match &self.drag {
                Some(d) if d.pointer == ev.id => {
                    let delta = [coord[0] - d.start[0], coord[1] - d.start[1]];
                    self.move_to(delta);
                    self.emit(TranslateKind::End, coord, ev.pos);
                    self.drag = None;
                    Flow::Stop
                }
                Some(_) => Flow::Stop,
                None => Flow::Continue,
            },
            _ => Flow::Continue,
        }
    }

    fn tick(&mut self, _now: f64, _view: &mut View, _size: Size) {}
}
