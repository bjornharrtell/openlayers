//! Select interaction (port of `ol/interaction/Select.js`).
//!
//! Events are queued and fetched with [`Select::take_events`], since the
//! `Interaction` trait of ol-core only returns a [`Flow`].
//!
//! Deviations from JS: ol-core has no separate click events, so a click is a
//! primary-button down and up of the same pointer within `click_tolerance`
//! css px. `singleClick` waits `single_click_delay` ms (fired by `tick`) and
//! is cancelled by a second click or a `DblClick`. The interaction never
//! stops propagation, because stopping a pointer up would starve `DragPan`.

use crate::hit::{accepted, FeatureHit, Hit, HitFilter, HitQuery, LayerId};
use ol_core::interaction::*;
use ol_core::view::View;
use ol_core::{Coordinate, Size};
use ol_source::Uid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectMode {
    Click,
    SingleClick,
    PointerMove,
    /// Single click with only alt pressed.
    AltClick,
}

/// `ol/interaction/Select.SelectEvent`.
#[derive(Clone, Debug, PartialEq)]
pub struct SelectEvent {
    /// Newly selected, in hit order.
    pub selected: Vec<Hit>,
    /// Deselected, last selected first.
    pub deselected: Vec<Hit>,
    /// Pixel of the triggering map browser event.
    pub pixel: Coordinate,
}

pub fn never(_: &InputEvent) -> bool {
    false
}

pub fn alt_key_only(e: &InputEvent) -> bool {
    let m = e.mods();
    m.alt && !(m.ctrl || m.meta) && !m.shift
}

struct Pending {
    event: InputEvent,
    pixel: Coordinate,
    time: f64,
}

pub struct Select<H: FeatureHit> {
    active: bool,
    hit: H,
    pub mode: SelectMode,
    /// Extra condition ANDed with the mode trigger.
    pub condition: Option<Condition>,
    pub toggle_condition: Condition,
    pub add_condition: Condition,
    pub remove_condition: Condition,
    pub multi: bool,
    pub layers: Option<Vec<LayerId>>,
    pub filter: Option<HitFilter>,
    /// Css pixels.
    pub hit_tolerance: f64,
    /// Opaque style handle for the selection style (applied by the host).
    pub style: Option<u32>,
    pub click_tolerance: f64,
    pub single_click_delay: f64,
    selected: Vec<Hit>,
    revision: u64,
    events: Vec<SelectEvent>,
    down: Option<(i64, Coordinate)>,
    pending: Option<Pending>,
}

impl<H: FeatureHit> Select<H> {
    pub fn new(hit: H) -> Self {
        Self {
            active: true,
            hit,
            mode: SelectMode::SingleClick,
            condition: None,
            toggle_condition: shift_key_only,
            add_condition: never,
            remove_condition: never,
            multi: false,
            layers: None,
            filter: None,
            hit_tolerance: 0.0,
            style: None,
            click_tolerance: 6.0,
            single_click_delay: 250.0,
            selected: Vec::new(),
            revision: 0,
            events: Vec::new(),
            down: None,
            pending: None,
        }
    }

    pub fn with_mode(mut self, mode: SelectMode) -> Self {
        self.mode = mode;
        self
    }

    pub fn hit_provider(&self) -> &H {
        &self.hit
    }

    pub fn hit_provider_mut(&mut self) -> &mut H {
        &mut self.hit
    }

    /// Selected features (layer and uid), in selection order.
    pub fn get_hits(&self) -> &[Hit] {
        &self.selected
    }

    /// Selected uids, in selection order.
    pub fn get_features(&self) -> Vec<Uid> {
        self.selected.iter().map(|h| h.uid).collect()
    }

    /// Incremented whenever the selected set changes.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Replace the selection without firing a select event.
    pub fn set_selection(&mut self, hits: Vec<Hit>) {
        let mut unique: Vec<Hit> = Vec::new();
        for h in hits {
            if !unique.contains(&h) {
                unique.push(h);
            }
        }
        if unique != self.selected {
            self.selected = unique;
            self.revision += 1;
        }
    }

    /// Clear the selection without firing a select event.
    pub fn clear(&mut self) {
        self.set_selection(Vec::new());
    }

    /// Whether a singleClick is waiting for its delay to elapse.
    pub fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// Drain queued select events.
    pub fn take_events(&mut self) -> Vec<SelectEvent> {
        std::mem::take(&mut self.events)
    }

    fn trigger(&mut self, ev: &InputEvent, pixel: Coordinate, time: f64, view: &View, size: Size) {
        if let Some(c) = self.condition {
            if !c(ev) {
                return;
            }
        }
        match self.mode {
            SelectMode::Click | SelectMode::PointerMove => self.apply(ev, pixel, view, size),
            SelectMode::AltClick | SelectMode::SingleClick => {
                if self.mode == SelectMode::AltClick && !alt_key_only(ev) {
                    return;
                }
                if self.pending.take().is_none() {
                    self.pending = Some(Pending {
                        event: ev.clone(),
                        pixel,
                        time,
                    });
                }
            }
        }
    }

    fn apply(&mut self, ev: &InputEvent, pixel: Coordinate, view: &View, size: Size) {
        let add = (self.add_condition)(ev);
        let remove = (self.remove_condition)(ev);
        let toggle = (self.toggle_condition)(ev);
        let set = !add && !remove && !toggle;
        let q = HitQuery {
            pixel,
            coordinate: view.pixel_to_coordinate(pixel[0], pixel[1], size[0], size[1]),
            resolution: view.resolution(),
            hit_tolerance: self.hit_tolerance,
        };
        let mut found: Vec<Hit> = self
            .hit
            .hits_at(&q)
            .into_iter()
            .filter(|h| accepted(h, &self.layers, &self.filter))
            .collect();
        if !self.multi {
            found.truncate(1);
        }
        let mut selected = Vec::new();
        let mut deselected = Vec::new();
        if set {
            for i in (0..self.selected.len()).rev() {
                let h = self.selected[i];
                if let Some(p) = found.iter().position(|f| *f == h) {
                    found.remove(p);
                } else {
                    self.selected.remove(i);
                    deselected.push(h);
                }
            }
            selected = found;
        } else {
            for h in found {
                let is_sel = self.selected.contains(&h);
                if (add || toggle) && !is_sel {
                    selected.push(h);
                } else if (remove || toggle) && is_sel {
                    deselected.push(h);
                }
            }
            self.selected.retain(|h| !deselected.contains(h));
        }
        self.selected.extend(selected.iter().copied());
        if !selected.is_empty() || !deselected.is_empty() {
            self.revision += 1;
            self.events.push(SelectEvent {
                selected,
                deselected,
                pixel,
            });
        }
    }
}

fn dist(a: Coordinate, b: Coordinate) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

impl<H: FeatureHit + 'static> Interaction for Select<H> {
    fn is_active(&self) -> bool {
        self.active
    }
    fn set_active(&mut self, active: bool) {
        self.active = active;
        if !active {
            self.pending = None;
            self.down = None;
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn handle_event(&mut self, ev: &InputEvent, ctx: &mut Ctx) -> Flow {
        match ev {
            InputEvent::PointerDown(p) => {
                self.down = (ctx.pointers.len() == 1).then_some((p.id, p.pos));
            }
            InputEvent::PointerUp(p) => {
                let down = self.down.take();
                if self.mode != SelectMode::PointerMove
                    && p.button == 0
                    && down.is_some_and(|(id, pos)| {
                        id == p.id && dist(pos, p.pos) <= self.click_tolerance
                    })
                {
                    self.trigger(ev, p.pos, p.time, ctx.view, ctx.size);
                }
            }
            InputEvent::PointerMove(p) => {
                if self
                    .down
                    .is_some_and(|(id, pos)| id == p.id && dist(pos, p.pos) > self.click_tolerance)
                {
                    self.down = None;
                }
                if self.mode == SelectMode::PointerMove
                    && ctx.pointers.is_empty()
                    && self.condition.is_none_or(|c| c(ev))
                {
                    self.apply(ev, p.pos, ctx.view, ctx.size);
                }
            }
            InputEvent::DblClick(_) => self.pending = None,
            _ => {}
        }
        Flow::Continue
    }

    fn tick(&mut self, now: f64, view: &mut View, size: Size) {
        if self
            .pending
            .as_ref()
            .is_some_and(|p| now - p.time >= self.single_click_delay)
        {
            let p = self.pending.take().expect("checked");
            self.apply(&p.event, p.pixel, view, size);
        }
    }
}
