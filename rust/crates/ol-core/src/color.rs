//! Color parsing and formatting (port of `ol/color.js`, without the
//! canvas-based fallback for arbitrary CSS strings).
//!
//! Supported inputs: `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb()` /
//! `rgba()` (legacy comma and modern space syntax, numbers or percentages),
//! `none`, `transparent` and a table of common CSS named colors.
use crate::math::{clamp, to_fixed};

/// `[r, g, b, a]` with r, g, b in 0..=255 and a in 0..=1.
pub type Color = [f64; 4];

pub const NO_COLOR: Color = [f64::NAN, f64::NAN, f64::NAN, 0.0];

#[derive(Debug, PartialEq, Eq)]
pub struct ParseColorError(pub String);

impl std::fmt::Display for ParseColorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "failed to parse \"{}\" as color", self.0)
    }
}

impl std::error::Error for ParseColorError {}

const NAMED: &[(&str, [u8; 3])] = &[
    ("aqua", [0, 255, 255]),
    ("black", [0, 0, 0]),
    ("blue", [0, 0, 255]),
    ("brown", [165, 42, 42]),
    ("cyan", [0, 255, 255]),
    ("fuchsia", [255, 0, 255]),
    ("gold", [255, 215, 0]),
    ("gray", [128, 128, 128]),
    ("green", [0, 128, 0]),
    ("grey", [128, 128, 128]),
    ("lime", [0, 255, 0]),
    ("magenta", [255, 0, 255]),
    ("maroon", [128, 0, 0]),
    ("navy", [0, 0, 128]),
    ("olive", [128, 128, 0]),
    ("orange", [255, 165, 0]),
    ("pink", [255, 192, 203]),
    ("purple", [128, 0, 128]),
    ("red", [255, 0, 0]),
    ("silver", [192, 192, 192]),
    ("teal", [0, 128, 128]),
    ("white", [255, 255, 255]),
    ("yellow", [255, 255, 0]),
];

/// JS `(x + 0.5) | 0` for non-negative inputs.
fn round_component(x: f64) -> f64 {
    clamp((x + 0.5).trunc(), 0.0, 255.0)
}

fn component(s: &str, divider: f64) -> Option<f64> {
    match s.strip_suffix('%') {
        Some(p) => p.trim().parse::<f64>().ok().map(|v| v / divider),
        None => s.trim().parse::<f64>().ok(),
    }
}

fn parse_rgb_function(s: &str) -> Option<Color> {
    let open = s.find('(')?;
    let name = s[..open].trim().to_ascii_lowercase();
    if name != "rgb" && name != "rgba" {
        return None;
    }
    let inner = s[open + 1..].strip_suffix(')')?;
    let parts: Vec<&str> = if inner.contains(',') {
        inner.split(',').map(str::trim).collect()
    } else {
        let (main, alpha) = match inner.split_once('/') {
            Some((m, a)) => (m, Some(a.trim())),
            None => (inner, None),
        };
        let mut v: Vec<&str> = main.split_whitespace().collect();
        if let Some(a) = alpha {
            v.push(a);
        }
        v
    };
    if parts.len() != 3 && parts.len() != 4 {
        return None;
    }
    let divider = 100.0 / 255.0;
    let mut out = [0.0, 0.0, 0.0, 1.0];
    for i in 0..3 {
        out[i] = round_component(component(parts[i], divider)?);
    }
    if parts.len() == 4 {
        out[3] = clamp(component(parts[3], 100.0)?, 0.0, 1.0);
    }
    Some(out)
}

fn parse_hex(s: &str) -> Option<Color> {
    let hex = s.strip_prefix('#')?;
    if !hex.is_ascii() || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let step = match hex.len() {
        3 | 4 => 1,
        6 | 8 => 2,
        _ => return None,
    };
    let mut out = [0.0, 0.0, 0.0, 255.0];
    for i in 0..hex.len() / step {
        let mut v = u32::from_str_radix(&hex[i * step..(i + 1) * step], 16).ok()?;
        if step == 1 {
            v += v << 4;
        }
        out[i] = v as f64;
    }
    out[3] /= 255.0;
    Some(out)
}

/// Parse a color string (cf. `fromString`).
pub fn from_string(s: &str) -> Result<Color, ParseColorError> {
    let err = || ParseColorError(s.to_string());
    let t = s.trim();
    let lower = t.to_ascii_lowercase();
    if lower == "none" {
        return Ok(NO_COLOR);
    }
    if lower == "transparent" {
        return Ok([0.0, 0.0, 0.0, 0.0]);
    }
    if lower.starts_with('#') {
        return parse_hex(&lower).ok_or_else(err);
    }
    if lower.starts_with("rgb") {
        return parse_rgb_function(&lower).ok_or_else(err);
    }
    NAMED
        .iter()
        .find(|(n, _)| *n == lower)
        .map(|(_, c)| [c[0] as f64, c[1] as f64, c[2] as f64, 1.0])
        .ok_or_else(err)
}

pub fn is_string_color(s: &str) -> bool {
    from_string(s).is_ok()
}

/// Format as `rgba(r,g,b,a)`; non-integer r, g, b are rounded, alpha is
/// rounded to 3 decimals (cf. `toString`).
pub fn to_string(color: &Color) -> String {
    let c = |v: f64| if v == v.trunc() { v } else { (v + 0.5).trunc() };
    let a = (color[3] * 1000.0 + 0.5).floor() / 1000.0;
    format!(
        "rgba({},{},{},{})",
        c(color[0]),
        c(color[1]),
        c(color[2]),
        a
    )
}

/// Same color with alpha set to 1.
pub fn with_alpha(color: &Color) -> Color {
    [color[0], color[1], color[2], 1.0]
}

fn b1(v: f64) -> f64 {
    if v > 0.0031308 {
        v.powf(1.0 / 2.4) * 269.025 - 14.025
    } else {
        v * 3294.6
    }
}

fn b2(v: f64) -> f64 {
    if v > 0.2068965 {
        v.powi(3)
    } else {
        (v - 4.0 / 29.0) * (108.0 / 841.0)
    }
}

fn a1(v: f64) -> f64 {
    if v > 10.314724 {
        ((v + 14.025) / 269.025).powf(2.4)
    } else {
        v / 3294.6
    }
}

fn a2(v: f64) -> f64 {
    if v > 0.0088564 {
        v.powf(1.0 / 3.0)
    } else {
        v / (108.0 / 841.0) + 4.0 / 29.0
    }
}

pub fn rgba_to_lcha(color: &Color) -> Color {
    let r = a1(color[0]);
    let g = a1(color[1]);
    let b = a1(color[2]);
    let y = a2(r * 0.222488403 + g * 0.716873169 + b * 0.06060791);
    let l = 500.0 * (a2(r * 0.452247074 + g * 0.399439023 + b * 0.148375274) - y);
    let q = 200.0 * (y - a2(r * 0.016863605 + g * 0.117638439 + b * 0.865350722));
    let h = q.atan2(l).to_degrees();
    [
        116.0 * y - 16.0,
        (l * l + q * q).sqrt(),
        if h < 0.0 { h + 360.0 } else { h },
        color[3],
    ]
}

pub fn lcha_to_rgba(color: &Color) -> Color {
    let l = (color[0] + 16.0) / 116.0;
    let c = color[1];
    let h = color[2].to_radians();
    let y = b2(l);
    let x = b2(l + c / 500.0 * h.cos());
    let z = b2(l - c / 200.0 * h.sin());
    let r = b1(x * 3.021973625 - y * 1.617392459 - z * 0.404875592);
    let g = b1(x * -0.943766287 + y * 1.916279586 + z * 0.027607165);
    let b = b1(x * 0.069407491 - y * 0.22898585 + z * 1.159737864);
    [
        round_component(r),
        round_component(g),
        round_component(b),
        color[3],
    ]
}

/// Round alpha to 3 decimals as the canvas fallback does.
pub fn round_alpha(a: f64) -> f64 {
    to_fixed(a, 3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex() {
        assert_eq!(from_string("#00ff00"), Ok([0.0, 255.0, 0.0, 1.0]));
        assert_eq!(from_string("#0F0"), Ok([0.0, 255.0, 0.0, 1.0]));
        assert_eq!(from_string("#0f08"), Ok([0.0, 255.0, 0.0, 136.0 / 255.0]));
        assert_eq!(
            from_string("#ff000080"),
            Ok([255.0, 0.0, 0.0, 128.0 / 255.0])
        );
        assert!(from_string("#12").is_err());
        assert!(from_string("#ggg").is_err());
        assert!(from_string("#12345").is_err());
    }

    #[test]
    fn rgb_legacy() {
        assert_eq!(
            from_string("rgb(255, 0, 128)"),
            Ok([255.0, 0.0, 128.0, 1.0])
        );
        assert_eq!(
            from_string("rgba(255, 0, 128, 0.5)"),
            Ok([255.0, 0.0, 128.0, 0.5])
        );
        assert_eq!(from_string("RGBA(1,2,3,2)"), Ok([1.0, 2.0, 3.0, 1.0]));
        assert_eq!(
            from_string("rgb(100%, 0%, 50%)"),
            Ok([255.0, 0.0, 128.0, 1.0])
        );
        assert_eq!(from_string("rgba(0,0,0,50%)"), Ok([0.0, 0.0, 0.0, 0.5]));
    }

    #[test]
    fn rgb_modern() {
        assert_eq!(from_string("rgb(255 0 128)"), Ok([255.0, 0.0, 128.0, 1.0]));
        assert_eq!(
            from_string("rgb(255 0 128 / 0.25)"),
            Ok([255.0, 0.0, 128.0, 0.25])
        );
        assert_eq!(from_string("rgb(300 -5 12.4)"), Ok([255.0, 0.0, 12.0, 1.0]));
    }

    #[test]
    fn named_and_special() {
        assert_eq!(from_string("red"), Ok([255.0, 0.0, 0.0, 1.0]));
        assert_eq!(from_string("White"), Ok([255.0, 255.0, 255.0, 1.0]));
        assert_eq!(from_string("transparent"), Ok([0.0, 0.0, 0.0, 0.0]));
        let n = from_string("none").unwrap();
        assert!(n[0].is_nan() && n[3] == 0.0);
        assert!(from_string("notacolor").is_err());
        assert!(from_string("rgb(1,2)").is_err());
        assert!(is_string_color("#fff"));
        assert!(!is_string_color("#ffff0"));
    }

    #[test]
    fn formatting() {
        assert_eq!(to_string(&[1.0, 2.0, 3.0, 0.4]), "rgba(1,2,3,0.4)");
        assert_eq!(to_string(&[1.4, 2.6, 3.0, 1.0]), "rgba(1,3,3,1)");
        assert_eq!(to_string(&[0.0, 0.0, 0.0, 0.12345]), "rgba(0,0,0,0.123)");
        assert_eq!(with_alpha(&[1.0, 2.0, 3.0, 0.2]), [1.0, 2.0, 3.0, 1.0]);
        let c = from_string("rgba(10, 20, 30, 0.5)").unwrap();
        assert_eq!(from_string(&to_string(&c)), Ok(c));
    }

    #[test]
    fn lcha_roundtrip() {
        for c in [
            [255.0, 0.0, 0.0, 1.0],
            [10.0, 200.0, 90.0, 0.5],
            [0.0, 0.0, 0.0, 1.0],
            [255.0, 255.0, 255.0, 1.0],
        ] {
            let back = lcha_to_rgba(&rgba_to_lcha(&c));
            for i in 0..4 {
                assert!((back[i] - c[i]).abs() <= 1.0, "{c:?} -> {back:?}");
            }
        }
        let white = rgba_to_lcha(&[255.0, 255.0, 255.0, 1.0]);
        assert!((white[0] - 100.0).abs() < 0.1);
    }
}
