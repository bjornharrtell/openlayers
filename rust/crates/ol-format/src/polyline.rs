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
