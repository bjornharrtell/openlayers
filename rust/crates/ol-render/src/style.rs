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
    /// Line offset in pixels (right of the direction), 0 = none.
    pub offset: f32,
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
            offset: 0.0,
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

/// `Icon` anchor unit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IconAnchorUnits {
    #[default]
    Fraction,
    Pixels,
}

/// Corner of the icon the anchor is measured from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IconOrigin {
    #[default]
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// `ol/style/Icon`. Pixels come from an `ImageProvider` keyed by `src`.
#[derive(Clone, Debug, PartialEq)]
pub struct IconStyle {
    pub src: String,
    /// Anchor, in `anchor_x_units`/`anchor_y_units` (default fraction 0.5).
    pub anchor: [f32; 2],
    pub anchor_x_units: IconAnchorUnits,
    pub anchor_y_units: IconAnchorUnits,
    pub anchor_origin: IconOrigin,
    /// Tint, multiplied into the image color.
    pub color: Option<Rgba>,
    pub opacity: f32,
    pub scale: [f32; 2],
    /// Radians, clockwise.
    pub rotation: f32,
    /// Stored only; the rasterizer does not apply it.
    pub rotate_with_view: bool,
    /// Sub-rectangle size (sprite sheets), with `offset` as its origin.
    pub size: Option<[f32; 2]>,
    pub offset: [f32; 2],
    pub width: Option<f32>,
    pub height: Option<f32>,
    /// Pixels; x right, y up.
    pub displacement: [f32; 2],
    pub cross_origin: Option<String>,
    /// Declared image size (OL `imgSize`); used before the image loads.
    pub img_size: Option<[f32; 2]>,
}

impl Default for IconStyle {
    fn default() -> Self {
        Self {
            src: String::new(),
            anchor: [0.5, 0.5],
            anchor_x_units: IconAnchorUnits::Fraction,
            anchor_y_units: IconAnchorUnits::Fraction,
            anchor_origin: IconOrigin::TopLeft,
            color: None,
            opacity: 1.0,
            scale: [1.0, 1.0],
            rotation: 0.0,
            rotate_with_view: false,
            size: None,
            offset: [0.0, 0.0],
            width: None,
            height: None,
            displacement: [0.0, 0.0],
            cross_origin: None,
            img_size: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ImageStyle {
    Circle(CircleStyle),
    RegularShape(RegularShape),
    Icon(IconStyle),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextAlign {
    Left,
    Right,
    #[default]
    Center,
    End,
    Start,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextBaseline {
    Bottom,
    Top,
    #[default]
    Middle,
    Alphabetic,
    Hanging,
    Ideographic,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextPlacement {
    #[default]
    Point,
    Line,
}

/// `ol/style/Text`.
#[derive(Clone, Debug, PartialEq)]
pub struct TextStyle {
    /// Plain text; `\n` separates lines.
    pub text: String,
    /// CSS font string, passed through to Canvas2D.
    pub font: String,
    pub offset_x: f32,
    pub offset_y: f32,
    pub scale: [f32; 2],
    pub rotation: f32,
    /// Stored only; the rasterizer does not apply it.
    pub rotate_with_view: bool,
    pub text_align: TextAlign,
    pub text_baseline: TextBaseline,
    pub placement: TextPlacement,
    pub max_angle: f32,
    pub overflow: bool,
    pub fill: Option<Fill>,
    pub stroke: Option<Stroke>,
    pub background_fill: Option<Fill>,
    pub background_stroke: Option<Stroke>,
    /// top, right, bottom, left (CSS px); only used with a background.
    pub padding: [f32; 4],
}

impl Default for TextStyle {
    /// OpenLayers defaults: `10px sans-serif`, fill `#333`, centered.
    fn default() -> Self {
        Self {
            text: String::new(),
            font: "10px sans-serif".into(),
            offset_x: 0.0,
            offset_y: 0.0,
            scale: [1.0, 1.0],
            rotation: 0.0,
            rotate_with_view: false,
            text_align: TextAlign::Center,
            text_baseline: TextBaseline::Middle,
            placement: TextPlacement::Point,
            max_angle: std::f32::consts::FRAC_PI_4,
            overflow: false,
            fill: Some(Fill {
                color: [0.2, 0.2, 0.2, 1.0],
            }),
            stroke: None,
            background_fill: None,
            background_stroke: None,
            padding: [0.0; 4],
        }
    }
}

/// Per-feature style (OL `Style`). Named `FeatureStyle` to coexist with the
/// flat `raster::Style`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FeatureStyle {
    pub fill: Option<Fill>,
    pub stroke: Option<Stroke>,
    /// Point symbol. Points without an image are not drawn.
    pub image: Option<ImageStyle>,
    /// Label drawn on top of the geometry and image.
    pub text: Option<TextStyle>,
    pub z_index: Option<i32>,
    /// Name of an alternative geometry in `RenderFeature::geometries`.
    pub geometry: Option<String>,
    /// Unresolved geometry option of the style (a geometry, a property name
    /// or a function). Opaque here: the style evaluation in ol-web resolves
    /// it per feature into `geometry` + `RenderFeature::geometries` and
    /// clears it.
    pub geometry_src: Option<GeometrySource>,
}

/// Opaque, cheaply clonable holder of a style geometry option. Equality is
/// identity.
#[derive(Clone)]
pub struct GeometrySource(pub std::rc::Rc<dyn std::any::Any>);

impl PartialEq for GeometrySource {
    fn eq(&self, o: &Self) -> bool {
        std::rc::Rc::ptr_eq(&self.0, &o.0)
    }
}

impl std::fmt::Debug for GeometrySource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("GeometrySource")
    }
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
