//! Flat (WebStyle) style objects -> `ol_render::style::FeatureStyle`.
//! Mirrors `ol/render/canvas/style.js` (`buildRuleSet`/`buildStyle`) for
//! the key groups used by the examples. Pure; native tested.
//!
//! Supported keys: `fill-color`; `stroke-{color,width,line-cap,line-join,
//! line-dash,line-dash-offset,miter-limit}`; `circle-{radius,fill-color,
//! stroke-*}`; `shape-{points,radius,radius2,angle,rotation,fill-color,
//! stroke-*}`; `icon-{src,anchor,anchor-x-units,anchor-y-units,
//! anchor-origin,color,opacity,scale,rotation,rotate-with-view,size,offset,
//! width,height,displacement,cross-origin,img-size}`; `text-{value,font,
//! fill-color,stroke-*,background-fill-color,background-stroke-*,
//! offset-x,offset-y,align,baseline,rotation,scale,placement,max-angle,
//! overflow,rotate-with-view,padding}`; `z-index`. Rules:
//! `{filter, style, else}`. Other keys are ignored with a warning
//! (collected in [`FlatStyle::warnings`]; the facade logs them once).
//!
//! Ordering: each flat style produces one `FeatureStyle` with its
//! `z-index` (default 0); the renderer orders a feature's styles by
//! `(z-index, position)`, and rule/array order breaks ties.
use crate::flat_expr::{parse, simple_geometry_type, zoom_for_resolution, Ctx, Expr, Val};
use ol_render::style::{
    CircleStyle, FeatureStyle, Fill, IconAnchorUnits, IconOrigin, IconStyle, ImageStyle,
    RegularShape, Rgba, Stroke, TextAlign, TextBaseline, TextPlacement, TextStyle,
};
use ol_render::{LineCap, LineJoin};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

/// Keys that are known but not supported: ignored with a warning.
const UNSUPPORTED_PREFIXES: &[&str] = &[
    "fill-pattern-",
    "stroke-pattern-",
    "stroke-offset",
    "icon-offset-origin",
    "icon-declutter-mode",
    "circle-declutter-mode",
    "shape-declutter-mode",
    "text-declutter-mode",
    "text-justify",
    "text-repeat",
    "text-keep-upright",
    "circle-opacity",
    "circle-scale",
    "circle-displacement",
    "circle-rotation",
    "circle-rotate-with-view",
    "shape-opacity",
    "shape-scale",
    "shape-displacement",
    "shape-rotate-with-view",
    "icon-opacity-",
];

const SUPPORTED: &[&str] = &[
    "fill-color",
    "stroke-color",
    "stroke-width",
    "stroke-line-cap",
    "stroke-line-join",
    "stroke-line-dash",
    "stroke-line-dash-offset",
    "stroke-miter-limit",
    "z-index",
    "circle-radius",
    "circle-fill-color",
    "circle-stroke-color",
    "circle-stroke-width",
    "circle-stroke-line-cap",
    "circle-stroke-line-join",
    "circle-stroke-line-dash",
    "circle-stroke-line-dash-offset",
    "circle-stroke-miter-limit",
    "shape-points",
    "shape-radius",
    "shape-radius2",
    "shape-angle",
    "shape-rotation",
    "shape-fill-color",
    "shape-stroke-color",
    "shape-stroke-width",
    "shape-stroke-line-cap",
    "shape-stroke-line-join",
    "shape-stroke-line-dash",
    "shape-stroke-line-dash-offset",
    "shape-stroke-miter-limit",
    "icon-src",
    "icon-anchor",
    "icon-anchor-x-units",
    "icon-anchor-y-units",
    "icon-anchor-origin",
    "icon-color",
    "icon-opacity",
    "icon-scale",
    "icon-rotation",
    "icon-rotate-with-view",
    "icon-size",
    "icon-offset",
    "icon-width",
    "icon-height",
    "icon-displacement",
    "icon-cross-origin",
    "icon-img-size",
    "text-value",
    "text-font",
    "text-fill-color",
    "text-stroke-color",
    "text-stroke-width",
    "text-stroke-line-cap",
    "text-stroke-line-join",
    "text-stroke-line-dash",
    "text-stroke-line-dash-offset",
    "text-stroke-miter-limit",
    "text-background-fill-color",
    "text-background-stroke-color",
    "text-background-stroke-width",
    "text-offset-x",
    "text-offset-y",
    "text-align",
    "text-baseline",
    "text-rotation",
    "text-scale",
    "text-placement",
    "text-max-angle",
    "text-overflow",
    "text-rotate-with-view",
    "text-padding",
];

#[derive(Debug)]
struct StyleSpec {
    props: BTreeMap<String, Expr>,
}

#[derive(Debug)]
struct Rule {
    filter: Option<Expr>,
    else_: bool,
    styles: Vec<StyleSpec>,
}

/// A parsed flat style (object, array of objects or rule array).
#[derive(Debug)]
pub struct FlatStyle {
    rules: Vec<Rule>,
    /// Unsupported or unknown keys seen while parsing (one entry each).
    pub warnings: Vec<String>,
    /// Pre-evaluated result when no expression reads the feature or view.
    constant: Option<Vec<FeatureStyle>>,
}

fn parse_spec(o: &Map<String, Value>, warnings: &mut Vec<String>) -> Result<StyleSpec, String> {
    let mut props = BTreeMap::new();
    let mut unknown = 0;
    for (k, v) in o {
        if v.is_null() {
            continue;
        }
        if !SUPPORTED.contains(&k.as_str()) {
            let kind = if UNSUPPORTED_PREFIXES.iter().any(|p| k.starts_with(p)) {
                "unsupported"
            } else {
                unknown += 1;
                "unknown"
            };
            warnings.push(format!("flat style key '{k}' is {kind}; ignored"));
            continue;
        }
        let e = parse(v).map_err(|m| format!("flat style key '{k}': {m}"))?;
        props.insert(k.clone(), e);
    }
    if props.is_empty() && unknown > 0 {
        return Err("no fill, stroke, point, or text symbolizer properties in flat style".into());
    }
    let has = |p: &str| props.keys().any(|k| k.starts_with(p));
    let symbolizer = has("fill-") && props.contains_key("fill-color")
        || has("stroke-")
        || has("text-value")
        || has("icon-src")
        || has("shape-points")
        || has("circle-radius");
    if !symbolizer && !props.is_empty() && !props.keys().all(|k| k == "z-index") {
        return Err(
            "no fill, stroke, point, or text symbolizer properties in flat style".to_string(),
        );
    }
    if props.contains_key("icon-src") && !matches!(props["icon-src"], Expr::Lit(Val::Str(_))) {
        return Err("icon-src must be a string".into());
    }
    if props.contains_key("shape-points") && !props.contains_key("shape-radius") {
        return Err("shape-points requires shape-radius".into());
    }
    Ok(StyleSpec { props })
}

fn spec_list(v: &Value, w: &mut Vec<String>) -> Result<Vec<StyleSpec>, String> {
    match v {
        Value::Object(o) => Ok(vec![parse_spec(o, w)?]),
        Value::Array(a) => a
            .iter()
            .map(|s| match s {
                Value::Object(o) => parse_spec(o, w),
                _ => Err("flat style must be an object".into()),
            })
            .collect(),
        _ => Err("flat style must be an object or an array".into()),
    }
}

impl FlatStyle {
    /// Whether `v` looks like a flat style (plain object, or non-empty
    /// array whose elements are all plain objects).
    pub fn looks_flat(v: &Value) -> bool {
        match v {
            Value::Object(_) => true,
            Value::Array(a) => !a.is_empty() && a.iter().all(Value::is_object),
            _ => false,
        }
    }

    /// Parse a flat style, flat style array or rule array. Errors are for
    /// structurally invalid styles only.
    pub fn parse(v: &Value) -> Result<FlatStyle, String> {
        let mut warnings = Vec::new();
        let mut rules = Vec::new();
        match v {
            Value::Object(o) => {
                if o.contains_key("style") && !o.keys().any(|k| SUPPORTED.contains(&k.as_str())) {
                    return Err("a rule must be inside an array".into());
                }
                rules.push(Rule {
                    filter: None,
                    else_: false,
                    styles: vec![parse_spec(o, &mut warnings)?],
                });
            }
            Value::Array(a) => {
                for item in a {
                    let Value::Object(o) = item else {
                        return Err("flat style array items must be objects".into());
                    };
                    if let Some(style) = o.get("style") {
                        let filter = match o.get("filter") {
                            None | Some(Value::Null) => None,
                            Some(f) => Some(parse(f).map_err(|m| format!("rule filter: {m}"))?),
                        };
                        rules.push(Rule {
                            filter,
                            else_: o.get("else").and_then(Value::as_bool).unwrap_or(false),
                            styles: spec_list(style, &mut warnings)?,
                        });
                    } else {
                        rules.push(Rule {
                            filter: None,
                            else_: false,
                            styles: vec![parse_spec(o, &mut warnings)?],
                        });
                    }
                }
            }
            _ => return Err("flat style must be an object or an array".into()),
        }
        warnings.sort();
        warnings.dedup();
        let mut fs = FlatStyle {
            rules,
            warnings,
            constant: None,
        };
        if !fs.uses_feature() && !fs.uses_view() {
            let empty = Map::new();
            let ctx = Ctx {
                properties: &empty,
                id: None,
                geometry_type: "",
                resolution: 1.0,
                zoom: zoom_for_resolution(1.0),
                variables: &empty,
            };
            fs.constant = Some(fs.evaluate(&ctx));
        }
        Ok(fs)
    }

    fn exprs(&self) -> impl Iterator<Item = &Expr> {
        self.rules.iter().flat_map(|r| {
            r.filter
                .iter()
                .chain(r.styles.iter().flat_map(|s| s.props.values()))
        })
    }

    pub fn uses_feature(&self) -> bool {
        self.exprs().any(Expr::uses_feature)
    }

    pub fn uses_geometry(&self) -> bool {
        self.exprs().any(Expr::uses_geometry)
    }

    pub fn uses_view(&self) -> bool {
        self.exprs().any(Expr::uses_view)
    }

    /// The styles when they do not depend on feature or view.
    pub fn constant(&self) -> Option<&Vec<FeatureStyle>> {
        self.constant.as_ref()
    }

    /// Evaluate the rules for one feature (`geometry_type` in the context
    /// may be a raw type name; it is simplified here).
    pub fn evaluate(&self, ctx: &Ctx) -> Vec<FeatureStyle> {
        let simple = simple_geometry_type(ctx.geometry_type);
        let c = Ctx {
            properties: ctx.properties,
            id: ctx.id,
            geometry_type: simple,
            resolution: ctx.resolution,
            zoom: ctx.zoom,
            variables: ctx.variables,
        };
        let mut out = Vec::new();
        let mut matched = false;
        for r in &self.rules {
            if let Some(f) = &r.filter {
                if !f.eval(&c).truthy() {
                    continue;
                }
            }
            if r.else_ && matched {
                continue;
            }
            matched = true;
            out.extend(r.styles.iter().filter_map(|s| build(s, &c)));
        }
        out
    }
}

/// Cache of parsed styles keyed by the style's JSON text.
#[derive(Default)]
pub struct FlatCache {
    map: HashMap<String, Rc<FlatStyle>>,
}

impl FlatCache {
    const MAX: usize = 256;

    pub fn get_or_parse(&mut self, v: &Value) -> Result<(Rc<FlatStyle>, bool), String> {
        let key = v.to_string();
        if let Some(s) = self.map.get(&key) {
            return Ok((s.clone(), false));
        }
        let s = Rc::new(FlatStyle::parse(v)?);
        if self.map.len() >= Self::MAX {
            self.map.clear();
        }
        self.map.insert(key, s.clone());
        Ok((s, true))
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

// ---- evaluation of one style ----

struct Q<'a> {
    spec: &'a StyleSpec,
    c: &'a Ctx<'a>,
}

fn to_rgba(c: [f64; 4]) -> Option<Rgba> {
    if c[0].is_nan() {
        return None;
    }
    Some([
        (c[0] / 255.0).clamp(0.0, 1.0) as f32,
        (c[1] / 255.0).clamp(0.0, 1.0) as f32,
        (c[2] / 255.0).clamp(0.0, 1.0) as f32,
        c[3].clamp(0.0, 1.0) as f32,
    ])
}

impl Q<'_> {
    fn val(&self, k: &str) -> Option<Val> {
        self.spec.props.get(k).map(|e| e.eval(self.c))
    }
    fn has(&self, k: &str) -> bool {
        self.spec.props.contains_key(k)
    }
    fn num(&self, k: &str) -> Option<f64> {
        self.val(k).map(|v| v.to_num()).filter(|n| n.is_finite())
    }
    fn text(&self, k: &str) -> Option<String> {
        match self.val(k)? {
            Val::Null => None,
            v => Some(v.to_text()),
        }
    }
    fn boolean(&self, k: &str) -> Option<bool> {
        self.val(k).map(|v| v.truthy())
    }
    fn nums(&self, k: &str) -> Option<Vec<f64>> {
        match self.val(k)? {
            Val::Arr(a) => Some(a.iter().map(Val::to_num).collect()),
            Val::Num(n) => Some(vec![n]),
            _ => None,
        }
    }
    fn pair(&self, k: &str) -> Option<[f32; 2]> {
        match self.nums(k)?.as_slice() {
            [a] => Some([*a as f32; 2]),
            [a, b, ..] => Some([*a as f32, *b as f32]),
            _ => None,
        }
    }
    /// `Some(None)` = the `none` color; `None` = absent/invalid.
    fn color(&self, k: &str) -> Option<Option<Rgba>> {
        self.val(k)?.to_color().map(to_rgba)
    }

    fn fill(&self, prefix: &str) -> Option<Fill> {
        self.color(&format!("{prefix}fill-color"))?
            .map(|color| Fill { color })
    }

    fn stroke(&self, prefix: &str) -> Option<Stroke> {
        let key = |s: &str| format!("{prefix}stroke-{s}");
        if !self.has(&key("color")) && !self.has(&key("width")) {
            return None;
        }
        let mut s = Stroke::default();
        match self.color(&key("color")) {
            Some(None) => return None,
            Some(Some(c)) => s.color = c,
            None => {}
        }
        if let Some(w) = self.num(&key("width")) {
            s.width = w.max(0.0) as f32;
        }
        match self.text(&key("line-cap")).as_deref() {
            Some("butt") => s.line_cap = LineCap::Butt,
            Some("round") => s.line_cap = LineCap::Round,
            Some("square") => s.line_cap = LineCap::Square,
            _ => {}
        }
        match self.text(&key("line-join")).as_deref() {
            Some("bevel") => s.line_join = LineJoin::Bevel,
            Some("round") => s.line_join = LineJoin::Round,
            Some("miter") => s.line_join = LineJoin::Miter,
            _ => {}
        }
        if let Some(d) = self.nums(&key("line-dash")) {
            s.line_dash = d.iter().map(|x| *x as f32).collect();
        }
        if let Some(x) = self.num(&key("line-dash-offset")) {
            s.line_dash_offset = x as f32;
        }
        if let Some(x) = self.num(&key("miter-limit")) {
            s.miter_limit = x as f32;
        }
        Some(s)
    }

    fn image(&self) -> Option<ImageStyle> {
        if self.has("icon-src") {
            return Some(ImageStyle::Icon(self.icon()));
        }
        if self.has("shape-points") {
            let points = self.num("shape-points")?;
            let radius = self.num("shape-radius")?;
            if points < 2.0 || radius < 0.0 {
                return None;
            }
            return Some(ImageStyle::RegularShape(RegularShape {
                points: points as u32,
                radius: radius as f32,
                radius2: self.num("shape-radius2").map(|r| r as f32),
                angle: self.num("shape-angle").unwrap_or(0.0) as f32,
                rotation: self.num("shape-rotation").unwrap_or(0.0) as f32,
                fill: self.fill("shape-"),
                stroke: self.stroke("shape-"),
            }));
        }
        if self.has("circle-radius") {
            let radius = self.num("circle-radius")?;
            if radius < 0.0 {
                return None;
            }
            return Some(ImageStyle::Circle(CircleStyle {
                radius: radius as f32,
                fill: self.fill("circle-"),
                stroke: self.stroke("circle-"),
            }));
        }
        None
    }

    fn icon(&self) -> IconStyle {
        let mut i = IconStyle {
            src: self.text("icon-src").unwrap_or_default(),
            ..Default::default()
        };
        if let Some(a) = self.pair("icon-anchor") {
            i.anchor = a;
        }
        let units = |s: Option<String>| match s.as_deref() {
            Some("pixels") => IconAnchorUnits::Pixels,
            _ => IconAnchorUnits::Fraction,
        };
        i.anchor_x_units = units(self.text("icon-anchor-x-units"));
        i.anchor_y_units = units(self.text("icon-anchor-y-units"));
        i.anchor_origin = match self.text("icon-anchor-origin").as_deref() {
            Some("top-right") => IconOrigin::TopRight,
            Some("bottom-left") => IconOrigin::BottomLeft,
            Some("bottom-right") => IconOrigin::BottomRight,
            _ => IconOrigin::TopLeft,
        };
        if let Some(c) = self.color("icon-color") {
            i.color = c;
        }
        i.opacity = self.num("icon-opacity").unwrap_or(1.0).clamp(0.0, 1.0) as f32;
        if let Some(s) = self.pair("icon-scale") {
            i.scale = s;
        }
        i.rotation = self.num("icon-rotation").unwrap_or(0.0) as f32;
        i.rotate_with_view = self.boolean("icon-rotate-with-view").unwrap_or(false);
        i.size = self.pair("icon-size");
        if let Some(o) = self.pair("icon-offset") {
            i.offset = o;
        }
        i.width = self.num("icon-width").map(|v| v as f32);
        i.height = self.num("icon-height").map(|v| v as f32);
        if let Some(d) = self.pair("icon-displacement") {
            i.displacement = d;
        }
        i.cross_origin = self.text("icon-cross-origin");
        i.img_size = self.pair("icon-img-size");
        i
    }

    fn text_style(&self) -> Option<TextStyle> {
        let value = self.text("text-value")?;
        if value.is_empty() {
            return None;
        }
        let mut t = TextStyle {
            text: value,
            ..Default::default()
        };
        if let Some(f) = self.text("text-font") {
            t.font = f;
        }
        if self.has("text-fill-color") {
            t.fill = self.fill("text-");
        }
        t.stroke = self.stroke("text-");
        t.background_fill = self.fill("text-background-");
        t.background_stroke = self.stroke("text-background-");
        t.offset_x = self.num("text-offset-x").unwrap_or(0.0) as f32;
        t.offset_y = self.num("text-offset-y").unwrap_or(0.0) as f32;
        if let Some(s) = self.pair("text-scale") {
            t.scale = s;
        }
        t.rotation = self.num("text-rotation").unwrap_or(0.0) as f32;
        t.rotate_with_view = self.boolean("text-rotate-with-view").unwrap_or(false);
        t.text_align = match self.text("text-align").as_deref() {
            Some("left") => TextAlign::Left,
            Some("right") => TextAlign::Right,
            Some("end") => TextAlign::End,
            Some("start") => TextAlign::Start,
            _ => TextAlign::Center,
        };
        t.text_baseline = match self.text("text-baseline").as_deref() {
            Some("bottom") => TextBaseline::Bottom,
            Some("top") => TextBaseline::Top,
            Some("alphabetic") => TextBaseline::Alphabetic,
            Some("hanging") => TextBaseline::Hanging,
            Some("ideographic") => TextBaseline::Ideographic,
            _ => TextBaseline::Middle,
        };
        if self.text("text-placement").as_deref() == Some("line") {
            t.placement = TextPlacement::Line;
        }
        if let Some(a) = self.num("text-max-angle") {
            t.max_angle = a as f32;
        }
        t.overflow = self.boolean("text-overflow").unwrap_or(false);
        if let Some(p) = self.nums("text-padding") {
            if p.len() == 4 {
                t.padding = [p[0] as f32, p[1] as f32, p[2] as f32, p[3] as f32];
            }
        }
        Some(t)
    }
}

fn build(spec: &StyleSpec, c: &Ctx) -> Option<FeatureStyle> {
    let q = Q { spec, c };
    let st = FeatureStyle {
        fill: q.fill(""),
        stroke: q.stroke(""),
        image: q.image(),
        text: q.text_style(),
        z_index: q.num("z-index").map(|z| z as i32),
        geometry: None,
        geometry_src: None,
    };
    if st.fill.is_none() && st.stroke.is_none() && st.image.is_none() && st.text.is_none() {
        return None;
    }
    Some(st)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ol_geom::feature::Id;
    use serde_json::json;

    fn run(style: Value, props: Value, res: f64) -> Vec<FeatureStyle> {
        let fs = FlatStyle::parse(&style).unwrap();
        let p = props.as_object().cloned().unwrap_or_default();
        let vars = Map::new();
        let id = Id::String("f1".into());
        fs.evaluate(&Ctx {
            properties: &p,
            id: Some(&id),
            geometry_type: "MultiPolygon",
            resolution: res,
            zoom: zoom_for_resolution(res),
            variables: &vars,
        })
    }

    #[test]
    fn fill_and_stroke() {
        let s = run(
            json!({"fill-color": "rgba(0,0,255,0.1)", "stroke-color": "red", "stroke-width": 2,
                   "stroke-line-dash": [4, 2], "stroke-line-cap": "butt", "stroke-line-join": "miter",
                   "stroke-line-dash-offset": 1, "stroke-miter-limit": 3, "z-index": 4}),
            json!({}),
            1.0,
        );
        assert_eq!(s.len(), 1);
        let f = &s[0];
        assert_eq!(f.fill.as_ref().unwrap().color, [0.0, 0.0, 1.0, 0.1]);
        let st = f.stroke.as_ref().unwrap();
        assert_eq!((st.color, st.width), ([1.0, 0.0, 0.0, 1.0], 2.0));
        assert_eq!(st.line_dash, vec![4.0, 2.0]);
        assert_eq!(
            (st.line_cap, st.line_join),
            (LineCap::Butt, LineJoin::Miter)
        );
        assert_eq!((st.line_dash_offset, st.miter_limit), (1.0, 3.0));
        assert_eq!(f.z_index, Some(4));
    }

    #[test]
    fn color_array_and_none() {
        let s = run(
            json!({"fill-color": [255, 0, 0, 0.5], "stroke-color": "transparent"}),
            json!({}),
            1.0,
        );
        assert_eq!(s[0].fill.as_ref().unwrap().color, [1.0, 0.0, 0.0, 0.5]);
        // transparent is a real color (alpha 0); `none` drops the stroke
        let s = run(
            json!({"fill-color": "red", "stroke-color": "none"}),
            json!({}),
            1.0,
        );
        assert!(s[0].stroke.is_none());
    }

    #[test]
    fn circle_shape_icon() {
        let s = run(
            json!({"circle-radius": 5, "circle-fill-color": "#fff", "circle-stroke-color": "black", "circle-stroke-width": 3}),
            json!({}),
            1.0,
        );
        match s[0].image.as_ref().unwrap() {
            ImageStyle::Circle(c) => {
                assert_eq!(c.radius, 5.0);
                assert_eq!(c.fill.as_ref().unwrap().color, [1.0; 4]);
                assert_eq!(c.stroke.as_ref().unwrap().width, 3.0);
            }
            o => panic!("{o:?}"),
        }
        let s = run(
            json!({"shape-points": 5, "shape-radius": 10, "shape-radius2": 4, "shape-angle": 0.5,
                   "shape-rotation": 1, "shape-fill-color": "red"}),
            json!({}),
            1.0,
        );
        match s[0].image.as_ref().unwrap() {
            ImageStyle::RegularShape(r) => {
                assert_eq!((r.points, r.radius, r.radius2), (5, 10.0, Some(4.0)));
                assert_eq!((r.angle, r.rotation), (0.5, 1.0));
                assert!(r.fill.is_some() && r.stroke.is_none());
            }
            o => panic!("{o:?}"),
        }
        let s = run(
            json!({"icon-src": "a.png", "icon-anchor": [0.5, 1], "icon-anchor-y-units": "pixels",
                   "icon-scale": 2, "icon-opacity": 0.5, "icon-rotation": 1, "icon-color": "red",
                   "icon-offset": [1, 2], "icon-size": [3, 4], "icon-displacement": [5, 6]}),
            json!({}),
            1.0,
        );
        match s[0].image.as_ref().unwrap() {
            ImageStyle::Icon(i) => {
                assert_eq!(i.src, "a.png");
                assert_eq!(i.anchor, [0.5, 1.0]);
                assert_eq!(i.anchor_y_units, IconAnchorUnits::Pixels);
                assert_eq!((i.scale, i.opacity, i.rotation), ([2.0, 2.0], 0.5, 1.0));
                assert_eq!(i.color, Some([1.0, 0.0, 0.0, 1.0]));
                assert_eq!(
                    (i.offset, i.size, i.displacement),
                    ([1.0, 2.0], Some([3.0, 4.0]), [5.0, 6.0])
                );
            }
            o => panic!("{o:?}"),
        }
    }

    #[test]
    fn text_group() {
        let s = run(
            json!({"text-value": ["get", "name"], "text-font": "bold 12px sans-serif",
                   "text-fill-color": "#111", "text-stroke-color": "white", "text-stroke-width": 3,
                   "text-offset-x": 2, "text-offset-y": -3, "text-align": "left", "text-baseline": "top",
                   "text-rotation": 0.5, "text-scale": 2, "text-placement": "line"}),
            json!({"name": "Bern"}),
            1.0,
        );
        let t = s[0].text.as_ref().unwrap();
        assert_eq!(t.text, "Bern");
        assert_eq!(t.font, "bold 12px sans-serif");
        assert_eq!(t.stroke.as_ref().unwrap().width, 3.0);
        assert_eq!(
            (t.offset_x, t.offset_y, t.scale, t.rotation),
            (2.0, -3.0, [2.0, 2.0], 0.5)
        );
        assert_eq!(
            (t.text_align, t.text_baseline, t.placement),
            (TextAlign::Left, TextBaseline::Top, TextPlacement::Line)
        );
        // empty value: no text, nothing drawn
        assert!(run(json!({"text-value": ["get", "name"]}), json!({}), 1.0).is_empty());
        // default fill kept when text-fill-color is absent
        let s = run(json!({"text-value": "x"}), json!({}), 1.0);
        assert!(s[0].text.as_ref().unwrap().fill.is_some());
    }

    #[test]
    fn expressions_per_feature_and_resolution() {
        let style = json!({
            "fill-color": ["match", ["get", "k"], "a", "red", "blue"],
            "stroke-width": ["interpolate", ["linear"], ["resolution"], 1, 1, 11, 11],
            "stroke-color": ["case", ["==", ["geometry-type"], "Polygon"], "black", "white"],
        });
        let s = run(style.clone(), json!({"k": "a"}), 6.0);
        assert_eq!(s[0].fill.as_ref().unwrap().color, [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(s[0].stroke.as_ref().unwrap().width, 6.0);
        assert_eq!(s[0].stroke.as_ref().unwrap().color, [0.0, 0.0, 0.0, 1.0]);
        let s = run(style, json!({"k": "z"}), 6.0);
        assert_eq!(s[0].fill.as_ref().unwrap().color, [0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn rules_filters_and_else() {
        let style = json!([
            {"filter": ["==", ["get", "k"], "a"], "style": {"fill-color": "red"}},
            {"else": true, "style": {"fill-color": "blue"}},
            {"filter": ["has", "k"], "style": [{"stroke-color": "black"}, {"circle-radius": 3}]},
        ]);
        let a = run(style.clone(), json!({"k": "a"}), 1.0);
        assert_eq!(a.len(), 3);
        assert_eq!(a[0].fill.as_ref().unwrap().color, [1.0, 0.0, 0.0, 1.0]);
        let b = run(style.clone(), json!({"k": "b"}), 1.0);
        assert_eq!(b[0].fill.as_ref().unwrap().color, [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(b.len(), 3);
        let n = run(style, json!({}), 1.0);
        assert_eq!(n.len(), 1);
        assert_eq!(n[0].fill.as_ref().unwrap().color, [0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn array_of_flat_styles_and_z_order() {
        let s = run(
            json!([{"stroke-color": "white", "stroke-width": 5, "z-index": 1}, {"stroke-color": "red", "stroke-width": 2, "z-index": 2}]),
            json!({}),
            1.0,
        );
        assert_eq!(s.len(), 2);
        assert_eq!((s[0].z_index, s[1].z_index), (Some(1), Some(2)));
    }

    #[test]
    fn constant_detection_and_warnings() {
        let fs =
            FlatStyle::parse(&json!({"fill-color": "red", "stroke-width": ["+", 1, 2]})).unwrap();
        assert!(fs.constant().is_some());
        assert_eq!(
            fs.constant().unwrap()[0].stroke.as_ref().unwrap().width,
            3.0
        );
        let fs = FlatStyle::parse(&json!({"fill-color": ["get", "c"]})).unwrap();
        assert!(fs.constant().is_none() && fs.uses_feature() && !fs.uses_view());
        let fs = FlatStyle::parse(&json!({"stroke-width": ["resolution"], "stroke-color": "red"}))
            .unwrap();
        assert!(fs.uses_view());
        let fs = FlatStyle::parse(&json!({
            "fill-color": "red", "stroke-pattern-src": "x.png", "bogus-key": 1, "circle-opacity": 0.5
        }))
        .unwrap();
        assert_eq!(fs.warnings.len(), 3);
        assert!(fs
            .warnings
            .iter()
            .any(|w| w.contains("stroke-pattern-src") && w.contains("unsupported")));
        assert!(fs
            .warnings
            .iter()
            .any(|w| w.contains("bogus-key") && w.contains("unknown")));
    }

    #[test]
    fn structural_errors() {
        assert!(FlatStyle::parse(&json!({"bogus": 1})).is_err());
        assert!(FlatStyle::parse(&json!("red")).is_err());
        assert!(FlatStyle::parse(&json!([1])).is_err());
        assert!(FlatStyle::parse(&json!({"fill-color": ["nope", 1]})).is_err());
        assert!(FlatStyle::parse(&json!({"icon-src": ["get", "x"]})).is_err());
        assert!(FlatStyle::parse(&json!({"shape-points": 4})).is_err());
        assert!(
            FlatStyle::parse(&json!([{"filter": ["nope"], "style": {"fill-color": "red"}}]))
                .is_err()
        );
        // empty object / array: valid, draws nothing
        assert!(run(json!({}), json!({}), 1.0).is_empty());
        assert!(run(json!([]), json!({}), 1.0).is_empty());
    }

    #[test]
    fn parse_cache() {
        let mut c = FlatCache::default();
        let a = json!({"fill-color": "red"});
        let (p1, fresh1) = c.get_or_parse(&a).unwrap();
        let (p2, fresh2) = c.get_or_parse(&json!({"fill-color": "red"})).unwrap();
        assert!(fresh1 && !fresh2 && Rc::ptr_eq(&p1, &p2));
        let (p3, fresh3) = c.get_or_parse(&json!({"fill-color": "blue"})).unwrap();
        assert!(fresh3 && !Rc::ptr_eq(&p1, &p3));
        assert_eq!(c.len(), 2);
        assert!(c.get_or_parse(&json!({"x": 1})).is_err());
    }

    #[test]
    fn looks_flat() {
        assert!(FlatStyle::looks_flat(&json!({})));
        assert!(FlatStyle::looks_flat(&json!([{"a": 1}])));
        assert!(!FlatStyle::looks_flat(&json!([])));
        assert!(!FlatStyle::looks_flat(&json!(null)));
    }
}
