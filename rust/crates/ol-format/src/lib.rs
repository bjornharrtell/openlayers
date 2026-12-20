//! Feature formats: GeoJSON, WKT, MVT (read).
pub mod geojson;
pub mod gpx;
pub mod kml;
pub mod mvt;
pub mod polyline;
pub mod topojson;
pub mod wkb;
pub mod wkt;
pub mod xml;

#[derive(Debug)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}
pub type Result<T> = std::result::Result<T, Error>;
