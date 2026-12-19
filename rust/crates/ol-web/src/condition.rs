//! Pure `ol/events/condition` predicates over a flag snapshot of an event
//! (the JS facade fills it from the event object). Names follow
//! OpenLayers. Evaluated by `eval`.

/// What the conditions look at.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CondEvent {
    /// Event type: `click`, `singleclick`, `dblclick`, `pointermove`, ...
    pub typ: String,
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
    pub meta: bool,
    /// Pointer button (0 main).
    pub button: i32,
    /// `mouse`, `touch`, `pen`; empty means mouse.
    pub pointer_type: String,
    /// `isPrimary`; unknown counts as primary.
    pub primary: Option<bool>,
    pub target_editable: bool,
}

impl CondEvent {
    fn is_mouse(&self) -> bool {
        self.pointer_type.is_empty() || self.pointer_type == "mouse"
    }
    fn no_mods(&self) -> bool {
        !self.alt && !self.shift && !self.ctrl && !self.meta
    }
}

/// All condition names `eval` knows.
pub const NAMES: &[&str] = &[
    "always",
    "never",
    "click",
    "singleClick",
    "doubleClick",
    "pointerMove",
    "noModifierKeys",
    "altKeyOnly",
    "altShiftKeysOnly",
    "shiftKeyOnly",
    "platformModifierKey",
    "platformModifierKeyOnly",
    "mouseOnly",
    "touchOnly",
    "penOnly",
    "primaryAction",
    "mouseActionButton",
    "targetNotEditable",
];

/// Evaluate condition `name`; `None` for an unknown name. `mac` selects
/// the meta key as the platform modifier instead of ctrl.
pub fn eval(name: &str, e: &CondEvent, mac: bool) -> Option<bool> {
    let platform = if mac { e.meta } else { e.ctrl };
    Some(match name {
        "always" => true,
        "never" => false,
        "click" => e.typ == "click",
        "singleClick" => e.typ == "singleclick",
        "doubleClick" => e.typ == "dblclick",
        "pointerMove" => e.typ == "pointermove",
        "noModifierKeys" => e.no_mods(),
        "altKeyOnly" => e.alt && !e.shift && !e.ctrl && !e.meta,
        "altShiftKeysOnly" => e.alt && e.shift && !e.ctrl && !e.meta,
        "shiftKeyOnly" => e.shift && !e.alt && !e.ctrl && !e.meta,
        "platformModifierKey" => platform,
        "platformModifierKeyOnly" => platform && !e.alt && !e.shift,
        "mouseOnly" => e.is_mouse(),
        "touchOnly" => e.pointer_type == "touch",
        "penOnly" => e.pointer_type == "pen",
        "primaryAction" => e.primary.unwrap_or(true) && e.button == 0,
        "mouseActionButton" => e.button == 0,
        "targetNotEditable" => !e.target_editable,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(typ: &str) -> CondEvent {
        CondEvent {
            typ: typ.into(),
            ..Default::default()
        }
    }

    #[test]
    fn every_name_is_known() {
        for n in NAMES {
            assert!(eval(n, &ev("click"), false).is_some(), "{n}");
        }
        assert_eq!(eval("bogus", &ev("click"), false), None);
    }

    #[test]
    fn types() {
        assert_eq!(eval("click", &ev("click"), false), Some(true));
        assert_eq!(eval("click", &ev("singleclick"), false), Some(false));
        assert_eq!(eval("singleClick", &ev("singleclick"), false), Some(true));
        assert_eq!(eval("doubleClick", &ev("dblclick"), false), Some(true));
        assert_eq!(eval("pointerMove", &ev("pointermove"), false), Some(true));
        assert_eq!(eval("always", &ev("x"), false), Some(true));
        assert_eq!(eval("never", &ev("x"), false), Some(false));
    }

    #[test]
    fn modifiers() {
        let mut e = ev("click");
        assert_eq!(eval("noModifierKeys", &e, false), Some(true));
        e.shift = true;
        assert_eq!(eval("noModifierKeys", &e, false), Some(false));
        assert_eq!(eval("shiftKeyOnly", &e, false), Some(true));
        e.alt = true;
        assert_eq!(eval("shiftKeyOnly", &e, false), Some(false));
        assert_eq!(eval("altShiftKeysOnly", &e, false), Some(true));
        assert_eq!(eval("altKeyOnly", &e, false), Some(false));
        let c = CondEvent {
            ctrl: true,
            ..ev("click")
        };
        assert_eq!(eval("platformModifierKeyOnly", &c, false), Some(true));
        assert_eq!(eval("platformModifierKeyOnly", &c, true), Some(false));
        let both = CondEvent {
            ctrl: true,
            shift: true,
            ..ev("click")
        };
        assert_eq!(eval("platformModifierKeyOnly", &both, false), Some(false));
        let m = CondEvent {
            meta: true,
            ..ev("click")
        };
        assert_eq!(eval("platformModifierKey", &m, true), Some(true));
    }

    #[test]
    fn pointers_and_buttons() {
        let mut e = ev("click");
        assert_eq!(eval("mouseOnly", &e, false), Some(true));
        assert_eq!(eval("mouseActionButton", &e, false), Some(true));
        e.pointer_type = "touch".into();
        assert_eq!(eval("mouseOnly", &e, false), Some(false));
        assert_eq!(eval("touchOnly", &e, false), Some(true));
        assert_eq!(eval("primaryAction", &e, false), Some(true));
        e.primary = Some(false);
        assert_eq!(eval("primaryAction", &e, false), Some(false));
        let r = CondEvent {
            button: 2,
            ..ev("click")
        };
        assert_eq!(eval("mouseActionButton", &r, false), Some(false));
        assert_eq!(eval("primaryAction", &r, false), Some(false));
        let t = CondEvent {
            target_editable: true,
            ..ev("keydown")
        };
        assert_eq!(eval("targetNotEditable", &t, false), Some(false));
    }
}
