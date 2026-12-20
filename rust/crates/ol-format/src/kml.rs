//! KML read and write (`ol/format/KML`), without a DOM and without
//! style objects: styles are returned as plain descriptors ([`StyleDesc`])
//! that the facade turns into `Style` objects.
//!
//! Read: Placemark (Point, LineString, LinearRing, Polygon, MultiGeometry),
//! `name`, `description`, `address`, `phoneNumber`, `visibility`, `open`,
//! `styleUrl`, ExtendedData (`Data`, `SchemaData/SimpleData`), nested
//! Document / Folder, shared Style / StyleMap with `#id` references, and
//! the Document `name` ([`read_name`]). Geometries get the `XYZ` layout like
//! OpenLayers; altitudes are not stored (geo-types is XY).
//!
//! Not supported: `gx:Track` / `gx:MultiTrack` (the placemark gets no
//! geometry), NetworkLink and `readNetworkLinks`, Region, GroundOverlay,
//! ScreenOverlay, KMZ, external style files, ExtendedData `displayName`
//! objects (the value string is stored), `iconUrlFunction`, `crossOrigin`.
//!
//! Style differences from OpenLayers: the Icon scale is multiplied by
//! `32 / min(w, h)` only when the icon declares `gx:w` / `gx:h` (or is the
//! default pushpin); OpenLayers also does this once an undeclared size is
//! known after loading the image. A name label is added only for Point and
//! MultiPoint geometries (not for points inside a GeometryCollection). A
//! PolyStyle with `outline` 0 drops the stroke for polygons only. Written
//! KML has no styles.
use crate::xml::{self, escape, Element};
use crate::{Error, Result};
use ol_geom::feature::Id;
use ol_geom::geo_types::{
    Coord, Geometry as G, GeometryCollection, LineString, MultiLineString, MultiPoint,
    MultiPolygon, Point, Polygon,
};
use ol_geom::{Feature, Geometry, Layout};
use serde_json::Value;
use std::collections::HashMap;

/// `[r, g, b, a]` with r, g, b in 0..=255 and a in 0..=1.
pub type Color = [f64; 4];

const WHITE: Color = [255.0, 255.0, 255.0, 1.0];
const DEFAULT_ICON_SRC: &str = "https://maps.google.com/mapfiles/kml/pushpin/ylw-pushpin.png";
const DEFAULT_ICON_SIZE: [f64; 2] = [64.0, 64.0];
const DEFAULT_ICON_ANCHOR: [f64; 2] = [20.0, 2.0];
const NAME_FONT: &str = "bold 16px Helvetica";
const NAME_SCALE: f64 = 0.8;
const NAME_STROKE: (Color, f64) = ([51.0, 51.0, 51.0, 1.0], 2.0);

#[derive(Clone, Debug, PartialEq)]
pub struct IconDesc {
    pub src: String,
    /// Anchor in the given units; `None` = centered.
    pub anchor: Option<[f64; 2]>,
    /// `"fraction"` or `"pixels"`.
    pub anchor_x_units: &'static str,
    pub anchor_y_units: &'static str,
    /// `"bottom-left"`, `"top-left"`, `"bottom-right"` or `"top-right"`.
    pub anchor_origin: &'static str,
    /// Final scale (size normalization applied when the size is known).
    pub scale: Option<f64>,
    pub size: Option<[f64; 2]>,
    pub offset: Option<[f64; 2]>,
    /// Radians, clockwise.
    pub rotation: Option<f64>,
    pub color: Option<Color>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextDesc {
    pub text: String,
    pub font: &'static str,
    pub scale: f64,
    pub fill: Color,
    pub stroke: Option<(Color, f64)>,
    pub offset_x: f64,
    pub offset_y: f64,
    /// `"left"` next to an icon, else `"start"`.
    pub align: &'static str,
}

/// One OpenLayers `Style` as data.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StyleDesc {
    pub fill: Option<Color>,
    /// Color and width.
    pub stroke: Option<(Color, f64)>,
    pub image: Option<IconDesc>,
    pub text: Option<TextDesc>,
}

#[derive(Clone, Debug)]
pub struct Options {
    pub extract_styles: bool,
    pub show_point_names: bool,
    /// Used for placemarks without (resolvable) style; defaults to the
    /// Google Earth look: white fill and 1 px white stroke, pushpin icon.
    pub default_style: Option<Vec<StyleDesc>>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            extract_styles: true,
            show_point_names: true,
            default_style: None,
        }
    }
}

/// A feature plus its resolved styles (`None` when `extract_styles` is off).
#[derive(Clone, Debug)]
pub struct KmlFeature {
    pub feature: Feature,
    pub styles: Option<Vec<StyleDesc>>,
    /// The placemark had its own style or a `styleUrl` that resolved;
    /// otherwise `styles` is the default style.
    pub styled: bool,
}

// ---- style parsing ----

#[derive(Clone, Debug, Default)]
struct ParsedStyle {
    fill_color: Option<Color>,
    fill: Option<bool>,
    outline: Option<bool>,
    stroke: Option<(Color, f64)>,
    /// `Some(None)`: IconStyle with an empty Icon (draw no icon).
    icon: Option<Option<IconDesc>>,
    label: Option<(Color, Option<f64>)>,
}

#[derive(Clone, Debug)]
enum StyleRef {
    Style(Box<ParsedStyle>),
    Url(String),
}

fn read_color(s: &str) -> Option<Color> {
    let t = s.trim().trim_start_matches('#').trim();
    if t.len() != 8 || !t.is_ascii() {
        return None;
    }
    let b = |i: usize| u8::from_str_radix(&t[i..i + 2], 16).ok().map(f64::from);
    Some([b(6)?, b(4)?, b(2)?, b(0)? / 255.0])
}

fn num(e: &Element, name: &str) -> Option<f64> {
    e.child(name)?.text().trim().parse().ok()
}

fn flag(s: &str) -> bool {
    let s = s.trim();
    s == "1" || s.eq_ignore_ascii_case("true")
}

fn color_of(e: &Element) -> Option<Color> {
    e.child("color").and_then(|c| read_color(&c.text()))
}

fn units(s: Option<&str>) -> (&'static str, bool) {
    match s.unwrap_or("pixels") {
        "fraction" => ("fraction", false),
        "insetPixels" => ("pixels", true),
        _ => ("pixels", false),
    }
}

fn parse_icon_style(e: &Element) -> Option<IconDesc> {
    let icon = e.child("Icon");
    let keys = |i: &Element| {
        ["href", "x", "y", "w", "h"]
            .iter()
            .any(|k| i.child(k).is_some())
    };
    if icon.is_some_and(|i| !keys(i)) {
        return None;
    }
    let href = icon
        .and_then(|i| i.child_text("href"))
        .filter(|h| !h.is_empty());
    let src = href.unwrap_or_else(|| DEFAULT_ICON_SRC.to_string());
    let mut anchor = None;
    let (mut xu, mut yu, mut origin) = ("pixels", "pixels", "bottom-left");
    if let Some(h) = e.child("hotSpot") {
        let f = |k: &str| h.attr(k).and_then(|v| v.trim().parse().ok()).unwrap_or(0.0);
        anchor = Some([f("x"), f("y")]);
        let (ux, ix) = units(h.attr("xunits"));
        let (uy, iy) = units(h.attr("yunits"));
        (xu, yu) = (ux, uy);
        origin = match (ix, iy) {
            (false, false) => "bottom-left",
            (false, true) => "top-left",
            (true, false) => "bottom-right",
            (true, true) => "top-right",
        };
    } else if is_google_icon(&src) {
        if src.contains("pushpin") {
            anchor = Some(DEFAULT_ICON_ANCHOR);
        } else if src.contains("arrow-reverse") {
            anchor = Some([54.0, 42.0]);
        } else if src.contains("paddle") {
            anchor = Some([32.0, 1.0]);
        }
    }
    let pair = |a: &str, b: &str| {
        let i = icon?;
        Some([num(i, a)?, num(i, b)?])
    };
    let offset = pair("x", "y");
    let mut size = pair("w", "h");
    if src == DEFAULT_ICON_SRC {
        size = Some(DEFAULT_ICON_SIZE);
    }
    let mut scale = num(e, "scale");
    if let Some(s) = size {
        scale = Some(scale.unwrap_or(1.0) * 32.0 / s[0].min(s[1]));
    }
    Some(IconDesc {
        src,
        anchor,
        anchor_x_units: xu,
        anchor_y_units: yu,
        anchor_origin: origin,
        scale,
        size,
        offset,
        rotation: num(e, "heading").map(f64::to_radians),
        color: color_of(e),
    })
}

fn is_google_icon(src: &str) -> bool {
    let rest = src
        .strip_prefix("https://")
        .or_else(|| src.strip_prefix("http://"));
    rest.is_some_and(|r| {
        ["maps.google.com/", "maps.gstatic.com/"]
            .iter()
            .any(|h| r.starts_with(h))
    })
}

fn parse_style(e: &Element) -> ParsedStyle {
    let mut s = ParsedStyle::default();
    for c in e.elements() {
        match c.name.as_str() {
            "IconStyle" => s.icon = Some(parse_icon_style(c)),
            "LabelStyle" => s.label = Some((color_of(c).unwrap_or(WHITE), num(c, "scale"))),
            "LineStyle" => {
                s.stroke = Some((color_of(c).unwrap_or(WHITE), num(c, "width").unwrap_or(1.0)))
            }
            "PolyStyle" => {
                s.fill_color = Some(color_of(c).unwrap_or(WHITE));
                s.fill = c.child("fill").map(|f| flag(&f.text()));
                s.outline = c.child("outline").map(|f| flag(&f.text()));
            }
            _ => {}
        }
    }
    s
}

fn style_url(e: &Element) -> Option<String> {
    let t = e.text().trim().to_string();
    if t.is_empty() {
        return None;
    }
    // Files in the wild forget the `#` of in-document references.
    Some(if t.contains('#') { t } else { format!("#{t}") })
}

/// The `normal` pair of a StyleMap.
fn parse_style_map(e: &Element) -> Option<StyleRef> {
    let mut out = None;
    for p in e.children_named("Pair") {
        if p.child_text("key").as_deref() != Some("normal") {
            continue;
        }
        if let Some(u) = p.child("styleUrl").and_then(style_url) {
            out = Some(StyleRef::Url(u));
        }
        if let Some(st) = p.child("Style") {
            out = Some(StyleRef::Style(Box::new(parse_style(st))));
        }
    }
    out
}

fn default_styles() -> Vec<StyleDesc> {
    vec![StyleDesc {
        fill: Some(WHITE),
        stroke: Some((WHITE, 1.0)),
        image: parse_icon_style(&Element::default()),
        text: None,
    }]
}

/// A parsed style with the OpenLayers defaults filled in.
fn complete(p: &ParsedStyle, polygon: bool) -> (StyleDesc, Option<(Color, f64)>) {
    let mut fill = Some(p.fill_color.unwrap_or(WHITE));
    if p.fill == Some(false) {
        fill = None;
    }
    let image = match &p.icon {
        Some(i) => i.clone(),
        None => parse_icon_style(&Element::default()),
    };
    let mut stroke = Some(p.stroke.unwrap_or((WHITE, 1.0)));
    if polygon && p.outline == Some(false) {
        stroke = None;
    }
    let label = p.label.map(|(c, s)| (c, s.unwrap_or(NAME_SCALE)));
    (
        StyleDesc {
            fill,
            stroke,
            image,
            text: None,
        },
        label,
    )
}

/// The label style for a point placemark (as `createNameStyleFunction`).
fn name_style(base: &StyleDesc, label: Option<(Color, f64)>, name: &str) -> StyleDesc {
    let (mut ox, mut oy, mut align) = (0.0, 0.0, "start");
    if let Some(i) = &base.image {
        if let (Some(size), Some(anchor)) = (i.size, anchor_px(i)) {
            let s = i.scale.unwrap_or(1.0);
            ox = s * (size[0] - anchor[0]);
            oy = s * (size[1] / 2.0 - anchor[1]);
            align = "left";
        }
    }
    let (fill, scale) = label.unwrap_or((WHITE, NAME_SCALE));
    StyleDesc {
        image: base.image.clone(),
        text: Some(TextDesc {
            text: name.to_string(),
            font: NAME_FONT,
            scale,
            fill,
            stroke: Some(NAME_STROKE),
            offset_x: ox,
            offset_y: oy,
            align,
        }),
        ..Default::default()
    }
}

/// Anchor in pixels from the top-left of the icon (`Icon#getAnchor`).
fn anchor_px(i: &IconDesc) -> Option<[f64; 2]> {
    let size = i.size?;
    let a = i.anchor?;
    let mut x = if i.anchor_x_units == "fraction" {
        a[0] * size[0]
    } else {
        a[0]
    };
    let mut y = if i.anchor_y_units == "fraction" {
        a[1] * size[1]
    } else {
        a[1]
    };
    if i.anchor_origin.ends_with("right") {
        x = size[0] - x;
    }
    if i.anchor_origin.starts_with("bottom") {
        y = size[1] - y;
    }
    Some([x, y])
}

// ---- geometry ----

fn read_coords(e: &Element) -> Vec<Coord<f64>> {
    let text = e.text();
    let mut out = Vec::new();
    // Tolerate spaces around the commas of a tuple.
    let mut norm = String::with_capacity(text.len());
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        if c == ',' {
            while norm.ends_with(char::is_whitespace) {
                norm.pop();
            }
            norm.push(',');
            while it.peek().is_some_and(|n| n.is_whitespace()) {
                it.next();
            }
        } else {
            norm.push(c);
        }
    }
    for tok in norm.split_whitespace() {
        let mut p = tok.split(',').filter(|s| !s.is_empty());
        let (Some(x), Some(y)) = (p.next(), p.next()) else {
            continue;
        };
        if let (Ok(x), Ok(y)) = (x.parse(), y.parse()) {
            out.push(Coord { x, y });
        }
    }
    out
}

fn coordinates_of(e: &Element) -> Option<Vec<Coord<f64>>> {
    e.child("coordinates").map(read_coords)
}

fn read_polygon(e: &Element) -> Option<Polygon<f64>> {
    let ring = |b: &Element| {
        b.child("LinearRing")
            .and_then(coordinates_of)
            .map(LineString::new)
    };
    let ext = ring(e.child("outerBoundaryIs")?)?;
    let holes = e
        .children_named("innerBoundaryIs")
        .filter_map(ring)
        .collect();
    Some(Polygon::new(ext, holes))
}

fn read_geometry_el(e: &Element) -> Option<G<f64>> {
    match e.name.as_str() {
        "Point" => coordinates_of(e)?.first().map(|c| G::Point(Point(*c))),
        "LineString" => Some(G::LineString(LineString::new(coordinates_of(e)?))),
        "LinearRing" => Some(G::Polygon(Polygon::new(
            LineString::new(coordinates_of(e)?),
            vec![],
        ))),
        "Polygon" => read_polygon(e).map(G::Polygon),
        "MultiGeometry" => Some(read_multi(e)),
        _ => None,
    }
}

fn type_of(g: &G<f64>) -> u8 {
    match g {
        G::Point(_) => 0,
        G::LineString(_) => 1,
        G::Polygon(_) => 2,
        _ => 3,
    }
}

/// Same-type members merge into a Multi geometry, mixed ones become a
/// GeometryCollection.
fn read_multi(e: &Element) -> G<f64> {
    let gs: Vec<G<f64>> = e.elements().filter_map(read_geometry_el).collect();
    let Some(first) = gs.first() else {
        return G::GeometryCollection(GeometryCollection(gs));
    };
    let t = type_of(first);
    if t == 3 || gs.iter().any(|g| type_of(g) != t) {
        return G::GeometryCollection(GeometryCollection(gs));
    }
    match t {
        0 => G::MultiPoint(MultiPoint(
            gs.into_iter()
                .filter_map(|g| if let G::Point(p) = g { Some(p) } else { None })
                .collect(),
        )),
        1 => G::MultiLineString(MultiLineString(
            gs.into_iter()
                .filter_map(|g| {
                    if let G::LineString(l) = g {
                        Some(l)
                    } else {
                        None
                    }
                })
                .collect(),
        )),
        _ => G::MultiPolygon(MultiPolygon(
            gs.into_iter()
                .filter_map(|g| if let G::Polygon(p) = g { Some(p) } else { None })
                .collect(),
        )),
    }
}

// ---- document ----

struct Pending {
    feature: Feature,
    inline: Option<StyleRef>,
    url: Option<String>,
}

struct Walk {
    shared: HashMap<String, StyleRef>,
    placemarks: Vec<Pending>,
}

fn insert_props(f: &mut Feature, e: &Element) {
    let mut put = |k: &str, v: Value| {
        f.properties.insert(k.to_string(), v);
    };
    for c in e.elements() {
        match c.name.as_str() {
            "address" | "description" | "name" | "phoneNumber" => {
                put(&c.name, Value::String(c.text()))
            }
            "open" | "visibility" => put(&c.name, Value::Bool(flag(&c.text()))),
            "ExtendedData" => {
                for d in c.elements() {
                    match d.name.as_str() {
                        "Data" => {
                            let value = d.child("value").map(|v| v.text()).unwrap_or_default();
                            let key = d
                                .attr("name")
                                .map(str::to_string)
                                .or_else(|| d.child_text("displayName"));
                            if let Some(k) = key {
                                put(&k, Value::String(value));
                            }
                        }
                        "SchemaData" => {
                            for s in d.children_named("SimpleData") {
                                if let Some(k) = s.attr("name") {
                                    put(k, Value::String(s.text()));
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
}

impl Walk {
    fn placemark(&mut self, e: &Element) {
        let mut f = Feature::new();
        if let Some(id) = e.attr("id") {
            f.id = Some(Id::String(id.to_string()));
        }
        let mut geometry = None;
        let (mut inline, mut url) = (None, None);
        for c in e.elements() {
            match c.name.as_str() {
                "Style" => inline = Some(StyleRef::Style(Box::new(parse_style(c)))),
                "StyleMap" => match parse_style_map(c) {
                    Some(StyleRef::Url(u)) => url = Some(u),
                    Some(s) => inline = Some(s),
                    None => {}
                },
                "styleUrl" => url = style_url(c).or(url),
                "Point" | "LineString" | "LinearRing" | "Polygon" | "MultiGeometry" => {
                    if let Some(g) = read_geometry_el(c) {
                        geometry = Some(g);
                    }
                }
                _ => {}
            }
        }
        insert_props(&mut f, e);
        if let Some(u) = &url {
            f.set("styleUrl", Value::String(u.clone()));
        }
        f.geometry = geometry.map(|g| Geometry::with_layout(g, Layout::XYZ));
        self.placemarks.push(Pending {
            feature: f,
            inline,
            url,
        });
    }

    fn container(&mut self, e: &Element) {
        for c in e.elements() {
            match c.name.as_str() {
                "Document" | "Folder" => self.container(c),
                "Placemark" => self.placemark(c),
                "Style" => {
                    if let Some(id) = c.attr("id") {
                        self.shared
                            .insert(format!("#{id}"), StyleRef::Style(Box::new(parse_style(c))));
                    }
                }
                "StyleMap" => {
                    if let (Some(id), Some(s)) = (c.attr("id"), parse_style_map(c)) {
                        self.shared.insert(format!("#{id}"), s);
                    }
                }
                _ => {}
            }
        }
    }

    /// Follow `#id` references (a bounded number of hops) to a style.
    fn find<'a>(&'a self, r: &'a StyleRef) -> Option<&'a ParsedStyle> {
        let mut cur = r;
        for _ in 0..16 {
            match cur {
                StyleRef::Style(s) => return Some(s),
                StyleRef::Url(u) => {
                    let id = u.rsplit_once('#').map_or(u.as_str(), |x| x.1);
                    cur = self.shared.get(&format!("#{id}"))?;
                }
            }
        }
        None
    }
}

fn is_polygon(g: &Option<Geometry>) -> bool {
    matches!(
        g.as_ref().map(|g| &g.geom),
        Some(G::Polygon(_) | G::MultiPolygon(_))
    )
}

fn is_point(g: &Option<Geometry>) -> bool {
    matches!(
        g.as_ref().map(|g| &g.geom),
        Some(G::Point(_) | G::MultiPoint(_))
    )
}

fn resolve(w: &Walk, p: &Pending, o: &Options, default: &[StyleDesc]) -> (Vec<StyleDesc>, bool) {
    let url = p.url.clone().map(StyleRef::Url);
    let parsed = match (&p.inline, &url) {
        (Some(r), _) | (None, Some(r)) => w.find(r),
        _ => None,
    };
    let g = &p.feature.geometry;
    let (styles, label) = match parsed {
        Some(ps) => {
            let (s, l) = complete(ps, is_polygon(g));
            (vec![s], l)
        }
        None => (default.to_vec(), None),
    };
    if o.show_point_names && is_point(g) {
        let name = p.feature.get("name").and_then(Value::as_str).unwrap_or("");
        if !name.is_empty() {
            let ns = name_style(&styles[0], label, name);
            return (vec![ns], parsed.is_some());
        }
    }
    (styles, parsed.is_some())
}

/// Read the placemarks of a `kml`, `Document`, `Folder` or `Placemark`
/// root, in document order.
pub fn read_features(text: &str, opts: &Options) -> Result<Vec<KmlFeature>> {
    let root = xml::parse(text)?;
    let mut w = Walk {
        shared: HashMap::new(),
        placemarks: Vec::new(),
    };
    match root.name.as_str() {
        "kml" | "Document" | "Folder" => w.container(&root),
        "Placemark" => w.placemark(&root),
        _ => {}
    }
    let default = opts.default_style.clone().unwrap_or_else(default_styles);
    let pend = std::mem::take(&mut w.placemarks);
    Ok(pend
        .into_iter()
        .map(|p| {
            let r = opts.extract_styles.then(|| resolve(&w, &p, opts, &default));
            KmlFeature {
                feature: p.feature,
                styled: r.as_ref().is_some_and(|r| r.1),
                styles: r.map(|r| r.0),
            }
        })
        .collect())
}

/// Plain features without styles (for callers that do not need them).
pub fn read_features_plain(text: &str) -> Result<Vec<Feature>> {
    let o = Options {
        extract_styles: false,
        ..Default::default()
    };
    Ok(read_features(text, &o)?
        .into_iter()
        .map(|k| k.feature)
        .collect())
}

/// First geometry of the document as a standalone geometry.
pub fn read_geometry(text: &str) -> Result<Option<Geometry>> {
    Ok(read_features_plain(text)?
        .into_iter()
        .find_map(|f| f.geometry))
}

fn name_of(e: &Element) -> Option<String> {
    if let Some(n) = e.child("name") {
        return Some(n.text());
    }
    e.elements()
        .filter(|c| matches!(c.name.as_str(), "Document" | "Folder" | "Placemark" | "kml"))
        .find_map(name_of)
}

/// The name of the KML (first `name` of the root, else of the first
/// nested container that has one).
pub fn read_name(text: &str) -> Result<Option<String>> {
    Ok(name_of(&xml::parse(text)?))
}

// ---- write ----

fn coords_text(cs: &[Coord<f64>]) -> String {
    cs.iter()
        .map(|c| format!("{},{}", c.x, c.y))
        .collect::<Vec<_>>()
        .join(" ")
}

fn write_ring(out: &mut String, tag: &str, r: &LineString<f64>) {
    out.push_str(&format!(
        "<{tag}><LinearRing><coordinates>{}</coordinates></LinearRing></{tag}>",
        coords_text(&r.0)
    ));
}

fn write_polygon(out: &mut String, p: &Polygon<f64>) {
    out.push_str("<Polygon>");
    write_ring(out, "outerBoundaryIs", p.exterior());
    for i in p.interiors() {
        write_ring(out, "innerBoundaryIs", i);
    }
    out.push_str("</Polygon>");
}

fn write_geometry_into(out: &mut String, g: &G<f64>) {
    match g {
        G::Point(p) => out.push_str(&format!(
            "<Point><coordinates>{},{}</coordinates></Point>",
            p.x(),
            p.y()
        )),
        G::LineString(l) => out.push_str(&format!(
            "<LineString><coordinates>{}</coordinates></LineString>",
            coords_text(&l.0)
        )),
        G::Line(l) => {
            write_geometry_into(out, &G::LineString(LineString::new(vec![l.start, l.end])))
        }
        G::Polygon(p) => write_polygon(out, p),
        G::Rect(r) => write_polygon(out, &r.to_polygon()),
        G::Triangle(t) => write_polygon(out, &t.to_polygon()),
        G::MultiPoint(m) => {
            out.push_str("<MultiGeometry>");
            for p in &m.0 {
                write_geometry_into(out, &G::Point(*p));
            }
            out.push_str("</MultiGeometry>");
        }
        G::MultiLineString(m) => {
            out.push_str("<MultiGeometry>");
            for l in &m.0 {
                write_geometry_into(out, &G::LineString(l.clone()));
            }
            out.push_str("</MultiGeometry>");
        }
        G::MultiPolygon(m) => {
            out.push_str("<MultiGeometry>");
            for p in &m.0 {
                write_polygon(out, p);
            }
            out.push_str("</MultiGeometry>");
        }
        G::GeometryCollection(c) => {
            out.push_str("<MultiGeometry>");
            for g in &c.0 {
                write_geometry_into(out, g);
            }
            out.push_str("</MultiGeometry>");
        }
    }
}

pub fn write_geometry(g: &Geometry) -> String {
    let mut s = String::new();
    write_geometry_into(&mut s, &g.geom);
    s
}

fn prop_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        o => o.to_string(),
    }
}

fn write_placemark(out: &mut String, f: &Feature) {
    out.push_str("<Placemark");
    match &f.id {
        Some(Id::String(s)) => out.push_str(&format!(" id=\"{}\"", escape(s))),
        Some(Id::Number(n)) => out.push_str(&format!(" id=\"{n}\"")),
        None => {}
    }
    out.push('>');
    const KNOWN: [&str; 7] = [
        "name",
        "description",
        "address",
        "phoneNumber",
        "open",
        "visibility",
        "styleUrl",
    ];
    for k in KNOWN {
        if let Some(v) = f.get(k) {
            let t = match v {
                Value::Bool(b) => u8::from(*b).to_string(),
                o => prop_text(o),
            };
            out.push_str(&format!("<{k}>{}</{k}>", escape(&t)));
        }
    }
    let mut keys: Vec<&String> = f
        .properties
        .keys()
        .filter(|k| !KNOWN.contains(&k.as_str()))
        .collect();
    keys.sort();
    if !keys.is_empty() {
        out.push_str("<ExtendedData>");
        for k in keys {
            out.push_str(&format!(
                "<Data name=\"{}\"><value>{}</value></Data>",
                escape(k),
                escape(&prop_text(&f.properties[k]))
            ));
        }
        out.push_str("</ExtendedData>");
    }
    if let Some(g) = &f.geometry {
        write_geometry_into(out, &g.geom);
    }
    out.push_str("</Placemark>");
}

/// A KML 2.2 document with one Placemark per feature. Properties known to
/// KML become elements, the others ExtendedData (keys sorted). Altitudes
/// are not written and there are no styles.
pub fn write_features(features: &[Feature]) -> Result<String> {
    let mut out = String::from(
        "<kml xmlns=\"http://www.opengis.net/kml/2.2\" \
         xmlns:gx=\"http://www.google.com/kml/ext/2.2\" \
         xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" \
         xsi:schemaLocation=\"http://www.opengis.net/kml/2.2 \
         https://developers.google.com/kml/schema/kml22gx.xsd\"><Document>",
    );
    for f in features {
        write_placemark(&mut out, f);
    }
    out.push_str("</Document></kml>");
    xml::parse(&out).map_err(|e| Error(format!("KML write: {e}")))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(s: &str) -> Vec<KmlFeature> {
        read_features(s, &Options::default()).unwrap()
    }
    fn wrap(body: &str) -> String {
        format!(r#"<kml xmlns="http://www.opengis.net/kml/2.2">{body}</kml>"#)
    }

    #[test]
    fn color_conversion() {
        assert_eq!(read_color("ff0080ff"), Some([255.0, 128.0, 0.0, 1.0]));
        assert_eq!(read_color("#80ff0000").unwrap()[2], 255.0);
        assert!((read_color("80ff0000").unwrap()[3] - 128.0 / 255.0).abs() < 1e-9);
        assert_eq!(read_color("fff"), None);
    }

    #[test]
    fn point_line_polygon_ring() {
        let fs = read(&wrap(
            r#"<Document><name>Doc</name>
            <Placemark id="a"><name>P</name><description>d</description><Point><coordinates>1,2,3</coordinates></Point></Placemark>
            <Folder><Placemark><LineString><coordinates> 1,2 3 , 4  5,6,7 </coordinates></LineString></Placemark>
              <Placemark><Polygon><outerBoundaryIs><LinearRing><coordinates>0,0 4,0 4,4 0,0</coordinates></LinearRing></outerBoundaryIs>
              <innerBoundaryIs><LinearRing><coordinates>1,1 2,1 2,2 1,1</coordinates></LinearRing></innerBoundaryIs></Polygon></Placemark>
              <Placemark><LinearRing><coordinates>0,0 1,0 1,1 0,0</coordinates></LinearRing></Placemark></Folder></Document>"#,
        ));
        assert_eq!(fs.len(), 4);
        let p = &fs[0].feature;
        assert_eq!(p.id, Some(Id::String("a".into())));
        assert_eq!(p.get("name"), Some(&serde_json::json!("P")));
        assert_eq!(p.get("description"), Some(&serde_json::json!("d")));
        let g = p.geometry.as_ref().unwrap();
        assert_eq!(g.layout, Layout::XYZ);
        assert_eq!(g.geom, G::Point(Point::new(1.0, 2.0)));
        let G::LineString(l) = &fs[1].feature.geometry.as_ref().unwrap().geom else {
            panic!()
        };
        assert_eq!(
            l.0,
            vec![
                Coord { x: 1.0, y: 2.0 },
                Coord { x: 3.0, y: 4.0 },
                Coord { x: 5.0, y: 6.0 }
            ]
        );
        let G::Polygon(pg) = &fs[2].feature.geometry.as_ref().unwrap().geom else {
            panic!()
        };
        assert_eq!(pg.interiors().len(), 1);
        assert!(
            matches!(&fs[3].feature.geometry.as_ref().unwrap().geom, G::Polygon(p) if p.interiors().is_empty())
        );
    }

    #[test]
    fn multigeometry_merging() {
        let fs = read(&wrap(
            r#"<Placemark><MultiGeometry><Point><coordinates>1,2</coordinates></Point><Point><coordinates>3,4</coordinates></Point></MultiGeometry></Placemark>
            <Placemark><MultiGeometry><LineString><coordinates>0,0 1,1</coordinates></LineString><LineString><coordinates>2,2 3,3</coordinates></LineString></MultiGeometry></Placemark>
            <Placemark><MultiGeometry><Polygon><outerBoundaryIs><LinearRing><coordinates>0,0 1,0 1,1 0,0</coordinates></LinearRing></outerBoundaryIs></Polygon></MultiGeometry></Placemark>
            <Placemark><MultiGeometry><Point><coordinates>1,2</coordinates></Point><LineString><coordinates>0,0 1,1</coordinates></LineString></MultiGeometry></Placemark>
            <Placemark><MultiGeometry/></Placemark>"#,
        ));
        let kinds: Vec<_> = fs
            .iter()
            .map(|f| match &f.feature.geometry.as_ref().unwrap().geom {
                G::MultiPoint(m) => format!("mp{}", m.0.len()),
                G::MultiLineString(m) => format!("ml{}", m.0.len()),
                G::MultiPolygon(m) => format!("mpg{}", m.0.len()),
                G::GeometryCollection(c) => format!("gc{}", c.0.len()),
                _ => "?".into(),
            })
            .collect();
        assert_eq!(kinds, ["mp2", "ml2", "mpg1", "gc2", "gc0"]);
    }

    #[test]
    fn extended_data_and_flags() {
        let fs = read(&wrap(
            r#"<Placemark><visibility>0</visibility><open>1</open><phoneNumber>1</phoneNumber>
            <ExtendedData><Data name="a"><value>1</value></Data><Data name="b"><displayName>B</displayName><value>2</value></Data>
            <SchemaData schemaUrl="s"><SimpleData name="c">3</SimpleData></SchemaData></ExtendedData></Placemark>"#,
        ));
        let f = &fs[0].feature;
        assert_eq!(f.get("visibility"), Some(&serde_json::json!(false)));
        assert_eq!(f.get("open"), Some(&serde_json::json!(true)));
        assert_eq!(f.get("a"), Some(&serde_json::json!("1")));
        assert_eq!(f.get("b"), Some(&serde_json::json!("2")));
        assert_eq!(f.get("c"), Some(&serde_json::json!("3")));
        assert!(f.geometry.is_none());
    }

    const STYLED: &str = r##"<kml><Document>
      <Style id="s1"><LineStyle><color>ff0000ff</color><width>3</width></LineStyle>
        <PolyStyle><color>7f00ff00</color></PolyStyle></Style>
      <Style id="nooutline"><PolyStyle><outline>0</outline></PolyStyle></Style>
      <Style id="nofill"><PolyStyle><fill>0</fill></PolyStyle></Style>
      <Style id="icon"><IconStyle><scale>2</scale><heading>90</heading>
        <Icon><href>http://x/i.png</href><gx:w>16</gx:w><gx:h>32</gx:h></Icon>
        <hotSpot x="0.5" y="1" xunits="fraction" yunits="fraction"/></IconStyle>
        <LabelStyle><color>ff00ffff</color><scale>1.5</scale></LabelStyle></Style>
      <Style id="noicon"><IconStyle><Icon/></IconStyle></Style>
      <StyleMap id="m"><Pair><key>highlight</key><styleUrl>#s1</styleUrl></Pair><Pair><key>normal</key><styleUrl>#icon</styleUrl></Pair></StyleMap>
      <Placemark><styleUrl>#s1</styleUrl><LineString><coordinates>0,0 1,1</coordinates></LineString></Placemark>
      <Placemark><name>N</name><styleUrl>#m</styleUrl><Point><coordinates>1,1</coordinates></Point></Placemark>
      <Placemark><styleUrl>#nooutline</styleUrl><Polygon><outerBoundaryIs><LinearRing><coordinates>0,0 1,0 1,1 0,0</coordinates></LinearRing></outerBoundaryIs></Polygon></Placemark>
      <Placemark><styleUrl>nofill</styleUrl><Polygon><outerBoundaryIs><LinearRing><coordinates>0,0 1,0 1,1 0,0</coordinates></LinearRing></outerBoundaryIs></Polygon></Placemark>
      <Placemark><Style><LineStyle><color>ffff0000</color></LineStyle></Style><styleUrl>#s1</styleUrl><LineString><coordinates>0,0 1,1</coordinates></LineString></Placemark>
      <Placemark><name>none</name><styleUrl>#noicon</styleUrl><Point><coordinates>1,1</coordinates></Point></Placemark>
      <Placemark><name>Def</name><Point><coordinates>1,1</coordinates></Point></Placemark>
      <Placemark><styleUrl>#missing</styleUrl><LineString><coordinates>0,0 1,1</coordinates></LineString></Placemark>
      </Document></kml>"##;

    #[test]
    fn styles_resolution() {
        let fs = read(STYLED);
        assert_eq!(fs.len(), 8);
        let s = |i: usize| fs[i].styles.as_ref().unwrap();
        // shared style by url (forward/any order), colors converted
        assert_eq!(s(0).len(), 1);
        assert_eq!(s(0)[0].stroke, Some(([255.0, 0.0, 0.0, 1.0], 3.0)));
        assert_eq!(s(0)[0].fill.unwrap()[1], 255.0);
        // StyleMap normal -> #icon; point with name: label style next to icon
        let n = &s(1)[0];
        let t = n.text.as_ref().unwrap();
        assert_eq!(t.text, "N");
        assert_eq!(t.fill, [255.0, 255.0, 0.0, 1.0]);
        assert_eq!(t.scale, 1.5);
        assert_eq!(t.align, "left");
        let icon = n.image.as_ref().unwrap();
        assert_eq!(icon.src, "http://x/i.png");
        assert_eq!(icon.size, Some([16.0, 32.0]));
        assert_eq!(icon.scale, Some(2.0 * 32.0 / 16.0));
        assert_eq!(icon.anchor, Some([0.5, 1.0]));
        assert_eq!(icon.anchor_x_units, "fraction");
        assert!((icon.rotation.unwrap() - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
        // anchor (0.5,1) fraction, bottom-left in a 16x32 icon -> px (8, 0)
        assert_eq!(t.offset_x, 4.0 * (16.0 - 8.0));
        assert_eq!(t.offset_y, 4.0 * (16.0 - 0.0));
        // outline 0: polygons lose the stroke, fill stays
        assert!(s(2)[0].stroke.is_none() && s(2)[0].fill.is_some());
        // fill 0 with a url missing the '#'
        assert!(s(3)[0].fill.is_none() && s(3)[0].stroke.is_some());
        // inline style wins over styleUrl
        assert_eq!(s(4)[0].stroke.unwrap().0, [0.0, 0.0, 255.0, 1.0]);
        // empty Icon: no image, so no label offset; label default style
        assert!(s(5)[0].image.is_none());
        assert_eq!(s(5)[0].text.as_ref().unwrap().align, "start");
        // default pushpin: size 64 scale 0.5 anchor [20,2] px bottom-left
        let d = &s(6)[0];
        let di = d.image.as_ref().unwrap();
        assert_eq!(di.scale, Some(0.5));
        assert_eq!(d.text.as_ref().unwrap().font, "bold 16px Helvetica");
        assert_eq!(d.text.as_ref().unwrap().offset_x, 0.5 * (64.0 - 20.0));
        assert_eq!(d.text.as_ref().unwrap().offset_y, 0.5 * (32.0 - 62.0));
        // unknown reference: default style
        assert_eq!(s(7)[0].fill, Some(WHITE));
        assert!(s(7)[0].text.is_none());
    }

    #[test]
    fn options() {
        let o = Options {
            extract_styles: false,
            ..Default::default()
        };
        assert!(read_features(STYLED, &o)
            .unwrap()
            .iter()
            .all(|f| f.styles.is_none()));
        let o = Options {
            show_point_names: false,
            default_style: Some(vec![StyleDesc {
                fill: Some([1.0, 2.0, 3.0, 1.0]),
                ..Default::default()
            }]),
            ..Default::default()
        };
        let fs = read_features(STYLED, &o).unwrap();
        assert!(fs[1].styles.as_ref().unwrap()[0].text.is_none());
        assert_eq!(fs[7].styles.as_ref().unwrap()[0].fill.unwrap()[0], 1.0);
    }

    #[test]
    fn names_and_roots() {
        // no name on the Document: the first nested Placemark name is used
        assert_eq!(read_name(STYLED).unwrap().as_deref(), Some("N"));
        let k = wrap("<Document><Folder><name>F</name></Folder><name>D</name></Document>");
        assert_eq!(read_name(&k).unwrap().as_deref(), Some("D"));
        let k = wrap("<Document><Folder><name>F</name></Folder></Document>");
        assert_eq!(read_name(&k).unwrap().as_deref(), Some("F"));
        let one = r#"<Placemark xmlns="http://www.opengis.net/kml/2.2"><name>x</name><Point><coordinates>1,2</coordinates></Point></Placemark>"#;
        assert_eq!(read(one).len(), 1);
        assert!(read("<gpx/>").is_empty());
        assert!(read_features("<kml><Document>", &Options::default()).is_err());
        // unsupported: gx:Track gives a placemark without geometry
        let t = wrap(
            r#"<Placemark xmlns:gx="http://www.google.com/kml/ext/2.2"><gx:Track><when>t</when></gx:Track></Placemark>"#,
        );
        assert!(read(&t)[0].feature.geometry.is_none());
    }

    #[test]
    fn write_and_reread() {
        let fs = read_features_plain(&wrap(
            r#"<Placemark id="i"><name>A &amp; B</name><visibility>1</visibility><ExtendedData><Data name="k"><value>v</value></Data></ExtendedData>
            <MultiGeometry><Point><coordinates>1,2</coordinates></Point><LineString><coordinates>0,0 1,1</coordinates></LineString></MultiGeometry></Placemark>
            <Placemark><Polygon><outerBoundaryIs><LinearRing><coordinates>0,0 4,0 4,4 0,0</coordinates></LinearRing></outerBoundaryIs>
            <innerBoundaryIs><LinearRing><coordinates>1,1 2,1 2,2 1,1</coordinates></LinearRing></innerBoundaryIs></Polygon></Placemark>"#,
        ))
        .unwrap();
        let out = write_features(&fs).unwrap();
        assert!(out.contains("<name>A &amp; B</name>"));
        let again = read_features_plain(&out).unwrap();
        assert_eq!(again.len(), 2);
        assert_eq!(again[0].id, fs[0].id);
        assert_eq!(again[0].properties, fs[0].properties);
        for (a, b) in again.iter().zip(&fs) {
            assert_eq!(
                a.geometry.as_ref().unwrap().geom,
                b.geometry.as_ref().unwrap().geom
            );
        }
        assert_eq!(
            write_geometry(&Geometry::new(G::Point(Point::new(1.5, 2.0)))),
            "<Point><coordinates>1.5,2</coordinates></Point>"
        );
    }

    #[test]
    fn google_earth_style_file() {
        // Shape of examples/data/kml/2012-02-10.kml (OpenSkiMap).
        let kml = r#"<kml><Document><name>Skimap.org OpenSkiMap </name>
          <ScreenOverlay id="c"><name>Copyright</name><Icon><href>x.png</href></Icon></ScreenOverlay>
          <Folder><name>POI</name><Folder><name>Parking</name>
            <Style id="style-Parking"><IconStyle><scale>0.2</scale><Icon><href>https://maps.google.com/mapfiles/kml/shapes/parking_lot.png</href></Icon></IconStyle></Style>
            <Placemark><name>P1</name><styleUrl>#style-Parking</styleUrl><Point><coordinates>10.5,47.25,0</coordinates></Point></Placemark>
          </Folder></Folder></Document></kml>"#;
        let fs = read(kml);
        assert_eq!(fs.len(), 1);
        assert_eq!(
            read_name(kml).unwrap().as_deref(),
            Some("Skimap.org OpenSkiMap ")
        );
        let i = fs[0].styles.as_ref().unwrap()[0].image.as_ref().unwrap();
        assert_eq!(i.scale, Some(0.2));
        assert!(i.src.ends_with("parking_lot.png"));
    }
}
