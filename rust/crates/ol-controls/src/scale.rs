//! Scale line step selection (port of the math in `ol/control/ScaleLine.js`).
use ol_proj::{get_point_resolution, Projection, Units};

pub const DEFAULT_DPI: f64 = 96.0;
const LEADING_DIGITS: [f64; 3] = [1.0, 2.0, 5.0];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScaleUnits {
    Degrees,
    Imperial,
    Nautical,
    Metric,
    Us,
}

impl ScaleUnits {
    pub fn from_name(n: &str) -> Option<Self> {
        Some(match n {
            "degrees" => Self::Degrees,
            "imperial" => Self::Imperial,
            "nautical" => Self::Nautical,
            "metric" => Self::Metric,
            "us" => Self::Us,
            _ => return None,
        })
    }

    /// The OpenLayers name (`getUnits()`), inverse of `from_name`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Degrees => "degrees",
            Self::Imperial => "imperial",
            Self::Nautical => "nautical",
            Self::Metric => "metric",
            Self::Us => "us",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ScaleOptions {
    pub units: ScaleUnits,
    pub min_width: f64,
    pub max_width: Option<f64>,
    pub dpi: Option<f64>,
}

impl Default for ScaleOptions {
    fn default() -> Self {
        Self {
            units: ScaleUnits::Metric,
            min_width: 64.0,
            max_width: None,
            dpi: None,
        }
    }
}

/// The chosen bar: `count` units of `suffix` drawn `width` css pixels wide.
#[derive(Clone, Debug, PartialEq)]
pub struct ScaleStep {
    pub count: f64,
    pub width: f64,
    pub decimal_count: i32,
    pub suffix: &'static str,
}

/// Unit suffix and the point resolution converted to that unit, from the
/// resolution in meters (degrees for `ScaleUnits::Degrees`) per pixel.
fn suffix_and_resolution(units: ScaleUnits, nominal: f64, mut r: f64) -> (&'static str, f64) {
    let mpd = Units::Degrees
        .meters_per_unit()
        .unwrap_or(111319.49079327357);
    let suffix = match units {
        ScaleUnits::Degrees => {
            let n = nominal * mpd;
            if n < mpd / 60.0 {
                r *= 3600.0;
                "\u{2033}"
            } else if n < mpd {
                r *= 60.0;
                "\u{2032}"
            } else {
                "\u{00b0}"
            }
        }
        ScaleUnits::Imperial => {
            if nominal < 0.9144 {
                r /= 0.0254;
                "in"
            } else if nominal < 1609.344 {
                r /= 0.3048;
                "ft"
            } else {
                r /= 1609.344;
                "mi"
            }
        }
        ScaleUnits::Nautical => {
            r /= 1852.0;
            "NM"
        }
        ScaleUnits::Metric => {
            if nominal < 1e-6 {
                r *= 1e9;
                "nm"
            } else if nominal < 0.001 {
                r *= 1e6;
                "\u{3bc}m"
            } else if nominal < 1.0 {
                r *= 1000.0;
                "mm"
            } else if nominal < 1000.0 {
                "m"
            } else {
                r /= 1000.0;
                "km"
            }
        }
        ScaleUnits::Us => {
            if nominal < 0.9144 {
                r *= 39.37;
                "in"
            } else if nominal < 1609.344 {
                r /= 0.30480061;
                "ft"
            } else {
                r /= 1609.3472;
                "mi"
            }
        }
    };
    (suffix, r)
}

/// Pick the bar for `point_resolution` (meters per css pixel, or degrees for
/// `ScaleUnits::Degrees`). `None` when the resolution is not usable.
pub fn select_step(point_resolution: f64, o: &ScaleOptions) -> Option<ScaleStep> {
    if !point_resolution.is_finite() || point_resolution <= 0.0 {
        return None;
    }
    let dpi_k = o.dpi.unwrap_or(DEFAULT_DPI) / DEFAULT_DPI;
    let min_width = o.min_width * dpi_k;
    let max_width = o.max_width.map(|w| w * dpi_k);
    let nominal = min_width * point_resolution;
    let (suffix, pr) = suffix_and_resolution(o.units, nominal, point_resolution);

    let start = 3 * ((min_width * pr).ln() / std::f64::consts::LN_10).floor() as i64;
    let mut prev: Option<(f64, f64, i32)> = None;
    for i in start..start + 2000 {
        let decimal_count = i.div_euclid(3) as i32;
        let count = LEADING_DIGITS[i.rem_euclid(3) as usize] * 10f64.powi(decimal_count);
        let width = (count / pr).round();
        if width.is_nan() {
            return None;
        }
        if let Some(max) = max_width {
            if width >= max {
                let (count, width, decimal_count) = prev?;
                return Some(ScaleStep {
                    count,
                    width,
                    decimal_count,
                    suffix,
                });
            }
        }
        if width >= min_width {
            return Some(ScaleStep {
                count,
                width,
                decimal_count,
                suffix,
            });
        }
        prev = Some((count, width, decimal_count));
    }
    None
}

/// Point resolution at `center` in the unit family of `u`.
pub fn point_resolution(
    proj: &Projection,
    resolution: f64,
    center: [f64; 2],
    u: ScaleUnits,
) -> f64 {
    let unit = if u == ScaleUnits::Degrees {
        Units::Degrees
    } else {
        Units::Meters
    };
    get_point_resolution(proj, resolution, center, Some(unit))
}

/// Full computation: the step for a view state.
pub fn compute(
    proj: &Projection,
    resolution: f64,
    center: [f64; 2],
    o: &ScaleOptions,
) -> Option<ScaleStep> {
    select_step(point_resolution(proj, resolution, center, o.units), o)
}

/// Scale denominator (`1 : n`) for the view state.
pub fn scale_for_resolution(
    proj: &Projection,
    resolution: f64,
    center: [f64; 2],
    dpi: Option<f64>,
) -> f64 {
    let r = get_point_resolution(proj, resolution, center, Some(Units::Meters));
    r * (1000.0 / 25.4) * dpi.unwrap_or(DEFAULT_DPI)
}

/// Text of the simple (non-bar) scale line, e.g. `"100 m"`.
pub fn line_text(s: &ScaleStep) -> String {
    let digits = if s.decimal_count < 0 {
        (-s.decimal_count) as usize
    } else {
        0
    };
    format!("{:.*} {}", digits, s.count, s.suffix)
}

/// Integer with thousands separators (`toLocaleString` for en-US).
pub fn group_thousands(n: i64) -> String {
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    if n < 0 {
        out.insert(0, '-');
    }
    out
}

fn marker(position: &str) -> String {
    let top = if position == "absolute" { 3 } else { -10 };
    format!(
        "<div class=\"ol-scale-step-marker\" style=\"position: {position}; top: {top}px;\"></div>"
    )
}

fn step_text(i: usize, width: f64, last: bool, scale: f64, steps: usize, suffix: &str) -> String {
    let length = if i == 0 {
        0.0
    } else {
        (scale / steps as f64 * i as f64 * 100.0).round() / 100.0
    };
    let label = if i == 0 {
        format!("{length}")
    } else {
        format!("{length} {suffix}")
    };
    let sw = width / steps as f64;
    let margin = if i == 0 { -3.0 } else { -sw };
    let min_width = if i == 0 { 0.0 } else { sw * 2.0 };
    let left = if last {
        format!("{width}px")
    } else {
        "unset".to_string()
    };
    let align = if i == 0 { "left" } else { "center" };
    format!(
        "<div class=\"ol-scale-step-text\" style=\"margin-left: {margin}px;text-align: {align};min-width: {min_width}px;left: {left};\">{label}</div>"
    )
}

/// HTML of the scale bar (`bar: true`), like `createScaleBar`.
/// `map_scale` is `scale_for_resolution`; `text` adds the `1 : n` label.
pub fn bar_html(s: &ScaleStep, steps: usize, text: bool, map_scale: f64) -> String {
    let steps = steps.max(1);
    let step_w = s.width / steps as f64;
    let mut parts = vec![marker("absolute")];
    for i in 0..steps {
        let cls = if i % 2 == 0 {
            "ol-scale-singlebar-odd"
        } else {
            "ol-scale-singlebar-even"
        };
        let label = if i % 2 == 0 || steps == 2 {
            step_text(i, s.width, false, s.count, steps, s.suffix)
        } else {
            String::new()
        };
        parts.push(format!(
            "<div><div class=\"ol-scale-singlebar {cls}\" style=\"width: {step_w}px;\"></div>{}{label}</div>",
            marker("relative")
        ));
    }
    parts.push(step_text(steps, s.width, true, s.count, steps, s.suffix));
    let label = if map_scale < 1.0 && map_scale > 0.0 {
        format!("{} : 1", group_thousands((1.0 / map_scale).round() as i64))
    } else {
        format!("1 : {}", group_thousands(map_scale.round() as i64))
    };
    let head = if text {
        format!(
            "<div class=\"ol-scale-text\" style=\"width: {}px;\">{label}</div>",
            s.width
        )
    } else {
        String::new()
    };
    head + &parts.concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units_name_roundtrip() {
        for n in ["degrees", "imperial", "nautical", "metric", "us"] {
            assert_eq!(ScaleUnits::from_name(n).unwrap().name(), n);
        }
    }

    #[test]
    fn metric_steps() {
        let o = ScaleOptions::default();
        let s = select_step(1.0, &o).unwrap();
        assert_eq!((s.count, s.width, s.suffix), (100.0, 100.0, "m"));
        assert_eq!(line_text(&s), "100 m");
        // 1500 m/px: nominal 96 km, bar of 100 km.
        let s = select_step(1500.0, &o).unwrap();
        assert_eq!((s.count, s.suffix), (100.0, "km"));
        assert_eq!(s.width, (100.0f64 / 1.5).round());
        let s = select_step(0.01, &o).unwrap();
        assert_eq!((s.count, s.suffix), (1000.0, "mm"));
        assert_eq!(s.width, 100.0);
        let s = select_step(0.002, &o).unwrap();
        assert_eq!(s.suffix, "mm");
        let s = select_step(0.2, &o).unwrap();
        assert_eq!((s.count, s.suffix), (20.0, "m"));
    }

    #[test]
    fn imperial_and_nautical() {
        let o = ScaleOptions {
            units: ScaleUnits::Imperial,
            ..Default::default()
        };
        let s = select_step(1.0, &o).unwrap();
        assert_eq!(s.suffix, "ft");
        assert!(s.width >= 64.0);
        let s = select_step(100.0, &o).unwrap();
        assert_eq!(s.suffix, "mi");
        let n = ScaleOptions {
            units: ScaleUnits::Nautical,
            ..Default::default()
        };
        assert_eq!(select_step(100.0, &n).unwrap().suffix, "NM");
    }

    #[test]
    fn max_width_and_invalid() {
        let o = ScaleOptions {
            min_width: 10.0,
            max_width: Some(30.0),
            ..Default::default()
        };
        let s = select_step(1.0, &o).unwrap();
        assert!(s.width >= 10.0 && s.width < 30.0, "{s:?}");
        assert!(select_step(0.0, &o).is_none());
        assert!(select_step(f64::NAN, &o).is_none());
    }

    #[test]
    fn degrees_use_minutes() {
        let o = ScaleOptions {
            units: ScaleUnits::Degrees,
            ..Default::default()
        };
        let s = select_step(0.001, &o).unwrap();
        assert_eq!(s.suffix, "\u{2032}");
        let s = select_step(0.0001, &o).unwrap();
        assert_eq!(s.suffix, "\u{2033}");
    }

    #[test]
    fn mercator_point_resolution_shrinks_with_latitude() {
        let p = ol_proj::get("EPSG:3857").unwrap();
        let o = ScaleOptions::default();
        let eq = compute(&p, 100.0, [0.0, 0.0], &o).unwrap();
        let north = compute(&p, 100.0, [0.0, 6_000_000.0], &o).unwrap();
        // Ground meters per pixel is smaller at high latitude.
        assert!(
            point_resolution(&p, 100.0, [0.0, 6_000_000.0], ScaleUnits::Metric)
                < point_resolution(&p, 100.0, [0.0, 0.0], ScaleUnits::Metric)
        );
        assert!(north.count <= eq.count);
        assert_eq!(eq.suffix, "km");
        let sc = scale_for_resolution(&p, 1.0, [0.0, 0.0], None);
        assert!((sc - 3779.527).abs() < 0.01);
    }

    #[test]
    fn geographic_and_projected_view_scale() {
        // EPSG:4326 view: one degree is ~111 km at the equator; metric bar.
        let g = ol_proj::get("EPSG:4326").unwrap();
        let r = point_resolution(&g, 1.0 / 256.0, [0.0, 0.0], ScaleUnits::Metric);
        assert!((r - 111319.49 / 256.0).abs() < 1.0, "{r}");
        let s = compute(&g, 1.0 / 256.0, [0.0, 0.0], &ScaleOptions::default()).unwrap();
        assert_eq!(s.suffix, "km");
        // Degrees units in a degree view use the resolution unchanged.
        let d = ScaleOptions {
            units: ScaleUnits::Degrees,
            ..Default::default()
        };
        assert_eq!(
            point_resolution(&g, 0.5, [0.0, 0.0], ScaleUnits::Degrees),
            0.5
        );
        assert!(compute(&g, 0.001, [0.0, 0.0], &d).is_some());
        // Projected CRS in meters: resolution is meters per pixel.
        let p = ol_proj::add_proj4_def(
            "EPSG:27700",
            "+proj=tmerc +lat_0=49 +lon_0=-2 +k=0.9996012717 +x_0=400000 +y_0=-100000 \
             +ellps=airy +towgs84=446.448,-125.157,542.06,0.15,0.247,0.842,-20.489 +units=m +no_defs",
            ol_proj::ProjOptions {
                extent: Some([-238375.0, 0.0, 900000.0, 1376256.0]),
                ..Default::default()
            },
        )
        .unwrap();
        let r = point_resolution(&p, 10.0, [400000.0, 400000.0], ScaleUnits::Metric);
        assert!((r - 10.0).abs() < 0.1, "{r}");
        let s = compute(&p, 10.0, [400000.0, 400000.0], &ScaleOptions::default()).unwrap();
        assert_eq!(s.suffix, "m");
    }

    #[test]
    fn html_and_grouping() {
        assert_eq!(group_thousands(1234567), "1,234,567");
        assert_eq!(group_thousands(12), "12");
        let s = select_step(1.0, &ScaleOptions::default()).unwrap();
        let h = bar_html(&s, 2, true, 3780.0);
        assert!(h.contains("1 : 3,780"));
        assert_eq!(h.matches("ol-scale-singlebar ").count(), 2);
        assert!(h.contains("50 m") && h.contains("100 m"));
    }
}
