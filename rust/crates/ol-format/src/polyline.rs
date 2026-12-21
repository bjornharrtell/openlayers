//! Encoded polyline algorithm (`ol/format/Polyline`): LineString only.
//! The encoding stores latitude first; geometries here are lon/lat (x/y)
//! like in OpenLayers (which flips x and y). Z is kept for `XYZ`.
use crate::{Error, Result};
use ol_geom::geo_types::{Coord, Geometry as G, LineString};
use ol_geom::{Feature, Geometry, Layout};

pub const DEFAULT_FACTOR: f64 = 1e5;

fn encode_unsigned(mut n: u64, out: &mut String) {
    while n >= 0x20 {
        out.push(char::from(((0x20 | (n & 0x1f)) + 63) as u8));
        n >>= 5;
    }
    out.push(char::from((n + 63) as u8));
}

fn encode_signed(v: i64, out: &mut String) {
    let u = if v < 0 {
        !((v as u64) << 1)
    } else {
        (v as u64) << 1
    };
    encode_unsigned(u, out);
}

/// Encode flat numbers with `stride` values per point as deltas.
pub fn encode_deltas(numbers: &[f64], stride: usize, factor: f64) -> String {
    let mut last = vec![0i64; stride];
    let mut out = String::new();
    for chunk in numbers.chunks(stride) {
        for (d, v) in chunk.iter().enumerate() {
            let num = (v * factor).round() as i64;
            encode_signed(num - last[d], &mut out);
            last[d] = num;
        }
    }
    out
}

/// Decode deltas back to flat numbers.
pub fn decode_deltas(s: &str, stride: usize, factor: f64) -> Result<Vec<f64>> {
    let mut nums = Vec::new();
    let (mut cur, mut shift) = (0i64, 0u32);
    for c in s.bytes() {
        if !(63..=126).contains(&c) {
            return Err(Error(format!("invalid polyline character: {c}")));
        }
        let b = (c - 63) as i64;
        if shift > 60 {
            return Err(Error("polyline number too large".into()));
        }
        cur |= (b & 0x1f) << shift;
        if b < 0x20 {
            nums.push(if cur & 1 != 0 { !(cur >> 1) } else { cur >> 1 });
            cur = 0;
            shift = 0;
        } else {
            shift += 5;
        }
    }
    if shift != 0 {
        return Err(Error("truncated polyline".into()));
    }
    if nums.len() % stride != 0 {
        return Err(Error(
            "polyline length is not a multiple of the stride".into(),
        ));
    }
    let mut last = vec![0i64; stride];
    let mut out = Vec::with_capacity(nums.len());
    for chunk in nums.chunks(stride) {
        for (d, n) in chunk.iter().enumerate() {
            last[d] += n;
            out.push(last[d] as f64 / factor);
        }
    }
    Ok(out)
}

// ---- JS-compatible integer helpers (32-bit semantics like `ol/format/Polyline.js`) ----

/// `encodeUnsignedInteger(num)`.
pub fn encode_unsigned_integer(num: f64) -> String {
    let mut n = num as i64 as i32;
    let mut out = String::new();
    while n >= 0x20 {
        out.push(char::from(((0x20 | (n & 0x1f)) + 63) as u8));
        n >>= 5;
    }
    out.push(char::from((n + 63) as u8));
    out
}

/// `encodeUnsignedIntegers(numbers)`.
pub fn encode_unsigned_integers(numbers: &[f64]) -> String {
    numbers
        .iter()
        .map(|n| encode_unsigned_integer(*n))
        .collect()
}

/// `decodeUnsignedIntegers(encoded)`.
pub fn decode_unsigned_integers(encoded: &str) -> Vec<f64> {
    let mut numbers = Vec::new();
    let (mut current, mut shift) = (0i32, 0u32);
    for u in encoded.encode_utf16() {
        let b = i32::from(u) - 63;
        current |= (b & 0x1f).wrapping_shl(shift);
        if b < 0x20 {
            numbers.push(f64::from(current));
            current = 0;
            shift = 0;
        } else {
            shift += 5;
        }
    }
    numbers
}

/// `encodeSignedIntegers(numbers)`.
pub fn encode_signed_integers(numbers: &[f64]) -> String {
    let v: Vec<f64> = numbers
        .iter()
        .map(|n| {
            let num = *n as i64 as i32;
            f64::from(if num < 0 {
                !num.wrapping_shl(1)
            } else {
                num.wrapping_shl(1)
            })
        })
        .collect();
    encode_unsigned_integers(&v)
}

/// `decodeSignedIntegers(encoded)`.
pub fn decode_signed_integers(encoded: &str) -> Vec<f64> {
    decode_unsigned_integers(encoded)
        .into_iter()
        .map(|n| {
            let num = n as i32;
            f64::from(if num & 1 != 0 { !(num >> 1) } else { num >> 1 })
        })
        .collect()
}

fn js_factor(f: Option<f64>) -> f64 {
    f.filter(|f| *f != 0.0 && !f.is_nan())
        .unwrap_or(DEFAULT_FACTOR)
}

/// `encodeFloats(numbers, factor)`.
pub fn encode_floats(numbers: &[f64], factor: Option<f64>) -> String {
    let f = js_factor(factor);
    let v: Vec<f64> = numbers.iter().map(|n| (n * f + 0.5).floor()).collect();
    encode_signed_integers(&v)
}

/// `decodeFloats(encoded, factor)`.
pub fn decode_floats(encoded: &str, factor: Option<f64>) -> Vec<f64> {
    let f = js_factor(factor);
    decode_signed_integers(encoded)
        .into_iter()
        .map(|n| n / f)
        .collect()
}

/// `encodeDeltas(numbers, stride, factor)` with JS rounding.
pub fn encode_deltas_js(numbers: &[f64], stride: usize, factor: Option<f64>) -> String {
    let f = js_factor(factor);
    let mut last = vec![0.0f64; stride.max(1)];
    let mut out = Vec::with_capacity(numbers.len());
    for (i, n) in numbers.iter().enumerate() {
        let d = i % stride.max(1);
        let value = n * f;
        let num = if value < 0.0 {
            (value - 0.5).ceil()
        } else {
            (value + 0.5).floor()
        };
        out.push(num - last[d]);
        last[d] = num;
    }
    encode_signed_integers(&out)
}

/// `decodeDeltas(encoded, stride, factor)`.
pub fn decode_deltas_js(encoded: &str, stride: usize, factor: Option<f64>) -> Vec<f64> {
    let f = js_factor(factor);
    let mut last = vec![0.0f64; stride.max(1)];
    decode_signed_integers(encoded)
        .into_iter()
        .enumerate()
        .map(|(i, n)| {
            let d = i % stride.max(1);
            last[d] += n;
            last[d] / f
        })
        .collect()
}

fn stride(layout: Layout) -> Result<usize> {
    match layout {
        Layout::XY => Ok(2),
        Layout::XYZ => Ok(3),
        _ => Err(Error("polyline supports only XY and XYZ layouts".into())),
    }
}

/// Read an encoded polyline as a LineString (`layout` XY or XYZ; Z is
/// dropped from the geometry value, the layout records it).
pub fn read_geometry(s: &str, layout: Layout, factor: f64) -> Result<Geometry> {
    let st = stride(layout)?;
    let n = decode_deltas(s.trim(), st, factor)?;
    let coords: Vec<Coord<f64>> = n.chunks(st).map(|c| Coord { x: c[1], y: c[0] }).collect();
    Ok(Geometry::with_layout(
        G::LineString(LineString::new(coords)),
        layout,
    ))
}

pub fn read_feature(s: &str, layout: Layout, factor: f64) -> Result<Feature> {
    Ok(Feature::with_geometry(read_geometry(s, layout, factor)?))
}

/// Encode a LineString. Z values are written as 0 for `XYZ` (geo-types
/// does not store them).
pub fn write_geometry(g: &Geometry, factor: f64) -> Result<String> {
    let G::LineString(l) = &g.geom else {
        return Err(Error("Polyline can only encode a LineString".into()));
    };
    let st = stride(g.layout)?;
    let mut flat = Vec::with_capacity(l.0.len() * st);
    for c in &l.0 {
        flat.push(c.y);
        flat.push(c.x);
        if st == 3 {
            flat.push(0.0);
        }
    }
    Ok(encode_deltas(&flat, st, factor))
}

pub fn write_feature(f: &Feature, factor: f64) -> Result<String> {
    match &f.geometry {
        Some(g) => write_geometry(g, factor),
        None => Err(Error("feature has no geometry".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // Values from the OpenLayers Polyline spec / Google documentation.
    const GOOGLE: &str = "_p~iF~ps|U_ulLnnqC_mqNvxq`@";
    #[test]
    fn js_integer_helpers() {
        assert_eq!(encode_signed_integers(&[0.0, -1.0, 5.0]), "?@I");
        assert_eq!(decode_signed_integers("?@I"), vec![0.0, -1.0, 5.0]);
        assert_eq!(encode_unsigned_integer(174.0), "mD");
        assert_eq!(decode_unsigned_integers("mD"), vec![174.0]);
        assert_eq!(encode_floats(&[0.0, -0.5], Some(10.0)), "?H");
        assert_eq!(decode_floats("?H", Some(10.0)), vec![0.0, -0.5]);
        let enc = encode_deltas_js(&[38.5, -120.2, 40.7, -120.95], 2, None);
        assert_eq!(enc, "_p~iF~ps|U_ulLnnqC");
        assert_eq!(
            decode_deltas_js(&enc, 2, None),
            vec![38.5, -120.2, 40.7, -120.95]
        );
    }
    #[test]
    fn google_example() {
        let g = read_geometry(GOOGLE, Layout::XY, 1e5).unwrap();
        let G::LineString(l) = &g.geom else { panic!() };
        let pts: Vec<(f64, f64)> = l.0.iter().map(|c| (c.x, c.y)).collect();
        assert_eq!(
            pts,
            vec![(-120.2, 38.5), (-120.95, 40.7), (-126.453, 43.252)]
        );
        assert_eq!(write_geometry(&g, 1e5).unwrap(), GOOGLE);
    }
    #[test]
    fn factor_1e6_roundtrip() {
        let g = Geometry::new(G::LineString(LineString::from(vec![
            (2.294481, 48.858370),
            (-0.1278, 51.5074),
        ])));
        let s = write_geometry(&g, 1e6).unwrap();
        assert_eq!(read_geometry(&s, Layout::XY, 1e6).unwrap(), g);
        assert_ne!(s, write_geometry(&g, 1e5).unwrap());
    }
    #[test]
    fn xyz_layout() {
        let s = encode_deltas(&[38.5, -120.2, 10.0, 40.7, -120.95, 12.5], 3, 1e5);
        let g = read_geometry(&s, Layout::XYZ, 1e5).unwrap();
        assert_eq!(g.layout, Layout::XYZ);
        let G::LineString(l) = &g.geom else { panic!() };
        assert_eq!(l.0.len(), 2);
        assert_eq!(
            l.0[1],
            Coord {
                x: -120.95,
                y: 40.7
            }
        );
    }
    #[test]
    fn errors_and_feature() {
        assert!(read_geometry("abc\u{7f}", Layout::XY, 1e5).is_err());
        assert!(read_geometry("_p~iF", Layout::XY, 1e5).is_err());
        assert!(read_geometry("_", Layout::XYM, 1e5).is_err());
        let f = read_feature(GOOGLE, Layout::XY, 1e5).unwrap();
        assert_eq!(write_feature(&f, 1e5).unwrap(), GOOGLE);
        assert!(write_feature(&Feature::new(), 1e5).is_err());
        let p = Geometry::new(G::Point(ol_geom::geo_types::Point::new(1.0, 2.0)));
        assert!(write_geometry(&p, 1e5).is_err());
    }
}
