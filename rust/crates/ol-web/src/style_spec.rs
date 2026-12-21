//! Pure conversion of option values (already extracted from JS into plain
//! Rust values by the facade) into ol-render's style model, plus default
//! styles and hit-tolerance math. Native-testable.
use ol_render::label::icon_hit_box;
use ol_render::style::Stroke;
use ol_render::style::{
    parse_color, CircleStyle, FeatureStyle, Fill, IconAnchorUnits, IconOrigin, IconStyle,
    ImageStyle, RegularShape, TextAlign, TextBaseline, TextPlacement, TextStyle,
};
use ol_render::{LineCap, LineJoin};

/// `new Fill({color})`; no color keeps the OpenLayers default (black).
pub fn fill(color: Option<&str>) -> Result<Fill, String> {
    match color {
        Some(c) => Fill::from_css(c),
        None => Ok(Fill::default()),
    }
}

pub fn line_cap(s: &str) -> Result<LineCap, String> {
    match s {
        "butt" => Ok(LineCap::Butt),
        "round" => Ok(LineCap::Round),
        "square" => Ok(LineCap::Square),
        _ => Err(format!("invalid lineCap: {s}")),
    }
}

pub fn line_join(s: &str) -> Result<LineJoin, String> {
    match s {
        "bevel" => Ok(LineJoin::Bevel),
        "round" => Ok(LineJoin::Round),
        "miter" => Ok(LineJoin::Miter),
        _ => Err(format!("invalid lineJoin: {s}")),
    }
}

#[derive(Clone, Debug, Default)]
pub struct StrokeOpts {
    pub color: Option<String>,
    pub width: Option<f64>,
    pub line_cap: Option<String>,
    pub line_join: Option<String>,
    pub line_dash: Option<Vec<f64>>,
    pub line_dash_offset: Option<f64>,
    pub miter_limit: Option<f64>,
    /// `offset`: pixels to the right of the line direction.
    pub offset: Option<f64>,
}

/// `new Stroke({...})` with canvas defaults for omitted options.
pub fn stroke(o: &StrokeOpts) -> Result<Stroke, String> {
    let mut s = Stroke::default();
    if let Some(c) = &o.color {
        s.color = parse_color(c)?;
    }
    if let Some(w) = o.width {
        if !(w.is_finite() && w >= 0.0) {
            return Err("stroke width must be a non-negative number".into());
        }
        s.width = w as f32;
    }
    if let Some(c) = &o.line_cap {
        s.line_cap = line_cap(c)?;
    }
    if let Some(j) = &o.line_join {
        s.line_join = line_join(j)?;
    }
    if let Some(d) = &o.line_dash {
        s.line_dash = d.iter().map(|x| *x as f32).collect();
    }
    if let Some(x) = o.line_dash_offset {
        s.line_dash_offset = x as f32;
    }
    if let Some(x) = o.miter_limit {
        s.miter_limit = x as f32;
    }
    if let Some(x) = o.offset.filter(|x| x.is_finite()) {
        s.offset = x as f32;
    }
    Ok(s)
}

/// `new Circle({radius, fill, stroke})`; the radius is required.
pub fn circle(
    radius: Option<f64>,
    fill: Option<Fill>,
    stroke: Option<Stroke>,
) -> Result<CircleStyle, String> {
    let r = radius.ok_or("Circle: radius is required")?;
    if !(r.is_finite() && r >= 0.0) {
        return Err("Circle: radius must be a non-negative number".into());
    }
    Ok(CircleStyle {
        radius: r as f32,
        fill,
        stroke,
    })
}

#[derive(Clone, Debug, Default)]
pub struct RegularShapeOpts {
    pub points: Option<f64>,
    pub radius: Option<f64>,
    pub radius2: Option<f64>,
    pub angle: Option<f64>,
    pub rotation: Option<f64>,
    pub fill: Option<Fill>,
    pub stroke: Option<Stroke>,
}

/// `new RegularShape({...})`; `points` and `radius` are optional (as upstream).
pub fn regular_shape(o: &RegularShapeOpts) -> Result<RegularShape, String> {
    // Upstream does not validate: missing `points`/`radius` give a shape that
    // draws nothing (points 0, radius 0). Only invalid numbers are rejected.
    let points = o.points.unwrap_or(0.0);
    if points.is_nan() || points < 0.0 {
        return Err("RegularShape: points must be a non-negative number".into());
    }
    let radius = o.radius.unwrap_or(0.0);
    if !(radius.is_finite() && radius >= 0.0) {
        return Err("RegularShape: radius must be a non-negative number".into());
    }
    Ok(RegularShape {
        points: points as u32,
        radius: radius as f32,
        radius2: o.radius2.map(|r| r as f32),
        angle: o.angle.unwrap_or(0.0) as f32,
        rotation: o.rotation.unwrap_or(0.0) as f32,
        fill: o.fill.clone(),
        stroke: o.stroke.clone(),
    })
}

/// The OpenLayers default style: white 40% fill, 1.25 px `#3399CC` stroke
/// and a radius 5 circle with the same fill and stroke.
pub fn default_style() -> Vec<FeatureStyle> {
    let fill = Fill {
        color: [1.0, 1.0, 1.0, 0.4],
    };
    let stroke = Stroke {
        color: [0.2, 0.6, 0.8, 1.0],
        width: 1.25,
        ..Default::default()
    };
    vec![FeatureStyle {
        fill: Some(fill.clone()),
        stroke: Some(stroke.clone()),
        image: Some(ImageStyle::Circle(CircleStyle {
            radius: 5.0,
            fill: Some(fill),
            stroke: Some(stroke),
        })),
        ..Default::default()
    }]
}

/// Selection highlight and sketch style (OpenLayers' default select
/// style): a white 50% fill, a white 5 px outline under a blue 3 px line,
/// and a blue point with a white rim.
pub fn default_edit_style() -> Vec<FeatureStyle> {
    let white = [1.0, 1.0, 1.0, 1.0];
    let blue = [0.0, 0.6, 1.0, 1.0];
    let line = |color, width| Stroke {
        color,
        width,
        ..Default::default()
    };
    vec![
        FeatureStyle {
            fill: Some(Fill {
                color: [1.0, 1.0, 1.0, 0.5],
            }),
            stroke: Some(line(white, 5.0)),
            image: Some(ImageStyle::Circle(CircleStyle {
                radius: 6.0,
                fill: Some(Fill { color: blue }),
                stroke: Some(line(white, 1.5)),
            })),
            ..Default::default()
        },
        FeatureStyle {
            stroke: Some(line(blue, 3.0)),
            ..Default::default()
        },
    ]
}

#[derive(Clone, Debug, Default)]
pub struct TextOpts {
    pub text: Option<String>,
    pub font: Option<String>,
    pub offset_x: Option<f64>,
    pub offset_y: Option<f64>,
    /// Uniform scale, or `[x, y]`.
    pub scale: Option<Vec<f64>>,
    pub rotation: Option<f64>,
    pub rotate_with_view: Option<bool>,
    pub text_align: Option<String>,
    pub text_baseline: Option<String>,
    pub placement: Option<String>,
    pub max_angle: Option<f64>,
    pub overflow: Option<bool>,
    pub fill: Option<Fill>,
    pub stroke: Option<Stroke>,
    pub background_fill: Option<Fill>,
    pub background_stroke: Option<Stroke>,
    /// `[top, right, bottom, left]`.
    pub padding: Option<Vec<f64>>,
}

fn scale2(s: &Option<Vec<f64>>) -> Result<[f32; 2], String> {
    match s.as_deref() {
        None | Some([]) => Ok([1.0, 1.0]),
        Some([a]) if a.is_finite() => Ok([*a as f32; 2]),
        Some([a, b, ..]) if a.is_finite() && b.is_finite() => Ok([*a as f32, *b as f32]),
        _ => Err("scale must be a finite number or [x, y]".into()),
    }
}

/// `new Text({...})`. OL defaults: `10px sans-serif`, fill `#333`, center
/// / middle. An explicit `fill` replaces the default; there is no way to
/// ask for "no fill" (as in OL, `fill: null` keeps the default only when
/// the option is absent, so the facade passes `None` for absent).
pub fn text(o: &TextOpts) -> Result<TextStyle, String> {
    let mut t = TextStyle::default();
    if let Some(s) = &o.text {
        t.text = s.clone();
    }
    if let Some(f) = &o.font {
        t.font = f.clone();
    }
    t.offset_x = o.offset_x.unwrap_or(0.0) as f32;
    t.offset_y = o.offset_y.unwrap_or(0.0) as f32;
    t.scale = scale2(&o.scale)?;
    t.rotation = o.rotation.unwrap_or(0.0) as f32;
    t.rotate_with_view = o.rotate_with_view.unwrap_or(false);
    if let Some(a) = &o.text_align {
        t.text_align = match a.as_str() {
            "left" => TextAlign::Left,
            "right" => TextAlign::Right,
            "center" => TextAlign::Center,
            "end" => TextAlign::End,
            "start" => TextAlign::Start,
            _ => return Err(format!("invalid textAlign: {a}")),
        };
    }
    if let Some(b) = &o.text_baseline {
        t.text_baseline = match b.as_str() {
            "bottom" => TextBaseline::Bottom,
            "top" => TextBaseline::Top,
            "middle" => TextBaseline::Middle,
            "alphabetic" => TextBaseline::Alphabetic,
            "hanging" => TextBaseline::Hanging,
            "ideographic" => TextBaseline::Ideographic,
            _ => return Err(format!("invalid textBaseline: {b}")),
        };
    }
    if let Some(p) = &o.placement {
        t.placement = match p.as_str() {
            "point" => TextPlacement::Point,
            "line" => TextPlacement::Line,
            _ => return Err(format!("invalid placement: {p}")),
        };
    }
    if let Some(a) = o.max_angle {
        t.max_angle = a as f32;
    }
    t.overflow = o.overflow.unwrap_or(false);
    if o.fill.is_some() {
        t.fill = o.fill.clone();
    }
    t.stroke = o.stroke.clone();
    t.background_fill = o.background_fill.clone();
    t.background_stroke = o.background_stroke.clone();
    if let Some(p) = &o.padding {
        if p.len() != 4 || p.iter().any(|v| !v.is_finite()) {
            return Err("padding must be [top, right, bottom, left]".into());
        }
        t.padding = [p[0] as f32, p[1] as f32, p[2] as f32, p[3] as f32];
    }
    Ok(t)
}

#[derive(Clone, Debug, Default)]
pub struct IconOpts {
    pub src: Option<String>,
    pub anchor: Option<Vec<f64>>,
    pub anchor_x_units: Option<String>,
    pub anchor_y_units: Option<String>,
    pub anchor_origin: Option<String>,
    pub color: Option<String>,
    pub opacity: Option<f64>,
    pub scale: Option<Vec<f64>>,
    pub rotation: Option<f64>,
    pub rotate_with_view: Option<bool>,
    pub size: Option<Vec<f64>>,
    pub offset: Option<Vec<f64>>,
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub displacement: Option<Vec<f64>>,
    pub cross_origin: Option<String>,
    pub img_size: Option<Vec<f64>>,
}

fn pair(v: &Option<Vec<f64>>, what: &str) -> Result<Option<[f32; 2]>, String> {
    match v.as_deref() {
        None => Ok(None),
        Some([a, b, ..]) if a.is_finite() && b.is_finite() => Ok(Some([*a as f32, *b as f32])),
        _ => Err(format!("{what} must be [x, y]")),
    }
}

fn units(s: &Option<String>) -> Result<IconAnchorUnits, String> {
    match s.as_deref() {
        None | Some("fraction") => Ok(IconAnchorUnits::Fraction),
        Some("pixels") => Ok(IconAnchorUnits::Pixels),
        Some(o) => Err(format!("invalid anchor units: {o}")),
    }
}

/// `new Icon({...})`; `src` is required.
pub fn icon(o: &IconOpts) -> Result<IconStyle, String> {
    let src = o.src.clone().ok_or("Icon: src is required")?;
    let mut i = IconStyle {
        src,
        ..Default::default()
    };
    if let Some(a) = pair(&o.anchor, "anchor")? {
        i.anchor = a;
    }
    i.anchor_x_units = units(&o.anchor_x_units)?;
    i.anchor_y_units = units(&o.anchor_y_units)?;
    if let Some(s) = &o.anchor_origin {
        i.anchor_origin = match s.as_str() {
            "top-left" => IconOrigin::TopLeft,
            "top-right" => IconOrigin::TopRight,
            "bottom-left" => IconOrigin::BottomLeft,
            "bottom-right" => IconOrigin::BottomRight,
            _ => return Err(format!("invalid anchorOrigin: {s}")),
        };
    }
    if let Some(c) = &o.color {
        i.color = Some(parse_color(c)?);
    }
    i.opacity = o.opacity.unwrap_or(1.0).clamp(0.0, 1.0) as f32;
    i.scale = scale2(&o.scale)?;
    i.rotation = o.rotation.unwrap_or(0.0) as f32;
    i.rotate_with_view = o.rotate_with_view.unwrap_or(false);
    i.size = pair(&o.size, "size")?;
    if let Some(off) = pair(&o.offset, "offset")? {
        i.offset = off;
    }
    i.width = o.width.map(|w| w as f32);
    i.height = o.height.map(|h| h as f32);
    if let Some(d) = pair(&o.displacement, "displacement")? {
        i.displacement = d;
    }
    i.cross_origin = o.cross_origin.clone();
    i.img_size = pair(&o.img_size, "imgSize")?;
    Ok(i)
}

/// Largest distance (px) from the center of a point symbol to its edge.
pub fn symbol_radius_px(img: &ImageStyle) -> f32 {
    let half = |s: &Option<Stroke>| s.as_ref().map_or(0.0, |s| s.width / 2.0);
    match img {
        ImageStyle::Circle(c) => c.radius + half(&c.stroke),
        ImageStyle::RegularShape(r) => r.radius.max(r.radius2.unwrap_or(0.0)) + half(&r.stroke),
        ImageStyle::Icon(i) => icon_hit_box(i).map_or(0.0, |b| {
            b[0].abs().max(b[1].abs()).max(b[2].abs()).max(b[3].abs())
        }),
    }
}

/// Pixel hit tolerance in map units. Non-finite or negative tolerances
/// count as 0.
pub fn hit_tolerance_map(tolerance_px: f64, resolution: f64) -> f64 {
    if tolerance_px.is_finite() && tolerance_px > 0.0 && resolution.is_finite() {
        tolerance_px * resolution
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stroke_defaults_and_options() {
        let s = stroke(&StrokeOpts::default()).unwrap();
        assert_eq!((s.width, s.miter_limit), (1.0, 10.0));
        let s = stroke(&StrokeOpts {
            color: Some("#ff0000".into()),
            width: Some(3.0),
            line_cap: Some("butt".into()),
            line_join: Some("bevel".into()),
            line_dash: Some(vec![4.0, 2.0]),
            line_dash_offset: Some(1.0),
            miter_limit: Some(5.0),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(s.color, [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(s.line_cap, LineCap::Butt);
        assert_eq!(s.line_join, LineJoin::Bevel);
        assert_eq!(s.line_dash, vec![4.0, 2.0]);
        assert_eq!((s.line_dash_offset, s.miter_limit), (1.0, 5.0));
    }

    #[test]
    fn stroke_rejects_bad_input() {
        let bad = |o: StrokeOpts| stroke(&o).is_err();
        assert!(bad(StrokeOpts {
            color: Some("nonsense".into()),
            ..Default::default()
        }));
        assert!(bad(StrokeOpts {
            width: Some(-1.0),
            ..Default::default()
        }));
        assert!(bad(StrokeOpts {
            line_cap: Some("x".into()),
            ..Default::default()
        }));
        assert!(bad(StrokeOpts {
            line_join: Some("x".into()),
            ..Default::default()
        }));
    }

    #[test]
    fn fill_colors() {
        assert_eq!(fill(Some("rgba(0,0,255,0.5)")).unwrap().color[3], 0.5);
        assert_eq!(fill(None).unwrap(), Fill::default());
        assert!(fill(Some("zzz")).is_err());
    }

    #[test]
    fn circle_and_shapes() {
        assert!(circle(None, None, None).is_err());
        assert_eq!(circle(Some(4.0), None, None).unwrap().radius, 4.0);
        let r = regular_shape(&RegularShapeOpts {
            points: Some(5.0),
            radius: Some(10.0),
            radius2: Some(4.0),
            rotation: Some(0.5),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(
            (r.points, r.radius, r.radius2, r.rotation),
            (5, 10.0, Some(4.0), 0.5)
        );
        let none = regular_shape(&RegularShapeOpts::default()).unwrap();
        assert_eq!((none.points, none.radius), (0, 0.0));
        assert!(regular_shape(&RegularShapeOpts {
            radius: Some(-1.0),
            ..Default::default()
        })
        .is_err());
    }

    #[test]
    fn default_style_has_all_parts() {
        let d = default_style();
        assert_eq!(d.len(), 1);
        assert!(d[0].fill.is_some() && d[0].stroke.is_some());
        assert_eq!(symbol_radius_px(d[0].image.as_ref().unwrap()), 5.625);
    }

    #[test]
    fn text_and_icon_options() {
        let t = text(&TextOpts {
            text: Some("hi".into()),
            font: Some("bold 14px Arial".into()),
            scale: Some(vec![2.0]),
            text_align: Some("left".into()),
            text_baseline: Some("top".into()),
            placement: Some("line".into()),
            padding: Some(vec![1.0, 2.0, 3.0, 4.0]),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(
            (t.text.as_str(), t.font.as_str()),
            ("hi", "bold 14px Arial")
        );
        assert_eq!(t.scale, [2.0, 2.0]);
        assert_eq!(t.text_align, TextAlign::Left);
        assert_eq!(t.placement, TextPlacement::Line);
        assert_eq!(t.padding, [1.0, 2.0, 3.0, 4.0]);
        assert_eq!(t.fill, TextStyle::default().fill);
        for bad in [
            TextOpts {
                text_align: Some("x".into()),
                ..Default::default()
            },
            TextOpts {
                padding: Some(vec![1.0]),
                ..Default::default()
            },
        ] {
            assert!(text(&bad).is_err());
        }
        assert!(icon(&IconOpts::default()).is_err());
        let i = icon(&IconOpts {
            src: Some("a.png".into()),
            anchor: Some(vec![0.5, 1.0]),
            anchor_origin: Some("bottom-left".into()),
            color: Some("red".into()),
            opacity: Some(2.0),
            anchor_y_units: Some("pixels".into()),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(i.anchor_origin, IconOrigin::BottomLeft);
        assert_eq!(i.anchor_y_units, IconAnchorUnits::Pixels);
        assert_eq!((i.opacity, i.color), (1.0, Some([1.0, 0.0, 0.0, 1.0])));
    }

    #[test]
    fn hit_tolerance_math() {
        assert_eq!(hit_tolerance_map(5.0, 10.0), 50.0);
        assert_eq!(hit_tolerance_map(-1.0, 10.0), 0.0);
        assert_eq!(hit_tolerance_map(f64::NAN, 10.0), 0.0);
        let star = ImageStyle::RegularShape(RegularShape {
            points: 5,
            radius: 6.0,
            radius2: Some(9.0),
            angle: 0.0,
            rotation: 0.0,
            fill: None,
            stroke: None,
        });
        assert_eq!(symbol_radius_px(&star), 9.0);
    }
}
