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

const NAMED: &[(&str, u32)] = &[
    ("aliceblue", 0xf0f8ff),
    ("antiquewhite", 0xfaebd7),
    ("aqua", 0x00ffff),
    ("aquamarine", 0x7fffd4),
    ("azure", 0xf0ffff),
    ("beige", 0xf5f5dc),
    ("bisque", 0xffe4c4),
    ("black", 0x000000),
    ("blanchedalmond", 0xffebcd),
    ("blue", 0x0000ff),
    ("blueviolet", 0x8a2be2),
    ("brown", 0xa52a2a),
    ("burlywood", 0xdeb887),
    ("cadetblue", 0x5f9ea0),
    ("chartreuse", 0x7fff00),
    ("chocolate", 0xd2691e),
    ("coral", 0xff7f50),
    ("cornflowerblue", 0x6495ed),
    ("cornsilk", 0xfff8dc),
    ("crimson", 0xdc143c),
    ("cyan", 0x00ffff),
    ("darkblue", 0x00008b),
    ("darkcyan", 0x008b8b),
    ("darkgoldenrod", 0xb8860b),
    ("darkgray", 0xa9a9a9),
    ("darkgreen", 0x006400),
    ("darkgrey", 0xa9a9a9),
    ("darkkhaki", 0xbdb76b),
    ("darkmagenta", 0x8b008b),
    ("darkolivegreen", 0x556b2f),
    ("darkorange", 0xff8c00),
    ("darkorchid", 0x9932cc),
    ("darkred", 0x8b0000),
    ("darksalmon", 0xe9967a),
    ("darkseagreen", 0x8fbc8f),
    ("darkslateblue", 0x483d8b),
    ("darkslategray", 0x2f4f4f),
    ("darkslategrey", 0x2f4f4f),
    ("darkturquoise", 0x00ced1),
    ("darkviolet", 0x9400d3),
    ("deeppink", 0xff1493),
    ("deepskyblue", 0x00bfff),
    ("dimgray", 0x696969),
    ("dimgrey", 0x696969),
    ("dodgerblue", 0x1e90ff),
    ("firebrick", 0xb22222),
    ("floralwhite", 0xfffaf0),
    ("forestgreen", 0x228b22),
    ("fuchsia", 0xff00ff),
    ("gainsboro", 0xdcdcdc),
    ("ghostwhite", 0xf8f8ff),
    ("gold", 0xffd700),
    ("goldenrod", 0xdaa520),
    ("gray", 0x808080),
    ("green", 0x008000),
    ("greenyellow", 0xadff2f),
    ("grey", 0x808080),
    ("honeydew", 0xf0fff0),
    ("hotpink", 0xff69b4),
    ("indianred", 0xcd5c5c),
    ("indigo", 0x4b0082),
    ("ivory", 0xfffff0),
    ("khaki", 0xf0e68c),
    ("lavender", 0xe6e6fa),
    ("lavenderblush", 0xfff0f5),
    ("lawngreen", 0x7cfc00),
    ("lemonchiffon", 0xfffacd),
    ("lightblue", 0xadd8e6),
    ("lightcoral", 0xf08080),
    ("lightcyan", 0xe0ffff),
    ("lightgoldenrodyellow", 0xfafad2),
    ("lightgray", 0xd3d3d3),
    ("lightgreen", 0x90ee90),
    ("lightgrey", 0xd3d3d3),
    ("lightpink", 0xffb6c1),
    ("lightsalmon", 0xffa07a),
    ("lightseagreen", 0x20b2aa),
    ("lightskyblue", 0x87cefa),
    ("lightslategray", 0x778899),
    ("lightslategrey", 0x778899),
    ("lightsteelblue", 0xb0c4de),
    ("lightyellow", 0xffffe0),
    ("lime", 0x00ff00),
    ("limegreen", 0x32cd32),
    ("linen", 0xfaf0e6),
    ("magenta", 0xff00ff),
    ("maroon", 0x800000),
    ("mediumaquamarine", 0x66cdaa),
    ("mediumblue", 0x0000cd),
    ("mediumorchid", 0xba55d3),
    ("mediumpurple", 0x9370db),
    ("mediumseagreen", 0x3cb371),
    ("mediumslateblue", 0x7b68ee),
    ("mediumspringgreen", 0x00fa9a),
    ("mediumturquoise", 0x48d1cc),
    ("mediumvioletred", 0xc71585),
    ("midnightblue", 0x191970),
    ("mintcream", 0xf5fffa),
    ("mistyrose", 0xffe4e1),
    ("moccasin", 0xffe4b5),
    ("navajowhite", 0xffdead),
    ("navy", 0x000080),
    ("oldlace", 0xfdf5e6),
    ("olive", 0x808000),
    ("olivedrab", 0x6b8e23),
    ("orange", 0xffa500),
    ("orangered", 0xff4500),
    ("orchid", 0xda70d6),
    ("palegoldenrod", 0xeee8aa),
    ("palegreen", 0x98fb98),
    ("paleturquoise", 0xafeeee),
    ("palevioletred", 0xdb7093),
    ("papayawhip", 0xffefd5),
    ("peachpuff", 0xffdab9),
    ("peru", 0xcd853f),
    ("pink", 0xffc0cb),
    ("plum", 0xdda0dd),
    ("powderblue", 0xb0e0e6),
    ("purple", 0x800080),
    ("rebeccapurple", 0x663399),
    ("red", 0xff0000),
    ("rosybrown", 0xbc8f8f),
    ("royalblue", 0x4169e1),
    ("saddlebrown", 0x8b4513),
    ("salmon", 0xfa8072),
    ("sandybrown", 0xf4a460),
    ("seagreen", 0x2e8b57),
    ("seashell", 0xfff5ee),
    ("sienna", 0xa0522d),
    ("silver", 0xc0c0c0),
    ("skyblue", 0x87ceeb),
    ("slateblue", 0x6a5acd),
    ("slategray", 0x708090),
    ("slategrey", 0x708090),
    ("snow", 0xfffafa),
    ("springgreen", 0x00ff7f),
    ("steelblue", 0x4682b4),
    ("tan", 0xd2b48c),
    ("teal", 0x008080),
    ("thistle", 0xd8bfd8),
    ("tomato", 0xff6347),
    ("turquoise", 0x40e0d0),
    ("violet", 0xee82ee),
    ("wheat", 0xf5deb3),
    ("white", 0xffffff),
    ("whitesmoke", 0xf5f5f5),
    ("yellow", 0xffff00),
    ("yellowgreen", 0x9acd32),
];

/// JS `(x + 0.5) | 0` for non-negative inputs.
fn round_component(x: f64) -> f64 {
    clamp((x + 0.5).trunc(), 0.0, 255.0)
}

/// `\d+(\.\d+)?|\.\d+` (no sign, no exponent, no trailing dot).
fn is_css_number(s: &str) -> bool {
    let (int, frac) = match s.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (s, None),
    };
    let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    match frac {
        None => digits(int),
        Some(f) => digits(f) && (int.is_empty() || digits(int)),
    }
}

fn component(s: &str, divider: f64) -> Option<f64> {
    match s.strip_suffix('%') {
        Some(p) => is_css_number(p)
            .then(|| p.parse::<f64>().ok())
            .flatten()
            .map(|v| v / divider),
        None => is_css_number(s).then(|| s.parse::<f64>().ok()).flatten(),
    }
}

fn parse_rgb_function(s: &str) -> Option<Color> {
    let open = s.find('(')?;
    let name = s[..open].trim().to_ascii_lowercase();
    if name != "rgb" && name != "rgba" {
        return None;
    }
    let inner = s[open + 1..].strip_suffix(')')?.trim();
    let legacy = inner.contains(',');
    let parts: Vec<&str> = if legacy {
        if inner.contains('/') {
            return None;
        }
        inner.split(',').map(str::trim).collect()
    } else {
        let (main, alpha) = match inner.split_once('/') {
            Some((m, a)) => (m, Some(a.trim())),
            None => (inner, None),
        };
        let mut v: Vec<&str> = main.split_whitespace().collect();
        if v.len() != 3 || alpha.is_some_and(str::is_empty) {
            return None;
        }
        if let Some(a) = alpha {
            v.push(a);
        }
        v
    };
    if parts.len() != 3 && parts.len() != 4 {
        return None;
    }
    let pcts = parts[..3].iter().filter(|p| p.ends_with('%')).count();
    // legacy syntax: all absolute or all percentages
    if legacy && pcts != 0 && pcts != 3 {
        return None;
    }
    let divider = 100.0 / 255.0;
    let mut out = [0.0, 0.0, 0.0, 1.0];
    for i in 0..3 {
        out[i] = round_component(component(parts[i], divider)?);
    }
    if parts.len() == 4 {
        let a = parts[3];
        out[3] = clamp(component(a, 100.0)?, 0.0, 1.0);
    }
    Some(out)
}

fn split_args(s: &str) -> Option<Vec<String>> {
    let open = s.find('(')?;
    let inner = s[open + 1..].strip_suffix(')')?.replace(['/', ','], " ");
    Some(inner.split_whitespace().map(str::to_string).collect())
}

fn pct(s: &str) -> Option<f64> {
    s.strip_suffix('%')?.parse::<f64>().ok().map(|v| v / 100.0)
}

fn alpha_arg(s: Option<&String>) -> Option<f64> {
    match s {
        None => Some(1.0),
        Some(a) => match pct(a) {
            Some(v) => Some(clamp(v, 0.0, 1.0)),
            None => a.parse::<f64>().ok().map(|v| clamp(v, 0.0, 1.0)),
        },
    }
}

fn hue_arg(s: &str) -> Option<f64> {
    let t = s.strip_suffix("deg").unwrap_or(s);
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}

fn to_byte(v: f64) -> f64 {
    clamp((v * 255.0 + 0.5 + 1e-9).floor(), 0.0, 255.0)
}

fn hue_to_rgb(h: f64) -> [f64; 3] {
    let h = h.rem_euclid(360.0) / 60.0;
    let x = 1.0 - (h % 2.0 - 1.0).abs();
    match h as u32 {
        0 => [1.0, x, 0.0],
        1 => [x, 1.0, 0.0],
        2 => [0.0, 1.0, x],
        3 => [0.0, x, 1.0],
        4 => [x, 0.0, 1.0],
        _ => [1.0, 0.0, x],
    }
}

/// `hsl()`, `hsla()` and `hwb()` (comma or space syntax).
fn parse_hsl_hwb(s: &str) -> Option<Color> {
    let name = s[..s.find('(')?].trim();
    let a = split_args(s)?;
    if a.len() != 3 && a.len() != 4 {
        return None;
    }
    let h = hue_arg(&a[0])?;
    let p = pct(&a[1])?;
    let q = pct(&a[2])?;
    let alpha = alpha_arg(a.get(3))?;
    let base = hue_to_rgb(h);
    let rgb: [f64; 3] = match name {
        "hsl" | "hsla" => {
            let c = (1.0 - (2.0 * q - 1.0).abs()) * p;
            let m = q - c / 2.0;
            [base[0] * c + m, base[1] * c + m, base[2] * c + m]
        }
        "hwb" => {
            let (w, b) = if p + q > 1.0 {
                (p / (p + q), q / (p + q))
            } else {
                (p, q)
            };
            let k = 1.0 - w - b;
            [base[0] * k + w, base[1] * k + w, base[2] * k + w]
        }
        _ => return None,
    };
    Some([
        to_byte(rgb[0]),
        to_byte(rgb[1]),
        to_byte(rgb[2]),
        round_alpha(alpha),
    ])
}

/// `lch(L% C H [/ A])` and `lch(from <color> l c h)`.
fn parse_lch(s: &str) -> Option<Color> {
    let open = s.find('(')?;
    let inner = s[open + 1..].strip_suffix(')')?.trim();
    if let Some(rest) = inner.strip_prefix("from ") {
        let rest = rest.trim();
        let body = rest.strip_suffix("l c h")?.trim();
        let c = from_string(body).ok()?;
        let back = lcha_to_rgba(&rgba_to_lcha(&c));
        let alpha = round_alpha((c[3] * 255.0 + 0.5 + 1e-9).floor() / 255.0);
        return Some([back[0], back[1], back[2], alpha]);
    }
    let a = split_args(s)?;
    if a.len() != 3 && a.len() != 4 {
        return None;
    }
    let l = match pct(&a[0]) {
        Some(v) => v * 100.0,
        None => a[0].parse::<f64>().ok()?,
    };
    let c = a[1].parse::<f64>().ok()?;
    let h = hue_arg(&a[2])?;
    let alpha = alpha_arg(a.get(3))?;
    Some(lcha_to_rgba(&[l, c, h, alpha]))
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
    if lower.starts_with("hsl") || lower.starts_with("hwb") {
        return parse_hsl_hwb(&lower).ok_or_else(err);
    }
    if lower.starts_with("lch(") {
        return parse_lch(&lower).ok_or_else(err);
    }
    NAMED
        .iter()
        .find(|(n, _)| *n == lower)
        .map(|(_, c)| {
            [
                ((c >> 16) & 255) as f64,
                ((c >> 8) & 255) as f64,
                (c & 255) as f64,
                1.0,
            ]
        })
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
        assert_eq!(from_string("rgb(300 5 12.4)"), Ok([255.0, 5.0, 12.0, 1.0]));
        assert!(from_string("rgb(300 -5 12.4)").is_err());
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
    fn more_named_and_hsl_lch() {
        assert_eq!(from_string("violet"), Ok([238.0, 130.0, 238.0, 1.0]));
        assert_eq!(from_string("wheat"), Ok([245.0, 222.0, 179.0, 1.0]));
        assert_eq!(
            from_string("hsla(84, 51%, 87%, 0.7)"),
            Ok([225.0, 239.0, 205.0, 0.7])
        );
        assert_eq!(
            from_string("hsl(46, 24%, 82%)"),
            Ok([220.0, 215.0, 198.0, 1.0])
        );
        assert_eq!(
            from_string("hsl(50 80% 40%)"),
            Ok([184.0, 156.0, 20.0, 1.0])
        );
        assert_eq!(
            from_string("hsl(0 80% 50% / 25%)"),
            Ok([230.0, 26.0, 26.0, 0.25])
        );
        assert_eq!(
            from_string("hwb(50deg 30% 40%)"),
            Ok([153.0, 140.0, 77.0, 1.0])
        );
        assert_eq!(
            from_string("lch(54.29% 106.84 40.85)"),
            Ok(lcha_to_rgba(&[54.29, 106.84, 40.85, 1.0]))
        );
        assert!(from_string("hsl(oops)").is_err());
        assert!(from_string("hsla(5)").is_err());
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
