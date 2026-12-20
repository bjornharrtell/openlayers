//! GPX 1.0/1.1 read and write (`ol/format/GPX`).
//!
//! Read: `wpt` -> Point, `rte` -> LineString, `trk` -> MultiLineString (one
//! line per `trkseg`). The layout is XYZ / XYM / XYZM when `ele` / `time`
//! are present. geo-types stores XY only, so the `ele` and `time` values
//! themselves are not kept (OpenLayers stores them in the geometry); the
//! layout records that they existed. Point properties other than `ele` and
//! `time` become feature properties: strings, numbers for `number`, `sat`,
//! `dgpsid`, `magvar`, `geoidheight`, `hdop`, `vdop`, `pdop`,
//! `ageofdgpsdata`; `link` is the href, with `linkText` / `linkType`.
//! `extensions` are ignored. Write: Point -> `wpt`, LineString -> `rte`,
//! MultiLineString -> `trk`; other geometries are skipped.
use crate::xml::{self, escape, Element};
use crate::{Error, Result};
use ol_geom::geo_types::{Coord, Geometry as G, LineString, MultiLineString, Point};
use ol_geom::{Feature, Geometry, Layout};
use serde_json::Value;

const NUMERIC: [&str; 9] = [
    "number",
    "sat",
    "dgpsid",
    "magvar",
    "geoidheight",
    "hdop",
    "vdop",
    "pdop",
    "ageofdgpsdata",
];

const COMMON: [&str; 5] = ["name", "cmt", "desc", "src", "type"];

/// Seconds since the epoch of an ISO 8601 date-time (`Z`, offset, or none
/// = UTC; fractions allowed).
pub fn parse_date_time(s: &str) -> Option<f64> {
    let s = s.trim();
    let (date, rest) = s.split_once(['T', 't', ' '])?;
    let mut d = date.split('-');
    let y: i64 = d.next()?.parse().ok()?;
    let m: i64 = d.next()?.parse().ok()?;
    let day: i64 = d.next()?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&day) {
        return None;
    }
    let (time, off) = match rest.find(['Z', 'z', '+', '-']) {
        Some(i) => (&rest[..i], Some(&rest[i..])),
        None => (rest, None),
    };
    let mut t = time.split(':');
    let h: f64 = t.next()?.parse().ok()?;
    let mi: f64 = t.next()?.parse().ok()?;
    let sec: f64 = t.next().map_or(Some(0.0), |x| x.parse().ok())?;
    let mut secs = days_from_civil(y, m, day) as f64 * 86400.0 + h * 3600.0 + mi * 60.0 + sec;
    if let Some(o) = off {
        if o.len() > 1 {
            let sign = if o.starts_with('-') { -1.0 } else { 1.0 };
            let o = &o[1..];
            let (oh, om) = o
                .split_once(':')
                .unwrap_or((&o[..o.len().min(2)], o.get(2..).unwrap_or("0")));
            let oh: f64 = oh.parse().ok()?;
            let om: f64 = if om.is_empty() { 0.0 } else { om.parse().ok()? };
            secs -= sign * (oh * 3600.0 + om * 60.0);
        }
    }
    Some(secs)
}

/// `YYYY-MM-DDTHH:MM:SSZ` of epoch seconds (fractions dropped).
pub fn format_date_time(secs: f64) -> String {
    let s = secs.floor() as i64;
    let (days, rem) = (s.div_euclid(86400), s.rem_euclid(86400));
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

#[derive(Default)]
struct Dim {
    z: bool,
    m: bool,
}

impl Dim {
    fn layout(&self) -> Layout {
        match (self.z, self.m) {
            (true, true) => Layout::XYZM,
            (true, false) => Layout::XYZ,
            (false, true) => Layout::XYM,
            _ => Layout::XY,
        }
    }
}

fn attr_f64(e: &Element, k: &str) -> f64 {
    e.attr(k).and_then(|v| v.trim().parse().ok()).unwrap_or(0.0)
}

fn point_coord(e: &Element, dim: &mut Dim) -> Coord<f64> {
    if e.child("ele").is_some() {
        dim.z = true;
    }
    if e.child("time").is_some() {
        dim.m = true;
    }
    Coord {
        x: attr_f64(e, "lon"),
        y: attr_f64(e, "lat"),
    }
}

/// Feature properties of a `wpt` / `rte` / `trk` element.
fn properties(e: &Element, skip_time_ele: bool) -> serde_json::Map<String, Value> {
    let mut p = serde_json::Map::new();
    for c in e.elements() {
        let name = c.name.as_str();
        if skip_time_ele && (name == "ele" || name == "time") {
            continue;
        }
        if COMMON.contains(&name) || name == "sym" || name == "fix" {
            p.insert(name.into(), Value::String(c.text().trim().into()));
        } else if NUMERIC.contains(&name) {
            if let Ok(n) = c.text().trim().parse::<f64>() {
                if let Some(n) = serde_json::Number::from_f64(n) {
                    p.insert(name.into(), Value::Number(n));
                }
            }
        } else if name == "link" {
            if let Some(h) = c.attr("href") {
                p.insert("link".into(), Value::String(h.into()));
            }
            if let Some(t) = c.child_text("text") {
                p.insert("linkText".into(), Value::String(t));
            }
            if let Some(t) = c.child_text("type") {
                p.insert("linkType".into(), Value::String(t));
            }
        }
    }
    p
}

fn read_wpt(e: &Element) -> Feature {
    let mut dim = Dim::default();
    let c = point_coord(e, &mut dim);
    let mut f = Feature::with_geometry(Geometry::with_layout(G::Point(Point(c)), dim.layout()));
    f.properties = properties(e, true);
    f
}

fn read_rte(e: &Element) -> Feature {
    let mut dim = Dim::default();
    let cs: Vec<_> = e
        .children_named("rtept")
        .map(|p| point_coord(p, &mut dim))
        .collect();
    let mut f = Feature::with_geometry(Geometry::with_layout(
        G::LineString(LineString::new(cs)),
        dim.layout(),
    ));
    f.properties = properties(e, false);
    f
}

fn read_trk(e: &Element) -> Feature {
    let mut dim = Dim::default();
    let lines: Vec<_> = e
        .children_named("trkseg")
        .map(|s| {
            LineString::new(
                s.children_named("trkpt")
                    .map(|p| point_coord(p, &mut dim))
                    .collect(),
            )
        })
        .collect();
    let mut f = Feature::with_geometry(Geometry::with_layout(
        G::MultiLineString(MultiLineString(lines)),
        dim.layout(),
    ));
    f.properties = properties(e, false);
    f
}

/// Read the waypoints, routes and tracks of a `<gpx>` document, in
/// document order.
pub fn read_features(text: &str) -> Result<Vec<Feature>> {
    let root = xml::parse(text)?;
    if root.name != "gpx" {
        return Ok(Vec::new());
    }
    Ok(root
        .elements()
        .filter_map(|e| match e.name.as_str() {
            "wpt" => Some(read_wpt(e)),
            "rte" => Some(read_rte(e)),
            "trk" => Some(read_trk(e)),
            _ => None,
        })
        .collect())
}

/// `<metadata>` as `name`, `desc`, `keywords`, `time` (seconds) and
/// `author` / `link` when present; `None` without metadata.
pub fn read_metadata(text: &str) -> Result<Option<serde_json::Map<String, Value>>> {
    let root = xml::parse(text)?;
    let Some(m) = root.child("metadata") else {
        return Ok(None);
    };
    let mut o = serde_json::Map::new();
    for k in ["name", "desc", "keywords"] {
        if let Some(t) = m.child_text(k) {
            o.insert(k.into(), Value::String(t));
        }
    }
    if let Some(t) = m.child_text("time").and_then(|t| parse_date_time(&t)) {
        o.insert("time".into(), serde_json::json!(t));
    }
    if let Some(n) = m.child("author").and_then(|a| a.child_text("name")) {
        o.insert("author".into(), serde_json::json!({ "name": n }));
    }
    if let Some(h) = m.child("link").and_then(|l| l.attr("href")) {
        o.insert("link".into(), Value::String(h.into()));
    }
    Ok(if o.is_empty() { None } else { Some(o) })
}

fn text_el(out: &mut String, name: &str, v: &str) {
    out.push_str(&format!("<{name}>{}</{name}>", escape(v)));
}

fn value_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// Child elements from feature properties, in GPX schema order.
fn write_props(out: &mut String, f: &Feature, order: &[&str]) {
    for k in order {
        let Some(v) = f.get(k) else { continue };
        if *k == "link" {
            if let Some(h) = value_text(v) {
                out.push_str(&format!("<link href=\"{}\">", escape(&h)));
                if let Some(t) = f.get("linkText").and_then(value_text) {
                    text_el(out, "text", &t);
                }
                if let Some(t) = f.get("linkType").and_then(value_text) {
                    text_el(out, "type", &t);
                }
                out.push_str("</link>");
            }
        } else if *k == "time" {
            if let Some(t) = v.as_f64() {
                text_el(out, "time", &format_date_time(t));
            }
        } else if let Some(t) = value_text(v) {
            text_el(out, k, &t);
        }
    }
}

const WPT_ORDER: [&str; 18] = [
    "ele",
    "time",
    "magvar",
    "geoidheight",
    "name",
    "cmt",
    "desc",
    "src",
    "link",
    "sym",
    "type",
    "fix",
    "sat",
    "hdop",
    "vdop",
    "pdop",
    "ageofdgpsdata",
    "dgpsid",
];
const LINE_ORDER: [&str; 7] = ["name", "cmt", "desc", "src", "link", "number", "type"];

fn write_pt(out: &mut String, tag: &str, c: Coord<f64>, f: &Feature, order: &[&str]) {
    out.push_str(&format!("<{tag} lat=\"{}\" lon=\"{}\">", c.y, c.x));
    write_props(out, f, order);
    out.push_str(&format!("</{tag}>"));
}

/// A GPX 1.1 document. LineString -> `rte`, MultiLineString -> `trk`,
/// Point -> `wpt`; features with another geometry are skipped. Points of
/// routes and tracks are written without `ele` / `time` (not stored).
pub fn write_features(features: &[Feature]) -> Result<String> {
    let mut out = String::from(
        "<gpx xmlns=\"http://www.topografix.com/GPX/1/1\" \
         xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" \
         xsi:schemaLocation=\"http://www.topografix.com/GPX/1/1 \
         http://www.topografix.com/GPX/1/1/gpx.xsd\" version=\"1.1\" creator=\"OpenLayers\">",
    );
    let no_props = Feature::new();
    for f in features {
        let Some(g) = &f.geometry else { continue };
        match &g.geom {
            G::Point(p) => write_pt(&mut out, "wpt", p.0, f, &WPT_ORDER),
            G::LineString(l) => {
                out.push_str("<rte>");
                write_props(&mut out, f, &LINE_ORDER);
                for c in &l.0 {
                    write_pt(&mut out, "rtept", *c, &no_props, &[]);
                }
                out.push_str("</rte>");
            }
            G::MultiLineString(m) => {
                out.push_str("<trk>");
                write_props(&mut out, f, &LINE_ORDER);
                for l in &m.0 {
                    out.push_str("<trkseg>");
                    for c in &l.0 {
                        write_pt(&mut out, "trkpt", *c, &no_props, &[]);
                    }
                    out.push_str("</trkseg>");
                }
                out.push_str("</trk>");
            }
            _ => {}
        }
    }
    out.push_str("</gpx>");
    // Fail on our own invalid output rather than hand out broken XML.
    xml::parse(&out).map_err(|e| Error(format!("GPX write: {e}")))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GPX: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<gpx version="1.1" creator="t" xmlns="http://www.topografix.com/GPX/1/1">
 <metadata><name>Meta</name><desc>D</desc><time>2012-03-04T05:06:07Z</time>
  <author><name>Me</name></author><link href="http://x"/></metadata>
 <wpt lat="1" lon="2"><ele>3</ele><time>2012-03-04T05:06:07Z</time><name>W &amp; 1</name>
  <cmt>c</cmt><desc>d</desc><src>s</src><type>t</type><sat>7</sat>
  <link href="http://l"><text>L</text><type>text/html</type></link></wpt>
 <wpt lat="5" lon="6"/>
 <rte><name>R</name><number>2</number><rtept lat="1" lon="1"/><rtept lat="2" lon="2"><ele>5</ele></rtept></rte>
 <trk><name>T</name>
  <trkseg><trkpt lat="1" lon="2"><time>2012-03-04T05:06:07Z</time></trkpt><trkpt lat="3" lon="4"/></trkseg>
  <trkseg><trkpt lat="5" lon="6"><ele>1</ele><time>2012-03-04T05:06:08Z</time></trkpt></trkseg></trk>
</gpx>"#;

    #[test]
    fn reads_wpt_rte_trk() {
        let fs = read_features(GPX).unwrap();
        assert_eq!(fs.len(), 4);
        let w = &fs[0];
        assert_eq!(
            w.geometry.as_ref().unwrap().geom,
            G::Point(Point::new(2.0, 1.0))
        );
        assert_eq!(w.geometry.as_ref().unwrap().layout, Layout::XYZM);
        assert_eq!(w.get("name"), Some(&serde_json::json!("W & 1")));
        assert_eq!(w.get("sat"), Some(&serde_json::json!(7.0)));
        assert_eq!(w.get("link"), Some(&serde_json::json!("http://l")));
        assert_eq!(w.get("linkText"), Some(&serde_json::json!("L")));
        assert_eq!(w.get("linkType"), Some(&serde_json::json!("text/html")));
        for k in ["cmt", "desc", "src", "type"] {
            assert!(w.get(k).is_some(), "{k}");
        }
        assert!(w.get("ele").is_none() && w.get("time").is_none());
        assert_eq!(fs[1].geometry.as_ref().unwrap().layout, Layout::XY);
        let r = &fs[2];
        assert_eq!(r.get("number"), Some(&serde_json::json!(2.0)));
        assert_eq!(r.geometry.as_ref().unwrap().layout, Layout::XYZ);
        assert!(
            matches!(r.geometry.as_ref().unwrap().geom, G::LineString(ref l) if l.0.len() == 2)
        );
        let t = &fs[3];
        assert_eq!(t.geometry.as_ref().unwrap().layout, Layout::XYZM);
        let G::MultiLineString(m) = &t.geometry.as_ref().unwrap().geom else {
            panic!()
        };
        assert_eq!(m.0.len(), 2);
        assert_eq!(m.0[0].0.len(), 2);
    }

    #[test]
    fn metadata() {
        let m = read_metadata(GPX).unwrap().unwrap();
        assert_eq!(m["name"], "Meta");
        assert_eq!(m["time"], 1330837567.0);
        assert_eq!(m["author"]["name"], "Me");
        assert_eq!(m["link"], "http://x");
        assert!(read_metadata("<gpx/>").unwrap().is_none());
    }

    #[test]
    fn date_time() {
        assert_eq!(parse_date_time("1970-01-01T00:00:00Z"), Some(0.0));
        assert_eq!(
            parse_date_time("2012-03-04T05:06:07.500Z"),
            Some(1330837567.5)
        );
        assert_eq!(
            parse_date_time("2012-03-04T07:06:07+02:00"),
            Some(1330837567.0)
        );
        assert_eq!(parse_date_time("nope"), None);
        assert_eq!(format_date_time(1330837567.0), "2012-03-04T05:06:07Z");
        assert_eq!(format_date_time(-1.0), "1969-12-31T23:59:59Z");
    }

    #[test]
    fn write_roundtrip() {
        let fs = read_features(GPX).unwrap();
        let out = write_features(&fs).unwrap();
        let again = read_features(&out).unwrap();
        assert_eq!(again.len(), 4);
        assert_eq!(again[0].get("name"), fs[0].get("name"));
        assert_eq!(again[0].get("linkText"), fs[0].get("linkText"));
        assert_eq!(
            again[3].geometry.as_ref().unwrap().geom,
            fs[3].geometry.as_ref().unwrap().geom
        );
        assert_eq!(
            again[2].geometry.as_ref().unwrap().geom,
            fs[2].geometry.as_ref().unwrap().geom
        );
        assert!(out.contains("version=\"1.1\"") && out.contains("creator=\"OpenLayers\""));
        // `time` as seconds in properties is written as ISO text.
        let mut f = Feature::with_geometry(Geometry::new(G::Point(Point::new(1.0, 2.0))));
        f.set("time", serde_json::json!(1330837567.0));
        f.set("ele", serde_json::json!(4.5));
        let out = write_features(&[f]).unwrap();
        assert!(out.contains("<ele>4.5</ele><time>2012-03-04T05:06:07Z</time>"));
        assert!(out.contains("<wpt lat=\"2\" lon=\"1\">"));
    }

    #[test]
    fn real_fixture_and_non_gpx() {
        let fells = include_str!("../../../../examples/data/gpx/fells_loop.gpx");
        let fs = read_features(fells).unwrap();
        assert!(!fs.is_empty());
        assert!(read_features("<kml/>").unwrap().is_empty());
        assert!(read_features("<gpx>").is_err());
    }
}
