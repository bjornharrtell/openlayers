//! Additive geometry facade methods (child module of `vector`, so it can
//! reach the private wrapper state). Z/M values are not stored by the
//! Rust geometry, so layouts report `XY` unless the source had Z.
use super::*;
use ol_web::geom_parts;

fn geoms_js(v: Vec<Geometry>) -> Array {
    v.into_iter()
        .map(|g| wrap_geometry(g, None))
        .collect::<Array>()
}

fn layout_name(l: ol_geom::Layout) -> &'static str {
    match l {
        ol_geom::Layout::XY => "XY",
        ol_geom::Layout::XYZ => "XYZ",
        ol_geom::Layout::XYM => "XYM",
        ol_geom::Layout::XYZM => "XYZM",
    }
}

macro_rules! common_extra {
    ($rust:ident, $js:ident) => {
        #[wasm_bindgen(js_class = $js)]
        impl $rust {
            /// `'XY'`, or `'XYZ'` when the coordinates were read with Z.
            #[wasm_bindgen(js_name = getLayout)]
            pub fn get_layout(&self) -> String {
                layout_name(self.h.rc().current().layout).to_string()
            }
            #[wasm_bindgen(js_name = getStride)]
            pub fn get_stride(&self) -> u32 {
                self.h.rc().current().layout.stride() as u32
            }
            /// Interleaved flat coordinates of all vertices (including Z/M when present).
            #[wasm_bindgen(js_name = getFlatCoordinates)]
            pub fn get_flat_coordinates(&self) -> Array {
                self.h
                    .rc()
                    .current()
                    .flat_coordinates()
                    .into_iter()
                    .map(JsValue::from_f64)
                    .collect()
            }
            #[wasm_bindgen(js_name = containsXY)]
            pub fn contains_xy(&self, x: f64, y: f64) -> bool {
                self.h.rc().current().contains_xy(x, y)
            }
            /// Same as `simplify` (no cache, so no difference).
            #[wasm_bindgen(js_name = getSimplifiedGeometry)]
            pub fn get_simplified_geometry(&self, tolerance: f64) -> JsValue {
                wrap_geometry(self.h.rc().current().simplify(tolerance), None)
            }
        }
    };
}

common_extra!(PointGeom, Point);
common_extra!(LineStringGeom, LineString);
common_extra!(PolygonGeom, Polygon);
common_extra!(MultiPointGeom, MultiPoint);
common_extra!(MultiLineStringGeom, MultiLineString);
common_extra!(MultiPolygonGeom, MultiPolygon);

fn nth(v: Vec<Geometry>, i: u32) -> JsValue {
    v.into_iter()
        .nth(i as usize)
        .map_or(JsValue::NULL, |g| wrap_geometry(g, None))
}

fn replaced(h: &GeomHandle, g: Option<Geometry>) -> Result<(), JsValue> {
    h.replace(g.ok_or_else(|| err("wrong geometry type"))?);
    Ok(())
}

#[wasm_bindgen(js_class = MultiPoint)]
impl MultiPointGeom {
    #[wasm_bindgen(js_name = getPoints)]
    pub fn get_points(&self) -> Array {
        geoms_js(geom_parts::points(&self.h.rc().current()))
    }
    #[wasm_bindgen(js_name = getPoint)]
    pub fn get_point(&self, i: u32) -> JsValue {
        nth(geom_parts::points(&self.h.rc().current()), i)
    }
    #[wasm_bindgen(js_name = appendPoint)]
    pub fn append_point(&self, point: &JsValue) -> Result<(), JsValue> {
        let g = geometry_arg(point)?.ok_or_else(|| err("expected a Point"))?;
        let p = geom_parts::flat_xy(&g);
        if p.len() < 2 {
            return Err(err("expected a Point"));
        }
        replaced(
            self.h.rc(),
            geom_parts::append_point(&self.h.rc().current(), [p[0], p[1]]),
        )
    }
}

#[wasm_bindgen(js_class = LineString)]
impl LineStringGeom {
    /// `getCoordinateAtM(m, extrapolate)`: the measure is the length along
    /// the line (M values are not stored).
    #[wasm_bindgen(js_name = getCoordinateAtM)]
    pub fn get_coordinate_at_m(&self, m: f64, extrapolate: Option<bool>) -> JsValue {
        let parts = geom_parts::line_parts(&self.h.rc().current());
        ol_geom::measure::coordinate_at_length(&parts, m, extrapolate.unwrap_or(false), false)
            .map_or(JsValue::NULL, pair_js)
    }
}

#[wasm_bindgen(js_class = MultiLineString)]
impl MultiLineStringGeom {
    #[wasm_bindgen(js_name = getLineStrings)]
    pub fn get_line_strings(&self) -> Array {
        geoms_js(geom_parts::line_strings(&self.h.rc().current()))
    }
    #[wasm_bindgen(js_name = getLineString)]
    pub fn get_line_string(&self, i: u32) -> JsValue {
        nth(geom_parts::line_strings(&self.h.rc().current()), i)
    }
    #[wasm_bindgen(js_name = appendLineString)]
    pub fn append_line_string(&self, line: &JsValue) -> Result<(), JsValue> {
        let g = geometry_arg(line)?.ok_or_else(|| err("expected a LineString"))?;
        let l = match g.geom {
            ol_geom::geo_types::Geometry::LineString(l) => l,
            _ => return Err(err("expected a LineString")),
        };
        replaced(
            self.h.rc(),
            geom_parts::append_line_string(&self.h.rc().current(), l),
        )
    }
    /// The coordinate at measure `m` (length along the parts, `interpolate`
    /// counts the gaps between parts).
    #[wasm_bindgen(js_name = getCoordinateAtM)]
    pub fn get_coordinate_at_m(
        &self,
        m: f64,
        extrapolate: Option<bool>,
        interpolate: Option<bool>,
    ) -> JsValue {
        let parts = geom_parts::line_parts(&self.h.rc().current());
        ol_geom::measure::coordinate_at_length(
            &parts,
            m,
            extrapolate.unwrap_or(false),
            interpolate.unwrap_or(false),
        )
        .map_or(JsValue::NULL, pair_js)
    }
}

#[wasm_bindgen(js_class = Polygon)]
impl PolygonGeom {
    /// The rings as LineStrings (there is no LinearRing class).
    #[wasm_bindgen(js_name = getLinearRings)]
    pub fn get_linear_rings(&self) -> Array {
        geoms_js(geom_parts::linear_rings(&self.h.rc().current()))
    }
    #[wasm_bindgen(js_name = getLinearRing)]
    pub fn get_linear_ring(&self, i: u32) -> JsValue {
        nth(geom_parts::linear_rings(&self.h.rc().current()), i)
    }
}

#[wasm_bindgen(js_class = MultiPolygon)]
impl MultiPolygonGeom {
    #[wasm_bindgen(js_name = getPolygons)]
    pub fn get_polygons(&self) -> Array {
        geoms_js(geom_parts::polygons(&self.h.rc().current()))
    }
    #[wasm_bindgen(js_name = getPolygon)]
    pub fn get_polygon(&self, i: u32) -> JsValue {
        nth(geom_parts::polygons(&self.h.rc().current()), i)
    }
    #[wasm_bindgen(js_name = appendPolygon)]
    pub fn append_polygon(&self, polygon: &JsValue) -> Result<(), JsValue> {
        let g = geometry_arg(polygon)?.ok_or_else(|| err("expected a Polygon"))?;
        let p = match g.geom {
            ol_geom::geo_types::Geometry::Polygon(p) => p,
            _ => return Err(err("expected a Polygon")),
        };
        replaced(
            self.h.rc(),
            geom_parts::append_polygon(&self.h.rc().current(), p),
        )
    }
}

#[wasm_bindgen(js_class = CircleGeometry)]
impl CircleGeom {
    #[wasm_bindgen(js_name = getLayout)]
    pub fn get_layout(&self) -> String {
        "XY".into()
    }
    #[wasm_bindgen(js_name = getStride)]
    pub fn get_stride(&self) -> u32 {
        2
    }
    /// `[centerX, centerY, centerX + radius, centerY]`.
    #[wasm_bindgen(js_name = getFlatCoordinates)]
    pub fn get_flat_coordinates(&self) -> Array {
        let c = self.get();
        [
            c.center[0],
            c.center[1],
            c.center[0] + c.radius,
            c.center[1],
        ]
        .iter()
        .map(|v| JsValue::from_f64(*v))
        .collect()
    }
    /// Rotates the center about `anchor` (the radius is unchanged).
    pub fn rotate(&self, angle: f64, anchor: &JsValue) -> Result<(), JsValue> {
        let a = coord_arg(anchor).ok_or_else(|| err("expected an anchor coordinate"))?;
        let (s, co) = angle.sin_cos();
        let mut c = self.h.rc.c.borrow_mut();
        let (dx, dy) = (c.center[0] - a[0], c.center[1] - a[1]);
        c.center = [a[0] + dx * co - dy * s, a[1] + dx * s + dy * co];
        Ok(())
    }
}
