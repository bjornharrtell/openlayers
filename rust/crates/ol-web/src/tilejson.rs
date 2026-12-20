//! Pure parser of a TileJSON document (the data behind `ol/source/TileJSON`).
//! No network: the wasm glue fetches the text and hands it here.
use serde_json::Value;

/// Highest zoom used when the document has no `maxzoom` (as OpenLayers).
pub const DEFAULT_MAX_ZOOM: u32 = 22;

/// What the tile layer needs from a TileJSON document.
#[derive(Clone, Debug, PartialEq)]
pub struct TileJson {
    /// The first entry of `tiles`, as a `{z}/{x}/{y}` template. With
    /// `"scheme": "tms"` every `{y}` is replaced by `{-y}`.
    pub url: String,
    pub min_zoom: u32,
    pub max_zoom: u32,
    /// `bounds` `[west, south, east, north]` in EPSG:4326, if present.
    pub bounds: Option<[f64; 4]>,
    /// `attribution` as given (HTML is kept as is).
    pub attribution: String,
    /// `scheme` was `tms`.
    pub tms: bool,
}

/// Parse a TileJSON document. `grids`, `data` and `template` (UTFGrid) are
/// ignored. Errors: invalid JSON, or no usable `tiles` entry.
pub fn parse_tilejson(text: &str) -> Result<TileJson, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("invalid TileJSON: {e}"))?;
    let obj = v.as_object().ok_or("invalid TileJSON: not an object")?;
    let tiles = obj
        .get("tiles")
        .and_then(Value::as_array)
        .ok_or("invalid TileJSON: missing `tiles`")?;
    let mut url = tiles
        .iter()
        .filter_map(Value::as_str)
        .find(|s| !s.is_empty())
        .ok_or("invalid TileJSON: `tiles` has no url")?
        .to_string();
    let tms = obj.get("scheme").and_then(Value::as_str) == Some("tms");
    if tms {
        url = url.replace("{y}", "{-y}");
    }
    let zoom = |k: &str| {
        obj.get(k)
            .and_then(Value::as_f64)
            .filter(|z| z.is_finite())
            .map(|z| z.max(0.0) as u32)
    };
    let max_zoom = zoom("maxzoom").unwrap_or(DEFAULT_MAX_ZOOM);
    let min_zoom = zoom("minzoom").unwrap_or(0).min(max_zoom);
    let bounds = obj
        .get("bounds")
        .and_then(Value::as_array)
        .filter(|a| a.len() == 4)
        .and_then(|a| {
            let n = |i: usize| a[i].as_f64();
            Some([n(0)?, n(1)?, n(2)?, n(3)?])
        });
    Ok(TileJson {
        url,
        min_zoom,
        max_zoom,
        bounds,
        attribution: obj
            .get("attribution")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        tms,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_first_tile_url_and_defaults() {
        let t = parse_tilejson(
            r#"{"tilejson":"2.2.0","tiles":["","https://a/{z}/{x}/{y}.png","https://b/{z}/{x}/{y}.png"]}"#,
        )
        .unwrap();
        assert_eq!(t.url, "https://a/{z}/{x}/{y}.png");
        assert_eq!((t.min_zoom, t.max_zoom), (0, 22));
        assert_eq!(t.bounds, None);
        assert_eq!(t.attribution, "");
        assert!(!t.tms);
    }

    #[test]
    fn subdomain_templates_are_kept() {
        let t = parse_tilejson(r#"{"tiles":["https://{a-c}.t/{z}/{x}/{y}.png"]}"#).unwrap();
        assert_eq!(t.url, "https://{a-c}.t/{z}/{x}/{y}.png");
    }

    #[test]
    fn tms_flips_y() {
        let t = parse_tilejson(r#"{"scheme":"tms","tiles":["u/{z}/{x}/{y}.png"]}"#).unwrap();
        assert_eq!(t.url, "u/{z}/{x}/{-y}.png");
        assert!(t.tms);
        let x = parse_tilejson(r#"{"scheme":"xyz","tiles":["u/{z}/{x}/{y}"]}"#).unwrap();
        assert_eq!(x.url, "u/{z}/{x}/{y}");
    }

    #[test]
    fn zoom_bounds_attribution() {
        let t = parse_tilejson(
            r#"{"tiles":["u"],"minzoom":3,"maxzoom":9,"bounds":[-10,-20,30,40.5],
                "attribution":"&copy; <a href=\"x\">X</a>"}"#,
        )
        .unwrap();
        assert_eq!((t.min_zoom, t.max_zoom), (3, 9));
        assert_eq!(t.bounds, Some([-10.0, -20.0, 30.0, 40.5]));
        assert_eq!(t.attribution, "&copy; <a href=\"x\">X</a>");
        // minzoom above maxzoom is clamped; bad bounds are dropped.
        let c =
            parse_tilejson(r#"{"tiles":["u"],"minzoom":12,"maxzoom":5,"bounds":[1,2]}"#).unwrap();
        assert_eq!((c.min_zoom, c.max_zoom, c.bounds), (5, 5, None));
    }

    #[test]
    fn grids_are_ignored_and_errors() {
        let t = parse_tilejson(r#"{"tiles":["u"],"grids":["g/{z}/{x}/{y}.json"],"template":"x"}"#)
            .unwrap();
        assert_eq!(t.url, "u");
        assert!(parse_tilejson("nope").is_err());
        assert!(parse_tilejson("[]").is_err());
        assert!(parse_tilejson(r#"{"grids":["g"]}"#).is_err());
        assert!(parse_tilejson(r#"{"tiles":[]}"#).is_err());
        assert!(parse_tilejson(r#"{"tiles":[1,""]}"#).is_err());
    }
}
