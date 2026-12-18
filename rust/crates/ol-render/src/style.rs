//! Style model mirroring `ol/style/{Style,Fill,Stroke,Circle,RegularShape}`
//! plus per-feature render inputs. Pure data; no GPU. The older flat
//! `raster::Style` is kept for the single-overlay API.
use crate::shapes::Shapes;
use std::collections::BTreeMap;
use tiny_skia::{LineCap, LineJoin};

/// Straight (non-premultiplied) RGBA, each component in 0..=1.
pub type Rgba = [f32; 4];

/// Parse a CSS color string with `ol_core::color`. `none` and `transparent`
/// give fully transparent black.
pub fn parse_color(s: &str) -> Result<Rgba, String> {
    let c = ol_core::color::from_string(s).map_err(|e| e.to_string())?;
    if c[0].is_nan() {
        return Ok([0.0; 4]);
    }
    Ok([
        (c[0] / 255.0).clamp(0.0, 1.0) as f32,
        (c[1] / 255.0).clamp(0.0, 1.0) as f32,
        (c[2] / 255.0).clamp(0.0, 1.0) as f32,
        c[3].clamp(0.0, 1.0) as f32,
    ])
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fill {
    pub color: Rgba,
}

impl Fill {
    pub fn from_css(s: &str) -> Result<Self, String> {
        Ok(Self {
            color: parse_color(s)?,
        })
    }
}

impl Default for Fill {
    /// OpenLayers default fill: `rgba(0,0,0,1)`.
    fn default() -> Self {
        Self {
            color: [0.0, 0.0, 0.0, 1.0],
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub color: Rgba,
    /// Width in device pixels.
    pub width: f32,
    pub line_cap: LineCap,
    pub line_join: LineJoin,
    /// Alternating dash/gap lengths; empty = solid.
    pub line_dash: Vec<f32>,
    pub line_dash_offset: f32,
    pub miter_limit: f32,
}

impl Stroke {
    pub fn from_css(s: &str, width: f32) -> Result<Self, String> {
        Ok(Self {
            color: parse_color(s)?,
            width,
            ..Default::default()
        })
    }
}

impl Default for Stroke {
    /// Canvas defaults: black, width 1, round cap/join, miter limit 10.
    fn default() -> Self {
        Self {
            color: [0.0, 0.0, 0.0, 1.0],
            width: 1.0,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            line_dash: vec![],
            line_dash_offset: 0.0,
            miter_limit: 10.0,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CircleStyle {
    pub radius: f32,
    pub fill: Option<Fill>,
    pub stroke: Option<Stroke>,
}

/// Regular polygon (`points` corners) or star (`radius2` set).
#[derive(Clone, Debug, PartialEq)]
pub struct RegularShape {
    pub points: u32,
    pub radius: f32,
    /// Second radius: makes a star with `2 * points` corners.
    pub radius2: Option<f32>,
    /// Shape angle in radians (as in OL, `angle`).
    pub angle: f32,
    /// Extra rotation in radians, clockwise.
    pub rotation: f32,
    pub fill: Option<Fill>,
    pub stroke: Option<Stroke>,
}

impl Default for RegularShape {
    fn default() -> Self {
        Self {
            points: 0,
            radius: 0.0,
            radius2: None,
            angle: 0.0,
            rotation: 0.0,
            fill: None,
            stroke: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ImageStyle {
    Circle(CircleStyle),
    RegularShape(RegularShape),
}

/// Per-feature style (OL `Style`). Named `FeatureStyle` to coexist with the
/// flat `raster::Style`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FeatureStyle {
    pub fill: Option<Fill>,
    pub stroke: Option<Stroke>,
    /// Point symbol. Points without an image are not drawn.
    pub image: Option<ImageStyle>,
    pub z_index: Option<i32>,
    /// Name of an alternative geometry in `RenderFeature::geometries`.
    pub geometry: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct RenderFeature {
    pub shapes: Shapes,
    /// Named alternative geometries, selected by `FeatureStyle::geometry`.
    pub geometries: BTreeMap<String, Shapes>,
    pub style: Vec<FeatureStyle>,
    pub z_index: i32,
}

#[derive(Clone, Debug)]
pub struct VectorLayerData {
    pub features: Vec<RenderFeature>,
    /// Compositing opacity, 0..=1.
    pub opacity: f32,
}

impl Default for VectorLayerData {
    fn default() -> Self {
        Self {
            features: vec![],
            opacity: 1.0,
        }
    }
}

impl From<&crate::raster::Style> for FeatureStyle {
    /// Migration helper: the flat style as a point/line/polygon style.
    fn from(s: &crate::raster::Style) -> Self {
        let fill = Fill { color: s.fill };
        let stroke = Stroke {
            color: s.stroke,
            width: s.stroke_width,
            line_cap: s.cap,
            line_join: s.join,
            line_dash: s.dash.clone(),
            ..Default::default()
        };
        FeatureStyle {
            fill: Some(fill.clone()),
            stroke: Some(stroke.clone()),
            image: Some(ImageStyle::Circle(CircleStyle {
                radius: s.point_radius,
                fill: Some(fill),
                stroke: Some(stroke),
            })),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_css() {
        assert_eq!(parse_color("#ff0000").unwrap(), [1.0, 0.0, 0.0, 1.0]);
        let c = parse_color("rgba(0, 0, 255, 0.5)").unwrap();
        assert_eq!((c[2], c[3]), (1.0, 0.5));
        assert_eq!(parse_color("none").unwrap(), [0.0; 4]);
        assert!(parse_color("nonsense").is_err());
    }

    #[test]
    fn stroke_defaults_match_canvas() {
        let s = Stroke::default();
        assert_eq!((s.width, s.miter_limit), (1.0, 10.0));
        assert!(s.line_dash.is_empty());
    }

    #[test]
    fn flat_style_migrates() {
        let f = FeatureStyle::from(&crate::raster::Style::default());
        assert!(matches!(f.image, Some(ImageStyle::Circle(ref c)) if c.radius == 5.0));
    }
}
