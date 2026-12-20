//! WKB read/write: ISO and EWKB, little and big endian, Z/M layouts.
//! geo-types stores XY only: Z and M values are skipped on read (the layout
//! records them) and written as 0 for Z/M layouts.
use crate::{Error, Result};
use ol_geom::geo_types::{
    Coord, Geometry as G, GeometryCollection, LineString, MultiLineString, MultiPoint,
    MultiPolygon, Point, Polygon,
};
use ol_geom::{Geometry, Layout};

const EWKB_Z: u32 = 0x8000_0000;
const EWKB_M: u32 = 0x4000_0000;
const EWKB_SRID: u32 = 0x2000_0000;

struct Reader<'a> {
    b: &'a [u8],
    pos: usize,
    srid: Option<u32>,
    layout: Layout,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8]> {
        let end = self.pos.checked_add(n).filter(|e| *e <= self.b.len());
        let end = end.ok_or_else(|| Error("WKB: unexpected end of data".into()))?;
        let s = &self.b[self.pos..end];
        self.pos = end;
        Ok(s)
    }
    fn u32(&mut self, le: bool) -> Result<u32> {
        let a: [u8; 4] = self.take(4)?.try_into().unwrap();
        Ok(if le {
            u32::from_le_bytes(a)
        } else {
            u32::from_be_bytes(a)
        })
    }
    fn f64(&mut self, le: bool) -> Result<f64> {
        let a: [u8; 8] = self.take(8)?.try_into().unwrap();
        Ok(if le {
            f64::from_le_bytes(a)
        } else {
            f64::from_be_bytes(a)
        })
    }
    fn count(&mut self, le: bool, min_item: usize) -> Result<usize> {
        let n = self.u32(le)? as usize;
        if n.saturating_mul(min_item) > self.b.len() - self.pos {
            return Err(Error("WKB: count exceeds data".into()));
        }
        Ok(n)
    }
    fn coord(&mut self, le: bool, stride: usize) -> Result<Coord<f64>> {
        let x = self.f64(le)?;
        let y = self.f64(le)?;
        for _ in 2..stride {
            self.f64(le)?;
        }
        Ok(Coord { x, y })
    }
    fn coords(&mut self, le: bool, stride: usize) -> Result<Vec<Coord<f64>>> {
        let n = self.count(le, 8 * stride)?;
        (0..n).map(|_| self.coord(le, stride)).collect()
    }
    fn polygon(&mut self, le: bool, stride: usize) -> Result<Polygon<f64>> {
        let n = self.count(le, 4)?;
        let mut rings = (0..n)
            .map(|_| self.coords(le, stride).map(LineString::new))
            .collect::<Result<Vec<_>>>()?;
        if rings.is_empty() {
            return Ok(Polygon::new(LineString::new(vec![]), vec![]));
        }
        let ext = rings.remove(0);
        Ok(Polygon::new(ext, rings))
    }
    fn geometry(&mut self, top: bool) -> Result<G<f64>> {
        let le = match self.take(1)?[0] {
            0 => false,
            1 => true,
            o => return Err(Error(format!("WKB: invalid byte order {o}"))),
        };
        let raw = self.u32(le)?;
        let (mut z, mut m) = (raw & EWKB_Z != 0, raw & EWKB_M != 0);
        if raw & EWKB_SRID != 0 {
            let s = self.u32(le)?;
            if top {
                self.srid = Some(s);
            }
        }
        let mut kind = raw & 0x0fff_ffff;
        // ISO: thousands encode the dimension.
        match kind / 1000 {
            0 => {}
            1 => z = true,
            2 => m = true,
            3 => {
                z = true;
                m = true;
            }
            _ => return Err(Error(format!("WKB: unsupported geometry type {kind}"))),
        }
        kind %= 1000;
        let layout = match (z, m) {
            (false, false) => Layout::XY,
            (true, false) => Layout::XYZ,
            (false, true) => Layout::XYM,
            (true, true) => Layout::XYZM,
        };
        if top {
            self.layout = layout;
        }
        let st = layout.stride();
        Ok(match kind {
            1 => {
                let c = self.coord(le, st)?;
                G::Point(Point(c))
            }
            2 => G::LineString(LineString::new(self.coords(le, st)?)),
            3 => G::Polygon(self.polygon(le, st)?),
            4 => {
                let n = self.count(le, 5)?;
                let mut pts = Vec::new();
                for _ in 0..n {
                    match self.geometry(false)? {
                        G::Point(p) => pts.push(p),
                        _ => return Err(Error("WKB: MultiPoint member is not a Point".into())),
                    }
                }
                G::MultiPoint(MultiPoint(pts))
            }
            5 => {
                let n = self.count(le, 5)?;
                let mut ls = Vec::new();
                for _ in 0..n {
                    match self.geometry(false)? {
                        G::LineString(l) => ls.push(l),
                        _ => return Err(Error("WKB: member is not a LineString".into())),
                    }
                }
                G::MultiLineString(MultiLineString(ls))
            }
            6 => {
                let n = self.count(le, 5)?;
                let mut ps = Vec::new();
                for _ in 0..n {
                    match self.geometry(false)? {
                        G::Polygon(p) => ps.push(p),
                        _ => return Err(Error("WKB: member is not a Polygon".into())),
                    }
                }
                G::MultiPolygon(MultiPolygon(ps))
            }
            7 => {
                let n = self.count(le, 5)?;
                let gs = (0..n)
                    .map(|_| self.geometry(false))
                    .collect::<Result<Vec<_>>>()?;
                G::GeometryCollection(GeometryCollection(gs))
            }
            k => return Err(Error(format!("WKB: unsupported geometry type {k}"))),
        })
    }
}

/// Decoded WKB: the geometry and the EWKB SRID when present.
pub struct Decoded {
    pub geometry: Geometry,
    pub srid: Option<u32>,
}

pub fn read_geometry_with_srid(bytes: &[u8]) -> Result<Decoded> {
    let mut r = Reader {
        b: bytes,
        pos: 0,
        srid: None,
        layout: Layout::XY,
    };
    let g = r.geometry(true)?;
    Ok(Decoded {
        geometry: Geometry::with_layout(g, r.layout),
        srid: r.srid,
    })
}

pub fn read_geometry(bytes: &[u8]) -> Result<Geometry> {
    Ok(read_geometry_with_srid(bytes)?.geometry)
}

/// Decode a hex string (whitespace trimmed, either case).
pub fn decode_hex(s: &str) -> Result<Vec<u8>> {
    let s = s.trim();
    if !s.len().is_multiple_of(2) || !s.is_ascii() {
        return Err(Error("WKB: invalid hex string".into()));
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(|_| Error("WKB: invalid hex".into())))
        .collect()
}

/// Uppercase hex, as OpenLayers writes it.
pub fn encode_hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect()
}

pub fn read_geometry_hex(s: &str) -> Result<Geometry> {
    read_geometry(&decode_hex(s)?)
}

#[derive(Clone, Copy, Debug)]
pub struct WriteOptions {
    pub little_endian: bool,
    /// EWKB flags (and SRID) instead of ISO type offsets.
    pub ewkb: bool,
    /// Written for EWKB on the outer geometry only.
    pub srid: Option<u32>,
}

impl Default for WriteOptions {
    fn default() -> Self {
        Self {
            little_endian: true,
            ewkb: true,
            srid: None,
        }
    }
}

struct Writer {
    out: Vec<u8>,
    o: WriteOptions,
    layout: Layout,
}

impl Writer {
    fn u32(&mut self, v: u32) {
        let b = if self.o.little_endian {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        };
        self.out.extend_from_slice(&b);
    }
    fn f64(&mut self, v: f64) {
        let b = if self.o.little_endian {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        };
        self.out.extend_from_slice(&b);
    }
    fn header(&mut self, kind: u32, srid: Option<u32>) {
        self.out.push(u8::from(self.o.little_endian));
        let (z, m) = match self.layout {
            Layout::XY => (false, false),
            Layout::XYZ => (true, false),
            Layout::XYM => (false, true),
            Layout::XYZM => (true, true),
        };
        let mut t = kind;
        let with_srid = self.o.ewkb && srid.is_some();
        if self.o.ewkb {
            if z {
                t |= EWKB_Z;
            }
            if m {
                t |= EWKB_M;
            }
            if with_srid {
                t |= EWKB_SRID;
            }
        } else {
            t += match (z, m) {
                (false, false) => 0,
                (true, false) => 1000,
                (false, true) => 2000,
                (true, true) => 3000,
            };
        }
        self.u32(t);
        if with_srid {
            self.u32(srid.unwrap());
        }
    }
    fn coord(&mut self, c: Coord<f64>) {
        self.f64(c.x);
        self.f64(c.y);
        for _ in 2..self.layout.stride() {
            self.f64(0.0);
        }
    }
    fn coords(&mut self, cs: &[Coord<f64>]) {
        self.u32(cs.len() as u32);
        for c in cs {
            self.coord(*c);
        }
    }
    fn polygon_body(&mut self, p: &Polygon<f64>) {
        let empty = p.exterior().0.is_empty();
        self.u32(if empty {
            0
        } else {
            1 + p.interiors().len() as u32
        });
        if !empty {
            self.coords(&p.exterior().0);
            for i in p.interiors() {
                self.coords(&i.0);
            }
        }
    }
    fn geometry(&mut self, g: &G<f64>, srid: Option<u32>) {
        match g {
            G::Point(p) => {
                self.header(1, srid);
                self.coord(p.0);
            }
            G::LineString(l) => {
                self.header(2, srid);
                self.coords(&l.0);
            }
            G::Line(l) => {
                self.header(2, srid);
                self.coords(&[l.start, l.end]);
            }
            G::Polygon(p) => {
                self.header(3, srid);
                self.polygon_body(p);
            }
            G::Rect(r) => self.geometry(&G::Polygon(r.to_polygon()), srid),
            G::Triangle(t) => self.geometry(&G::Polygon(t.to_polygon()), srid),
            G::MultiPoint(m) => {
                self.header(4, srid);
                self.u32(m.0.len() as u32);
                for p in &m.0 {
                    self.geometry(&G::Point(*p), None);
                }
            }
            G::MultiLineString(m) => {
                self.header(5, srid);
                self.u32(m.0.len() as u32);
                for l in &m.0 {
                    self.geometry(&G::LineString(l.clone()), None);
                }
            }
            G::MultiPolygon(m) => {
                self.header(6, srid);
                self.u32(m.0.len() as u32);
                for p in &m.0 {
                    self.geometry(&G::Polygon(p.clone()), None);
                }
            }
            G::GeometryCollection(c) => {
                self.header(7, srid);
                self.u32(c.0.len() as u32);
                for g in &c.0 {
                    self.geometry(g, None);
                }
            }
        }
    }
}

pub fn write_geometry(g: &Geometry, o: WriteOptions) -> Vec<u8> {
    let mut w = Writer {
        out: Vec::new(),
        o,
        layout: g.layout,
    };
    w.geometry(&g.geom, o.srid);
    w.out
}

pub fn write_geometry_hex(g: &Geometry, o: WriteOptions) -> String {
    encode_hex(&write_geometry(g, o))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn point_le_be_known_bytes() {
        let g = read_geometry_hex("0101000000000000000000F03F0000000000000040").unwrap();
        assert_eq!(g.geom, G::Point(Point::new(1.0, 2.0)));
        let be = read_geometry_hex("00000000013FF00000000000004000000000000000").unwrap();
        assert_eq!(be, g);
        let o = WriteOptions {
            ewkb: false,
            ..Default::default()
        };
        assert_eq!(
            write_geometry_hex(&g, o),
            "0101000000000000000000F03F0000000000000040"
        );
        let o = WriteOptions {
            little_endian: false,
            ewkb: false,
            srid: None,
        };
        assert_eq!(
            write_geometry_hex(&g, o),
            "00000000013FF00000000000004000000000000000"
        );
    }

    #[test]
    fn ewkb_srid_and_z() {
        // POINT Z (1 2 3) SRID=4326
        let hex = "01010000A0E6100000000000000000F03F00000000000000400000000000000840";
        let d = read_geometry_with_srid(&decode_hex(hex).unwrap()).unwrap();
        assert_eq!(d.srid, Some(4326));
        assert_eq!(d.geometry.layout, Layout::XYZ);
        assert_eq!(d.geometry.geom, G::Point(Point::new(1.0, 2.0)));
        let o = WriteOptions {
            srid: Some(4326),
            ..Default::default()
        };
        let out = write_geometry_hex(&d.geometry, o);
        assert!(out.starts_with("01010000A0E6100000"));
        // ISO PointZ
        let iso = "01E9030000000000000000F03F00000000000000400000000000000840";
        let g = read_geometry_hex(iso).unwrap();
        assert_eq!(g.layout, Layout::XYZ);
        let o = WriteOptions {
            ewkb: false,
            ..Default::default()
        };
        assert!(write_geometry_hex(&g, o).starts_with("01E9030000"));
    }

    #[test]
    fn roundtrip_all_types() {
        use crate::wkt;
        for s in [
            "POINT(1 2)",
            "LINESTRING(0 0,1 1,2 0)",
            "POLYGON((0 0,10 0,10 10,0 0),(1 1,2 1,2 2,1 1))",
            "MULTIPOINT((1 2),(3 4))",
            "MULTILINESTRING((0 0,1 1),(2 2,3 3))",
            "MULTIPOLYGON(((0 0,1 0,1 1,0 0)),((5 5,6 5,6 6,5 5)))",
            "GEOMETRYCOLLECTION(POINT(4 6),LINESTRING(4 6,7 10))",
        ] {
            let g = wkt::read_geometry(s).unwrap();
            for le in [true, false] {
                for ewkb in [true, false] {
                    let o = WriteOptions {
                        little_endian: le,
                        ewkb,
                        srid: Some(3857),
                    };
                    let b = write_geometry(&g, o);
                    assert_eq!(read_geometry(&b).unwrap(), g, "{s} {le} {ewkb}");
                }
            }
        }
    }

    #[test]
    fn zm_layouts_skip_values() {
        let mut g = crate::wkt::read_geometry("LINESTRING(1 2,3 4)").unwrap();
        for l in [Layout::XYM, Layout::XYZM] {
            g.layout = l;
            for ewkb in [true, false] {
                let o = WriteOptions {
                    ewkb,
                    ..Default::default()
                };
                let b = write_geometry(&g, o);
                assert_eq!(b.len(), 1 + 4 + 4 + 2 * 8 * l.stride());
                assert_eq!(read_geometry(&b).unwrap(), g);
            }
        }
    }

    #[test]
    fn errors() {
        assert!(read_geometry(&[]).is_err());
        assert!(read_geometry(&[2, 1, 0, 0, 0]).is_err());
        assert!(read_geometry(&[1, 1, 0, 0, 0, 0]).is_err());
        // absurd point count must not allocate
        assert!(read_geometry(&[1, 2, 0, 0, 0, 255, 255, 255, 255]).is_err());
        assert!(decode_hex("0G").is_err());
        assert!(decode_hex("abc").is_err());
    }
}
