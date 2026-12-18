//! CPU rasterization of vector shapes with tiny-skia into a viewport-sized
//! pixmap. Pure (no GPU); native-testable. The renderer uploads the result
//! as a texture and re-runs this only when the view or the data changes.
use crate::shapes::Shapes;
use ol_core::view::View;
use tiny_skia::{
    FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, StrokeDash, Transform,
};

/// Colors are straight (non-premultiplied) RGBA in 0..1.
pub struct Style {
    pub fill: [f32; 4],
    pub stroke: [f32; 4],
    /// Stroke width in device pixels.
    pub stroke_width: f32,
    pub join: LineJoin,
    pub cap: LineCap,
    /// Alternating dash/gap lengths in device pixels; empty = solid.
    pub dash: Vec<f32>,
    /// Point circle radius in device pixels.
    pub point_radius: f32,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            fill: [0.1, 0.2, 0.5, 0.5],
            stroke: [0.1, 0.1, 0.8, 1.0],
            stroke_width: 2.0,
            join: LineJoin::Round,
            cap: LineCap::Round,
            dash: vec![],
            point_radius: 5.0,
        }
    }
}

/// Map coordinate to device pixel (inverse of `View::pixel_to_coordinate`).
/// Computed in f64 so large Web Mercator values keep precision.
pub fn to_pixel(view: &View, p: [f64; 2], w: f64, h: f64) -> [f32; 2] {
    let res = view.resolution();
    let c0 = view.center();
    let (s, c) = view.rotation().sin_cos();
    let (a, b) = ((p[0] - c0[0]) / res, (p[1] - c0[1]) / res);
    [
        (w / 2.0 + c * a + s * b) as f32,
        (h / 2.0 + s * a - c * b) as f32,
    ]
}

fn paint(c: [f32; 4]) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(
        (c[0] * 255.0).round() as u8,
        (c[1] * 255.0).round() as u8,
        (c[2] * 255.0).round() as u8,
        (c[3] * 255.0).round() as u8,
    );
    p.anti_alias = true;
    p
}

fn path(
    rings: &[&[[f64; 2]]],
    view: &View,
    w: f64,
    h: f64,
    close: bool,
) -> Option<tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    for r in rings {
        if r.len() < 2 {
            continue;
        }
        for (i, q) in r.iter().enumerate() {
            let [x, y] = to_pixel(view, *q, w, h);
            if i == 0 {
                pb.move_to(x, y);
            } else {
                pb.line_to(x, y);
            }
        }
        if close {
            pb.close();
        }
    }
    pb.finish()
}

/// Rasterize `shapes` for `view` into a new `w` x `h` pixmap (premultiplied
/// RGBA8, transparent background). Returns None for a zero-sized viewport.
pub fn rasterize(shapes: &Shapes, style: &Style, view: &View, w: u32, h: u32) -> Option<Pixmap> {
    let mut pm = Pixmap::new(w, h)?;
    let (wf, hf) = (w as f64, h as f64);
    let fill = paint(style.fill);
    let stroke_paint = paint(style.stroke);
    let mut stroke = Stroke {
        width: style.stroke_width,
        line_join: style.join,
        line_cap: style.cap,
        ..Default::default()
    };
    if !style.dash.is_empty() {
        stroke.dash = StrokeDash::new(style.dash.clone(), 0.0);
    }
    for poly in &shapes.polygons {
        let rings: Vec<&[[f64; 2]]> = poly.iter().map(|r| r.as_slice()).collect();
        // Even-odd makes interior rings holes.
        if let Some(p) = path(&rings, view, wf, hf, true) {
            pm.fill_path(&p, &fill, FillRule::EvenOdd, Transform::identity(), None);
            pm.stroke_path(&p, &stroke_paint, &stroke, Transform::identity(), None);
        }
    }
    for l in &shapes.lines {
        if let Some(p) = path(&[l.as_slice()], view, wf, hf, false) {
            pm.stroke_path(&p, &stroke_paint, &stroke, Transform::identity(), None);
        }
    }
    for pt in &shapes.points {
        let [x, y] = to_pixel(view, *pt, wf, hf);
        if let Some(p) = PathBuilder::from_circle(x, y, style.point_radius) {
            pm.fill_path(&p, &fill, FillRule::Winding, Transform::identity(), None);
            if style.stroke_width > 0.0 {
                pm.stroke_path(&p, &stroke_paint, &stroke, Transform::identity(), None);
            }
        }
    }
    Some(pm)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(pm: &Pixmap, x: u32, y: u32) -> u8 {
        pm.pixel(x, y).unwrap().alpha()
    }

    #[test]
    fn point_is_circle_with_fill_and_stroke() {
        let shapes = Shapes {
            points: vec![[0.0, 0.0]],
            ..Default::default()
        };
        let style = Style {
            fill: [1.0, 0.0, 0.0, 1.0],
            stroke: [0.0, 0.0, 1.0, 1.0],
            stroke_width: 2.0,
            point_radius: 10.0,
            ..Default::default()
        };
        let pm = rasterize(&shapes, &style, &View::new([0.0, 0.0], 1.0), 100, 100).unwrap();
        let c = pm.pixel(50, 50).unwrap();
        assert_eq!((c.red(), c.green(), c.blue(), c.alpha()), (255, 0, 0, 255));
        let e = pm.pixel(50 + 10, 50).unwrap(); // on the outline
        assert!(e.blue() > 100 && e.alpha() > 100);
        assert_eq!(px(&pm, 50 + 14, 50), 0); // outside
        assert_eq!(px(&pm, 50, 50 - 14), 0);
    }

    #[test]
    fn default_style_values() {
        let s = Style::default();
        assert_eq!(s.point_radius, 5.0);
        assert!(s.dash.is_empty());
        assert_eq!(s.stroke_width, 2.0);
    }

    #[test]
    fn to_pixel_center_and_axes() {
        let v = View::new([10.0, 20.0], 2.0);
        assert_eq!(to_pixel(&v, [10.0, 20.0], 100.0, 100.0), [50.0, 50.0]);
        // +x map is right, +y map is up (smaller pixel y)
        assert_eq!(to_pixel(&v, [12.0, 22.0], 100.0, 100.0), [51.0, 49.0]);
    }

    #[test]
    fn fills_with_hole() {
        let outer = vec![[-40.0, -40.0], [40.0, -40.0], [40.0, 40.0], [-40.0, 40.0]];
        let hole = vec![[-10.0, -10.0], [10.0, -10.0], [10.0, 10.0], [-10.0, 10.0]];
        let shapes = Shapes {
            polygons: vec![vec![outer, hole]],
            lines: vec![],
            ..Default::default()
        };
        let style = Style {
            stroke: [0.0; 4],
            ..Default::default()
        };
        let pm = rasterize(&shapes, &style, &View::new([0.0, 0.0], 1.0), 100, 100).unwrap();
        assert_eq!(px(&pm, 50, 50), 0); // hole
        assert!(px(&pm, 20, 50) > 0); // fill
        assert_eq!(px(&pm, 2, 2), 0); // outside
    }

    #[test]
    fn dashed_line_has_gaps() {
        let line = vec![[-40.0, 0.0], [40.0, 0.0]];
        let shapes = Shapes {
            polygons: vec![],
            lines: vec![line],
            ..Default::default()
        };
        let style = Style {
            dash: vec![10.0, 10.0],
            cap: LineCap::Butt,
            ..Default::default()
        };
        let pm = rasterize(&shapes, &style, &View::new([0.0, 0.0], 1.0), 100, 100).unwrap();
        let on = (10..90).filter(|&x| px(&pm, x, 50) > 0).count();
        assert!(on > 20 && on < 60, "on = {on}");
    }
}
