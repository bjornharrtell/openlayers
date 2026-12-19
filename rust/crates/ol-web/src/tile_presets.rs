//! Pure data for tile source presets (OSM, Stadia Maps) and tile option
//! checks, so the JS facade stays thin and the rules are native tested.

/// `ol/source/OSM.js` ATTRIBUTION.
pub const OSM_ATTRIBUTION: &str = "&#169; <a href=\"https://www.openstreetmap.org/copyright\" target=\"_blank\">OpenStreetMap</a> contributors.";
pub const OSM_URL: &str = "https://tile.openstreetmap.org/{z}/{x}/{y}.png";

const STADIA_ATTRIBUTION: &str =
    "&copy; <a href=\"https://www.stadiamaps.com/\" target=\"_blank\">Stadia Maps</a>";
const OMT_ATTRIBUTION: &str =
    "&copy; <a href=\"https://openmaptiles.org/\" target=\"_blank\">OpenMapTiles</a>";
const STAMEN_ATTRIBUTION: &str =
    "&copy; <a href=\"https://stamen.com/\" target=\"_blank\">Stamen Design</a>";

/// Layer name and file extension (`LayerConfig` of `ol/source/StadiaMaps.js`).
const STADIA_LAYERS: &[(&str, &str)] = &[
    ("stamen_terrain", "png"),
    ("stamen_terrain_background", "png"),
    ("stamen_terrain_labels", "png"),
    ("stamen_terrain_lines", "png"),
    ("stamen_toner_background", "png"),
    ("stamen_toner", "png"),
    ("stamen_toner_labels", "png"),
    ("stamen_toner_lines", "png"),
    ("stamen_toner_lite", "png"),
    ("stamen_toner_dark", "png"),
    ("stamen_toner_blacklite", "png"),
    ("stamen_watercolor", "jpg"),
    ("alidade_smooth", "png"),
    ("alidade_smooth_dark", "png"),
    ("alidade_satellite", "png"),
    ("outdoors", "png"),
    ("osm_bright", "png"),
];

/// Provider defaults `(min zoom, max zoom, retina)`.
fn provider_config(provider: &str) -> (u32, u32, bool) {
    match provider {
        "stamen_terrain" => (0, 18, true),
        "stamen_toner" | "stamen_toner_dark" | "stamen_toner_blacklite" => (0, 20, true),
        "stamen_watercolor" => (1, 18, false),
        _ => (0, 20, true),
    }
}

#[derive(Clone, Debug, Default)]
pub struct StadiaOptions {
    pub layer: String,
    pub retina: bool,
    pub api_key: Option<String>,
    pub url: Option<String>,
    pub min_zoom: Option<u32>,
    pub max_zoom: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TilePreset {
    pub url: String,
    pub attributions: Vec<String>,
    pub min_zoom: u32,
    pub max_zoom: u32,
    /// 2 for `@2x` tiles (the image is twice the grid tile size).
    pub tile_pixel_ratio: u32,
}

/// The StadiaMaps preset; an unknown layer is an error.
pub fn stadia(o: &StadiaOptions) -> Result<TilePreset, String> {
    let ext = STADIA_LAYERS
        .iter()
        .find(|(n, _)| *n == o.layer)
        .map(|(_, e)| *e)
        .ok_or_else(|| format!("unknown Stadia Maps layer: {}", o.layer))?;
    let provider = o.layer.split('-').next().unwrap_or(&o.layer);
    let (min, max, provider_retina) = provider_config(provider);
    let retina = provider_retina && o.retina;
    let url = match &o.url {
        Some(u) => u.clone(),
        None => {
            let query = o
                .api_key
                .as_deref()
                .filter(|k| !k.is_empty())
                .map(|k| format!("?api_key={k}"))
                .unwrap_or_default();
            format!(
                "https://tiles.stadiamaps.com/tiles/{}/{{z}}/{{x}}/{{y}}{}.{}{}",
                o.layer,
                if retina { "@2x" } else { "" },
                ext,
                query
            )
        }
    };
    let mut attributions = vec![
        STADIA_ATTRIBUTION.to_string(),
        OMT_ATTRIBUTION.to_string(),
        OSM_ATTRIBUTION.to_string(),
    ];
    if o.layer.starts_with("stamen_") {
        attributions.insert(1, STAMEN_ATTRIBUTION.to_string());
    }
    Ok(TilePreset {
        url,
        attributions,
        min_zoom: o.min_zoom.unwrap_or(min),
        max_zoom: o.max_zoom.unwrap_or(max),
        tile_pixel_ratio: if retina { 2 } else { 1 },
    })
}

/// The grid supports square tiles only: `tileSize` as a number or
/// `[w, h]` with `w == h`.
pub fn square_tile_size(w: f64, h: f64) -> Result<u32, String> {
    if !(w.is_finite() && h.is_finite() && w >= 1.0 && h >= 1.0) {
        return Err("tileSize must be positive".into());
    }
    if w != h {
        return Err(format!(
            "non-square tileSize [{w}, {h}] is not supported (the tile grid is square)"
        ));
    }
    Ok(w as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(layer: &str) -> StadiaOptions {
        StadiaOptions {
            layer: layer.into(),
            ..Default::default()
        }
    }

    #[test]
    fn stadia_plain_and_retina() {
        let p = stadia(&opts("alidade_smooth")).unwrap();
        assert_eq!(
            p.url,
            "https://tiles.stadiamaps.com/tiles/alidade_smooth/{z}/{x}/{y}.png"
        );
        assert_eq!((p.min_zoom, p.max_zoom, p.tile_pixel_ratio), (0, 20, 1));
        assert_eq!(p.attributions.len(), 3);
        let r = stadia(&StadiaOptions {
            retina: true,
            api_key: Some("k".into()),
            ..opts("stamen_toner")
        })
        .unwrap();
        assert_eq!(
            r.url,
            "https://tiles.stadiamaps.com/tiles/stamen_toner/{z}/{x}/{y}@2x.png?api_key=k"
        );
        assert_eq!(r.tile_pixel_ratio, 2);
        assert_eq!(r.attributions.len(), 4);
        assert!(r.attributions[1].contains("Stamen"));
    }

    #[test]
    fn stadia_provider_defaults_and_overrides() {
        let w = stadia(&StadiaOptions {
            retina: true,
            ..opts("stamen_watercolor")
        })
        .unwrap();
        // watercolor has no retina tiles
        assert!(w.url.ends_with("/{y}.jpg"));
        assert_eq!((w.min_zoom, w.max_zoom, w.tile_pixel_ratio), (1, 18, 1));
        let t = stadia(&StadiaOptions {
            max_zoom: Some(5),
            url: Some("https://x/{z}".into()),
            ..opts("stamen_terrain-labels")
        });
        // the layer must be known exactly
        assert!(t.is_err());
        let o = stadia(&StadiaOptions {
            max_zoom: Some(5),
            url: Some("https://x/{z}".into()),
            ..opts("stamen_terrain")
        })
        .unwrap();
        assert_eq!((o.url.as_str(), o.max_zoom), ("https://x/{z}", 5));
        assert!(stadia(&opts("nope")).is_err());
    }

    #[test]
    fn tile_sizes() {
        assert_eq!(square_tile_size(256.0, 256.0), Ok(256));
        assert_eq!(square_tile_size(512.0, 512.0), Ok(512));
        assert!(square_tile_size(512.0, 256.0).is_err());
        assert!(square_tile_size(0.0, 0.0).is_err());
        assert!(square_tile_size(f64::NAN, 1.0).is_err());
    }

    #[test]
    fn osm_constants() {
        assert!(OSM_URL.contains("{z}/{x}/{y}"));
        assert!(OSM_ATTRIBUTION.contains("OpenStreetMap"));
    }
}
