//! Pure conversion of option values (already extracted from JS into plain
//! Rust values by the facade) into ol-render's style model, plus default
//! styles and hit-tolerance math. Native-testable.
use ol_render::label::icon_hit_box;
use ol_render::style::Stroke;
use ol_render::style::{parse_color, CircleStyle, FeatureStyle, Fill, ImageStyle, RegularShape};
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

/// `new RegularShape({...})`; `points` (>= 2) and `radius` are required.
pub fn regular_shape(o: &RegularShapeOpts) -> Result<RegularShape, String> {
    let points = o.points.ok_or("RegularShape: points is required")?;
    if !(points.is_finite() && points >= 2.0) {
        return Err("RegularShape: points must be a number >= 2".into());
    }
    let radius = o.radius.ok_or("RegularShape: radius is required")?;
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
        assert!(regular_shape(&RegularShapeOpts::default()).is_err());
        assert!(regular_shape(&RegularShapeOpts {
            points: Some(4.0),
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
