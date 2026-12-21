//! Additive style facade methods: getters and `clone()` for Fill, Stroke,
//! Circle, RegularShape, Text, Icon and Style. Child module of `vector`.
//! Colors are reported as `[r, g, b, a]` (0-255 and 0-1); the original CSS
//! string is not kept, and the style objects are immutable (no setColor).
use super::*;
use ol_render::style::{TextAlign, TextBaseline, TextPlacement};
use ol_render::{LineCap, LineJoin};

fn color_js(c: [f32; 4]) -> JsValue {
    let r = |v: f32| JsValue::from_f64((v as f64 * 255.0).round());
    Array::of4(
        &r(c[0]),
        &r(c[1]),
        &r(c[2]),
        &JsValue::from_f64(c[3] as f64),
    )
    .into()
}

fn nums_js(v: &[f32]) -> JsValue {
    v.iter()
        .map(|x| JsValue::from_f64(*x as f64))
        .collect::<Array>()
        .into()
}

fn fill_js(f: &Option<RFill>) -> JsValue {
    match f {
        Some(f) => JsFill {
            r: Reg::new(Rc::new(f.clone())),
        }
        .into(),
        None => JsValue::NULL,
    }
}

fn stroke_js(s: &Option<RStroke>) -> JsValue {
    match s {
        Some(s) => JsStroke {
            r: Reg::new(Rc::new(s.clone())),
        }
        .into(),
        None => JsValue::NULL,
    }
}

/// `createDefaultStyle(feature, resolution)`: the default style as an
/// array with one Style. (`layer.getStyle()` still returns `undefined`
/// for the default, not this function.)
pub(crate) fn default_style_array() -> Array {
    ol_web::style_spec::default_style()
        .into_iter()
        .map(|s| {
            JsValue::from(JsStyle {
                r: Reg::new(Rc::new(StyleCell {
                    style: RefCell::new(s),
                    text: RefCell::new(None),
                    geometry: RefCell::new(JsValue::NULL),
                })),
            })
        })
        .collect()
}

#[wasm_bindgen(js_class = Fill)]
impl JsFill {
    #[wasm_bindgen(js_name = getColor)]
    pub fn get_color(&self) -> JsValue {
        color_js(self.r.rc().color)
    }
    pub fn clone(&self) -> JsFill {
        JsFill {
            r: Reg::new(Rc::new((**self.r.rc()).clone())),
        }
    }
}

#[wasm_bindgen(js_class = Stroke)]
impl JsStroke {
    #[wasm_bindgen(js_name = getColor)]
    pub fn get_color(&self) -> JsValue {
        color_js(self.r.rc().color)
    }
    #[wasm_bindgen(js_name = getWidth)]
    pub fn get_width(&self) -> f64 {
        self.r.rc().width as f64
    }
    #[wasm_bindgen(js_name = getLineCap)]
    pub fn get_line_cap(&self) -> String {
        match self.r.rc().line_cap {
            LineCap::Butt => "butt",
            LineCap::Round => "round",
            LineCap::Square => "square",
        }
        .into()
    }
    #[wasm_bindgen(js_name = getLineJoin)]
    pub fn get_line_join(&self) -> String {
        match self.r.rc().line_join {
            LineJoin::Bevel => "bevel",
            LineJoin::Round => "round",
            _ => "miter",
        }
        .into()
    }
    /// The dash array, or `null` when solid.
    #[wasm_bindgen(js_name = getLineDash)]
    pub fn get_line_dash(&self) -> JsValue {
        if self.r.rc().line_dash.is_empty() {
            JsValue::NULL
        } else {
            nums_js(&self.r.rc().line_dash)
        }
    }
    #[wasm_bindgen(js_name = getLineDashOffset)]
    pub fn get_line_dash_offset(&self) -> f64 {
        self.r.rc().line_dash_offset as f64
    }
    #[wasm_bindgen(js_name = getMiterLimit)]
    pub fn get_miter_limit(&self) -> f64 {
        self.r.rc().miter_limit as f64
    }
    pub fn clone(&self) -> JsStroke {
        JsStroke {
            r: Reg::new(Rc::new((**self.r.rc()).clone())),
        }
    }
}

#[wasm_bindgen(js_class = Circle)]
impl JsCircle {
    #[wasm_bindgen(js_name = getRadius)]
    pub fn get_radius(&self) -> f64 {
        self.r.rc().radius as f64
    }
    #[wasm_bindgen(js_name = getFill)]
    pub fn get_fill(&self) -> JsValue {
        fill_js(&self.r.rc().fill)
    }
    #[wasm_bindgen(js_name = getStroke)]
    pub fn get_stroke(&self) -> JsValue {
        stroke_js(&self.r.rc().stroke)
    }
    pub fn clone(&self) -> JsCircle {
        JsCircle {
            r: Reg::new(Rc::new((**self.r.rc()).clone())),
        }
    }
}

#[wasm_bindgen(js_class = RegularShape)]
impl JsRegularShape {
    /// `undefined` when no `points` option was given.
    #[wasm_bindgen(js_name = getPoints)]
    pub fn get_points(&self) -> JsValue {
        match self.r.rc().points {
            0 => JsValue::UNDEFINED,
            n => JsValue::from_f64(n as f64),
        }
    }
    #[wasm_bindgen(js_name = getRadius)]
    pub fn get_radius(&self) -> f64 {
        self.r.rc().radius as f64
    }
    #[wasm_bindgen(js_name = getRadius2)]
    pub fn get_radius2(&self) -> JsValue {
        self.r
            .rc()
            .radius2
            .map_or(JsValue::UNDEFINED, |r| JsValue::from_f64(r as f64))
    }
    #[wasm_bindgen(js_name = getAngle)]
    pub fn get_angle(&self) -> f64 {
        self.r.rc().angle as f64
    }
    #[wasm_bindgen(js_name = getRotation)]
    pub fn get_rotation(&self) -> f64 {
        self.r.rc().rotation as f64
    }
    #[wasm_bindgen(js_name = getFill)]
    pub fn get_fill(&self) -> JsValue {
        fill_js(&self.r.rc().fill)
    }
    #[wasm_bindgen(js_name = getStroke)]
    pub fn get_stroke(&self) -> JsValue {
        stroke_js(&self.r.rc().stroke)
    }
    /// `[size, size]` in CSS pixels (radius plus stroke join).
    #[wasm_bindgen(js_name = getSize)]
    pub fn get_size(&self) -> Array {
        let s = JsValue::from_f64(ol_web::style_calc::regular_shape_size(self.r.rc()));
        Array::of2(&s, &s)
    }
    #[wasm_bindgen(js_name = getImageSize)]
    pub fn get_image_size(&self) -> Array {
        self.get_size()
    }
    #[wasm_bindgen(js_name = getOrigin)]
    pub fn get_origin(&self) -> Array {
        Array::of2(&0.into(), &0.into())
    }
    /// The center of the canvas (displacement is not supported).
    #[wasm_bindgen(js_name = getAnchor)]
    pub fn get_anchor(&self) -> Array {
        let h = JsValue::from_f64(ol_web::style_calc::regular_shape_size(self.r.rc()) / 2.0);
        Array::of2(&h, &h)
    }
    pub fn clone(&self) -> JsRegularShape {
        JsRegularShape {
            r: Reg::new(Rc::new((**self.r.rc()).clone())),
        }
    }
}

#[wasm_bindgen(js_class = Icon)]
impl JsIcon {
    pub fn clone(&self) -> JsIcon {
        JsIcon {
            r: Reg::new(Rc::new((**self.r.rc()).clone())),
        }
    }
}

fn scale_js(s: [f32; 2]) -> JsValue {
    if s[0] == s[1] {
        JsValue::from_f64(s[0] as f64)
    } else {
        nums_js(&s)
    }
}

#[wasm_bindgen(js_class = Text)]
impl JsText {
    #[wasm_bindgen(js_name = getFill)]
    pub fn get_fill(&self) -> JsValue {
        fill_js(&self.r.rc().borrow().fill)
    }
    #[wasm_bindgen(js_name = getStroke)]
    pub fn get_stroke(&self) -> JsValue {
        stroke_js(&self.r.rc().borrow().stroke)
    }
    #[wasm_bindgen(js_name = getBackgroundFill)]
    pub fn get_background_fill(&self) -> JsValue {
        fill_js(&self.r.rc().borrow().background_fill)
    }
    #[wasm_bindgen(js_name = getBackgroundStroke)]
    pub fn get_background_stroke(&self) -> JsValue {
        stroke_js(&self.r.rc().borrow().background_stroke)
    }
    #[wasm_bindgen(js_name = getOffsetX)]
    pub fn get_offset_x(&self) -> f64 {
        self.r.rc().borrow().offset_x as f64
    }
    #[wasm_bindgen(js_name = getOffsetY)]
    pub fn get_offset_y(&self) -> f64 {
        self.r.rc().borrow().offset_y as f64
    }
    /// A number when both axes are equal, else `[x, y]`.
    #[wasm_bindgen(js_name = getScale)]
    pub fn get_scale(&self) -> JsValue {
        scale_js(self.r.rc().borrow().scale)
    }
    #[wasm_bindgen(js_name = getRotation)]
    pub fn get_rotation(&self) -> f64 {
        self.r.rc().borrow().rotation as f64
    }
    #[wasm_bindgen(js_name = getRotateWithView)]
    pub fn get_rotate_with_view(&self) -> bool {
        self.r.rc().borrow().rotate_with_view
    }
    #[wasm_bindgen(js_name = setRotateWithView)]
    pub fn set_rotate_with_view(&self, v: bool) {
        self.r.rc().borrow_mut().rotate_with_view = v;
    }
    #[wasm_bindgen(js_name = getTextAlign)]
    pub fn get_text_align(&self) -> String {
        match self.r.rc().borrow().text_align {
            TextAlign::Left => "left",
            TextAlign::Right => "right",
            TextAlign::Center => "center",
            TextAlign::End => "end",
            TextAlign::Start => "start",
        }
        .into()
    }
    #[wasm_bindgen(js_name = getTextBaseline)]
    pub fn get_text_baseline(&self) -> String {
        match self.r.rc().borrow().text_baseline {
            TextBaseline::Bottom => "bottom",
            TextBaseline::Top => "top",
            TextBaseline::Middle => "middle",
            TextBaseline::Alphabetic => "alphabetic",
            TextBaseline::Hanging => "hanging",
            TextBaseline::Ideographic => "ideographic",
        }
        .into()
    }
    #[wasm_bindgen(js_name = getPlacement)]
    pub fn get_placement(&self) -> String {
        match self.r.rc().borrow().placement {
            TextPlacement::Point => "point",
            TextPlacement::Line => "line",
        }
        .into()
    }
    #[wasm_bindgen(js_name = getMaxAngle)]
    pub fn get_max_angle(&self) -> f64 {
        self.r.rc().borrow().max_angle as f64
    }
    #[wasm_bindgen(js_name = getOverflow)]
    pub fn get_overflow(&self) -> bool {
        self.r.rc().borrow().overflow
    }
    /// `[top, right, bottom, left]`.
    #[wasm_bindgen(js_name = getPadding)]
    pub fn get_padding(&self) -> JsValue {
        nums_js(&self.r.rc().borrow().padding)
    }
    pub fn clone(&self) -> JsText {
        JsText {
            r: Reg::new(Rc::new(RefCell::new(self.r.rc().borrow().clone()))),
        }
    }
}

#[wasm_bindgen(js_class = Style)]
impl JsStyle {
    #[wasm_bindgen(js_name = getFill)]
    pub fn get_fill(&self) -> JsValue {
        fill_js(&self.r.rc().style.borrow().fill)
    }
    #[wasm_bindgen(js_name = getStroke)]
    pub fn get_stroke(&self) -> JsValue {
        stroke_js(&self.r.rc().style.borrow().stroke)
    }
    /// A copy with copied fill, stroke, image and text (the geometry
    /// option is shared).
    pub fn clone(&self) -> JsStyle {
        let c = &self.r.rc();
        JsStyle {
            r: Reg::new(Rc::new(StyleCell {
                style: RefCell::new(c.style.borrow().clone()),
                text: RefCell::new(
                    c.text
                        .borrow()
                        .as_ref()
                        .map(|t| Rc::new(RefCell::new(t.borrow().clone()))),
                ),
                geometry: RefCell::new(c.geometry.borrow().clone()),
            })),
        }
    }
}
