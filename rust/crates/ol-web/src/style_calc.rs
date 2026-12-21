//! Pure size calculations of `ol/style/RegularShape` (port of
//! `calculateLineJoinSize_` and `createRenderOptions`), used by the facade
//! getters. Native-testable.
use ol_render::style::RegularShape;
use ol_render::LineJoin;

/// Extra size added by the stroke at the corners (`calculateLineJoinSize_`).
fn line_join_size(r: &RegularShape, join: LineJoin, stroke_width: f64, miter_limit: f64) -> f64 {
    let is_miter = matches!(join, LineJoin::Miter);
    let is_bevel = matches!(join, LineJoin::Bevel);
    if stroke_width == 0.0 || r.points == 0 || !(is_miter || is_bevel) {
        return stroke_width;
    }
    let mut r1 = r.radius as f64;
    let mut r2 = r.radius2.map_or(r1, |x| x as f64);
    if r1 < r2 {
        std::mem::swap(&mut r1, &mut r2);
    }
    let points = if r.radius2.is_none() {
        r.points as f64
    } else {
        r.points as f64 * 2.0
    };
    let alpha = 2.0 * std::f64::consts::PI / points;
    let a = r2 * alpha.sin();
    let b = (r2 * r2 - a * a).sqrt();
    let d = r1 - b;
    let e = (a * a + d * d).sqrt();
    let miter_ratio = e / a;
    if is_miter && miter_ratio <= miter_limit {
        return miter_ratio * stroke_width;
    }
    let k = stroke_width / 2.0 / miter_ratio;
    let l = stroke_width / 2.0 * (d / e);
    let maxr = ((r1 + k) * (r1 + k) + l * l).sqrt();
    let bevel_add = maxr - r1;
    if r.radius2.is_none() || is_bevel {
        return bevel_add * 2.0;
    }
    let aa = r1 * alpha.sin();
    let bb = (r1 * r1 - aa * aa).sqrt();
    let dd = r2 - bb;
    let ee = (aa * aa + dd * dd).sqrt();
    let inner_ratio = ee / aa;
    if inner_ratio <= miter_limit {
        let inner = inner_ratio * stroke_width / 2.0 - r2 - r1;
        return 2.0 * bevel_add.max(inner);
    }
    bevel_add * 2.0
}

/// Canvas side length in CSS pixels of the shape (`getSize()[0]`).
pub fn regular_shape_size(r: &RegularShape) -> f64 {
    let (join, width, limit) = match &r.stroke {
        Some(s) => (s.line_join, s.width as f64, s.miter_limit as f64),
        None => (LineJoin::Round, 0.0, 0.0),
    };
    let add = line_join_size(r, join, width, limit);
    let max_radius = (r.radius as f64).max(r.radius2.unwrap_or(0.0) as f64);
    (2.0 * max_radius + add).ceil()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ol_render::style::Stroke;

    #[test]
    fn size_without_stroke_uses_larger_radius() {
        let mut r = RegularShape {
            points: 4,
            radius: 10.0,
            radius2: Some(5.0),
            ..Default::default()
        };
        assert_eq!(regular_shape_size(&r), 20.0);
        r.radius = 5.0;
        r.radius2 = Some(10.0);
        assert_eq!(regular_shape_size(&r), 20.0);
    }

    #[test]
    fn size_with_round_stroke_adds_width() {
        let r = RegularShape {
            points: 4,
            radius: 10.0,
            stroke: Some(Stroke {
                width: 3.0,
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(regular_shape_size(&r), 23.0);
    }

    #[test]
    fn miter_grows_with_corner() {
        let r = RegularShape {
            points: 4,
            radius: 10.0,
            stroke: Some(Stroke {
                width: 2.0,
                line_join: LineJoin::Miter,
                miter_limit: 10.0,
                ..Default::default()
            }),
            ..Default::default()
        };
        // square: miter ratio sqrt(2) -> add 2.83
        assert_eq!(regular_shape_size(&r), 23.0);
    }
}
