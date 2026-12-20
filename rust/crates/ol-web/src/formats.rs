//! Vector formats beyond GeoJSON as the facade uses them: a [`Kind`] with
//! its options, reading and writing with `dataProjection` /
//! `featureProjection` conversion, and KML style descriptors turned into
//! render styles. Pure Rust, tested natively.
use crate::geomjson::transform_geometry;
pub use ol_format::{gpx, kml, topojson};
use ol_format::{polyline, wkb, wkt};
use ol_geom::geo_types::Geometry as G;
use ol_geom::{Feature, Geometry, Layout};
use ol_render::style::{
    FeatureStyle, Fill, IconAnchorUnits, IconOrigin, IconStyle, ImageStyle, Stroke, TextAlign,
    TextStyle,
};
use std::rc::Rc;

/// Text (XML, WKT, JSON, hex WKB, polyline) or raw bytes (binary WKB).
#[derive(Clone, Debug)]
pub enum Payload {
    Text(String),
    Bytes(Vec<u8>),
}

impl Payload {
    fn text(&self) -> String {
        match self {
            Payload::Text(s) => s.clone(),
            Payload::Bytes(b) => String::from_utf8_lossy(b).into_owned(),
        }
    }
}

/// A feature and the style the format derived for it (KML).
pub type ReadFeature = (Feature, Option<Vec<FeatureStyle>>);

/// Reader installed on a `VectorSource`: `(payload, data, feature)`
/// projection codes in, features out.
pub type FormatReader = Rc<dyn Fn(&Payload, &str, &str) -> Result<Vec<ReadFeature>, String>>;

/// SRID written by WKB (EWKB only).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Srid {
    /// From the data projection code `EPSG:n`.
    FromProjection,
    Value(u32),
    Omit,
}

#[derive(Clone, Debug)]
pub struct WkbOptions {
    pub split_collection: bool,
    /// Hex text instead of bytes (reading and writing).
    pub hex: bool,
    pub little_endian: bool,
    pub ewkb: bool,
    pub srid: Srid,
}

impl Default for WkbOptions {
    fn default() -> Self {
        Self {
            split_collection: false,
            hex: true,
            little_endian: true,
            ewkb: true,
            srid: Srid::FromProjection,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Kind {
    Kml {
        extract_styles: bool,
        show_point_names: bool,
        /// Style of placemarks without a (resolvable) style.
        default_style: Option<Vec<FeatureStyle>>,
    },
    Gpx,
    TopoJson(topojson::Options),
    Wkt {
        split_collection: bool,
    },
    Polyline {
        factor: f64,
        layout: Layout,
    },
    Wkb(WkbOptions),
}

pub enum Output {
    Text(String),
    Bytes(Vec<u8>),
}

impl Kind {
    /// OpenLayers `getType()`: how a source loads the data.
    pub fn format_type(&self) -> &'static str {
        match self {
            Kind::Kml { .. } | Kind::Gpx => "xml",
            Kind::TopoJson(_) => "json",
            Kind::Wkb(o) if !o.hex => "arraybuffer",
            _ => "text",
        }
    }
    /// Binary input (`ArrayBuffer`) is understood.
    pub fn accepts_bytes(&self) -> bool {
        matches!(self, Kind::Wkb(_))
    }
    /// The response must be fetched as bytes.
    pub fn is_binary(&self) -> bool {
        matches!(self, Kind::Wkb(o) if !o.hex)
    }
}

fn convert(g: Geometry, from: &str, to: Option<&str>) -> Result<Geometry, String> {
    match to.filter(|t| *t != from) {
        Some(t) => transform_geometry(&g, from, t),
        None => Ok(g),
    }
}

fn convert_features(fs: &mut [ReadFeature], from: &str, to: Option<&str>) -> Result<(), String> {
    for (f, _) in fs {
        if let Some(g) = f.geometry.take() {
            f.geometry = Some(convert(g, from, to)?);
        }
    }
    Ok(())
}

fn rgba(c: [f64; 4]) -> [f32; 4] {
    [
        (c[0] / 255.0) as f32,
        (c[1] / 255.0) as f32,
        (c[2] / 255.0) as f32,
        c[3] as f32,
    ]
}

fn stroke(c: [f64; 4], w: f64) -> Stroke {
    Stroke {
        color: rgba(c),
        width: w as f32,
        ..Default::default()
    }
}

fn f2(v: [f64; 2]) -> [f32; 2] {
    [v[0] as f32, v[1] as f32]
}

/// Render style of a KML style descriptor.
pub fn style_from_desc(d: &kml::StyleDesc) -> FeatureStyle {
    let units = |u: &str| {
        if u == "fraction" {
            IconAnchorUnits::Fraction
        } else {
            IconAnchorUnits::Pixels
        }
    };
    let image = d.image.as_ref().map(|i| {
        let mut s = IconStyle {
            src: i.src.clone(),
            cross_origin: Some("anonymous".into()),
            color: i.color.map(rgba),
            rotation: i.rotation.unwrap_or(0.0) as f32,
            size: i.size.map(f2),
            ..Default::default()
        };
        if let Some(a) = i.anchor {
            s.anchor = f2(a);
            s.anchor_x_units = units(i.anchor_x_units);
            s.anchor_y_units = units(i.anchor_y_units);
            s.anchor_origin = match i.anchor_origin {
                "top-left" => IconOrigin::TopLeft,
                "top-right" => IconOrigin::TopRight,
                "bottom-right" => IconOrigin::BottomRight,
                _ => IconOrigin::BottomLeft,
            };
        }
        if let Some(sc) = i.scale {
            s.scale = [sc as f32; 2];
        }
        // KML `gx:x` / `gx:y` count from the bottom-left; the offset is
        // applied as given (top-left) because the image height is unknown.
        if let Some(o) = i.offset {
            s.offset = f2(o);
        }
        ImageStyle::Icon(s)
    });
    let text = d.text.as_ref().map(|t| TextStyle {
        text: t.text.clone(),
        font: t.font.to_string(),
        scale: [t.scale as f32; 2],
        offset_x: t.offset_x as f32,
        offset_y: t.offset_y as f32,
        text_align: if t.align == "left" {
            TextAlign::Left
        } else {
            TextAlign::Start
        },
        fill: Some(Fill {
            color: rgba(t.fill),
        }),
        stroke: t.stroke.map(|(c, w)| stroke(c, w)),
        ..Default::default()
    });
    FeatureStyle {
        fill: d.fill.map(|c| Fill { color: rgba(c) }),
        stroke: d.stroke.map(|(c, w)| stroke(c, w)),
        image,
        text,
        ..Default::default()
    }
}

fn plain(fs: Vec<Feature>) -> Vec<ReadFeature> {
    fs.into_iter().map(|f| (f, None)).collect()
}

fn split(g: Geometry) -> Vec<Feature> {
    match g.geom {
        G::GeometryCollection(c) => {
            c.0.into_iter()
                .map(|m| Feature::with_geometry(Geometry::with_layout(m, g.layout)))
                .collect()
        }
        _ => vec![Feature::with_geometry(g)],
    }
}

fn err(e: ol_format::Error) -> String {
    e.to_string()
}

fn wkb_geometry(o: &WkbOptions, p: &Payload) -> Result<Geometry, String> {
    match p {
        Payload::Bytes(b) => wkb::read_geometry(b).map_err(err),
        Payload::Text(t) => wkb::read_geometry_hex(t).map_err(err),
    }
    .map_err(|e| {
        if o.hex {
            e
        } else {
            format!("{e} (hex: false expects binary data)")
        }
    })
}

/// Read features, converting geometries from `data` to `feature` when the
/// latter is given and different.
pub fn read_features(
    kind: &Kind,
    p: &Payload,
    data: &str,
    feature: Option<&str>,
) -> Result<Vec<ReadFeature>, String> {
    let mut out: Vec<ReadFeature> = match kind {
        Kind::Kml {
            extract_styles,
            show_point_names,
            default_style,
        } => {
            let o = kml::Options {
                extract_styles: *extract_styles,
                show_point_names: *show_point_names,
                default_style: None,
            };
            kml::read_features(&p.text(), &o)
                .map_err(err)?
                .into_iter()
                .map(|k| {
                    let styles = match (&k.styles, k.styled, default_style) {
                        (Some(_), false, Some(d)) => Some(d.clone()),
                        (Some(s), _, _) => Some(s.iter().map(style_from_desc).collect()),
                        (None, ..) => None,
                    };
                    (k.feature, styles)
                })
                .collect()
        }
        Kind::Gpx => plain(gpx::read_features(&p.text()).map_err(err)?),
        Kind::TopoJson(o) => plain(topojson::read_features(&p.text(), o).map_err(err)?),
        Kind::Wkt { split_collection } => {
            let g = wkt::read_geometry(&p.text()).map_err(err)?;
            if *split_collection {
                plain(split(g))
            } else {
                plain(vec![Feature::with_geometry(g)])
            }
        }
        Kind::Polyline { factor, layout } => {
            plain(vec![
                polyline::read_feature(&p.text(), *layout, *factor).map_err(err)?
            ])
        }
        Kind::Wkb(o) => {
            let g = wkb_geometry(o, p)?;
            if o.split_collection {
                plain(split(g))
            } else {
                plain(vec![Feature::with_geometry(g)])
            }
        }
    };
    convert_features(&mut out, data, feature)?;
    Ok(out)
}

/// Read one geometry (not supported by TopoJSON).
pub fn read_geometry(
    kind: &Kind,
    p: &Payload,
    data: &str,
    feature: Option<&str>,
) -> Result<Geometry, String> {
    let g = match kind {
        Kind::Kml { .. } => kml::read_geometry(&p.text())
            .map_err(err)?
            .ok_or("KML: no geometry")?,
        Kind::Gpx => gpx::read_features(&p.text())
            .map_err(err)?
            .into_iter()
            .find_map(|f| f.geometry)
            .ok_or("GPX: no geometry")?,
        Kind::TopoJson(_) => return Err("TopoJSON: readGeometry is not supported".into()),
        Kind::Wkt { .. } => wkt::read_geometry(&p.text()).map_err(err)?,
        Kind::Polyline { factor, layout } => {
            polyline::read_geometry(&p.text(), *layout, *factor).map_err(err)?
        }
        Kind::Wkb(o) => wkb_geometry(o, p)?,
    };
    convert(g, data, feature)
}

fn srid_of(o: &WkbOptions, data: &str) -> Option<u32> {
    match o.srid {
        Srid::Value(v) => Some(v),
        Srid::Omit => None,
        Srid::FromProjection => data.strip_prefix("EPSG:").and_then(|n| n.parse().ok()),
    }
}

fn wkb_out(o: &WkbOptions, g: &Geometry, data: &str) -> Output {
    let wo = wkb::WriteOptions {
        little_endian: o.little_endian,
        ewkb: o.ewkb,
        srid: srid_of(o, data),
    };
    let b = wkb::write_geometry(g, wo);
    if o.hex {
        Output::Text(wkb::encode_hex(&b))
    } else {
        Output::Bytes(b)
    }
}

fn collection(gs: Vec<Geometry>) -> Geometry {
    let layout = gs.first().map_or(Layout::XY, |g| g.layout);
    Geometry::with_layout(
        G::GeometryCollection(ol_geom::geo_types::GeometryCollection(
            gs.into_iter().map(|g| g.geom).collect(),
        )),
        layout,
    )
}

/// Write a geometry converted from `feature` to `data`.
pub fn write_geometry(
    kind: &Kind,
    g: &Geometry,
    feature: Option<&str>,
    data: &str,
) -> Result<Output, String> {
    let g = match feature.filter(|f| *f != data) {
        Some(f) => transform_geometry(g, f, data)?,
        None => g.clone(),
    };
    match kind {
        Kind::Kml { .. } => Ok(Output::Text(kml::write_geometry(&g))),
        Kind::Gpx => Err("GPX: writeGeometry is not supported; use writeFeatures".into()),
        Kind::TopoJson(_) => Err("TopoJSON: writing is not supported".into()),
        Kind::Wkt { .. } => Ok(Output::Text(wkt::write_geometry(&g))),
        Kind::Polyline { factor, .. } => Ok(Output::Text(
            polyline::write_geometry(&g, *factor).map_err(err)?,
        )),
        Kind::Wkb(o) => Ok(wkb_out(o, &g, data)),
    }
}

/// Write features converted from `feature` to `data`: KML and GPX as a
/// document, WKT and WKB as one geometry (a GeometryCollection for more
/// than one feature), Polyline as the first feature's line.
pub fn write_features(
    kind: &Kind,
    fs: &[Feature],
    feature: Option<&str>,
    data: &str,
) -> Result<Output, String> {
    let mut conv = Vec::with_capacity(fs.len());
    for f in fs {
        let mut c = f.clone();
        if let Some(g) = c.geometry.take() {
            c.geometry = Some(convert(g, feature.unwrap_or(data), Some(data))?);
        }
        conv.push(c);
    }
    match kind {
        Kind::Kml { .. } => Ok(Output::Text(kml::write_features(&conv).map_err(err)?)),
        Kind::Gpx => Ok(Output::Text(gpx::write_features(&conv).map_err(err)?)),
        Kind::TopoJson(_) => Err("TopoJSON: writing is not supported".into()),
        Kind::Polyline { factor, .. } => {
            let f = conv.first().ok_or("Polyline: no feature")?;
            Ok(Output::Text(
                polyline::write_feature(f, *factor).map_err(err)?,
            ))
        }
        Kind::Wkt { .. } | Kind::Wkb(_) => {
            let mut gs: Vec<Geometry> = conv.into_iter().filter_map(|f| f.geometry).collect();
            let g = if gs.len() == 1 && matches!(kind, Kind::Wkt { .. }) {
                gs.remove(0)
            } else {
                collection(gs)
            };
            match kind {
                Kind::Wkb(o) => Ok(wkb_out(o, &g, data)),
                _ => Ok(Output::Text(wkt::write_geometry(&g))),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ol_geom::geo_types::Point;

    fn text(o: Output) -> String {
        match o {
            Output::Text(s) => s,
            Output::Bytes(_) => panic!("bytes"),
        }
    }
    fn kml_kind() -> Kind {
        Kind::Kml {
            extract_styles: true,
            show_point_names: true,
            default_style: None,
        }
    }

    #[test]
    fn kml_styles_become_render_styles() {
        let k = r##"<kml><Document><Style id="s"><LineStyle><color>ff0000ff</color><width>3</width></LineStyle>
            <PolyStyle><color>7f00ff00</color></PolyStyle>
            <IconStyle><Icon><href>http://i/p.png</href></Icon><hotSpot x="0.5" y="0" xunits="fraction" yunits="fraction"/></IconStyle></Style>
            <Placemark><styleUrl>#s</styleUrl><Point><coordinates>10,20</coordinates></Point></Placemark>
            <Placemark><Point><coordinates>0,0</coordinates></Point></Placemark></Document></kml>"##;
        let fs = read_features(&kml_kind(), &Payload::Text(k.into()), "EPSG:4326", None).unwrap();
        let st = fs[0].1.as_ref().unwrap();
        assert_eq!(st[0].stroke.as_ref().unwrap().color, [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(st[0].stroke.as_ref().unwrap().width, 3.0);
        assert_eq!(st[0].fill.as_ref().unwrap().color[1], 1.0);
        let Some(ImageStyle::Icon(i)) = &st[0].image else {
            panic!()
        };
        assert_eq!(i.src, "http://i/p.png");
        assert_eq!(i.anchor, [0.5, 0.0]);
        assert_eq!(i.anchor_origin, IconOrigin::BottomLeft);
        // default style for the unstyled placemark: white fill, pushpin
        let d = fs[1].1.as_ref().unwrap();
        assert_eq!(d[0].fill.as_ref().unwrap().color, [1.0; 4]);
        // a user default style replaces it
        let user = vec![FeatureStyle {
            fill: Some(Fill { color: [0.0; 4] }),
            ..Default::default()
        }];
        let kind = Kind::Kml {
            extract_styles: true,
            show_point_names: true,
            default_style: Some(user.clone()),
        };
        let fs = read_features(&kind, &Payload::Text(k.into()), "EPSG:4326", None).unwrap();
        assert_eq!(fs[1].1.as_ref().unwrap(), &user);
        assert_ne!(fs[0].1.as_ref().unwrap(), &user);
    }

    #[test]
    fn projections_are_applied() {
        let k = "<kml><Placemark><Point><coordinates>10,20</coordinates></Point></Placemark></kml>";
        let fs = read_features(
            &kml_kind(),
            &Payload::Text(k.into()),
            "EPSG:4326",
            Some("EPSG:3857"),
        )
        .unwrap();
        let G::Point(p) = &fs[0].0.geometry.as_ref().unwrap().geom else {
            panic!()
        };
        assert!((p.x() - 1113194.9079327357).abs() < 1e-6);
        let back = write_features(
            &Kind::Gpx,
            &[fs[0].0.clone()],
            Some("EPSG:3857"),
            "EPSG:4326",
        )
        .unwrap();
        let again = gpx::read_features(&text(back)).unwrap();
        let G::Point(p) = &again[0].geometry.as_ref().unwrap().geom else {
            panic!()
        };
        assert!((p.x() - 10.0).abs() < 1e-9 && (p.y() - 20.0).abs() < 1e-9);
        assert!(read_features(
            &kml_kind(),
            &Payload::Text(k.into()),
            "EPSG:4326",
            Some("EPSG:nope")
        )
        .is_err());
    }

    #[test]
    fn wkt_features_split_and_write() {
        let k = Kind::Wkt {
            split_collection: true,
        };
        let fs = read_features(
            &k,
            &Payload::Text("GEOMETRYCOLLECTION(POINT(1 2),LINESTRING(0 0,1 1))".into()),
            "EPSG:4326",
            None,
        )
        .unwrap();
        assert_eq!(fs.len(), 2);
        let one = write_features(&k, &[fs[0].0.clone()], None, "EPSG:4326").unwrap();
        assert_eq!(text(one), "POINT(1 2)");
        let both: Vec<_> = fs.into_iter().map(|f| f.0).collect();
        let s = text(write_features(&k, &both, None, "EPSG:4326").unwrap());
        assert_eq!(s, "GEOMETRYCOLLECTION(POINT(1 2),LINESTRING(0 0,1 1))");
        let nosplit = Kind::Wkt {
            split_collection: false,
        };
        let fs = read_features(&nosplit, &Payload::Text(s), "EPSG:4326", None).unwrap();
        assert_eq!(fs.len(), 1);
    }

    #[test]
    fn wkb_hex_and_bytes_with_srid() {
        let g = Geometry::new(G::Point(Point::new(1.0, 2.0)));
        let hexk = Kind::Wkb(WkbOptions::default());
        let h = text(write_geometry(&hexk, &g, None, "EPSG:4326").unwrap());
        assert_eq!(h, "0101000020E6100000000000000000F03F0000000000000040");
        let back = read_geometry(&hexk, &Payload::Text(h), "EPSG:4326", None).unwrap();
        assert_eq!(back, g);
        let bink = Kind::Wkb(WkbOptions {
            hex: false,
            little_endian: false,
            ewkb: false,
            ..Default::default()
        });
        assert!(bink.is_binary());
        let Output::Bytes(b) = write_geometry(&bink, &g, None, "EPSG:4326").unwrap() else {
            panic!()
        };
        assert_eq!(b[0], 0);
        assert_eq!(
            read_geometry(&bink, &Payload::Bytes(b), "EPSG:4326", None).unwrap(),
            g
        );
        let o = Kind::Wkb(WkbOptions {
            srid: Srid::Value(3857),
            ..Default::default()
        });
        assert!(text(write_geometry(&o, &g, None, "EPSG:4326").unwrap())
            .starts_with("0101000020110F0000"));
    }

    #[test]
    fn polyline_and_topojson_and_gpx() {
        let p = Kind::Polyline {
            factor: 1e5,
            layout: Layout::XY,
        };
        let fs = read_features(
            &p,
            &Payload::Text("_p~iF~ps|U_ulLnnqC_mqNvxq`@".into()),
            "EPSG:4326",
            None,
        )
        .unwrap();
        assert_eq!(fs.len(), 1);
        let s = text(write_features(&p, &[fs[0].0.clone()], None, "EPSG:4326").unwrap());
        assert_eq!(s, "_p~iF~ps|U_ulLnnqC_mqNvxq`@");
        let t = Kind::TopoJson(topojson::Options::default());
        assert!(read_geometry(&t, &Payload::Text("{}".into()), "EPSG:4326", None).is_err());
        assert!(write_features(&t, &[], None, "EPSG:4326").is_err());
        let gpx = "<gpx><wpt lat=\"1\" lon=\"2\"/></gpx>";
        let fs = read_features(&Kind::Gpx, &Payload::Text(gpx.into()), "EPSG:4326", None).unwrap();
        let w = text(write_features(&Kind::Gpx, &[fs[0].0.clone()], None, "EPSG:4326").unwrap());
        assert!(w.contains("<wpt lat=\"1\" lon=\"2\">"));
    }
}
