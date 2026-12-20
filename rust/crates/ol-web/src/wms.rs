//! Pure WMS request building: a port of `ol/source/wms.js` and
//! `ol/uri.js#appendParams` plus the `TileWMS` tile url and the shared
//! `TileWMS` source state. No DOM; tested natively.
use crate::load_events::SourceHooks;
use ol_core::extent::Extent;
use ol_core::math;
use ol_core::tilegrid::{TileCoord, TileGrid};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Default WMS version.
pub const DEFAULT_VERSION: &str = "1.3.0";
/// `ol/source/common.js` DECIMALS.
pub const DECIMALS: i32 = 4;

/// Request parameters in insertion order (a JS object's key order).
pub type Params = Vec<(String, String)>;

/// Set `k` to `v`: replaces in place, else appends (`Object.assign`).
pub fn params_set(p: &mut Params, k: &str, v: &str) {
    match p.iter_mut().find(|e| e.0 == k) {
        Some(e) => e.1 = v.to_string(),
        None => p.push((k.to_string(), v.to_string())),
    }
}

pub fn params_get<'a>(p: &'a Params, k: &str) -> Option<&'a str> {
    p.iter().find(|e| e.0 == k).map(|e| e.1.as_str())
}

/// `Object.assign(params, upd)` where a `None` value (JS `undefined` /
/// `null`) removes the key: `appendParams` skips such values.
pub fn params_update(p: &mut Params, upd: &[(String, Option<String>)]) {
    for (k, v) in upd {
        match v {
            Some(v) => params_set(p, k, v),
            None => p.retain(|e| e.0 != *k),
        }
    }
}

/// JS `encodeURIComponent`.
pub fn encode_uri_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `ol/uri.js#appendParams`.
pub fn append_params(uri: &str, params: &Params) -> String {
    let qs: Vec<String> = params
        .iter()
        .map(|(k, v)| format!("{k}={}", encode_uri_component(v)))
        .collect();
    let mut uri = uri.to_string();
    if uri.ends_with('?') || uri.ends_with('&') {
        uri.pop();
    }
    uri.push(if uri.contains('?') { '&' } else { '?' });
    uri + &qs.join("&")
}

/// A number as JS prints it (`String(n)`): no `-0`, exponent form for
/// magnitudes below 1e-6 or from 1e21.
pub fn js_num(n: f64) -> String {
    if n == 0.0 {
        return "0".into();
    }
    if n.is_nan() {
        return "NaN".into();
    }
    if n.is_infinite() {
        return if n > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    let a = n.abs();
    if !(1e-6..1e21).contains(&a) {
        let s = format!("{n:e}");
        return match s.find('e') {
            Some(i) if !s[i + 1..].starts_with('-') => format!("{}e+{}", &s[..i], &s[i + 1..]),
            _ => s,
        };
    }
    format!("{n}")
}

fn leading_int(s: &str) -> Option<i64> {
    let t = s.trim_start();
    let end = t.find(|c: char| !c.is_ascii_digit()).unwrap_or(t.len());
    t[..end].parse().ok()
}

/// `ol/string.js#compareVersions`: -1, 0 or 1.
pub fn compare_versions(a: &str, b: &str) -> i32 {
    let (s1, s2): (Vec<&str>, Vec<&str>) = (a.split('.').collect(), b.split('.').collect());
    for i in 0..s1.len().max(s2.len()) {
        let n1 = leading_int(s1.get(i).copied().unwrap_or("0"));
        let n2 = leading_int(s2.get(i).copied().unwrap_or("0"));
        if let (Some(n1), Some(n2)) = (n1, n2) {
            if n1 > n2 {
                return 1;
            }
            if n2 > n1 {
                return -1;
            }
        }
    }
    0
}

/// Whether the params ask for WMS 1.3 or later (CRS, I/J, axis order).
pub fn is_v13(params: &Params) -> bool {
    let v = params_get(params, "VERSION")
        .filter(|v| !v.is_empty())
        .unwrap_or(DEFAULT_VERSION);
    compare_versions(v, "1.3") >= 0
}

/// `getRequestParams`: the defaults for `request`, overridden by `params`.
pub fn request_params(params: &Params, request: &str) -> Params {
    let mut out: Params = [
        ("REQUEST", request),
        ("SERVICE", "WMS"),
        ("VERSION", DEFAULT_VERSION),
        ("FORMAT", "image/png"),
        ("STYLES", ""),
        ("TRANSPARENT", "TRUE"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    for (k, v) in params {
        params_set(&mut out, k, v);
    }
    out
}

/// The BBOX value: x/y swapped for WMS 1.3 with a north-east axis order
/// (EPSG:4326).
pub fn bbox_string(extent: &Extent, v13: bool, axis_orientation: &str) -> String {
    let b = if v13 && axis_orientation.starts_with("ne") {
        [extent[1], extent[0], extent[3], extent[2]]
    } else {
        *extent
    };
    b.iter().map(|n| js_num(*n)).collect::<Vec<_>>().join(",")
}

/// Axis orientation of a registered projection (`enu` when unknown).
pub fn axis_of(code: &str) -> String {
    ol_proj::get(code).map_or_else(|| "enu".into(), |p| p.axis_orientation().to_string())
}

/// `getRequestUrl`: sets WIDTH, HEIGHT, CRS/SRS and BBOX on `params`.
pub fn get_request_url(
    base: &str,
    extent: &Extent,
    size: [f64; 2],
    proj_code: &str,
    axis: &str,
    params: &mut Params,
) -> String {
    params_set(params, "WIDTH", &js_num(size[0]));
    params_set(params, "HEIGHT", &js_num(size[1]));
    let v13 = is_v13(params);
    params_set(params, if v13 { "CRS" } else { "SRS" }, proj_code);
    params_set(params, "BBOX", &bbox_string(extent, v13, axis));
    append_params(base, params)
}

/// `getImageSrc`: size from `extent` / (`resolution` / `pixel_ratio`) and
/// the server-specific HiDPI parameters. Errors on an unknown `server_type`
/// when `pixel_ratio != 1`.
#[allow(clippy::too_many_arguments)]
pub fn image_src(
    extent: &Extent,
    resolution: f64,
    pixel_ratio: f64,
    proj_code: &str,
    axis: &str,
    url: &str,
    params: &Params,
    server_type: Option<&str>,
) -> Result<String, String> {
    let mut p: Params = vec![("REQUEST".into(), "GetMap".into())];
    for (k, v) in params {
        params_set(&mut p, k, v);
    }
    let image_res = resolution / pixel_ratio;
    let size = [
        math::round((extent[2] - extent[0]) / image_res, DECIMALS),
        math::round((extent[3] - extent[1]) / image_res, DECIMALS),
    ];
    if pixel_ratio != 1.0 {
        match server_type {
            Some("geoserver") => {
                let dpi = (90.0 * pixel_ratio + 0.5) as i64;
                match params_get(&p, "FORMAT_OPTIONS").map(str::to_string) {
                    Some(o) => params_set(&mut p, "FORMAT_OPTIONS", &format!("{o};dpi:{dpi}")),
                    None => params_set(&mut p, "FORMAT_OPTIONS", &format!("dpi:{dpi}")),
                }
            }
            Some("mapserver") => params_set(&mut p, "MAP_RESOLUTION", &js_num(90.0 * pixel_ratio)),
            Some("carmentaserver") | Some("qgis") => {
                params_set(&mut p, "DPI", &js_num(90.0 * pixel_ratio))
            }
            _ => return Err("Unknown `serverType` configured".into()),
        }
    }
    Ok(get_request_url(url, extent, size, proj_code, axis, &mut p))
}

/// `1` unless HiDPI requests are enabled and a `serverType` is known.
pub fn effective_pixel_ratio(hidpi: bool, server_type: Option<&str>, pixel_ratio: f64) -> f64 {
    if pixel_ratio != 1.0 && (!hidpi || server_type.is_none()) {
        1.0
    } else {
        pixel_ratio
    }
}

/// `ol/tilecoord.js#hashZXY` with JS 32-bit integer semantics.
pub fn hash_zxy(z: u32, x: u32, y: u32) -> i32 {
    (x as i32).wrapping_shl(z).wrapping_add(y as i32)
}

/// Everything that decides a `TileWMS` request url.
#[derive(Clone, Debug, PartialEq)]
pub struct WmsConfig {
    /// `url` / `urls`; with several, one is picked per tile.
    pub urls: Vec<String>,
    pub params: Params,
    pub server_type: Option<String>,
    pub hidpi: bool,
    /// Source `projection` code (None: the view projection).
    pub projection: Option<String>,
}

/// Url of one `TileWMS` tile (`tileUrlFunction`): BBOX from the tile extent
/// in the layer projection. `None` when the zoom is outside the grid, there
/// is no url or the server type is unknown. `gutter` is not supported.
pub fn wms_tile_url(
    cfg: &WmsConfig,
    grid: &TileGrid,
    t: TileCoord,
    pixel_ratio: f64,
    view_code: &str,
) -> Option<String> {
    if t.z as usize >= grid.resolutions().len() || cfg.urls.is_empty() {
        return None;
    }
    let pr = effective_pixel_ratio(cfg.hidpi, cfg.server_type.as_deref(), pixel_ratio);
    let url = if cfg.urls.len() == 1 {
        &cfg.urls[0]
    } else {
        let i = (hash_zxy(t.z, t.x, t.y) as i64).rem_euclid(cfg.urls.len() as i64);
        &cfg.urls[i as usize]
    };
    let code = cfg.projection.as_deref().unwrap_or(view_code);
    image_src(
        &grid.tile_extent(t),
        grid.resolution(t.z),
        pr,
        code,
        &axis_of(code),
        url,
        &request_params(&cfg.params, "GetMap"),
        cfg.server_type.as_deref(),
    )
    .ok()
}

/// Grid and display options of a `TileWMS` (read once at construction).
#[derive(Clone, Debug, Default)]
pub struct WmsTileOptions {
    pub min_zoom: u32,
    pub max_zoom: u32,
    pub tile_size: u32,
    pub projection: Option<String>,
    pub grid: Option<TileGrid>,
    pub attributions: String,
    /// Stored only (see PORT_STATUS.md).
    pub gutter: u32,
}

/// State of a `TileWMS` shared by the JS object and the layers using it.
/// Every change bumps `rev`; the layer's revision includes it, so the map
/// notices and drops the layer's tiles when the request url changes.
pub struct WmsTileCell {
    cfg: RefCell<WmsConfig>,
    opts: WmsTileOptions,
    hooks: Rc<SourceHooks>,
    rev: Cell<u64>,
}

impl WmsTileCell {
    pub fn new(cfg: WmsConfig, opts: WmsTileOptions) -> Rc<Self> {
        Rc::new(Self {
            cfg: RefCell::new(cfg),
            opts,
            hooks: SourceHooks::new(),
            rev: Cell::new(0),
        })
    }
    fn bump(&self) {
        self.rev.set(self.rev.get() + 1);
    }
    /// Revision of the params/urls (hook changes are in `hooks().rev()`).
    pub fn rev(&self) -> u64 {
        self.rev.get()
    }
    pub fn config(&self) -> WmsConfig {
        self.cfg.borrow().clone()
    }
    pub fn options(&self) -> &WmsTileOptions {
        &self.opts
    }
    pub fn hooks(&self) -> &Rc<SourceHooks> {
        &self.hooks
    }
    /// `setParams`: replace all params.
    pub fn set_params(&self, p: Params) {
        self.cfg.borrow_mut().params = p;
        self.bump();
    }
    /// `updateParams`: merge (see `params_update`).
    pub fn update_params(&self, upd: &[(String, Option<String>)]) {
        params_update(&mut self.cfg.borrow_mut().params, upd);
        self.bump();
    }
    pub fn set_urls(&self, urls: Vec<String>) {
        self.cfg.borrow_mut().urls = urls;
        self.bump();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(items: &[(&str, &str)]) -> Params {
        items
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }
    fn cfg(params: &[(&str, &str)]) -> WmsConfig {
        WmsConfig {
            urls: vec!["https://x/wms".into()],
            params: p(params),
            server_type: None,
            hidpi: true,
            projection: None,
        }
    }
    fn tc(z: u32, x: u32, y: u32) -> TileCoord {
        TileCoord { z, x, y }
    }

    #[test]
    fn encoding_and_append() {
        assert_eq!(encode_uri_component("a b/é:,"), "a%20b%2F%C3%A9%3A%2C");
        assert_eq!(encode_uri_component("-_.!~*'()"), "-_.!~*'()");
        let q = p(&[("A", "1"), ("B", "x y")]);
        assert_eq!(append_params("u", &q), "u?A=1&B=x%20y");
        assert_eq!(append_params("u?", &q), "u?A=1&B=x%20y");
        assert_eq!(append_params("u?z=1&", &q), "u?z=1&A=1&B=x%20y");
        assert_eq!(append_params("u?z=1", &p(&[])), "u?z=1&");
    }

    #[test]
    fn numbers_as_js() {
        assert_eq!(js_num(256.0), "256");
        assert_eq!(js_num(-0.0), "0");
        assert_eq!(js_num(0.5), "0.5");
        assert_eq!(js_num(-20037508.342789244), "-20037508.342789244");
        assert_eq!(js_num(1e-7), "1e-7");
        assert_eq!(js_num(1.5e21), "1.5e+21");
    }

    #[test]
    fn versions() {
        assert_eq!(compare_versions("1.3.0", "1.3"), 0);
        assert_eq!(compare_versions("1.1.1", "1.3"), -1);
        assert_eq!(compare_versions("1.10", "1.3"), 1);
        assert!(is_v13(&p(&[])));
        assert!(!is_v13(&p(&[("VERSION", "1.1.1")])));
        assert!(is_v13(&p(&[("VERSION", "")])));
    }

    #[test]
    fn params_merge_and_update() {
        let r = request_params(&p(&[("LAYERS", "a"), ("FORMAT", "image/jpeg")]), "GetMap");
        assert_eq!(
            r,
            p(&[
                ("REQUEST", "GetMap"),
                ("SERVICE", "WMS"),
                ("VERSION", "1.3.0"),
                ("FORMAT", "image/jpeg"),
                ("STYLES", ""),
                ("TRANSPARENT", "TRUE"),
                ("LAYERS", "a"),
            ])
        );
        let mut q = p(&[("A", "1"), ("B", "2")]);
        params_update(
            &mut q,
            &[
                ("A".into(), Some("9".into())),
                ("B".into(), None),
                ("C".into(), Some("3".into())),
            ],
        );
        assert_eq!(q, p(&[("A", "9"), ("C", "3")]));
    }

    #[test]
    fn bbox_axis_order() {
        let e = [-180.0, -90.0, 180.0, 90.0];
        assert_eq!(bbox_string(&e, true, "neu"), "-90,-180,90,180");
        assert_eq!(bbox_string(&e, false, "neu"), "-180,-90,180,90");
        assert_eq!(bbox_string(&e, true, "enu"), "-180,-90,180,90");
    }

    #[test]
    fn tile_url_3857() {
        let g = TileGrid::xyz(5);
        let u = wms_tile_url(
            &cfg(&[("LAYERS", "topp:states")]),
            &g,
            tc(0, 0, 0),
            1.0,
            "EPSG:3857",
        )
        .unwrap();
        assert!(
            u.starts_with(
                "https://x/wms?REQUEST=GetMap&SERVICE=WMS&VERSION=1.3.0&FORMAT=image%2Fpng&\
                 STYLES=&TRANSPARENT=TRUE&LAYERS=topp%3Astates&WIDTH=256&HEIGHT=256&\
                 CRS=EPSG%3A3857&BBOX=-20037508.34278924"
            ),
            "{u}"
        );
    }

    #[test]
    fn tile_url_4326_axis_and_version() {
        let g = TileGrid::for_extent([-180.0, -90.0, 180.0, 90.0], 5, 0, 256);
        // z=1 tile (0,0) covers lon -180..0, lat -90..90.
        let u = wms_tile_url(&cfg(&[("LAYERS", "l")]), &g, tc(1, 0, 0), 1.0, "EPSG:4326").unwrap();
        assert!(u.contains("CRS=EPSG%3A4326"), "{u}");
        assert!(u.contains("BBOX=-90%2C-180%2C90%2C0"), "{u}");
        // 1.1.1: SRS, lon/lat order.
        let u = wms_tile_url(
            &cfg(&[("LAYERS", "l"), ("VERSION", "1.1.1")]),
            &g,
            tc(1, 0, 0),
            1.0,
            "EPSG:4326",
        )
        .unwrap();
        assert!(u.contains("SRS=EPSG%3A4326") && !u.contains("CRS="), "{u}");
        assert!(u.contains("BBOX=-180%2C-90%2C0%2C90"), "{u}");
        assert!(u.contains("VERSION=1.1.1"));
    }

    #[test]
    fn hidpi_by_server_type() {
        let g = TileGrid::xyz(5);
        let mut c = cfg(&[("LAYERS", "l")]);
        let url = |c: &WmsConfig| wms_tile_url(c, &g, tc(2, 1, 1), 2.0, "EPSG:3857");
        // No server type: ratio forced to 1.
        let u = url(&c).unwrap();
        assert!(
            u.contains("WIDTH=256&HEIGHT=256") && !u.contains("DPI"),
            "{u}"
        );
        c.server_type = Some("geoserver".into());
        let u = url(&c).unwrap();
        assert!(u.contains("WIDTH=512&HEIGHT=512"), "{u}");
        assert!(u.contains("FORMAT_OPTIONS=dpi%3A180"), "{u}");
        c.server_type = Some("mapserver".into());
        assert!(url(&c).unwrap().contains("MAP_RESOLUTION=180"));
        c.server_type = Some("qgis".into());
        assert!(url(&c).unwrap().contains("DPI=180"));
        c.server_type = Some("bogus".into());
        assert!(url(&c).is_none());
        c.hidpi = false;
        c.server_type = Some("geoserver".into());
        assert!(!url(&c).unwrap().contains("dpi"));
        // geoserver appends to an existing FORMAT_OPTIONS.
        c.hidpi = true;
        c.params.push(("FORMAT_OPTIONS".into(), "a:b".into()));
        assert!(url(&c)
            .unwrap()
            .contains("FORMAT_OPTIONS=a%3Ab%3Bdpi%3A180"));
    }

    #[test]
    fn multiple_urls_and_zoom_limit() {
        let g = TileGrid::xyz(3);
        let mut c = cfg(&[]);
        c.urls = vec!["a".into(), "b".into(), "c".into()];
        // hash = (x << z) + y = 5, 5 % 3 = 2
        assert_eq!(hash_zxy(2, 1, 1), 5);
        let u = wms_tile_url(&c, &g, tc(2, 1, 1), 1.0, "EPSG:3857").unwrap();
        assert!(u.starts_with("c?"), "{u}");
        assert!(wms_tile_url(&c, &g, tc(9, 0, 0), 1.0, "EPSG:3857").is_none());
        c.urls.clear();
        assert!(wms_tile_url(&c, &g, tc(1, 0, 0), 1.0, "EPSG:3857").is_none());
    }

    #[test]
    fn source_projection_overrides_view() {
        let g = TileGrid::for_extent([-180.0, -90.0, 180.0, 90.0], 5, 0, 256);
        let mut c = cfg(&[("LAYERS", "l")]);
        c.projection = Some("EPSG:4326".into());
        let u = wms_tile_url(&c, &g, tc(1, 0, 0), 1.0, "EPSG:3857").unwrap();
        assert!(u.contains("CRS=EPSG%3A4326"), "{u}");
    }

    #[test]
    fn cell_updates_bump_revision() {
        let c = WmsTileCell::new(cfg(&[("LAYERS", "a")]), WmsTileOptions::default());
        assert_eq!(c.rev(), 0);
        c.update_params(&[("TIME".into(), Some("2020".into()))]);
        assert_eq!(c.rev(), 1);
        assert_eq!(params_get(&c.config().params, "TIME"), Some("2020"));
        c.set_params(p(&[("LAYERS", "b")]));
        assert_eq!(c.config().params, p(&[("LAYERS", "b")]));
        c.set_urls(vec!["u".into()]);
        assert_eq!(c.rev(), 3);
    }
}
