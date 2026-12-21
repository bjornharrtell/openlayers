//! CPU rasterization of vector shapes with tiny-skia into a viewport-sized
//! pixmap. Pure (no GPU); native-testable. The renderer uploads the result
//! as a texture and re-runs this only when the view or the data changes.
use crate::label::{
    bitmap_to_pixmap, icon_layout, icon_transform, label_transform, layout_label,
    line_label_anchor, line_midpoint, ring_centroid, Affine, ImageProvider, ImageState,
    LabelLayout, TextProvider,
};
use crate::shapes::Shapes;
use crate::style::{IconStyle, RenderFeature, TextPlacement, TextStyle};
use ol_core::view::View;
use tiny_skia::{
    FillRule, FilterQuality, LineCap, LineJoin, Paint, PathBuilder, Pixmap, PixmapPaint, Stroke,
    StrokeDash, Transform,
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
    path_offset(rings, view, w, h, close, 0.0)
}

/// Like `path`, with every ring moved `offset` pixels to the right of its
/// direction (`Stroke.offset`, see `lineoffset`).
fn path_offset(
    rings: &[&[[f64; 2]]],
    view: &View,
    w: f64,
    h: f64,
    close: bool,
    offset: f32,
) -> Option<tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    for r in rings {
        if r.len() < 2 {
            continue;
        }
        let mut px: Vec<[f64; 2]> = r
            .iter()
            .map(|q| {
                let [x, y] = to_pixel(view, *q, w, h);
                [x as f64, y as f64]
            })
            .collect();
        if offset != 0.0 {
            px = crate::lineoffset::offset_path(&px, offset as f64, close);
        }
        for (i, q) in px.iter().enumerate() {
            if i == 0 {
                pb.move_to(q[0] as f32, q[1] as f32);
            } else {
                pb.line_to(q[0] as f32, q[1] as f32);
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

fn ts_stroke(s: &crate::style::Stroke) -> Stroke {
    let mut st = Stroke {
        width: s.width,
        line_join: s.line_join,
        line_cap: s.line_cap,
        miter_limit: s.miter_limit,
        ..Default::default()
    };
    if !s.line_dash.is_empty() {
        st.dash = StrokeDash::new(s.line_dash.clone(), s.line_dash_offset);
    }
    st
}

fn fill_stroke(
    pm: &mut Pixmap,
    p: &tiny_skia::Path,
    fill: Option<&crate::style::Fill>,
    stroke: Option<&crate::style::Stroke>,
) {
    if let Some(f) = fill {
        pm.fill_path(
            p,
            &paint(f.color),
            FillRule::EvenOdd,
            Transform::identity(),
            None,
        );
    }
    if let Some(s) = stroke.filter(|s| s.width > 0.0) {
        pm.stroke_path(
            p,
            &paint(s.color),
            &ts_stroke(s),
            Transform::identity(),
            None,
        );
    }
}

/// Outline of a regular polygon/star centred at (`x`,`y`), following
/// `RegularShape.createPath_` (first corner points up at angle 0).
pub fn regular_shape_path(
    x: f32,
    y: f32,
    r: &crate::style::RegularShape,
) -> Option<tiny_skia::Path> {
    if r.points == 0 || r.radius <= 0.0 {
        return None;
    }
    let n = if r.radius2.is_some() {
        r.points * 2
    } else {
        r.points
    };
    let r2 = r.radius2.unwrap_or(r.radius);
    let start = r.angle + r.rotation - std::f32::consts::FRAC_PI_2;
    let step = std::f32::consts::TAU / n as f32;
    let mut pb = PathBuilder::new();
    for i in 0..n {
        let a = start + i as f32 * step;
        let rad = if i % 2 == 0 { r.radius } else { r2 };
        let (px, py) = (x + rad * a.cos(), y + rad * a.sin());
        if i == 0 {
            pb.move_to(px, py);
        } else {
            pb.line_to(px, py);
        }
    }
    pb.close();
    pb.finish()
}

fn draw_image(pm: &mut Pixmap, x: f32, y: f32, img: &crate::style::ImageStyle) {
    use crate::style::ImageStyle;
    match img {
        ImageStyle::Icon(_) => {}
        ImageStyle::Circle(c) => {
            if c.radius > 0.0 {
                if let Some(p) = PathBuilder::from_circle(x, y, c.radius) {
                    fill_stroke(pm, &p, c.fill.as_ref(), c.stroke.as_ref());
                }
            }
        }
        ImageStyle::RegularShape(r) => {
            if let Some(p) = regular_shape_path(x, y, r) {
                fill_stroke(pm, &p, r.fill.as_ref(), r.stroke.as_ref());
            }
        }
    }
}

fn draw_shapes(
    pm: &mut Pixmap,
    shapes: &Shapes,
    style: &crate::style::FeatureStyle,
    view: &View,
    (w, h): (f64, f64),
    ctx: &RasterCtx,
    rep: &mut RasterReport,
) {
    if style.fill.is_some() || style.stroke.is_some() {
        for poly in &shapes.polygons {
            let rings: Vec<&[[f64; 2]]> = poly.iter().map(|r| r.as_slice()).collect();
            if let Some(p) = path(&rings, view, w, h, true) {
                fill_stroke(pm, &p, style.fill.as_ref(), None);
            }
            if let Some(s) = &style.stroke {
                if let Some(p) = path_offset(&rings, view, w, h, true, s.offset) {
                    fill_stroke(pm, &p, None, Some(s));
                }
            }
        }
        if let Some(s) = &style.stroke {
            for l in &shapes.lines {
                if let Some(p) = path_offset(&[l.as_slice()], view, w, h, false, s.offset) {
                    fill_stroke(pm, &p, None, Some(s));
                }
            }
        }
    }
    if let Some(img) = &style.image {
        for pt in &shapes.points {
            let [x, y] = to_pixel(view, *pt, w, h);
            match img {
                crate::style::ImageStyle::Icon(i) => draw_icon(pm, [x, y], i, ctx, rep),
                _ => draw_image(pm, x, y, img),
            }
        }
    }
    if let Some(t) = &style.text {
        draw_labels(pm, shapes, t, view, (w, h), ctx, rep);
    }
}

/// Optional browser-backed providers and the device pixel ratio.
#[derive(Clone, Copy)]
pub struct RasterCtx<'a> {
    pub images: Option<&'a dyn ImageProvider>,
    pub text: Option<&'a dyn TextProvider>,
    /// Device pixels per CSS pixel (scales icons and labels).
    pub ratio: f32,
}

impl Default for RasterCtx<'_> {
    fn default() -> Self {
        Self {
            images: None,
            text: None,
            ratio: 1.0,
        }
    }
}

/// What a rasterization pass did with icons and labels.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RasterReport {
    /// Icons skipped because their image is still loading.
    pub pending_images: usize,
    pub icons_drawn: usize,
    pub labels_drawn: usize,
    /// `ImageProvider::generation` seen at the start of the pass.
    pub image_generation: u64,
}

impl RasterReport {
    /// True when an image became ready (or failed) after this pass and
    /// some icon was skipped, so the layer must be re-rasterized.
    pub fn needs_rerender(&self, images: Option<&dyn ImageProvider>) -> bool {
        self.pending_images > 0 && images.is_some_and(|p| p.generation() != self.image_generation)
    }
}

fn draw_bitmap(pm: &mut Pixmap, src: &Pixmap, t: Affine, opacity: f32) {
    let paint = PixmapPaint {
        opacity: opacity.clamp(0.0, 1.0),
        quality: FilterQuality::Bilinear,
        ..Default::default()
    };
    pm.draw_pixmap(0, 0, src.as_ref(), &paint, t.to_transform(), None);
}

fn draw_icon(
    pm: &mut Pixmap,
    pos: [f32; 2],
    icon: &IconStyle,
    ctx: &RasterCtx,
    rep: &mut RasterReport,
) {
    let Some(images) = ctx.images else {
        return;
    };
    match images.image(&icon.src, icon.cross_origin.as_deref()) {
        ImageState::Loading => rep.pending_images += 1,
        ImageState::Failed => {}
        ImageState::Ready(b) => {
            let l = icon_layout(icon, [b.width as f32, b.height as f32]);
            let Some(src) = bitmap_to_pixmap(&b, Some(l.src), icon.color) else {
                return;
            };
            let t = icon_transform(icon, &l, pos, ctx.ratio);
            draw_bitmap(pm, &src, t, icon.opacity);
            rep.icons_drawn += 1;
        }
    }
}

fn draw_label(
    pm: &mut Pixmap,
    anchor: [f32; 2],
    angle: f32,
    layout: &LabelLayout,
    style: &TextStyle,
    ctx: &RasterCtx,
    rep: &mut RasterReport,
) {
    let Some(tp) = ctx.text else {
        return;
    };
    let Some(bmp) = tp.render_label(layout, style, ctx.ratio) else {
        return;
    };
    let Some(src) = bitmap_to_pixmap(&bmp, None, None) else {
        return;
    };
    let t = label_transform(style, layout, anchor, angle, ctx.ratio);
    draw_bitmap(pm, &src, t, 1.0);
    rep.labels_drawn += 1;
}

fn draw_labels(
    pm: &mut Pixmap,
    shapes: &Shapes,
    style: &TextStyle,
    view: &View,
    (w, h): (f64, f64),
    ctx: &RasterCtx,
    rep: &mut RasterReport,
) {
    let Some(tp) = ctx.text else {
        return;
    };
    let Some(layout) = layout_label(style, tp) else {
        return;
    };
    let px =
        |l: &[[f64; 2]]| -> Vec<[f32; 2]> { l.iter().map(|p| to_pixel(view, *p, w, h)).collect() };
    if style.placement == TextPlacement::Line && !shapes.lines.is_empty() {
        // Straight label on one segment, rotated to its angle (no curved
        // text path as in OL's textpath.js).
        for l in &shapes.lines {
            if let Some((p, a)) = line_label_anchor(&px(l), layout.text_size[0] * ctx.ratio) {
                draw_label(pm, p, a, &layout, style, ctx, rep);
            }
        }
        return;
    }
    for pt in &shapes.points {
        draw_label(pm, to_pixel(view, *pt, w, h), 0.0, &layout, style, ctx, rep);
    }
    for l in &shapes.lines {
        if let Some(p) = line_midpoint(&px(l)) {
            draw_label(pm, p, 0.0, &layout, style, ctx, rep);
        }
    }
    for poly in &shapes.polygons {
        if let Some(p) = poly.first().and_then(|r| ring_centroid(&px(r))) {
            draw_label(pm, p, 0.0, &layout, style, ctx, rep);
        }
    }
}

/// Draw order of (feature, style) pairs: by feature z-index, then style
/// z-index (unset = 0), then input order. Pure; returns index pairs.
pub fn draw_order(features: &[RenderFeature]) -> Vec<(usize, usize)> {
    let mut v: Vec<(i32, i32, usize, usize)> = Vec::new();
    for (fi, f) in features.iter().enumerate() {
        for (si, s) in f.style.iter().enumerate() {
            v.push((f.z_index, s.z_index.unwrap_or(0), fi, si));
        }
    }
    v.sort();
    v.into_iter().map(|(_, _, f, s)| (f, s)).collect()
}

/// Rasterize per-feature styled shapes in z-index order. Opacity is not
/// applied here (the compositor applies it).
pub fn rasterize_features(
    features: &[RenderFeature],
    view: &View,
    w: u32,
    h: u32,
) -> Option<Pixmap> {
    rasterize_features_with(features, view, w, h, &RasterCtx::default()).map(|r| r.0)
}

/// [`rasterize_features`] with icon and text providers. Labels are drawn
/// after the feature's geometry and image; icons whose image is still
/// loading are skipped and counted in the report.
pub fn rasterize_features_with(
    features: &[RenderFeature],
    view: &View,
    w: u32,
    h: u32,
    ctx: &RasterCtx,
) -> Option<(Pixmap, RasterReport)> {
    let mut pm = Pixmap::new(w, h)?;
    let mut rep = RasterReport {
        image_generation: ctx.images.map_or(0, |p| p.generation()),
        ..Default::default()
    };
    for (fi, si) in draw_order(features) {
        let f = &features[fi];
        let st = &f.style[si];
        let shapes = match &st.geometry {
            Some(name) => match f.geometries.get(name) {
                Some(s) => s,
                None => continue,
            },
            None => &f.shapes,
        };
        draw_shapes(
            &mut pm,
            shapes,
            st,
            view,
            (w as f64, h as f64),
            ctx,
            &mut rep,
        );
    }
    Some((pm, rep))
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

    use crate::style::{
        CircleStyle, FeatureStyle, Fill, ImageStyle, RegularShape, Stroke as OlStroke,
    };

    fn feat(shapes: Shapes, style: FeatureStyle, z: i32) -> RenderFeature {
        RenderFeature {
            shapes,
            style: vec![style],
            z_index: z,
            ..Default::default()
        }
    }

    fn square(a: f64) -> Shapes {
        Shapes {
            polygons: vec![vec![vec![[-a, -a], [a, -a], [a, a], [-a, a]]]],
            ..Default::default()
        }
    }

    fn rgba(pm: &Pixmap, x: u32, y: u32) -> (u8, u8, u8, u8) {
        let c = pm.pixel(x, y).unwrap();
        (c.red(), c.green(), c.blue(), c.alpha())
    }

    const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
    const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

    #[test]
    fn feature_fill_and_stroke() {
        let st = FeatureStyle {
            fill: Some(Fill { color: RED }),
            stroke: Some(OlStroke {
                color: BLUE,
                width: 4.0,
                ..Default::default()
            }),
            ..Default::default()
        };
        let pm = rasterize_features(
            &[feat(square(20.0), st, 0)],
            &View::new([0.0, 0.0], 1.0),
            100,
            100,
        )
        .unwrap();
        assert_eq!(rgba(&pm, 50, 50), (255, 0, 0, 255));
        let e = rgba(&pm, 30, 50); // on the edge x = -20
        assert!(e.2 > 200, "{e:?}");
        assert_eq!(px(&pm, 5, 5), 0);
    }

    #[test]
    fn z_order_and_per_feature_style() {
        let a = FeatureStyle {
            fill: Some(Fill { color: RED }),
            ..Default::default()
        };
        let b = FeatureStyle {
            fill: Some(Fill { color: BLUE }),
            ..Default::default()
        };
        // Blue (small) has lower z but is listed last: red must cover it.
        let fs = [feat(square(20.0), a, 5), feat(square(30.0), b, 1)];
        assert_eq!(draw_order(&fs), vec![(1, 0), (0, 0)]);
        let pm = rasterize_features(&fs, &View::new([0.0, 0.0], 1.0), 100, 100).unwrap();
        assert_eq!(rgba(&pm, 50, 50), (255, 0, 0, 255));
        assert_eq!(rgba(&pm, 25, 50), (0, 0, 255, 255)); // blue ring only
    }

    #[test]
    fn regular_shape_and_circle_points() {
        let pts = Shapes {
            points: vec![[-25.0, 0.0], [25.0, 0.0]],
            ..Default::default()
        };
        let sq = FeatureStyle {
            image: Some(ImageStyle::RegularShape(RegularShape {
                points: 4,
                radius: 10.0,
                angle: std::f32::consts::FRAC_PI_4,
                fill: Some(Fill { color: RED }),
                ..Default::default()
            })),
            ..Default::default()
        };
        let pm = rasterize_features(
            &[feat(pts.clone(), sq, 0)],
            &View::new([0.0, 0.0], 1.0),
            100,
            100,
        )
        .unwrap();
        // Axis-aligned square of half-side ~7.07 around (25,50) and (75,50).
        assert_eq!(rgba(&pm, 25, 50), (255, 0, 0, 255));
        assert_eq!(rgba(&pm, 75, 50), (255, 0, 0, 255));
        assert_eq!(rgba(&pm, 25 + 6, 50 + 6), (255, 0, 0, 255)); // corner inside
        assert_eq!(px(&pm, 25 + 9, 50), 0);
        // Unrotated (angle 0) square is a diamond: corner area is empty.
        let dia = FeatureStyle {
            image: Some(ImageStyle::RegularShape(RegularShape {
                points: 4,
                radius: 10.0,
                fill: Some(Fill { color: RED }),
                ..Default::default()
            })),
            ..Default::default()
        };
        let pm = rasterize_features(
            &[feat(pts.clone(), dia, 0)],
            &View::new([0.0, 0.0], 1.0),
            100,
            100,
        )
        .unwrap();
        assert_eq!(px(&pm, 25 + 6, 50 + 6), 0);
        assert_eq!(rgba(&pm, 25, 50 - 8), (255, 0, 0, 255));
        // Circle image with no stroke.
        let ci = FeatureStyle {
            image: Some(ImageStyle::Circle(CircleStyle {
                radius: 8.0,
                fill: Some(Fill { color: BLUE }),
                stroke: None,
            })),
            ..Default::default()
        };
        let pm =
            rasterize_features(&[feat(pts, ci, 0)], &View::new([0.0, 0.0], 1.0), 100, 100).unwrap();
        assert_eq!(rgba(&pm, 25, 50), (0, 0, 255, 255));
        assert_eq!(px(&pm, 25 + 10, 50), 0);
    }

    #[test]
    fn icon_pending_then_ready_signals_rerender() {
        use crate::label::{Bitmap, FakeImages};
        use crate::style::IconStyle;
        let imgs = FakeImages::default();
        let pts = Shapes {
            points: vec![[0.0, 0.0]],
            ..Default::default()
        };
        let st = FeatureStyle {
            image: Some(ImageStyle::Icon(IconStyle {
                src: "a.png".into(),
                ..Default::default()
            })),
            ..Default::default()
        };
        let fs = [feat(pts, st, 0)];
        let v = View::new([0.0, 0.0], 1.0);
        let ctx = RasterCtx {
            images: Some(&imgs),
            ..Default::default()
        };
        let (pm, rep) = rasterize_features_with(&fs, &v, 100, 100, &ctx).unwrap();
        assert_eq!(px(&pm, 50, 50), 0);
        assert_eq!((rep.pending_images, rep.icons_drawn), (1, 0));
        assert!(!rep.needs_rerender(Some(&imgs)));
        assert_eq!(imgs.requested(), vec!["a.png".to_string()]);
        imgs.make_ready("a.png", Bitmap::solid(10, 10, [255, 0, 0, 255]));
        assert!(rep.needs_rerender(Some(&imgs)));
        let (pm, rep) = rasterize_features_with(&fs, &v, 100, 100, &ctx).unwrap();
        assert_eq!(rgba(&pm, 50, 50), (255, 0, 0, 255));
        assert_eq!(rgba(&pm, 45, 45), (255, 0, 0, 255));
        assert_eq!(px(&pm, 43, 50), 0);
        assert_eq!(rep.icons_drawn, 1);
        assert!(!rep.needs_rerender(Some(&imgs)));
    }

    #[test]
    fn icon_tint_opacity_scale_and_anchor() {
        use crate::label::{Bitmap, FakeImages};
        use crate::style::{IconAnchorUnits, IconStyle};
        let imgs = FakeImages::default();
        imgs.make_ready("w", Bitmap::solid(10, 10, [255, 255, 255, 255]));
        let st = FeatureStyle {
            image: Some(ImageStyle::Icon(IconStyle {
                src: "w".into(),
                color: Some([1.0, 0.0, 0.0, 1.0]),
                opacity: 0.5,
                scale: [2.0, 2.0],
                anchor: [0.0, 0.0],
                anchor_x_units: IconAnchorUnits::Pixels,
                anchor_y_units: IconAnchorUnits::Pixels,
                ..Default::default()
            })),
            ..Default::default()
        };
        let pts = Shapes {
            points: vec![[0.0, 0.0]],
            ..Default::default()
        };
        let ctx = RasterCtx {
            images: Some(&imgs),
            ..Default::default()
        };
        let (pm, _) = rasterize_features_with(
            &[feat(pts, st, 0)],
            &View::new([0.0, 0.0], 1.0),
            100,
            100,
            &ctx,
        )
        .unwrap();
        // Top-left anchored at (50,50), 20x20 after scale.
        let c = rgba(&pm, 60, 60);
        assert_eq!((c.1, c.2), (0, 0));
        assert!(
            (c.0 as i32 - 128).abs() <= 1 && (c.3 as i32 - 128).abs() <= 1,
            "{c:?}"
        );
        assert_eq!(px(&pm, 48, 60), 0);
        assert_eq!(px(&pm, 75, 60), 0);
    }

    #[test]
    fn labels_point_and_line_placement() {
        use crate::label::FakeText;
        use crate::style::TextStyle;
        let ft = FakeText::default();
        let ctx = RasterCtx {
            text: Some(&ft),
            ..Default::default()
        };
        let v = View::new([0.0, 0.0], 1.0);
        let ts = TextStyle {
            text: "abcd".into(),
            fill: Some(Fill { color: RED }),
            ..Default::default()
        };
        let st = FeatureStyle {
            text: Some(ts.clone()),
            ..Default::default()
        };
        let pts = Shapes {
            points: vec![[0.0, 0.0]],
            ..Default::default()
        };
        let (pm, rep) = rasterize_features_with(&[feat(pts, st, 0)], &v, 100, 100, &ctx).unwrap();
        assert_eq!(rep.labels_drawn, 1);
        // 24x12 box centered on (50,50).
        assert_eq!(rgba(&pm, 40, 46), (255, 0, 0, 255));
        assert_eq!(px(&pm, 36, 50), 0);
        assert_eq!(px(&pm, 50, 60), 0);
        // Line placement: vertical line, label rotated 90 degrees.
        let line = Shapes {
            lines: vec![vec![[0.0, -40.0], [0.0, 40.0]]],
            ..Default::default()
        };
        let st = FeatureStyle {
            text: Some(TextStyle {
                placement: crate::style::TextPlacement::Line,
                ..ts
            }),
            ..Default::default()
        };
        let (pm, rep) = rasterize_features_with(&[feat(line, st, 0)], &v, 100, 100, &ctx).unwrap();
        assert_eq!(rep.labels_drawn, 1);
        assert_eq!(rgba(&pm, 50, 40), (255, 0, 0, 255));
        assert_eq!(px(&pm, 40, 50), 0);
        // No provider: labels silently skipped.
        let st = FeatureStyle {
            text: Some(TextStyle {
                text: "x".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let pts = Shapes {
            points: vec![[0.0, 0.0]],
            ..Default::default()
        };
        let pm = rasterize_features(&[feat(pts, st, 0)], &v, 100, 100).unwrap();
        assert_eq!(px(&pm, 50, 50), 0);
    }

    #[test]
    fn dashed_feature_line_and_geometry_selector() {
        let line = Shapes {
            lines: vec![vec![[-40.0, 0.0], [40.0, 0.0]]],
            ..Default::default()
        };
        let st = FeatureStyle {
            stroke: Some(OlStroke {
                line_dash: vec![10.0, 10.0],
                line_cap: LineCap::Butt,
                ..Default::default()
            }),
            geometry: Some("alt".into()),
            ..Default::default()
        };
        let mut f = feat(Shapes::default(), st, 0);
        let v = View::new([0.0, 0.0], 1.0);
        let pm = rasterize_features(std::slice::from_ref(&f), &v, 100, 100).unwrap();
        assert_eq!((0..100).filter(|&x| px(&pm, x, 50) > 0).count(), 0);
        f.geometries.insert("alt".into(), line);
        let pm = rasterize_features(&[f], &v, 100, 100).unwrap();
        let on = (10..90).filter(|&x| px(&pm, x, 50) > 0).count();
        assert!(on > 20 && on < 60, "on = {on}");
    }
}
